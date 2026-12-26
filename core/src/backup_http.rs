use crate::*;
use std::sync::atomic::Ordering;
impl Page<'_> {
    pub fn authorize_backup(&self) -> Result<()> {
        self.require_admin()?;
        self.private_guard()?;
        self.read(|u| {
            if u.val(
                "SELECT screenshot_privacy_mode FROM settings WHERE user_id=1 ORDER BY rowid \
                 LIMIT 1",
                vec![],
            )?
            .yes()
            {
                return Err(fault(
                    403,
                    "screenshot_privacy_mode_blocked",
                    self.t("screenshot_privacy_mode_blocked"),
                ));
            }
            Ok(())
        })
    }

    fn download_backup(&self, name: &str) -> Web {
        let backup = self.app.backup_file(name)?;
        let out = serve_file(self.req, backup, "application/zip")?;
        Ok(with_header(
            out,
            "content-disposition",
            &disposition(true, name),
        ))
    }

    pub fn backup_endpoint(&mut self, action: &str) -> Web {
        self.authorize_backup()?;
        let app = self.app;
        let a = &self.input;
        let (loc, days, _) = app.backup_config()?;
        let name = a["name"].s();
        let mut op = a["operationId"].text();
        if op.len() > 96 {
            return Err(invalid("Invalid operation identifier."));
        }
        match action {
            "savebackupsettings" => {
                let days = int_range(&a["backup_retention_days"].text(), 1, 365)?;
                let name = a["backup_timezone"].s().trim();
                if Tz::get(name).is_err() {
                    return Err(invalid("Invalid timezone."));
                }
                self.write(|u| {
                    u.exec(
                        "UPDATE admin SET backup_retention_days=?,backup_timezone=?",
                        bind![days, name],
                    )
                })?;
                self.success(json!({"message": self.t("backup_settings_saved")}))
            }
            "cleanupbackups" => {
                let count = app.expire_backups(days, false)?;
                let key = if count == 0 {
                    "backup_cleanup_no_old_backups"
                } else {
                    "backup_cleanup_success"
                };
                self.success(json!({
                    "deletedCount": count,
                    "message": self.msg(key,&[days.into(),count.into()])
                }))
            }
            "backupstatus" => {
                let status = app
                    .backup
                    .progress
                    .lock()
                    .get(&op)
                    .filter(|(expiry, _)| *expiry > now())
                    .map(|(_, v)| v.clone())
                    .unwrap_or_else(|| {
                        json!({
                            "state": "running",
                            "progress": 0,
                            "message": self.t("backup")
                        })
                    });
                self.success(json!({"status": status}))
            }
            "backup" | "createbackup" => {
                if op.is_empty() {
                    op = random(12)
                }
                let progress = |n: i64| {
                    let (state, key, n) = if n < 0 {
                        ("failed", "backup_failed", 100)
                    } else if n >= 100 {
                        ("completed", "backup_created_successfully", 100)
                    } else {
                        ("running", "backup", n)
                    };
                    let mut map = app.backup.progress.lock();
                    map.retain(|_, (expiry, _)| *expiry > now());
                    map.insert(
                        op.clone(),
                        (
                            now() + 300,
                            json!({
                                "state": state,
                                "message": self.t(key),
                                "progress": n
                            }),
                        ),
                    );
                };
                let backup = app
                    .create_backup(
                        &self.access,
                        false,
                        loc,
                        || self.authorize_backup(),
                        progress,
                    )
                    .inspect_err(|_| progress(-1))?;
                if action == "createbackup" {
                    return self.success(json!({
                        "backup": backup,
                        "operationId": op,
                        "downloadUrl": backup["download_url"],
                        "message": self.t("backup_created_successfully")
                    }));
                }
                self.download_backup(backup["name"].s())
            }
            "downloadbackup" => self.download_backup(name),
            "verifybackup" => {
                let check = app.backup_file(name).and_then(|f| check_backup(f, None));
                let (tone, level, n, message) = match check {
                    Ok((n, true)) => (
                        "success",
                        "full",
                        n,
                        self.msg("backup_verification_full_success", &[n.into()]),
                    ),
                    Ok((n, false)) => (
                        "warning",
                        "basic",
                        n,
                        self.t("backup_verification_basic_success"),
                    ),
                    Err(_) => ("error", "failed", 0, self.t("backup_verification_failed")),
                };
                self.json(json!({
                    "success": level!="failed",
                    "message": message,
                    "verification": {
                        "level": level,
                        "filesChecked": n,
                        "expectedFiles": n,
                        "statusLabel": self.t(&format!("backup_verification_status_{level}")),
                        "statusTone": tone
                    }
                }))
            }
            "restorebackup" | "restore" => {
                let file = if action == "restore" {
                    let files = self.file_list("file");
                    if files.len() != 1 || extension(&files[0].name) != "zip" {
                        return Err(invalid("Expected one ZIP file."));
                    }
                    files[0].file.reopen()?
                } else {
                    app.backup_file(name)?
                };
                if let Err(e) = app.restore_backup(&self.access, file, || self.authorize_backup()) {
                    if app.db.unavailable.load(Ordering::Acquire) {
                        return Err(fault(
                            503,
                            "recovery_required",
                            "Restore paused for recovery.",
                        ));
                    }
                    if e.code == "busy" {
                        return Err(e);
                    }
                    return Err(invalid(self.t("backup_restore_verification_failed")));
                }
                self.set_cookie("PHPSESSID", "", -1, true);
                self.set_cookie("wallos_login", "", -1, true);
                self.success(json!({"message": self.t("backup_restored_successfully")}))
            }
            _ => Ok(not_found()),
        }
    }

    fn empty_install(&self) -> Result<()> {
        if !self.local_login() || self.uid != 0 {
            return Err(fault(403, "forbidden", "Local installation only."));
        }
        self.read(|u| {
            if !u.val("SELECT 1 FROM user LIMIT 1", vec![])?.is_null()
                || u.val("SELECT high_water_mark FROM account_counters", vec![])?
                    .i()
                    != 0
            {
                return Err(fault(403, "forbidden", "Installation is not empty."));
            }
            Ok(())
        })
    }

    pub fn bootstrap_restore(&mut self) -> Web {
        self.require_post()?;
        self.check_origin()?;
        self.empty_install()?;
        self.parse(1 << 30)?;
        let token = self.cookie("wallos_setup");
        if token.len() != 48 || !same(token, self.input["setup_token"].s()) {
            return Err(fault(403, "forbidden", "Invalid setup confirmation."));
        }
        let files = self.file_list("file");
        if files.len() != 1 {
            return Err(invalid("Expected a single backup."));
        }
        self.app
            .restore_backup(&self.access, files[0].file.reopen()?, || {
                self.empty_install()
            })?;
        self.set_cookie("wallos_setup", "", -1, true);
        self.success(json!({"message": self.t("success")}))
    }
}
