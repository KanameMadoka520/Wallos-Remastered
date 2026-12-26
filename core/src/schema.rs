//! SQLite schema compatibility with Remastered 86, 87 and native revision 1.
use crate::*;
use rusqlite::{Connection, TransactionBehavior, backup::Backup};
use std::os::unix::fs::OpenOptionsExt;
const BASE: &str = include_str!("../schema/baseline.sql");
const NATIVE: &str = include_str!("../schema/native.sql");
const BRIDGE: &str = include_str!("../schema/from86.sql");
const LEGACY: &[(&str, &str)] = &[
    (
        "user",
        "id,username,email,password,main_currency,account_status,api_key,budget_period_anchor_date",
    ),
    (
        "settings",
        "user_id,user_timezone,subscription_value_visibility,subscription_display_columns,screenshot_privacy_mode",
    ),
    (
        "admin",
        "id,registrations_open,allow_standard_users_local_webhooks,backup_retention_days",
    ),
    (
        "subscriptions",
        "id,user_id,name,next_payment,cycle,frequency,auto_renew,detail_image_urls,lifecycle_status,manual_cycle_used_value_main",
    ),
    (
        "subscription_categories",
        "subscription_id,category_id,position",
    ),
    ("subscription_payers", "subscription_id,payer_id,position"),
    ("subscription_pages", "id,user_id,name,sort_order"),
    (
        "subscription_price_rules",
        "id,user_id,subscription_id,rule_type",
    ),
    (
        "subscription_uploaded_images",
        "id,user_id,subscription_id,path",
    ),
    (
        "subscription_payment_records",
        "id,user_id,subscription_id,due_date,paid_at,amount_main_snapshot",
    ),
    (
        "subscription_bulk_requests",
        "user_id,request_id,request_hash,result_json",
    ),
    ("agent_rate_limits", "bucket,window_start,count"),
    (
        "notification_settings",
        "user_id,days,period_summary_at_period_start",
    ),
    ("push_notifications", "user_id,enabled,show_details"),
    ("cycles", "id,days,name"),
    (
        "agent_keys",
        "id,user_id,token_hash,scopes,rate_limit,revoked_at,expires_at",
    ),
    ("agent_requests", "request_id,request_hash,result_json"),
    ("agent_audit", "user_id,key_id,tool,status"),
    ("login_tokens", "user_id,token,timestamp"),
    ("currencies", "id,user_id,code,rate"),
    ("categories", "id,user_id,name"),
    ("household", "id,user_id,name"),
    ("payment_methods", "id,user_id,name"),
    ("push_delivery_claims", "device_id,event_key,attempts"),
    ("push_subscriptions", "device_hash,user_id"),
    ("push_vapid", "public_key,private_key"),
    ("ai_settings", "id,user_id,api_key,model,run_schedule"),
    ("request_logs", "user_id,path,status_code"),
];
const EXTENSIONS: &[(&str, &str)] = &[
    (
        "user",
        "id,username,email,password,main_currency,account_status,api_key,budget_period_anchor_date,session_version,budget_period_second_day,use_custom_period",
    ),
    (
        "subscriptions",
        "id,user_id,name,next_payment,cycle,frequency,auto_renew,detail_image_urls,lifecycle_status,manual_cycle_used_value_main,anchor_date",
    ),
    ("subscription_pages", "id,user_id,name,sort_order,color"),
    (
        "ai_settings",
        "id,user_id,api_key,model,run_schedule,profile_name,is_active",
    ),
    ("calendar_tokens", "user_id,digest,created_at"),
    (
        "subscription_paid_actions",
        "payment_id,user_id,subscription_id,previous_state,after_hash",
    ),
    (
        "web_sessions",
        "digest,user_id,session_version,csrf,expires_at",
    ),
    ("auth_challenges", "digest,purpose,payload,expires_at"),
    ("job_runs", "job,scheduled_for,outcome"),
    (
        "instance_notifications",
        "telegram_bot_token,ntfy_server,gotify_server,pushover_token",
    ),
    ("federated_accounts", "source,user_id"),
    ("app_access", "user_id,digest,session_version,expires_at"),
    ("account_counters", "high_water_mark"),
    ("app_calendars", "user_id,owner,digest,salt"),
    ("app_paid_marks", "payment_id,after_hash"),
    ("google_search", "user_id,api_key"),
    ("exchange_usage", "user_id,used,total"),
];

pub fn regular(p: &Path) -> Result<fs::Metadata> {
    let m = p
        .symlink_metadata()
        .map_err(|_| internal("Required database unavailable."))?;
    if !m.is_file() || m.len() == 0 {
        return Err(internal("Expected a non-empty regular database."));
    }
    Ok(m)
}

pub fn integrity(db: &Connection) -> Result<()> {
    let status: String = db.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if status != "ok" || db.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(internal("SQLite integrity or foreign key check failed."));
    }
    Ok(())
}

pub fn revision(db: &Connection) -> Result<i64> {
    let count: i64 = db.query_row(
        "SELECT count(DISTINCT migration) FROM migrations WHERE migration GLOB \
         'migrations/[0-9][0-9][0-9][0-9][0-9][0-9].php'",
        [],
        |r| r.get(0),
    )?;
    if ![86, 87].contains(&count)
        || db
            .prepare(
                "WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?)
                 SELECT 1 FROM seq WHERE NOT EXISTS(SELECT 1 FROM migrations WHERE \
                 migration=printf('migrations/%06d.php',n))",
            )?
            .exists([count])?
    {
        return Err(internal("Unknown or incomplete Remastered schema."));
    }
    Ok(count)
}

fn has_native(db: &Connection) -> Result<bool> {
    Ok(db
        .prepare("SELECT 1 FROM sqlite_schema WHERE name='native_migrations' AND type='table'")?
        .exists([])?)
}

type Objects = BTreeMap<String, String>;
fn schema_code(db: &Connection) -> Result<Objects> {
    let mut st = db.prepare(
        "SELECT name,sql FROM sqlite_schema WHERE type IN ('trigger','view') OR sql LIKE \
         'CREATE VIRTUAL%'",
    )?;
    Ok(st
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get::<_, String>(1)?
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn triggers(db: &Connection, archive: bool) -> Result<()> {
    static EXPECTED: LazyLock<Result<Objects>> = LazyLock::new(|| {
        let db = Connection::open_in_memory()?;
        db.execute_batch(BASE)?;
        db.execute_batch(NATIVE)?;
        schema_code(&db)
    });
    let expected = EXPECTED.as_ref().map_err(Clone::clone)?;
    let got = schema_code(db)?;
    // Uploaded archives may predate a safeguard. They can never add executable
    // schema objects. Local databases must contain all the shipped safeguards.
    let (need, provided) = if archive {
        (&got, expected)
    } else {
        (expected, &got)
    };
    if need
        .iter()
        .any(|(key, value)| provided.get(key) != Some(value))
    {
        return Err(internal("Unrecognized SQL or missing database safeguard."));
    }
    Ok(())
}

pub fn structure(db: &Connection, native: bool) -> Result<()> {
    for &(name, cols) in LEGACY.iter().chain(EXTENSIONS.iter().filter(|_| native)) {
        db.prepare(&format!("SELECT {cols} FROM {name} LIMIT 0"))
            .map_err(|_| internal(format!("Incompatible schema in {name}.")))?;
    }
    for (id, cols) in [
        (
            "idx_subscriptions_user_inactive_next_payment",
            "user_id,inactive,next_payment",
        ),
        (
            "idx_subscriptions_user_notify_inactive",
            "user_id,notify,inactive",
        ),
    ] {
        let actual: Option<String> = db.query_row(
            "SELECT group_concat(name,',' ORDER BY seqno) FROM pragma_index_info(?1) WHERE \
             EXISTS(SELECT 1 FROM sqlite_schema WHERE name=?1 AND type='index' AND \
             tbl_name='subscriptions')",
            [id],
            |r| r.get(0),
        )?;
        if actual.as_deref() != Some(cols) {
            return Err(internal(format!("Invalid subscription index {id}.")));
        }
    }
    if !db.query_row(
        "SELECT (SELECT count(*) FROM admin)=1 AND (SELECT count(*) FROM cycles WHERE \
         id=5 AND days=0 AND name='One-time' COLLATE NOCASE)=1",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Err(internal("Incomplete instance configuration."));
    }
    if native {
        if db.query_row(
            "SELECT coalesce(max(revision),0) FROM native_migrations",
            [],
            |r| r.get::<_, i64>(0),
        )? != 1
        {
            return Err(internal("Unknown native revision."));
        }
        triggers(db, false)?;
    }
    Ok(())
}

pub fn migrate(db: &mut Connection, fresh: bool) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if fresh {
        tx.execute_batch(BASE)?
    }
    let rev = revision(&tx)?;
    structure(&tx, false)?;
    if rev == 86 {
        tx.execute_batch(BRIDGE)?
    }
    if !has_native(&tx)? {
        tx.execute_batch(NATIVE)?
    }
    structure(&tx, true)?;
    integrity(&tx)?;
    tx.commit()?;
    Ok(())
}

pub fn verify_file(path: &Path) -> Result<()> {
    regular(path)?;
    let c = connect(path, false)?;
    integrity(&c)?;
    let rev = revision(&c)?;
    let native = has_native(&c)?;
    structure(&c, native)?;
    println!("Verified schema {rev}, native {native}, integrity and foreign keys OK");
    Ok(())
}

pub fn copy_db(source: &Connection, dest: &mut Connection) -> Result<()> {
    use rusqlite::backup::StepResult;
    let b = Backup::new(source, dest)?;
    let start = std::time::Instant::now();
    loop {
        match b.step(1024)? {
            StepResult::Done => return Ok(()),
            StepResult::More => std::thread::yield_now(),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
        if start.elapsed() > Duration::from_secs(180) {
            return Err(fault(503, "busy", "Snapshot timed out."));
        }
    }
}

pub fn snapshot(source: &Connection, dest: &Path) -> Result<()> {
    fs::OpenOptions::new()
        .mode(0o600)
        .write(true)
        .create_new(true)
        .open(dest)?;
    let mut db = connect(dest, true)?;
    copy_db(source, &mut db)?;
    integrity(&db)?;
    drop(db);
    fs::File::open(dest)?.sync_all()?;
    Ok(())
}

pub fn preflight(path: &Path, backups: &Path, keep: bool) -> Result<()> {
    regular(path)?;
    if path
        .with_added_extension("native-restore.json")
        .try_exists()?
        || path
            .parent()
            .unwrap()
            .join(".wallos-restore-transaction")
            .try_exists()?
    {
        return Err(internal(
            "Finish restore recovery before running a rehearsal.",
        ));
    }
    fs::create_dir_all(backups)?;
    let work = tempfile::Builder::new()
        .prefix(".wallos-preflight-")
        .tempdir_in(backups)?;
    let before = work.path().join("before.db");
    let trial = work.path().join("trial.db");
    snapshot(&connect(path, false)?, &before)?;
    let src = connect(&before, false)?;
    let rev = revision(&src)?;
    structure(&src, has_native(&src)?)?;
    snapshot(&src, &trial)?;
    drop(src);
    if keep {
        let dest = backups.join(format!(
            "preflight-{}-{}.db",
            Timestamp::now().strftime("%Y%m%dT%H%M%SZ"),
            random(5)
        ));
        fs::hard_link(&before, &dest)?;
        fs::File::open(backups)?.sync_all()?;
        println!(
            "Private SQLite snapshot (database only): {}",
            dest.display()
        );
    }
    let db = Db::open(&trial, true)?;
    let mut conn = db.writer.lock();
    migrate(&mut conn, false)?;
    let mut uri = url::Url::from_file_path(std::path::absolute(before)?)
        .map_err(|_| invalid("Invalid snapshot path."))?;
    uri.set_query(Some("mode=ro"));
    conn.execute("ATTACH DATABASE ? AS prior", [uri.as_str()])?;
    let mut total = 0;
    let tables = conn
        .prepare(
            "SELECT name FROM prior.sqlite_schema WHERE type='table' AND name NOT GLOB \
             'sqlite_*' ORDER BY name",
        )?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for name in &tables {
        let t = ident(name)?;
        let mut diff = vec!["b._rowid_ IS NULL".to_string()];
        let mut cols = conn.prepare(&format!("PRAGMA prior.table_info({t})"))?;
        for col in cols.query_map([], |r| r.get::<_, String>(1))? {
            let key = col?;
            if key.eq_ignore_ascii_case("_rowid_") {
                return Err(internal("Unexpected column name."));
            }
            let k = ident(&key)?;
            diff.push(format!(
                "typeof(a.{k})<>typeof(b.{k}) OR a.{k} COLLATE BINARY IS NOT b.{k}"
            ));
        }
        let (n, m, changed): (i64, i64, bool) = conn.query_row(
            &format!(
                "SELECT (SELECT count(*) FROM prior.{t}),(SELECT count(*) FROM \
                 main.{t}),EXISTS(SELECT 1 FROM prior.{t} a LEFT JOIN main.{t} b ON \
                 a._rowid_=b._rowid_ WHERE {})",
                diff.join(" OR ")
            ),
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        if changed || n + i64::from(name == "migrations" && rev == 86) != m {
            return Err(internal(format!(
                "Migration changed existing data in {name}."
            )));
        }
        total += n;
    }
    println!(
        "Rehearsed schema {rev} -> 87, native 1 twice. Verified {} tables and {total} original rows. Integrity and foreign keys OK.",
        tables.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    // Construct the schema before the additive 86 -> 87 bridge. Keep this
    // independent of any private fixture or host backup directory.
    fn schema_86(path: &Path) -> Result<Connection> {
        let c = Connection::open(path)?;
        c.execute_batch(BASE)?;
        c.execute_batch(
            "DROP TRIGGER wallos_account_created;
             DROP TRIGGER wallos_account_deleted;
             DROP TRIGGER wallos_account_revoke;
             DROP TRIGGER wallos_payment_added;
             DROP TRIGGER wallos_payment_deleted;
             DROP TRIGGER wallos_payment_edited;
             DROP TRIGGER wallos_payment_rescheduled;
             DROP TABLE subscription_paid_actions;
             DROP TABLE calendar_tokens;
             DROP INDEX idx_ai_profiles_active;
             DROP INDEX idx_ai_profiles_user;
             DROP INDEX idx_login_tokens_lookup;
             DROP INDEX idx_settings_user;
             ALTER TABLE user DROP COLUMN session_version;
             ALTER TABLE subscription_pages DROP COLUMN color;
             ALTER TABLE ai_settings DROP COLUMN is_active;
             ALTER TABLE ai_settings DROP COLUMN profile_name;
             DELETE FROM migrations WHERE migration='migrations/000087.php';
             INSERT INTO user(id,username,email,password,main_currency)
                 SELECT 1,'migration','migration@example.invalid','unusable',min(id) FROM currencies;
             INSERT INTO subscription_pages(user_id,name) VALUES(1,'Page & 中文');
             INSERT INTO ai_settings(user_id,type,model) VALUES(1,'test','old'),(1,'test','recent');"
        )?;
        assert_eq!(revision(&c)?, 86);
        Ok(c)
    }

    #[test]
    fn preflight_preserves_legacy_source_and_works_twice() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("legacy #86.db");
        let backups = root.path().join("snapshots");
        drop(schema_86(&path)?);
        let original = fs::read(&path)?;
        preflight(&path, &backups, false)?;
        assert_eq!(fs::read_dir(&backups)?.count(), 0);
        preflight(&path, &backups, true)?;
        assert_eq!(fs::read(&path)?, original);
        let mut files = fs::read_dir(backups)?;
        let saved = files.next().expect("retained snapshot")?.path();
        assert!(files.next().is_none());
        let meta = fs::metadata(&saved)?;
        assert_eq!(meta.mode() & 0o777, 0o600);
        assert_ne!(meta.ino(), fs::metadata(&path)?.ino());
        let mut session = J::Null;
        for _ in 0..2 {
            let upgraded = Db::open(&path, true)?;
            upgraded.read(1, |u| {
                assert_eq!(revision(u.conn)?, 87);
                let current = u.val("SELECT session_version FROM user WHERE id=1", vec![])?;
                assert_eq!(current.s().len(), 32);
                if !session.is_null() {
                    assert_eq!(current, session)
                }
                session = current;
                assert_eq!(
                    u.val(
                        "SELECT name FROM subscription_pages WHERE user_id=1",
                        vec![]
                    )?,
                    "Page & 中文"
                );
                assert_eq!(
                    u.val("SELECT model FROM ai_settings WHERE is_active=1", vec![])?,
                    "recent"
                );
                Ok(())
            })?;
        }
        let copy = connect(&saved, false)?;
        assert_eq!(revision(&copy)?, 86);
        assert!(!has_native(&copy)?);
        integrity(&copy)
    }

    #[test]
    fn failed_legacy_bridge_rolls_back_earlier_ddl() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("legacy.db");
        let c = schema_86(&path)?;
        // Force a conflict on the second ALTER. The first addition must roll back.
        c.execute_batch("ALTER TABLE subscription_pages ADD COLUMN color TEXT")?;
        drop(c);
        assert!(Db::open(&path, true).is_err());
        let c = connect(&path, false)?;
        assert_eq!(revision(&c)?, 86);
        assert!(!has_native(&c)?);
        assert!(c.prepare("SELECT session_version FROM user").is_err());
        assert_eq!(
            c.query_row("SELECT count(*) FROM user", [], |row| row.get::<_, i64>(0))?,
            1
        );
        integrity(&c)
    }

    #[test]
    fn cold_start_cannot_replace_db() -> Result<()> {
        let root = tempfile::tempdir()?;
        let p = root.path().join("wallos.db");
        assert!(Db::open(&p, true).is_err());
        assert!(!p.exists());
        let d = Db::open(&p, false)?;
        assert!(d.probe());
        let r: Result<()> = d.write(0, |u| {
            u.exec("UPDATE admin SET registrations_open=1", vec![])?;
            Err(invalid("rollback"))
        });
        assert!(r.is_err());
        assert_eq!(
            d.read(0, |u| u.val("SELECT registrations_open FROM admin", vec![]))?,
            json!(0)
        );
        preflight(&p, &root.path().join("backups"), true)?;
        d.writer
            .lock()
            .execute("INSERT INTO native_migrations VALUES(2,0)", [])?;
        drop(d);
        assert!(Db::open(&p, false).is_err());
        Ok(())
    }
}
