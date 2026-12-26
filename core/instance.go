package main

import (
	"errors"
	"net/url"
	"os"
	"strings"
)

var instanceVariables = map[string]string{
	"local_webhook_notifications_allowlist": "SSRF_ALLOWLIST", "smtp_address": "WALLOS_SMTP_HOST", "smtp_port": "WALLOS_SMTP_PORT", "encryption": "WALLOS_SMTP_ENCRYPTION",
	"smtp_username": "WALLOS_SMTP_USERNAME", "smtp_password": "WALLOS_SMTP_PASSWORD", "from_email": "WALLOS_SMTP_FROM",
	"server_url": "WALLOS_SERVER_URL", "telegram_bot_token": "WALLOS_TELEGRAM_BOT_TOKEN", "ntfy_server": "WALLOS_NTFY_SERVER",
	"ntfy_headers": "WALLOS_NTFY_HEADERS", "gotify_server": "WALLOS_GOTIFY_SERVER", "pushover_token": "WALLOS_PUSHOVER_TOKEN",
}
var instanceSecrets = []string{"smtp_password", "telegram_bot_token", "ntfy_headers", "pushover_token"}

// Do not write deployment-supplied values to SQLite. Refuse an unreadable
// mounted secret instead of silently substituting an old database password.
func (app *application) loadInstance() error {
	managed := row{}
	for col, name := range instanceVariables {
		if val := env(name, ""); val != "" {
			managed[col] = val
		}
	}
	for _, col := range instanceSecrets {
		key := instanceVariables[col] + "_FILE"
		if file := env(key, ""); file != "" {
			f, e := os.Open(file)
			if e != nil {
				return errors.New("cannot open " + key)
			}
			b, e := readLimit(f, 64<<10)
			f.Close()
			if e != nil || len(strings.TrimSpace(string(b))) == 0 {
				return errors.New("check mounted secret " + key)
			}
			managed[col] = strings.TrimSpace(string(b))
		}
	}
	if app.publicURL == "" {
		app.publicURL = strings.TrimSuffix(str(managed["server_url"]), "/")
	}
	if app.publicURL != "" {
		u, e := url.Parse(app.publicURL)
		if e != nil || !webURL(app.publicURL) || u.RawQuery != "" || u.Fragment != "" || u.Path != "" {
			return errors.New("public URL must be an HTTP(S) origin")
		}
		managed["server_url"] = app.publicURL
	}
	if raw, ok := os.LookupEnv("SSRF_ALLOWLIST"); ok {
		if e := capture(func() { managed["local_webhook_notifications_allowlist"] = allowLocalTargets(raw) }); e != nil {
			return errors.New("invalid SSRF_ALLOWLIST, expected exact host:port entries")
		}
	}
	app.managed = managed
	return nil
}
func (app *application) instance(u *unit) row {
	cfg := merge(u.one("SELECT * FROM admin LIMIT 1"), omit(u.one("SELECT * FROM instance_notifications WHERE id=1"), "id"), app.managed)
	if active, ok := app.oidcManaged["enabled"]; ok {
		cfg["oidc_oauth_enabled"] = active
	}
	return cfg
}
func (app *application) unmanaged(fields row) row {
	r := row{}
	for k, v := range fields {
		if _, managed := app.managed[k]; !managed {
			r[k] = v
		}
	}
	return r
}

func providerVariables() map[string]string {
	result := map[string]string{"issuer": "OIDC_ISSUER"}
	for _, names := range []map[string]string{oidcVariables, oidcFlags} {
		for k, v := range names {
			result[k] = "OIDC_" + v
		}
	}
	return result
}
func managedLabels(config row, variables map[string]string) row {
	r := row{}
	for k := range config {
		if name := variables[k]; name != "" {
			if env(name+"_FILE", "") != "" {
				name += "_FILE"
			}
			if (k == "authorization_url" || k == "user_info_url" || k == "logout_url" || k == "token_url") && env(name, "") == "" && config["issuer"] != nil {
				name = "OIDC_ISSUER"
			}
			r[k] = name
		}
	}
	return r
}
func secretFlags(cfg row, fields []string) row {
	r := row{}
	for _, k := range fields {
		r[k] = trimmed(cfg[k]) != ""
	}
	return r
}
func maskFields(cfg row, fields ...string) row {
	r := merge(cfg)
	for _, k := range fields {
		if trimmed(r[k]) != "" {
			r[k] = "********"
		}
	}
	return r
}

func (app *application) smtpInput(a, cfg row) row {
	values := merge(a, pick(app.managed, smtpFields...))
	// Treat a deployment password as retained even if the request supplies a
	// different value. Its destination must be controlled by the deployment.
	if _, managed := app.managed["smtp_password"]; managed {
		values["smtp_password"] = ""
		delete(values, "clear_smtp_password")
	}
	return pick(noticeInput("email", values, cfg), smtpFields...)
}

var sharedProviderFields = []string{"ntfy_headers", "ntfy_server", "gotify_server", "telegram_bot_token", "pushover_token"}

func (app *application) saveNoticeProviders(u *unit, input, cfg row) {
	patch := row{}
	d := u.outbound()
	for _, k := range sharedProviderFields {
		if _, managed := app.managed[k]; managed {
			continue
		}
		v, ok := input[k]
		clear := truth(input["clear_"+k])
		if !ok && !clear {
			continue
		}
		s := trimmed(v)
		if clear {
			s = ""
		} else if k != "gotify_server" && k != "ntfy_server" && (s == "" || s == "********") {
			continue
		}
		if s != "" {
			switch k {
			case "ntfy_headers":
				if _, ok := customHeaders(s); !ok {
					fail(invalid("Invalid notification headers."))
				}
			case "ntfy_server", "gotify_server":
				s = strings.TrimRight(s, "/")
				if strings.ContainsAny(s, "?#") || !d.permits(s) {
					fail(invalid("Invalid notification URL."))
				}
			case "telegram_bot_token":
				if !telegramToken.MatchString(s) || len(s) > 1024 {
					fail(invalid("Invalid Telegram token."))
				}
			default:
				if !simpleValue(s, 1024) {
					fail(invalid("Invalid notification service token."))
				}
			}
		}
		patch[k] = s
	}
	if len(patch) == 0 {
		return
	}
	if host, ok := patch["ntfy_server"]; ok && host != cfg["ntfy_server"] && trimmed(cfg["ntfy_headers"]) != "" && patch["ntfy_headers"] == nil {
		fail(invalid("Re-enter or clear headers before changing ntfy servers."))
	}
	u.edit("instance_notifications", patch, "id=1")
}
