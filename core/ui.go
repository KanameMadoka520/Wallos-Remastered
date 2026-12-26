package main

import (
	"bytes"
	_ "embed"
	"encoding/json"
	"fmt"
	"html/template"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
)

//go:embed ui.json
var uiBytes []byte
var interfaceData row

func init() {
	if e := json.Unmarshal(uiBytes, &interfaceData); e != nil {
		panic(e)
	}
}
func (p *page) fragment(name string, v row) template.HTML {
	var out bytes.Buffer
	if e := templates.ExecuteTemplate(&out, name+".html", v); e != nil {
		fail(e)
	}
	return template.HTML(out.String())
}
func (p *page) userStyles() {
	p.w.Header().Set("Content-Type", "text/css; charset=utf-8")
	p.w.Header().Set("Cross-Origin-Resource-Policy", "same-origin")
	var css string
	var colors row
	p.read(func(u *unit) {
		css = str(u.val("SELECT css FROM custom_css_style WHERE user_id=? ORDER BY rowid LIMIT 1", p.uid))
		if p.settings["color_theme"] == "custom" {
			colors = u.one("SELECT * FROM custom_colors WHERE user_id=? ORDER BY rowid LIMIT 1", p.uid)
		}
	})
	if colors != nil {
		fmt.Fprint(p.w, ":root {")
		for _, k := range []string{"main_color", "accent_color", "hover_color", "text_color"} {
			value := str(colors[k])
			if !hexColor.MatchString(value) {
				continue
			}
			name := strings.ReplaceAll(k, "_", "-")
			rgb, _ := strconv.ParseUint(value[1:], 16, 32)
			fmt.Fprintf(p.w, "--%s:%s;--%s-rgb:%d,%d,%d;", name, value, name, rgb>>16, (rgb>>8)&255, rgb&255)
		}
		fmt.Fprintln(p.w, "}")
	}
	fmt.Fprint(p.w, css)
}
func (p *page) shell() row {
	v := p.baseView()
	pref := p.settings
	route := p.path + ".php"
	scenes := obj(interfaceData["scenes"])
	titleKey := p.path
	switch p.path {
	case "index":
		titleKey = "dashboard"
	case "agent":
		titleKey = "agent.title"
	}
	title := p.t(titleKey)
	mobile, decor, wallpaper, blur := truth(pref["mobile_nav"]), truth(pref["decorative_background"]), truth(pref["dynamic_wallpaper"]), truth(pref["dynamic_wallpaper_blur"])
	privacy := truth(pref["screenshot_privacy_mode"])
	if !privacy && (p.path == "settings" || p.path == "subscriptions" || p.path == "logos") {
		p.read(func(u *unit) {
			v["googleConfigured"] = truth(u.val("SELECT EXISTS(SELECT 1 FROM google_search WHERE user_id=? AND api_key<>'')", u.uid))
		})
	}
	lang := "en"
	if v["zh"] == true {
		lang = "zh_cn"
	}
	marker := row{"token": "", "requested_at": ""}
	if b, e := os.ReadFile(filepath.Join(filepath.Dir(p.app.db.path), "client-cache-refresh.json")); e == nil {
		_ = json.Unmarshal(b, &marker)
	}
	user := pick(p.user, "id", "username", "avatar", "email", "firstname", "lastname", "main_currency", "language", "totp_enabled", "user_group")
	if trimmed(user["avatar"]) == "" {
		user["avatar"] = "images/avatars/0.svg"
	}
	if privacy {
		user["username"] = "Wallos"
		user["firstname"] = "Demo"
		user["lastname"] = ""
		user["email"] = "demo@example.invalid"
		user["avatar"] = "images/avatars/0.svg"
	}
	if !privacy {
		for _, k := range []string{"firstname", "lastname"} {
			user[k] = decoded(user[k])
		}
	}
	for k, val := range map[string]string{"theme": str(v["theme"]), "colorTheme": str(v["color"]), "dynamicWallpaper": str(integer(wallpaper)), "dynamicWallpaperBlur": str(integer(blur)), "wallosScreenshotPrivacy": str(integer(privacy))} {
		if p.cookie(k) != val {
			p.setCookie(k, val, sessionAge, false)
		}
	}
	return merge(v, obj(interfaceData[lang]), row{"pageTitle": title, "user": user, "settings": pref, "mobile": mobile, "decor": decor, "wallpaper": wallpaper, "blur": blur,
		"privacy": privacy, "privacySeed": hashText("privacy:" + p.session)[:20], "transitionEnabled": truth(pref["page_transition_enabled"]), "transitionStyle": filled(pref["page_transition_style"], "shutter"),
		"transitionTitle": title, "transitionSceneRoutes": scenes, "transitionCurrentRoute": route, "transitionCurrentScene": filled(scenes[route], "generic"), "wallpaperSources": interfaceData["sources"],
		"marker": marker, "paidTools": !privacy && (p.path == "index" || p.path == "subscriptions" || p.path == "calendar")})
}
func (p *page) renderPage() {
	if p.path == "custom.css" {
		p.userStyles()
		return
	}
	if !p.get() {
		fail(fault(405, "invalid_request_method", "Use GET."))
	}
	switch p.path {
	case "index", "admin", "settings", "profile", "calendar", "stats", "agent", "subscriptions", "about", "logos":
	default:
		http.NotFound(p.w, p.r)
		return
	}
	v := p.shell()
	switch p.path {
	case "agent":
		labels := map[string]string{}
		for k := range dictionary("en") {
			if strings.HasPrefix(k, "agent.") {
				labels[strings.TrimPrefix(k, "agent.")] = p.t(k)
			}
		}
		v["labels"] = labels
		summaries := make([]row, 0, len(catalog))
		for _, tool := range catalog {
			summaries = append(summaries, row{"name": tool["name"], "grants": requiredScopes(tool)})
		}
		v["tools"] = summaries
	case "index":
		p.dashboard(v)
	case "about":
		v["demo"] = enabled("DEMO_MODE", false)
		v["sections"] = []row{{"id": "about-remastered", "label": "Wallos-Remastered"}, {"id": "about-upstream", "label": p.t("about")}, {"id": "about-credits", "label": p.t("credits")}}
	case "logos":
	case "profile":
		p.profilePage(v)
	case "settings":
		p.settingsPage(v)
	case "stats":
		p.statsPage(v)
	case "calendar":
		p.calendarPageView(v)
	case "subscriptions":
		p.subscriptionPage(v, true)
	case "admin":
		p.adminPage(v)
	}
	p.html("layout", v)
}
