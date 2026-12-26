//! Environment and mounted secrets override database configuration without
//! being copied into it. Fail early when a mounted secret is unreadable.
use crate::*;
pub const INSTANCE_VARS: [(&str, &str); 13] = [
    ("local_webhook_notifications_allowlist", "SSRF_ALLOWLIST"),
    ("smtp_address", "WALLOS_SMTP_HOST"),
    ("smtp_port", "WALLOS_SMTP_PORT"),
    ("encryption", "WALLOS_SMTP_ENCRYPTION"),
    ("smtp_username", "WALLOS_SMTP_USERNAME"),
    ("smtp_password", "WALLOS_SMTP_PASSWORD"),
    ("from_email", "WALLOS_SMTP_FROM"),
    ("server_url", "WALLOS_SERVER_URL"),
    ("telegram_bot_token", "WALLOS_TELEGRAM_BOT_TOKEN"),
    ("ntfy_server", "WALLOS_NTFY_SERVER"),
    ("ntfy_headers", "WALLOS_NTFY_HEADERS"),
    ("gotify_server", "WALLOS_GOTIFY_SERVER"),
    ("pushover_token", "WALLOS_PUSHOVER_TOKEN"),
];
pub const INSTANCE_SECRETS: [&str; 4] = [
    "smtp_password",
    "telegram_bot_token",
    "ntfy_headers",
    "pushover_token",
];
pub const SHARED_PROVIDER_FIELDS: [&str; 5] = [
    "ntfy_headers",
    "ntfy_server",
    "gotify_server",
    "telegram_bot_token",
    "pushover_token",
];
pub fn allow_local_targets(raw: &str) -> Result<String> {
    if raw.len() > 8192 {
        return Err(invalid("Allowlist too long."));
    }
    let mut sites = BTreeSet::new();
    for addr in raw
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        if addr.contains(['?', '/', '#', '@', '%', '*', '\\'])
            || !web_url(&format!("http://{addr}"))
            || parse_authority(addr).is_none()
        {
            return Err(invalid("Specify an exact host:port."));
        }
        sites.insert(addr.to_lowercase());
    }
    Ok(sites.into_iter().collect::<Vec<_>>().join("\n"))
}

pub fn mounted_secret(key: &str) -> Result<Option<String>> {
    let file = env(key, "");
    if file.is_empty() {
        return Ok(None);
    }
    let bad = || internal(format!("Check mounted secret {key}"));
    let f = fs::File::open(file).map_err(|_| bad())?;
    let data = read_limit(f, 64 << 10).map_err(|_| bad())?;
    let value = String::from_utf8(data).map_err(|_| bad())?;
    if value.trim().is_empty() {
        return Err(bad());
    }
    Ok(Some(value.trim().to_owned()))
}

pub fn managed_labels(config: &J, vars: &[(&str, &str)]) -> J {
    let mut labels = json!({});
    for &(k, name) in vars {
        if !config.has(k) {
            continue;
        }
        let file = format!("{name}_FILE");
        labels[k] = if !env(&file, "").is_empty() {
            file
        } else if matches!(
            k,
            "authorization_url" | "user_info_url" | "logout_url" | "token_url"
        ) && env(name, "").is_empty()
            && config.has("issuer")
        {
            "OIDC_ISSUER".into()
        } else {
            name.into()
        }
        .into();
    }
    labels
}

pub fn secret_flags(cfg: &J, keys: &[&str]) -> J {
    let mut out = json!({});
    for &k in keys {
        out[k] = (!cfg[k].text().trim().is_empty()).into()
    }
    out
}

pub fn mask_fields(mut cfg: J, keys: &[&str]) -> J {
    for &k in keys {
        if !cfg[k].text().trim().is_empty() {
            cfg[k] = "********".into()
        }
    }
    cfg
}

impl App {
    pub fn load_instance(&mut self) -> Result<()> {
        let mut managed = json!({});
        for (col, name) in INSTANCE_VARS {
            let value = env(name, "");
            if !value.is_empty() {
                managed[col] = value.into()
            }
            if INSTANCE_SECRETS.contains(&col)
                && let Some(value) = mounted_secret(&format!("{name}_FILE"))?
            {
                managed[col] = value.into()
            }
        }
        if self.public_url.is_empty() {
            self.public_url = managed["server_url"].s().trim_end_matches('/').into()
        }
        if !self.public_url.is_empty() {
            if !web_url(&self.public_url)
                || url::Url::parse(&self.public_url).map_or(true, |u| {
                    u.query().is_some() || u.fragment().is_some() || u.path() != "/"
                })
            {
                return Err(invalid("Public URL must be an HTTP(S) origin."));
            }
            managed["server_url"] = json!(self.public_url);
        }
        if let Ok(raw) = std::env::var("SSRF_ALLOWLIST") {
            managed["local_webhook_notifications_allowlist"] = allow_local_targets(&raw)?.into()
        }
        self.managed = managed;
        Ok(())
    }

    pub fn instance(&self, u: &Unit) -> Result<J> {
        let mut cfg = u
            .one("SELECT * FROM admin LIMIT 1", vec![])?
            .merge(
                u.one("SELECT * FROM instance_notifications WHERE id=1", vec![])?
                    .omit("id"),
            )
            .merge(self.managed.clone());
        if let Some(active) = self.oidc_managed.get("enabled") {
            cfg["oidc_oauth_enabled"] = active.clone()
        }
        Ok(cfg)
    }

    pub fn unmanaged(&self, mut fields: J) -> J {
        for k in self.managed.fields().keys() {
            fields.take_key(k);
        }
        fields
    }
}
