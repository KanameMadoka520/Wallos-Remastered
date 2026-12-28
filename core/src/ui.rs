//! Page view models. Pass only displayable fields to the rendering context.
use crate::*;
static UI: LazyLock<J> =
    LazyLock::new(|| serde_json::from_str(include_str!("../ui.json")).unwrap());
impl Page<'_> {
    pub fn html(&self, name: &str, v: &J) -> Web {
        let body = render(name, v)?;
        Ok(dynamic_reply(
            self.req,
            HTML,
            body.into_bytes(),
            self.get() && self.path != "passwordreset",
        ))
    }

    pub fn manifest(&self) -> Web {
        let mut icons = vec![];
        for size in ["192x192", "512x512"] {
            icons.push(json!({
                "src": format!("images/icon/android-chrome-{size}.png"),
                "sizes": size,
                "type": "image/png"
            }))
        }
        let data = json!({
            "id": "./",
            "name": format!("Wallos {}",self.admin["custom_edition_title"].or_text("Remastered")),
            "short_name": "Wallos",
            "start_url": "./",
            "scope": "./",
            "display": "standalone",
            "theme_color": "#8756c6",
            "background_color": "#ffffff",
            "icons": icons
        });
        Ok(reply(200, "application/manifest+json", compact(&data)))
    }

    pub fn base_view(&self) -> J {
        let labels = LANGUAGES
            .fields()
            .iter()
            .map(|(k, v)| json!({"id": k, "name": v["name"]}))
            .collect::<Vec<_>>();
        let mut color = self.settings["color_theme"].or_text(self.cookie("colorTheme"));
        if !matches!(
            color.as_str(),
            "red" | "green" | "blue" | "yellow" | "purple" | "custom"
        ) {
            color = "purple".into()
        }
        let mode = match self.settings["dark_theme"].or_num(2) {
            0 => "light",
            1 => "dark",
            _ => "automatic",
        };
        let dark = mode == "dark" || mode == "automatic" && self.cookie("inUseTheme") == "dark";
        // Never translate custom branding or write a translated default back to admin settings.
        let subtitle = match self.admin["custom_edition_subtitle"].s() {
            "" | "基于wallos原版深度魔改" | "基于 Wallos 的深度定制版" => {
                self.t("default_edition_subtitle")
            }
            custom => custom.to_owned(),
        };
        json!({
            "lang": self.lang,
            "dir": LANGUAGES[&self.lang]["dir"],
            "langs": labels,
            "zh": self.lang.starts_with("zh"),
            "v": VERSION,
            "path": self.path,
            "csrf": self.csrf,
            "theme": mode,
            "dark": dark,
            "color": color,
            "title": self.admin["custom_edition_title"].or_text("Remastered"),
            "subtitle": subtitle,
            "admin": self.uid==1,
            "uid": self.uid,
            "public": self.uid==0,
            "today": self.today().to_string(),
            "themeAuto": mode=="automatic"
        })
    }

    pub fn public_view(&mut self, message: &str) -> Web {
        let mut msg = message.to_owned();
        let info = if self.q("validated") == "true" {
            self.t("email_verified")
        } else if self.q("registered") == "true" {
            let mut s = self.t("registration_successful");
            if self.q("requireValidation") == "true" {
                s.push(' ');
                s.push_str(&self.t("user_email_waiting_verification"))
            }
            s
        } else if self.q("reset") == "true" {
            self.t("password_reset_successful")
        } else if self.q("sent") == "true" {
            self.tf(
                "password_reset_email_sent",
                "Check your inbox if the account exists.",
            )
        } else {
            String::new()
        };
        let mut view = self.base_view();
        let register = self.path == "registration";
        if register && !self.admin["installed"].yes() && self.local_login() {
            let token = random(24);
            self.set_cookie("wallos_setup", &token, 600, true);
            view["setupToken"] = token.into();
        }
        let title = self.t(match self.path {
            "login" => "login",
            "registration" => "register",
            "totp" => "totp_code",
            _ => "forgot_password",
        });
        let code = if register {
            "CREATE ACCOUNT"
        } else {
            "LOGIN ACCESS"
        };
        let overlay = json!({
            "page_code": code,
            "title": title,
            "kicker": "WALLOS // REMASTERED",
            "subtitle": view["subtitle"],
            "status": "WALLOS",
            "accent": view["title"]
        });
        let mut oidc = String::new();
        if self.path == "login" && self.admin["oidc_oauth_enabled"].yes() {
            let (cfg, dest) = self.identity_provider()?;
            if provider_ready(&cfg, &dest) {
                oidc = cfg["name"].or_text("SSO");
                view["providerURL"] = cfg["authorization_url"]
                    .s()
                    .split('?')
                    .next()
                    .unwrap_or_default()
                    .into();
            } else {
                msg = self.tf(
                    "oidc_not_configured",
                    "SSO is unavailable. Check the provider settings.",
                )
            }
            if self.q("error") == "oidc_login_failed" {
                msg = self.t("login_failed")
            }
        }
        let has_password = !self.password_disabled()?;
        let mut fields = Vec::new();
        let mut field =
            |key: &str, typ: &str, label: &str, auto: &str, icon: &str, required: bool| {
                fields.push(json!({
                    "key": key,
                    "type": typ,
                    "label": self.t(label),
                    "auto": auto,
                    "icon": icon,
                    "required": required
                }));
            };
        if register || self.path == "login" && has_password {
            field("username", "text", "username", "username", "user", true)
        }
        if register || self.path == "passwordreset" && self.q("token").is_empty() {
            field("email", "email", "email", "email", "envelope", true)
        }
        if register {
            field(
                "firstname",
                "text",
                "firstname",
                "given-name",
                "user",
                false,
            );
            field("lastname", "text", "lastname", "family-name", "user", false)
        }
        if self.path == "login" && has_password {
            field(
                "password",
                "password",
                "password",
                "current-password",
                "lock",
                true,
            )
        }
        if self.path == "totp" {
            field(
                "one-time-code",
                "text",
                "totp_code",
                "one-time-code",
                "key",
                true,
            )
        }
        if register || self.path == "passwordreset" && !self.q("token").is_empty() {
            field(
                "password",
                "password",
                "password",
                "new-password",
                "lock",
                true,
            );
            field(
                "confirm_password",
                "password",
                "confirm_password",
                "new-password",
                "lock",
                true,
            )
        }
        if register && self.admin["invite_only_registration"].yes() && self.admin["installed"].yes()
        {
            field("invite_code", "text", "invite_code", "off", "ticket", true)
        }
        view.extend_from(json!({
            "overlay": overlay,
            "error": msg,
            "info": info,
            "fields": fields,
            "oidc": oidc,
            "register": register,
            "hasPassword": has_password,
            "allowRegistration": self.admin["registrations_open"].yes(),
            "fresh": !self.admin["installed"].yes(),
            "token": self.q("token"),
            "email": self.q("email"),
            "currencies": seed(&self.lang,"currencies")
        }));
        self.html("public.html", &view)
    }

    pub fn user_styles(&self) -> Web {
        let (custom, colors) = self.read(|u| {
            let css = u.val(
                "SELECT css FROM custom_css_style WHERE user_id=? ORDER BY rowid LIMIT 1",
                bind![u.uid],
            )?;
            let colors = if self.settings["color_theme"] == "custom" {
                u.one(
                    "SELECT * FROM custom_colors WHERE user_id=? ORDER BY rowid LIMIT 1",
                    bind![u.uid],
                )?
            } else {
                J::Null
            };
            Ok((css, colors))
        })?;
        let mut css = String::new();
        if !colors.is_null() {
            css.push_str(":root {");
            for k in ["main_color", "accent_color", "hover_color", "text_color"] {
                let value = colors[k].s();
                if !hex_color(value) {
                    continue;
                }
                let name = k.replace('_', "-");
                let rgb = u32::from_str_radix(&value[1..], 16).unwrap();
                css.push_str(&format!(
                    "--{name}:{value};--{name}-rgb:{},{},{};",
                    rgb >> 16,
                    (rgb >> 8) & 255,
                    rgb & 255
                ))
            }
            css.push_str("}\n")
        }
        css.push_str(custom.s());
        Ok(with_header(
            dynamic_reply(self.req, "text/css; charset=utf-8", css.into_bytes(), true),
            "cross-origin-resource-policy",
            "same-origin",
        ))
    }

    pub fn shell(&mut self) -> Result<J> {
        let mut v = self.base_view();
        let route = format!("{}.php", self.path);
        let title = self.t(match self.path {
            "index" => "dashboard",
            "agent" => "agent.title",
            s => s,
        });
        let mobile = self.settings["mobile_nav"].yes();
        let decor = self.settings["decorative_background"].yes();
        let wallpaper = self.settings["dynamic_wallpaper"].yes();
        let blur = self.settings["dynamic_wallpaper_blur"].yes();
        let privacy = self.privacy();
        self.read(|u| {
            if !privacy && matches!(self.path, "settings" | "subscriptions" | "logos") {
                v["googleConfigured"] = u.val("SELECT EXISTS(SELECT 1 FROM google_search WHERE user_id=? AND api_key<>'')", bind![u.uid])?.yes().into();
            }
            // Avoid an empty, render-blocking CSS request on standard themes.
            // User-supplied CSS stays on an authenticated, no-store route.
            v["customStyles"] = (self.settings["color_theme"] == "custom"
                || u.val("SELECT EXISTS(SELECT 1 FROM custom_css_style WHERE user_id=? AND css<>'')", bind![u.uid])?.yes())
            .into();
            Ok(())
        })?;
        let marker = json!({"token": "", "requested_at": ""})
            .merge(self.app.marker().pick("token requested_at"));
        let mut user = self.user.pick("id username avatar email firstname lastname main_currency language totp_enabled user_group");
        if user["avatar"].s().trim().is_empty() {
            user["avatar"] = "images/avatars/0.svg".into()
        }
        if privacy {
            user.extend_from(json!({
                "username": "Wallos",
                "firstname": "Demo",
                "lastname": "",
                "email": "demo@example.invalid",
                "avatar": "images/avatars/0.svg"
            }))
        } else {
            for k in ["firstname", "lastname"] {
                user[k] = decoded(user[k].s()).into()
            }
        }
        let bit = |v: bool| if v { "1" } else { "0" };
        for (k, val) in [
            ("theme", v["theme"].s()),
            ("colorTheme", v["color"].s()),
            ("dynamicWallpaper", bit(wallpaper)),
            ("dynamicWallpaperBlur", bit(blur)),
            ("wallosScreenshotPrivacy", bit(privacy)),
        ] {
            if self.cookie(k) != val {
                self.set_cookie(k, val, SESSION_AGE, false)
            }
        }
        let pref = &self.settings;
        let scenes = &UI["scenes"];
        v.extend_from(localized_group(&UI, &self.lang).clone());
        v.extend_from(json!({
            "pageTitle": title,
            "user": user,
            "settings": pref,
            "mobile": mobile,
            "decor": decor,
            "wallpaper": wallpaper,
            "blur": blur,
            "privacy": privacy,
            "privacySeed": &sha(format!("privacy:{}",self.session))[..20],
            "transitionEnabled": pref["page_transition_enabled"].yes(),
            "transitionStyle": pref["page_transition_style"].or_text("shutter"),
            "transitionTitle": title,
            "transitionSceneRoutes": scenes,
            "transitionCurrentRoute": route,
            "transitionCurrentScene": scenes[&route].or_text("generic"),
            "wallpaperSources": UI["sources"],
            "marker": marker,
            "paidTools": !privacy&&matches!(self.path,"index"|"subscriptions"|"calendar")
        }));
        Ok(v)
    }

    pub fn render_page(&mut self) -> Web {
        if self.path == "custom.css" {
            return self.user_styles();
        }
        if !self.get() {
            return Err(fault(405, "invalid_request_method", "Use GET."));
        }
        let mut v = self.shell()?;
        match self.path {
            "agent" => {
                let mut labels = json!({});
                for k in dictionary("en").keys() {
                    if let Some(key) = k.strip_prefix("agent.") {
                        labels[key] = self.t(k).into()
                    }
                }
                v["labels"] = labels;
                v["tools"] = J::Array(
                    CATALOG
                        .iter()
                        .map(|t| json!({"name": t["name"], "grants": required_scopes(t)}))
                        .collect(),
                );
            }
            "index" => self.dashboard(&mut v)?,
            "about" => v.extend_from(json!({
                "demo": enabled("DEMO_MODE",false),
                "sections": [
                    {"id": "about-remastered", "label": "Wallos-Remastered"},
                    {"id": "about-upstream", "label": self.t("about")},
                    {"id": "about-credits", "label": self.t("credits")}
                ]
            })),
            "logos" => {}
            "profile" => self.profile_page(&mut v)?,
            "settings" => self.settings_page(&mut v)?,
            "stats" => self.stats_page(&mut v)?,
            "calendar" => self.calendar_view(&mut v)?,
            "subscriptions" => self.subscription_page(&mut v, true)?,
            "admin" => self.admin_page(&mut v)?,
            _ => return Ok(not_found()),
        }
        self.html("layout.html", &v)
    }
}
