//! Browser sessions and mobile credentials have independent scopes.
//! Revalidate a queued mutation under the write lock before touching user data.
use crate::*;
pub const MOBILE_PREFIX: &str = "wapp_";
impl Unit<'_> {
    pub fn mobile_account(&self, key: &str) -> Result<J> {
        if key.is_empty() || key.len() > 256 || key.starts_with("v2:") {
            return Ok(J::Null);
        }
        if key.starts_with(MOBILE_PREFIX) {
            return self.one(
                "SELECT a.*,1 AS mobile_write,1 AS device FROM app_access s JOIN user a ON \
                 a.id=s.user_id AND s.session_version=a.session_version
                 WHERE s.digest=? AND a.account_status='active' AND s.expires_at>unixepoch()",
                bind![sha(key)],
            );
        }
        let mut accounts = self.rows(
            "SELECT *,api_key LIKE 'v2:%' AS mobile_write,0 AS device FROM user WHERE \
             account_status='active' AND api_key IN (?,?) LIMIT 2",
            bind![key, format!("v2:{}", sha(key))],
        )?;
        Ok(if accounts.len() == 1 {
            accounts.pop().unwrap()
        } else {
            J::Null
        })
    }

    pub fn start_session(&self, user: &J, expiry: i64) -> Result<(String, String)> {
        let sid = random(32);
        let csrf = random(32);
        self.insert(
            "web_sessions",
            &json!({
                "digest": sha(&sid),
                "user_id": user["id"],
                "session_version": user["session_version"],
                "csrf": csrf,
                "expires_at": expiry,
                "created_at": now()
            }),
        )?;
        Ok((sid, csrf))
    }

    pub fn challenge(&self, purpose: &str, token: &str, data: &J, ttl: i64) -> Result<()> {
        self.exec(
            "INSERT INTO auth_challenges(digest,purpose,payload,expires_at) \
             VALUES(?,?,?,unixepoch()+?)
             ON CONFLICT(digest) DO UPDATE SET \
             purpose=excluded.purpose,payload=excluded.payload,expires_at=excluded.expires_at",
            bind![
                sha(format!("{purpose}:{token}")),
                purpose,
                compact(data),
                ttl
            ],
        )?;
        Ok(())
    }

    pub fn challenge_data(&self, purpose: &str, token: &str, consume: bool) -> Result<J> {
        if token.is_empty() {
            return Ok(J::Null);
        }
        let key = sha(format!("{purpose}:{token}"));
        let v = self.val(
            "SELECT payload FROM auth_challenges WHERE digest=? AND purpose=? AND \
             expires_at>unixepoch()",
            bind![key, purpose],
        )?;
        if v.is_null() {
            return Ok(J::Null);
        }
        if consume {
            self.exec("DELETE FROM auth_challenges WHERE digest=?", bind![key])?;
        }
        strict(v.s())
    }

    pub fn admin_config(&self) -> Result<J> {
        let mut cfg = self.must(
            "Configuration",
            "SELECT *,EXISTS(SELECT 1 FROM user) AS installed FROM admin LIMIT 1",
            vec![],
        )?;
        cfg["installed"] = cfg["installed"].yes().into();
        Ok(cfg)
    }

    pub fn settings_for(&self, uid: i64) -> Result<J> {
        self.one(
            "SELECT * FROM settings WHERE user_id=? ORDER BY rowid LIMIT 1",
            bind![uid],
        )
    }
}

impl Page<'_> {
    pub fn with<T>(&self, write: bool, f: impl FnOnce(&mut Unit) -> Result<T>) -> Result<T> {
        self.app.db.transact(self.uid, write, |u| {
            u.now = self.now.clone();
            if self.uid > 0 {
                let valid = if !self.api {
                    u.val("SELECT 1 FROM web_sessions w JOIN user a ON a.id=w.user_id WHERE a.id=? AND \
                           w.digest=?
                           AND a.account_status='active' AND a.session_version=w.session_version AND \
                           w.expires_at>unixepoch()", bind![self.uid, self.session])?.yes()
                } else if !self.bound_key.is_empty() {
                    let account = u.mobile_account(&self.bound_key)?;
                    account["id"].i() == self.uid
                        && account["session_version"] == self.user["session_version"]
                } else {
                    u.val("SELECT 1 FROM user WHERE id=? AND session_version=? AND \
                           account_status='active'", bind![self.uid, self.user["session_version"]])?
                        .yes()
                };
                if !valid {
                    return Err(expired());
                }
            }
            f(u)
        })
    }

    pub fn read<T>(&self, f: impl FnOnce(&mut Unit) -> Result<T>) -> Result<T> {
        self.with(false, f)
    }

    pub fn write<T>(&self, f: impl FnOnce(&mut Unit) -> Result<T>) -> Result<T> {
        self.with(true, f)
    }

    pub fn load(&mut self) -> Result<()> {
        let raw = self.cookie("PHPSESSID");
        if !raw.is_empty() && raw.len() <= 192 {
            self.session = sha(raw)
        }
        let (mut admin, user, settings) = self.app.db.read(0, |u| {
            let cfg = u.admin_config()?;
            if self.session.is_empty() {
                return Ok((cfg, J::Null, J::Null));
            }
            let account = u.one(
                "SELECT u.*,w.csrf,w.expires_at AS session_expires_at,w.created_at AS \
                 session_created_at
                 FROM web_sessions w JOIN user u ON u.id=w.user_id AND \
                 u.session_version=w.session_version
                 WHERE w.digest=? AND w.expires_at>unixepoch() AND u.account_status='active'",
                bind![self.session],
            )?;
            let settings = if account.is_null() {
                J::Null
            } else {
                u.settings_for(account["id"].i())?
            };
            Ok((cfg, account, settings))
        })?;
        if let Some(v) = self.app.oidc_managed.get("enabled") {
            admin["oidc_oauth_enabled"] = v.clone()
        }
        self.admin = admin;
        self.csrf = user["csrf"].text();
        self.user = user;
        self.settings = settings;
        if self.user.is_null() && self.get() && !self.path.starts_with("endpoints/") {
            self.resume_login()?
        }
        if !self.user.is_null() {
            self.uid = self.user["id"].i();
            self.now = self
                .now
                .with_time_zone(tz(&self.settings["user_timezone"].or_text("Asia/Shanghai")));
        }
        self.language();
        Ok(())
    }

    pub fn language(&mut self) {
        let cookie = normalize_lang(self.cookie("language"));
        let setting = normalize_lang(self.user["language"].s());
        let query = normalize_lang(self.q("set_language"));
        // A tab can be displaying a different language from the stored account
        // preference. Keep its HTML fragments and messages in that language
        // without changing cookies, other tabs, or the API client's locale.
        let page_lang = if self.path.starts_with("endpoints/") {
            normalize_lang(self.req.h("x-wallos-language"))
        } else {
            String::new()
        };
        if !query.is_empty() {
            self.set_cookie("language", &query, 365 * 86400, false);
            self.lang = query
        } else if !page_lang.is_empty() {
            self.lang = page_lang
        } else if !setting.is_empty() {
            self.lang = setting
        } else if !cookie.is_empty() {
            self.lang = cookie
        } else {
            self.lang = "zh_cn".to_owned()
        }
    }

    pub fn device_hash(&self) -> String {
        let token = self.cookie("wallos_push_device");
        if token64(token) {
            sha(token)
        } else {
            String::new()
        }
    }

    pub fn sync_browser(&self, u: &Unit, uid: i64) -> Result<()> {
        let digest = self.device_hash();
        if !digest.is_empty() {
            u.exec(
                "DELETE FROM push_subscriptions WHERE device_hash=? AND user_id<>?",
                bind![digest, uid],
            )?;
        }
        Ok(())
    }

    fn resume_login(&mut self) -> Result<()> {
        let raw = unquote(self.cookie("wallos_login"));
        let parts: Vec<_> = raw.splitn(3, '|').collect();
        if parts.len() != 3 || !token64(parts[1]) {
            return Ok(());
        }
        let hash = format!("v2:{}", sha(parts[1]));
        let result = self.app.db.write(0, |u| {
            let user = u.one(
                "SELECT a.*,unixepoch(l.timestamp)+2592000 AS login_expiry FROM user a JOIN \
                 login_tokens l ON a.id=l.user_id
                 WHERE a.username=? AND a.account_status='active' AND l.token IN (?,?) AND \
                 l.timestamp>datetime('now','-30 days')
                 AND l.timestamp<=CURRENT_TIMESTAMP LIMIT 1",
                bind![parts[0], parts[1], hash],
            )?;
            if user.is_null() {
                return Ok(None);
            }
            self.sync_browser(u, user["id"].i())?;
            let (sid, csrf) = u.start_session(&user, user["login_expiry"].i())?;
            u.exec(
                "UPDATE login_tokens SET token=? WHERE user_id=? AND token=?",
                bind![hash, user["id"], parts[1]],
            )?;
            let settings = u.settings_for(user["id"].i())?;
            Ok(Some((user, settings, sid, csrf)))
        })?;
        if let Some((user, settings, sid, csrf)) = result {
            self.set_cookie(
                "PHPSESSID",
                &sid,
                (user["login_expiry"].i() - now()).max(1),
                true,
            );
            self.session = sha(sid);
            self.csrf = csrf;
            self.user = user;
            self.settings = settings
        } else {
            self.set_cookie("wallos_login", "", -1, true)
        }
        Ok(())
    }

    pub fn sign_in(&mut self, user: &J, remember: bool) -> Result<()> {
        let (account, sid, csrf, token) = self.app.db.write(user["id"].i(), |u| {
            let account = u.one(
                "SELECT * FROM user WHERE id=? AND account_status='active' AND \
                 session_version=?",
                bind![user["id"], user["session_version"]],
            )?;
            if account.is_null() {
                return Err(expired());
            }
            if !self.session.is_empty() {
                u.exec(
                    "DELETE FROM web_sessions WHERE digest=?",
                    bind![self.session],
                )?;
            }
            self.sync_browser(u, account["id"].i())?;
            let (sid, csrf) = u.start_session(&account, now() + SESSION_AGE)?;
            let mut token = String::new();
            if remember {
                token = random(32);
                u.insert(
                    "login_tokens",
                    &json!({
                        "user_id": account["id"],
                        "token": format!("v2:{}",sha(&token))
                    }),
                )?;
            }
            Ok((account, sid, csrf, token))
        })?;
        self.uid = account["id"].i();
        self.session = sha(&sid);
        self.csrf = csrf;
        self.set_cookie(
            "PHPSESSID",
            &sid,
            if remember { SESSION_AGE } else { 0 },
            true,
        );
        if remember {
            self.set_cookie(
                "wallos_login",
                &encoded(&format!(
                    "{}|{token}|{}",
                    account["username"].s(),
                    account["main_currency"].text()
                )),
                SESSION_AGE,
                true,
            )
        } else {
            self.set_cookie("wallos_login", "", -1, true)
        }
        self.set_cookie(
            "language",
            &account["language"].or_text("zh_cn"),
            365 * 86400,
            false,
        );
        self.user = account;
        Ok(())
    }

    pub fn logout(&mut self) -> Web {
        if self.get() {
            self.check_origin()?
        } else {
            self.parse(8192)?;
            self.require_csrf()?
        }
        let dest = self.write(|u| {
            let mut dest = "/login.php".to_owned();
            if !u
                .challenge_data("oidc-session", &self.session, true)?
                .is_null()
            {
                let cfg = self.app.provider(u)?;
                let link = cfg["logout_url"].s();
                if cfg["enabled"].yes() && web_url(link) {
                    dest = link.into()
                }
                u.challenge_data("oidc-confirmed", &self.session, true)?;
            }
            self.sync_browser(u, 0)?;
            u.exec(
                "DELETE FROM web_sessions WHERE digest=?",
                bind![self.session],
            )?;
            let raw = unquote(self.cookie("wallos_login"));
            let parts: Vec<_> = raw.splitn(3, '|').collect();
            if parts.len() == 3 {
                u.exec(
                    "DELETE FROM login_tokens WHERE user_id=? AND token IN (?,?)",
                    bind![self.uid, parts[1], format!("v2:{}", sha(parts[1]))],
                )?;
            }
            Ok(dest)
        })?;
        for k in ["wallos_push_device", "PHPSESSID", "wallos_login"] {
            self.set_cookie(k, "", -1, true)
        }
        redirect(&dest)
    }
}
