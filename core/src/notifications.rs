//! Shared and user-supplied notification configuration. Secrets are bound
//! to their original destination, including when a client submits a mask.
use crate::*;
fn columns(kind: &str) -> Result<&'static str> {
    Ok(match kind {
        "email" => {
            "smtp_address smtp_port smtp_username smtp_password encryption from_email other_emails"
        }
        "telegram" => "bot_token chat_id",
        "pushover" => "user_key token",
        "serverchan" => "sendkey",
        "pushplus" => "token",
        "gotify" => "url token ignore_ssl",
        "ntfy" => "host topic headers ignore_ssl",
        "webhook" => "url request_method headers payload cancelation_payload ignore_ssl",
        "discord" => "webhook_url bot_username bot_avatar_url",
        "mattermost" => "webhook_url bot_username bot_icon_emoji",
        _ => return Err(invalid("Unknown channel.")),
    })
}

fn aliases(k: &str) -> &'static str {
    match k {
        "smtp_address" => "smtpaddress",
        "smtp_port" => "smtpport",
        "smtp_username" => "smtpusername",
        "smtp_password" => "smtppassword",
        "from_email" => "fromemail",
        "other_emails" => "otheremails",
        "webhook_url" => "url",
        "bot_token" => "bottoken",
        "chat_id" => "chatid",
        "url" => "webhook_url gotify_url",
        "request_method" => "requestmethod",
        "headers" => "customheaders",
        "bot_avatar_url" => "bot_avatar",
        _ => "",
    }
}
static TELEGRAM: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[0-9]+:[A-Za-z0-9_-]+$").unwrap());
fn topic(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}

pub fn secret_notice(kind: &str, key: &str) -> bool {
    PRIVATE_NOTICE_FIELDS.contains(&key) || kind == "webhook" && key == "url"
}

fn notice_input(kind: &str, a: &J, old: &J) -> Result<J> {
    let mut r = json!({
        "enabled": i64::from(a.get("enabled").filter(|v|!v.is_null()).unwrap_or(&old["enabled"]).yes())
    });
    let mut kept = false;
    for k in columns(kind)?.split_ascii_whitespace() {
        let mut val = a
            .get(k)
            .or_else(|| {
                aliases(k)
                    .split_ascii_whitespace()
                    .find_map(|name| a.get(name))
            })
            .cloned()
            .unwrap_or_default();
        if secret_notice(kind, k) {
            if a[format!("clear_{k}")].yes() {
                val = "".into()
            } else if matches!(val.s().trim(), "" | "********") {
                val = old[k].clone();
                if k != "url" && !val.s().trim().is_empty() {
                    kept = true
                }
            }
        } else if val.is_null() {
            val = old[k].clone()
        }
        let mut s = val.text().trim().to_owned();
        match k {
            "ignore_ssl" => {
                r[k] = i64::from(val.yes()).into();
                continue;
            }
            "smtp_password" => s = val.text(),
            "smtp_port" if !s.is_empty() => {
                r[k] = int_range(&s, 1, 65535)?.into();
                continue;
            }
            "request_method" => {
                s = if s.is_empty() {
                    "POST".into()
                } else {
                    s.to_ascii_uppercase()
                }
            }
            "encryption" => {
                s = if s.is_empty() {
                    "tls".into()
                } else {
                    s.to_ascii_lowercase()
                }
            }
            "headers" | "payload" | "cancelation_payload" | "other_emails" => {
                if s.len() > 64 << 10 || s.contains('\0') {
                    return Err(invalid("Invalid notification settings."));
                }
                r[k] = s.into();
                continue;
            }
            _ => {}
        }
        if s.len() > 8192 || s.chars().any(char::is_control) {
            return Err(invalid("Invalid notification setting."));
        }
        r[k] = s.into()
    }
    if kept {
        let destination = match kind {
            "email" => "smtp_address smtp_port smtp_username encryption",
            "webhook" | "gotify" => "url ignore_ssl",
            "ntfy" => "host ignore_ssl",
            _ => "",
        };
        if destination
            .split_ascii_whitespace()
            .any(|k| old[k].text() != r[k].text())
        {
            return Err(invalid(
                "Re-enter the credential when changing the destination or encryption.",
            ));
        }
    }
    Ok(r)
}

pub fn resolve_notice(kind: &str, mut cfg: J, shared: &J) -> J {
    match kind {
        "telegram" => {
            cfg["bot_token"] = cfg["bot_token"]
                .or_text(shared["telegram_bot_token"].s())
                .into()
        }
        "pushover" => cfg["token"] = cfg["token"].or_text(shared["pushover_token"].s()).into(),
        "gotify" => cfg["url"] = cfg["url"].or_text(shared["gotify_server"].s()).into(),
        "ntfy" if cfg["host"].s().trim().is_empty() => {
            cfg["host"] = shared["ntfy_server"].clone();
            cfg["headers"] = cfg["headers"].or_text(shared["ntfy_headers"].s()).into();
            cfg["ignore_ssl"] = 0.into()
        }
        _ => {}
    }
    cfg
}

pub fn valid_notice(k: &str, c: &J, d: &Destinations) -> bool {
    let field = |key: &str| c[key].s().trim();
    let remote = |key: &str| {
        let raw = field(key);
        d.permits(raw)
            && (!c["ignore_ssl"].yes() || d.specific_host(raw))
            && (!matches!(k, "ntfy" | "gotify") || !raw.contains('?'))
    };
    match k {
        "email" => valid_smtp(c, d),
        "telegram" => TELEGRAM.is_match(field("bot_token")) && !field("chat_id").is_empty(),
        "pushover" => !field("token").is_empty() && !field("user_key").is_empty(),
        "pushplus" => !field("token").is_empty(),
        "serverchan" => topic(field("sendkey"), 6, 512),
        "discord" | "mattermost" => remote("webhook_url"),
        "gotify" => remote("url") && !field("token").is_empty(),
        "ntfy" => {
            remote("host")
                && topic(field("topic"), 1, 128)
                && custom_headers(field("headers")).is_ok()
        }
        "webhook" => {
            remote("url")
                && matches!(field("request_method"), "" | "GET" | "PUT" | "POST")
                && custom_headers(field("headers")).is_ok()
        }
        _ => false,
    }
}

impl App {
    pub fn smtp_input(&self, a: &J, cfg: &J) -> Result<J> {
        let mut values = a.clone().merge(self.managed.pick(SMTP_FIELDS));
        if self.managed.has("smtp_password") {
            values["smtp_password"] = "".into();
            values.take_key("clear_smtp_password");
        }
        Ok(notice_input("email", &values, cfg)?.pick(SMTP_FIELDS))
    }

    pub fn save_notice_providers(&self, u: &Unit, a: &J, cfg: &J) -> Result<()> {
        let mut patch = json!({});
        let d = u.outbound()?;
        for k in SHARED_PROVIDER_FIELDS {
            if self.managed.has(k) {
                continue;
            }
            let clear = a[format!("clear_{k}")].yes();
            if !a.has(k) && !clear {
                continue;
            }
            let mut s = a[k].s().trim();
            if clear {
                s = ""
            } else if !matches!(k, "gotify_server" | "ntfy_server") && matches!(s, "" | "********")
            {
                continue;
            }
            if !s.is_empty() {
                match k {
                    "ntfy_headers" => {
                        custom_headers(s)?;
                    }
                    "ntfy_server" | "gotify_server" => {
                        s = s.trim_end_matches('/');
                        if s.contains(['?', '#']) || !d.permits(s) {
                            return Err(invalid("Invalid notification URL."));
                        }
                    }
                    "telegram_bot_token" => {
                        if s.len() > 1024 || !TELEGRAM.is_match(s) {
                            return Err(invalid("Invalid Telegram token."));
                        }
                    }
                    _ => {
                        if !simple_value(&s.into(), 1024) {
                            return Err(invalid("Invalid notification service token."));
                        }
                    }
                }
            }
            patch[k] = s.into()
        }
        if patch.fields().is_empty() {
            return Ok(());
        }
        if patch.has("ntfy_server")
            && patch["ntfy_server"] != cfg["ntfy_server"]
            && !cfg["ntfy_headers"].s().trim().is_empty()
            && !patch.has("ntfy_headers")
        {
            return Err(invalid(
                "Re-enter or clear headers before changing ntfy servers.",
            ));
        }
        u.edit("instance_notifications", &patch, "id=1", vec![])?;
        Ok(())
    }
}

impl Page<'_> {
    pub fn notifications(&self) -> Web {
        let op = self.path.trim_start_matches("endpoints/notifications/");
        self.private_guard()?;
        if op == "savenotificationsettings" {
            let days = int_range(&self.input["days"].text(), 0, 365)?;
            self.write(|u| u.update_setting("notification_settings", &json!({
                "days": days,
                "period_summary_at_period_start": i64::from(self.input["period_summary_at_period_start"].yes())
            })))?;
            return self.success(json!({"message": self.tf("notifications_saved","Saved")}));
        }
        let kind = op
            .strip_prefix("test")
            .or_else(|| op.strip_prefix("save"))
            .and_then(|s| s.strip_suffix("notifications"))
            .filter(|k| columns(k).is_ok())
            .ok_or_else(|| missing("Notification channel"))?;
        self.notice_channel(kind, op.starts_with("test"))
    }

    pub fn notice_channel(&self, kind: &str, testing: bool) -> Web {
        columns(kind)?;
        let a = &self.input;
        let instance = kind == "email" && a["instance_smtp"].yes();
        if instance {
            self.require_admin()?;
            if !testing || self.api && self.path != "api/admin/test_smtp" {
                return Err(invalid("Invalid SMTP action."));
            }
        }
        let table = format!("{kind}_notifications");
        let (cfg, d) = self.with(!testing, |u| {
            let d = u.outbound()?;
            let shared = self.app.instance(u)?;
            let personal = if instance {
                self.app.smtp_input(a, &shared)?
            } else {
                notice_input(kind, a, &u.owned_setting(&table)?)?
            };
            let cfg = resolve_notice(kind, personal.clone(), &shared);
            if !testing {
                if personal["enabled"].yes() && !valid_notice(kind, &cfg, &d) {
                    return Err(invalid(self.t("fill_mandatory_fields")));
                }
                u.update_setting(&table, &personal)?;
            }
            Ok((cfg, d))
        })?;
        if !testing {
            return self.success(json!({"message": self.tf("notifications_saved","Saved")}));
        }
        let test = Notice {
            title: self.tf("wallos_notification", "Wallos"),
            text: self.tf("test_notification", "Test notification"),
            recipients: vec![self.user["email"].text()],
            cancellation: false,
            vars: json!({
                "days_until": 1,
                "subscription_name": "Test Subscription",
                "subscription_price": "10.00",
                "subscription_currency": "USD",
                "subscription_category": "Example",
                "subscription_date": self.today().to_string(),
                "subscription_payer": "Wallos",
                "subscription_days_until_payment": 1,
                "subscription_notes": "",
                "subscription_url": "https://example.com",
                "period_summary": ""
            }),
        };
        if !deliver_notice(&d, kind, &cfg, &test) {
            return self.json(json!({
                "status": "Error",
                "success": false,
                "message": self.tf("notification_failed","Could not deliver the message.")
            }));
        }
        self.success(json!({"message": self.tf("notification_sent","Test notification sent.")}))
    }
}
