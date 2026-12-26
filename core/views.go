package main

import (
	"bytes"
	"compress/gzip"
	"embed"
	"fmt"
	"html/template"
	"log"
	"net/http"
	"slices"
	"strings"
	"sync"
)

//go:embed views/*.html
var views embed.FS
var templates *template.Template
var parseViewsOnce sync.Once
var viewError error

func parseViews() error {
	parseViewsOnce.Do(func() {
		templates = template.New("wallos").Funcs(template.FuncMap{
			"tr": tr, "icon": icon, "int": integer, "num": number, "str": str, "truth": truth, "text": decoded,
			"fallback": filled, "upper": strings.ToUpper, "lower": strings.ToLower, "same": func(a, b any) bool { return str(a) == str(b) },
			"has": strings.Contains, "money": money, "opts": func(items ...string) []string { return items },
			"join": strings.Join, "plus": func(a, b any) int { return integer(a) + integer(b) }, "ids": ints,
			"selected": func(values any, id any) bool { return slices.Contains(ints(values), integer(id)) },
			"pair":     func(a, b any) row { return row{"root": a, "item": b} },
		}).Option("missingkey=zero")
		files, e := views.ReadDir("views")
		if e != nil {
			viewError = e
			return
		}
		for _, file := range files {
			name := file.Name()
			data, e := views.ReadFile("views/" + name)
			if e != nil {
				viewError = e
				return
			}
			text := string(data)
			if name == "cards.html" {
				// Repeated once per subscription. Trim indentation in the static source
				// only, before substituting user notes, Markdown and localized text.
				lines := strings.Split(text, "\n")
				for i, line := range lines {
					lines[i] = strings.TrimLeft(line, " \t")
				}
				text = strings.Join(lines, "\n")
			}
			if _, viewError = templates.New(name).Parse(text); viewError != nil {
				return
			}
		}
	})
	return viewError
}
func money(v any) string { return fmt.Sprintf("%.2f", number(v)) }
func icon(name string) template.HTML {
	key := strings.ReplaceAll(name, "/", "-")
	if strings.Trim(key, "abcdefghijklmnopqrstuvwxyz0123456789_-") != "" {
		return ""
	}
	size := "48 48"
	if key == "logo" {
		size = "2146 798"
	} else if key == "manual" || key == "automatic" || strings.HasPrefix(key, "mobile-menu-") {
		size = "50 50"
	} else if key == "export_ical" || key == "websearch" {
		size = "24 24"
	}
	return template.HTML(`<svg class="wallos-icon" aria-hidden="true" focusable="false" viewBox="0 0 ` + size + `"><use href="images/siteicons/sprite.svg?v=` + release + `#wallos-icon-` + key + `"></use></svg>`)
}

var compressor = sync.Pool{New: func() any { w, _ := gzip.NewWriterLevel(nil, gzip.BestSpeed); return w }}

func (p *page) html(name string, data row) {
	fail(parseViews())
	var buf bytes.Buffer
	if e := templates.ExecuteTemplate(&buf, name+".html", data); e != nil {
		log.Printf("cannot render %s: %T", name, e)
		fail(e)
	}
	p.w.Header().Set("Content-Type", "text/html; charset=utf-8")
	p.writeBody(buf.Bytes(), p.get() && p.path != "passwordreset")
}

func (p *page) writeBody(body []byte, compress bool) {
	if compress {
		p.w.Header().Add("Vary", "Accept-Encoding")
	}
	if compress && len(body) > 1536 && wantsGzip(p.r) {
		p.w.Header().Set("Content-Encoding", "gzip")
		gz := compressor.Get().(*gzip.Writer)
		gz.Reset(p.w)
		_, _ = gz.Write(body)
		_ = gz.Close()
		gz.Reset(nil)
		compressor.Put(gz)
	} else {
		_, _ = p.w.Write(body)
	}
}
func (p *page) baseView() row {
	labels := []row{}
	for k, v := range languages {
		labels = append(labels, row{"id": k, "name": v["name"]})
	}
	slices.SortFunc(labels, func(a, b row) int { return strings.Compare(str(a["id"]), str(b["id"])) })
	color := filled(p.settings["color_theme"], p.cookie("colorTheme"))
	if !slices.Contains([]string{"red", "green", "blue", "yellow", "purple", "custom"}, color) {
		color = "purple"
	}
	mode := map[int]string{0: "light", 1: "dark", 2: "automatic"}[integer(coalesce(p.settings["dark_theme"], 2))]
	dark := mode == "dark" || mode == "automatic" && p.cookie("inUseTheme") == "dark"
	return row{"lang": p.lang, "dir": languages[p.lang]["dir"], "langs": labels, "zh": strings.HasPrefix(p.lang, "zh"), "v": release, "path": p.path, "csrf": p.csrf, "theme": mode, "dark": dark, "color": color,
		"title": filled(p.admin["custom_edition_title"], "Remastered"), "subtitle": filled(p.admin["custom_edition_subtitle"], "基于 Wallos 的深度定制版"),
		"admin": p.uid == 1, "uid": p.uid, "public": p.uid == 0, "today": iso(p.now), "themeAuto": mode == "automatic"}
}
func (p *page) publicView(message string) {
	q := p.r.URL.Query()
	info := ""
	switch {
	case q.Get("validated") == "true":
		info = p.t("email_verified")
	case q.Get("registered") == "true":
		info = p.t("registration_successful")
		if q.Get("requireValidation") == "true" {
			info += " " + p.t("user_email_waiting_verification")
		}
	case q.Get("reset") == "true":
		info = p.t("password_reset_successful")
	case q.Get("sent") == "true":
		info = p.t("password_reset_email_sent", "Check your inbox if the account exists.")
	}
	view := p.baseView()
	register := p.path == "registration"
	if register && !truth(p.admin["installed"]) && p.localLogin() {
		token := randomHex(24)
		p.setCookie("wallos_setup", token, 600, true)
		view["setupToken"] = token
	}
	title := p.t(map[string]string{"login": "login", "registration": "register", "totp": "totp_code", "passwordreset": "forgot_password"}[p.path])
	code := "LOGIN ACCESS"
	if register {
		code = "CREATE ACCOUNT"
	}
	overlay := row{"page_code": code, "title": title, "kicker": "WALLOS // REMASTERED", "subtitle": view["subtitle"], "status": "WALLOS", "accent": view["title"]}
	oidcName := ""
	if p.path == "login" && truth(p.admin["oidc_oauth_enabled"]) {
		c, d := p.identityProvider()
		if providerReady(c, d) {
			oidcName = filled(c["name"], "SSO")
			view["providerURL"], _, _ = strings.Cut(str(c["authorization_url"]), "?")
		} else {
			message = p.t("oidc_not_configured", "SSO is unavailable. Check the provider settings.")
		}
		if q.Get("error") == "oidc_login_failed" {
			message = p.t("login_failed")
		}
	}
	fields := []row{}
	field := func(key, typ, label, auto, icon string, required bool) {
		fields = append(fields, row{"key": key, "type": typ, "label": p.t(label), "auto": auto, "icon": icon, "required": required})
	}
	if register || p.path == "login" && !p.passwordDisabled() {
		field("username", "text", "username", "username", "user", true)
	}
	if register || p.path == "passwordreset" && q.Get("token") == "" {
		field("email", "email", "email", "email", "envelope", true)
	}
	if register {
		field("firstname", "text", "firstname", "given-name", "user", false)
		field("lastname", "text", "lastname", "family-name", "user", false)
	}
	if p.path == "login" && !p.passwordDisabled() {
		field("password", "password", "password", "current-password", "lock", true)
	}
	if p.path == "totp" {
		field("one-time-code", "text", "totp_code", "one-time-code", "key", true)
	}
	if register || p.path == "passwordreset" && q.Get("token") != "" {
		field("password", "password", "password", "new-password", "lock", true)
		field("confirm_password", "password", "confirm_password", "new-password", "lock", true)
	}
	if register && truth(p.admin["invite_only_registration"]) && truth(p.admin["installed"]) {
		field("invite_code", "text", "invite_code", "off", "ticket", true)
	}
	p.html("public", merge(view, row{"overlay": overlay, "error": message, "info": info, "fields": fields, "oidc": oidcName, "register": register, "hasPassword": !p.passwordDisabled(),
		"allowRegistration": truth(p.admin["registrations_open"]), "fresh": !truth(p.admin["installed"]), "token": q.Get("token"), "email": q.Get("email"), "currencies": seedRows(p.lang, "currencies")}))
}
func (p *page) manifest() {
	p.w.Header().Set("Content-Type", "application/manifest+json")
	data := row{"id": "./", "name": "Wallos " + filled(p.admin["custom_edition_title"], "Remastered"), "short_name": "Wallos", "start_url": "./", "scope": "./", "display": "standalone", "theme_color": "#8756c6", "background_color": "#ffffff", "icons": []row{{"src": "images/icon/android-chrome-192x192.png", "sizes": "192x192", "type": "image/png"}, {"src": "images/icon/android-chrome-512x512.png", "sizes": "512x512", "type": "image/png"}}}
	p.w.WriteHeader(http.StatusOK)
	_, _ = p.w.Write([]byte(compact(data)))
}
