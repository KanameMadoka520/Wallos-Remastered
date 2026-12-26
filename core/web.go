package main

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http"
	"net/url"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"time"
)

// A page belongs to a single HTTP request. Database units are opened only for
// the read or write itself. Template rendering and networking happen outside.
type page struct {
	boundKey                     string
	app                          *application
	w                            http.ResponseWriter
	r                            *http.Request
	ctx                          context.Context
	path                         string
	uid                          int
	csrf, session, lang          string
	user, settings, admin, rowIn row
	form                         url.Values
	now                          time.Time
	api                          bool
}

// Never turn missing assets or private file paths into a login redirect.
// OIDC permits a configured callback URL, verified by p.oidc before use.
var endpointPath = regexp.MustCompile(`^endpoints/(?:subscriptionpages|(?:admin|agent|ai|categories|client|cronjobs|currency|db|household|logos|media|notifications|payments|settings|subscription|subscriptions|user)/[a-z0-9_]{1,60})$`)

func browserRoute(name string) bool {
	switch name {
	case "index", "admin", "settings", "profile", "calendar", "stats", "agent", "subscriptions", "about", "logos", "custom.css",
		"login", "logout", "totp", "passwordreset", "verifyemail", "registration", "app_login", "manifest", "manifest.json",
		"oidc/login", "includes/oidc/oidc_login":
		return true
	}
	return strings.HasPrefix(name, "api/") || endpointPath.MatchString(name)
}
func (app *application) web(w http.ResponseWriter, r *http.Request) {
	if app.asset(w, r) {
		return
	}
	path := strings.TrimPrefix(r.URL.Path, "/")
	if path == "" {
		path = "index"
	} else {
		path = strings.TrimSuffix(path, ".php")
	}
	if !browserRoute(path) && !(r.Method == "GET" && r.URL.Query().Has("code") && r.URL.Query().Has("state")) {
		http.NotFound(w, r)
		return
	}
	sw := &statusWriter{ResponseWriter: w}
	p := &page{app: app, w: sw, r: r, ctx: r.Context(), path: path, now: time.Now(), lang: "zh_cn"}
	start := time.Now()
	e := capture(func() { p.route() })
	if r.MultipartForm != nil {
		_ = r.MultipartForm.RemoveAll()
	}
	if e != nil {
		p.error(e)
	}
	p.logActivity(start, sw.code, e)
}
func (p *page) error(e error) {
	pr := explain(e)
	retryHeader(p.w, pr.Status)
	v := row{"success": false, "status": "Error", "code": pr.Code, "message": pr.Message, "error": pr.Message}
	if p.api {
		v["title"] = pr.Message
	}
	var modelErr *modelFailure
	if errors.As(e, &modelErr) {
		v["provider_status"] = modelErr.status
	}
	if p.path == "endpoints/agent/keys" {
		v["error"] = pr
	}
	if pr.Code == "session_expired" {
		v["session_expired"] = true
		v["redirect"] = "login.php"
	}
	respond(p.w, pr.Status, v)
}
func (p *page) json(v any) {
	if p.get() {
		switch p.path {
		case "endpoints/subscriptions/get", "endpoints/subscription/getcalendar", "endpoints/subscription/paymenthistory", "endpoints/admin/accesslogs", "endpoints/admin/securityanomalies", "api/subscriptions/get_subscriptions", "api/subscriptions/get_subscription":
			// The client parses application/json, never an inline script. Preserve
			// the already escaped HTML in the list fragment without escaping twice.
			var buf bytes.Buffer
			enc := json.NewEncoder(&buf)
			enc.SetEscapeHTML(false)
			fail(enc.Encode(v))
			p.w.Header().Set("Content-Type", "application/json; charset=utf-8")
			p.writeBody(buf.Bytes(), true)
			return
		}
	}
	respond(p.w, 200, v)
}
func (p *page) success(data row) {
	header := row{"success": true, "status": "Success"}
	if p.api {
		header["title"] = "Success"
		header["notes"] = []string{}
	}
	p.json(merge(header, data))
}
func (p *page) redirect(location string) { http.Redirect(p.w, p.r, location, http.StatusSeeOther) }
func (p *page) secure() bool {
	if strings.HasPrefix(p.app.publicURL, "https://") || p.r.TLS != nil {
		return true
	}
	return p.app.trusted(remote(p.r)) && strings.EqualFold(p.r.Header.Get("X-Forwarded-Proto"), "https")
}
func (p *page) setCookie(name, value string, seconds int, private bool) {
	if p.api {
		return
	}
	ck := &http.Cookie{Name: name, Value: value, Path: "/", HttpOnly: private, Secure: p.secure(), SameSite: http.SameSiteLaxMode, MaxAge: seconds}
	if seconds > 0 {
		ck.Expires = time.Now().Add(time.Duration(seconds) * time.Second)
	} else if seconds < 0 {
		ck.Expires = time.Unix(1, 0)
	}
	http.SetCookie(p.w, ck)
}
func (p *page) cookie(name string) string {
	if p.api {
		return ""
	}
	if c, e := p.r.Cookie(name); e == nil {
		return c.Value
	}
	return ""
}
func sameOrigin(origin, base string) bool {
	a, e := url.Parse(origin)
	if e != nil || a.User != nil {
		return false
	}
	b, e := url.Parse(base)
	return e == nil && strings.EqualFold(a.Scheme, b.Scheme) && strings.EqualFold(a.Host, b.Host)
}
func (p *page) base() string {
	if p.app.publicURL != "" {
		return p.app.publicURL
	}
	protocol := "http://"
	if p.secure() {
		protocol = "https://"
	}
	return protocol + p.r.Host
}
func (p *page) checkOrigin() {
	if v := p.r.Header.Get("Sec-Fetch-Site"); v == "cross-site" {
		fail(fault(403, "origin_forbidden", "Cross-site changes are blocked."))
	}
	if v := p.r.Header.Get("Origin"); v != "" && !sameOrigin(v, p.base()) {
		fail(fault(403, "origin_forbidden", "Unexpected origin."))
	}
}
func (p *page) requireCSRF() {
	p.checkOrigin()
	token := p.r.Header.Get("X-CSRF-Token")
	if token == "" {
		token = str(p.rowIn["csrf_token"])
	}
	if p.csrf == "" || !same(token, p.csrf) {
		fail(fault(400, "invalid_csrf", "Invalid CSRF token"))
	}
}
func (p *page) requireAdmin() {
	if p.uid != 1 {
		fail(fault(403, "forbidden", "Administrator access required."))
	}
}
func (p *page) requirePost() {
	if p.r.Method != "POST" {
		p.w.Header().Set("Allow", "POST")
		fail(fault(405, "invalid_request_method", "Use POST."))
	}
}
func (p *page) get() bool { return p.r.Method == "GET" || p.r.Method == "HEAD" }
func (p *page) parse(limit int64) {
	p.form = url.Values{}
	p.rowIn = row{}
	if p.get() {
		p.form = p.r.URL.Query()
	} else {
		p.r.Body = http.MaxBytesReader(p.w, p.r.Body, limit)
		switch mediaType(p.r) {
		case "application/json":
			b, e := bodyBytes(p.r, limit)
			fail(e)
			value, e := readJSON(b)
			if e != nil || obj(value) == nil {
				fail(invalid("Expected a JSON object."))
			}
			p.rowIn = obj(value)
			return
		case "multipart/form-data":
			if e := p.r.ParseMultipartForm(4 << 20); e != nil {
				fail(invalid("Invalid or oversized upload."))
			}
		case "application/x-www-form-urlencoded", "":
			if e := p.r.ParseForm(); e != nil {
				fail(invalid("Invalid request body."))
			}
		default:
			fail(fault(415, "unsupported_media_type", "Unsupported Content-Type."))
		}
		p.form = p.r.PostForm
	}
	for k, values := range p.form {
		if strings.HasSuffix(k, "[]") || len(values) > 1 {
			list := []any{}
			for _, v := range values {
				list = append(list, v)
			}
			p.rowIn[strings.TrimSuffix(k, "[]")] = list
		} else if len(values) == 1 {
			p.rowIn[k] = values[0]
		}
	}
}
func (p *page) route() {
	if !p.get() && p.r.Method != "POST" {
		fail(fault(405, "invalid_request_method", "Choose GET or POST."))
	}
	if p.path == "api/subscriptions/get_ical_feed" {
		p.calendarFeed()
		return
	}
	if strings.HasPrefix(p.path, "api/") {
		p.mobile()
		return
	}
	p.load()
	if p.path == "app_login" {
		p.appConsent()
		return
	}
	if p.path == "index" && p.uid > 0 && p.get() && p.cookie("wallos_app") != "" && !p.r.URL.Query().Has("code") {
		p.redirect("/app_login.php")
		return
	}
	if enabled("DEMO_MODE", false) && demoRestricted(p.path, p.get(), truth(p.admin["installed"])) {
		fail(fault(403, "demo", "Unavailable in demo mode."))
	}
	if p.path == "endpoints/db/import" {
		p.bootstrapRestore()
		return
	}
	if p.public() {
		return
	}
	endpoint := strings.HasPrefix(p.path, "endpoints/")
	if p.uid == 0 {
		if endpoint {
			fail(expired())
		}
		if p.admin["installed"] == false {
			p.redirect("/registration.php")
			return
		}
		p.redirect("/login.php")
		return
	}
	if p.path == "endpoints/db/restore" || p.path == "endpoints/db/backup" || p.path == "admin" || strings.HasPrefix(p.path, "endpoints/admin/") {
		p.requireAdmin()
	}
	p.charge("backend_request", 1, 0)
	if p.path == "logout" {
		p.logout()
		return
	}
	if !p.get() || endpoint {
		if !slices.Contains(readEndpoints, p.path) {
			p.requirePost()
		}
		limit := int64(4 << 20)
		if mediaType(p.r) == "multipart/form-data" {
			if slices.Contains(uploadEndpoints, p.path) {
				limit = 128 << 20
			}
			if p.path == "endpoints/db/restore" {
				limit = 1 << 30
			}
		}
		p.parse(limit)
		if !p.get() {
			p.requireCSRF()
			if p.path == "endpoints/subscription/add" {
				p.chargeUploads()
			}
		}
	}
	if !endpoint {
		p.renderPage()
		return
	}
	p.endpoint()
}

var readEndpoints = []string{
	"endpoints/subscriptionpages",
	"endpoints/subscription/get", "endpoints/subscription/getcalendar", "endpoints/subscription/exportcalendar",
	"endpoints/subscription/paymenthistory", "endpoints/subscriptions/get", "endpoints/subscriptions/export",
	"endpoints/media/subscriptionimage", "endpoints/user/export_uploaded_images", "endpoints/admin/downloadbackup",
	"endpoints/admin/backupstatus", "endpoints/admin/runtimeobservability", "endpoints/admin/accesslogs",
	"endpoints/admin/securityanomalies", "endpoints/payments/get", "endpoints/logos/search", "endpoints/payments/search",
}
var uploadEndpoints = []string{"endpoints/subscription/add", "endpoints/user/save_user", "endpoints/db/import", "endpoints/user/import_data", "endpoints/payments/add"}

func expired() *problem {
	return fault(401, "session_expired", "Your session expired. Please sign in again.")
}
func truth(v any) bool {
	switch strings.ToLower(trimmed(v)) {
	case "1", "true", "on", "yes", "enabled":
		return true
	}
	return false
}
func strictInt(v any, minN, maxN int) int {
	n, e := strconv.Atoi(trimmed(v))
	if e != nil || n < minN || n > maxN {
		fail(invalid("Invalid integer."))
	}
	return n
}
func asID(v any) int { return strictInt(v, 1, 1<<53-1) }
func asIDs(v any) []int {
	ids := []int{}
	if x, ok := v.(string); ok {
		if x == "" {
			return ids
		}
		if strings.HasPrefix(x, "[") {
			res, e := readJSON([]byte(x))
			if e != nil {
				fail(invalid("Invalid list."))
			}
			v = res
		} else {
			for _, part := range strings.Split(x, ",") {
				ids = append(ids, asID(part))
			}
			return ids
		}
	}
	for _, item := range array(v) {
		ids = append(ids, asID(item))
	}
	return ids
}
func (p *page) with(write bool, fn func(*unit)) {
	fail(p.app.db.with(p.ctx, p.uid, write, func(u *unit) {
		u.now = p.now
		if p.uid > 0 {
			// Revalidate inside the mutation transaction. An account lock, credential
			// change or logout wins even if the request was already waiting to write.
			if !p.api {
				if u.val(`SELECT 1 FROM web_sessions w JOIN user a ON a.id=w.user_id WHERE a.id=? AND w.digest=?
     AND a.account_status='active' AND a.session_version=w.session_version AND w.expires_at>unixepoch()`, p.uid, p.session) == nil {
					fail(expired())
				}
			} else if p.boundKey != "" {
				account := u.mobileAccount(p.boundKey)
				if integer(account["id"]) != p.uid || account["session_version"] != p.user["session_version"] {
					fail(expired())
				}
			} else if u.val("SELECT 1 FROM user WHERE id=? AND session_version=? AND account_status='active'", p.uid, p.user["session_version"]) == nil {
				fail(expired())
			}
		}
		fn(u)
	}))
}
func (p *page) read(fn func(*unit))  { p.with(false, fn) }
func (p *page) write(fn func(*unit)) { p.with(true, fn) }
func (p *page) load() {
	db := p.app.db.read
	var e error
	p.admin, e = first(p.ctx, db, "SELECT *,EXISTS(SELECT 1 FROM user) AS installed FROM admin LIMIT 1")
	fail(e)
	if v, ok := p.app.oidcManaged["enabled"]; ok {
		p.admin["oidc_oauth_enabled"] = v
	}
	p.admin["installed"] = integer(p.admin["installed"]) == 1
	if raw := p.cookie("PHPSESSID"); len(raw) > 0 && len(raw) <= 192 {
		p.session = hashText(raw)
		p.user, e = first(p.ctx, db, `SELECT u.*,w.csrf,w.expires_at AS session_expires_at,w.created_at AS session_created_at
   FROM web_sessions w JOIN user u ON u.id=w.user_id AND u.session_version=w.session_version
   WHERE w.digest=? AND w.expires_at>unixepoch() AND u.account_status='active'`, p.session)
		if e != nil && !errors.Is(e, sql.ErrNoRows) {
			fail(e)
		}
		if p.user != nil {
			p.csrf = str(p.user["csrf"])
		}
	}
	if p.user == nil && p.get() && !strings.HasPrefix(p.path, "endpoints/") {
		p.resumeLogin()
	}
	if p.user != nil {
		p.uid = integer(p.user["id"])
		p.settings, e = first(p.ctx, db, "SELECT * FROM settings WHERE user_id=? ORDER BY rowid LIMIT 1", p.uid)
		if e != nil && !errors.Is(e, sql.ErrNoRows) {
			fail(e)
		}
		p.now = p.now.In(zone(filled(p.settings["user_timezone"], "Asia/Shanghai")))
	}
	p.language()
}

const sessionAge = 30 * 24 * 60 * 60

var token64 = regexp.MustCompile("^[a-f0-9]{64}$")

func (p *page) resumeLogin() {
	raw, e := url.QueryUnescape(p.cookie("wallos_login"))
	if e != nil || raw == "" {
		return
	}
	parts := strings.SplitN(raw, "|", 3)
	if len(parts) != 3 || !token64.MatchString(parts[1]) {
		return
	}
	var sid string
	fail(p.app.db.with(p.ctx, 0, true, func(u *unit) {
		account := u.one(`SELECT a.*,unixepoch(l.timestamp)+2592000 AS login_expiry FROM user a JOIN login_tokens l ON a.id=l.user_id
   WHERE a.username=? AND a.account_status='active' AND l.token IN (?,?) AND l.timestamp>datetime('now','-30 days')
   AND l.timestamp<=CURRENT_TIMESTAMP LIMIT 1`, parts[0], parts[1], "v2:"+hashText(parts[1]))
		if account == nil {
			return
		}
		p.user = account
		p.syncBrowser(u, integer(account["id"]))
		sid, p.csrf = u.startSession(account, integer(account["login_expiry"]))
		p.session = hashText(sid)
		u.exec("UPDATE login_tokens SET token=? WHERE user_id=? AND token=?", "v2:"+hashText(parts[1]), account["id"], parts[1])
	}))
	if sid != "" {
		p.setCookie("PHPSESSID", sid, max(1, integer(p.user["login_expiry"])-int(time.Now().Unix())), true)
	} else {
		p.setCookie("wallos_login", "", -1, true)
	}
}
func (u *unit) startSession(account row, expiry int) (string, string) {
	sid, csrf := randomHex(32), randomHex(32)
	u.insert("web_sessions", row{"digest": hashText(sid), "user_id": account["id"], "session_version": account["session_version"], "csrf": csrf, "expires_at": expiry, "created_at": time.Now().Unix()})
	return sid, csrf
}
func (p *page) signIn(user row, remember bool) {
	var sid, token string
	fail(p.app.db.with(p.ctx, integer(user["id"]), true, func(u *unit) {
		account := u.one("SELECT * FROM user WHERE id=? AND account_status='active' AND session_version=?", user["id"], user["session_version"])
		if account == nil {
			fail(expired())
		}
		if p.session != "" {
			u.exec("DELETE FROM web_sessions WHERE digest=?", p.session)
		}
		p.syncBrowser(u, integer(account["id"]))
		sid, p.csrf = u.startSession(account, int(time.Now().Unix())+sessionAge)
		if remember {
			token = randomHex(32)
			u.insert("login_tokens", row{"user_id": account["id"], "token": "v2:" + hashText(token)})
		}
		p.user = account
	}))
	p.uid = integer(p.user["id"])
	p.session = hashText(sid)
	lifetime := 0
	if remember {
		lifetime = sessionAge
	}
	p.setCookie("PHPSESSID", sid, lifetime, true)
	if remember {
		p.setCookie("wallos_login", url.QueryEscape(str(p.user["username"])+"|"+token+"|"+str(p.user["main_currency"])), sessionAge, true)
	} else {
		p.setCookie("wallos_login", "", -1, true)
	}
	p.setCookie("language", filled(p.user["language"], "zh_cn"), 365*86400, false)
}
func (p *page) logout() {
	if !p.get() {
		p.parse(8192)
		p.requireCSRF()
	} else {
		p.checkOrigin()
	}
	redirect := "/login.php"
	p.write(func(u *unit) {
		if u.challengeData("oidc-session", p.session, true) != nil {
			cfg := p.app.provider(u)
			if link := str(cfg["logout_url"]); truth(cfg["enabled"]) && webURL(link) {
				redirect = link
			}
			u.challengeData("oidc-confirmed", p.session, true)
		}
		p.syncBrowser(u, 0)
		u.exec("DELETE FROM web_sessions WHERE digest=?", p.session)
		raw, _ := url.QueryUnescape(p.cookie("wallos_login"))
		parts := strings.SplitN(raw, "|", 3)
		if len(parts) == 3 {
			u.exec("DELETE FROM login_tokens WHERE user_id=? AND token IN (?,?)", p.uid, parts[1], "v2:"+hashText(parts[1]))
		}
	})
	p.setCookie("wallos_push_device", "", -1, true)
	p.setCookie("PHPSESSID", "", -1, true)
	p.setCookie("wallos_login", "", -1, true)
	p.redirect(redirect)
}

func (p *page) chargeUploads() {
	if p.r.MultipartForm == nil {
		return
	}
	var count int
	var size int64
	for _, files := range p.r.MultipartForm.File {
		for _, f := range files {
			count++
			size += f.Size
		}
	}
	p.charge("image_upload", count, size)
}

// A public demo may exercise subscription CRUD, but cannot change credentials,
// contact services, export confidential data or lock out the next visitor.
func demoRestricted(route string, read, installed bool) bool {
	for _, prefix := range []string{"endpoints/admin/", "endpoints/db/", "endpoints/cronjobs/", "endpoints/agent/", "endpoints/notifications/", "endpoints/ai/"} {
		if strings.HasPrefix(route, prefix) {
			return true
		}
	}
	switch route {
	case "admin", "agent", "endpoints/user/export_uploaded_images", "endpoints/subscriptions/export", "endpoints/subscription/exportcalendar":
		return true
	case "registration":
		return installed && !read
	case "passwordreset", "verifyemail", "endpoints/settings/deleteaccount", "endpoints/settings/google_search", "endpoints/settings/google_search_usage", "endpoints/logos/google_search", "endpoints/currency/fixer_api_key", "endpoints/currency/update_exchange":
		return true
	}
	return strings.HasPrefix(route, "endpoints/user/") && route != "endpoints/user/budget"
}
