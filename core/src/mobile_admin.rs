use crate::*;
impl Page<'_> {
    pub fn mobile_admin(&mut self, method: &str, write: bool) -> Web {
        if !self.user["mobile_write"].yes() {
            return Err(fault(
                403,
                "read_only",
                "Sign in to the app to administer the instance.",
            ));
        }
        if write
            && matches!(
                method,
                "admin/add_user" | "admin/delete_user" | "admin/backup" | "admin/restore"
            )
        {
            self.confirm_account(self.input["current_password"].s())?
        }
        match method {
            "admin/get_users" => {
                let rows = self.read(|u| u.rows("SELECT id,username,email FROM user WHERE account_status='active' ORDER BY id", vec![]))?;
                self.success(json!({"title": "users", "users": rows}))
            }
            "admin/get_admin_settings" => self.success(json!({
                "title": "admin_settings",
                "admin_settings": mask_fields(self.admin.omit("id"),&INSTANCE_SECRETS),
                "managed_fields": managed_labels(&self.app.managed,&INSTANCE_VARS),
                "current_version": format!("v{VERSION}"),
                "unused_logos": self.unused_logos()?.len()
            })),
            "admin/get_oidc_settings" => {
                let provider = self.read(|u| self.app.provider(u))?;
                self.success(json!({
                    "title": "oidc_settings",
                    "oidc_enabled": provider["enabled"].yes(),
                    "oidc_settings": mask_fields(provider.omit("id enabled"),&["client_secret"]),
                    "managed_fields": managed_labels(&self.app.oidc_managed,&PROVIDER_VARS)
                }))
            }
            "admin/set_admin_settings" => self.mobile_save_instance(),
            "admin/test_smtp" => {
                self.input["instance_smtp"] = true.into();
                self.notice_channel("email", true)
            }
            "admin/set_oidc_settings" | "admin/set_disable_password_login" => {
                let mut v = json!({});
                if method == "admin/set_disable_password_login" {
                    if self.app.oidc_managed.has("password_login_disabled") {
                        return Err(fault(403, "managed", "Managed by deployment."));
                    }
                    v["oidcPasswordLoginDisabled"] =
                        int_range(&self.input["disable"].text(), 0, 1)?.into()
                } else {
                    for (key, suffix) in OIDC_FIELDS {
                        if let Some(value) = self.input.get(key) {
                            v[format!("oidc{suffix}")] = value.clone()
                        }
                    }
                    if !self.input["oidc_enabled"].is_null() {
                        v["oidcEnabled"] = self.input["oidc_enabled"].clone()
                    }
                }
                let toggle = v.fields().len() == 1 && !v["oidcEnabled"].is_null();
                self.input = v;
                self.configure_provider(if toggle {
                    "enableoidc"
                } else {
                    "saveoidcsettings"
                })
            }
            "admin/add_user" => self.admin_accounts("adduser"),
            "admin/delete_user" => {
                self.input["userId"] = first_field(&self.input, "userId id").clone();
                self.input["reason"] = self.input["reason"].or_text("Wallos App").into();
                self.admin_accounts("deleteuser")
            }
            "admin/delete_unused_logos" => self.cleanup_logos(),
            "admin/backup" | "admin/restore" => {
                self.backup_endpoint(method.trim_start_matches("admin/"))
            }
            "admin/run_job" => self.maintenance_task(),
            _ => Err(missing("Administration operation")),
        }
    }

    fn mobile_save_instance(&self) -> Web {
        self.write(|u| {
            let a = self.app.unmanaged(self.input.clone());
            let cfg = self.app.instance(u)?;
            let mut changes = json!({});
            if !a.pick(SMTP_FIELDS).fields().is_empty() || !a["clear_smtp_password"].is_null() {
                let mut smtp = self.app.smtp_input(&a, &cfg)?;
                if smtp["smtp_address"].s().trim().is_empty() {
                    smtp["smtp_password"] = "".into()
                } else if !valid_smtp(&smtp, &u.outbound()?) {
                    return Err(invalid("Invalid SMTP settings."));
                }
                changes.extend_from(smtp);
            }
            if !a["oidc_oauth_enabled"].is_null() && !self.app.oidc_managed.has("enabled") {
                if a["oidc_oauth_enabled"].yes()
                    && !provider_ready(&self.app.provider(u)?, &u.outbound()?)
                {
                    return Err(invalid("Configure the identity provider first."));
                }
                changes["oidc_oauth_enabled"] = i64::from(a["oidc_oauth_enabled"].yes()).into()
            }
            let allow = "local_webhook_notifications_allowlist";
            if !a[allow].is_null() {
                changes[allow] = allow_local_targets(a[allow].s().trim())?.into()
            }
            for k in ["allow_standard_users_local_webhooks", "update_notification"] {
                if !a[k].is_null() {
                    changes[k] = i64::from(a[k].yes()).into()
                }
            }
            let v = cfg.clone().merge(a.clone()).merge(changes.clone());
            let policy = self.registration_policy(
                u,
                &json!({
                    "open_registrations": v["registrations_open"],
                    "require_email_validation": v["require_email_verification"],
                    "disable_login": v["login_disabled"],
                    "max_users": v["max_users"],
                    "invite_only_registration": v["invite_only_registration"],
                    "server_url": v["server_url"]
                }),
                &cfg.clone().merge(changes.clone()),
            )?;
            let fields = self.app.unmanaged(changes.merge(policy));
            if !fields.fields().is_empty() {
                u.edit("admin", &fields, "id=?", bind![cfg["id"]])?;
            }
            self.app.save_notice_providers(u, &a, &cfg)
        })?;
        self.success(json!({"title": "Updated", "message": self.t("success")}))
    }
}
