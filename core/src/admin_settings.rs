use crate::*;
pub const RATE_CAPS: [(&str, i64); 12] = [
    ("login_rate_limit_max_attempts", 50),
    ("login_rate_limit_block_minutes", 1440),
    ("backend_request_limit_per_minute", 5000),
    ("backend_request_limit_per_hour", 20000),
    ("image_upload_limit_per_minute", 1000),
    ("image_upload_limit_per_hour", 10000),
    ("image_download_limit_per_minute", 10000),
    ("image_download_limit_per_hour", 50000),
    ("image_upload_mb_per_minute", 50000),
    ("image_upload_mb_per_hour", 200000),
    ("image_download_mb_per_minute", 50000),
    ("image_download_mb_per_hour", 200000),
];
pub fn rate_config(input: &J) -> Result<J> {
    let mut out = json!({});
    for (k, max) in RATE_CAPS {
        if let Some(v) = input.get(k) {
            out[k] = int_range(&v.text(), 1, max)?.into()
        }
    }
    if let Some(v) = input.get("advanced_rate_limit_enabled") {
        out["advanced_rate_limit_enabled"] = i64::from(v.yes()).into()
    }
    if out.fields().is_empty() {
        return Err(invalid("Expected rate limits."));
    }
    Ok(out)
}

impl Page<'_> {
    pub fn rate_preset(&self) -> Web {
        let a = &self.input;
        self.write(|u| {
            let action = a["action"].s();
            if action == "delete" {
                u.exec(
                    "DELETE FROM rate_limit_presets WHERE id=?",
                    bind![a["preset_id"].id()?],
                )?;
                return Ok(());
            }
            let mut changes = json!({
                "config_json": compact(&rate_config(&a["config"])?),
                "updated_at": utc_stamp()
            });
            if action == "create" || !a["name"].is_null() {
                let name = a["name"].s().trim();
                if name.len() > 160 || name.is_empty() {
                    return Err(invalid("Invalid preset name."));
                }
                changes["name"] = name.into()
            }
            match action {
                "create" => {
                    changes["created_at"] = changes["updated_at"].clone();
                    u.insert("rate_limit_presets", &changes)?;
                }
                "update" => {
                    if u.edit(
                        "rate_limit_presets",
                        &changes,
                        "id=?",
                        bind![a["preset_id"].id()?],
                    )? == 0
                    {
                        return Err(invalid("No such preset."));
                    }
                }
                _ => return Err(invalid("Invalid preset action.")),
            }
            Ok(())
        })?;
        self.success(json!({"message": self.t("success")}))
    }

    pub fn registration_policy(&self, u: &Unit, a: &J, cfg: &J) -> Result<J> {
        let mut r = json!({
            "registrations_open": i64::from(a["open_registrations"].yes()),
            "max_users": int_range(&a["max_users"].or_text("0"),0,10_000_000)?,
            "require_email_verification": i64::from(a["require_email_validation"].yes()),
            "invite_only_registration": i64::from(a["invite_only_registration"].yes()),
            "login_disabled": i64::from(a["disable_login"].yes())
        });
        if r["login_disabled"].yes()
            && (!self.local_login()
                || r["registrations_open"].yes()
                || u.val("SELECT count(*) FROM user", vec![])?.i() != 1
                || cfg["oidc_oauth_enabled"].yes()
                || self.user["totp_enabled"].yes())
        {
            return Err(invalid(
                "Local sign-in requires a direct private connection and a single account without 2FA, SSO or open registration.",
            ));
        }
        let server = self
            .app
            .managed
            .get("server_url")
            .or_else(|| a.get("server_url"))
            .unwrap_or(&cfg["server_url"])
            .s()
            .trim()
            .trim_end_matches('/');
        if !server.is_empty()
            && (!web_url(server)
                || !url::Url::parse(server).is_ok_and(|u| {
                    u.query().is_none() && u.fragment().is_none() && u.path() == "/"
                }))
        {
            return Err(invalid("Invalid server URL."));
        }
        r["server_url"] = server.into();
        if r["require_email_verification"].yes()
            && (server.is_empty() || !valid_smtp(cfg, &u.outbound()?))
        {
            return Err(invalid("Configure valid SMTP and public URL first."));
        }
        for k in ["custom_edition_title", "custom_edition_subtitle"] {
            if a[k].is_null() {
                continue;
            }
            let val = a[k].s().trim();
            if val.len() > 255 || val.chars().any(char::is_control) {
                return Err(invalid("Invalid title."));
            }
            r[k] = val.into()
        }
        Ok(r)
    }

    pub fn admin_setting(&self, action: &str) -> Web {
        let a = &self.input;
        self.write(|u| {
            let cfg = self.app.instance(u)?;
            let mut changes = json!({});
            match action {
                "saveopenregistrations" => changes = self.registration_policy(u, a, &cfg)?,
                "saveimagesettings" => {
                    for (k, min, max) in [
                        ("subscription_image_max_size_mb", 1, 50),
                        ("subscription_image_external_url_limit", 1, 50),
                        ("trusted_subscription_upload_limit", 0, 20),
                    ] {
                        changes[k] = int_range(&a[k].text(), min, max)?.into()
                    }
                }
                "savesecuritysettings" => {
                    changes = rate_config(a)?;
                    changes["allow_standard_users_local_webhooks"] =
                        i64::from(a["allow_standard_users_local_webhooks"].yes()).into();
                    changes["local_webhook_notifications_allowlist"] =
                        allow_local_targets(a["local_webhook_notifications_allowlist"].s().trim())?
                            .into()
                }
                "savenotificationproviders" => self.app.save_notice_providers(u, a, &cfg)?,
                "savesmtpsettings" => {
                    changes = self.app.smtp_input(a, &cfg)?;
                    if changes["smtp_address"].s().trim().is_empty() {
                        if cfg["require_email_verification"].yes() {
                            return Err(invalid("Email verification needs a mail server."));
                        }
                        changes["smtp_password"] = "".into()
                    } else if !valid_smtp(&changes, &u.outbound()?) {
                        return Err(invalid("Invalid SMTP settings."));
                    }
                }
                "updatenotification" => {
                    changes["update_notification"] =
                        i64::from(a["notificationEnabled"].yes()).into()
                }
                _ => return Err(invalid("Unknown setting.")),
            }
            let data = self.app.unmanaged(changes);
            if !data.fields().is_empty() {
                u.edit("admin", &data, "id=?", bind![cfg["id"]])?;
            }
            Ok(())
        })?;
        self.success(json!({"message": self.t("success")}))
    }

    pub fn admin_accounts(&self, action: &str) -> Web {
        let a = &self.input;
        let mut result = json!({"message": self.t("success")});
        if action == "permanentlydeleteuser" {
            self.remove_account(a["userId"].id()?, true)?;
            return self.success(result);
        }
        let hash = match action {
            "resetuserpassword" => {
                result["temporaryPassword"] = format!("{}4!Z", random(14)).into();
                password_hash(result["temporaryPassword"].s())?
            }
            "adduser" => {
                account_data(a)?;
                password_hash(a["password"].s())?
            }
            _ => String::new(),
        };
        self.write(|u| {
            match action {
                "generateinvitecode" => {
                    result["code"] = random(12).into();
                    result["id"] = u.insert("invite_codes", &json!({
                        "created_by": 1,
                        "code": result["code"],
                        "max_uses": int_range(&a["maxUses"].or_text("1"),1,1_000_000)?
                    }))?.into();
                    return Ok(());
                }
                "deleteinvitecode" | "permanentlydeleteinvitecode" => {
                    let id = a["inviteCodeId"].id()?;
                    if action == "deleteinvitecode" {
                        u.exec("UPDATE invite_codes SET deleted=1,deleted_at=datetime('now') WHERE id=? AND \
                                deleted=0", bind![id])?;
                    } else {
                        u.must("Deleted invitation", "SELECT id FROM invite_codes WHERE id=? AND deleted=1", bind![id])?;
                        u.exec("DELETE FROM invite_code_usages WHERE invite_code_id=?", bind![id])?;
                        u.exec("DELETE FROM invite_codes WHERE id=?", bind![id])?;
                    }
                    return Ok(());
                }
                "adduser" => {
                    u.exec("UPDATE admin SET login_disabled=0", vec![])?;
                    let data = json!({
                        "language": self.lang,
                        "main_currency": u.val("SELECT code FROM currencies WHERE id=? AND user_id=1",bind![self.user["main_currency"]])?
                    }).merge(a.clone());
                    result["userId"] = u.create_account(&data, &hash, "admin")?.take_key("id");
                    return Ok(());
                }
                _ => {}
            }
            let id = a["userId"].id()?;
            if id <= 1 {
                return Err(fault(
                    403,
                    "forbidden",
                    "The primary administrator is protected.",
                ));
            }
            let user = u.must("Account", "SELECT username,account_status FROM user WHERE id=?", bind![id])?;
            if (user["account_status"] == "trashed")
                != matches!(action, "restoreuser" | "updatescheduleddeleteat")
            {
                return Err(invalid("Invalid account state."));
            }
            match action {
                "deleteuser" => {
                    let reason = a["reason"].s().trim();
                    if reason.is_empty() || reason.len() > 2000 {
                        return Err(invalid(self.t("recycle_bin_reason_required")));
                    }
                    u.exec("UPDATE user SET \
                            account_status='trashed',trash_reason=?,trashed_at=datetime('now'),scheduled_delete_at=datetime('now','+30 days') \
                            WHERE id=?", bind![reason, id])?;
                    result["message"] = self.t("user_moved_to_recycle_bin").into()
                }
                "restoreuser" => {
                    u.exec("UPDATE user SET \
                            account_status='active',trash_reason=NULL,trashed_at=NULL,scheduled_delete_at=NULL \
                            WHERE id=?", bind![id])?;
                }
                "updatescheduleddeleteat" => {
                    let stamp =
                        DateTime::strptime("%FT%R", a["scheduledDeleteAt"].s())
                            .ok()
                            .and_then(|d| self.now.time_zone().to_ambiguous_zoned_datetime(d).unambiguous().ok())
                            .filter(|date| date.timestamp() > self.now.timestamp())
                            .ok_or_else(|| invalid("Select a future date."))?;
                    u.exec(
                        "UPDATE user SET scheduled_delete_at=? WHERE id=?",
                        bind![stamp.timestamp().strftime("%F %T").to_string(), id],
                    )?;
                    result["scheduledDeleteAt"] = stamp.strftime("%F %T").to_string().into();
                    result["datetimeLocal"] = stamp.strftime("%FT%R").to_string().into()
                }
                "resetuserpassword" => {
                    u.exec("UPDATE user SET password=? WHERE id=?", bind![hash, id])?;
                    u.exec("DELETE FROM password_resets WHERE user_id=?", bind![id])?;
                    result["username"] = user["username"].clone()
                }
                "updateusergroup" => {
                    let group = a["userGroup"].s();
                    if !matches!(group, "free" | "trusted") {
                        return Err(invalid("Unknown account type."));
                    }
                    u.exec("UPDATE user SET user_group=? WHERE id=?", bind![group, id])?;
                }
                _ => return Err(invalid("Unknown account operation.")),
            }
            Ok(())
        })?;
        self.success(result)
    }
}
