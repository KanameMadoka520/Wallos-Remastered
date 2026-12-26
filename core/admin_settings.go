package main

import (
	"net"
	"net/url"
	"slices"
	"strings"
	"time"
	"unicode"
)

var rateCaps = map[string]int{
	"login_rate_limit_max_attempts": 50, "login_rate_limit_block_minutes": 1440,
	"backend_request_limit_per_minute": 5000, "backend_request_limit_per_hour": 20000,
	"image_upload_limit_per_minute": 1000, "image_upload_limit_per_hour": 10000,
	"image_download_limit_per_minute": 10000, "image_download_limit_per_hour": 50000,
	"image_upload_mb_per_minute": 50000, "image_upload_mb_per_hour": 200000,
	"image_download_mb_per_minute": 50000, "image_download_mb_per_hour": 200000,
}

func rateConfig(in row) row {
	r := row{}
	for k, maxN := range rateCaps {
		if v, ok := in[k]; ok {
			r[k] = strictInt(v, 1, maxN)
		}
	}
	if value, ok := in["advanced_rate_limit_enabled"]; ok {
		r["advanced_rate_limit_enabled"] = integer(truth(value))
	}
	if len(r) == 0 {
		fail(invalid("Expected rate limits."))
	}
	return r
}
func (p *page) ratePreset() {
	a := p.rowIn
	p.write(func(u *unit) {
		action := str(a["action"])
		if action == "delete" {
			u.exec("DELETE FROM rate_limit_presets WHERE id=?", asID(a["preset_id"]))
			return
		}
		changes := row{"config_json": compact(rateConfig(obj(a["config"]))), "updated_at": time.Now().UTC().Format(time.DateTime)}
		if action == "create" || a["name"] != nil {
			name := trimmed(a["name"])
			if len(name) > 160 || name == "" {
				fail(invalid("Invalid preset name."))
			}
			changes["name"] = name
		}
		switch action {
		case "create":
			changes["created_at"] = changes["updated_at"]
			u.insert("rate_limit_presets", changes)
		case "update":
			if u.edit("rate_limit_presets", changes, "id=?", asID(a["preset_id"])) == 0 {
				fail(invalid("No such preset."))
			}
		default:
			fail(invalid("Invalid preset action."))
		}
	})
	p.success(row{"message": p.t("success")})
}
func allowLocalTargets(raw string) string {
	sites := []string{}
	if len(raw) > 8192 {
		fail(invalid("Allowlist too long."))
	}
	for _, addr := range strings.FieldsFunc(raw, func(r rune) bool { return r == ',' || r == ';' || unicode.IsSpace(r) }) {
		host, port, e := net.SplitHostPort(addr)
		if e != nil || host == "" || strings.ContainsAny(host, "?/#@%*\\") || !webURL("http://"+addr) {
			fail(invalid("Specify an exact host:port."))
		}
		strictInt(port, 1, 65535)
		sites = append(sites, strings.ToLower(addr))
	}
	slices.Sort(sites)
	return strings.Join(slices.Compact(sites), "\n")
}
func (p *page) localLogin() bool {
	ip := net.ParseIP(remote(p.r))
	if ip == nil || !ip.IsLoopback() && !ip.IsPrivate() || p.app.trusted(ip.String()) {
		return false
	}
	for k := range p.r.Header {
		name := strings.ToLower(k)
		if name == "forwarded" || strings.HasPrefix(name, "x-forwarded-") || name == "x-real-ip" || name == "cf-connecting-ip" || name == "true-client-ip" {
			return false
		}
	}
	return true
}
func (p *page) registrationPolicy(u *unit, a, cfg row) row {
	r := row{"registrations_open": integer(truth(a["open_registrations"])), "max_users": strictInt(coalesce(a["max_users"], 0), 0, 10000000),
		"require_email_verification": integer(truth(a["require_email_validation"])), "invite_only_registration": integer(truth(a["invite_only_registration"])),
		"login_disabled": integer(truth(a["disable_login"]))}
	if truth(r["login_disabled"]) && (!p.localLogin() || truth(r["registrations_open"]) || integer(u.val("SELECT count(*) FROM user")) != 1 || truth(cfg["oidc_oauth_enabled"]) || truth(p.user["totp_enabled"])) {
		fail(invalid("Local sign-in requires a direct private connection and a single account without 2FA, SSO or open registration."))
	}
	server := strings.TrimSuffix(trimmed(coalesce(p.app.managed["server_url"], a["server_url"], cfg["server_url"])), "/")
	location, e := url.Parse(server)
	if server != "" && (e != nil || !webURL(server) || location.RawQuery != "" || location.Fragment != "" || location.Path != "") {
		fail(invalid("Invalid server URL."))
	}
	r["server_url"] = server
	if truth(r["require_email_verification"]) && (server == "" || !validSMTP(cfg, u.outbound())) {
		fail(invalid("Configure valid SMTP and public URL first."))
	}
	for _, k := range []string{"custom_edition_title", "custom_edition_subtitle"} {
		if a[k] == nil {
			continue
		}
		s := trimmed(a[k])
		if !simpleValue(s, 255) {
			fail(invalid("Invalid title."))
		}
		r[k] = s
	}
	return r
}
func (p *page) adminSetting(action string) {
	a := p.rowIn
	p.write(func(u *unit) {
		cfg := p.app.instance(u)
		changes := row{}
		switch action {
		case "saveopenregistrations":
			changes = p.registrationPolicy(u, a, cfg)
		case "saveimagesettings":
			changes["subscription_image_max_size_mb"] = strictInt(a["subscription_image_max_size_mb"], 1, 50)
			changes["subscription_image_external_url_limit"] = strictInt(a["subscription_image_external_url_limit"], 1, 50)
			changes["trusted_subscription_upload_limit"] = strictInt(a["trusted_subscription_upload_limit"], 0, 20)
		case "savesecuritysettings":
			changes = rateConfig(a)
			changes["allow_standard_users_local_webhooks"] = integer(truth(a["allow_standard_users_local_webhooks"]))
			changes["local_webhook_notifications_allowlist"] = allowLocalTargets(trimmed(a["local_webhook_notifications_allowlist"]))
		case "savenotificationproviders":
			p.app.saveNoticeProviders(u, a, cfg)
		case "savesmtpsettings":
			changes = p.app.smtpInput(a, cfg)
			if trimmed(changes["smtp_address"]) == "" {
				if truth(cfg["require_email_verification"]) {
					fail(invalid("Email verification needs a mail server."))
				}
				changes["smtp_password"] = ""
			} else if !validSMTP(changes, u.outbound()) {
				fail(invalid("Invalid SMTP settings."))
			}
		case "updatenotification":
			changes["update_notification"] = integer(truth(a["notificationEnabled"]))
		default:
			fail(invalid("Unknown setting."))
		}
		if r := p.app.unmanaged(changes); len(r) > 0 {
			u.edit("admin", r, "id=?", cfg["id"])
		}
	})
	p.success(row{"message": p.t("success")})
}
func (p *page) adminAccounts(action string) {
	a := p.rowIn
	res := row{"message": p.t("success")}
	if action == "permanentlydeleteuser" {
		p.removeAccount(asID(a["userId"]), true)
		p.success(res)
		return
	}
	var hash string
	if action == "resetuserpassword" {
		res["temporaryPassword"] = randomHex(14) + "4!Z"
		hash = passwordHash(str(res["temporaryPassword"]))
	} else if action == "adduser" {
		accountData(a)
		hash = passwordHash(str(a["password"]))
	}
	p.write(func(u *unit) {
		switch action {
		case "generateinvitecode":
			res["code"] = randomHex(12)
			id := u.insert("invite_codes", row{"created_by": 1, "code": res["code"], "max_uses": strictInt(coalesce(a["maxUses"], 1), 1, 1000000)})
			res["id"] = id
			return
		case "deleteinvitecode", "permanentlydeleteinvitecode":
			id := asID(a["inviteCodeId"])
			if action == "deleteinvitecode" {
				u.exec("UPDATE invite_codes SET deleted=1,deleted_at=datetime('now') WHERE id=? AND deleted=0", id)
			} else {
				u.must("Deleted invitation", "SELECT id FROM invite_codes WHERE id=? AND deleted=1", id)
				u.exec("DELETE FROM invite_code_usages WHERE invite_code_id=?", id)
				u.exec("DELETE FROM invite_codes WHERE id=?", id)
			}
			return
		case "adduser":
			u.exec("UPDATE admin SET login_disabled=0")
			account := u.createAccount(merge(row{"language": p.lang, "main_currency": u.val("SELECT code FROM currencies WHERE id=? AND user_id=1", p.user["main_currency"])}, a), hash, "admin")
			res["userId"] = account["id"]
			return
		}
		id := asID(a["userId"])
		if id <= 1 {
			fail(fault(403, "forbidden", "The primary administrator is protected."))
		}
		usr := u.must("Account", "SELECT username,account_status FROM user WHERE id=?", id)
		trash := usr["account_status"] == "trashed"
		if trash != (action == "restoreuser" || action == "updatescheduleddeleteat") {
			fail(invalid("Invalid account state."))
		}
		switch action {
		case "deleteuser":
			reason := trimmed(a["reason"])
			if reason == "" || len(reason) > 2000 {
				fail(invalid(p.t("recycle_bin_reason_required")))
			}
			u.exec("UPDATE user SET account_status='trashed',trash_reason=?,trashed_at=datetime('now'),scheduled_delete_at=datetime('now','+30 days') WHERE id=?", reason, id)
			res["message"] = p.t("user_moved_to_recycle_bin")
		case "restoreuser":
			u.exec("UPDATE user SET account_status='active',trash_reason=NULL,trashed_at=NULL,scheduled_delete_at=NULL WHERE id=?", id)
		case "updatescheduleddeleteat":
			date, e := time.ParseInLocation("2006-01-02T15:04", str(a["scheduledDeleteAt"]), p.now.Location())
			if e != nil || !date.After(p.now) {
				fail(invalid("Select a future date."))
			}
			u.exec("UPDATE user SET scheduled_delete_at=? WHERE id=?", date.UTC().Format(time.DateTime), id)
			res["scheduledDeleteAt"] = date.Format(time.DateTime)
			res["datetimeLocal"] = date.Format("2006-01-02T15:04")
		case "resetuserpassword":
			u.exec("UPDATE user SET password=? WHERE id=?", hash, id)
			u.exec("DELETE FROM password_resets WHERE user_id=?", id)
			res["username"] = usr["username"]
		case "updateusergroup":
			group := str(a["userGroup"])
			if group != "free" && group != "trusted" {
				fail(invalid("Unknown account type."))
			}
			u.exec("UPDATE user SET user_group=? WHERE id=?", group, id)
		default:
			fail(invalid("Unknown account operation."))
		}
	})
	p.success(res)
}
