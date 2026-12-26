//! Authorization Code + PKCE, with a single-use state bound to the browser
//! and provider configuration. Endpoint-only deployments use UserInfo.
//! Discovery deployments additionally validate an issuer-signed ID token.
use crate::*;
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use sha2::{Digest, Sha256, Sha384, Sha512};
use url::Url;
pub const OIDC_FIELDS: [(&str, &str); 14] = [
    ("name", "Name"),
    ("client_id", "ClientId"),
    ("client_secret", "ClientSecret"),
    ("authorization_url", "AuthUrl"),
    ("token_url", "TokenUrl"),
    ("user_info_url", "UserInfoUrl"),
    ("redirect_url", "RedirectUrl"),
    ("logout_url", "LogoutUrl"),
    ("user_identifier_field", "UserIdentifierField"),
    ("scopes", "Scopes"),
    ("auth_style", "AuthStyle"),
    ("auto_create_user", "AutoCreateUser"),
    ("password_login_disabled", "PasswordLoginDisabled"),
    ("require_email_verified", "RequireEmailVerified"),
];
pub const PROVIDER_VARS: [(&str, &str); 16] = [
    ("name", "OIDC_PROVIDER_NAME"),
    ("client_id", "OIDC_CLIENT_ID"),
    ("client_secret", "OIDC_CLIENT_SECRET"),
    ("authorization_url", "OIDC_AUTH_URL"),
    ("token_url", "OIDC_TOKEN_URL"),
    ("user_info_url", "OIDC_USERINFO_URL"),
    ("redirect_url", "OIDC_REDIRECT_URL"),
    ("logout_url", "OIDC_LOGOUT_URL"),
    ("user_identifier_field", "OIDC_USER_IDENTIFIER"),
    ("scopes", "OIDC_SCOPES"),
    ("auth_style", "OIDC_AUTH_STYLE"),
    ("enabled", "OIDC_ENABLED"),
    ("auto_create_user", "OIDC_AUTO_CREATE_USER"),
    ("password_login_disabled", "OIDC_DISABLE_PASSWORD_LOGIN"),
    ("require_email_verified", "OIDC_REQUIRE_EMAIL_VERIFIED"),
    ("issuer", "OIDC_ISSUER"),
];
const FLAGS: [&str; 4] = [
    "enabled",
    "auto_create_user",
    "password_login_disabled",
    "require_email_verified",
];
fn defaults() -> J {
    json!({
        "id": 1,
        "name": "",
        "client_id": "",
        "client_secret": "",
        "authorization_url": "",
        "token_url": "",
        "user_info_url": "",
        "redirect_url": "",
        "logout_url": "",
        "user_identifier_field": "sub",
        "scopes": "openid email profile",
        "auth_style": "auto",
        "auto_create_user": 0,
        "password_login_disabled": 0,
        "require_email_verified": 1
    })
}

pub fn simple_value(v: &J, limit: usize) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() <= limit && !s.chars().any(char::is_control))
}

pub fn trusted_oidc(raw: &str, d: &Destinations) -> bool {
    d.permits(raw) && (raw.starts_with("https://") || d.specific_host(raw))
}

pub fn provider_ready(c: &J, d: &Destinations) -> bool {
    let key = c["user_identifier_field"].s();
    !c["client_id"].s().trim().is_empty()
        && web_url(c["redirect_url"].s())
        && key.len() <= 80
        && !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        && ["authorization_url", "token_url", "user_info_url"]
            .iter()
            .all(|&k| trusted_oidc(c[k].s(), d))
        && (c["logout_url"].s().trim().is_empty() || trusted_oidc(c["logout_url"].s(), d))
}

impl App {
    pub fn load_provider(&mut self) -> Result<()> {
        let mut managed = json!({});
        let issuer = env("OIDC_ISSUER", "");
        if !issuer.is_empty() {
            let d = self.db.read(1, |u| u.outbound())?;
            if !trusted_oidc(&issuer, &d) || issuer.contains(['?', '#']) {
                return Err(invalid("Invalid OIDC issuer."));
            }
            let raw = format!(
                "{}/.well-known/openid-configuration",
                issuer.trim_end_matches('/')
            );
            let meta = d
                .request("GET", &raw, &[], vec![], 1 << 20, 12)
                .and_then(Remote::json)
                .map_err(|_| invalid("OIDC discovery failed."))?;
            if meta["issuer"] != issuer || !trusted_oidc(meta["jwks_uri"].s(), &d) {
                return Err(invalid("Invalid OIDC discovery metadata."));
            }
            managed["issuer"] = issuer.into();
            for (key, field) in [
                ("authorization_url", "authorization_endpoint"),
                ("token_url", "token_endpoint"),
                ("user_info_url", "userinfo_endpoint"),
                ("logout_url", "end_session_endpoint"),
            ] {
                if key != "logout_url" || !meta[field].s().is_empty() {
                    managed[key] = meta[field].s().into()
                }
            }
            self.discovery = meta
        }
        for (k, name) in PROVIDER_VARS {
            if k == "issuer" {
                continue;
            }
            if let Ok(value) = std::env::var(name) {
                let raw = value.trim();
                if FLAGS.contains(&k) {
                    if raw.is_empty() {
                        continue;
                    }
                    if !matches!(
                        raw.to_lowercase().as_str(),
                        "1" | "true" | "on" | "yes" | "0" | "false" | "off" | "no"
                    ) {
                        return Err(invalid(format!("Invalid {name}.")));
                    }
                    managed[k] = i64::from(truth(raw)).into()
                } else {
                    managed[k] = raw.into()
                }
            }
        }
        if let Some(value) = mounted_secret("OIDC_CLIENT_SECRET_FILE")? {
            managed["client_secret"] = value.into()
        }
        self.oidc_managed = managed;
        Ok(())
    }

    pub fn provider(&self, u: &Unit) -> Result<J> {
        Ok(defaults()
            .merge(u.one("SELECT * FROM oauth_settings ORDER BY id LIMIT 1", vec![])?)
            .merge(json!({
                "enabled": u.val("SELECT oidc_oauth_enabled FROM admin LIMIT 1",vec![])?
            }))
            .merge(self.oidc_managed.clone()))
    }
}

impl Page<'_> {
    pub fn identity_provider(&self) -> Result<(J, Destinations)> {
        self.app
            .db
            .read(1, |u| Ok((self.app.provider(u)?, u.outbound()?)))
    }

    pub fn configure_provider(&self, action: &str) -> Web {
        self.require_admin()?;
        self.write(|u| {
            let current = self.app.provider(u)?;
            let d = u.outbound()?;
            let a = &self.input;
            let managed = &self.app.oidc_managed;
            if action == "enableoidc" {
                if managed.has("enabled") {
                    return Err(fault(403, "managed", "Managed by deployment."));
                }
                let on = a["oidcEnabled"].yes();
                if on && !provider_ready(&current, &d) {
                    return Err(invalid("Configure the identity provider first."));
                }
                u.exec(
                    "UPDATE admin SET oidc_oauth_enabled=?,login_disabled=0",
                    bind![on],
                )?;
                return Ok(());
            }
            let existing = u.one("SELECT * FROM oauth_settings ORDER BY id LIMIT 1", vec![])?;
            let mut data = defaults().merge(existing.clone());
            for (col, suffix) in OIDC_FIELDS {
                if managed.has(col) {
                    continue;
                }
                let Some(raw) = a.get(format!("oidc{suffix}")) else {
                    continue;
                };
                if FLAGS.contains(&col) {
                    data[col] = i64::from(raw.yes()).into();
                    continue;
                }
                if col == "client_secret" && matches!(raw.s().trim(), "" | "********") {
                    continue;
                }
                if !simple_value(raw, 4096) {
                    return Err(invalid("Invalid configuration."));
                }
                data[col] = raw.s().trim().into();
            }
            let effective = data.clone().merge(managed.clone());
            if !provider_ready(&effective, &d) {
                return Err(invalid("Invalid or incomplete identity provider settings."));
            }
            if !current["client_secret"].s().is_empty()
                && current["client_secret"] == effective["client_secret"]
                && (current["token_url"] != effective["token_url"]
                    || current["client_id"] != effective["client_id"])
            {
                return Err(invalid(
                    "Re-enter the client secret for the new destination.",
                ));
            }
            if !a["oidcEnabled"].is_null() && !managed.has("enabled") {
                u.exec(
                    "UPDATE admin SET oidc_oauth_enabled=?,login_disabled=0",
                    bind![a["oidcEnabled"].yes()],
                )?;
            }
            if existing.is_null() {
                u.insert("oauth_settings", &data)?;
            } else {
                u.edit(
                    "oauth_settings",
                    &data.omit("id updated_at created_at"),
                    "id=?",
                    bind![existing["id"]],
                )?;
            }
            Ok(())
        })?;
        self.success(json!({"message": self.t("success")}))
    }

    pub fn start_oidc(&mut self, c: &J) -> Result<String> {
        let (state, browser, nonce, verifier) = (random(24), random(24), random(24), random(32));
        self.app.db.write(0, |u| {
            u.challenge(
                "oidc",
                &format!("{state}:{browser}"),
                &json!({
                    "nonce": nonce,
                    "pkce": verifier,
                    "config": sha(compact(c))
                }),
                600,
            )
        })?;
        self.set_cookie("wallos_oidc", &browser, 600, true);
        let mut url = Url::parse(c["authorization_url"].s()).map_err(|_| denied())?;
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let scopes = c["scopes"]
            .s()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        url.query_pairs_mut().extend_pairs([
            ("response_type", "code"),
            ("client_id", c["client_id"].s()),
            ("redirect_uri", c["redirect_url"].s()),
            ("scope", &scopes),
            ("state", &state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("nonce", &nonce),
        ]);
        Ok(url.into())
    }

    fn provider_claims(&self, c: &J, d: &Destinations, pending: &J, code: &str) -> Result<J> {
        let styles: &[bool] = match c["auth_style"].s() {
            "in_params" | "params" | "client_secret_post" | "post" => &[false],
            "in_header" | "header" | "client_secret_basic" | "basic" => &[true],
            _ => &[true, false],
        };
        let mut token = J::Null;
        for &basic in styles {
            let mut headers = vec![
                (
                    "Content-Type".to_owned(),
                    "application/x-www-form-urlencoded".to_owned(),
                ),
                ("Accept".to_owned(), "application/json".to_owned()),
            ];
            let mut params = url::form_urlencoded::Serializer::new(String::new());
            params.extend_pairs([
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", c["redirect_url"].s()),
                ("code_verifier", pending["pkce"].s()),
            ]);
            if basic {
                let enc = |s: &str| {
                    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>()
                };
                headers.push((
                    "Authorization".to_owned(),
                    format!(
                        "Basic {}",
                        STANDARD.encode(format!(
                            "{}:{}",
                            enc(c["client_id"].s()),
                            enc(c["client_secret"].s())
                        ))
                    ),
                ));
            } else {
                params.append_pair("client_id", c["client_id"].s());
                if !c["client_secret"].s().is_empty() {
                    params.append_pair("client_secret", c["client_secret"].s());
                }
            }
            let resp = d.request(
                "POST",
                c["token_url"].s(),
                &headers,
                params.finish().into_bytes(),
                1 << 20,
                15,
            )?;
            if !resp.ok() {
                if matches!(resp.status, 400 | 401) {
                    continue;
                }
                return Err(denied());
            }
            token = if resp.headers.get(header::CONTENT_TYPE).is_some_and(|s| {
                s.as_bytes()
                    .starts_with(b"application/x-www-form-urlencoded")
            }) {
                fields_form(&url_form(&resp.data))
            } else {
                strict(resp.data)?
            };
            if !token["access_token"].s().is_empty() {
                break;
            }
        }
        let access = token["access_token"].s();
        if access.is_empty()
            || !token["token_type"]
                .or_text("Bearer")
                .eq_ignore_ascii_case("bearer")
            || token["expires_in"].i() < 0
        {
            return Err(denied());
        }
        let meta = &self.app.discovery;
        let subject = if c.has("issuer") {
            let keys = d
                .request("GET", meta["jwks_uri"].s(), &[], vec![], 1 << 20, 12)?
                .json()?;
            Some(verified_subject(c, meta, &keys, pending, &token)?)
        } else {
            None
        };
        let hdr = [
            ("Authorization".to_owned(), format!("Bearer {access}")),
            ("Accept".to_owned(), "application/json".to_owned()),
        ];
        let claims = d
            .request("GET", c["user_info_url"].s(), &hdr, vec![], 256 << 10, 15)?
            .json()?;
        if subject.is_some_and(|sub| claims["sub"] != sub) {
            return Err(denied());
        }
        Ok(claims)
    }

    fn link_identity(&self, c: &J, claims: &J) -> Result<J> {
        let key = c["user_identifier_field"].s();
        let id = &claims[key];
        if !id.is_string() && !id.is_number() {
            return Err(denied());
        }
        let sub = id.text().trim().to_owned();
        if sub.is_empty() || sub.len() > 512 || sub.chars().any(char::is_control) {
            return Err(denied());
        }
        let email = claims["email"].s().trim();
        let verified = claims["email_verified"].yes();
        let provider = sha(format!(
            "{}\n{key}",
            c["issuer"].or_text(c["user_info_url"].s())
        ));
        let hash = if c["auto_create_user"].yes()
            && self
                .app
                .db
                .read(1, |u| {
                    u.val(
                        "SELECT count(*) FROM user WHERE oidc_sub=? OR email=? COLLATE NOCASE",
                        bind![sub, email],
                    )
                })?
                .i()
                == 0
        {
            password_hash(&random(30))?
        } else {
            String::new()
        };
        self.app.db.write(1, |u| {
            if *c != self.app.provider(u)? {
                return Err(denied());
            }
            let mut existing = u.rows("SELECT * FROM user WHERE oidc_sub=? LIMIT 2", bind![sub])?;
            if existing.len() > 1 {
                return Err(denied());
            }
            let account = if let Some(row) = existing.pop() {
                row
            } else {
                if !valid_email(email) || c["require_email_verified"].yes() && !verified {
                    return Err(denied());
                }
                let mut users = u.rows(
                    "SELECT * FROM user WHERE email=? COLLATE NOCASE LIMIT 2",
                    bind![email],
                )?;
                if users.len() > 1 {
                    return Err(denied());
                }
                if let Some(user) = users.pop() {
                    if !user["oidc_sub"].s().trim().is_empty() || !verified && user["id"].i() == 1 {
                        return Err(denied());
                    }
                    u.exec(
                        "UPDATE user SET oidc_sub=? WHERE id=?",
                        bind![sub, user["id"]],
                    )?;
                    u.one("SELECT * FROM user WHERE id=?", bind![user["id"]])?
                } else {
                    if hash.is_empty() || u.val("SELECT 1 FROM user WHERE id=1", vec![])?.is_null()
                    {
                        return Err(denied());
                    }
                    let mut name = claims["preferred_username"].s().trim().to_owned();
                    if !valid_username(&name) || name.len() > 80 {
                        name = format!("user-{}", random(8))
                    }
                    if !u
                        .val(
                            "SELECT 1 FROM user WHERE username=? COLLATE NOCASE",
                            bind![name],
                        )?
                        .is_null()
                    {
                        name.push('-');
                        name.push_str(&random(6))
                    }
                    u.create_account(
                        &json!({
                            "oidc_sub": sub,
                            "email": email,
                            "username": name,
                            "language": self.lang,
                            "firstname": claims["given_name"],
                            "lastname": claims["family_name"]
                        }),
                        &hash,
                        "oidc",
                    )?
                }
            };
            let uid = account["id"].i();
            if account["account_status"] != "active" {
                return Err(denied());
            }
            u.exec(
                "INSERT OR IGNORE INTO federated_accounts(user_id,source) VALUES(?,?)",
                bind![uid, provider],
            )?;
            if u.val(
                "SELECT source FROM federated_accounts WHERE user_id=?",
                bind![uid],
            )? != provider
            {
                return Err(denied());
            }
            if verified && email.eq_ignore_ascii_case(account["email"].s()) {
                u.exec("DELETE FROM email_verification WHERE user_id=?", bind![uid])?;
            }
            if !u
                .val(
                    "SELECT 1 FROM email_verification WHERE user_id=?",
                    bind![uid],
                )?
                .is_null()
            {
                return Err(denied());
            }
            Ok(account)
        })
    }

    pub fn mark_identity(&self) -> Result<()> {
        self.write(|u| {
            u.challenge(
                "oidc-confirmed",
                &self.session,
                &json!({"uid": self.uid}),
                600,
            )?;
            u.challenge(
                "oidc-session",
                &self.session,
                &json!({"uid": self.uid}),
                SESSION_AGE,
            )
        })
    }

    pub fn oidc(&mut self) -> Web {
        self.header("referrer-policy", "no-referrer");
        self.oidc_login()
            .or_else(|_| redirect("/login.php?error=oidc_login_failed"))
    }

    fn oidc_login(&mut self) -> Web {
        if !self.get() {
            return Err(denied());
        }
        let (c, d) = self.identity_provider()?;
        if !c["enabled"].yes() || !provider_ready(&c, &d) {
            return Err(denied());
        }
        if matches!(self.path, "includes/oidc/oidc_login" | "oidc/login") {
            return redirect(&self.start_oidc(&c)?);
        }
        let callback = Url::parse(c["redirect_url"].s()).map_err(|_| denied())?;
        let code = self.q("code").to_owned();
        let state = self.q("state");
        let browser = self.cookie("wallos_oidc");
        if callback.path() != self.req.path
            || state.len() != 48
            || browser.len() != 48
            || code.is_empty()
            || code.len() > 4096
        {
            return Err(denied());
        }
        let key = format!("{state}:{browser}");
        self.set_cookie("wallos_oidc", "", -1, true);
        let pending = self
            .app
            .db
            .write(0, |u| u.challenge_data("oidc", &key, true))?;
        if pending.is_null() || !same(pending["config"].s(), &sha(compact(&c))) {
            return Err(denied());
        }
        let claims = self.provider_claims(&c, &d, &pending, &code)?;
        let account = self.link_identity(&c, &claims)?;
        if account["totp_enabled"].yes() {
            let token = random(32);
            self.app.db.write(0, |u| {
                u.challenge(
                    "login",
                    &token,
                    &json!({
                        "id": account["id"],
                        "version": account["session_version"],
                        "oidc": true
                    }),
                    300,
                )
            })?;
            self.set_cookie("wallos_challenge", &token, 300, true);
            return redirect("/totp.php");
        }
        self.sign_in(&account, false)?;
        self.mark_identity()?;
        redirect("/index.php")
    }
}

fn verified_subject(c: &J, discovery: &J, keys: &J, pending: &J, token: &J) -> Result<String> {
    let raw = token["id_token"].s();
    let client = c["client_id"].s();
    let head = decode_header(raw).map_err(|_| denied())?;
    let alg = format!("{:?}", head.alg);
    use Algorithm::*;
    let kty = match head.alg {
        RS256 | RS384 | RS512 | PS256 | PS384 | PS512 => "RSA",
        ES256 | ES384 => "EC",
        EdDSA => "OKP",
        _ => return Err(denied()),
    };
    let supported = discovery["id_token_signing_alg_values_supported"].items();
    if supported.is_empty() && head.alg != RS256
        || !supported.is_empty() && !supported.iter().any(|a| a == &alg)
    {
        return Err(denied());
    }
    let mut validation = Validation::new(head.alg);
    validation.set_required_spec_claims(&["iss", "aud", "exp", "sub"]);
    validation.set_audience(&[client]);
    validation.set_issuer(&[c["issuer"].s()]);
    validation.validate_nbf = true;
    validation.leeway = 30;
    let mut claims = J::Null;
    for jwk in keys["keys"].items().iter().take(128) {
        if jwk["kty"] != kty
            || head.kid.as_ref().is_some_and(|kid| jwk["kid"].s() != kid)
            || jwk.has("alg") && jwk["alg"] != alg
            || jwk.has("use") && jwk["use"] != "sig"
            || jwk.has("key_ops") && !jwk["key_ops"].items().iter().any(|k| k == "verify")
        {
            continue;
        }
        let Ok(jwk) = serde_json::from_value(jwk.clone()) else {
            continue;
        };
        let Ok(key) = DecodingKey::from_jwk(&jwk) else {
            continue;
        };
        if let Ok(value) = decode::<J>(raw, &key, &validation) {
            claims = value.claims;
            break;
        }
    }
    if claims["sub"].s().is_empty()
        || claims["nonce"].s().is_empty()
        || !same(claims["nonce"].s(), pending["nonce"].s())
        || claims["iat"].i() <= 0
        || claims["iat"].i() > now() + 60
    {
        return Err(denied());
    }
    if (claims["aud"].items().len() > 1 || claims.has("azp")) && claims["azp"] != client {
        return Err(denied());
    }
    if let Some(hash) = claims.get("at_hash") {
        let access = token["access_token"].s().as_bytes();
        let digest = match head.alg {
            RS256 | PS256 | ES256 => Sha256::digest(access).to_vec(),
            RS384 | PS384 | ES384 => Sha384::digest(access).to_vec(),
            RS512 | PS512 | EdDSA => Sha512::digest(access).to_vec(),
            _ => return Err(denied()),
        };
        if !same(
            hash.s(),
            &URL_SAFE_NO_PAD.encode(&digest[..digest.len() / 2]),
        ) {
            return Err(denied());
        }
    }
    Ok(claims["sub"].text())
}
