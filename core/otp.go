package main

import (
	"encoding/json"
	"slices"
	"strings"
	"time"

	"github.com/pquerna/otp/totp"
)

func matchedStep(secret, code string, now time.Time) int64 {
	if len(code) != 6 || len(secret) < 16 || len(secret) > 256 {
		return 0
	}
	for _, sec := range []int64{0, -15, 15} {
		at := time.Unix(now.Unix()+sec, 0)
		expected, e := totp.GenerateCode(secret, at)
		if e == nil && same(expected, code) {
			return at.Unix() / 30
		}
	}
	return 0
}

// Called under the single writer lock. Invalid attempts must also commit so
// that replay protection, recovery codes and throttling are race-free.
func (u *unit) verifyOTP(code string) bool {
	r := u.one("SELECT * FROM totp WHERE user_id=? ORDER BY rowid DESC LIMIT 1", u.uid)
	now := time.Now()
	code = strings.TrimSpace(code)
	if r == nil || int64(integer(r["lockout_until"])) > now.Unix() {
		return false
	}
	last := int64(integer(r["last_totp_used"]))
	if last > now.Unix()/30+1 {
		last /= 30
	}
	step := matchedStep(str(r["totp_secret"]), code, now)
	fields := row{"failed_attempts": 0, "lockout_until": 0}
	if step > last && step > 0 {
		fields["last_totp_used"] = step
	} else {
		codes := []string{}
		fail(json.Unmarshal([]byte(str(r["backup_codes"])), &codes))
		index := -1
		if len(code) >= 8 && len(code) <= 128 {
			for i, storedCode := range codes {
				if same(storedCode, "v2:"+hashText(code)) || !strings.HasPrefix(storedCode, "v2:") && same(storedCode, code) {
					index = i
				}
			}
		}
		if index < 0 {
			attempts := integer(r["failed_attempts"]) + 1
			lock := int64(0)
			if attempts >= 5 {
				attempts = 0
				lock = now.Unix() + 30
			}
			u.exec("UPDATE totp SET failed_attempts=?,lockout_until=? WHERE user_id=?", attempts, lock, u.uid)
			return false
		}
		codes = slices.Delete(codes, index, index+1)
		for i, s := range codes {
			if !strings.HasPrefix(s, "v2:") {
				codes[i] = "v2:" + hashText(s)
			}
		}
		fields["backup_codes"] = compact(codes)
	}
	u.edit("totp", fields, "user_id=?", u.uid)
	return true
}

func (p *page) verifyLogin(code string) {
	var user row
	var remember, identity bool
	token := p.cookie("wallos_challenge")
	fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
		v := u.challengeData("login", token, false)
		if v == nil {
			return
		}
		uid := integer(v["id"])
		account := u.one("SELECT * FROM user WHERE id=? AND account_status='active' AND session_version=? AND totp_enabled=1", uid, v["version"])
		if account == nil {
			return
		}
		u.uid = uid
		if !u.verifyOTP(code) {
			return
		}
		user = account
		remember = truth(v["remember"])
		identity = truth(v["oidc"])
		u.challengeData("login", token, true)
	}))
	if user == nil {
		fail(fault(401, "invalid_code", p.t("totp_code_incorrect")))
	}
	p.setCookie("wallos_challenge", "", -1, true)
	p.loginRate(str(user["username"]), "success")
	p.signIn(user, remember)
	if identity {
		p.markIdentity()
	}
	p.redirect("/index.php")
}

func (p *page) enrollOTP(enable bool) {
	p.privateGuard()
	a := p.rowIn
	var result row
	p.write(func(u *unit) {
		enabledNow := truth(u.val("SELECT CAST(totp_enabled AS INTEGER) FROM user WHERE id=?", u.uid))
		if !enable {
			if !enabledNow || !u.verifyOTP(str(a["totpCode"])) {
				return
			}
			u.exec("DELETE FROM totp WHERE user_id=?", u.uid)
			u.exec("UPDATE user SET totp_enabled=0 WHERE id=?", u.uid)
			result = row{}
			return
		}
		if enabledNow {
			fail(fault(409, "already_enabled", "Two-factor authentication is enabled."))
		}
		switch a["action"] {
		case "generate":
			key, e := totp.Generate(totp.GenerateOpts{Issuer: "Wallos", AccountName: str(p.user["username"]), SecretSize: 20})
			fail(e)
			u.challenge("enroll", p.session, row{"id": u.uid, "secret": hashText(key.Secret())}, 600)
			result = row{"secret": key.Secret(), "qrCodeUrl": key.URL()}
		case "verify":
			pending := u.challengeData("enroll", p.session, false)
			secret := str(a["totpSecret"])
			step := matchedStep(secret, str(a["totpCode"]), time.Now())
			if step <= 0 || integer(pending["id"]) != u.uid || !same(str(pending["secret"]), hashText(secret)) {
				return
			}
			codes, hashes := []string{}, []string{}
			for i := 0; i < 10; i++ {
				raw := randomHex(10)
				codes = append(codes, raw)
				hashes = append(hashes, "v2:"+hashText(raw))
			}
			u.exec("DELETE FROM totp WHERE user_id=?", u.uid)
			u.insert("totp", row{"user_id": u.uid, "totp_secret": secret, "backup_codes": compact(hashes), "last_totp_used": step})
			u.exec("UPDATE user SET totp_enabled=1 WHERE id=?", u.uid)
			u.exec("DELETE FROM login_tokens WHERE user_id=?", u.uid)
			u.exec("DELETE FROM web_sessions WHERE user_id=? AND digest<>?", u.uid, p.session)
			// A device signed in before enrollment has never passed the
			// second factor. Keep only the device that just verified it.
			currentDevice := ""
			if p.api && strings.HasPrefix(p.boundKey, mobileKeyPrefix) {
				currentDevice = hashText(p.boundKey)
			}
			u.exec("DELETE FROM app_access WHERE user_id=? AND digest<>?", u.uid, currentDevice)
			u.challengeData("enroll", p.session, true)
			result = row{"backupCodes": codes}
		default:
			fail(invalid("Invalid action."))
		}
	})
	if result == nil {
		p.json(row{"success": false, "message": p.t("totp_code_incorrect")})
		return
	}
	p.success(merge(row{"message": p.t("success")}, result))
}
