//! Official client API. Personal keys, app devices and browser sessions have
//! distinct authentication paths. Legacy personal keys remain read-only.
use crate::*;
static UNVERIFIED: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
const PUBLIC_API: &[&str] = &[
    "users/login_options",
    "users/register",
    "users/login",
    "users/app_token",
];
const READ_API: &[&str] = &[
    "status/version",
    "settings/get_settings",
    "users/get_user",
    "users/get_avatars",
    "subscriptions/get_subscriptions",
    "subscriptions/get_subscription",
    "subscriptions/get_monthly_cost",
    "subscriptions/get_period_budget",
    "categories/get_categories",
    "currencies/get_currencies",
    "folders/get_folders",
    "household/get_household",
    "payment_methods/get_payment_methods",
    "admin/get_admin_settings",
    "admin/get_users",
    "admin/get_oidc_settings",
    "notifications/get_notification_settings",
    "fixer/get_fixer",
    "fixer/get_usage",
    "ai/get_ai",
    "ai/get_models",
    "logos/get_search_settings",
    "logos/get_search_usage",
    "logos/search_logos",
    "payment_methods/search_icons",
    "data/export_data",
];
const WRITE_API: &[&str] = &[
    "settings/set_settings",
    "users/set_budget",
    "users/delete_account",
    "users/delete_avatar",
    "users/regenerate_api_key",
    "users/set_profile",
    "users/set_totp",
    "users/logout",
    "subscriptions/bulk_edit",
    "subscriptions/clone",
    "subscriptions/mark_paid",
    "subscriptions/unmark_paid",
    "subscriptions/renew",
    "subscriptions/set_subscriptions",
    "categories/set_categories",
    "currencies/set_currencies",
    "currencies/update_rates",
    "folders/set_folders",
    "household/set_household",
    "payment_methods/set_payment_methods",
    "payment_methods/sort_payment_methods",
    "admin/add_user",
    "admin/backup",
    "admin/delete_unused_logos",
    "admin/delete_user",
    "admin/restore",
    "admin/run_job",
    "admin/set_admin_settings",
    "admin/set_disable_password_login",
    "admin/set_oidc_settings",
    "admin/test_smtp",
    "notifications/set_notification_settings",
    "notifications/test_notification",
    "fixer/set_fixer",
    "ai/delete_recommendation",
    "ai/generate_recommendations",
    "ai/set_ai_settings",
    "ai/translate_categories",
    "logos/set_google_search_key",
    "data/import_data",
];
impl Page<'_> {
    pub fn mobile(&mut self) -> Web {
        self.api = true;
        let method = self.path.strip_prefix("api/").unwrap_or_default();
        let public = PUBLIC_API.contains(&method);
        let write = WRITE_API.contains(&method);
        if !public && !write && !READ_API.contains(&method) && method != "users/get_calendar_token"
        {
            return Ok(not_found());
        }
        let external = matches!(method, "ai/get_models" | "logos/set_google_search_key");
        if write || external || public && method != "users/login_options" {
            self.require_post()?
        }
        self.admin = self.app.db.read(0, |u| self.app.instance(u))?;
        self.language();
        let strong = write || external || method == "users/get_calendar_token";
        if !public
            && (!self.req.h("authorization").is_empty()
                || !self.req.h("x-api-key").is_empty()
                || external)
        {
            self.mobile_auth(strong)?;
            if method.starts_with("admin/") {
                self.require_admin()?
            }
        }
        let multipart = self.req.media_type() == "multipart/form-data";
        let limit = match method {
            "admin/restore" if multipart => 1 << 30,
            "data/import_data" => 128 << 20,
            "subscriptions/set_subscriptions" if multipart => 128 << 20,
            "users/set_profile" | "payment_methods/set_payment_methods" if multipart => 10 << 20,
            _ => 4 << 20,
        };
        let _permit = if limit > 4 << 20 && self.uid == 0 {
            Some(
                UNVERIFIED
                    .try_acquire()
                    .map_err(|_| fault(429, "busy", "Too many concurrent uploads."))?,
            )
        } else {
            None
        };
        self.parse(limit)?;
        if public {
            return match method {
                "users/register" => {
                    if enabled("DEMO_MODE", false)
                        && !self
                            .read(|u| u.val("SELECT 1 FROM user LIMIT 1", vec![]))?
                            .is_null()
                    {
                        return Err(fault(403, "demo", "Unavailable in demo mode."));
                    }
                    self.mobile_register()
                }
                "users/login" => self.mobile_login(),
                "users/login_options" => self.login_options(),
                "users/app_token" => self.redeem_app_code(),
                _ => Ok(not_found()),
            };
        }
        if self.uid == 0 {
            self.mobile_auth(strong)?
        }
        self.session = format!("app:{}", sha(&self.bound_key));
        let credential = self.input.take_key("api_key");
        self.input.take_key("apiKey");
        if external {
            self.input["api_key"] = self.external_credential(&credential)?.into()
        }
        if write && method != "users/logout" && enabled("DEMO_MODE", false) {
            return Err(fault(403, "demo", "This deployment is read-only."));
        }
        if method.starts_with("admin/") {
            self.require_admin()?;
            self.private_guard()?;
            return self.mobile_admin(method, write);
        }
        match method {
            "status/version" => {
                let v = VERSION.split('-').next().unwrap();
                self.success(json!({
                    "title": "version",
                    "version": format!("v{v}"),
                    "version_number": v,
                    "remastered_version": format!("v{VERSION}")
                }))
            }
            "data/export_data" => self.export_data(),
            "data/import_data" => self.import_data(),
            "settings/get_settings" | "settings/set_settings" => self.mobile_settings(write),
            "users/get_calendar_token" => {
                self.private_guard()?;
                let token = self.write(|u| {
                    let owner = sha(&self.bound_key);
                    let mut salt = u.val("SELECT salt FROM app_calendars WHERE owner=? AND user_id=?", bind![owner, u.uid])?.text();
                    if salt.is_empty() {
                        salt = random(16)
                    }
                    let token =
                        format!("wcal_{}", sha(format!("feed\n{salt}\n{}", self.bound_key)));
                    u.exec("INSERT OR IGNORE INTO app_calendars(user_id,owner,digest,salt) VALUES(?,?,?,?)", bind![u.uid, owner, sha(&token), salt])?;
                    Ok(token)
                })?;
                self.success(json!({"token": token}))
            }
            "users/get_user" => {
                let mut fields = self.user.pick("id username email firstname lastname language main_currency budget period_budget yearly_budget budget_period_type budget_period_anchor_date budget_period_second_day use_custom_period avatar totp_enabled user_group");
                for k in ["firstname", "lastname"] {
                    fields[k] = decoded(fields[k].s()).into()
                }
                fields.extend_from(json!({
                    "password": "********",
                    "api_key": "********",
                    "sso": !self.user["oidc_sub"].s().trim().is_empty()
                }));
                self.success(json!({"title": "user", "user": fields}))
            }
            "users/get_avatars" => {
                let mut builtin: Vec<_> = self
                    .app
                    .assets
                    .paths()
                    .filter(|s| s.starts_with("/images/avatars/") && s.ends_with(".svg"))
                    .map(|s| &s[1..])
                    .collect();
                builtin.sort_unstable();
                let uploaded: Vec<_> = self
                    .read(|u| {
                        u.rows(
                            "SELECT path FROM uploaded_avatars WHERE user_id=? ORDER BY id",
                            bind![u.uid],
                        )
                    })?
                    .into_iter()
                    .map(|mut r| r.take_key("path"))
                    .collect();
                self.success(json!({
                    "title": "avatars",
                    "current": self.user["avatar"],
                    "builtin": builtin,
                    "uploaded": uploaded
                }))
            }
            "users/set_profile" => {
                let mut fields = self
                    .user
                    .pick("firstname lastname email language avatar main_currency");
                for k in ["firstname", "lastname"] {
                    fields[k] = decoded(fields[k].s()).into()
                }
                fields["user_timezone"] = self.settings["user_timezone"]
                    .or_text("Asia/Shanghai")
                    .into();
                self.input = fields.merge(self.input.take());
                self.save_profile()
            }
            "users/set_budget" => {
                if self.input.has("monthly_budget") {
                    self.input["budget"] = self.input["monthly_budget"].clone()
                }
                self.save_budget()
            }
            "users/delete_avatar" => self.delete_avatar(),
            "users/delete_account" => self.delete_self(),
            "users/regenerate_api_key" => self.regenerate_key(),
            "users/set_totp" => {
                if self.input["action"] != "generate" {
                    self.confirm_account(self.input["current_password"].s())?
                }
                self.enroll_otp(self.input["action"] != "disable")
            }
            "users/logout" => {
                if !self.user["device"].yes() {
                    return Err(invalid("Expected an app session."));
                }
                self.write(|u| {
                    u.exec(
                        "DELETE FROM app_access WHERE digest=? AND user_id=?",
                        bind![sha(&self.bound_key), self.uid],
                    )
                })?;
                self.success(json!({}))
            }
            m if m.starts_with("subscriptions/") => {
                if write {
                    self.mobile_change_sub(m)
                } else {
                    self.mobile_subscriptions(m)
                }
            }
            "payment_methods/sort_payment_methods" => {
                self.private_guard()?;
                self.write(|u| {
                    u.reorder("payment_methods", &as_ids(&self.input["paymentMethodIds"])?)
                })?;
                self.success(json!({}))
            }
            m if matches!(
                m.split('/').next(),
                Some("categories" | "currencies" | "folders" | "payment_methods" | "household")
            ) && !matches!(
                m,
                "currencies/update_rates" | "payment_methods/search_icons"
            ) =>
            {
                self.mobile_dictionary(m.split('/').next().unwrap(), write)
            }
            _ => self.mobile_service(method),
        }
    }

    pub fn external_credential(&self, value: &J) -> Result<String> {
        if value.is_null() {
            return Ok(String::new());
        }
        let key = value.s().trim();
        if !simple_value(value, 8192)
            || same(key, &self.bound_key)
            || key.starts_with(MOBILE_PREFIX)
            || key.starts_with("wls_")
        {
            return Err(invalid("Use a separate provider key."));
        }
        Ok(if key == "********" {
            String::new()
        } else {
            key.to_owned()
        })
    }

    fn mobile_settings(&self, save: bool) -> Web {
        let data = self.with(save, |u| {
            if save {
                let a = &self.input;
                let mut settings = json!({});
                for (k, v) in a.fields() {
                    if !v.is_null()
                        && (toggle_setting(k) == Some(k.as_str())
                            || matches!(k.as_str(), "show_subscription_progress" | "mobile_nav"))
                    {
                        settings[k] = i64::from(v.yes()).into()
                    }
                }
                if !a["dark_theme"].is_null() {
                    settings["dark_theme"] = int_range(&a["dark_theme"].text(), 0, 2)?.into()
                }
                if !a["color_theme"].is_null() {
                    if !matches!(
                        a["color_theme"].s(),
                        "red" | "green" | "blue" | "purple" | "yellow" | "custom"
                    ) {
                        return Err(invalid("Invalid theme."));
                    }
                    settings["color_theme"] = a["color_theme"].clone();
                }
                if !a["upcoming_payments_limit"].is_null() {
                    let n = a["upcoming_payments_limit"].i();
                    if !matches!(n, 3 | 5 | 10 | 20) {
                        return Err(invalid("Invalid limit."));
                    }
                    settings["upcoming_payments_limit"] = n.into()
                }
                if !a["css"].is_null() {
                    let css = a["css"].s();
                    if css.len() > 256 << 10 || css.contains('\0') {
                        return Err(invalid("Invalid CSS."));
                    }
                    u.update_setting("custom_css_style", &json!({"css": css}))?;
                }
                if a["reset_custom_colors"].yes() {
                    u.exec("DELETE FROM custom_colors WHERE user_id=?", bind![u.uid])?;
                } else if !a["main_color"].is_null() || !a["mainColor"].is_null() {
                    let mut colors = json!({});
                    for key in ["main", "accent", "hover", "text"] {
                        let mut color = a
                            .get(format!("{key}_color"))
                            .unwrap_or(&a[format!("{key}Color")])
                            .s()
                            .trim();
                        if color.is_empty() && key == "text" {
                            color = "#202020"
                        }
                        if !hex_color(color) {
                            return Err(invalid("Invalid color."));
                        }
                        colors[format!("{key}_color")] = color.into();
                    }
                    u.update_setting("custom_colors", &colors)?;
                }
                if !settings.fields().is_empty() {
                    u.settings(&settings)?
                }
            }
            let mut out = u.owned_setting("settings")?.omit("user_id");
            out["custom_colors"] = u.owned_setting("custom_colors")?.omit("user_id");
            out["custom_css"] = u.owned_setting("custom_css_style")?.omit("user_id");
            Ok(out)
        })?;
        self.success(json!({"title": "settings", "settings": data, "message": self.t("success")}))
    }
}
