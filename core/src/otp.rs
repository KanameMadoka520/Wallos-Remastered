//! Single-use login challenges and recovery codes. Failed attempts commit in
//! the same transaction that consumes a successful TOTP step.
use crate::*;
use data_encoding::BASE32_NOPAD;
fn matched_step(secret: &str, code: &str, now: i64) -> i64 {
    if code.len() != 6 || !(16..=256).contains(&secret.len()) {
        return 0;
    }
    let Ok(key) = BASE32_NOPAD.decode(secret.trim_end_matches('=').to_ascii_uppercase().as_bytes())
    else {
        return 0;
    };
    if key.len() < 10 {
        return 0;
    }
    // Some existing accounts have a 10-byte secret. Preserve its length.
    let totp = totp_rs::Builder::new()
        .with_secret(key)
        .with_skew(0)
        .build_noncompliant();
    for sec in [0, -15, 15] {
        let t = now + sec;
        if t > 0 && same(&totp.generate(t as u64).to_string(), code) {
            return t / 30;
        }
    }
    0
}

impl Unit<'_> {
    pub fn verify_otp(&self, code: &str) -> Result<bool> {
        let r = self.one(
            "SELECT * FROM totp WHERE user_id=? ORDER BY rowid DESC LIMIT 1",
            bind![self.uid],
        )?;
        let time = now();
        let code = code.trim();
        if r.is_null() || r["lockout_until"].i() > time {
            return Ok(false);
        }
        let mut last = r["last_totp_used"].i();
        if last > time / 30 + 1 {
            last /= 30
        }
        let step = matched_step(r["totp_secret"].s(), code, time);
        let mut fields = json!({"failed_attempts": 0, "lockout_until": 0});
        if step > last && step > 0 {
            fields["last_totp_used"] = step.into()
        } else {
            let mut codes =
                serde_json::from_str::<Vec<String>>(r["backup_codes"].s()).unwrap_or_default();
            let mut found = None;
            if (8..=128).contains(&code.len()) {
                let hash = format!("v2:{}", sha(code));
                for (i, v) in codes.iter().enumerate() {
                    if same(v, &hash) || !v.starts_with("v2:") && same(v, code) {
                        found = Some(i)
                    }
                }
            }
            let Some(i) = found else {
                let mut attempts = r["failed_attempts"].i() + 1;
                let mut lock = 0;
                if attempts >= 5 {
                    attempts = 0;
                    lock = time + 30
                }
                self.exec(
                    "UPDATE totp SET failed_attempts=?,lockout_until=? WHERE user_id=?",
                    bind![attempts, lock, self.uid],
                )?;
                return Ok(false);
            };
            codes.remove(i);
            for v in &mut codes {
                if !v.starts_with("v2:") {
                    *v = format!("v2:{}", sha(&*v))
                }
            }
            fields["backup_codes"] = compact(&codes).into()
        }
        self.edit("totp", &fields, "user_id=?", bind![self.uid])?;
        Ok(true)
    }
}

impl Page<'_> {
    pub fn verify_login(&mut self) -> Web {
        let token = self.cookie("wallos_challenge");
        let result = self.app.db.write(0, |u| {
            let v = u.challenge_data("login", token, false)?;
            if v.is_null() {
                return Ok(None);
            }
            let uid = v["id"].i();
            let account = u.one(
                "SELECT * FROM user WHERE id=? AND account_status='active' AND session_version=? \
                 AND totp_enabled=1",
                bind![uid, v["version"]],
            )?;
            if account.is_null() {
                return Ok(None);
            }
            u.uid = uid;
            if !u.verify_otp(self.input["one-time-code"].s())? {
                return Ok(None);
            }
            u.challenge_data("login", token, true)?;
            Ok(Some((account, v["remember"].yes(), v["oidc"].yes())))
        })?;
        let Some((user, remember, identity)) = result else {
            return Err(fault(401, "invalid_code", self.t("totp_code_incorrect")));
        };
        self.set_cookie("wallos_challenge", "", -1, true);
        self.login_rate(user["username"].s(), "success")?;
        self.sign_in(&user, remember)?;
        if identity {
            self.mark_identity()?
        }
        redirect("/index.php")
    }

    pub fn enroll_otp(&self, enable: bool) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let result = self.write(|u| {
            let enabled = u.val("SELECT CAST(totp_enabled AS INTEGER) FROM user WHERE id=?", bind![u.uid])?.yes();
            if !enable {
                if !enabled || !u.verify_otp(a["totpCode"].s())? {
                    return Ok(J::Null);
                }
                u.exec("DELETE FROM totp WHERE user_id=?", bind![u.uid])?;
                u.exec("UPDATE user SET totp_enabled=0 WHERE id=?", bind![u.uid])?;
                return Ok(json!({}));
            }
            if enabled {
                return Err(fault(
                    409,
                    "already_enabled",
                    "Two-factor authentication is enabled.",
                ));
            }
            match a["action"].s() {
                "generate" => {
                    let mut raw = [0; 20];
                    getrandom::fill(&mut raw)
                        .map_err(|_| internal("Random source unavailable."))?;
                    let secret = BASE32_NOPAD.encode(&raw);
                    let uri = format!("otpauth://totp/Wallos:{}?algorithm=SHA1&digits=6&issuer=Wallos&period=30&secret={secret}", encoded(self.user["username"].s()));
                    u.challenge("enroll", &self.session, &json!({"id": u.uid, "secret": sha(&secret)}), 600)?;
                    Ok(json!({"secret": secret, "qrCodeUrl": uri}))
                }
                "verify" => {
                    let pending = u.challenge_data("enroll", &self.session, false)?;
                    let secret = a["totpSecret"].s();
                    let step = matched_step(secret, a["totpCode"].s(), now());
                    if step <= 0
                        || pending["id"].i() != u.uid
                        || !same(pending["secret"].s(), &sha(secret))
                    {
                        return Ok(J::Null);
                    }
                    let codes = (0..10).map(|_| random(10)).collect::<Vec<_>>();
                    let hashes = codes
                        .iter()
                        .map(|s| format!("v2:{}", sha(s)))
                        .collect::<Vec<_>>();
                    u.exec("DELETE FROM totp WHERE user_id=?", bind![u.uid])?;
                    u.insert("totp", &json!({
                        "user_id": u.uid,
                        "totp_secret": secret,
                        "backup_codes": compact(&hashes),
                        "last_totp_used": step
                    }))?;
                    u.exec("UPDATE user SET totp_enabled=1 WHERE id=?", bind![u.uid])?;
                    u.exec("DELETE FROM login_tokens WHERE user_id=?", bind![u.uid])?;
                    u.exec("DELETE FROM web_sessions WHERE user_id=? AND digest<>?", bind![u.uid, self.session])?;
                    let device = if self.api && self.bound_key.starts_with(MOBILE_PREFIX) {
                        sha(&self.bound_key)
                    } else {
                        String::new()
                    };
                    u.exec("DELETE FROM app_access WHERE user_id=? AND digest<>?", bind![u.uid, device])?;
                    u.challenge_data("enroll", &self.session, true)?;
                    Ok(json!({"backupCodes": codes}))
                }
                _ => Err(invalid("Invalid action.")),
            }
        })?;
        if result.is_null() {
            return self.json(json!({"success": false, "message": self.t("totp_code_incorrect")}));
        }
        self.success(json!({"message": self.t("success")}).merge(result))
    }
}
