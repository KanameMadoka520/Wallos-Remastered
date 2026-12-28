use crate::*;
use std::time::Instant;
pub const WORK_PREFIX: &str = ".wallos-native-";
pub const LOG_DAYS: [(&str, i64); 4] = [
    ("request_logs", 30),
    ("security_anomalies", 30),
    ("rate_limit_usage", 2),
    ("maintenance_action_logs", 90),
];
pub fn byte_size(n: i64) -> String {
    if n <= 0 { "0 B".into() } else { bytes_label(n) }
}

pub fn directory_usage(root: &Path) -> J {
    let (mut dirs, mut files, mut errors, mut size) = (0, 0, 0, 0i64);
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        match dir.symlink_metadata() {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => {
                errors += 1;
                continue;
            }
        }
        let Ok(entries) = fs::read_dir(dir) else {
            errors += 1;
            continue;
        };
        for item in entries {
            let Ok(entry) = item else {
                errors += 1;
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                errors += 1;
                continue;
            };
            if meta.is_dir() {
                if entry.file_name().to_string_lossy().starts_with(WORK_PREFIX) {
                    continue;
                }
                dirs += 1;
                pending.push(entry.path())
            } else if meta.is_file() {
                files += 1;
                size += meta.len() as i64
            }
        }
    }
    json!({
        "file_count": files,
        "directory_count": dirs,
        "scan_errors": errors,
        "size_bytes": size,
        "size_label": byte_size(size)
    })
}

impl Unit<'_> {
    pub fn sqlite_usage(&self) -> Result<J> {
        let pages = self.val("PRAGMA page_count", vec![])?.i();
        let size = self.val("PRAGMA page_size", vec![])?.i();
        let free = self.val("PRAGMA freelist_count", vec![])?.i();
        Ok(json!({
            "page_count": pages,
            "page_size": size,
            "freelist_count": free,
            "size_bytes": pages*size,
            "free_size_bytes": free*size,
            "size_label": byte_size(pages*size),
            "free_size_label": byte_size(free*size)
        }))
    }

    fn index_manifest(&self) -> Result<BTreeMap<(String, String), Vec<String>>> {
        let rows = self.rows(
            "SELECT m.tbl_name AS tbl,m.name AS idx,i.name AS col FROM sqlite_master m JOIN \
             pragma_index_info(m.name) i WHERE m.type='index' AND m.sql IS NOT NULL ORDER BY \
             m.name,i.seqno",
            vec![],
        )?;
        let mut set = BTreeMap::new();
        for r in rows {
            set.entry((r["tbl"].text(), r["idx"].text()))
                .or_insert_with(Vec::new)
                .push(r["col"].text())
        }
        Ok(set)
    }
}

impl Page<'_> {
    pub fn storage(&self) -> Result<J> {
        let directories = json!({
            "backups": directory_usage(&self.app.backup_dir()),
            "logos": directory_usage(&self.app.media_dir()),
            "subscription_media": directory_usage(&self.app.root.join(PRIVATE_MEDIA))
        });
        self.read(|u| {
            let mut logs = json!({});
            for (table, days) in LOG_DAYS {
                let mut r = u.one(&format!("SELECT (SELECT count(*) FROM {table}) AS rows,(SELECT min(created_at) FROM \
                                    {table}) AS oldest_at,(SELECT max(created_at) FROM {table}) AS latest_at,(SELECT \
                                    count(*) FROM {table} WHERE created_at>=datetime('now','-24 hours')) AS \
                                    last_24h_rows"), vec![])?;
                r["daily_average_rows"] = (r["rows"].i() / days).into();
                r["retention_days"] = days.into();
                r["risk"] = if r["last_24h_rows"].i() > 100_000 {
                    "watch"
                } else {
                    "ok"
                }
                .into();
                logs[table] = r;
            }
            Ok(json!({
                "generated_at": self.now.strftime("%F %T").to_string(),
                "directories": directories,
                "database": u.sqlite_usage()?,
                "logs": logs
            }))
        })
    }

    pub fn overview(&self, storage: &J) -> Result<J> {
        let metrics = self.read(|u| {
            u.one(
                "SELECT (SELECT count(*) FROM user WHERE account_status='active') AS users,
                 (SELECT count(*) FROM subscriptions WHERE lifecycle_status='active') AS \
                 entries,
                 (SELECT count(*) FROM subscription_payment_records) AS payments,
                 (SELECT count(*) FROM request_logs WHERE created_at>=datetime('now','-1 day') \
                 AND duration_ms>=1500) AS slow,
                 (SELECT count(*) FROM job_runs WHERE started_at>=unixepoch()-86400 AND \
                 outcome NOT IN ('ok','running')) AS failures",
                vec![],
            )
        })?;
        let mut cards = vec![];
        let mut status = "ok";
        let mut card = |key: &str, icon: &str, value: String, detail: String, warn: bool| {
            let tone = if warn {
                status = "watch";
                "watch"
            } else {
                "ok"
            };
            cards.push(json!({
                "tone": tone,
                "icon": format!("fa-solid fa-{icon}"),
                "label": self.t(key),
                "value": value,
                "detail": detail
            }))
        };
        card(
            "user_management",
            "user",
            metrics["users"].text(),
            self.t("active"),
            false,
        );
        card(
            "subscriptions",
            "calendar",
            metrics["entries"].text(),
            self.t("subscriptions"),
            false,
        );
        card(
            "payment_history",
            "wallet",
            metrics["payments"].text(),
            String::new(),
            false,
        );
        card(
            "database_file_size",
            "database",
            storage["database"]["size_label"].text(),
            "SQLite · WAL".into(),
            false,
        );
        card(
            "slow_request",
            "clock",
            metrics["slow"].text(),
            "24 h · 1,500 ms".into(),
            metrics["slow"].i() > 0,
        );
        card(
            "maintenance_tasks",
            "list",
            metrics["failures"].text(),
            format!("24 h · {}", self.t("failed")),
            metrics["failures"].i() > 0,
        );
        let b = self.app.backups(self.now.time_zone().clone())?;
        card(
            "recent_backups",
            "box-archive",
            b.len().to_string(),
            b.first()
                .map_or_else(|| "-".into(), |r| r["created_at_label"].text()),
            b.is_empty(),
        );
        card("version", "code", VERSION.into(), "Rust".into(), false);
        Ok(json!({
            "status": status,
            "status_label": self.tf(&format!("maintenance_recommendation_status_{status}"),status),
            "cards": cards
        }))
    }

    pub fn recommendations(&self, storage: &J) -> Result<J> {
        let db = &storage["database"];
        let mut list = vec![];
        let mut add = |key: &str, summary: String, action: &str, warn: bool| {
            list.push(json!({
                "title": self.t(key),
                "summary": summary,
                "severity": if warn{"watch"}else{"ok"},
                "action": action,
                "action_label": if action.is_empty() { String::new() } else { self.t(action) },
                "details": []
            }))
        };
        add(
            "recent_backups",
            self.t("backup_auto_schedule_info"),
            "",
            self.app.backups(self.now.time_zone().clone())?.is_empty(),
        );
        let free = db["freelist_count"].i();
        add(
            "sqlite_free_size",
            format!("{} / {}", db["free_size_label"].s(), db["size_label"].s()),
            "run_sqlite_maintenance",
            free > 1000 && free * 5 > db["page_count"].i(),
        );
        add(
            "subscription_media_storage_size",
            storage["directories"]["subscription_media"]["size_label"].text(),
            "scan_subscription_images",
            false,
        );
        Ok(json!({
            "recommendations": list,
            "generated_at": self.now.strftime("%F %T").to_string(),
            "slow_request_threshold_ms": 1500
        }))
    }

    pub fn action_history(&self) -> Result<(Vec<J>, J)> {
        self.read(|u| {
            let mut items = u.rows(
                "SELECT * FROM maintenance_action_logs ORDER BY id DESC LIMIT 20",
                vec![],
            )?;
            for r in &mut items {
                r["created_at_display"] =
                    local_stamp(&r["created_at"], self.now.time_zone().clone()).into();
                r["success"] = r["success"].yes().into()
            }
            let mut info = u.one(
                "SELECT count(*) AS recent_rows,coalesce(sum(success=1),0) AS \
                 recent_success_rows,coalesce(sum(success=0),0) AS \
                 recent_failed_rows,coalesce(sum(duration_ms>=1500),0) AS recent_slow_rows FROM \
                 maintenance_action_logs WHERE created_at>=datetime('now','-1 day')",
                vec![],
            )?;
            let slow = u.one(
                "SELECT action,created_at,duration_ms FROM maintenance_action_logs WHERE \
                 created_at>=datetime('now','-1 day') ORDER BY duration_ms DESC LIMIT 1",
                vec![],
            )?;
            info.extend_from(json!({
                "total_rows": u.val("SELECT count(*) FROM maintenance_action_logs",vec![])?,
                "slowest_action": slow["action"],
                "slowest_at": slow["created_at"],
                "slowest_duration_label": format!("{} ms",slow["duration_ms"].i()),
                "generated_at": self.now.strftime("%F %T").to_string(),
                "window_hours": 24,
                "slow_threshold_ms": 1500
            }));
            Ok((items, info))
        })
    }

    fn indexes(&self) -> Result<J> {
        let mut db = rusqlite::Connection::open_in_memory()?;
        schema::migrate(&mut db, true)?;
        let reference = Unit {
            conn: &db,
            uid: 0,
            now: self.now.clone(),
        }
        .index_manifest()?;
        let current = self.read(|u| u.index_manifest())?;
        let (mut missing, mut bad) = (vec![], vec![]);
        for (key, cols) in &reference {
            let actual = current.get(key);
            if actual == Some(cols) {
                continue;
            }
            let record = json!({
                "index": key.1,
                "table": key.0,
                "expected_columns": cols,
                "actual_columns": actual.cloned().unwrap_or_default()
            });
            if actual.is_none() {
                missing.push(record)
            } else {
                bad.push(record)
            }
        }
        Ok(json!({
            "success": bad.is_empty()&&missing.is_empty(),
            "checked_at": self.now.strftime("%F %T").to_string(),
            "total_indexes": reference.len(),
            "existing_indexes": reference.len()-missing.len(),
            "missing_indexes": missing.len(),
            "invalid_indexes": bad.len(),
            "invalid_samples": bad,
            "missing_samples": missing
        }))
    }

    fn run_maintenance(&self, action: &str) -> Result<J> {
        let start = Instant::now();
        match action {
            "get_storage_usage" => Ok(json!({"storage": self.storage()?})),
            "get_system_overview" => {
                Ok(json!({"system_overview": self.overview(&self.storage()?)?}))
            }
            "get_maintenance_recommendations" => Ok(json!({
                "recommendations": self.recommendations(&self.storage()?)?
            })),
            "get_maintenance_action_logs" => Ok(json!({})),
            "scan_subscription_images" => self.media_maintenance(action),
            "cleanup_subscription_image_orphans"
            | "reuse_oversized_subscription_image_variants" => self.access.exclusively(|| {
                self.authorize_backup()?;
                let mut result = self.media_maintenance(action)?;
                result["audit"] = self
                    .media_maintenance("scan_subscription_images")?
                    .take_key("audit");
                Ok(result)
            }),
            "check_sqlite_indexes" => Ok(json!({"index_health": self.indexes()?})),
            "run_sqlite_maintenance" => self.access.exclusively(|| {
                let before = self.read(|u| u.sqlite_usage())?;
                {
                    let db = self.app.db.writer.lock();
                    schema::integrity(&db)?;
                    db.execute_batch(
                        "PRAGMA wal_checkpoint(TRUNCATE);VACUUM;PRAGMA optimize;PRAGMA \
                         wal_checkpoint(TRUNCATE);",
                    )?;
                    schema::integrity(&db)?;
                }
                let after = self.read(|u| u.sqlite_usage())?;
                Ok(json!({
                    "result": {
                        "before": before,
                        "after": after,
                        "duration_ms": start.elapsed().as_millis(),
                        "success": true
                    }
                }))
            }),
            _ => Err(invalid("Invalid maintenance action.")),
        }
    }

    pub fn maintain(&self) -> Web {
        let action = self.input["action"].s().trim();
        let start = Instant::now();
        let result = self.run_maintenance(action);
        let action = if action.is_empty()
            || action.len() > 80
            || !action
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            "unknown"
        } else {
            action
        };
        let message = self.t(if result.is_ok() { "success" } else { "error" });
        self.write(|u| {
            u.insert(
                "maintenance_action_logs",
                &json!({
                    "action": action,
                    "success": i64::from(result.is_ok()),
                    "duration_ms": start.elapsed().as_millis(),
                    "admin_user_id": self.uid,
                    "summary": message,
                    "created_at": utc_stamp()
                }),
            )
        })?;
        let mut out = result?;
        let (logs, summary) = self.action_history()?;
        out["maintenance_action_logs"] = J::Array(logs);
        out["maintenance_action_summary"] = summary;
        out["message"] = message.into();
        self.success(out)
    }
}
