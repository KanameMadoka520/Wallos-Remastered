//! Independently scoped AI profiles. A masked key can only be reused by its
//! original provider and base URL. Never return credentials to the browser.
use crate::*;
impl Unit<'_> {
    pub fn ai_profile(&self, id: &J) -> Result<J> {
        if id.is_null() {
            return self.one(
                "SELECT * FROM ai_settings WHERE user_id=? AND is_active=1 LIMIT 1",
                bind![self.uid],
            );
        }
        let id = int_range(&id.text(), 0, MAX_ID)?;
        if id == 0 {
            Ok(J::Null)
        } else {
            self.owned("ai_settings", id)
        }
    }
}

fn valid_provider(config: &J, d: &Destinations, model: bool) -> Result<()> {
    let typ = config["type"].s();
    if !matches!(
        typ,
        "ollama" | "openai-compatible" | "chatgpt" | "gemini" | "openrouter"
    ) || !simple_value(&config["api_key"], 8192)
        || model && (!simple_value(&config["model"], 512) || config["model"].s().trim().is_empty())
    {
        return Err(invalid("Invalid provider settings."));
    }
    if matches!(typ, "ollama" | "openai-compatible") {
        let base = config["url"].s();
        if !d.permits(base) || base.contains(['?', '#']) {
            return Err(fault(
                400,
                "invalid_host",
                "Invalid or disallowed model host.",
            ));
        }
        if !config["api_key"].s().trim().is_empty()
            && !base.starts_with("https://")
            && !d.specific_host(base)
        {
            return Err(invalid("Use HTTPS when sending credentials."));
        }
    } else if config["api_key"].s().trim().is_empty() {
        return Err(fault(
            400,
            "invalid_api_key",
            "Enter a key for this provider.",
        ));
    }
    Ok(())
}

fn provider_config(a: &J, old: &J, d: &Destinations, model: bool) -> Result<J> {
    for k in [
        "ai_type",
        "type",
        "api_key",
        "ollama_host",
        "model",
        "ai_run_schedule",
        "profile_name",
    ] {
        if a.has(k) && !simple_value(&a[k], 8192) {
            return Err(invalid("Invalid provider setting."));
        }
    }
    let typ = first_field(a, "ai_type type").s().trim();
    let base = if matches!(typ, "ollama" | "openai-compatible") {
        a["ollama_host"].s().trim().trim_end_matches('/')
    } else {
        ""
    };
    let mut key = a["api_key"].s().trim();
    if key.is_empty() && old["type"] == typ && base == old["url"].s().trim().trim_end_matches('/') {
        key = old["api_key"].s()
    }
    if typ == "ollama" {
        key = ""
    }
    let schedule = a["ai_run_schedule"].or_text("manual");
    let label = a
        .get("profile_name")
        .unwrap_or(&old["profile_name"])
        .s()
        .trim();
    if !matches!(schedule.as_str(), "manual" | "weekly" | "monthly") || label.chars().count() > 80 {
        return Err(invalid("Invalid schedule or profile name."));
    }
    if !a["ai_enabled"].is_null()
        && !matches!(
            a["ai_enabled"].text().as_str(),
            "false" | "true" | "0" | "1"
        )
    {
        return Err(invalid("Invalid enabled flag."));
    }
    let config = json!({
        "type": typ,
        "url": base,
        "api_key": key,
        "model": a["model"].s().trim(),
        "enabled": i64::from(a["ai_enabled"].yes()),
        "run_schedule": schedule,
        "profile_name": label
    });
    valid_provider(&config, d, model)?;
    Ok(config)
}

impl Page<'_> {
    fn save_ai(&self) -> Web {
        let a = &self.input;
        let action = a["action"].or_text("save");
        let result = self.write(|u| {
            let old = u.ai_profile(&a["profile_id"])?;
            let mut id = old["id"].i();
            match action.as_str() {
                "delete" => {
                    if id == 0 {
                        return Err(invalid("Choose an existing provider."));
                    }
                    u.exec(
                        "DELETE FROM ai_settings WHERE id=? AND user_id=?",
                        bind![id, u.uid],
                    )?;
                    id = 0;
                }
                "save" | "activate" => {
                    if action == "save" {
                        let config = provider_config(a, &old, &u.outbound()?, true)?;
                        id = u.save("ai_settings", id, &config)?;
                    } else if id == 0 {
                        return Err(invalid("Choose an existing provider."));
                    }
                    if action == "activate" || old.is_null() || old["is_active"].yes() {
                        u.exec(
                            "UPDATE ai_settings SET is_active=0 WHERE user_id=? AND is_active=1",
                            bind![u.uid],
                        )?;
                        u.save("ai_settings", id, &json!({"is_active": 1}))?;
                    }
                }
                _ => return Err(invalid("Invalid provider action.")),
            }
            let active = u.ai_profile(&J::Null)?;
            if id == 0 {
                id = active["id"].i()
            }
            Ok(json!({
                "profiles": u.public_profiles()?,
                "enabled": active["enabled"].yes(),
                "selected_id": id,
                "message": self.t("success")
            }))
        })?;
        self.success(result)
    }

    pub fn replace_providers(&self) -> Web {
        let a = &self.input;
        let providers = a["providers"]
            .as_array()
            .filter(|v| v.len() <= 32)
            .ok_or_else(|| invalid("Expected up to 32 providers."))?;
        let active = if a["active_provider"].is_null() {
            0
        } else {
            int_range(
                &a["active_provider"].text(),
                0,
                providers.len().saturating_sub(1) as i64,
            )? as usize
        };
        let enabled = a["ai_enabled"].yes() && !providers.is_empty();
        let schedule = a["ai_run_schedule"].or_text("manual");
        let ids = self.write(|u| {
            let d = u.outbound()?;
            let mut ids = vec![];
            let old =
                record_ids(&u.rows("SELECT id FROM ai_settings WHERE user_id=?", bind![u.uid])?);
            u.exec(
                "UPDATE ai_settings SET is_active=0 WHERE user_id=? AND is_active=1",
                bind![u.uid],
            )?;
            for (n, item) in providers.iter().enumerate() {
                if !item.is_object() {
                    return Err(invalid("Expected an object for each provider."));
                }
                let mut r = item.clone();
                let id = if r["id"].is_null() {
                    0
                } else {
                    int_range(&r["id"].text(), 0, MAX_ID)?
                };
                if id != 0 && ids.contains(&id) {
                    return Err(invalid("Duplicate provider id."));
                }
                let previous = u.ai_profile(&id.into())?;
                r["api_key"] = self.external_credential(&r["api_key"])?.into();
                r["ollama_host"] = r["ollama_host"].or_text(r["url"].s()).into();
                r["ai_enabled"] = enabled.into();
                r["ai_run_schedule"] = schedule.clone().into();
                let mut config = provider_config(&r, &previous, &d, true)?;
                config["is_active"] = i64::from(n == active).into();
                ids.push(u.save("ai_settings", id, &config)?);
            }
            for id in old {
                if !ids.contains(&id) {
                    u.exec(
                        "DELETE FROM ai_settings WHERE id=? AND user_id=?",
                        bind![id, u.uid],
                    )?;
                }
            }
            Ok(ids)
        })?;
        self.success(json!({
            "enabled": enabled,
            "provider_ids": ids,
            "message": self.t("success")
        }))
    }

    pub fn ai_endpoint(&self) -> Web {
        self.private_guard()?;
        match self.path {
            "endpoints/ai/save_settings" => self.save_ai(),
            "endpoints/ai/fetch_models" => {
                let (config, d) = self.read(|u| {
                    let d = u.outbound()?;
                    Ok((
                        provider_config(
                            &self.input,
                            &u.ai_profile(&self.input["profile_id"])?,
                            &d,
                            false,
                        )?,
                        d,
                    ))
                })?;
                self.success(json!({"models": fetch_models(&config,&d)?}))
            }
            "endpoints/ai/delete_recommendation" => {
                self.write(|u| {
                    let id = self.input["id"].id()?;
                    u.owned("ai_recommendations", id)?;
                    u.exec(
                        "DELETE FROM ai_recommendations WHERE id=? AND user_id=?",
                        bind![id, u.uid],
                    )
                })?;
                self.success(json!({"message": self.t("success")}))
            }
            "endpoints/ai/generate_recommendations" => self.success(json!({
                "recommendations": self.generate_for("")?,
                "message": self.t("success")
            })),
            "endpoints/ai/translate_categories" => self.translate_categories(),
            _ => Err(missing("AI operation")),
        }
    }
}

pub fn provider_error() -> Fault {
    fault(
        502,
        "provider_error",
        "The model provider did not return a valid result.",
    )
}

pub fn model_request(config: &J, d: &Destinations, prompt: &str) -> Result<Vec<u8>> {
    valid_provider(config, d, !prompt.is_empty())?;
    let typ = config["type"].s();
    let model = config["model"].s();
    let key = config["api_key"].s();
    let base = match typ {
        "gemini" => "https://generativelanguage.googleapis.com/v1beta",
        "chatgpt" => "https://api.openai.com/v1",
        "openrouter" => "https://openrouter.ai/api/v1",
        _ => config["url"].s().trim_end_matches('/'),
    };
    let (method, endpoint, body) = if prompt.is_empty() {
        (
            "GET",
            format!(
                "{base}/{}",
                if typ == "ollama" {
                    "api/tags"
                } else {
                    "models"
                }
            ),
            vec![],
        )
    } else {
        let (path, data) = match typ {
            "gemini" => (
                format!(
                    "/models/{}:generateContent",
                    encoded(model.trim_start_matches("models/"))
                ),
                json!({"contents": [{"parts": [{"text": prompt}]}]}),
            ),
            "ollama" => (
                "/api/generate".into(),
                json!({"model": model, "prompt": prompt, "stream": false}),
            ),
            _ => (
                "/chat/completions".into(),
                json!({
                    "model": model,
                    "messages": [{"role": "user", "content": prompt}],
                    "stream": false
                }),
            ),
        };
        ("POST", format!("{base}{path}"), compact(&data).into_bytes())
    };
    let mut headers = vec![
        ("accept".into(), "application/json".into()),
        ("content-type".into(), "application/json".into()),
    ];
    if !key.is_empty() {
        headers.push(if typ == "gemini" {
            ("x-goog-api-key".into(), key.into())
        } else {
            ("authorization".into(), format!("Bearer {key}"))
        });
    }
    let remote = d
        .request(method, &endpoint, &headers, body, 2 << 20, 60)
        .map_err(|_| provider_error())?;
    if !remote.ok() {
        return Err(Fault {
            provider_status: Some(remote.status),
            ..fault(
                502,
                "provider_error",
                "The model provider rejected the request.",
            )
        });
    }
    let bytes = remote.data;
    if bytes.is_empty() || key.len() >= 8 && String::from_utf8_lossy(&bytes).contains(key) {
        return Err(provider_error());
    }
    Ok(bytes)
}

fn fetch_models(config: &J, d: &Destinations) -> Result<Vec<J>> {
    let result = strict(model_request(config, d, "")?).map_err(|_| provider_error())?;
    let mut seen = HashSet::new();
    let mut models = vec![];
    for item in first_field(&result, "data models").items() {
        let id = first_field(item, "id name");
        let label = first_field(item, "displayName name id");
        if !simple_value(id, 512)
            || !simple_value(label, 512)
            || id.s().trim().is_empty()
            || !seen.insert(id.s())
        {
            continue;
        }
        models.push(json!({"id": id.s().trim_start_matches("models/"), "name": label}));
        if models.len() == 4096 {
            break;
        }
    }
    if models.is_empty() {
        return Err(provider_error());
    }
    Ok(models)
}
