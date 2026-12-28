use crate::*;
pub static RELEASE_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:-remastered\.[0-9]+)?$").unwrap());
pub fn newer_release(s: &str) -> bool {
    if !RELEASE_ID.is_match(s) {
        return false;
    }
    let parse = |v: &str| {
        v.trim_start_matches('v')
            .replace("-remastered.", ".")
            .split('.')
            .map(|s| s.parse::<u64>().unwrap_or_default())
            .collect::<Vec<_>>()
    };
    parse(s) > parse(VERSION)
}

impl Page<'_> {
    pub fn admin_endpoint(&mut self) -> Web {
        self.require_admin()?;
        self.private_guard()?;
        let action = self.path.trim_start_matches("endpoints/admin/");
        match action {
            "saveopenregistrations"
            | "saveimagesettings"
            | "savesecuritysettings"
            | "savesmtpsettings"
            | "savenotificationproviders"
            | "updatenotification" => self.admin_setting(action),
            "adduser"
            | "deleteuser"
            | "restoreuser"
            | "permanentlydeleteuser"
            | "updatescheduleddeleteat"
            | "updateusergroup"
            | "resetuserpassword"
            | "generateinvitecode"
            | "deleteinvitecode"
            | "permanentlydeleteinvitecode" => self.admin_accounts(action),
            "accesslogs"
            | "securityanomalies"
            | "clearaccesslogs"
            | "clearsecurityanomalies"
            | "runtimeobservability" => self.log_command(action),
            "ratelimitpresets" => self.rate_preset(),
            "requestcacherefresh" => self.refresh_marker(),
            "systemmaintenance" => self.maintain(),
            "deleteunusedlogos" => self.cleanup_logos(),
            "enableoidc" | "saveoidcsettings" => self.configure_provider(action),
            _ => Ok(not_found()),
        }
    }

    fn admin_users(&self, u: &Unit, v: &mut J) -> Result<()> {
        let mut active = vec![];
        let mut deleted = vec![];
        let users = u.rows("SELECT \
                            a.id,a.username,a.email,a.user_group,a.account_status,a.trash_reason,a.trashed_at,a.scheduled_delete_at,
                            (SELECT count(*) FROM subscriptions s WHERE s.user_id=a.id) AS \
                            subscription_count,
                            (SELECT count(*) FROM subscription_uploaded_images i WHERE i.user_id=a.id) AS \
                            subscription_image_count,
                            (SELECT count(*) FROM uploaded_avatars f WHERE f.user_id=a.id) AS \
                            avatar_count FROM user a ORDER BY a.id", vec![])?;
        for mut user in users {
            user["primary"] = (user["id"].i() == 1).into();
            user["user_group"] = user["user_group"].or_text("free").into();
            user["userGroupLabel"] = self
                .t(&format!("{}_user_group", user["user_group"].s()))
                .into();
            if user["primary"].yes() {
                user["user_group"] = self.t("administrator_user_group").into()
            }
            if user["account_status"] == "trashed" {
                let stamp = local_stamp(&user["scheduled_delete_at"], self.now.time_zone().clone());
                user["trashed_at"] =
                    local_stamp(&user["trashed_at"], self.now.time_zone().clone()).into();
                if let Some(short) = stamp.get(..16) {
                    user["scheduledDeleteLocalValue"] = short.replace(' ', "T").into()
                }
                user["scheduled_delete_at"] = stamp.into();
                user["subscription_uploaded_image_count"] =
                    user["subscription_image_count"].clone();
                deleted.push(user)
            } else {
                active.push(user)
            }
        }
        v["loginDisabledAllowed"] = (self.local_login()
            && active.len() == 1
            && deleted.is_empty()
            && !self.admin["registrations_open"].yes()
            && !self.user["totp_enabled"].yes()
            && !self.admin["oidc_oauth_enabled"].yes())
        .into();
        v["userCount"] = active.len().into();
        v["trashedUserCount"] = deleted.len().into();
        v["users"] = J::Array(active);
        v["trashedUsers"] = J::Array(deleted);
        let mut available = vec![];
        let mut used = vec![];
        for mut invite in u.rows(
            "SELECT i.*,a.username AS creator_name,(SELECT \
             group_concat(used_by_username,', ') FROM invite_code_usages WHERE \
             invite_code_id=i.id) AS names FROM invite_codes i LEFT JOIN user a ON \
             a.id=i.created_by ORDER BY i.id DESC",
            vec![],
        )? {
            invite["usageSummary"] = invite["names"]
                .or_text(&self.t("invite_code_unused"))
                .into();
            if invite["deleted"].yes() {
                used.push(invite)
            } else {
                available.push(invite)
            }
        }
        v["activeInviteCodeCount"] = available.len().into();
        v["deletedInviteCodeCount"] = used.len().into();
        v["activeInviteCodes"] = J::Array(available);
        v["deletedInviteCodes"] = J::Array(used);
        Ok(())
    }

    pub fn admin_page(&self, v: &mut J) -> Result<()> {
        self.require_admin()?;
        if self.privacy() {
            v["protected"] = true.into();
            return Ok(());
        }
        v["sections"] = J::Array(
            [
                ("registrations", "registrations"),
                ("users", "user_management"),
                ("recycle-bin", "recycle_bin"),
                ("image-settings", "subscription_image_settings"),
                ("invite-codes", "invite_code_management"),
                ("oidc", "oidc_settings"),
                ("smtp", "smtp_settings"),
                ("providers", "instance_notifications"),
                ("security", "security_settings"),
                ("access-logs", "access_logs"),
                ("maintenance", "maintenance_tasks"),
                ("backup", "backup_and_restore"),
            ]
            .into_iter()
            .map(|(key, label)| json!({"id": format!("admin-{key}"), "label": self.t(label)}))
            .collect(),
        );
        self.read(|u| {
            let cfg = self.app.instance(u)?;
            v["smtpConfigured"] = (!cfg["smtp_password"].s().trim().is_empty()).into();
            v["cfg"] = cfg.omit(&INSTANCE_SECRETS.join(" "));
            v["managed"] = managed_labels(&self.app.managed, &INSTANCE_VARS);
            v["configured"] = secret_flags(&cfg, &INSTANCE_SECRETS);
            v["notificationProviders"] = json!([
                {
                    "title": "instance_telegram_bot",
                    "explanation": "instance_telegram_bot_info",
                    "key": "telegram_bot_token",
                    "keyLabel": "telegram_bot_token"
                },
                {
                    "title": "instance_pushover_application",
                    "explanation": "instance_pushover_application_info",
                    "key": "pushover_token",
                    "keyLabel": "pushover_application_token"
                },
                {
                    "title": "instance_gotify_server",
                    "explanation": "instance_gotify_server_info",
                    "server": "gotify_server"
                },
                {
                    "title": "instance_ntfy_server",
                    "explanation": "instance_ntfy_server_info",
                    "server": "ntfy_server",
                    "key": "ntfy_headers",
                    "keyLabel": "custom_headers"
                }
            ]);
            v["version"] = format!("v{VERSION}").into();
            v["latestVersion"] = cfg["latest_version"].or_text(v["version"].s()).into();
            v["hasUpdate"] = newer_release(v["latestVersion"].s()).into();
            self.admin_users(u, v)?;
            let mut oidc = self.app.provider(u)?;
            oidc["client_secret_configured"] =
                (!oidc.take_key("client_secret").s().trim().is_empty()).into();
            v["oidc"] = oidc;
            v["oidcManaged"] = managed_labels(&self.app.oidc_managed, &PROVIDER_VARS);
            let mut presets = u.rows(
                "SELECT id,name,config_json FROM rate_limit_presets ORDER BY name,id",
                vec![],
            )?;
            for preset in &mut presets {
                // Only localize the original built-in labels in the view model.
                // Custom presets and the stored names are left untouched.
                let label = match (preset["id"].i(), preset["name"].s()) {
                    (1, "测试用极低速率限制预设") => Some("rate_limit_preset_test"),
                    (2, "常规速率限制预设") => Some("rate_limit_preset_regular"),
                    (3, "推荐常规速率限制预设") => Some("rate_limit_preset_recommended"),
                    _ => None,
                };
                if let Some(key) = label {
                    preset["name"] = self.t(key).into()
                }
                preset["config"] = preset.take_key("config_json").parse_or(J::Null)
            }
            v["rateLimitPresetsJson"] = compact(&presets).into();
            v["rateLimitPresets"] = J::Array(presets);
            let info = self.runtime_data(u)?;
            let counts = &info["counts"];
            v.extend_from(json!({
                "securityAnomalyCount": counts["security_total"],
                "securityAnomalyRecentCount": counts["security_recent_24h"],
                "clientRuntimeRecentCount": counts["client_runtime_24h"],
                "requestFailureRecentCount": counts["request_failure_24h"],
                "slowRequestRecentCount": counts["slow_request_24h"],
                "totalRequestLogCount": counts["request_total"],
                "recentRequestLogCount": counts["request_recent"],
                "serviceWorkerVersionSummary": VERSION,
                "securityAnomalyTypeSummary": info["type_summary"],
                "adminCacheRefreshRequestedAt": info["cache_refresh"]["requested_at_display"],
                "topSlowRequestGroups": info["top_slow_request_groups"],
                "recentSlowRequests": info["recent_slow_requests"],
                "recentSecurityAnomalies": info["recent_anomalies"]
            }));
            Ok(())
        })?;
        v["allowedImages"] = self
            .msg(
                "subscription_image_allowed_extensions_info",
                &["JPG, JPEG, PNG, GIF, WebP".into()],
            )
            .into();
        v["logosToDelete"] = self.unused_logos()?.len().into();
        let storage = self.storage()?;
        v["maintenanceStorageSummaryJson"] = compact(&storage).into();
        v["overview"] = self.overview(&storage)?;
        v["maintenanceRetentionSummary"] = json!({
            "request_log_retention_days": 30,
            "security_anomaly_retention_days": 30,
            "rate_limit_usage_retention_days": 2,
            "maintenance_action_log_retention_days": 90,
            "maintenance_action_recent_limit": 20
        });
        v["maintenanceRecommendationSummaryJson"] =
            compact(&self.recommendations(&storage)?).into();
        let (logs, summary) = self.action_history()?;
        v["maintenanceActionSummaryJson"] = compact(&summary).into();
        v["maintenanceActionLogsJson"] = compact(&logs).into();
        let (loc, days, _) = self.app.backup_config()?;
        v["backupRetentionDays"] = days.into();
        v["backupRetentionNotice"] = self
            .msg("backup_retention_notice_dynamic", &[days.into()])
            .into();
        let title = self.t("backup");
        v["backupProgressLabels"] = json!({
            "panel_title": title,
            "idle_message": title,
            "starting_message": format!("{title}…")
        });
        let mut backups = self.app.backups(loc.clone())?;
        v["recentBackupCount"] = backups.len().into();
        backups.truncate(20);
        for b in &mut backups {
            b["modeLabel"] = self.t(&format!("backup_type_{}", b["mode"].s())).into();
            b["modeClass"] = b["mode"].clone()
        }
        v["latestBackup"] = backups.first().cloned().unwrap_or_else(|| json!({}));
        v["recentBackups"] = J::Array(backups);
        v["timezoneOptions"] = J::Array(
            ZONES
                .iter()
                .map(|&name| {
                    json!({
                        "value": name,
                        "label": name,
                        "selected": loc.iana_name()==Some(name)
                    })
                })
                .collect(),
        );
        Ok(())
    }
}
