package main

import (
	_ "embed"
	"path"
	"slices"
	"strings"
	"time"
)

//go:embed zones.txt
var timeZoneNames string
var zones = strings.Fields(timeZoneNames)

const avatarDir = logoFolder + "avatars/"

func (p *page) profilePage(v row) {
	allowTOTP := !p.passwordDisabled() || truth(p.user["totp_enabled"])
	sections := []row{{"id": "profile-details", "label": p.t("user_details")}}
	if allowTOTP {
		sections = append(sections, row{"id": "profile-2fa", "label": p.t("two_factor_authentication")})
	}
	v["sections"] = append(sections, row{"id": "profile-api", "label": p.t("api_key")}, row{"id": "profile-account", "label": p.t("account")})
	v["allowTOTP"] = allowTOTP
	v["demo"] = enabled("DEMO_MODE", false)
	v["oidc"] = p.recentOIDC()
	v["canExport"] = p.group() != "free"
	v["apiHint"] = "A new personal API key grants read and write access to this account, including administrator access if applicable. It is shown once. Replacing or disabling it signs out connected apps. Use Agent Access for scoped MCP keys."
	if v["zh"] == true {
		v["apiHint"] = "新生成的个人 API 密钥具有当前账户的读写权限，管理员密钥还具备管理权限。密钥只显示一次，重新生成或停用会退出所有已连接的应用。请在「智能体访问」中单独创建有权限范围的 MCP 密钥。"
	}
	avatars := []string{}
	for name := range p.app.files {
		if strings.HasPrefix(name, "/images/avatars/") {
			avatars = append(avatars, path.Base(name))
		}
	}
	slices.Sort(avatars)
	v["avatars"] = avatars
	v["timezone"] = filled(p.settings["user_timezone"], "Asia/Shanghai")
	choices := make([]row, 0, len(zones))
	for _, name := range zones {
		choices = append(choices, row{"value": name, "label": strings.ReplaceAll(name, "_", " ")})
	}
	v["zones"] = choices
	p.read(func(u *unit) {
		v["currencies"] = p.referenceView(u)["currencies"]
		if v["privacy"] == true {
			return
		}
		v["personalKey"] = trimmed(p.user["api_key"]) != ""
		v["legacyKey"] = truth(v["personalKey"]) && !strings.HasPrefix(trimmed(p.user["api_key"]), "v2:")
		devices := u.rows("SELECT id,device,created_at,expires_at FROM app_access WHERE user_id=? AND expires_at>unixepoch() ORDER BY id DESC", u.uid)
		for _, device := range devices {
			for _, k := range []string{"created_at", "expires_at"} {
				device[k] = time.Unix(int64(integer(device[k])), 0).In(p.now.Location()).Format("2006-01-02 15:04")
			}
		}
		v["appDevices"] = devices
		rows := u.rows("SELECT path FROM uploaded_avatars WHERE user_id=? ORDER BY id", u.uid)
		for _, r := range rows {
			r["name"] = path.Base(str(r["path"]))
		}
		v["uploaded"] = rows
	})
}

func (p *page) saveProfile() {
	p.privateGuard()
	a := p.rowIn
	id := asID(a["main_currency"])
	p.read(func(u *unit) {
		if u.val("SELECT 1 FROM currencies WHERE id=? AND user_id=?", id, u.uid) == nil {
			fail(invalid("Invalid currency."))
		}
	})
	lang := normalizeLang(trimmed(a["language"]))
	tz := trimmed(a["user_timezone"])
	if _, ok := slices.BinarySearch(zones, tz); !ok || lang == "" {
		fail(invalid("Invalid language or time zone."))
	}
	fields := accountData(merge(a, row{"username": p.user["username"]}))
	delete(fields, "username")
	fields["main_currency"] = id
	password := str(a["password"])
	changingEmail := fields["email"] != p.user["email"]
	if password != "" || changingEmail {
		p.confirmAccount(str(a["current_password"]))
	}
	if password != "" {
		if password != str(a["confirm_password"]) {
			fail(invalid(p.t("passwords_dont_match")))
		}
		fields["password"] = passwordHash(password)
	}
	m := &mediaChanges{}
	defer m.close()
	avatar := trimmed(a["avatar"])
	files := p.fileList("profile_pic")
	if len(files) > 1 {
		fail(invalid("Expected one avatar."))
	}
	if len(files) == 1 && files[0].Size > 0 {
		m.root = p.uploadRoot()
		data := readUpload(files[0], 8<<20)
		p.processImage(func() {
			img, _ := readPicture(data, true)
			avatar = logoFolder + m.storePNG("avatars", shrink(img, 256))
		})
	}
	fields["avatar"] = avatar
	var account row
	p.write(func(u *unit) {
		if len(m.created) > 0 {
			u.insert("uploaded_avatars", row{"path": avatar, "user_id": u.uid})
		} else if _, ok := p.app.files["/"+avatar]; !strings.HasPrefix(avatar, "images/avatars/") || !ok {
			if !strings.HasPrefix(avatar, avatarDir) || u.val("SELECT 1 FROM uploaded_avatars WHERE path=? AND user_id=?", avatar, u.uid) == nil {
				fail(invalid("Unknown avatar."))
			}
		}
		if changingEmail {
			if u.val("SELECT 1 FROM user WHERE email=? COLLATE NOCASE AND id<>?", fields["email"], u.uid) != nil {
				fail(invalid(p.t("email_exists")))
			}
			u.exec("DELETE FROM email_verification WHERE user_id=?", u.uid)
		}
		if password != "" || changingEmail {
			u.exec("DELETE FROM password_resets WHERE user_id=?", u.uid)
		}
		u.rebaseCurrency(id)
		if u.edit("user", fields, "id=? AND email=? AND session_version=?", u.uid, p.user["email"], p.user["session_version"]) != 1 {
			fail(fault(409, "account_changed", "The account has changed."))
		}
		u.updateSetting("settings", row{"user_timezone": tz})
		account = u.one("SELECT * FROM user WHERE id=?", u.uid)
	})
	m.commit(p)
	if password != "" && !p.api {
		p.signIn(account, false)
	} else {
		p.setCookie("language", lang, 365*86400, false)
	}
	p.success(row{"message": p.t("user_details_saved"), "reload": true})
}

// Rebase all current rates atomically. Historical payment snapshots keep their
// original currency and exchange rate. The next sync can refresh provider data.
func (u *unit) rebaseCurrency(id int) {
	cur := u.one("SELECT rate FROM currencies WHERE id=? AND user_id=?", id, u.uid)
	if cur == nil {
		fail(invalid("Invalid currency."))
	}
	if integer(u.val("SELECT main_currency FROM user WHERE id=?", u.uid)) == id {
		return
	}
	rate := number(cur["rate"])
	if !positiveRate(rate) {
		fail(invalid("Set a conversion rate first."))
	}
	u.exec("UPDATE currencies SET rate=CASE WHEN id=? THEN 1 ELSE cast(rate AS REAL)/? END WHERE user_id=?", id, rate, u.uid)
	u.exec("DELETE FROM last_exchange_update WHERE user_id=?", u.uid)
}
func (p *page) deleteAvatar() {
	p.privateGuard()
	name := trimmed(p.rowIn["avatar"])
	if path.Base(name) != name || name == "." || name == ".." || strings.ContainsAny(name, "\\\x00") {
		fail(invalid("Invalid avatar."))
	}
	file := avatarDir + name
	p.write(func(u *unit) {
		if u.val("SELECT 1 FROM uploaded_avatars WHERE path=? AND user_id=?", file, u.uid) == nil {
			fail(missing("avatar"))
		}
		if u.val("SELECT 1 FROM user WHERE avatar=?", file) != nil {
			fail(fault(409, "in_use", "Choose another avatar before deleting this one."))
		}
		u.exec("DELETE FROM uploaded_avatars WHERE user_id=? AND path=?", u.uid, file)
	})
	p.unlinkAvatar(file)
	p.success(row{"message": p.t("success")})
}
func (p *page) unlinkAvatar(file string) {
	if !strings.HasPrefix(file, avatarDir) || file != avatarDir+path.Base(file) {
		return
	}
	var used int
	if e := p.app.db.read.QueryRowContext(p.ctx, "SELECT EXISTS(SELECT 1 FROM uploaded_avatars WHERE path=? UNION ALL SELECT 1 FROM user WHERE avatar=?)", file, file).Scan(&used); e != nil || used != 0 {
		return
	}
	root := p.uploadRoot()
	defer root.Close()
	_ = root.Remove(strings.TrimPrefix(file, logoFolder))
}
func (p *page) regenerateKey() {
	p.privateGuard()
	p.confirmAccount(str(p.rowIn["current_password"]))
	if truth(p.rowIn["disable"]) {
		p.write(func(u *unit) {
			u.exec("UPDATE user SET api_key=NULL WHERE id=?", u.uid)
			u.exec("DELETE FROM app_access WHERE user_id=?", u.uid)
		})
		p.success(row{"message": p.t("success"), "apiKey": ""})
		return
	}
	key := randomHex(32)
	p.write(func(u *unit) { u.exec("UPDATE user SET api_key=? WHERE id=?", "v2:"+hashText(key), u.uid) })
	p.success(row{"apiKey": key, "message": p.t("user_details_saved")})
}
func (p *page) exportGuard() {
	if truth(p.settings["screenshot_privacy_mode"]) {
		fail(fault(409, "screenshot_privacy_mode_blocked", p.t("screenshot_privacy_mode_blocked")))
	}
}
func (p *page) deleteSelf() {
	p.privateGuard()
	if p.uid <= 1 || asID(p.rowIn["userId"]) != p.uid {
		fail(fault(403, "forbidden", "Invalid account."))
	}
	p.confirmAccount(str(p.rowIn["current_password"]))
	p.removeAccount(p.uid, false)
	p.setCookie("PHPSESSID", "", -1, true)
	p.setCookie("wallos_login", "", -1, true)
	p.success(row{"message": p.t("success")})
}
func (p *page) removeAccount(uid int, onlyTrashed bool) {
	if uid <= 1 || uid != p.uid && p.uid != 1 {
		fail(fault(403, "forbidden", "Invalid account."))
	}
	var avatars []row
	m := &mediaChanges{root: p.uploadRoot()}
	defer m.close()
	p.write(func(u *unit) {
		acct := u.must("Account", "SELECT account_status FROM user WHERE id=?", uid)
		if onlyTrashed && acct["account_status"] != "trashed" {
			fail(invalid("Move the account to trash first."))
		}
		m.remove = u.rows("SELECT path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE user_id=?", uid)
		avatars = u.rows("SELECT path FROM uploaded_avatars WHERE user_id=?", uid)
		u.eraseAccount(uid)
	})
	m.commit(p)
	for _, file := range avatars {
		p.unlinkAvatar(str(file["path"]))
	}
}
func (u *unit) eraseAccount(uid int) {
	if uid <= 1 {
		fail(invalid("Cannot delete the administrator."))
	}
	u.exec("DELETE FROM agent_rate_limits WHERE bucket IN (SELECT 'key:'||id FROM agent_keys WHERE user_id=?)", uid)
	u.exec("DELETE FROM agent_requests WHERE key_id IN (SELECT id FROM agent_keys WHERE user_id=?)", uid)
	u.exec("DELETE FROM invite_code_usages WHERE used_by_user_id=?", uid)
	for _, table := range strings.Fields(`agent_audit agent_keys login_tokens calendar_tokens web_sessions subscription_bulk_requests subscription_paid_actions subscription_payment_records subscription_price_rules subscription_uploaded_images subscriptions subscription_pages settings fixer custom_colors categories household payment_methods notification_settings last_exchange_update email_verification password_resets custom_css_style totp total_yearly_cost ai_recommendations ai_settings uploaded_avatars request_logs push_subscriptions`) {
		u.exec("DELETE FROM "+ident(table)+" WHERE user_id=?", uid)
	}
	for _, kind := range noticeKinds {
		u.exec("DELETE FROM "+ident(kind+"_notifications")+" WHERE user_id=?", uid)
	}
	u.exec("DELETE FROM user WHERE id=?", uid)
	u.exec("DELETE FROM currencies WHERE user_id=?", uid)
}

func (p *page) revokeApp() {
	p.privateGuard()
	id := asID(p.rowIn["id"])
	p.write(func(u *unit) {
		u.owned("app_access", id)
		u.exec("DELETE FROM app_access WHERE id=? AND user_id=?", id, u.uid)
	})
	p.success(row{"message": p.t("success")})
}
