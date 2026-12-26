package main

import (
	"slices"
	"strings"
)

var appJobs = map[string]string{
	"checkforupdates": "updates", "sendnotifications": "reminders", "sendcancellationnotifications": "cancellations",
	"sendresetpasswordemails": "account-mail", "sendverificationemails": "account-mail",
	"updateexchange": "exchange", "updatenextpayment": "renew", "storetotalyearlycost": "cost-history",
	"generaterecommendations": "recommendations",
}

func (p *page) mobileAdmin(method string, write bool) {
	a := p.rowIn
	if !truth(p.user["mobile_write"]) {
		fail(fault(403, "read_only", "Sign in to the app to administer the instance."))
	}
	if write && slices.Contains([]string{"admin/add_user", "admin/delete_user", "admin/backup", "admin/restore"}, method) {
		p.confirmAccount(str(a["current_password"]))
	}
	switch method {
	case "admin/get_users":
		var users []row
		p.read(func(u *unit) {
			users = u.rows("SELECT id,username,email FROM user WHERE account_status='active' ORDER BY id")
		})
		p.success(row{"title": "users", "users": users})
	case "admin/get_admin_settings":
		settings := maskFields(omit(p.admin, "id"), instanceSecrets...)
		p.success(row{"title": "admin_settings", "admin_settings": settings, "managed_fields": managedLabels(p.app.managed, instanceVariables), "current_version": "v" + release, "unused_logos": len(p.app.unusedLogos(p))})
	case "admin/get_oidc_settings":
		var provider row
		p.read(func(u *unit) { provider = p.app.provider(u) })
		p.success(row{"title": "oidc_settings", "oidc_enabled": truth(provider["enabled"]), "oidc_settings": maskFields(omit(provider, "id", "enabled"), "client_secret"), "managed_fields": managedLabels(p.app.oidcManaged, providerVariables())})
	case "admin/set_admin_settings":
		p.mobileSaveInstance()
	case "admin/test_smtp":
		a["instance_smtp"] = true
		p.noticeChannel("email", true)
	case "admin/set_oidc_settings", "admin/set_disable_password_login":
		v := row{}
		if method == "admin/set_disable_password_login" {
			if _, managed := p.app.oidcManaged["password_login_disabled"]; managed {
				fail(fault(403, "managed", "Managed by deployment."))
			}
			v["oidcPasswordLoginDisabled"] = strictInt(a["disable"], 0, 1)
		} else {
			for field, suffix := range oidcFields {
				if value, ok := a[field]; ok {
					v["oidc"+suffix] = value
				}
			}
			if a["oidc_enabled"] != nil {
				v["oidcEnabled"] = a["oidc_enabled"]
			}
		}
		p.rowIn = v
		if len(v) == 1 && v["oidcEnabled"] != nil {
			p.configureProvider("enableoidc")
		} else {
			p.configureProvider("saveoidcsettings")
		}
	case "admin/add_user":
		p.adminAccounts("adduser")
	case "admin/delete_user":
		a["userId"] = coalesce(a["userId"], a["id"])
		a["reason"] = filled(a["reason"], "Wallos App")
		p.adminAccounts("deleteuser")
	case "admin/delete_unused_logos":
		p.cleanupLogos()
	case "admin/backup", "admin/restore":
		p.backupEndpoint(strings.TrimPrefix(method, "admin/"))
	case "admin/run_job":
		p.maintenanceTask()
	default:
		fail(missing("Administration operation"))
	}
}

func (p *page) maintenanceTask() {
	name := appJobs[trimmed(p.rowIn["job"])]
	if name == "" {
		fail(invalid("Unknown maintenance job."))
	}
	p.read(func(u *unit) { p.requireAdmin() })
	if name == "recommendations" {
		// Use the scheduling policy selected by each account. Never run manual-
		// only providers in a global maintenance call.
		for _, schedule := range []string{"weekly", "monthly"} {
			for _, account := range p.app.jobAccounts(p.ctx) {
				task := "ai-" + schedule
				accountPage := p.app.jobPage(p.ctx, account, p.now)
				if accountPage.jobEnabled(task) && userJobDue(task, accountPage.now) {
					p.app.scheduled(p.ctx, task+"/"+str(accountPage.uid), iso(accountPage.now), func() { accountPage.userJob(task) })
				}
			}
		}
	} else {
		fail(p.app.performJob(p.ctx, name))
	}
	if !p.api {
		p.w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		_, _ = p.w.Write([]byte(p.t("success")))
		return
	}
	p.success(row{"output": p.t("success"), "message": p.t("success")})
}

func (p *page) mobileSaveInstance() {
	p.write(func(u *unit) {
		in := p.app.unmanaged(p.rowIn)
		cfg := p.app.instance(u)
		changes := row{}
		if len(pick(in, smtpFields...)) > 0 || in["clear_smtp_password"] != nil {
			smtp := p.app.smtpInput(in, cfg)
			if trimmed(smtp["smtp_address"]) == "" {
				smtp["smtp_password"] = ""
			} else if !validSMTP(smtp, u.outbound()) {
				fail(invalid("Invalid SMTP settings."))
			}
			changes = merge(changes, smtp)
		}
		if in["oidc_oauth_enabled"] != nil && p.app.oidcManaged["enabled"] == nil {
			if truth(in["oidc_oauth_enabled"]) && !providerReady(p.app.provider(u), u.outbound()) {
				fail(invalid("Configure the identity provider first."))
			}
			changes["oidc_oauth_enabled"] = integer(truth(in["oidc_oauth_enabled"]))
		}
		if in["local_webhook_notifications_allowlist"] != nil {
			changes["local_webhook_notifications_allowlist"] = allowLocalTargets(trimmed(in["local_webhook_notifications_allowlist"]))
		}
		for _, k := range []string{"allow_standard_users_local_webhooks", "update_notification"} {
			if in[k] != nil {
				changes[k] = integer(truth(in[k]))
			}
		}
		v := merge(cfg, in, changes)
		policy := p.registrationPolicy(u, row{"open_registrations": v["registrations_open"], "require_email_validation": v["require_email_verification"], "disable_login": v["login_disabled"], "max_users": v["max_users"], "invite_only_registration": v["invite_only_registration"], "server_url": v["server_url"]}, merge(cfg, changes))
		u.edit("admin", p.app.unmanaged(merge(changes, policy)), "id=?", cfg["id"])
		p.app.saveNoticeProviders(u, in, cfg)
	})
	p.success(row{"title": "Updated", "message": p.t("success")})
}
