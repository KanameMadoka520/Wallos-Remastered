package main

import (
	"net/http"
	"path"
	"slices"
	"strings"
)

// These are the Wallos client routes. Their credentials never authenticate a
// browser cookie session or MCP, and browser cookies never authenticate them.
var publicAPI = []string{"users/login_options", "users/register", "users/login", "users/app_token"}
var readAPI = strings.Fields(`status/version settings/get_settings users/get_user users/get_avatars
 subscriptions/get_subscriptions subscriptions/get_subscription subscriptions/get_monthly_cost subscriptions/get_period_budget
 categories/get_categories currencies/get_currencies folders/get_folders household/get_household payment_methods/get_payment_methods
 admin/get_admin_settings admin/get_users admin/get_oidc_settings notifications/get_notification_settings fixer/get_fixer fixer/get_usage
 ai/get_ai ai/get_models logos/get_search_settings logos/get_search_usage logos/search_logos payment_methods/search_icons data/export_data`)
var changeAPI = strings.Fields(`settings/set_settings users/set_budget users/delete_account users/delete_avatar users/regenerate_api_key users/set_profile users/set_totp users/logout
 subscriptions/bulk_edit subscriptions/clone subscriptions/mark_paid subscriptions/unmark_paid subscriptions/renew subscriptions/set_subscriptions
 categories/set_categories currencies/set_currencies currencies/update_rates folders/set_folders household/set_household payment_methods/set_payment_methods payment_methods/sort_payment_methods
 admin/add_user admin/backup admin/delete_unused_logos admin/delete_user admin/restore admin/run_job admin/set_admin_settings admin/set_disable_password_login admin/set_oidc_settings admin/test_smtp
 notifications/set_notification_settings notifications/test_notification fixer/set_fixer
 ai/delete_recommendation ai/generate_recommendations ai/set_ai_settings ai/translate_categories logos/set_google_search_key data/import_data`)

var unverifiedUploads = make(chan struct{}, 2)

func reserveUnverifiedUpload() func() {
	select {
	case unverifiedUploads <- struct{}{}:
		return func() { <-unverifiedUploads }
	default:
		fail(fault(429, "busy", "Too many concurrent uploads."))
	}
	return nil
}

func (p *page) mobile() {
	p.api = true
	method := strings.TrimPrefix(p.path, "api/")
	public, write := slices.Contains(publicAPI, method), slices.Contains(changeAPI, method)
	if !public && !write && !slices.Contains(readAPI, method) && method != "users/get_calendar_token" {
		http.NotFound(p.w, p.r)
		return
	}
	if write || public && method != "users/login_options" {
		p.requirePost()
	}
	external := method == "ai/get_models" || method == "logos/set_google_search_key"
	if external {
		p.requirePost()
	}
	fail(p.app.db.with(p.ctx, 0, false, func(u *unit) { p.admin = p.app.instance(u) }))
	p.language()
	strong := write || external || method == "users/get_calendar_token"
	// A client using the recommended header can be authorized before the
	// request body is read, particularly for a large image or restore.
	if !public && (p.r.Header.Get("Authorization") != "" || p.r.Header.Get("X-API-Key") != "" || external) {
		p.mobileAuth(strong)
		if strings.HasPrefix(method, "admin/") {
			p.requireAdmin()
		}
	}
	limit := int64(4 << 20)
	switch method {
	case "admin/restore":
		if mediaType(p.r) == "multipart/form-data" {
			limit = 1 << 30
		}
	case "data/import_data":
		limit = 128 << 20
	case "subscriptions/set_subscriptions":
		if mediaType(p.r) == "multipart/form-data" {
			limit = 128 << 20
		}
	case "users/set_profile", "payment_methods/set_payment_methods":
		if mediaType(p.r) == "multipart/form-data" {
			limit = 10 << 20
		}
	}
	if limit > 4<<20 && p.uid == 0 {
		// Form-embedded legacy keys are validated as soon as the form
		// is parsed. Bound the total number of such uploads in flight.
		defer reserveUnverifiedUpload()()
	}
	p.parse(limit)
	if public {
		switch method {
		case "users/register":
			if enabled("DEMO_MODE", false) {
				p.read(func(u *unit) {
					if u.val("SELECT 1 FROM user LIMIT 1") != nil {
						fail(fault(403, "demo", "Unavailable in demo mode."))
					}
				})
			}
			p.mobileRegister()
		case "users/login":
			p.mobileLogin()
		case "users/login_options":
			p.loginOptions()
		case "users/app_token":
			p.redeemAppCode()
		}
		return
	}
	// Two upstream routes use api_key for a third-party secret. Never
	// use the same body value for authentication and for an outbound call.
	var credential any
	if external {
		credential = p.rowIn["api_key"]
		delete(p.rowIn, "api_key")
		delete(p.rowIn, "apiKey")
	}
	if p.uid == 0 {
		p.mobileAuth(strong)
	}
	p.session = "app:" + hashText(p.boundKey)
	delete(p.rowIn, "api_key")
	delete(p.rowIn, "apiKey")
	if external {
		p.rowIn["api_key"] = p.externalCredential(credential)
	}
	if write && method != "users/logout" && enabled("DEMO_MODE", false) {
		fail(fault(403, "demo", "This deployment is read-only."))
	}
	if strings.HasPrefix(method, "admin/") {
		p.requireAdmin()
		p.privateGuard()
		p.mobileAdmin(method, write)
		return
	}
	switch method {
	case "status/version":
		v := strings.SplitN(release, "-", 2)[0]
		p.success(row{"title": "version", "version": "v" + v, "version_number": v, "remastered_version": "v" + release})
	case "data/export_data":
		p.exportData()
	case "data/import_data":
		p.importData()
	case "settings/get_settings", "settings/set_settings":
		p.mobileSettings(write)
	case "users/get_calendar_token":
		p.privateGuard()
		var token string
		p.write(func(u *unit) {
			// Stable read-only subscription link for this device. An explicit
			// calendar revoke or rotation revokes all app links as well.
			owner := hashText(p.boundKey)
			salt := str(u.val("SELECT salt FROM app_calendars WHERE owner=? AND user_id=?", owner, u.uid))
			if salt == "" {
				salt = randomHex(16)
			}
			token = "wcal_" + hashText("feed\n"+salt+"\n"+p.boundKey)
			u.exec("INSERT OR IGNORE INTO app_calendars(user_id,owner,digest,salt) VALUES(?,?,?,?)", u.uid, owner, hashText(token), salt)
		})
		p.success(row{"token": token})
	case "users/get_user":
		fields := pick(p.user, strings.Fields("id username email firstname lastname language main_currency budget period_budget yearly_budget budget_period_type budget_period_anchor_date budget_period_second_day use_custom_period avatar totp_enabled user_group")...)
		for _, k := range []string{"firstname", "lastname"} {
			fields[k] = decoded(fields[k])
		}
		fields["password"] = "********"
		fields["api_key"] = "********"
		fields["sso"] = trimmed(p.user["oidc_sub"]) != ""
		p.success(row{"title": "user", "user": fields})
	case "users/get_avatars":
		builtin, uploaded := []string{}, []string{}
		for file := range p.app.files {
			if strings.HasPrefix(file, "/images/avatars/") && strings.HasSuffix(file, ".svg") {
				builtin = append(builtin, strings.TrimPrefix(file, "/"))
			}
		}
		slices.Sort(builtin)
		p.read(func(u *unit) {
			for _, r := range u.rows("SELECT path FROM uploaded_avatars WHERE user_id=? ORDER BY id", u.uid) {
				uploaded = append(uploaded, str(r["path"]))
			}
		})
		p.success(row{"title": "avatars", "current": p.user["avatar"], "builtin": builtin, "uploaded": uploaded})
	case "users/set_profile":
		defaults := pick(p.user, "firstname", "lastname", "email", "language", "avatar", "main_currency")
		for _, k := range []string{"firstname", "lastname"} {
			defaults[k] = decoded(defaults[k])
		}
		defaults["user_timezone"] = filled(p.settings["user_timezone"], "Asia/Shanghai")
		p.rowIn = merge(defaults, p.rowIn)
		p.saveProfile()
	case "users/set_budget":
		if b, ok := p.rowIn["monthly_budget"]; ok {
			p.rowIn["budget"] = b
		}
		p.saveBudget()
	case "users/delete_avatar":
		p.deleteAvatar()
	case "users/delete_account":
		p.deleteSelf()
	case "users/regenerate_api_key":
		p.regenerateKey()
	case "users/set_totp":
		if p.rowIn["action"] != "generate" {
			p.confirmAccount(str(p.rowIn["current_password"]))
		}
		p.enrollOTP(p.rowIn["action"] != "disable")
	case "users/logout":
		if !truth(p.user["device"]) {
			fail(invalid("Expected an app session."))
		}
		p.write(func(u *unit) {
			u.exec("DELETE FROM app_access WHERE digest=? AND user_id=?", hashText(p.boundKey), p.uid)
		})
		p.success(row{})
	case "subscriptions/get_subscriptions", "subscriptions/get_subscription", "subscriptions/get_monthly_cost", "subscriptions/get_period_budget":
		p.mobileSubscriptions(method)
	case "subscriptions/set_subscriptions", "subscriptions/mark_paid", "subscriptions/unmark_paid", "subscriptions/renew", "subscriptions/clone", "subscriptions/bulk_edit":
		p.mobileChangeSub(method)
	case "categories/get_categories", "currencies/get_currencies", "household/get_household", "payment_methods/get_payment_methods", "folders/get_folders":
		p.mobileDictionary(path.Dir(method), false)
	case "categories/set_categories", "currencies/set_currencies", "household/set_household", "payment_methods/set_payment_methods", "folders/set_folders":
		p.mobileDictionary(path.Dir(method), true)
	case "payment_methods/sort_payment_methods":
		p.write(func(u *unit) { u.reorder("payment_methods", asIDs(p.rowIn["paymentMethodIds"])) })
		p.success(row{})
	default:
		p.mobileService(method)
	}
}
func (p *page) mobileSettings(save bool) {
	data := row{}
	p.with(save, func(u *unit) {
		if save {
			a := p.rowIn
			settings := row{}
			for _, key := range toggleSettings {
				if a[key] != nil {
					settings[key] = integer(truth(a[key]))
				}
			}
			if a["dark_theme"] != nil {
				settings["dark_theme"] = strictInt(a["dark_theme"], 0, 2)
			}
			if a["color_theme"] != nil {
				color := str(a["color_theme"])
				if !slices.Contains([]string{"red", "green", "blue", "purple", "yellow", "custom"}, color) {
					fail(invalid("Invalid theme."))
				}
				settings["color_theme"] = color
			}
			if v := a["upcoming_payments_limit"]; v != nil {
				if !slices.Contains([]int{3, 5, 10, 20}, integer(v)) {
					fail(invalid("Invalid limit."))
				}
				settings["upcoming_payments_limit"] = integer(v)
			}
			if a["css"] != nil {
				css := str(a["css"])
				if len(css) > 256<<10 || strings.ContainsRune(css, 0) {
					fail(invalid("Invalid CSS."))
				}
				u.updateSetting("custom_css_style", row{"css": css})
			}
			if truth(a["reset_custom_colors"]) {
				u.exec("DELETE FROM custom_colors WHERE user_id=?", u.uid)
			} else if coalesce(a["main_color"], a["mainColor"]) != nil {
				colors := row{}
				for _, k := range []string{"main", "accent", "hover", "text"} {
					v := trimmed(coalesce(a[k+"_color"], a[k+"Color"]))
					if k == "text" && v == "" {
						v = "#202020"
					}
					if !hexColor.MatchString(v) {
						fail(invalid("Invalid color."))
					}
					colors[k+"_color"] = v
				}
				u.updateSetting("custom_colors", colors)
			}
			if len(settings) > 0 {
				u.settings(settings)
			}
		}
		data = omit(u.ownedSetting("settings"), "user_id")
		data["custom_colors"] = omit(u.ownedSetting("custom_colors"), "user_id")
		data["custom_css"] = omit(u.ownedSetting("custom_css_style"), "user_id")
	})
	p.success(row{"title": "settings", "settings": data, "message": p.t("success")})
}
