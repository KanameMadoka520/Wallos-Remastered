use crate::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
fn app_tag(s: &str, lo: usize, hi: usize, extra: &[u8]) -> bool {
    (lo..=hi).contains(&s.len())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || extra.contains(&c))
}

impl Page<'_> {
    pub fn mobile_auth(&mut self, write: bool) -> Result<()> {
        let key = self.api_key().to_owned();
        let (account, settings) = self.app.db.read(0, |u| {
            let account = u.mobile_account(&key)?;
            if account.is_null() {
                return Err(fault(401, "unauthorized", "Invalid API key."));
            }
            let settings = u.settings_for(account["id"].i())?;
            Ok((account, settings))
        })?;
        self.uid = account["id"].i();
        self.user = account;
        self.settings = settings;
        self.bound_key = key;
        self.now = self
            .now
            .with_time_zone(tz(&self.settings["user_timezone"].or_text("Asia/Shanghai")));
        self.language();
        if write && !self.user["mobile_write"].yes() {
            return Err(fault(
                403,
                "read_only",
                "Sign in to the app or regenerate your API key before making changes.",
            ));
        }
        self.charge("backend_request", 1, 0)
    }

    fn issue_mobile(&mut self, user: J) -> Web {
        let key = format!("{MOBILE_PREFIX}{}", random(32));
        let expires = (Timestamp::now().to_zoned_datetime(Tz::UTC) + jiff::Span::new().months(6))
            .timestamp()
            .as_second();
        let uid = user["id"].i();
        self.app.db.write(uid, |u| {
            if u.val(
                "SELECT 1 FROM user WHERE id=? AND account_status='active' AND \
                 session_version=?",
                bind![uid, user["session_version"]],
            )?
            .is_null()
            {
                return Err(expired());
            }
            u.exec(
                "DELETE FROM app_access WHERE user_id=? AND expires_at<=unixepoch()",
                bind![uid],
            )?;
            u.insert(
                "app_access",
                &json!({
                    "digest": sha(&key),
                    "user_id": uid,
                    "session_version": user["session_version"],
                    "expires_at": expires,
                    "created_at": now(),
                    "device": truncated(self.req.h("user-agent"),160)
                }),
            )
        })?;
        self.uid = uid;
        self.user = user;
        self.success(json!({
            "title": "Signed in",
            "username": self.user["username"],
            "api_key": key,
            "expires_at": expires
        }))
    }

    pub fn mobile_login(&mut self) -> Web {
        let a = &self.input;
        if a["username"].s().trim().is_empty() || a["password"].s().is_empty() {
            return Err(fault(
                400,
                "missing_credentials",
                "Send username and password.",
            ));
        }
        if self.password_disabled()? {
            return Err(fault(
                403,
                "password_login_disabled",
                "Single sign-on required.",
            ));
        }
        let account = self.credentials(a).map_err(|mut e| {
            e.code = match e.code {
                "login_failed" => "invalid_login",
                "unverified" => "email_not_verified",
                "rate_limit" => "too_many_attempts",
                code => code,
            };
            e
        })?;
        if account["totp_enabled"].yes() {
            let code = a["totp_code"].s().trim();
            if code.is_empty() {
                return Err(fault(401, "totp_required", "Two-factor code required."));
            }
            if !self
                .app
                .db
                .write(account["id"].i(), |u| u.verify_otp(code))?
            {
                self.login_rate(account["username"].s(), "failure")?;
                return Err(fault(401, "invalid_totp", "Invalid or reused code."));
            }
            self.login_rate(account["username"].s(), "success")?;
        }
        self.issue_mobile(account)
    }

    pub fn mobile_register(&mut self) -> Web {
        if self.password_disabled()? {
            return Err(fault(
                403,
                "password_login_disabled",
                "Single sign-on required.",
            ));
        }
        let a = &mut self.input;
        for k in [
            "username",
            "password",
            "email",
            "confirm_password",
            "main_currency",
        ] {
            if a[k].s().trim().is_empty() {
                return Err(fault(400, "missing_fields", "Missing registration fields."));
            }
        }
        if !valid_email(a["email"].s().trim()) {
            return Err(fault(400, "invalid_email", "Invalid email."));
        }
        if a["password"] != a["confirm_password"] {
            return Err(fault(400, "password_mismatch", "Passwords do not match."));
        }
        let currency = a["main_currency"].s().trim().to_uppercase();
        if !seed("en", "currencies")
            .iter()
            .any(|c| c["code"] == currency)
        {
            return Err(fault(400, "invalid_currency", "Unknown currency."));
        }
        a["main_currency"] = currency.into();
        let account = self.register(&self.input)?;
        self.success(json!({
            "title": "Registered",
            "require_validation": account["verification"].yes()
        }))
    }

    pub fn login_options(&self) -> Web {
        let (cfg, d) = self.identity_provider()?;
        let password = !self.password_disabled()?;
        let name = if cfg["enabled"].yes() && provider_ready(&cfg, &d) {
            cfg["name"].or_text("SSO").into()
        } else {
            J::Null
        };
        let total = self
            .read(|u| {
                u.val(
                    "SELECT count(*) FROM user WHERE account_status='active'",
                    vec![],
                )
            })?
            .i();
        let max = self.admin["max_users"].i();
        self.success(json!({
            "title": "Login options",
            "sso_name": name,
            "password_login": password,
            "no_users": total==0,
            "registration": password&&(total==0||self.admin["registrations_open"].yes()&&(max<=0||total<max)),
            "password_reset": password&&!self.admin["smtp_address"].s().trim().is_empty()&&!self.admin["server_url"].s().trim().is_empty(),
            "invite_required": self.admin["invite_only_registration"].yes()
        }))
    }

    pub fn redeem_app_code(&mut self) -> Web {
        let code = self.input["code"].s().trim();
        let verifier = self.input["verifier"].s().trim();
        let account = if token64(code) {
            self.app.db.write(0, |u| {
                let payload = u.challenge_data("app-code", code, true)?;
                let digest = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
                if !payload.is_null()
                    && app_tag(verifier, 43, 128, b"._~-")
                    && same(payload["challenge"].s(), &digest)
                {
                    u.one(
                        "SELECT * FROM user WHERE id=? AND session_version=? AND \
                         account_status='active'",
                        bind![payload["uid"], payload["version"]],
                    )
                } else {
                    Ok(J::Null)
                }
            })?
        } else {
            J::Null
        };
        if account.is_null() {
            return Err(fault(
                401,
                "invalid_code",
                "Sign-in expired or already used.",
            ));
        }
        self.issue_mobile(account)
    }

    pub fn app_consent(&mut self) -> Web {
        self.header("referrer-policy", "no-referrer");
        self.header("x-frame-options", "DENY");
        let mut key = self.cookie("wallos_app").to_owned();
        if self.get() && self.req.query.contains_key("challenge") {
            let challenge = self.q("challenge");
            let state = self.q("state");
            if !app_tag(challenge, 43, 43, b"_-") || !app_tag(state, 8, 128, b"_-") {
                return Err(invalid("Invalid app sign-in."));
            }
            key = random(24);
            self.write(|u| {
                u.challenge(
                    "app-browser",
                    &key,
                    &json!({"challenge": challenge, "state": state}),
                    600,
                )
            })?;
            self.set_cookie("wallos_app", &key, 600, true);
            if self.req.query.contains_key("sso") && self.uid == 0 {
                let (cfg, d) = self.identity_provider()?;
                if cfg["enabled"].yes() && provider_ready(&cfg, &d) {
                    return redirect(&self.start_oidc(&cfg)?);
                }
            }
        }
        let pending = self.read(|u| u.challenge_data("app-browser", &key, false))?;
        if pending.is_null() {
            self.set_cookie("wallos_app", "", -1, true);
            return redirect("/index.php");
        }
        if self.uid == 0 {
            return redirect("/login.php");
        }
        if !self.get() {
            self.parse(8192)?;
            self.require_csrf()?;
            if !same(self.input["flow"].s(), &sha(&key)) {
                return Err(invalid("The sign-in request changed. Try again."));
            }
            let result = self.write(|u| {
                if u.challenge_data("app-browser", &key, true)?.is_null() {
                    return Err(expired());
                }
                if self.input["allow"].is_null() {
                    return Ok("error=cancelled".to_owned());
                }
                let code = random(32);
                u.challenge(
                    "app-code",
                    &code,
                    &json!({
                        "uid": self.uid,
                        "version": self.user["session_version"],
                        "challenge": pending["challenge"]
                    }),
                    120,
                )?;
                Ok(format!("code={code}"))
            })?;
            self.set_cookie("wallos_app", "", -1, true);
            return redirect(&format!(
                "wallos://auth?{result}&state={}",
                encoded(pending["state"].s())
            ));
        }
        let mut v = self.base_view();
        v["question"] = self
            .t("app_sign_in_question")
            .replace("{name}", self.user["username"].s())
            .into();
        v["flow"] = sha(&key).into();
        self.html("consent.html", &v)
    }
}
