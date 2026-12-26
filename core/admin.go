package main

import (
	"encoding/json"
	"maps"
	"net/http"
	"strings"
)

func (p *page) adminEndpoint() {
	p.requireAdmin()
	p.privateGuard()
	action := strings.TrimPrefix(p.path, "endpoints/admin/")
	switch action {
	case "saveopenregistrations", "saveimagesettings", "savesecuritysettings", "savesmtpsettings", "savenotificationproviders", "updatenotification":
		p.adminSetting(action)
	case "adduser", "deleteuser", "restoreuser", "permanentlydeleteuser", "updatescheduleddeleteat", "updateusergroup", "resetuserpassword", "generateinvitecode", "deleteinvitecode", "permanentlydeleteinvitecode":
		p.adminAccounts(action)
	case "accesslogs", "securityanomalies", "clearaccesslogs", "clearsecurityanomalies", "runtimeobservability":
		p.logCommand(action)
	case "ratelimitpresets":
		p.ratePreset()
	case "requestcacherefresh":
		p.refreshMarker()
	case "systemmaintenance":
		p.maintain()
	case "deleteunusedlogos":
		p.cleanupLogos()
	case "enableoidc", "saveoidcsettings":
		p.configureProvider(action)
	default:
		http.NotFound(p.w, p.r)
	}
}

var adminSections = [][2]string{
	{"registrations", "registrations"}, {"users", "user_management"}, {"recycle-bin", "recycle_bin"}, {"image-settings", "subscription_image_settings"},
	{"invite-codes", "invite_code_management"}, {"oidc", "oidc_settings"}, {"smtp", "smtp_settings"}, {"providers", "instance_notifications"}, {"security", "security_settings"},
	{"access-logs", "access_logs"}, {"maintenance", "maintenance_tasks"}, {"backup", "backup_and_restore"},
}

func (p *page) adminUsers(u *unit, v row) {
	active, deleted := []row{}, []row{}
	for _, user := range u.rows(`SELECT a.id,a.username,a.email,a.user_group,a.account_status,a.trash_reason,a.trashed_at,a.scheduled_delete_at,
 (SELECT count(*) FROM subscriptions s WHERE s.user_id=a.id) AS subscription_count,
 (SELECT count(*) FROM subscription_uploaded_images i WHERE i.user_id=a.id) AS subscription_image_count,
 (SELECT count(*) FROM uploaded_avatars f WHERE f.user_id=a.id) AS avatar_count FROM user a ORDER BY a.id`) {
		user["primary"] = integer(user["id"]) == 1
		user["user_group"] = filled(user["user_group"], "free")
		user["userGroupLabel"] = p.t(str(user["user_group"]) + "_user_group")
		if user["primary"] == true {
			user["user_group"] = p.t("administrator_user_group")
		}
		if user["account_status"] == "trashed" {
			stamp := localStamp(user["scheduled_delete_at"], p.now.Location())
			user["trashed_at"] = localStamp(user["trashed_at"], p.now.Location())
			user["scheduled_delete_at"] = stamp
			if len(stamp) > 16 {
				user["scheduledDeleteLocalValue"] = strings.Replace(stamp[:16], " ", "T", 1)
			}
			user["subscription_uploaded_image_count"] = user["subscription_image_count"]
			deleted = append(deleted, user)
		} else {
			active = append(active, user)
		}
	}
	v["users"], v["trashedUsers"], v["userCount"], v["trashedUserCount"] = active, deleted, len(active), len(deleted)
	v["loginDisabledAllowed"] = p.localLogin() && len(active) == 1 && len(deleted) == 0 && !truth(p.admin["registrations_open"]) && !truth(p.user["totp_enabled"]) && !truth(p.admin["oidc_oauth_enabled"])
	inUse, used := []row{}, []row{}
	for _, invite := range u.rows(`SELECT i.*,a.username AS creator_name,(SELECT group_concat(used_by_username,', ') FROM invite_code_usages WHERE invite_code_id=i.id) AS names FROM invite_codes i LEFT JOIN user a ON a.id=i.created_by ORDER BY i.id DESC`) {
		invite["usageSummary"] = filled(invite["names"], p.t("invite_code_unused"))
		if truth(invite["deleted"]) {
			used = append(used, invite)
		} else {
			inUse = append(inUse, invite)
		}
	}
	v["activeInviteCodes"], v["deletedInviteCodes"], v["activeInviteCodeCount"], v["deletedInviteCodeCount"] = inUse, used, len(inUse), len(used)
}
func (p *page) adminPage(v row) {
	p.requireAdmin()
	if truth(v["privacy"]) {
		v["protected"] = true
		return
	}
	sections := []row{}
	for _, pair := range adminSections {
		sections = append(sections, row{"id": "admin-" + pair[0], "label": p.t(pair[1])})
	}
	v["sections"] = sections
	p.read(func(u *unit) {
		cfg := p.app.instance(u)
		v["smtpConfigured"] = trimmed(cfg["smtp_password"]) != ""
		v["cfg"] = omit(cfg, instanceSecrets...)
		v["managed"] = managedLabels(p.app.managed, instanceVariables)
		v["configured"] = secretFlags(cfg, instanceSecrets)
		v["notificationProviders"] = []row{
			{"title": "instance_telegram_bot", "explanation": "instance_telegram_bot_info", "key": "telegram_bot_token", "keyLabel": "telegram_bot_token"},
			{"title": "instance_pushover_application", "explanation": "instance_pushover_application_info", "key": "pushover_token", "keyLabel": "pushover_application_token"},
			{"title": "instance_gotify_server", "explanation": "instance_gotify_server_info", "server": "gotify_server"},
			{"title": "instance_ntfy_server", "explanation": "instance_ntfy_server_info", "server": "ntfy_server", "key": "ntfy_headers", "keyLabel": "custom_headers"},
		}
		v["version"] = "v" + release
		v["latestVersion"] = filled(cfg["latest_version"], "v"+release)
		v["hasUpdate"] = newerRelease(str(v["latestVersion"]))
		p.adminUsers(u, v)
		settings := p.app.provider(u)
		settings["client_secret_configured"] = trimmed(settings["client_secret"]) != ""
		v["oidc"] = omit(settings, "client_secret")
		v["oidcManaged"] = managedLabels(p.app.oidcManaged, providerVariables())
		presets := u.rows("SELECT id,name,config_json FROM rate_limit_presets ORDER BY name,id")
		for _, preset := range presets {
			var data row
			_ = json.Unmarshal([]byte(str(preset["config_json"])), &data)
			delete(preset, "config_json")
			preset["config"] = data
		}
		v["rateLimitPresets"] = presets
		v["rateLimitPresetsJson"] = compact(presets)
		info := p.runtimeData(u)
		counts := obj(info["counts"])
		maps.Copy(v, row{"securityAnomalyCount": counts["security_total"], "securityAnomalyRecentCount": counts["security_recent_24h"],
			"clientRuntimeRecentCount": counts["client_runtime_24h"], "requestFailureRecentCount": counts["request_failure_24h"],
			"slowRequestRecentCount": counts["slow_request_24h"], "totalRequestLogCount": counts["request_total"], "recentRequestLogCount": counts["request_recent"],
			"serviceWorkerVersionSummary": release, "securityAnomalyTypeSummary": info["type_summary"], "adminCacheRefreshRequestedAt": obj(info["cache_refresh"])["requested_at_display"],
			"topSlowRequestGroups": info["top_slow_request_groups"], "recentSlowRequests": info["recent_slow_requests"], "recentSecurityAnomalies": info["recent_anomalies"]})
	})
	v["allowedImages"] = p.msg("subscription_image_allowed_extensions_info", "JPG, JPEG, PNG, GIF, WebP")
	v["logosToDelete"] = len(p.app.unusedLogos(p))
	storage := p.storage()
	v["maintenanceStorageSummaryJson"] = compact(storage)
	v["overview"] = p.overview(storage)
	v["maintenanceRetentionSummary"] = row{"request_log_retention_days": 30, "security_anomaly_retention_days": 30, "rate_limit_usage_retention_days": 2, "maintenance_action_log_retention_days": 90, "maintenance_action_recent_limit": 20}
	v["maintenanceRecommendationSummaryJson"] = compact(p.recommendations(storage))
	logs, summary := p.actionHistory()
	v["maintenanceActionSummaryJson"] = compact(summary)
	v["maintenanceActionLogsJson"] = compact(logs)
	loc, days, _ := p.app.backupConfig(p.ctx)
	v["backupRetentionDays"] = days
	v["backupRetentionNotice"] = p.msg("backup_retention_notice_dynamic", days)
	v["backupProgressLabels"] = row{"panel_title": p.t("backup"), "idle_message": p.t("backup"), "starting_message": p.t("backup") + "…"}
	backups := p.app.backups(loc)
	if len(backups) > 0 {
		v["latestBackup"] = backups[0]
	} else {
		v["latestBackup"] = row{}
	}
	for _, b := range backups {
		b["modeLabel"] = p.t("backup_type_" + str(b["mode"]))
		b["modeClass"] = b["mode"]
	}
	v["recentBackupCount"] = len(backups)
	v["recentBackups"] = backups[:min(20, len(backups))]
	options := []row{}
	for _, name := range zones {
		options = append(options, row{"value": name, "label": name, "selected": loc.String() == name})
	}
	v["timezoneOptions"] = options
}
func newerRelease(name string) bool {
	if !releaseID.MatchString(name) {
		return false
	}
	parse := func(s string) []string {
		return strings.Split(strings.Replace(strings.TrimPrefix(s, "v"), "-remastered.", ".", 1), ".")
	}
	current, other := parse(release), parse(name)
	for i, k := range other {
		if integer(k) != integer(current[i]) {
			return integer(k) > integer(current[i])
		}
	}
	return false
}
