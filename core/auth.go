package main

import (
	_ "embed"
	"encoding/json"
	"net/url"
	"regexp"
	"strings"
	"time"
	"unicode/utf8"

	"golang.org/x/crypto/bcrypt"
)

//go:embed defaults.json
var defaultData []byte
var defaults map[string]map[string][]row

func init() {
	if e := json.Unmarshal(defaultData, &defaults); e != nil {
		panic(e)
	}
}
func seedRows(lang, kind string) []row {
	if defaults[lang] == nil {
		lang = "en"
	}
	return defaults[lang][kind]
}

var passwordSlots = make(chan struct{}, 4)
var dummyHash = []byte("$2a$11$1cMToOJQlLOmQWhvj.Af7OHYcV7Y9KEyqVUk9vp5AbOEDoTjvMlrC")

func passwordSlot() func() {
	select {
	case passwordSlots <- struct{}{}:
		return func() { <-passwordSlots }
	default:
		fail(fault(429, "busy", "Too many concurrent sign-in attempts."))
	}
	return nil
}
func passwordHash(value string) string {
	if len(value) < 8 || len(value) > 72 || strings.ContainsRune(value, 0) {
		fail(invalid("Password must contain 8–72 UTF-8 bytes."))
	}
	defer passwordSlot()()
	b, e := bcrypt.GenerateFromPassword([]byte(value), 11)
	fail(e)
	return string(b)
}
func matchesPassword(hash, value string) bool {
	if len(value) > 4096 || value == "" {
		return false
	}
	defer passwordSlot()()
	if len(hash) != 60 {
		_ = bcrypt.CompareHashAndPassword(dummyHash, []byte(value))
		return false
	}
	// Legacy bcrypt hashes were created with the first 72 bytes.
	if len(value) > 72 {
		value = value[:72]
	}
	return bcrypt.CompareHashAndPassword([]byte(hash), []byte(value)) == nil
}
func (p *page) loginRate(username string, mode string) {
	ip := p.app.client(p.r)
	username = strings.ToLower(strings.TrimSpace(username))
	if len(username) > 240 {
		username = ""
	}
	limit := integer(p.admin["login_rate_limit_max_attempts"])
	if limit < 1 {
		limit = 10
	}
	block := integer(p.admin["login_rate_limit_block_minutes"])
	if block < 1 {
		block = 15
	}
	fail(p.app.db.with(p.ctx, 0, mode != "check", func(u *unit) {
		switch mode {
		case "check":
			if u.val("SELECT 1 FROM login_attempts WHERE blocked_until>datetime('now') AND (ip_address=? OR username=? AND username!='') LIMIT 1", ip, username) != nil {
				fail(fault(429, "rate_limit", p.t("login_rate_limited", "Too many attempts. Please try again later.")))
			}
		case "success":
			u.exec("DELETE FROM login_attempts WHERE username=? AND ip_address=?", username, ip)
		case "failure":
			n := integer(u.val("SELECT count(*) FROM login_attempts WHERE attempted_at>=datetime('now','-15 minutes') AND success=0 AND (ip_address=? OR username=? AND username!='')", ip, username))
			until := ""
			if n+1 >= limit {
				until = time.Now().UTC().Add(time.Duration(min(block, 1440)) * time.Minute).Format(time.DateTime)
			}
			u.insert("login_attempts", row{"ip_address": ip, "username": username, "success": 0, "blocked_until": until})
		}
	}))
}
func (p *page) confirmAccount(pass string) {
	if enabled("DEMO_MODE", false) {
		fail(fault(403, "demo", "Unavailable in demo mode."))
	}
	if p.recentOIDC() {
		return
	}
	name := str(p.user["username"])
	p.loginRate(name, "check")
	if !matchesPassword(str(p.user["password"]), pass) {
		if pass != "" {
			p.loginRate(name, "failure")
		}
		fail(fault(403, "password_required", p.t("account_confirm_required")))
	}
	p.loginRate(name, "success")
}
func (p *page) recentOIDC() bool {
	if trimmed(p.user["oidc_sub"]) == "" || p.session == "" {
		return false
	}
	var n int
	e := p.app.db.read.QueryRowContext(p.ctx, "SELECT count(*) FROM auth_challenges WHERE digest=? AND purpose='oidc-confirmed' AND expires_at>unixepoch()", hashText("oidc-confirmed:"+p.session)).Scan(&n)
	return e == nil && n > 0
}
func (u *unit) challenge(purpose, token string, data row, ttl int) {
	u.exec(`INSERT INTO auth_challenges(digest,purpose,payload,expires_at) VALUES(?,?,?,unixepoch()+?)
  ON CONFLICT(digest) DO UPDATE SET purpose=excluded.purpose,payload=excluded.payload,expires_at=excluded.expires_at`, hashText(purpose+":"+token), purpose, compact(data), ttl)
}
func (u *unit) challengeData(purpose, token string, consume bool) row {
	if token == "" {
		return nil
	}
	key := hashText(purpose + ":" + token)
	v := u.val("SELECT payload FROM auth_challenges WHERE digest=? AND purpose=? AND expires_at>unixepoch()", key, purpose)
	if v == nil {
		return nil
	}
	if consume {
		u.exec("DELETE FROM auth_challenges WHERE digest=?", key)
	}
	r, e := readJSON([]byte(str(v)))
	fail(e)
	return obj(r)
}
func (p *page) credentials(input row) row {
	name := trimmed(input["username"])
	if p.passwordDisabled() {
		fail(fault(403, "login_disabled", p.t("login_disabled")))
	}
	p.loginRate(name, "check")
	var user row
	var verify bool
	fail(p.app.db.with(p.ctx, 0, false, func(u *unit) {
		user = u.one("SELECT * FROM user WHERE username=? LIMIT 1", name)
		if user != nil {
			verify = u.val("SELECT 1 FROM email_verification WHERE user_id=? LIMIT 1", user["id"]) != nil
		}
	}))
	if !matchesPassword(str(user["password"]), str(input["password"])) || user == nil {
		p.loginRate(name, "failure")
		fail(fault(401, "login_failed", p.t("login_failed")))
	}
	if user["account_status"] != "active" {
		fail(fault(403, "account_trashed", p.t("account_trashed", "This account is in the recycle bin. Contact your administrator.")))
	}
	if verify {
		fail(fault(403, "unverified", p.t("email_verification_required", "Verify your email address to sign in.")))
	}
	if !truth(user["totp_enabled"]) {
		p.loginRate(name, "success")
	}
	return user
}
func (p *page) passwordDisabled() bool {
	if !truth(coalesce(p.app.oidcManaged["enabled"], p.admin["oidc_oauth_enabled"])) {
		return false
	}
	c, _ := p.identityProvider()
	return truth(c["password_login_disabled"])
}
func (p *page) login(input row) {
	user := p.credentials(input)
	remember := truth(input["remember"])
	if truth(user["totp_enabled"]) {
		token := randomHex(32)
		fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
			u.challenge("login", token, row{"id": user["id"], "version": user["session_version"], "remember": remember}, 300)
		}))
		p.setCookie("wallos_challenge", token, 300, true)
		p.redirect("/totp.php")
		return
	}
	p.signIn(user, remember)
	p.redirect("/index.php")
}

var badUsername = regexp.MustCompile(`[[:cntrl:]|/\\<>"']`)

func accountData(input row) row {
	username, email := trimmed(input["username"]), trimmed(input["email"])
	if username == "" || len(username) > 100 || badUsername.MatchString(username) || !utf8.ValidString(username) {
		fail(invalid("Invalid username."))
	}
	if !validEmail(email) {
		fail(invalid("Invalid email."))
	}
	lang := normalizeLang(trimmed(input["language"]))
	if lang == "" {
		lang = "en"
	}
	first, last := trimmed(input["firstname"]), trimmed(input["lastname"])
	if len(first) > 150 || len(last) > 150 {
		fail(invalid("Name is too long."))
	}
	return row{"email": email, "username": username, "firstname": stored(first), "lastname": stored(last), "language": lang, "avatar": "images/avatars/0.svg"}
}
func (u *unit) createAccount(input row, hash, source string) row {
	fields := accountData(input)
	admin := u.must("Configuration", "SELECT * FROM admin LIMIT 1")
	uid := integer(u.val("SELECT high_water_mark+1 FROM account_counters WHERE id=1"))
	if uid < 1 {
		fail(invalid("Account sequence unavailable."))
	}
	if source == "public" && uid > 1 && !truth(admin["registrations_open"]) {
		fail(fault(403, "registration_closed", "Registration is closed."))
	}
	if uid > 1 && source != "admin" && integer(admin["max_users"]) > 0 && integer(u.val("SELECT count(*) FROM user WHERE account_status='active'")) >= integer(admin["max_users"]) {
		fail(fault(403, "registration_closed", "Account limit reached."))
	}
	if u.val("SELECT 1 FROM user WHERE username=? COLLATE NOCASE OR email=? COLLATE NOCASE LIMIT 1", fields["username"], fields["email"]) != nil {
		fail(invalid("Username or email is already in use."))
	}
	if source == "public" && uid > 1 && truth(admin["invite_only_registration"]) {
		invite := u.one("SELECT id FROM invite_codes WHERE code=? AND deleted=0 AND (max_uses=0 OR uses_count<max_uses) LIMIT 1", trimmed(input["invite_code"]))
		if invite == nil {
			fail(invalid("Invalid or exhausted invitation."))
		}
		u.exec("UPDATE invite_codes SET uses_count=uses_count+1 WHERE id=?", invite["id"])
		u.insert("invite_code_usages", row{"invite_code_id": invite["id"], "used_by_user_id": uid, "used_by_username": fields["username"], "used_by_email": fields["email"]})
	}
	lang := str(fields["language"])
	code := strings.ToUpper(trimmed(input["main_currency"]))
	for _, kind := range []string{"currencies", "categories", "payment_methods"} {
		for i, item := range seedRows(lang, kind) {
			r := row{"name": stored(item["name"]), "user_id": uid}
			if kind == "currencies" {
				r["symbol"] = stored(item["symbol"])
				r["code"] = item["code"]
				r["rate"] = "1"
			} else {
				r["order"] = i + 1
			}
			if kind == "payment_methods" {
				r["icon"] = item["icon"]
				r["enabled"] = 1
			}
			if uid == 1 && u.edit(kind, r, "id=? AND user_id=1", integer(item["id"])) > 0 {
				continue
			}
			u.insert(kind, r)
		}
	}
	currency := integer(u.val("SELECT id FROM currencies WHERE user_id=? ORDER BY code=? DESC,id LIMIT 1", uid, code))
	fields["id"] = uid
	fields["password"] = hash
	fields["main_currency"] = currency
	// New users opt in by generating a non-recoverable API credential in their profile.
	fields["api_key"] = nil
	if source == "oidc" {
		fields["oidc_sub"] = input["oidc_sub"]
	}
	u.insert("user", fields)
	u.insert("household", row{"name": stored(coalesce(fields["username"], fields["firstname"])), "user_id": uid})
	if u.val("SELECT 1 FROM settings WHERE user_id=?", uid) == nil {
		u.insert("settings", row{"user_id": uid, "remove_background": 1, "user_timezone": "Asia/Shanghai", "decorative_background": 1, "dynamic_wallpaper_blur": 1, "page_transition_enabled": 1, "page_transition_style": "bluearchive_theme", "subscription_display_columns": 1, "subscription_value_visibility": `{"metrics":true,"payment_records":true}`})
	} else {
		// Fresh storage seeds first-account settings before the first registration.
		u.exec("UPDATE settings SET remove_background=1 WHERE user_id=?", uid)
	}
	user := u.must("Account", "SELECT * FROM user WHERE id=?", uid)
	if uid > 1 && truth(admin["require_email_verification"]) && source == "public" {
		u.insert("email_verification", row{"email": fields["email"], "token": randomHex(32), "user_id": uid, "email_sent": 0})
		user["verification"] = true
	}
	return user
}
func (p *page) register(input row) row {
	if str(input["password"]) != str(input["confirm_password"]) {
		fail(invalid(p.t("passwords_dont_match")))
	}
	accountData(input)
	hash := passwordHash(str(input["password"]))
	var user row
	fail(p.app.db.with(p.ctx, 0, true, func(u *unit) { user = u.createAccount(input, hash, "public") }))
	return user
}
func (p *page) resetPassword(input row) {
	email, token := trimmed(input["email"]), str(input["token"])
	if !validEmail(email) {
		fail(invalid("Invalid email."))
	}
	if token == "" {
		fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
			r := u.one("SELECT id,email FROM user WHERE email=? COLLATE NOCASE AND account_status='active'", email)
			if r == nil || u.val("SELECT 1 FROM password_resets WHERE user_id=? AND created_at>=datetime('now','-5 minutes') LIMIT 1", r["id"]) != nil {
				return
			}
			u.exec("DELETE FROM password_resets WHERE user_id=?", r["id"])
			u.insert("password_resets", row{"user_id": r["id"], "email": r["email"], "token": randomHex(32), "email_sent": 0})
		}))
		return
	}
	if str(input["password"]) != str(input["confirm_password"]) {
		fail(invalid(p.t("passwords_dont_match")))
	}
	// Unsent mail and old installations hold a raw token. After delivery only
	// its digest remains. Never accept the digest itself as a reset link.
	const lookup = `SELECT u.id FROM password_resets r JOIN user u ON u.id=r.user_id AND u.email=r.email
   WHERE u.account_status='active' AND r.token IN (?,?) AND r.email=? AND r.created_at>datetime('now','-1 hour')`
	expiredLink := invalid("Invalid or expired link.")
	if len(token) > 256 || strings.HasPrefix(token, "sha256:") {
		fail(expiredLink)
	}
	digest := "sha256:" + hashText(token)
	// Reject invalid links before bcrypt. Recheck under the write lock so
	// two requests cannot redeem a link while the hash is being calculated.
	var uid int
	fail(p.app.db.with(p.ctx, 0, false, func(u *unit) { uid = integer(u.val(lookup, token, digest, email)) }))
	if uid == 0 {
		fail(expiredLink)
	}
	hash := passwordHash(str(input["password"]))
	fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
		if integer(u.val(lookup, token, digest, email)) != uid {
			fail(expiredLink)
		}
		u.exec("UPDATE user SET password=? WHERE id=?", hash, uid)
		u.exec("DELETE FROM password_resets WHERE user_id=?", uid)
	}))
}
func (p *page) public() bool {
	if p.path == "manifest" || p.path == "manifest.json" {
		p.manifest()
		return true
	}
	if p.get() && p.r.URL.Query().Has("code") && p.r.URL.Query().Has("state") || strings.HasPrefix(p.path, "includes/oidc/") || strings.HasPrefix(p.path, "oidc/") {
		p.oidc()
		return true
	}
	switch p.path {
	case "login", "registration", "totp", "passwordreset", "verifyemail":
	default:
		return false
	}
	if p.uid > 0 && p.path != "verifyemail" {
		p.redirect("/index.php")
		return true
	}
	if !truth(p.admin["installed"]) && p.path != "registration" {
		p.redirect("/registration.php")
		return true
	}
	if p.path == "login" && p.get() && truth(p.admin["login_disabled"]) && p.localLogin() && !truth(p.admin["registrations_open"]) && !truth(p.admin["oidc_oauth_enabled"]) {
		var account row
		p.read(func(u *unit) {
			account = u.one("SELECT * FROM user WHERE id=1 AND account_status='active' AND totp_enabled=0 AND (SELECT count(*) FROM user)=1")
		})
		if account != nil {
			p.signIn(account, false)
			p.redirect("/index.php")
			return true
		}
	}
	if p.path == "passwordreset" && p.passwordDisabled() {
		p.redirect("/login.php")
		return true
	}
	if p.path == "registration" && truth(p.admin["installed"]) && (!truth(p.admin["registrations_open"]) || p.passwordDisabled()) {
		p.redirect("/login.php")
		return true
	}
	p.w.Header().Set("Referrer-Policy", "origin")
	query := p.r.URL.Query()
	msg := ""
	if p.path == "verifyemail" {
		token, email := query.Get("token"), query.Get("email")
		var count int64
		if len(token) > 0 && len(token) <= 256 && !strings.HasPrefix(token, "sha256:") && email != "" {
			fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
				n, e := u.exec("DELETE FROM email_verification WHERE token IN (?,?) AND email=? AND user_id IN (SELECT id FROM user WHERE email=?)", token, "sha256:"+hashText(token), email, email).RowsAffected()
				fail(e)
				count = n
			}))
		}
		p.redirect("/login.php?validated=" + str(count == 1))
		return true
	}
	if p.path == "totp" && p.cookie("wallos_challenge") == "" {
		p.redirect("/login.php")
		return true
	}
	if !p.get() {
		p.checkOrigin()
		p.parse(128 << 10)
		e := capture(func() {
			switch p.path {
			case "login":
				p.login(p.rowIn)
			case "registration":
				user := p.register(p.rowIn)
				p.redirect("/login.php?registered=true&requireValidation=" + url.QueryEscape(str(user["verification"] == true)))
			case "totp":
				p.verifyLogin(str(p.rowIn["one-time-code"]))
			case "passwordreset":
				p.resetPassword(p.rowIn)
				if trimmed(p.rowIn["token"]) != "" {
					p.redirect("/login.php?reset=true")
				} else {
					p.redirect("/passwordreset.php?sent=true")
				}
			}
		})
		if e == nil {
			return true
		}
		msg = explain(e).Message
	}
	p.publicView(msg)
	return true
}
