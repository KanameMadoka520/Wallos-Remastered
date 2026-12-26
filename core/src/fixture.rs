//! Test-only database, isolated accounts and offline compatibility checks.
use crate::*;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
pub fn fresh() -> (tempfile::TempDir, Db) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("db/wallos.db"), false).unwrap();
    (dir, db)
}

pub fn seed_accounts(d: &Db) -> Result<(J, J)> {
    let secret = random(16);
    let hash = bcrypt::hash(&secret, 4).unwrap();
    let mut sessions = json!({});
    let agent = d.write(1, |u| {
        assert_eq!(u.val("SELECT count(*) FROM user", vec![])?.i(), 0);
        u.exec("INSERT INTO currencies(id,name,symbol,code,rate,user_id) \
                VALUES(100,'Euro','€','EUR','1',1),(101,'US Dollar','$','USD','1.1',1),(102,'Yuan','¥','CNY','8',1),(200,'Foreign pound','£','GBP','1',2)", vec![])?;
        u.exec("INSERT INTO user(id,username,email,password,main_currency,firstname,avatar) \
                VALUES(1,'agent-ui-test','fixture@example.invalid',?,100,'Fixture','images/avatars/0.svg'),(2,'upstream-test-2','other@example.invalid',?,200,'Other','images/avatars/1.svg')", bind![hash, hash])?;
        u.exec("UPDATE settings SET dark_theme=2 WHERE user_id=1", vec![])?;
        for (id, sid, prefix) in [
            (1, "wallos-upstream-owner", "Fixture "),
            (2, "wallos-upstream-other", "Foreign "),
        ] {
            if u.val("SELECT 1 FROM settings WHERE user_id=? LIMIT 1", bind![id])?
                .is_null()
            {
                u.exec("INSERT INTO settings (user_id,dark_theme) VALUES(?,2)", bind![id])?;
            }
            u.exec("INSERT INTO categories(id,name,user_id) VALUES(?,?,?)", bind![id * 100, format!("{prefix}category"), id])?;
            u.exec("INSERT INTO household(id,name,user_id) VALUES(?,?,?)", bind![id * 100, format!("{prefix}member"), id])?;
            u.exec("INSERT INTO payment_methods(id,name,icon,user_id) \
                    VALUES(?,?,'images/uploads/icons/banktransfer.png',?)", bind![id * 100, format!("{prefix}cash"), id])?;
            let csrf = random(32);
            sessions[id.to_string()] = json!({"id": sid, "csrf": csrf});
            for token in [sid, "wallos-agent-ui-fixture"] {
                if token != sid && id > 1 {
                    continue;
                }
                u.exec("INSERT INTO web_sessions SELECT ?,id,session_version,?,?,? FROM user WHERE \
                        id=?", bind![sha(token), csrf, now() + 86400, now(), id])?;
            }
        }
        let key = u.create_key("protocol-test", &SCOPES, 1)?;
        u.exec("UPDATE agent_keys SET rate_limit=5000", vec![])?;
        Ok(key)
    })?;
    Ok((
        json!({"username": "agent-ui-test", "password": secret, "sessions": sessions}),
        agent,
    ))
}

#[test]
fn create_fixture() -> Result<()> {
    let Some(dir) = std::env::var_os("WALLOS_TEST_NEW_DIR") else {
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    assert!(dir.is_absolute());
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let path = dir.join("db");
    let db = Db::open(&path.join("wallos.db"), false)?;
    let (creds, key) = seed_accounts(&db)?;
    let other = db.write(2, |u| u.create_key("isolation-test", &SCOPES, 1))?;
    for (name, data) in [
        ("test-key.json", key),
        ("test-other-key.json", other),
        ("upstream-fixture.json", creds),
    ] {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(path.join(name))?
            .write_all(compact(&data).as_bytes())?;
    }
    Ok(())
}

#[test]
fn issue_and_revoke() -> Result<()> {
    let (_dir, d) = fresh();
    let (_, k) = seed_accounts(&d)?;
    let token = format!("Bearer {}", k["token"].s());
    let agent = d.authenticate_agent(&token, "127.0.0.1")?;
    assert_eq!(agent.available().len(), CATALOG.len());
    assert!(d.write(2, |u| u.revoke_key(agent.id)).is_err());
    d.write(1, |u| u.revoke_key(agent.id))?;
    assert!(d.authenticate_agent(&token, "127.0.0.1").is_err());
    Ok(())
}

#[test]
fn legacy_versions() -> Result<()> {
    let Some(file) = std::env::var_os("WALLOS_TEST_MANIFEST") else {
        return Ok(());
    };
    let hashes = strict(fs::read(file)?)?;
    let path = PathBuf::from(std::env::var_os("WALLOS_TEST_COPY").unwrap());
    let mut db = connect(&path, false)?;
    let tx = db.transaction()?;
    let mut u = Unit {
        conn: &tx,
        uid: 0,
        now: Timestamp::now().to_zoned_datetime(Tz::UTC),
    };
    let mut wrong = BTreeMap::<String, usize>::new();
    let mut count = 0;
    for user in u.rows("SELECT id FROM user ORDER BY id", vec![])? {
        u.uid = user["id"].i();
        for s in u.states(u.rows("SELECT * FROM subscriptions WHERE user_id=?", bind![u.uid])?)? {
            let sub = &s["subscription"];
            let h = &hashes[sub["id"].text()];
            count += 1;
            if h["state"] != version(&s) {
                *wrong.entry("state".into()).or_default() += 1;
                for (k, v) in sub.fields() {
                    if h[k] != version(v) {
                        *wrong.entry(k.clone()).or_default() += 1;
                    }
                }
                for k in ["price_rules", "payments"] {
                    if h[k] != version(&s[k]) {
                        *wrong.entry(k.into()).or_default() += 1;
                    }
                }
            }
            for payment in s["payments"].items() {
                count += 1;
                if h[format!("payment{}", payment["id"].text())]
                    != version(&present_payment(payment.clone()))
                {
                    *wrong.entry("payment".into()).or_default() += 1
                }
            }
        }
    }
    assert!(count > 0 && wrong.is_empty(), "mismatches {wrong:?}");
    println!("{count} matching versions");
    Ok(())
}

pub fn isolated<'a>(app: &'a App, req: &'a Req, uid: i64) -> Result<Page<'a>> {
    let mut p = app.blank_page(req, Access::new(&app.db), "");
    p.uid = uid;
    p.api = true;
    app.db.read(uid, |u| {
        p.user = u.one("SELECT * FROM user WHERE id=?", bind![uid])?;
        p.admin = app.instance(u)?;
        p.settings = u.owned_setting("settings")?;
        p.lang = p.user["language"].or_text("en");
        Ok(())
    })?;
    Ok(p)
}

pub fn service() -> Result<(tempfile::TempDir, App, J)> {
    let dir = tempfile::tempdir()?;
    let app = App::open(dir.path().into(), &dir.path().join("db/wallos.db"), false)?;
    fs::create_dir_all(app.media_dir())?;
    let (_, key) = seed_accounts(&app.db)?;
    Ok((dir, app, key))
}
