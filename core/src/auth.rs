//! Password login, registration and account recovery.
use crate::*;
static PASSWORD_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
const DUMMY_HASH: &str = "$2a$11$1cMToOJQlLOmQWhvj.Af7OHYcV7Y9KEyqVUk9vp5AbOEDoTjvMlrC";
fn password_slot() -> Result<tokio::sync::SemaphorePermit<'static>> {
    PASSWORD_SLOTS
        .try_acquire()
        .map_err(|_| fault(429, "busy", "Too many concurrent sign-in attempts."))
}

pub fn password_hash(value: &str) -> Result<String> {
    if !(8..=72).contains(&value.len()) || value.contains('\0') {
        return Err(invalid("Password must contain 8–72 UTF-8 bytes."));
    }
    let _slot = password_slot()?;
    bcrypt::hash(value, 11).map_err(|_| internal("Password processing failed."))
}

pub fn matches_password(hash: &str, value: &str) -> Result<bool> {
    if value.len() > 4096 || value.is_empty() {
        return Ok(false);
    }
    let _slot = password_slot()?;
    let valid = hash.len() == 60;
    let candidate = if valid { hash } else { DUMMY_HASH };
    // Legacy hashes use the first 72 bytes even across UTF-8 boundaries.
    Ok(
        bcrypt::verify(&value.as_bytes()[..value.len().min(72)], candidate).unwrap_or(false)
            && valid,
    )
}

pub fn valid_username(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.contains(['|', '/', '\\', '<', '>', '"', '\''])
        && !name.chars().any(|c| c.is_ascii_control())
}

pub fn account_data(a: &J) -> Result<J> {
    let name = a["username"].s().trim();
    let email = a["email"].s().trim();
    if !valid_username(name) {
        return Err(invalid("Invalid username."));
    }
    if !valid_email(email) {
        return Err(invalid("Invalid email."));
    }
    let mut lang = normalize_lang(a["language"].s().trim());
    if lang.is_empty() {
        lang = "en".into()
    }
    let (first, last) = (a["firstname"].s().trim(), a["lastname"].s().trim());
    if first.len() > 150 || last.len() > 150 {
        return Err(invalid("Name is too long."));
    }
    Ok(json!({
        "email": email,
        "username": name,
        "firstname": stored(first),
        "lastname": stored(last),
        "language": lang,
        "avatar": "images/avatars/0.svg"
    }))
}

impl Unit<'_> {
    pub fn create_account(&self, a: &J, hash: &str, source: &str) -> Result<J> {
        let mut fields = account_data(a)?;
        let admin = self.must("Configuration", "SELECT * FROM admin LIMIT 1", vec![])?;
        let uid = self
            .val(
                "SELECT high_water_mark+1 FROM account_counters WHERE id=1",
                vec![],
            )?
            .i();
        if uid < 1 {
            return Err(invalid("Account sequence unavailable."));
        }
        if source == "public" && uid > 1 && !admin["registrations_open"].yes() {
            return Err(fault(403, "registration_closed", "Registration is closed."));
        }
        let max = admin["max_users"].i();
        if uid > 1
            && source != "admin"
            && max > 0
            && self
                .val(
                    "SELECT count(*) FROM user WHERE account_status='active'",
                    vec![],
                )?
                .i()
                >= max
        {
            return Err(fault(403, "registration_closed", "Account limit reached."));
        }
        if self
            .val(
                "SELECT 1 FROM user WHERE username=? COLLATE NOCASE OR email=? COLLATE NOCASE \
                 LIMIT 1",
                bind![fields["username"], fields["email"]],
            )?
            .yes()
        {
            return Err(invalid("Username or email is already in use."));
        }
        if source == "public" && uid > 1 && admin["invite_only_registration"].yes() {
            let invite = self.one(
                "SELECT id FROM invite_codes WHERE code=? AND deleted=0 AND (max_uses=0 OR \
                 uses_count<max_uses) LIMIT 1",
                bind![a["invite_code"].s().trim()],
            )?;
            if invite.is_null() {
                return Err(invalid("Invalid or exhausted invitation."));
            }
            self.exec(
                "UPDATE invite_codes SET uses_count=uses_count+1 WHERE id=?",
                bind![invite["id"]],
            )?;
            self.insert(
                "invite_code_usages",
                &json!({
                    "invite_code_id": invite["id"],
                    "used_by_user_id": uid,
                    "used_by_username": fields["username"],
                    "used_by_email": fields["email"]
                }),
            )?;
        }
        let lang = fields["language"].s();
        let code = a["main_currency"].s().trim().to_uppercase();
        for kind in ["currencies", "categories", "payment_methods"] {
            for (i, item) in seed(lang, kind).iter().enumerate() {
                let mut r = json!({"name": stored(item["name"].s()), "user_id": uid});
                if kind == "currencies" {
                    r.extend_from(json!({
                        "symbol": stored(item["symbol"].s()),
                        "code": item["code"],
                        "rate": "1"
                    }))
                } else {
                    r["order"] = (i + 1).into()
                }
                if kind == "payment_methods" {
                    r.extend_from(json!({"icon": item["icon"], "enabled": 1}))
                }
                if uid == 1 && self.edit(kind, &r, "id=? AND user_id=1", bind![item["id"].i()])? > 0
                {
                    continue;
                }
                self.insert(kind, &r)?;
            }
        }
        let currency = self
            .val(
                "SELECT id FROM currencies WHERE user_id=? ORDER BY code=? DESC,id LIMIT 1",
                bind![uid, code],
            )?
            .i();
        fields.extend_from(json!({
            "id": uid,
            "password": hash,
            "main_currency": currency,
            "api_key": null
        }));
        if source == "oidc" {
            fields["oidc_sub"] = a["oidc_sub"].clone()
        }
        self.insert("user", &fields)?;
        self.insert(
            "household",
            &json!({"name": stored(fields["username"].s()), "user_id": uid}),
        )?;
        if self
            .val("SELECT 1 FROM settings WHERE user_id=?", bind![uid])?
            .is_null()
        {
            self.insert(
                "settings",
                &json!({
                    "user_id": uid,
                    "remove_background": 1,
                    "user_timezone": "Asia/Shanghai",
                    "decorative_background": 1,
                    "dynamic_wallpaper_blur": 1,
                    "page_transition_enabled": 1,
                    "page_transition_style": "bluearchive_theme",
                    "subscription_display_columns": 1,
                    "subscription_value_visibility": r#"{"metrics":true,"payment_records":true}"#
                }),
            )?;
        } else {
            self.exec(
                "UPDATE settings SET remove_background=1 WHERE user_id=?",
                bind![uid],
            )?;
        }
        let mut user = self.must("Account", "SELECT * FROM user WHERE id=?", bind![uid])?;
        if uid > 1 && admin["require_email_verification"].yes() && source == "public" {
            self.insert(
                "email_verification",
                &json!({
                    "email": fields["email"],
                    "token": random(32),
                    "user_id": uid,
                    "email_sent": 0
                }),
            )?;
            user["verification"] = true.into();
        }
        Ok(user)
    }
}

impl Page<'_> {
    pub fn login_rate(&self, username: &str, mode: &str) -> Result<()> {
        let ip = &self.req.client;
        let mut name = username.trim().to_lowercase();
        if name.len() > 240 {
            name.clear()
        }
        let limit = match self.admin["login_rate_limit_max_attempts"].i() {
            x if x > 0 => x,
            _ => 10,
        };
        let block = match self.admin["login_rate_limit_block_minutes"].i() {
            x if x > 0 => x.min(1440),
            _ => 15,
        };
        self.app.db.transact(0, mode != "check", |u| {
            match mode {
                "check" => {
                    if u.val("SELECT 1 FROM login_attempts WHERE blocked_until>datetime('now') AND \
                              (ip_address=? OR username=? AND username!='') LIMIT 1", bind![ip, name])?.yes() {
                        return Err(fault(
                            429,
                            "rate_limit",
                            self.tf(
                                "login_rate_limited",
                                "Too many attempts. Please try again later.",
                            ),
                        ));
                    }
                }
                "success" => {
                    u.exec("DELETE FROM login_attempts WHERE username=? AND ip_address=?", bind![name, ip])?;
                }
                "failure" => {
                    let n = u.val("SELECT count(*) FROM login_attempts WHERE \
                                   attempted_at>=datetime('now','-15 minutes') AND success=0 AND (ip_address=? OR \
                                   username=? AND username!='')", bind![ip, name])?.i();
                    let until = if n + 1 >= limit {
                        (Timestamp::now() + SignedDuration::from_mins(block))
                            .strftime("%F %T")
                            .to_string()
                    } else {
                        String::new()
                    };
                    u.insert("login_attempts", &json!({
                        "ip_address": ip,
                        "username": name,
                        "success": 0,
                        "blocked_until": until
                    }))?;
                }
                _ => return Err(internal("Unexpected authentication step.")),
            }
            Ok(())
        })
    }

    pub fn recent_oidc(&self) -> bool {
        !self.user["oidc_sub"].s().trim().is_empty()
            && !self.session.is_empty()
            && self
                .app
                .db
                .read(0, |u| {
                    Ok(u.val(
                        "SELECT count(*) FROM auth_challenges WHERE digest=? AND \
                         purpose='oidc-confirmed' AND expires_at>unixepoch()",
                        bind![sha(format!("oidc-confirmed:{}", self.session))],
                    )?
                    .i() > 0)
                })
                .unwrap_or(false)
    }

    pub fn confirm_account(&self, pass: &str) -> Result<()> {
        if enabled("DEMO_MODE", false) {
            return Err(fault(403, "demo", "Unavailable in demo mode."));
        }
        if self.recent_oidc() {
            return Ok(());
        }
        let name = self.user["username"].s();
        self.login_rate(name, "check")?;
        if !matches_password(self.user["password"].s(), pass)? {
            if !pass.is_empty() {
                self.login_rate(name, "failure")?
            }
            return Err(fault(
                403,
                "password_required",
                self.t("account_confirm_required"),
            ));
        }
        self.login_rate(name, "success")
    }

    pub fn password_disabled(&self) -> Result<bool> {
        if !self
            .app
            .oidc_managed
            .get("enabled")
            .unwrap_or(&self.admin["oidc_oauth_enabled"])
            .yes()
        {
            return Ok(false);
        }
        self.app.db.read(0, |u| {
            Ok(self.app.provider(u)?["password_login_disabled"].yes())
        })
    }

    pub fn credentials(&self, a: &J) -> Result<J> {
        let name = a["username"].s().trim();
        if self.password_disabled()? {
            return Err(fault(403, "login_disabled", self.t("login_disabled")));
        }
        self.login_rate(name, "check")?;
        let (user, verify) = self.app.db.read(0, |u| {
            let user = u.one("SELECT * FROM user WHERE username=? LIMIT 1", bind![name])?;
            let verify = !user.is_null()
                && u.val(
                    "SELECT 1 FROM email_verification WHERE user_id=? LIMIT 1",
                    bind![user["id"]],
                )?
                .yes();
            Ok((user, verify))
        })?;
        if !matches_password(user["password"].s(), a["password"].s())? || user.is_null() {
            self.login_rate(name, "failure")?;
            return Err(fault(401, "login_failed", self.t("login_failed")));
        }
        if user["account_status"] != "active" {
            return Err(fault(
                403,
                "account_trashed",
                self.tf(
                    "account_trashed",
                    "This account is in the recycle bin. Contact your administrator.",
                ),
            ));
        }
        if verify {
            return Err(fault(
                403,
                "unverified",
                self.tf(
                    "email_verification_required",
                    "Verify your email address to sign in.",
                ),
            ));
        }
        if !user["totp_enabled"].yes() {
            self.login_rate(name, "success")?
        }
        Ok(user)
    }

    pub fn login(&mut self) -> Web {
        let user = self.credentials(&self.input)?;
        let remember = self.input["remember"].yes();
        if user["totp_enabled"].yes() {
            let token = random(32);
            self.app.db.write(0, |u| {
                u.challenge(
                    "login",
                    &token,
                    &json!({
                        "id": user["id"],
                        "version": user["session_version"],
                        "remember": remember
                    }),
                    300,
                )
            })?;
            self.set_cookie("wallos_challenge", &token, 300, true);
            return redirect("/totp.php");
        }
        self.sign_in(&user, remember)?;
        redirect("/index.php")
    }

    pub fn register(&self, a: &J) -> Result<J> {
        if a["password"] != a["confirm_password"] {
            return Err(invalid(self.t("passwords_dont_match")));
        }
        account_data(a)?;
        let hash = password_hash(a["password"].s())?;
        self.app
            .db
            .write(0, |u| u.create_account(a, &hash, "public"))
    }

    pub fn reset_password(&self, a: &J) -> Result<()> {
        let email = a["email"].s().trim();
        let token = a["token"].s();
        if !valid_email(email) {
            return Err(invalid("Invalid email."));
        }
        if token.is_empty() {
            return self.app.db.write(0, |u| {
                let r = u.one(
                    "SELECT id,email FROM user WHERE email=? COLLATE NOCASE AND \
                     account_status='active'",
                    bind![email],
                )?;
                if r.is_null()
                    || u.val(
                        "SELECT 1 FROM password_resets WHERE user_id=? AND \
                         created_at>=datetime('now','-5 minutes') LIMIT 1",
                        bind![r["id"]],
                    )?
                    .yes()
                {
                    return Ok(());
                }
                u.exec(
                    "DELETE FROM password_resets WHERE user_id=?",
                    bind![r["id"]],
                )?;
                u.insert(
                    "password_resets",
                    &json!({
                        "user_id": r["id"],
                        "email": r["email"],
                        "token": random(32),
                        "email_sent": 0
                    }),
                )?;
                Ok(())
            });
        }
        if a["password"] != a["confirm_password"] {
            return Err(invalid(self.t("passwords_dont_match")));
        }
        let bad = || invalid("Invalid or expired link.");
        if token.len() > 256 || token.starts_with("sha256:") {
            return Err(bad());
        }
        let digest = format!("sha256:{}", sha(token));
        let lookup = |u: &mut Unit| {
            u.val(
                "SELECT u.id FROM password_resets r JOIN user u ON u.id=r.user_id AND \
                 u.email=r.email
                 WHERE u.account_status='active' AND r.token IN (?,?) AND r.email=? AND \
                 r.created_at>datetime('now','-1 hour')",
                bind![token, digest, email],
            )
        };
        let uid = self.app.db.read(0, lookup)?.i();
        if uid < 1 {
            return Err(bad());
        }
        let hash = password_hash(a["password"].s())?;
        self.app.db.write(0, |u| {
            if lookup(u)?.i() != uid {
                return Err(bad());
            }
            u.exec("UPDATE user SET password=? WHERE id=?", bind![hash, uid])?;
            u.exec("DELETE FROM password_resets WHERE user_id=?", bind![uid])?;
            Ok(())
        })
    }

    pub fn public(&mut self) -> Web {
        if self.uid > 0 && self.path != "verifyemail" {
            return redirect("/index.php");
        }
        let installed = self.admin["installed"].yes();
        if !installed && self.path != "registration" {
            return redirect("/registration.php");
        }
        if self.path == "login"
            && self.get()
            && self.admin["login_disabled"].yes()
            && self.local_login()
            && !self.admin["registrations_open"].yes()
            && !self.admin["oidc_oauth_enabled"].yes()
        {
            let account = self.read(|u| {
                u.one(
                    "SELECT * FROM user WHERE id=1 AND account_status='active' AND totp_enabled=0 \
                     AND (SELECT count(*) FROM user)=1",
                    vec![],
                )
            })?;
            if !account.is_null() {
                self.sign_in(&account, false)?;
                return redirect("/index.php");
            }
        }
        if self.path == "passwordreset" && self.password_disabled()?
            || self.path == "registration"
                && installed
                && (!self.admin["registrations_open"].yes() || self.password_disabled()?)
        {
            return redirect("/login.php");
        }
        self.header("referrer-policy", "origin");
        if self.path == "verifyemail" {
            let token = self.q("token");
            let email = self.q("email");
            let valid = !token.is_empty()
                && token.len() <= 256
                && !token.starts_with("sha256:")
                && !email.is_empty()
                && self.app.db.write(0, |u| {
                    u.exec(
                        "DELETE FROM email_verification WHERE token IN (?,?) AND email=? AND user_id IN \
                         (SELECT id FROM user WHERE email=?)",
                        bind![token, format!("sha256:{}", sha(token)), email, email],
                    )
                })? == 1;
            return redirect(&format!("/login.php?validated={valid}"));
        }
        if self.path == "totp" && self.cookie("wallos_challenge").is_empty() {
            return redirect("/login.php");
        }
        let mut message = String::new();
        if !self.get() {
            self.check_origin()?;
            self.parse(128 << 10)?;
            let result = match self.path {
                "login" => self.login(),
                "registration" => self.register(&self.input).and_then(|u| {
                    redirect(&format!(
                        "/login.php?registered=true&requireValidation={}",
                        u["verification"] == true
                    ))
                }),
                "totp" => self.verify_login(),
                "passwordreset" => self.reset_password(&self.input).and_then(|_| {
                    redirect(if self.input["token"].s().trim().is_empty() {
                        "/passwordreset.php?sent=true"
                    } else {
                        "/login.php?reset=true"
                    })
                }),
                _ => return Ok(not_found()),
            };
            match result {
                Ok(r) => return Ok(r),
                Err(e) => message = public_error(e).message,
            }
        }
        self.public_view(&message)
    }
}
