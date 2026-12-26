package main

import (
	"maps"
	"slices"
	"strings"
)

var noticeKinds = []string{"email", "discord", "gotify", "pushover", "telegram", "pushplus", "mattermost", "ntfy", "serverchan", "webhook", "push"}
var privateNoticeFields = []string{"smtp_password", "token", "webhook_url", "user_key", "bot_token", "sendkey", "headers"}

func (u *unit) ownedSetting(table string) row {
	return u.one("SELECT * FROM "+ident(table)+" WHERE user_id=? ORDER BY rowid LIMIT 1", u.uid)
}
func (u *unit) updateSetting(table string, data row) {
	if u.edit(table, data, "user_id=?", u.uid) == 0 {
		u.insert(table, merge(data, row{"user_id": u.uid}))
	}
}
func (u *unit) publicProfiles() []row {
	profiles := u.rows("SELECT id,profile_name,type,url,model,enabled,run_schedule,is_active,CASE WHEN api_key<>'' THEN 1 ELSE 0 END AS has_key FROM ai_settings WHERE user_id=? ORDER BY is_active DESC,id DESC", u.uid)
	for _, r := range profiles {
		r["label"] = filled(r["profile_name"], str(r["type"])+" · "+str(r["model"]))
	}
	return profiles
}
func (u *unit) usedReferences(refs row) {
	// One pass over all foreign keys, including archived subscriptions. Avoid
	// querying once per currency, payer or payment method on the settings page.
	lookup := map[string]map[int]row{}
	for _, key := range []string{"members", "categories", "currencies", "paymentMethods"} {
		lookup[key] = listIndex(refs[key])
	}
	uids := u.rows(`SELECT 'members' AS kind,payer_user_id AS ref FROM subscriptions WHERE user_id=?1
 UNION SELECT 'members',l.payer_id FROM subscription_payers l JOIN subscriptions s ON s.id=l.subscription_id WHERE s.user_id=?1
 UNION SELECT 'categories',category_id FROM subscriptions WHERE user_id=?1
 UNION SELECT 'categories',l.category_id FROM subscription_categories l JOIN subscriptions s ON s.id=l.subscription_id WHERE s.user_id=?1
 UNION SELECT 'currencies',currency_id FROM subscriptions WHERE user_id=?1
 UNION SELECT 'currencies',currency_id FROM subscription_payment_records WHERE user_id=?1
 UNION SELECT 'currencies',currency_id FROM subscription_price_rules WHERE user_id=?1
 UNION SELECT 'currencies',main_currency FROM user WHERE id=?1
 UNION SELECT 'paymentMethods',payment_method_id FROM subscriptions WHERE user_id=?1
 UNION SELECT 'paymentMethods',payment_method_id FROM subscription_payment_records WHERE user_id=?1`, u.uid)
	for _, r := range uids {
		if it := lookup[str(r["kind"])][integer(r["ref"])]; it != nil {
			it["used"] = true
		}
	}
}
func (p *page) settingsPage(v row) {
	sections := []row{}
	for i, key := range []string{"budget", "household", "notifications", "categories", "currencies", "fixer", "logos", "ai", "payments", "theme", "display", "experimental"} {
		label := []string{"budget", "household", "notifications", "categories", "currencies", "fixer_api_key", "search_logo", "ai_recommendations", "payment_methods", "theme_settings", "display_settings", "experimental_settings"}[i]
		sections = append(sections, row{"id": "settings-" + key, "label": p.t(label)})
	}
	privacy := truth(v["privacy"])
	hint := "Saved · Leave blank to keep"
	if truth(v["zh"]) {
		hint = "已保存，留空保留现有密钥"
	}
	maps.Copy(v, row{"sections": sections, "savedHint": hint, "days": series(2, 7), "lastUpdate": "—"})
	p.read(func(u *unit) {
		refs := p.referenceView(u)
		u.usedReferences(refs)
		mainID := integer(p.user["main_currency"])
		for _, r := range refs["currencies"].([]row) {
			r["reason"] = p.t("cant_delete_currency_in_use")
			if integer(r["id"]) == mainID {
				r["reason"] = p.t("cant_delete_main_currency")
				v["symbol"] = filled(r["symbol"], str(r["code"]))
			}
		}
		for _, r := range refs["paymentMethods"].([]row) {
			r["icon"] = logoURL(r["icon"])
		}
		maps.Copy(v, refs)
		b := u.budget()
		if privacy {
			b = row{}
		}
		v["budget"] = row{"budget": number(b["budget"]), "yearly_budget": number(b["yearly_budget"]), "period_budget": number(b["period_budget"]), "budget_period_type": filled(b["budget_period_type"], "monthly"), "budget_period_anchor_date": filled(b["budget_period_anchor_date"], iso(u.now)), "budget_period_second_day": coalesce(b["budget_period_second_day"], 16), "use_custom_period": truth(b["use_custom_period"])}
		v["notifications"] = merge(row{"days": 1}, u.ownedSetting("notification_settings"))
		notice := row{}
		for _, k := range noticeKinds {
			fields := row{}
			if k == "email" {
				fields = row{"encryption": "tls", "smtp_port": 587}
			}
			if k == "webhook" {
				fields = row{"request_method": "POST"}
			}
			if !privacy {
				data := u.ownedSetting(k + "_notifications")
				for _, secret := range privateNoticeFields {
					if trimmed(data[secret]) != "" {
						fields["has_"+secret] = true
					}
					delete(data, secret)
				}
				maps.Copy(fields, data)
				if k == "discord" {
					fields["bot_avatar"] = data["bot_avatar_url"]
				}
				if k == "webhook" && trimmed(data["url"]) != "" {
					delete(fields, "url")
					fields["has_url"] = true
				}
			}
			notice[k] = fields
		}
		v["notice"] = notice
		shared := row{}
		if !privacy {
			for k, value := range p.app.instance(u) {
				shared[k] = trimmed(value) != ""
			}
		}
		v["shared"] = shared
		fx := row{"provider": 0, "configured": false}
		profiles := []row{}
		if !privacy {
			config := u.ownedSetting("fixer")
			v["fxUsage"] = u.ownedSetting("exchange_usage")
			fx["configured"] = trimmed(config["api_key"]) != ""
			fx["provider"] = integer(config["provider"])
			v["lastUpdate"] = filled(u.one("SELECT date FROM last_exchange_update WHERE user_id=? ORDER BY rowid DESC LIMIT 1", u.uid)["date"], "—")
			profiles = u.publicProfiles()
			v["css"] = u.val("SELECT css FROM custom_css_style WHERE user_id=? ORDER BY rowid LIMIT 1", u.uid)
		}
		v["fx"] = fx
		v["canConvert"] = truth(fx["configured"]) || fx["provider"] == 2 || fx["provider"] == 3
		v["aiProfiles"] = profiles
		v["ai"] = row{"type": "chatgpt", "run_schedule": "manual"}
		if len(profiles) > 0 {
			v["ai"] = profiles[0]
		}
		v["colors"] = merge(row{"main_color": "#8756c6", "hover_color": "#613ea1", "accent_color": "#8250c5", "text_color": "#202020"}, u.ownedSetting("custom_colors"))
	})
}

var toggleSettings = map[string]string{
	"monthly_price": "monthly_price", "convert_currency": "convert_currency", "subscription_progress": "show_subscription_progress", "mobile_navigation": "mobile_nav", "disabled_to_bottom": "disabled_to_bottom", "hide_disabled": "hide_disabled", "show_original_price": "show_original_price", "week_starts_sunday": "week_starts_sunday", "remove_background": "remove_background", "decorative_background": "decorative_background", "dynamic_wallpaper": "dynamic_wallpaper", "dynamic_wallpaper_blur": "dynamic_wallpaper_blur", "screenshot_privacy_mode": "screenshot_privacy_mode",
}

func (p *page) saveSetting() {
	name := strings.TrimPrefix(p.path, "endpoints/settings/")
	a := p.rowIn
	values := row{}
	p.write(func(u *unit) {
		if key, ok := toggleSettings[name]; ok {
			if a["value"] == nil {
				fail(invalid("Expected a value."))
			}
			values[key] = integer(truth(a["value"]))
		} else {
			switch name {
			case "theme":
				mode := str(a["theme"])
				if n, ok := map[string]int{"automatic": 2, "dark": 1, "light": 0, "0": 0, "1": 1, "2": 2}[mode]; ok {
					values["dark_theme"] = n
				} else {
					fail(invalid("Invalid theme."))
				}
			case "colortheme":
				if !slices.Contains([]string{"red", "green", "blue", "purple", "yellow", "custom"}, str(a["color"])) {
					fail(invalid("Invalid color theme."))
				}
				values["color_theme"] = a["color"]
			case "page_transition":
				style := filled(a["style"], "shutter")
				if !slices.Contains([]string{"shutter", "bluearchive", "bluearchive_theme"}, style) {
					fail(invalid("Invalid transition."))
				}
				values["page_transition_enabled"] = integer(truth(a["enabled"]))
				values["page_transition_style"] = style
			case "upcoming_payments_limit":
				limit := integer(a["value"])
				if !slices.Contains([]int{3, 5, 10, 20}, limit) {
					fail(invalid("Invalid limit."))
				}
				values["upcoming_payments_limit"] = limit
			case "customcss":
				css := str(a["customCss"])
				if len(css) > 256<<10 || strings.ContainsRune(css, 0) {
					fail(invalid("Invalid CSS."))
				}
				u.updateSetting("custom_css_style", row{"css": css})
			case "customtheme":
				colors := row{}
				for _, key := range []string{"main", "accent", "hover", "text"} {
					s := trimmed(a[key+"Color"])
					if s == "" && key == "text" {
						s = "#202020"
					}
					if !hexColor.MatchString(s) {
						fail(invalid("Invalid color."))
					}
					colors[key+"_color"] = s
				}
				u.updateSetting("custom_colors", colors)
				values["color_theme"] = "custom"
			case "resettheme":
				u.exec("DELETE FROM custom_colors WHERE user_id=?", u.uid)
				values["color_theme"] = "purple"
			case "reset_localized_defaults":
				p.privateGuard()
				u.localizeSeeds(str(a["scope"]), p.lang)
			default:
				fail(missing("Setting"))
			}
		}
		if len(values) > 0 {
			u.settings(values)
		}
	})
	if name == "screenshot_privacy_mode" {
		p.setCookie("wallosScreenshotPrivacy", str(values[name]), sessionAge, false)
	}
	p.success(merge(row{"message": p.t("success"), "value": a["value"]}, values))
}
func (u *unit) localizeSeeds(kind, lang string) {
	if !slices.Contains([]string{"categories", "payment_methods", "currencies"}, kind) {
		fail(invalid("Invalid dictionary."))
	}
	labels := map[string]string{}
	target := seedRows(lang, kind)
	for _, locale := range []string{"en", "zh_cn", "zh_tw"} {
		for i, r := range seedRows(locale, kind) {
			if i < len(target) {
				labels[decoded(r["name"])] = str(target[i]["name"])
			}
		}
	}
	for _, r := range u.rows("SELECT id,name FROM "+ident(kind)+" WHERE user_id=?", u.uid) {
		if name := labels[decoded(r["name"])]; name != "" {
			u.save(kind, integer(r["id"]), row{"name": stored(decoded(name))})
		}
	}
}
func (p *page) saveBudget() {
	p.privateGuard()
	values := budgetValues(p.rowIn)
	p.write(func(u *unit) { u.edit("user", values, "id=?", u.uid) })
	p.success(row{"message": p.t("success")})
}
func budgetValues(a row) row {
	values := row{}
	for _, k := range []string{"budget", "yearly_budget", "period_budget"} {
		if value, ok := a[k]; ok {
			n := 0.
			if trimmed(value) != "" {
				n = decimal(value)
			}
			if n < 0 || n > 1e12 {
				fail(invalid("Invalid budget."))
			}
			values[k] = rounded(n, 2)
		}
	}
	if v, ok := a["budget_period_type"]; ok {
		if !slices.Contains([]string{"weekly", "fortnightly", "semimonthly", "monthly"}, str(v)) {
			fail(invalid("Invalid period."))
		}
		values["budget_period_type"] = v
	}
	if v, ok := a["budget_period_anchor_date"]; ok {
		if !validDate(str(v)) {
			fail(invalid("Invalid anchor date."))
		}
		values["budget_period_anchor_date"] = v
	}
	if day, ok := a["budget_period_second_day"]; ok {
		values["budget_period_second_day"] = strictInt(day, 1, 31)
	}
	if use, ok := a["use_custom_period"]; ok {
		values["use_custom_period"] = integer(truth(use))
	}
	if len(values) == 0 {
		fail(invalid("Expected a budget."))
	}
	return values
}
