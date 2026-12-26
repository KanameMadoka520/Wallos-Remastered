//! Durable scheduling by account-local calendar day. A repeated hour or
//! a second server cannot claim the same event twice. Timers perform no
//! database or network work on async HTTP workers.
use crate::*;
const USER_JOBS: [&str; 7] = [
    "renew",
    "exchange",
    "cost-history",
    "reminders",
    "cancellations",
    "ai-weekly",
    "ai-monthly",
];
fn user_job_due(task: &str, at: &ZonedDateTime) -> bool {
    let hour = at.hour();
    let minute = at.minute();
    match task {
        "renew" => (1..3).contains(&hour),
        "exchange" => hour == 2,
        "reminders" => hour == 9,
        "cancellations" => hour == 8,
        "cost-history" => {
            at.weekday() == Weekday::Monday && (hour == 1 && minute >= 30 || hour == 2)
        }
        "ai-weekly" => at.weekday() == Weekday::Monday && hour == 3 && minute >= 30,
        "ai-monthly" => at.day() == 1 && hour == 4,
        _ => false,
    }
}

impl App {
    pub async fn schedule(self: Arc<Self>, mut stop: tokio::sync::watch::Receiver<bool>) {
        let mut every = tokio::time::interval(Duration::from_secs(60));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = stop.changed() => break,
                _ = every.tick() => {}
            }
            let app = self.clone();
            let task = tokio::task::spawn_blocking(move || {
                let access = Access::new(&app.db);
                if !app.db.healthy() {
                    return Err(internal("Database is unavailable."));
                }
                app.tick(&access, Timestamp::now())
            });
            match task.await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => eprintln!("scheduler: {}", e.code),
                Err(_) => eprintln!("scheduler: worker failed"),
            }
        }
    }

    fn scheduled(&self, key: &str, slot: &str, run: impl FnOnce() -> Result<()>) -> Result<()> {
        if self
            .db
            .read(0, |u| {
                u.val(
                    "SELECT 1 FROM job_runs WHERE job=? AND scheduled_for=?",
                    bind![key, slot],
                )
            })?
            .yes()
        {
            return Ok(());
        }
        let claimed = self.db.write(0, |u| {
            u.exec(
                "INSERT OR IGNORE INTO job_runs(job,scheduled_for,started_at,outcome) \
                 VALUES(?,?,unixepoch(),'running')",
                bind![key, slot],
            )
        })?;
        if claimed != 1 {
            return Ok(());
        }
        let status = match run() {
            Ok(()) => "ok",
            Err(e) => {
                eprintln!(
                    "scheduled task {} failed ({})",
                    key.split('/').next().unwrap_or_default(),
                    e.code
                );
                e.code
            }
        };
        self.db.write(0, |u| {
            u.exec(
                "UPDATE job_runs SET outcome=?,finished_at=unixepoch() WHERE job=? AND \
                 scheduled_for=?",
                bind![status, key, slot],
            )
        })?;
        Ok(())
    }

    fn job_accounts(&self) -> Result<Vec<J>> {
        self.db.read(0, |u| {
            u.rows(
                "SELECT a.id,a.email,a.language,a.main_currency,a.user_group,a.session_version,
                 (SELECT user_timezone FROM settings s WHERE s.user_id=a.id ORDER BY s.rowid \
                 LIMIT 1) AS zone,
                 (SELECT run_schedule FROM ai_settings ai WHERE ai.user_id=a.id AND \
                 ai.is_active=1 AND ai.enabled=1 LIMIT 1) AS ai,
                 EXISTS(SELECT 1 FROM fixer f WHERE f.user_id=a.id AND (f.provider IN (2,3) OR \
                 length(f.api_key)>0)) AS has_provider
                 FROM user a WHERE a.account_status='active' ORDER BY a.id",
                vec![],
            )
        })
    }

    fn job_page<'a>(
        &'a self,
        req: &'a Req,
        access: &'a Access,
        account: J,
        at: Timestamp,
    ) -> Page<'a> {
        let mut p = self.blank_page(req, access.nested(), "");
        p.uid = account["id"].i();
        p.api = true;
        p.now = at.to_zoned_datetime(tz(&account["zone"].or_text(&env("TZ", "Asia/Shanghai"))));
        p.lang = account["language"].or_text("en");
        p.user = account;
        p
    }

    fn tick(&self, access: &Access, at: Timestamp) -> Result<()> {
        let local = at.to_zoned_datetime(tz(&env("TZ", "Asia/Shanghai")));
        let day = local.date().to_string();
        if local.minute() % 2 == 0
            && self
                .db
                .read(0, |u| {
                    u.val(
                        "SELECT 1 FROM password_resets WHERE email_sent=0 UNION ALL SELECT 1 FROM \
                         email_verification WHERE email_sent=0 LIMIT 1",
                        vec![],
                    )
                })?
                .yes()
        {
            self.scheduled(
                "account-mail",
                &at.strftime("%Y-%m-%dT%H:%M").to_string(),
                || self.account_mail(),
            )?;
        }
        if local.hour() == 3 {
            self.scheduled("cleanup", &day, || self.cleanup())?;
            if local.minute() >= 20 {
                self.scheduled("expire", &day, || self.expire())?
            }
        }
        let (loc, _, notifications) = self.backup_config()?;
        let backup = at.to_zoned_datetime(loc);
        if backup.hour() == 3 && backup.minute() >= 40 {
            self.scheduled("backup", &backup.date().to_string(), || {
                self.maintenance_job(access, "backup")
            })?;
        }
        if notifications && local.hour() % 6 == 0 {
            self.scheduled(
                "updates",
                &local.strftime("%Y-%m-%dT%H").to_string(),
                || self.maintenance_job(access, "updates"),
            )?;
        }
        let req = Req::internal();
        for account in self.job_accounts()? {
            let p = self.job_page(&req, access, account, at);
            for task in USER_JOBS {
                if user_job_due(task, &p.now) && p.job_enabled(task) {
                    p.scheduled_job(task)?
                }
            }
        }
        Ok(())
    }

    fn maintenance_job(&self, access: &Access, name: &str) -> Result<()> {
        match name {
            "backup" => {
                let (loc, days, _) = self.backup_config()?;
                self.create_backup(access, true, loc, || Ok(()), |_| {})?;
                self.expire_backups(days, true)?;
            }
            "updates" => {
                static TAG: LazyLock<Regex> = LazyLock::new(|| {
                    Regex::new(r"^v[0-9]+\.[0-9]+\.[0-9]+(?:-remastered\.[0-9]+)?$").unwrap()
                });
                let data = Destinations::default().fetch("https://api.github.com/repos/KanameMadoka520/Wallos-Remastered/releases/latest", 1 << 20)?;
                let v = strict(data)?;
                let tag = v["tag_name"].s();
                if !TAG.is_match(tag) {
                    return Err(invalid("Invalid release tag."));
                }
                self.db.write(1, |u| {
                    u.exec("UPDATE admin SET latest_version=?", bind![tag])
                })?;
            }
            _ => return Err(invalid("Unknown maintenance task.")),
        }
        Ok(())
    }

    pub fn perform_job(&self, access: &Access, name: &str) -> Result<Option<J>> {
        let req = Req::internal();
        let at = Timestamp::now();
        match name {
            "ai-monthly" | "ai-weekly" => {
                let mut processed = 0;
                let mut failures = vec![];
                for account in self.job_accounts()? {
                    let p = self.job_page(&req, access, account, at);
                    if !p.job_enabled(name) {
                        continue;
                    }
                    processed += 1;
                    if let Err(e) = p.user_job(name) {
                        failures.push(json!({"user_id": p.uid, "code": e.code}))
                    }
                }
                return Ok(Some(json!({
                    "processed": processed,
                    "successes": processed-failures.len(),
                    "failures": failures
                })));
            }
            "account-mail" => self.account_mail()?,
            "cleanup" => self.cleanup()?,
            "expire" => self.expire()?,
            "tick" => self.tick(access, at)?,
            _ if USER_JOBS.contains(&name) => {
                for account in self.job_accounts()? {
                    let p = self.job_page(&req, access, account, at);
                    if !p.job_enabled(name) {
                        continue;
                    }
                    if matches!(name, "reminders" | "cancellations") {
                        p.scheduled_job(name)?
                    } else {
                        p.user_job(name)?
                    }
                }
            }
            _ => self.maintenance_job(access, name)?,
        }
        Ok(None)
    }
}

impl Page<'_> {
    fn job_enabled(&self, name: &str) -> bool {
        if let Some(schedule) = name.strip_prefix("ai-") {
            self.user["ai"] == schedule
        } else {
            name != "exchange" || self.user["has_provider"].yes()
        }
    }

    fn scheduled_job(&self, name: &str) -> Result<()> {
        self.app.scheduled(
            &format!("{name}/{}", self.uid),
            &self.today().to_string(),
            || self.user_job(name),
        )
    }

    fn user_job(&self, name: &str) -> Result<()> {
        match name {
            "renew" => self.write(|u| u.advance_due()),
            "exchange" => self.refresh_rates(false).map(|_| ()),
            "cost-history" => self.write(|u| u.save_cost()),
            "reminders" | "cancellations" => self.reminders(name == "cancellations"),
            "ai-weekly" | "ai-monthly" => self.generate_for(&name[3..]).map(|_| ()),
            _ => Err(invalid("Unknown task.")),
        }
    }

    pub fn maintenance_task(&self) -> Web {
        let name = match self.input["job"].s().trim() {
            "checkforupdates" => "updates",
            "sendnotifications" => "reminders",
            "sendcancellationnotifications" => "cancellations",
            "sendresetpasswordemails" | "sendverificationemails" => "account-mail",
            "updateexchange" => "exchange",
            "updatenextpayment" => "renew",
            "storetotalyearlycost" => "cost-history",
            "generaterecommendations" => "recommendations",
            _ => return Err(invalid("Unknown maintenance job.")),
        };
        self.read(|_| self.require_admin())?;
        if name == "recommendations" {
            let req = Req::internal();
            for account in self.app.job_accounts()? {
                let p = self
                    .app
                    .job_page(&req, &self.access, account, self.now.timestamp());
                for task in ["ai-weekly", "ai-monthly"] {
                    if p.job_enabled(task) && user_job_due(task, &p.now) {
                        p.scheduled_job(task)?
                    }
                }
            }
        } else {
            self.app.perform_job(&self.access, name)?;
        }
        if !self.api {
            return Ok(reply(200, TEXT, self.t("success")));
        }
        self.success(json!({"output": self.t("success"), "message": self.t("success")}))
    }
}

impl Unit<'_> {
    // An overdue renewal only advances the due date. It must not create a
    // payment, a second subscription or additional calendar occurrences.
    pub fn advance_due(&self) -> Result<()> {
        let today = self.today();
        let rows = self.rows(
            "SELECT id,start_date,next_payment,anchor_date,cycle,frequency FROM \
             subscriptions WHERE user_id=? AND next_payment<? AND auto_renew=1 AND inactive=0 \
             AND cycle<>5 AND lifecycle_status='active'",
            bind![self.uid, today.to_string()],
        )?;
        for r in rows {
            let s = Schedule::from(&r);
            if !s.valid {
                continue;
            }
            let n = s.distance(s.due, today).max(1);
            let Some(first) = s.checked_at(s.due, s.anchor, n) else {
                continue;
            };
            let due = if first < today {
                let Some(next) = s.checked_at(s.due, s.anchor, n + 1) else {
                    continue;
                };
                next
            } else {
                first
            };
            if due < today {
                continue;
            }
            let mut changes = json!({"next_payment": due.to_string()});
            if matches!(s.cycle, 3 | 4) && r["anchor_date"].is_null() && s.anchor.day() > 28 {
                changes["anchor_date"] = s.anchor.to_string().into()
            }
            self.save("subscriptions", r["id"].i(), &changes)?;
        }
        Ok(())
    }

    pub fn save_cost(&self) -> Result<()> {
        let day = self.today().to_string();
        if self
            .val(
                "SELECT 1 FROM total_yearly_cost WHERE user_id=? AND date=?",
                bind![self.uid, day],
            )?
            .yes()
        {
            return Ok(());
        }
        let mut cost = 0.;
        for r in self.rows(
            "SELECT s.price,s.cycle,s.frequency,c.rate FROM subscriptions s JOIN currencies \
             c ON c.id=s.currency_id AND s.user_id=c.user_id
             WHERE s.user_id=? AND s.inactive=0 AND s.lifecycle_status='active' AND \
             s.exclude_from_stats=0",
            bind![self.uid],
        )? {
            let mut price = r["price"].f();
            let rate = r["rate"].f();
            if positive_rate(rate) {
                price /= rate
            }
            cost += month_value(&r, price) * 12.
        }
        self.save(
            "total_yearly_cost",
            0,
            &json!({
                "cost": rounded(cost,2),
                "date": day,
                "currency": self.budget()?["main_currency"].text()
            }),
        )?;
        Ok(())
    }
}

impl App {
    fn cleanup(&self) -> Result<()> {
        self.db.write(0, |u| {
            u.conn.execute_batch(
                "DELETE FROM password_resets WHERE created_at<=datetime('now','-1 hour');
                 DELETE FROM login_tokens WHERE timestamp<datetime('now','-30 days');
                 DELETE FROM app_access WHERE expires_at<=unixepoch();
                 DELETE FROM web_sessions WHERE expires_at<=unixepoch();
                 DELETE FROM auth_challenges WHERE expires_at<=unixepoch();
                 DELETE FROM job_runs WHERE started_at<=unixepoch()-7776000;
                 DELETE FROM push_delivery_claims WHERE claimed_at<=unixepoch()-7776000;
                 DELETE FROM agent_rate_limits WHERE window_start<=unixepoch()-86400;
                 DELETE FROM login_attempts WHERE attempted_at<datetime('now','-7 days');
                 DELETE FROM request_logs WHERE created_at<=datetime('now','-30 days');
                 DELETE FROM rate_limit_usage WHERE created_at<=datetime('now','-2 days');
                 DELETE FROM maintenance_action_logs WHERE \
                 created_at<=datetime('now','-90 days');
                 DELETE FROM security_anomalies WHERE \
                 created_at<=datetime('now','-30 days');",
            )?;
            Ok(())
        })
    }

    fn expire(&self) -> Result<()> {
        let mut media = MediaChanges::new(self);
        let mut logos = HashSet::new();
        let mut avatars = vec![];
        self.db.write(0, |u| {
            let mut collect = |r: &J| {
                for k in ["logo", "logo_variant", "icon"] {
                    let name = r[k].s().trim().trim_start_matches(LOGO_FOLDER);
                    if !name.is_empty() {
                        logos.insert(name.to_owned());
                    }
                }
            };
            for sub in u.rows("SELECT * FROM subscriptions WHERE lifecycle_status='trashed' AND \
                               trim(scheduled_delete_at)<>'' AND \
                               datetime(scheduled_delete_at)<=datetime('now')", vec![])? {
                let owner = Unit {
                    uid: sub["user_id"].i(),
                    now:u.now.clone(), ..*u
                };
                media.remove.extend(owner.purge_sub(&sub)?);
                collect(&sub);
            }
            for user in u.rows("SELECT id FROM user WHERE id>1 AND account_status='trashed' AND \
                                trim(scheduled_delete_at)<>'' AND \
                                datetime(scheduled_delete_at)<=datetime('now')", vec![])? {
                let uid = user["id"].i();
                avatars.extend(u.rows(
                    "SELECT path FROM uploaded_avatars WHERE user_id=?",
                    bind![uid],
                )?);
                media.remove.extend(u.rows("SELECT path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE \
                                    user_id=?", bind![uid])?);
                for r in u.rows("SELECT logo,logo_variant,NULL AS icon FROM subscriptions WHERE user_id=?1 UNION \
                                 ALL SELECT NULL,NULL,icon FROM payment_methods WHERE user_id=?1", bind![uid])? {
                    collect(&r)
                }
                u.erase_account(uid)?;
            }
            Ok(())
        })?;
        media.commit(self);
        self.remove_unlinked_logos(logos);
        for r in avatars {
            self.unlink_avatar(r["path"].s())
        }
        Ok(())
    }

    pub fn account_mail(&self) -> Result<()> {
        let (cfg, d) = self
            .db
            .read(1, |u| Ok((self.instance(u)?, u.outbound()?)))?;
        let base = cfg["server_url"].s().trim().trim_end_matches('/');
        if !web_url(base) || !valid_smtp(&cfg, &d) {
            return Ok(());
        }
        for (table, route, extra) in [
            ("email_verification", "verifyemail", ""),
            (
                "password_resets",
                "passwordreset",
                " AND r.created_at>datetime('now','-1 hour')",
            ),
        ] {
            let records = self.db.read(1, |u| {
                u.rows(
                    &format!(
                        "SELECT r.id,r.email,r.token,a.language FROM {table} r JOIN user a ON \
                         a.id=r.user_id AND a.email=r.email
                         WHERE a.account_status='active' AND r.email_sent=0{extra} ORDER BY r.id \
                         LIMIT 50"
                    ),
                    vec![],
                )
            })?;
            for record in records {
                let email = record["email"].s();
                let token = record["token"].s();
                if token.is_empty() || token.starts_with("sha256:") {
                    continue;
                }
                let link = format!(
                    "{base}/{route}.php?email={}&token={}",
                    encoded(email),
                    encoded(token)
                );
                let subject = match (record["language"].s().starts_with("zh"), route) {
                    (true, "passwordreset") => "重置 Wallos 密码",
                    (true, _) => "验证 Wallos 邮箱",
                    (false, "passwordreset") => "Reset your Wallos password",
                    _ => "Verify your Wallos email",
                };
                if send_mail(
                    &d,
                    &cfg,
                    &[email.to_owned()],
                    subject,
                    &format!("{subject}\r\n\r\n{link}"),
                )
                .is_ok()
                {
                    self.db.write(1, |u| {
                        u.exec(
                            &format!(
                                "UPDATE {table} SET email_sent=1,token=? WHERE id=? AND token=?"
                            ),
                            bind![format!("sha256:{}", sha(token)), record["id"], token],
                        )
                    })?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    fn setup() -> Result<(tempfile::TempDir, App)> {
        let dir = tempfile::tempdir()?;
        let app = App::open(dir.path().into(), &dir.path().join("db/wallos.db"), false)?;
        fs::create_dir_all(app.media_dir())?;
        fs::create_dir_all(app.backup_dir())?;
        fixture::seed_accounts(&app.db)?;
        Ok((dir, app))
    }

    #[test]
    fn one_claim_across_multiple_connections() -> Result<()> {
        let (_dir, app) = setup()?;
        let other = App::open(app.root.clone(), &app.db.path, true)?;
        let count = AtomicUsize::new(0);
        let deliver = || {
            count.fetch_add(1, Ordering::SeqCst);
            Ok(())
        };
        std::thread::scope(|s| {
            for i in 0..16 {
                let server = if i % 2 == 0 { &app } else { &other };
                s.spawn(move || {
                    server
                        .scheduled("reminders/10", "2026-10-25", deliver)
                        .unwrap()
                });
            }
        });
        assert_eq!(count.load(Ordering::SeqCst), 1);
        app.scheduled("reminders/10", "2026-10-26", deliver)?;
        assert_eq!(count.into_inner(), 2);
        Ok(())
    }

    #[test]
    fn advancing_overdue_records_does_not_create_payments_or_subscriptions() -> Result<()> {
        let (_dir, app) = setup()?;
        app.db.write(1, |u| {
            let auto = u.save_sub(
                &J::Null,
                &agent_tests::sample().merge(json!({"auto_renew": true})),
            )?;
            let manual = u.save_sub(
                &J::Null,
                &agent_tests::sample().merge(json!({"auto_renew": false})),
            )?;
            for (day, due) in [
                ("2024-01-31", "2024-01-31"),
                ("2024-02-01", "2024-02-29"),
                ("2024-02-29", "2024-02-29"),
                ("2024-03-01", "2024-03-31"),
                ("2026-12-29", "2026-12-31"),
            ] {
                u.now = date(day)
                    .unwrap()
                    .at(1, 0, 0, 0)
                    .to_zoned_datetime(Tz::UTC)
                    .unwrap();
                u.advance_due()?;
                u.advance_due()?;
                assert_eq!(u.owned("subscriptions", auto)?["next_payment"], due)
            }
            assert_eq!(
                u.owned("subscriptions", manual)?["next_payment"],
                "2024-01-31"
            );
            assert_eq!(
                u.val("SELECT count(*) FROM subscriptions WHERE user_id=1", vec![])?,
                2
            );
            assert_eq!(
                u.val(
                    "SELECT count(*) FROM subscription_payment_records WHERE user_id=1",
                    vec![]
                )?,
                0
            );
            Ok(())
        })
    }

    #[test]
    fn local_schedule() {
        let at = "2026-06-01T01:30:00Z"
            .parse::<Timestamp>()
            .unwrap()
            .to_zoned_datetime(Tz::UTC);
        assert!(user_job_due("renew", &at) && user_job_due("cost-history", &at));
        assert!(
            !user_job_due("reminders", &at)
                && user_job_due("reminders", &at.in_tz("Asia/Shanghai").unwrap())
        );
    }

    #[test]
    fn replay_a_day_after_restart() -> Result<()> {
        let (_dir, app) = setup()?;
        app.db.write(1, |u| {
            u.exec("UPDATE settings SET user_timezone='UTC'", vec![])?;
            u.exec(
                "UPDATE admin SET backup_timezone='UTC',update_notification=0",
                vec![],
            )?;
            u.exec("DELETE FROM fixer", vec![])?;
            u.save_sub(
                &J::Null,
                &agent_tests::sample().merge(json!({"auto_renew": true})),
            )?;
            Ok(())
        })?;
        let utc = |h, m| {
            Tz::UTC
                .to_timestamp(jiff::civil::date(2026, 6, 1).at(h, m, 0, 0))
                .unwrap()
        };
        for h in [1, 2, 3, 4, 8, 9, 10] {
            for m in [0, 30, 40, 41] {
                app.tick(&Access::new(&app.db), utc(h, m))?
            }
        }
        let server = tz(&env("TZ", "Asia/Shanghai"));
        // Clean-up follows the host time zone, backups follow the configured one.
        if let Ok(at) = server
            .to_ambiguous_zoned_datetime(jiff::civil::date(2026, 6, 1).at(3, 30, 0, 0))
            .unambiguous()
        {
            app.tick(&Access::new(&app.db), at.timestamp())?
        }
        let restarted = App::open(app.root.clone(), &app.db.path, true)?;
        restarted.tick(&Access::new(&restarted.db), utc(3, 49))?;
        restarted.db.read(0, |u| {
            let mut seen = HashSet::new();
            for job in u.rows("SELECT job,outcome FROM job_runs", vec![])? {
                assert_eq!(job["outcome"], "ok", "{}", job["job"]);
                seen.insert(job["job"].text());
            }
            for key in [
                "renew/1",
                "renew/2",
                "reminders/1",
                "reminders/2",
                "cancellations/1",
                "cancellations/2",
                "cleanup",
                "expire",
                "cost-history/1",
                "cost-history/2",
                "backup",
            ] {
                assert!(seen.contains(key), "{key}")
            }
            assert_eq!(
                u.val("SELECT count(*) FROM subscription_payment_records", vec![])?,
                0
            );
            assert_eq!(u.val("SELECT count(*) FROM total_yearly_cost", vec![])?, 2);
            assert_eq!(
                u.val("SELECT next_payment FROM subscriptions", vec![])?,
                "2026-06-30"
            );
            Ok(())
        })?;
        assert_eq!(restarted.backups(Tz::UTC)?.len(), 1);
        Ok(())
    }
}
