//! The database and logos can be on different mounts. Retain the original
//! snapshot and fsynced journal until both volumes pass verification. The
//! journal format also accepts interrupted restores from the previous release.
use crate::*;
use rusqlite::Connection;
use std::io::Write;
use std::sync::atomic::Ordering;
#[derive(serde::Serialize, serde::Deserialize)]
struct Record {
    #[serde(rename = "ID")]
    id: String,
    #[serde(rename = "Before")]
    before: Vec<String>,
    #[serde(rename = "After")]
    after: Vec<String>,
}

fn names(root: &Path) -> Result<Vec<String>> {
    let mut files = vec![];
    for item in fs::read_dir(root)? {
        let entry = item?;
        let kind = entry.file_type()?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| invalid("Invalid media path."))?;
        if kind.is_dir() && name.starts_with(WORK_PREFIX) {
            continue;
        }
        if !valid_file_name(&name) || !(kind.is_file() || kind.is_dir()) {
            return Err(invalid("Unexpected media path."));
        }
        files.push(name)
    }
    files.sort_unstable();
    Ok(files)
}

fn sync_tree(path: &Path) -> Result<()> {
    let mut dirs = vec![path.to_path_buf()];
    let mut i = 0;
    while i < dirs.len() {
        for entry in fs::read_dir(&dirs[i])? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                dirs.push(entry.path())
            }
        }
        i += 1
    }
    for path in dirs.iter().rev() {
        sync_path(path)?
    }
    Ok(())
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(meta) if meta.is_dir() => Ok(fs::remove_dir_all(path)?),
        Ok(_) => Ok(fs::remove_file(path)?),
    }
}

fn staged_restore(path: &Path) -> Result<()> {
    schema::regular(path)?;
    let mut db = connect(path, true)?;
    schema::triggers(&db, true)?;
    schema::integrity(&db)?;
    schema::migrate(&mut db, false)?;
    db.execute_batch(
        "BEGIN IMMEDIATE;
  DELETE FROM web_sessions; DELETE FROM login_tokens; DELETE FROM auth_challenges;
  DELETE FROM password_resets; DELETE FROM email_verification;
  UPDATE user SET session_version=lower(hex(randomblob(16)));
  COMMIT;",
    )?;
    schema::integrity(&db)?;
    drop(db);
    sync_path(path)
}

fn restore_db(path: &Path, db: &mut Connection) -> Result<()> {
    schema::regular(path)?;
    let source = connect(path, false)?;
    schema::integrity(&source)?;
    schema::structure(&source, true)?;
    db.flush_prepared_statement_cache();
    schema::copy_db(&source, db)?;
    schema::integrity(db)?;
    schema::structure(db, true)?;
    db.execute_batch("PRAGMA wal_checkpoint(FULL);")?;
    Ok(())
}

pub fn journal(path: &Path) -> PathBuf {
    path.with_added_extension("native-restore.json")
}

fn save_journal(db: &Path, dir: &Path, media: &Path, record: &Record) -> Result<()> {
    sync_path(&dir.join("before.db"))?;
    sync_path(dir)?;
    sync_tree(media)?;
    sync_path(media.parent().unwrap())?;
    let temp = dir.join("journal");
    let mut file = fs::File::create_new(&temp)?;
    file.write_all(compact(record).as_bytes())?;
    file.sync_all()?;
    fs::hard_link(temp, journal(db))?;
    sync_path(dir.parent().unwrap())
}

fn clear_journal(db: &Path) -> Result<()> {
    fs::remove_file(journal(db))?;
    sync_path(db.parent().unwrap())
}

fn recover_at(db: &Path, logos: &Path, writer: &mut Connection) -> Result<()> {
    let record = journal(db);
    if !record.try_exists()? {
        return Ok(());
    }
    schema::regular(&record)?;
    let rec: Record = serde_json::from_slice(&read_limit(fs::File::open(record)?, 256 << 20)?)
        .map_err(|_| internal("Invalid recovery journal."))?;
    let valid = rec
        .id
        .strip_prefix(WORK_PREFIX)
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()));
    if !valid
        || rec
            .before
            .iter()
            .chain(&rec.after)
            .any(|s| !valid_file_name(s) || basename(s) != s)
    {
        return Err(internal("Invalid recovery path."));
    }
    let dir = db.parent().unwrap().join(&rec.id);
    let media = logos.join(&rec.id);
    let old = media.join("old");
    for path in [&dir, logos, &media, &old] {
        if !path.symlink_metadata()?.is_dir() {
            return Err(internal("Missing recovery files."));
        }
    }
    let snapshot = dir.join("before.db");
    schema::regular(&snapshot)?;
    let original: HashSet<_> = rec.before.iter().collect();
    for name in &rec.after {
        if !original.contains(name) {
            remove_if_exists(&logos.join(name))?
        }
    }
    for name in &rec.before {
        let saved = old.join(name);
        let live = logos.join(name);
        if !saved.try_exists()? {
            let meta = live.symlink_metadata()?;
            if !meta.is_dir() && !meta.is_file() {
                return Err(internal("Missing original media."));
            }
            continue;
        }
        remove_if_exists(&live)?;
        fs::rename(saved, live)?;
    }
    sync_path(logos)?;
    sync_path(&old)?;
    restore_db(&snapshot, writer)?;
    clear_journal(db)?;
    let _ = fs::remove_dir_all(dir);
    let _ = fs::remove_dir_all(media);
    Ok(())
}

pub fn startup_recovery(root: &Path, db: &Path) -> Result<()> {
    if journal(db).try_exists()? {
        let mut conn = connect(db, true)?;
        recover_at(db, &root.join(LOGO_FOLDER), &mut conn)?;
    }
    Ok(())
}

struct Work<'a> {
    app: &'a App,
    dir: PathBuf,
    media: PathBuf,
}

impl Drop for Work<'_> {
    fn drop(&mut self) {
        if journal(&self.app.db.path).try_exists().unwrap_or(true) {
            return;
        }
        let _ = fs::remove_dir_all(&self.media);
        let _ = fs::remove_dir_all(&self.dir);
    }
}

struct Rollback<'a>(&'a App);
impl Drop for Rollback<'_> {
    fn drop(&mut self) {
        let app = self.0;
        if journal(&app.db.path).try_exists().unwrap_or(true)
            && recover_at(&app.db.path, &app.media_dir(), &mut app.db.writer.lock()).is_err()
        {
            app.db.unavailable.store(true, Ordering::Release);
            eprintln!("wallos: restore requires recovery before serving further requests");
        }
    }
}

impl App {
    pub fn restore_backup(
        &self,
        access: &Access,
        file: fs::File,
        authorize: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let _lock = self.backup.operation.try_lock().ok_or_else(backup_busy)?;
        let id = format!(
            "{WORK_PREFIX}{}",
            u128::from_str_radix(&random(16), 16).expect("hex work id")
        );
        let dir = self.db.path.parent().unwrap().join(&id);
        let media = self.media_dir().join(&id);
        fs::create_dir(&dir)?;
        if let Err(e) = fs::create_dir(&media) {
            let _ = fs::remove_dir(&dir);
            return Err(e.into());
        }
        let work = Work {
            app: self,
            dir,
            media,
        };
        let target = work.media.join("new");
        fs::create_dir(&target)?;
        check_backup(file, Some((&work.dir, &target)))?;
        let db_file = work.dir.join("wallos.db");
        staged_restore(&db_file)?;
        let after = names(&target)?;
        access.exclusively(|| {
            authorize()?;
            let logos = self.media_dir();
            let old = work.media.join("old");
            let record = Record {
                id,
                before: names(&logos)?,
                after,
            };
            fs::create_dir(&old)?;
            schema::snapshot(&self.db.writer.lock(), &work.dir.join("before.db"))?;
            let _rollback = Rollback(self);
            save_journal(&self.db.path, &work.dir, &work.media, &record)?;
            for name in &record.before {
                fs::rename(logos.join(name), old.join(name))?
            }
            sync_path(&old)?;
            sync_path(&logos)?;
            for name in &record.after {
                fs::rename(target.join(name), logos.join(name))?
            }
            sync_path(&target)?;
            sync_path(&logos)?;
            restore_db(&db_file, &mut self.db.writer.lock())?;
            for reader in &self.db.readers {
                reader.lock().flush_prepared_statement_cache()
            }
            schema::integrity(&self.db.readers[0].lock())?;
            clear_journal(&self.db.path)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> Result<(tempfile::TempDir, App)> {
        let dir = tempfile::tempdir()?;
        let app = App::open(dir.path().into(), &dir.path().join("db/wallos.db"), false)?;
        fs::create_dir_all(app.media_dir())?;
        fs::create_dir_all(app.backup_dir())?;
        fixture::seed_accounts(&app.db)?;
        Ok((dir, app))
    }

    #[test]
    fn archive_round_trip() -> Result<()> {
        let (_dir, app) = setup()?;
        let guard = Access::new(&app.db);
        let path = app.media_dir().join("original.png");
        fs::write(&path, "original")?;
        let backup = app.create_backup(&guard, false, Tz::UTC, || Ok(()), |_| {})?;
        let file = || app.backup_file(backup["name"].s());
        assert_eq!(check_backup(file()?, None)?, (2, true));
        fs::remove_file(&path)?;
        fs::write(app.media_dir().join("unrelated.png"), "new")?;
        app.db.write(1, |u| {
            u.exec("UPDATE user SET username='changed' WHERE id=1", vec![])
        })?;
        app.restore_backup(&guard, file()?, || Ok(()))?;
        assert_eq!(fs::read(path)?, b"original");
        assert_eq!(names(&app.media_dir())?, ["original.png"]);
        app.db.read(1, |u| {
            assert_eq!(
                u.val("SELECT username FROM user WHERE id=1", vec![])?,
                "agent-ui-test"
            );
            assert_eq!(u.val("SELECT count(*) FROM web_sessions", vec![])?, 0);
            Ok(())
        })
    }

    #[test]
    fn interrupted_install_recovers_on_startup() -> Result<()> {
        let (root, app) = setup()?;
        let db = app.db.path.clone();
        let logos = app.media_dir();
        let id = ".wallos-native-189";
        let dir = db.parent().unwrap().join(id);
        let media = logos.join(id);
        fs::create_dir(&dir)?;
        fs::create_dir_all(media.join("old"))?;
        schema::snapshot(&app.db.writer.lock(), &dir.join("before.db"))?;
        let file = logos.join("a.png");
        fs::write(&file, b"old")?;
        save_journal(
            &db,
            &dir,
            &media,
            &Record {
                id: id.into(),
                before: vec!["a.png".into()],
                after: vec!["a.png".into(), "new.png".into()],
            },
        )?;
        fs::rename(&file, media.join("old/a.png"))?;
        fs::write(&file, b"partial")?;
        fs::write(logos.join("new.png"), b"new")?;
        app.db.write(1, |u| {
            u.exec("UPDATE user SET username='interrupted' WHERE id=1", vec![])
        })?;
        drop(app);
        let live = App::open(root.path().into(), &db, true)?;
        startup_recovery(root.path(), &db)?;
        assert_eq!(fs::read(file)?, b"old");
        assert_eq!(names(&logos)?, ["a.png"]);
        assert!(!journal(&db).exists());
        assert_eq!(
            live.db
                .read(1, |u| u.val("SELECT username FROM user WHERE id=1", vec![]))?,
            "agent-ui-test"
        );
        Ok(())
    }

    #[test]
    fn invalid_archive_leaves_live_data_untouched() -> Result<()> {
        use std::io::Seek;
        let (_root, app) = setup()?;
        let guard = Access::new(&app.db);
        for entry in [
            "logos/../file",
            "logos/.wallos-native-1/file",
            "manifest.json",
            "unexpected",
            "logos/a",
        ] {
            let mut z = zip::ZipWriter::new(tempfile::tempfile()?);
            for name in [entry, "wallos.db"] {
                z.start_file(name, zip_options(false)).map_err(zip_error)?;
                z.write_all(&[0; 2048])?;
            }
            let mut file = z.finish().map_err(zip_error)?;
            file.rewind()?;
            assert!(app.restore_backup(&guard, file, || Ok(())).is_err());
            assert!(app.db.probe());
            assert!(!journal(&app.db.path).exists());
        }
        Ok(())
    }

    #[test]
    fn offline_compatibility() -> Result<()> {
        let Some(file) = std::env::var_os("WALLOS_TEST_OFFLINE_ARCHIVE") else {
            return Ok(());
        };
        let (_root, app) = setup()?;
        let guard = Access::new(&app.db);
        app.restore_backup(&guard, fs::File::open(file)?, || Ok(()))?;
        assert!(app.db.probe());
        app.db.read(0, |u| {
            for table in [
                "user",
                "subscriptions",
                "subscription_payment_records",
                "subscription_uploaded_images",
            ] {
                println!(
                    "{table}: {}",
                    u.val(&format!("SELECT count(*) FROM {table}"), vec![])?.i()
                )
            }
            Ok(())
        })
    }
}
