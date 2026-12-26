use crate::*;
pub const NOTICE_KINDS: [&str; 11] = [
    "email",
    "discord",
    "gotify",
    "pushover",
    "telegram",
    "pushplus",
    "mattermost",
    "ntfy",
    "serverchan",
    "webhook",
    "push",
];
pub const PRIVATE_NOTICE_FIELDS: [&str; 7] = [
    "smtp_password",
    "token",
    "webhook_url",
    "user_key",
    "bot_token",
    "sendkey",
    "headers",
];
impl Unit<'_> {
    pub fn owned_setting(&self, table: &str) -> Result<J> {
        self.one(
            &format!(
                "SELECT * FROM {} WHERE user_id=? ORDER BY rowid LIMIT 1",
                ident(table)?
            ),
            bind![self.uid],
        )
    }

    pub fn update_setting(&self, table: &str, data: &J) -> Result<()> {
        if self.edit(table, data, "user_id=?", bind![self.uid])? == 0 {
            self.insert(table, &data.clone().merge(json!({"user_id": self.uid})))?;
        }
        Ok(())
    }

    pub fn public_profiles(&self) -> Result<Vec<J>> {
        let mut profiles = self.rows(
            "SELECT id,profile_name,type,url,model,enabled,run_schedule,is_active,CASE WHEN \
             api_key<>'' THEN 1 ELSE 0 END AS has_key FROM ai_settings WHERE user_id=? ORDER \
             BY is_active DESC,id DESC",
            bind![self.uid],
        )?;
        for r in &mut profiles {
            r["label"] = r["profile_name"]
                .or_text(&format!("{} · {}", r["type"].s(), r["model"].s()))
                .into()
        }
        Ok(profiles)
    }

    pub fn used_references(&self, refs: &mut J) -> Result<()> {
        let rows = self.rows(
            "SELECT 'members' AS kind,payer_user_id AS ref FROM subscriptions WHERE \
             user_id=?1
             UNION SELECT 'members',l.payer_id FROM subscription_payers l JOIN \
             subscriptions s ON s.id=l.subscription_id WHERE s.user_id=?1
             UNION SELECT 'categories',category_id FROM subscriptions WHERE user_id=?1
             UNION SELECT 'categories',l.category_id FROM subscription_categories l JOIN \
             subscriptions s ON s.id=l.subscription_id WHERE s.user_id=?1
             UNION SELECT 'currencies',currency_id FROM subscriptions WHERE user_id=?1
             UNION SELECT 'currencies',currency_id FROM subscription_payment_records WHERE \
             user_id=?1
             UNION SELECT 'currencies',currency_id FROM subscription_price_rules WHERE \
             user_id=?1
             UNION SELECT 'currencies',main_currency FROM user WHERE id=?1
             UNION SELECT 'paymentMethods',payment_method_id FROM subscriptions WHERE \
             user_id=?1
             UNION SELECT 'paymentMethods',payment_method_id FROM \
             subscription_payment_records WHERE user_id=?1",
            bind![self.uid],
        )?;
        let used: HashSet<_> = rows.iter().map(|r| (r["kind"].s(), r["ref"].i())).collect();
        for key in ["members", "categories", "currencies", "paymentMethods"] {
            if let Some(items) = refs[key].as_array_mut() {
                for item in items {
                    if used.contains(&(key, item["id"].i())) {
                        item["used"] = true.into()
                    }
                    if key == "paymentMethods" {
                        item["icon"] = logo_url(&item["icon"]).into()
                    }
                }
            }
        }
        Ok(())
    }

    pub fn localize_seeds(&self, kind: &str, lang: &str) -> Result<()> {
        if !matches!(kind, "categories" | "payment_methods" | "currencies") {
            return Err(invalid("Invalid dictionary."));
        }
        let mut labels = HashMap::new();
        let target = seed(lang, kind);
        for locale in ["en", "zh_cn", "zh_tw"] {
            for (old, new) in seed(locale, kind).iter().zip(target) {
                labels.insert(decoded(old["name"].s()), new["name"].s());
            }
        }
        for r in self.rows(
            &format!("SELECT id,name FROM {kind} WHERE user_id=?"),
            bind![self.uid],
        )? {
            if let Some(name) = labels
                .get(&decoded(r["name"].s()))
                .filter(|s| !s.is_empty())
            {
                self.save(kind, r["id"].i(), &json!({"name": stored(&decoded(name))}))?;
            }
        }
        Ok(())
    }
}

pub fn toggle_setting(name: &str) -> Option<&str> {
    match name {
        "subscription_progress" => Some("show_subscription_progress"),
        "mobile_navigation" => Some("mobile_nav"),
        "monthly_price"
        | "convert_currency"
        | "disabled_to_bottom"
        | "hide_disabled"
        | "show_original_price"
        | "week_starts_sunday"
        | "remove_background"
        | "decorative_background"
        | "dynamic_wallpaper"
        | "dynamic_wallpaper_blur"
        | "screenshot_privacy_mode" => Some(name),
        _ => None,
    }
}

pub fn theme_number(value: &J) -> Result<i64> {
    match value.text().as_str() {
        "automatic" | "2" => Ok(2),
        "dark" | "1" => Ok(1),
        "light" | "0" => Ok(0),
        _ => Err(invalid("Invalid theme.")),
    }
}

impl Page<'_> {
    pub fn settings_page(&self, v: &mut J) -> Result<()> {
        let sections: Vec<J> = [
            ("budget", "budget"),
            ("household", "household"),
            ("notifications", "notifications"),
            ("categories", "categories"),
            ("currencies", "currencies"),
            ("fixer", "fixer_api_key"),
            ("logos", "search_logo"),
            ("ai", "ai_recommendations"),
            ("payments", "payment_methods"),
            ("theme", "theme_settings"),
            ("display", "display_settings"),
            ("experimental", "experimental_settings"),
        ]
        .into_iter()
        .map(|(key, label)| json!({"id": format!("settings-{key}"), "label": self.t(label)}))
        .collect();
        let private = self.privacy();
        let hint = if v["zh"].yes() {
            "已保存，留空保留现有密钥"
        } else {
            "Saved · Leave blank to keep"
        };
        v.extend_from(json!({
            "sections": sections,
            "savedHint": hint,
            "days": series(2,7),
            "lastUpdate": "—"
        }));
        self.read(|u| {
            let mut refs = self.reference_view(u)?;
            u.used_references(&mut refs)?;
            let main = self.user["main_currency"].i();
            if let Some(currencies) = refs["currencies"].as_array_mut() {
                for r in currencies {
                    let primary = r["id"].i() == main;
                    r["reason"] = self
                        .t(if primary {
                            "cant_delete_main_currency"
                        } else {
                            "cant_delete_currency_in_use"
                        })
                        .into();
                    if primary {
                        v["symbol"] = r["symbol"].or_text(r["code"].s()).into()
                    }
                }
            }
            v.extend_from(refs);
            let b = if private { J::Null } else { u.budget()? };
            v["budget"] = json!({
                "budget": b["budget"].f(),
                "yearly_budget": b["yearly_budget"].f(),
                "period_budget": b["period_budget"].f(),
                "budget_period_type": b["budget_period_type"].or_text("monthly"),
                "budget_period_anchor_date": b["budget_period_anchor_date"].or_text(&u.today().to_string()),
                "budget_period_second_day": b["budget_period_second_day"].or_num(16),
                "use_custom_period": b["use_custom_period"].yes()
            });
            v["notifications"] = json!({"days": 1}).merge(u.owned_setting("notification_settings")?);
            let mut notice = json!({});
            for k in NOTICE_KINDS {
                let mut fields = match k {
                    "email" => json!({"encryption": "tls", "smtp_port": 587}),
                    "webhook" => json!({"request_method": "POST"}),
                    _ => json!({}),
                };
                if !private {
                    let mut data = u.owned_setting(&format!("{k}_notifications"))?;
                    for secret in PRIVATE_NOTICE_FIELDS {
                        if !data.take_key(secret).s().trim().is_empty() {
                            fields[format!("has_{secret}")] = true.into()
                        }
                    }
                    if k == "discord" {
                        fields["bot_avatar"] = data["bot_avatar_url"].clone()
                    }
                    if k == "webhook" && !data.take_key("url").s().trim().is_empty() {
                        fields["has_url"] = true.into()
                    }
                    fields.extend_from(data)
                }
                notice[k] = fields;
            }
            v["notice"] = notice;
            let mut shared = json!({});
            let mut profiles = vec![];
            let mut fx = json!({"provider": 0, "configured": false});
            if !private {
                for (k, value) in self.app.instance(u)?.fields() {
                    shared[k] = (!value.text().trim().is_empty()).into()
                }
                let config = u.owned_setting("fixer")?;
                v["fxUsage"] = u.owned_setting("exchange_usage")?;
                fx["configured"] = (!config["api_key"].s().trim().is_empty()).into();
                fx["provider"] = config["provider"].i().into();
                v["lastUpdate"] = u.val("SELECT date FROM last_exchange_update WHERE user_id=? ORDER BY rowid DESC LIMIT \
                                    1", bind![u.uid])?.or_text("—").into();
                profiles = u.public_profiles()?;
                v["css"] = u.val("SELECT css FROM custom_css_style WHERE user_id=? ORDER BY rowid LIMIT 1", bind![u.uid])?;
            }
            v["shared"] = shared;
            v["canConvert"] =
                (fx["configured"].yes() || matches!(fx["provider"].i(), 2 | 3)).into();
            v["fx"] = fx;
            v["ai"] = profiles.first().cloned().unwrap_or_else(|| json!({"type": "chatgpt", "run_schedule": "manual"}));
            v["aiProfiles"] = J::Array(profiles);
            v["colors"] = json!({
                "main_color": "#8756c6",
                "hover_color": "#613ea1",
                "accent_color": "#8250c5",
                "text_color": "#202020"
            }).merge(u.owned_setting("custom_colors")?);
            Ok(())
        })
    }

    pub fn save_setting(&mut self) -> Web {
        let name = self.path.trim_start_matches("endpoints/settings/");
        let a = &self.input;
        let mut values = json!({});
        self.write(|u| {
            if let Some(key) = toggle_setting(name) {
                if a["value"].is_null() {
                    return Err(invalid("Expected a value."));
                }
                values[key] = i64::from(a["value"].yes()).into();
            } else {
                match name {
                    "theme" => values["dark_theme"] = theme_number(&a["theme"])?.into(),
                    "colortheme" => {
                        if !matches!(
                            a["color"].s(),
                            "red" | "green" | "blue" | "purple" | "yellow" | "custom"
                        ) {
                            return Err(invalid("Invalid color theme."));
                        }
                        values["color_theme"] = a["color"].clone()
                    }
                    "page_transition" => {
                        let style = a["style"].or_text("shutter");
                        if !matches!(
                            style.as_str(),
                            "shutter" | "bluearchive" | "bluearchive_theme"
                        ) {
                            return Err(invalid("Invalid transition."));
                        }
                        values["page_transition_enabled"] = i64::from(a["enabled"].yes()).into();
                        values["page_transition_style"] = style.into()
                    }
                    "upcoming_payments_limit" => {
                        let limit = a["value"].i();
                        if !matches!(limit, 3 | 5 | 10 | 20) {
                            return Err(invalid("Invalid limit."));
                        }
                        values[name] = limit.into()
                    }
                    "customcss" => {
                        let css = a["customCss"].s();
                        if css.len() > 256 << 10 || css.contains('\0') {
                            return Err(invalid("Invalid CSS."));
                        }
                        u.update_setting("custom_css_style", &json!({"css": css}))?;
                    }
                    "customtheme" => {
                        let mut colors = json!({});
                        for key in ["main", "accent", "hover", "text"] {
                            let mut color = a[format!("{key}Color")].s().trim();
                            if color.is_empty() && key == "text" {
                                color = "#202020"
                            }
                            if !hex_color(color) {
                                return Err(invalid("Invalid color."));
                            }
                            colors[format!("{key}_color")] = color.into();
                        }
                        u.update_setting("custom_colors", &colors)?;
                        values["color_theme"] = "custom".into()
                    }
                    "resettheme" => {
                        u.exec("DELETE FROM custom_colors WHERE user_id=?", bind![u.uid])?;
                        values["color_theme"] = "purple".into()
                    }
                    "reset_localized_defaults" => {
                        self.private_guard()?;
                        u.localize_seeds(a["scope"].s(), &self.lang)?
                    }
                    _ => return Err(missing("Setting")),
                }
            }
            if !values.fields().is_empty() {
                u.settings(&values)?
            }
            Ok(())
        })?;
        let value = a["value"].clone();
        if name == "screenshot_privacy_mode" {
            self.set_cookie(
                "wallosScreenshotPrivacy",
                &values[name].text(),
                SESSION_AGE,
                false,
            )
        }
        self.success(json!({"message": self.t("success"), "value": value}).merge(values))
    }

    pub fn save_budget(&self) -> Web {
        self.private_guard()?;
        let values = budget_values(&self.input)?;
        self.write(|u| u.edit("user", &values, "id=?", bind![u.uid]))?;
        self.success(json!({"message": self.t("success")}))
    }
}

impl Page<'_> {
    pub fn manage_dictionary(&self, kind: &str) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let (id_key, default) = match kind {
            "currencies" => ("currencyId", "Currency"),
            "household" => ("memberId", "Member"),
            "categories" => ("categoryId", "Category"),
            _ => return Err(missing("Dictionary")),
        };
        let mut result = json!({"message": self.t("success")});
        self.write(|u| {
            match a["action"].s() {
                "add" => {
                    let mut fields = json!({"name": default});
                    if kind == "categories" {
                        fields["order"] =
                            (u.val(
                                "SELECT max(\"order\") FROM categories WHERE user_id=?",
                                bind![u.uid],
                            )?
                            .i() + 1)
                                .into()
                    }
                    if kind == "currencies" {
                        fields.extend_from(json!({"code": "COI", "symbol": "$", "rate": "1"}))
                    }
                    let id = u.save(kind, 0, &fields)?;
                    result[id_key] = id.into();
                    result["id"] = id.into();
                    if kind == "household" {
                        result["householdId"] = id.into()
                    }
                }
                "edit" => {
                    let id = a[id_key].id()?;
                    let old = u.reference(kind, id)?;
                    if a["name"].s().trim().len() > 512 {
                        return Err(invalid("Invalid name."));
                    }
                    let mut values = a.pick("name");
                    if kind == "household" && !a["email"].is_null() {
                        values["email"] = a["email"].s().trim().into()
                    }
                    if kind == "currencies" {
                        values.extend_from(json!({
                            "rate": old["rate"],
                            "code": a["code"],
                            "symbol": a["symbol"]
                        }));
                        if u.ref_usage(kind, id)?["in_use"].yes()
                            && !a["code"].s().eq_ignore_ascii_case(old["code"].s())
                        {
                            return Err(invalid("Cannot change a currency code in use."));
                        }
                    }
                    u.save_ref(kind, id, &values)?;
                    result["id"] = id.into()
                }
                "delete" => u.delete_reference(kind, a[id_key].id()?)?,
                "sort" if kind == "categories" => u.reorder(kind, &as_ids(&a["categoryIds"])?)?,
                _ => return Err(invalid("Invalid dictionary action.")),
            }
            Ok(())
        })?;
        self.success(result)
    }

    pub fn payment_methods(&self) -> Web {
        let action = self.path.trim_start_matches("endpoints/payments/");
        let a = &self.input;
        if action == "get" {
            let mut v = self.base_view();
            v["paymentMethods"] = self.read(|u| {
                let mut refs = self.reference_view(u)?;
                u.used_references(&mut refs)?;
                Ok(refs.take_key("paymentMethods"))
            })?;
            return self.html("payment-methods.html", &v);
        }
        self.private_guard()?;
        let mut result = json!({"message": self.t("success")});
        let mut media = MediaChanges::new(self.app);
        let mut icon = String::new();
        if action == "add" {
            let raw = a["icon-url"].s().trim();
            let files = self.file_list("paymenticon");
            let data = if !raw.is_empty() {
                self.logo_bytes(raw)?
            } else if files.len() == 1 {
                files[0].read(8 << 20)?
            } else {
                vec![]
            };
            if data.is_empty() || a["paymentname"].s().trim().is_empty() {
                return Err(invalid("Payment name and icon are required."));
            }
            icon = media.store_icon(&data, "", 192)?;
        }
        self.write(|u| {
            let kind = "payment_methods";
            match action {
                "add" => {
                    let id = u.save_ref(
                        kind,
                        0,
                        &json!({"name": a["paymentname"].s().trim(), "enabled": 1}),
                    )?;
                    let order =
                        u.val(
                            "SELECT max(\"order\") FROM payment_methods WHERE user_id=?",
                            bind![u.uid],
                        )?
                        .i() + 1;
                    u.save(kind, id, &json!({"icon": icon, "order": order}))?;
                    result["id"] = id.into();
                    result["paymentId"] = id.into()
                }
                "toggle" => {
                    let id = a["paymentId"].id()?;
                    let enabled = a["enabled"].yes();
                    if !enabled && u.ref_usage(kind, id)?["in_use"].yes() {
                        return Err(invalid(self.t("cant_delete_payment_method_in_use")));
                    }
                    u.save(kind, id, &json!({"enabled": i64::from(enabled)}))?;
                }
                "delete" => u.delete_reference(kind, a["id"].id()?)?,
                "sort" => u.reorder(kind, &as_ids(&a["paymentMethodIds"])?)?,
                "rename" => {
                    u.save_ref(kind, a["paymentId"].id()?, &a.pick("name"))?;
                }
                _ => return Err(missing("Payment action")),
            }
            Ok(())
        })?;
        media.commit(self.app);
        self.success(result)
    }
}
