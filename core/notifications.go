package main

import (
	"net"
	"net/url"
	"regexp"
	"slices"
	"strings"
)

var notificationColumns = map[string][]string{
	"email":    {"smtp_address", "smtp_port", "smtp_username", "smtp_password", "encryption", "from_email", "other_emails"},
	"telegram": {"bot_token", "chat_id"}, "pushover": {"user_key", "token"}, "serverchan": {"sendkey"}, "pushplus": {"token"},
	"gotify": {"url", "token", "ignore_ssl"}, "ntfy": {"host", "topic", "headers", "ignore_ssl"},
	"webhook": {"url", "request_method", "headers", "payload", "cancelation_payload", "ignore_ssl"},
	"discord": {"webhook_url", "bot_username", "bot_avatar_url"}, "mattermost": {"webhook_url", "bot_username", "bot_icon_emoji"},
}
var noticeAliases = map[string][]string{
	"smtp_address": {"smtpaddress"}, "smtp_port": {"smtpport"}, "smtp_username": {"smtpusername"}, "smtp_password": {"smtppassword"},
	"from_email": {"fromemail"}, "other_emails": {"otheremails"}, "webhook_url": {"url"}, "bot_token": {"bottoken"}, "chat_id": {"chatid"},
	"url": {"webhook_url", "gotify_url"}, "request_method": {"requestmethod"}, "headers": {"customheaders"}, "bot_avatar_url": {"bot_avatar"},
}
var noticeDestination = map[string][]string{
	"email":   {"smtp_address", "smtp_port", "smtp_username", "encryption"},
	"webhook": {"url", "ignore_ssl"}, "gotify": {"url", "ignore_ssl"}, "ntfy": {"host", "ignore_ssl"},
}
var topicPattern = regexp.MustCompile("^[A-Za-z0-9_-]{1,128}$")
var sendKeyPattern = regexp.MustCompile("^[A-Za-z0-9_-]{6,512}$")
var telegramToken = regexp.MustCompile("^[0-9]+:[A-Za-z0-9_-]+$")

func secretNotice(kind, key string) bool {
	return slices.Contains(privateNoticeFields, key) || kind == "webhook" && key == "url"
}
func noticeInput(kind string, in, old row) row {
	r := row{"enabled": integer(truth(coalesce(in["enabled"], old["enabled"])))}
	kept := false
	for _, k := range notificationColumns[kind] {
		val, ok := in[k]
		for _, alias := range noticeAliases[k] {
			if ok {
				break
			}
			val, ok = in[alias]
		}
		if secretNotice(kind, k) {
			if truth(in["clear_"+k]) {
				val = ""
				ok = true
			} else if !ok || trimmed(val) == "" || trimmed(val) == "********" {
				val = old[k]
				ok = true
				if trimmed(val) != "" && k != "url" {
					kept = true
				}
			}
		}
		if !ok {
			val = old[k]
		}
		s := trimmed(val)
		switch k {
		case "enabled", "ignore_ssl":
			r[k] = integer(truth(val))
			continue
		case "smtp_password":
			s = str(val)
		case "smtp_port":
			if s != "" {
				r[k] = strictInt(s, 1, 65535)
				continue
			}
		case "request_method":
			s = strings.ToUpper(filled(s, "POST"))
		case "encryption":
			s = strings.ToLower(filled(s, "tls"))
		case "headers", "payload", "cancelation_payload", "other_emails":
			if len(s) > 64<<10 || strings.ContainsRune(s, 0) {
				fail(invalid("Invalid notification settings."))
			}
			r[k] = s
			continue
		}
		if !simpleValue(s, 8192) {
			fail(invalid("Invalid notification setting."))
		}
		r[k] = s
	}
	if kept {
		for _, k := range noticeDestination[kind] {
			if str(old[k]) != str(r[k]) {
				fail(invalid("Re-enter the credential when changing the destination or encryption."))
			}
		}
	}
	return r
}

// Resolve shared credentials only when the corresponding destination is
// inherited. Never attach instance headers to a URL chosen by an account.
func resolveNotice(kind string, custom, shared row) row {
	cfg := merge(custom)
	switch kind {
	case "telegram":
		cfg["bot_token"] = filled(cfg["bot_token"], str(shared["telegram_bot_token"]))
	case "pushover":
		cfg["token"] = filled(cfg["token"], str(shared["pushover_token"]))
	case "gotify":
		cfg["url"] = filled(cfg["url"], str(shared["gotify_server"]))
	case "ntfy":
		if trimmed(cfg["host"]) == "" {
			cfg["host"] = shared["ntfy_server"]
			cfg["headers"] = filled(cfg["headers"], str(shared["ntfy_headers"]))
			cfg["ignore_ssl"] = 0
		}
	}
	return cfg
}
func (d destinations) specificHost(raw string) bool {
	v, e := url.Parse(raw)
	if e != nil {
		return false
	}
	port := v.Port()
	if port == "" {
		port = "443"
		if v.Scheme == "http" {
			port = "80"
		}
	}
	return d.allowed[strings.ToLower(net.JoinHostPort(v.Hostname(), port))]
}
func validNotice(k string, c row, d destinations) bool {
	field := func(key string) string { return trimmed(c[key]) }
	remote := func(key string) bool {
		raw := field(key)
		if !d.permits(raw) {
			return false
		}
		if truth(c["ignore_ssl"]) && !d.specificHost(raw) {
			return false
		}
		if (k == "ntfy" || k == "gotify") && strings.Contains(raw, "?") {
			return false
		}
		return true
	}
	switch k {
	case "email":
		return validSMTP(c, d)
	case "telegram":
		return telegramToken.MatchString(field("bot_token")) && field("chat_id") != ""
	case "pushover":
		return field("token") != "" && field("user_key") != ""
	case "pushplus":
		return field("token") != ""
	case "serverchan":
		return sendKeyPattern.MatchString(field("sendkey"))
	case "discord", "mattermost":
		return remote("webhook_url")
	case "gotify":
		return remote("url") && field("token") != ""
	case "ntfy":
		_, ok := customHeaders(field("headers"))
		return remote("host") && topicPattern.MatchString(field("topic")) && ok
	case "webhook":
		_, ok := customHeaders(field("headers"))
		return remote("url") && slices.Contains([]string{"GET", "PUT", "POST"}, filled(c["request_method"], "POST")) && ok
	}
	return false
}
func (p *page) notifications() {
	n := strings.TrimPrefix(p.path, "endpoints/notifications/")
	p.privateGuard()
	if n == "savenotificationsettings" {
		days := strictInt(p.rowIn["days"], 0, 365)
		p.write(func(u *unit) {
			u.updateSetting("notification_settings", row{"days": days, "period_summary_at_period_start": integer(truth(p.rowIn["period_summary_at_period_start"]))})
		})
		p.success(row{"message": p.t("notifications_saved", "Saved")})
		return
	}
	if len(n) < 5 || !(strings.HasPrefix(n, "test") || strings.HasPrefix(n, "save")) || !strings.HasSuffix(n, "notifications") {
		fail(missing("Notification channel"))
	}
	kind := strings.TrimSuffix(n[4:], "notifications")
	if _, ok := notificationColumns[kind]; !ok {
		fail(missing("Notification channel"))
	}
	p.noticeChannel(kind, n[:4] == "test")
}
func (p *page) noticeChannel(kind string, testing bool) {
	if _, ok := notificationColumns[kind]; !ok {
		fail(invalid("Unknown channel."))
	}
	a := p.rowIn
	instanceSMTP := kind == "email" && truth(a["instance_smtp"])
	if instanceSMTP {
		p.requireAdmin()
		if !testing || p.api && p.path != "api/admin/test_smtp" {
			fail(invalid("Invalid SMTP action."))
		}
	}
	table := kind + "_notifications"
	var cfg row
	var d destinations
	valid := false
	p.with(!testing, func(u *unit) {
		d = u.outbound()
		shared := p.app.instance(u)
		old := u.ownedSetting(table)
		if instanceSMTP {
			old = shared
		}
		var personal row
		if instanceSMTP {
			personal = p.app.smtpInput(a, old)
		} else {
			personal = noticeInput(kind, a, old)
		}
		cfg = resolveNotice(kind, personal, shared)
		valid = validNotice(kind, cfg, d)
		if !testing {
			if !valid && truth(personal["enabled"]) {
				fail(invalid(p.t("fill_mandatory_fields")))
			}
			u.updateSetting(table, personal)
		}
	})
	if !testing {
		p.success(row{"message": p.t("notifications_saved", "Saved")})
		return
	}
	test := noticeMessage{title: p.t("wallos_notification", "Wallos"), text: p.t("test_notification", "Test notification"), recipients: []string{str(p.user["email"])},
		vars: row{"days_until": 1, "subscription_name": "Test Subscription", "subscription_price": "10.00", "subscription_currency": "USD", "subscription_category": "Example", "subscription_date": iso(p.now), "subscription_payer": "Wallos", "subscription_days_until_payment": 1, "subscription_notes": "", "subscription_url": "https://example.com", "period_summary": ""}}
	if !valid || !deliverNotice(p.ctx, d, kind, cfg, test) {
		p.json(row{"status": "Error", "success": false, "message": p.t("notification_failed", "Could not deliver the message.")})
		return
	}
	p.success(row{"message": p.t("notification_sent", "Test notification sent.")})
}
