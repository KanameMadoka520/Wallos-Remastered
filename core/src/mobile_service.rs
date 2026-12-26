use crate::*;
impl Page<'_> {
    pub fn mobile_service(&mut self, method: &str) -> Web {
        self.private_guard()?;
        match method {
            "notifications/get_notification_settings" => {
                let prefs = self.read(|u| {
                    let mut prefs = json!({});
                    let general = u.owned_setting("notification_settings")?;
                    if general.is_object() {
                        prefs.extend_from(general.omit("user_id"))
                    }
                    for kind in NOTICE_KINDS {
                        let k = format!("{kind}_notifications");
                        let mut cfg = u.owned_setting(&k)?.omit("user_id");
                        if let Some(fields) = cfg.as_object_mut() {
                            for (field, value) in fields {
                                if secret_notice(kind, field) && !value.s().trim().is_empty() {
                                    *value = "********".into()
                                }
                            }
                            prefs[k] = cfg;
                        }
                    }
                    Ok(prefs)
                })?;
                self.success(json!({
                    "title": "notification_settings",
                    "notification_settings": prefs,
                    "notes": []
                }))
            }
            "notifications/set_notification_settings" | "notifications/test_notification" => {
                let a = &self.input;
                let kind = a["channel"].or_text(self.q("channel"));
                let test = method == "notifications/test_notification";
                match kind.as_str() {
                    "general" if !test => {
                        self.path = "endpoints/notifications/savenotificationsettings";
                        self.notifications()
                    }
                    "push" if !test => {
                        if a["enabled"].is_null() && a["show_details"].is_null() {
                            return Err(invalid("Expected a push preference."));
                        }
                        self.write(|u| {
                            let prev = u.owned_setting("push_notifications")?;
                            let mut r = json!({});
                            for k in ["enabled", "show_details"] {
                                r[k] = i64::from(
                                    a.get(k).filter(|v| !v.is_null()).unwrap_or(&prev[k]).yes(),
                                )
                                .into()
                            }
                            u.update_setting("push_notifications", &r)
                        })?;
                        self.success(json!({"message": self.t("success")}))
                    }
                    _ => self.notice_channel(&kind, test),
                }
            }
            "ai/get_ai" => {
                let (profiles, rows) = self.read(|u| {
                    let profiles = u.rows("SELECT \
                                    id,profile_name,type,enabled,model,url,run_schedule,last_successful_run,is_active,created_at,updated_at,CASE \
                                    WHEN length(api_key)>0 THEN '********' ELSE '' END AS api_key FROM ai_settings \
                                    WHERE user_id=? ORDER BY id", bind![u.uid])?;
                    let mut rows = u.rows("SELECT * FROM ai_recommendations WHERE user_id=? ORDER BY id", bind![u.uid])?;
                    for r in &mut rows {
                        r.take_key("user_id");
                    }
                    Ok((profiles, rows))
                })?;
                self.success(json!({
                    "title": "ai",
                    "providers": profiles,
                    "recommendations": rows
                }))
            }
            "ai/set_ai_settings" => self.replace_providers(),
            "ai/get_models"
            | "ai/delete_recommendation"
            | "ai/generate_recommendations"
            | "ai/translate_categories" => {
                self.path = match method {
                    "ai/get_models" => {
                        if self.input["profile_id"].is_null() {
                            self.input["profile_id"] = self.input["id"].clone()
                        }
                        "endpoints/ai/fetch_models"
                    }
                    "ai/delete_recommendation" => "endpoints/ai/delete_recommendation",
                    "ai/generate_recommendations" => "endpoints/ai/generate_recommendations",
                    _ => "endpoints/ai/translate_categories",
                };
                self.ai_endpoint()
            }
            "fixer/get_fixer" => {
                let cfg = self.read(|u| {
                    Ok(mask_fields(
                        u.owned_setting("fixer")?.pick("provider api_key"),
                        &["api_key"],
                    ))
                })?;
                self.success(json!({"title": "fixer", "fixer": cfg, "notes": []}))
            }
            "fixer/get_usage" | "fixer/set_fixer" | "currencies/update_rates" => {
                if method == "fixer/get_usage" {
                    self.path = "endpoints/settings/fixer_usage"
                }
                if method == "fixer/set_fixer" {
                    self.path = "endpoints/currency/fixer_api_key";
                    self.input["api_key"] = self
                        .external_credential(&self.input["fixer_api_key"])?
                        .into()
                }
                self.exchange()
            }
            "logos/get_search_settings"
            | "logos/get_search_usage"
            | "logos/set_google_search_key" => self.google_settings(basename(method)),
            "logos/search_logos" | "payment_methods/search_icons" => self.search_icons(),
            _ => Err(missing("Client operation")),
        }
    }
}
