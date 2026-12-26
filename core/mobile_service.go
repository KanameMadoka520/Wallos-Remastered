package main

import (
	"path"
	"strings"
)

func (p *page) externalCredential(value any) string {
	if value == nil {
		return ""
	}
	if !simpleValue(value, 8192) || trimmed(value) == p.boundKey || strings.HasPrefix(trimmed(value), mobileKeyPrefix) || strings.HasPrefix(trimmed(value), "wls_") {
		fail(invalid("Use a separate provider key."))
	}
	key := trimmed(value)
	if key == "********" {
		return ""
	}
	return key
}

func (p *page) mobileService(method string) {
	p.privateGuard()
	a := p.rowIn
	switch method {
	case "notifications/get_notification_settings":
		var prefs row
		p.read(func(u *unit) {
			prefs = merge(omit(u.ownedSetting("notification_settings"), "user_id"))
			for _, kind := range noticeKinds {
				k := kind + "_notifications"
				c := omit(u.ownedSetting(k), "user_id")
				for field, v := range c {
					if secretNotice(kind, field) && trimmed(v) != "" {
						c[field] = "********"
					}
				}
				if c != nil {
					prefs[k] = c
				}
			}
		})
		p.success(row{"title": "notification_settings", "notification_settings": prefs, "notes": []string{}})
	case "notifications/set_notification_settings", "notifications/test_notification":
		kind := filled(a["channel"], p.r.URL.Query().Get("channel"))
		test := method == "notifications/test_notification"
		switch {
		case kind == "general" && !test:
			p.path = "endpoints/notifications/savenotificationsettings"
			p.notifications()
		case kind == "push" && !test:
			if a["enabled"] == nil && a["show_details"] == nil {
				fail(invalid("Expected a push preference."))
			}
			p.write(func(u *unit) {
				prev := u.ownedSetting("push_notifications")
				u.updateSetting("push_notifications", row{"enabled": integer(truth(coalesce(a["enabled"], prev["enabled"]))), "show_details": integer(truth(coalesce(a["show_details"], prev["show_details"])))})
			})
			p.success(row{"message": p.t("success")})
		default:
			p.noticeChannel(kind, test)
		}
	case "ai/get_ai":
		var profiles, recommendations []row
		p.read(func(u *unit) {
			profiles = u.rows(`SELECT id,profile_name,type,enabled,model,url,run_schedule,last_successful_run,is_active,created_at,updated_at,CASE WHEN length(api_key)>0 THEN '********' ELSE '' END AS api_key FROM ai_settings WHERE user_id=? ORDER BY id`, u.uid)
			recommendations = u.rows("SELECT * FROM ai_recommendations WHERE user_id=? ORDER BY id", u.uid)
			for _, r := range recommendations {
				delete(r, "user_id")
			}
		})
		p.success(row{"title": "ai", "providers": profiles, "recommendations": recommendations})
	case "ai/set_ai_settings":
		p.replaceProviders()
	case "ai/get_models", "ai/delete_recommendation", "ai/generate_recommendations", "ai/translate_categories":
		p.path = "endpoints/ai/" + path.Base(method)
		if method == "ai/get_models" {
			p.path = "endpoints/ai/fetch_models"
			if a["profile_id"] == nil {
				a["profile_id"] = coalesce(a["id"], 0)
			}
		}
		p.aiEndpoint()
	case "fixer/get_fixer":
		var cfg row
		p.read(func(u *unit) {
			cfg = pick(u.ownedSetting("fixer"), "provider", "api_key")
			if trimmed(cfg["api_key"]) != "" {
				cfg["api_key"] = "********"
			}
		})
		p.success(row{"title": "fixer", "fixer": cfg, "notes": []string{}})
	case "fixer/get_usage", "fixer/set_fixer", "currencies/update_rates":
		if method == "fixer/get_usage" {
			p.path = "endpoints/settings/fixer_usage"
		}
		if method == "fixer/set_fixer" {
			p.path = "endpoints/currency/fixer_api_key"
			a["api_key"] = p.externalCredential(a["fixer_api_key"])
		}
		p.exchange()
	case "logos/get_search_settings", "logos/get_search_usage", "logos/set_google_search_key":
		p.googleSettings(path.Base(method))
	case "logos/search_logos", "payment_methods/search_icons":
		p.searchIcons()
	default:
		fail(missing("Client operation"))
	}
}

// Mobile clients save a complete, ordered provider list in a single request.
// Each persisted id is resolved inside the caller's account before any rows
// are removed. A redacted key is reusable only for the same provider and host.
func (p *page) replaceProviders() {
	a := p.rowIn
	providers, ok := a["providers"].([]any)
	if !ok || len(providers) > 32 {
		fail(invalid("Expected up to 32 providers."))
	}
	active := strictInt(coalesce(a["active_provider"], 0), 0, max(0, len(providers)-1))
	enabled := truth(a["ai_enabled"]) && len(providers) > 0
	run := filled(a["ai_run_schedule"], "manual")
	ids := []int{}
	p.write(func(u *unit) {
		d := u.outbound()
		retained := map[int]bool{}
		oldIDs := u.rows("SELECT id FROM ai_settings WHERE user_id=?", u.uid)
		u.exec("UPDATE ai_settings SET is_active=0 WHERE user_id=? AND is_active=1", u.uid)
		for n, item := range providers {
			r := obj(item)
			if r == nil {
				fail(invalid("Expected an object for each provider."))
			}
			id := strictInt(coalesce(r["id"], 0), 0, 1<<53-1)
			if id != 0 && retained[id] {
				fail(invalid("Duplicate provider id."))
			}
			old := u.aiProfile(id)
			r["api_key"] = p.externalCredential(r["api_key"])
			r["ollama_host"] = filled(r["ollama_host"], str(r["url"]))
			r["ai_enabled"] = enabled
			r["ai_run_schedule"] = run
			config := providerConfig(r, old, d, true)
			config["is_active"] = integer(n == active)
			saved := u.save("ai_settings", id, config)
			retained[saved] = true
			ids = append(ids, saved)
		}
		for _, prev := range oldIDs {
			if !retained[integer(prev["id"])] {
				u.exec("DELETE FROM ai_settings WHERE id=? AND user_id=?", prev["id"], u.uid)
			}
		}
	})
	p.success(row{"enabled": enabled, "provider_ids": ids, "message": p.t("success")})
}
