package main

import (
	"crypto/sha256"
	"encoding/base64"
	"net/url"
	"regexp"
	"strings"
	"time"
)

const mobileKeyPrefix = "wapp_"

var appChallenge = regexp.MustCompile(`^[A-Za-z0-9_-]{43}$`)
var appState = regexp.MustCompile(`^[A-Za-z0-9_-]{8,128}$`)
var appVerifier = regexp.MustCompile(`^[A-Za-z0-9._~-]{43,128}$`)

func (u *unit) mobileAccount(key string) row {
	if key == "" || len(key) > 256 || strings.HasPrefix(key, "v2:") {
		return nil
	}
	if strings.HasPrefix(key, mobileKeyPrefix) {
		return u.one(`SELECT a.*,1 AS mobile_write,1 AS device FROM app_access s JOIN user a ON a.id=s.user_id AND s.session_version=a.session_version
   WHERE s.digest=? AND a.account_status='active' AND s.expires_at>unixepoch()`, hashText(key))
	}
	// Original personal API keys were created for read endpoints. Never turn
	// an old key (including keys once used by calendars) into a write grant.
	accounts := u.rows(`SELECT *,api_key LIKE 'v2:%' AS mobile_write,0 AS device FROM user WHERE account_status='active' AND api_key IN (?,?) LIMIT 2`, key, "v2:"+hashText(key))
	if len(accounts) != 1 {
		return nil
	}
	return accounts[0]
}
func (p *page) mobileAuth(write bool) {
	key := p.apiKey()
	var account row
	fail(p.app.db.with(p.ctx, 0, false, func(u *unit) {
		account = u.mobileAccount(key)
		if account == nil {
			fail(fault(401, "unauthorized", "Invalid API key."))
		}
		p.uid = integer(account["id"])
		p.user = account
		p.settings = u.one("SELECT * FROM settings WHERE user_id=? ORDER BY rowid LIMIT 1", p.uid)
	}))
	p.boundKey = key
	p.now = p.now.In(zone(filled(p.settings["user_timezone"], "Asia/Shanghai")))
	p.language()
	if write && !truth(account["mobile_write"]) {
		fail(fault(403, "read_only", "Sign in to the app or regenerate your API key before making changes."))
	}
	p.charge("backend_request", 1, 0)
}
func (p *page) issueMobile(user row) {
	key := mobileKeyPrefix + randomHex(32)
	expires := time.Now().AddDate(0, 6, 0).Unix()
	uid := integer(user["id"])
	fail(p.app.db.with(p.ctx, uid, true, func(u *unit) {
		if u.val("SELECT 1 FROM user WHERE id=? AND account_status='active' AND session_version=?", uid, user["session_version"]) == nil {
			fail(expired())
		}
		u.exec("DELETE FROM app_access WHERE user_id=? AND expires_at<=unixepoch()", uid)
		u.insert("app_access", row{"digest": hashText(key), "user_id": uid, "session_version": user["session_version"], "expires_at": expires, "created_at": time.Now().Unix(), "device": truncated(p.r.UserAgent(), 160)})
	}))
	p.uid = uid
	p.user = user
	p.success(row{"title": "Signed in", "username": user["username"], "api_key": key, "expires_at": expires})
}
func (p *page) mobileLogin() {
	a := p.rowIn
	if trimmed(a["username"]) == "" || str(a["password"]) == "" {
		fail(fault(400, "missing_credentials", "Send username and password."))
	}
	if p.passwordDisabled() {
		fail(fault(403, "password_login_disabled", "Single sign-on required."))
	}
	var account row
	e := capture(func() { account = p.credentials(a) })
	if e != nil {
		prob := explain(e)
		code := map[string]string{"login_failed": "invalid_login", "unverified": "email_not_verified", "rate_limit": "too_many_attempts"}[prob.Code]
		if code != "" {
			fail(fault(prob.Status, code, prob.Message))
		}
		fail(e)
	}
	if truth(account["totp_enabled"]) {
		code := trimmed(a["totp_code"])
		if code == "" {
			fail(fault(401, "totp_required", "Two-factor code required."))
		}
		ok := false
		fail(p.app.db.with(p.ctx, integer(account["id"]), true, func(u *unit) { ok = u.verifyOTP(code) }))
		if !ok {
			p.loginRate(str(account["username"]), "failure")
			fail(fault(401, "invalid_totp", "Invalid or reused code."))
		}
		p.loginRate(str(account["username"]), "success")
	}
	p.issueMobile(account)
}
func (p *page) mobileRegister() {
	a := p.rowIn
	if p.passwordDisabled() {
		fail(fault(403, "password_login_disabled", "Single sign-on required."))
	}
	for _, k := range []string{"username", "password", "email", "confirm_password", "main_currency"} {
		if text, ok := a[k].(string); !ok || strings.TrimSpace(text) == "" {
			fail(fault(400, "missing_fields", "Missing registration fields."))
		}
	}
	if !validEmail(trimmed(a["email"])) {
		fail(fault(400, "invalid_email", "Invalid email."))
	}
	if a["password"] != a["confirm_password"] {
		fail(fault(400, "password_mismatch", "Passwords do not match."))
	}
	currency := strings.ToUpper(trimmed(a["main_currency"]))
	available := false
	for _, c := range seedRows("en", "currencies") {
		if c["code"] == currency {
			available = true
			break
		}
	}
	if !available {
		fail(fault(400, "invalid_currency", "Unknown currency."))
	}
	a["main_currency"] = currency
	account := p.register(a)
	p.success(row{"title": "Registered", "require_validation": truth(account["verification"])})
}
func (p *page) loginOptions() {
	cfg, d := p.identityProvider()
	password := !p.passwordDisabled()
	var name any
	if truth(cfg["enabled"]) && providerReady(cfg, d) {
		name = filled(cfg["name"], "SSO")
	}
	var total int
	fail(p.app.db.read.QueryRowContext(p.ctx, "SELECT count(*) FROM user WHERE account_status='active'").Scan(&total))
	maxUsers := integer(p.admin["max_users"])
	p.success(row{"title": "Login options", "sso_name": name, "password_login": password, "no_users": total == 0, "registration": password && (total == 0 || truth(p.admin["registrations_open"]) && (maxUsers <= 0 || total < maxUsers)),
		"password_reset": password && trimmed(p.admin["smtp_address"]) != "" && trimmed(p.admin["server_url"]) != "", "invite_required": truth(p.admin["invite_only_registration"])})
}
func (p *page) redeemAppCode() {
	code := trimmed(p.rowIn["code"])
	verifier := trimmed(p.rowIn["verifier"])
	var account row
	if token64.MatchString(code) {
		fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
			payload := u.challengeData("app-code", code, true)
			digest := sha256.Sum256([]byte(verifier))
			if payload != nil && appVerifier.MatchString(verifier) && same(str(payload["challenge"]), base64.RawURLEncoding.EncodeToString(digest[:])) {
				account = u.one("SELECT * FROM user WHERE id=? AND session_version=? AND account_status='active'", payload["uid"], payload["version"])
			}
		}))
	}
	if account == nil {
		fail(fault(401, "invalid_code", "Sign-in expired or already used."))
	}
	p.issueMobile(account)
}
func (p *page) appConsent() {
	p.w.Header().Set("Referrer-Policy", "no-referrer")
	p.w.Header().Set("X-Frame-Options", "DENY")
	q := p.r.URL.Query()
	key := p.cookie("wallos_app")
	if p.get() && q.Has("challenge") {
		challenge, state := q.Get("challenge"), q.Get("state")
		if !appChallenge.MatchString(challenge) || !appState.MatchString(state) {
			fail(invalid("Invalid app sign-in."))
		}
		key = randomHex(24)
		p.write(func(u *unit) { u.challenge("app-browser", key, row{"challenge": challenge, "state": state}, 600) })
		p.setCookie("wallos_app", key, 600, true)
		if q.Has("sso") && p.uid == 0 {
			cfg, d := p.identityProvider()
			if truth(cfg["enabled"]) && providerReady(cfg, d) {
				p.redirect(p.startOIDC(cfg))
				return
			}
		}
	}
	var pending row
	if key != "" {
		p.read(func(u *unit) { pending = u.challengeData("app-browser", key, false) })
	}
	if pending == nil {
		p.setCookie("wallos_app", "", -1, true)
		p.redirect("/index.php")
		return
	}
	if p.uid == 0 {
		p.redirect("/login.php")
		return
	}
	if !p.get() {
		p.parse(8192)
		p.requireCSRF()
		if !same(str(p.rowIn["flow"]), hashText(key)) {
			fail(invalid("The sign-in request changed. Try again."))
		}
		result := url.Values{"state": {str(pending["state"])}}
		p.write(func(u *unit) {
			if u.challengeData("app-browser", key, true) == nil {
				fail(expired())
			}
			if p.rowIn["allow"] == nil {
				result.Set("error", "cancelled")
				return
			}
			code := randomHex(32)
			u.challenge("app-code", code, row{"uid": p.uid, "version": p.user["session_version"], "challenge": pending["challenge"]}, 120)
			result.Set("code", code)
		})
		p.setCookie("wallos_app", "", -1, true)
		p.redirect("wallos://auth?" + result.Encode())
		return
	}
	v := p.baseView()
	v["question"] = strings.ReplaceAll(p.t("app_sign_in_question"), "{name}", str(p.user["username"]))
	v["flow"] = hashText(key)
	p.html("consent", v)
}
