use crate::*;
pub const AVATAR_DIR: &str = "images/uploads/logos/avatars/";
pub static ZONES: LazyLock<Vec<&str>> =
    LazyLock::new(|| include_str!("../zones.txt").split_whitespace().collect());
pub fn display_time(ts: i64, zone: Tz) -> String {
    Timestamp::from_second(ts)
        .map(|d| {
            d.to_zoned_datetime(zone)
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

impl Page<'_> {
    pub fn profile_page(&self, v: &mut J) -> Result<()> {
        let allow = !self.password_disabled()? || self.user["totp_enabled"].yes();
        let mut sections = vec![json!({"id":"profile-details","label":self.t("user_details")})];
        if allow {
            sections.push(json!({
                "id": "profile-2fa",
                "label": self.t("two_factor_authentication")
            }))
        }
        sections.extend([
            json!({"id": "profile-api", "label": self.t("api_key")}),
            json!({"id": "profile-account", "label": self.t("account")}),
        ]);
        let hint = if v["zh"].yes() {
            "新生成的个人 API 密钥具有当前账户的读写权限，管理员密钥还具备管理权限。密钥只显示一次，重新生成或停用会退出所有已连接的应用。请在「智能体访问」中单独创建有权限范围的 MCP 密钥。"
        } else {
            "A new personal API key grants read and write access to this account, including administrator access if applicable. It is shown once. Replacing or disabling it signs out connected apps. Use Agent Access for scoped MCP keys."
        };
        let mut avatars: Vec<_> = self
            .app
            .assets
            .paths()
            .filter_map(|path| path.strip_prefix("/images/avatars/"))
            .collect();
        avatars.sort_unstable();
        let choices: Vec<_> = ZONES
            .iter()
            .map(|name| json!({"value": name, "label": name.replace('_'," ")}))
            .collect();
        v.extend_from(json!({
            "sections": sections,
            "allowTOTP": allow,
            "demo": enabled("DEMO_MODE",false),
            "oidc": self.recent_oidc(),
            "canExport": self.group()!="free",
            "apiHint": hint,
            "avatars": avatars,
            "timezone": self.settings["user_timezone"].or_text("Asia/Shanghai"),
            "zones": choices
        }));
        self.read(|u| {
            v["currencies"] = self.reference_view(u)?.take_key("currencies");
            if self.privacy() {
                return Ok(());
            }
            let key = self.user["api_key"].s().trim();
            v["personalKey"] = (!key.is_empty()).into();
            v["legacyKey"] = (!key.is_empty() && !key.starts_with("v2:")).into();
            let mut devices = u.rows(
                "SELECT id,device,created_at,expires_at FROM app_access WHERE user_id=? AND \
                 expires_at>unixepoch() ORDER BY id DESC",
                bind![u.uid],
            )?;
            for device in &mut devices {
                for k in ["created_at", "expires_at"] {
                    device[k] = display_time(device[k].i(), self.now.time_zone().clone()).into()
                }
            }
            v["appDevices"] = J::Array(devices);
            let mut rows = u.rows(
                "SELECT path FROM uploaded_avatars WHERE user_id=? ORDER BY id",
                bind![u.uid],
            )?;
            for r in &mut rows {
                r["name"] = basename(r["path"].s()).into()
            }
            v["uploaded"] = J::Array(rows);
            Ok(())
        })
    }

    pub fn save_profile(&mut self) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let id = a["main_currency"].id()?;
        if self
            .read(|u| {
                u.val(
                    "SELECT 1 FROM currencies WHERE id=? AND user_id=?",
                    bind![id, u.uid],
                )
            })?
            .is_null()
        {
            return Err(invalid("Invalid currency."));
        }
        let lang = normalize_lang(a["language"].s().trim());
        let zone = a["user_timezone"].s().trim();
        if ZONES.binary_search(&zone).is_err() || lang.is_empty() {
            return Err(invalid("Invalid language or time zone."));
        }
        let mut fields =
            account_data(&a.clone().merge(json!({"username": self.user["username"]})))?
                .omit("username");
        fields["main_currency"] = id.into();
        let password = a["password"].s();
        let changing_email = fields["email"] != self.user["email"];
        if !password.is_empty() || changing_email {
            self.confirm_account(a["current_password"].s())?
        }
        if !password.is_empty() {
            if password != a["confirm_password"].s() {
                return Err(invalid(self.t("passwords_dont_match")));
            }
            fields["password"] = password_hash(password)?.into();
        }
        let mut media = MediaChanges::new(self.app);
        let files = self.file_list("profile_pic");
        if files.len() > 1 {
            return Err(invalid("Expected one avatar."));
        }
        let uploaded = files.first().is_some_and(|f| f.size > 0);
        let avatar = if uploaded {
            media.store_icon(&files[0].read(8 << 20)?, "avatars", 256)?
        } else {
            a["avatar"].s().trim().to_owned()
        };
        fields["avatar"] = json!(avatar);
        let account = self.write(|u| {
            if uploaded {
                u.insert(
                    "uploaded_avatars",
                    &json!({"path": avatar, "user_id": u.uid}),
                )?;
            } else if !(avatar.starts_with("images/avatars/") && self.app.assets.contains(&avatar))
                && (!avatar.starts_with(AVATAR_DIR)
                    || u.val(
                        "SELECT 1 FROM uploaded_avatars WHERE path=? AND user_id=?",
                        bind![avatar, u.uid],
                    )?
                    .is_null())
            {
                return Err(invalid("Unknown avatar."));
            }
            if changing_email {
                if !u
                    .val(
                        "SELECT 1 FROM user WHERE email=? COLLATE NOCASE AND id<>?",
                        bind![fields["email"], u.uid],
                    )?
                    .is_null()
                {
                    return Err(invalid(self.t("email_exists")));
                }
                u.exec(
                    "DELETE FROM email_verification WHERE user_id=?",
                    bind![u.uid],
                )?;
            }
            if !password.is_empty() || changing_email {
                u.exec("DELETE FROM password_resets WHERE user_id=?", bind![u.uid])?;
            }
            u.rebase_currency(id)?;
            if u.edit(
                "user",
                &fields,
                "id=? AND email=? AND session_version=?",
                bind![u.uid, self.user["email"], self.user["session_version"]],
            )? != 1
            {
                return Err(fault(409, "account_changed", "The account has changed."));
            }
            u.settings(&json!({"user_timezone": zone}))?;
            u.one("SELECT * FROM user WHERE id=?", bind![u.uid])
        })?;
        media.commit(self.app);
        if !password.is_empty() && !self.api {
            self.sign_in(&account, false)?
        } else {
            self.set_cookie("language", &lang, 365 * 86400, false)
        }
        self.success(json!({"message": self.t("user_details_saved"), "reload": true}))
    }

    pub fn delete_avatar(&self) -> Web {
        self.private_guard()?;
        let name = self.input["avatar"].s().trim();
        if name != basename(name) || name.is_empty() || name.starts_with('.') || name.contains('\0')
        {
            return Err(invalid("Invalid avatar."));
        }
        let file = format!("{AVATAR_DIR}{name}");
        self.write(|u| {
            if u.val(
                "SELECT 1 FROM uploaded_avatars WHERE path=? AND user_id=?",
                bind![file, u.uid],
            )?
            .is_null()
            {
                return Err(missing("avatar"));
            }
            if !u
                .val("SELECT 1 FROM user WHERE avatar=?", bind![file])?
                .is_null()
            {
                return Err(fault(
                    409,
                    "in_use",
                    "Choose another avatar before deleting this one.",
                ));
            }
            u.exec(
                "DELETE FROM uploaded_avatars WHERE user_id=? AND path=?",
                bind![u.uid, file],
            )
        })?;
        self.app.unlink_avatar(&file);
        self.success(json!({"message": self.t("success")}))
    }

    pub fn regenerate_key(&self) -> Web {
        self.private_guard()?;
        self.confirm_account(self.input["current_password"].s())?;
        if self.input["disable"].yes() {
            self.write(|u| {
                u.exec("UPDATE user SET api_key=NULL WHERE id=?", bind![u.uid])?;
                u.exec("DELETE FROM app_access WHERE user_id=?", bind![u.uid])
            })?;
            return self.success(json!({"message": self.t("success"), "apiKey": ""}));
        }
        let key = random(32);
        self.write(|u| {
            u.exec(
                "UPDATE user SET api_key=? WHERE id=?",
                bind![format!("v2:{}", sha(&key)), u.uid],
            )
        })?;
        self.success(json!({"apiKey": key, "message": self.t("user_details_saved")}))
    }

    pub fn delete_self(&mut self) -> Web {
        self.private_guard()?;
        if self.uid <= 1 || self.input["userId"].id()? != self.uid {
            return Err(fault(403, "forbidden", "Invalid account."));
        }
        self.confirm_account(self.input["current_password"].s())?;
        self.remove_account(self.uid, false)?;
        self.set_cookie("PHPSESSID", "", -1, true);
        self.set_cookie("wallos_login", "", -1, true);
        self.success(json!({"message": self.t("success")}))
    }

    pub fn remove_account(&self, uid: i64, only_trashed: bool) -> Result<()> {
        if uid <= 1 || uid != self.uid && self.uid != 1 {
            return Err(fault(403, "forbidden", "Invalid account."));
        }
        let mut media = MediaChanges::new(self.app);
        let avatars = self.write(|u| {
            let acct = u.must(
                "Account",
                "SELECT account_status FROM user WHERE id=?",
                bind![uid],
            )?;
            if only_trashed && acct["account_status"] != "trashed" {
                return Err(invalid("Move the account to trash first."));
            }
            media.remove = u.rows(
                "SELECT path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE \
                 user_id=?",
                bind![uid],
            )?;
            let rows = u.rows(
                "SELECT path FROM uploaded_avatars WHERE user_id=?",
                bind![uid],
            )?;
            u.erase_account(uid)?;
            Ok(rows)
        })?;
        media.commit(self.app);
        for file in avatars {
            self.app.unlink_avatar(file["path"].s())
        }
        Ok(())
    }

    pub fn revoke_app(&self) -> Web {
        self.private_guard()?;
        let id = self.input["id"].id()?;
        self.write(|u| {
            u.owned("app_access", id)?;
            u.exec(
                "DELETE FROM app_access WHERE id=? AND user_id=?",
                bind![id, u.uid],
            )
        })?;
        self.success(json!({"message": self.t("success")}))
    }
}

impl App {
    pub fn unlink_avatar(&self, file: &str) {
        if file.strip_prefix(AVATAR_DIR) != Some(basename(file)) {
            return;
        }
        if self
            .db
            .read(0, |u| {
                u.val(
                    "SELECT EXISTS(SELECT 1 FROM uploaded_avatars WHERE path=?1 UNION ALL SELECT 1 \
                     FROM user WHERE avatar=?1)",
                    bind![file],
                )
            })
            .is_ok_and(|v| v.i() == 0)
        {
            let _ = remove_in(&self.media_dir(), &file[LOGO_FOLDER.len()..]);
        }
    }
}

impl Unit<'_> {
    pub fn rebase_currency(&self, id: i64) -> Result<()> {
        let cur = self.one(
            "SELECT rate FROM currencies WHERE id=? AND user_id=?",
            bind![id, self.uid],
        )?;
        if cur.is_null() {
            return Err(invalid("Invalid currency."));
        }
        if self
            .val("SELECT main_currency FROM user WHERE id=?", bind![self.uid])?
            .i()
            == id
        {
            return Ok(());
        }
        let rate = cur["rate"].f();
        if !positive_rate(rate) {
            return Err(invalid("Set a conversion rate first."));
        }
        self.exec(
            "UPDATE currencies SET rate=CASE WHEN id=? THEN 1 ELSE cast(rate AS REAL)/? END \
             WHERE user_id=?",
            bind![id, rate, self.uid],
        )?;
        self.exec(
            "DELETE FROM last_exchange_update WHERE user_id=?",
            bind![self.uid],
        )?;
        Ok(())
    }

    pub fn erase_account(&self, uid: i64) -> Result<()> {
        if uid <= 1 {
            return Err(invalid("Cannot delete the administrator."));
        }
        self.exec(
            "DELETE FROM agent_rate_limits WHERE bucket IN (SELECT 'key:'||id FROM \
             agent_keys WHERE user_id=?)",
            bind![uid],
        )?;
        self.exec(
            "DELETE FROM agent_requests WHERE key_id IN (SELECT id FROM agent_keys WHERE \
             user_id=?)",
            bind![uid],
        )?;
        self.exec(
            "DELETE FROM invite_code_usages WHERE used_by_user_id=?",
            bind![uid],
        )?;
        for table in "agent_audit agent_keys login_tokens calendar_tokens web_sessions subscription_bulk_requests subscription_paid_actions subscription_payment_records subscription_price_rules subscription_uploaded_images subscriptions subscription_pages settings fixer custom_colors categories household payment_methods notification_settings last_exchange_update email_verification password_resets custom_css_style totp total_yearly_cost ai_recommendations ai_settings uploaded_avatars request_logs push_subscriptions".split_whitespace() {
            self.exec(&format!("DELETE FROM {table} WHERE user_id=?"), bind![uid])?;
        }
        for kind in NOTICE_KINDS {
            self.exec(
                &format!("DELETE FROM {kind}_notifications WHERE user_id=?"),
                bind![uid],
            )?;
        }
        self.exec("DELETE FROM user WHERE id=?", bind![uid])?;
        self.exec("DELETE FROM currencies WHERE user_id=?", bind![uid])?;
        Ok(())
    }
}
