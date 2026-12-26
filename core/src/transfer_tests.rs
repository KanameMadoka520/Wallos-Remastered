//! Interchange and rollback tests use a fresh database. Any supplied
//! operator snapshot must be offline and is only ever read to make a copy.
use super::*;
use fixture::isolated;
fn compare(a: &J, b: &J) {
    for k in [
        "currencies",
        "categories",
        "household",
        "payment_methods",
        "subscriptions",
        "folders",
        "cost_history",
    ] {
        assert_eq!(
            a[k].items().len(),
            b[k].items().len(),
            "count changed in {k}"
        );
    }
    let hashes = |doc: &J| {
        let mut list = doc["images"]
            .fields()
            .values()
            .map(|v| sha(v.s()))
            .collect::<Vec<_>>();
        list.sort();
        list
    };
    assert!(hashes(a) == hashes(b), "Media bytes changed");
    for (first, second) in a["subscriptions"]
        .items()
        .iter()
        .zip(b["subscriptions"].items())
    {
        for k in [
            "name",
            "notes",
            "next_payment",
            "start_date",
            "price",
            "cycle",
            "frequency",
            "auto_renew",
            "notify",
            "inactive",
        ] {
            assert!(first[k] == second[k], "Changed subscription {k}")
        }
        for k in ["price_rules", "payments", "attachments"] {
            let old = first["remastered"][k].items();
            let new = second["remastered"][k].items();
            assert_eq!(old.len(), new.len(), "Count changed for {k}");
            for (x, y) in old.iter().zip(new) {
                let norm = |r: &J| r.omit("currency_id payment_method_id image");
                assert!(norm(x) == norm(y), "Changed {k}")
            }
        }
    }
}

#[test]
fn upstream_v1_and_rollback() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let app = App::open(dir.path().into(), &dir.path().join("db/wallos.db"), false)?;
    fs::create_dir_all(app.media_dir())?;
    fixture::seed_accounts(&app.db)?;
    let req = Req::internal();
    let p = isolated(&app, &req, 1)?;
    let fixture = strict(include_bytes!("../../tests/fixtures/upstream-v1.json"))?;
    let other = isolated(&app, &req, 2)?.account_document(true)?;
    p.replace_data(&fixture)?;
    let out = p.account_document(true)?;
    for k in [
        "currencies",
        "categories",
        "household",
        "payment_methods",
        "subscriptions",
        "folders",
    ] {
        assert_eq!(out[k].items().len(), fixture[k].items().len(), "{k}")
    }
    let find = |s: &str| {
        out["subscriptions"]
            .items()
            .iter()
            .find(|r| r["name"] == s)
            .unwrap()
    };
    let current = find("Netflix \"HD\"");
    assert_eq!(find("Old")["replacement_subscription_id"], current["id"]);
    assert_eq!(out["images"].fields().len(), 1);
    assert_eq!(current["anchor_date"], "2027-01-31");
    assert_eq!(current["notes"], "**bold** <x>");
    assert_eq!(current["url"], "https://example.com/?a=1&b=2");
    assert_eq!(current["category_ids"].items().len(), 1);
    assert_eq!(current["payer_ids"].items().len(), 1);
    p.replace_data(&out)?;
    let after = p.account_document(true)?;
    compare(&out, &after);
    let mut broken = out.clone();
    broken["subscriptions"][1]["currency_id"] = 9000000.into();
    assert!(p.replace_data(&broken).is_err());
    assert_eq!(p.account_document(true)?, after);
    assert_eq!(isolated(&app, &req, 2)?.account_document(true)?, other);
    assert_eq!(fs::read_dir(app.media_dir())?.count(), 1);
    if let Ok(path) = std::env::var("WALLOS_TEST_INTEROP_OUTPUT") {
        serde_json::to_writer(fs::File::create_new(path)?, &out).unwrap()
    }
    Ok(())
}

#[test]
fn offline_account_round_trip() -> Result<()> {
    let Some(from) = std::env::var_os("WALLOS_TEST_OFFLINE_BACKUP").map(PathBuf::from) else {
        return Ok(());
    };
    fn copy(from: &Path, to: &Path) -> Result<()> {
        fs::create_dir_all(to)?;
        for item in fs::read_dir(from)? {
            let item = item?;
            let dest = to.join(item.file_name());
            if item.file_type()?.is_dir() {
                copy(&item.path(), &dest)?
            } else if item.file_type()?.is_file() {
                fs::copy(item.path(), dest)?;
            }
        }
        Ok(())
    }
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("copy.db");
    let source = if from.join("before.db").exists() {
        "before.db"
    } else {
        "wallos.db"
    };
    fs::copy(from.join(source), &path)?;
    copy(&from.join("logos"), &dir.path().join(LOGO_FOLDER))?;
    let app = App::open(dir.path().into(), &path, true)?;
    let req = Req::internal();
    let accounts = app.db.read(0, |u| {
        u.rows(
            "SELECT id FROM user WHERE account_status='active' ORDER BY id",
            vec![],
        )
    })?;
    for row in accounts {
        let p = isolated(&app, &req, row["id"].i())?;
        let doc = p.account_document(true)?;
        let out = p.replace_data(&doc)?;
        schema::integrity(&app.db.writer.lock())?;
        eprintln!("Verified counts {}", compact(&out["added"]));
        compare(&doc, &p.account_document(true)?);
    }
    Ok(())
}
