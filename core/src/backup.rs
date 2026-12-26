//! SQLite online backup and immutable media snapshot. Hold the exclusive
//! lease only for the snapshot and links. Hash, compress, verify and publish
//! after requests have resumed. No partial ZIP is visible in the backup list.
use crate::*;
use sha2::{Digest, Sha256};
use std::io::{self, Read, Write};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};
pub const MAX_ARCHIVE_BYTES: u64 = 50 << 30;
pub const MAX_ARCHIVE_FILES: usize = 100000;
static BACKUP_PATTERN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9][a-zA-Z0-9._-]{0,180}\.zip$").unwrap());
static MANAGED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^wallos-backup-(manual|auto)-[0-9]{8}-[0-9]{6}-[a-f0-9]+\.zip$").unwrap()
});
#[derive(Default)]
pub struct BackupState {
    pub operation: Mutex<()>,
    pub progress: Mutex<HashMap<String, (i64, J)>>,
}

pub fn backup_busy() -> Fault {
    fault(409, "busy", "A backup operation is running.")
}

pub fn sync_path(path: &Path) -> Result<()> {
    fs::File::open(path)?.sync_all()?;
    Ok(())
}

pub fn valid_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 2048
        && !name.contains(['\\', '\0', '\r', '\n', ':'])
        && !name.starts_with(WORK_PREFIX)
        && !name.starts_with(".wallos-restore")
        && !name.split('/').any(|p| matches!(p, "" | "." | ".."))
}

pub fn temp_work(dir: &Path) -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new()
        .prefix(WORK_PREFIX)
        .tempdir_in(dir)?)
}

pub fn describe_backup(name: &str, meta: &fs::Metadata, loc: Tz) -> Result<J> {
    let mode = if name.starts_with("wallos-backup-auto-") {
        "auto"
    } else {
        "manual"
    };
    let time =
        Timestamp::try_from(meta.modified()?).map_err(|_| invalid("Invalid archive date."))?;
    Ok(json!({
        "name": name,
        "type": mode,
        "mode": mode,
        "size_bytes": meta.len(),
        "size_label": byte_size(meta.len()as i64),
        "created_at": i64::try_from(time.as_nanosecond()).unwrap_or_default(),
        "created_at_label": time.to_zoned_datetime(loc).strftime("%F %T").to_string(),
        "download_url": format!("endpoints/admin/downloadbackup.php?name={}",encoded(name))
    }))
}

impl App {
    pub fn backup_config(&self) -> Result<(Tz, i64, bool)> {
        let cfg = self.db.read(0, |u| {
            u.one(
                "SELECT backup_timezone,backup_retention_days,update_notification FROM admin \
                 LIMIT 1",
                vec![],
            )
        })?;
        let days = int_range(&cfg["backup_retention_days"].text(), 1, 365).unwrap_or(14);
        Ok((
            tz(&cfg["backup_timezone"].or_text(&env("TZ", "Asia/Shanghai"))),
            days,
            cfg["update_notification"].yes(),
        ))
    }

    pub fn backup_file(&self, name: &str) -> Result<fs::File> {
        if !BACKUP_PATTERN.is_match(name) {
            return Err(invalid("Invalid backup file."));
        }
        open_in(&self.backup_dir(), name).map_err(|_| missing("Backup"))
    }

    pub fn backups(&self, loc: Tz) -> Result<Vec<J>> {
        let mut items = vec![];
        let root = self.backup_dir();
        if !root.try_exists()? {
            return Ok(items);
        }
        for entry in fs::read_dir(root)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if BACKUP_PATTERN.is_match(&name)
                && let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                items.push(describe_backup(&name, &meta, loc.clone())?)
            }
        }
        items.sort_by_key(|r| std::cmp::Reverse(r["created_at"].i()));
        Ok(items)
    }

    pub fn expire_backups(&self, days: i64, automatic: bool) -> Result<usize> {
        if !(1..=365).contains(&days) {
            return Err(invalid("Invalid backup retention."));
        }
        let _lock = self.backup.operation.try_lock().ok_or_else(backup_busy)?;
        let cutoff = i64::try_from((Timestamp::now() - crate::days(days)).as_nanosecond())
            .unwrap_or_default();
        let mut n = 0;
        for r in self.backups(Tz::UTC)?.into_iter().skip(1) {
            let name = r["name"].s();
            if !MANAGED.is_match(name)
                || r["created_at"].i() >= cutoff
                || automatic && r["mode"] != "auto"
            {
                continue;
            }
            remove_in(&self.backup_dir(), name)?;
            n += 1
        }
        Ok(n)
    }

    pub fn create_backup(
        &self,
        access: &Access,
        auto: bool,
        loc: Tz,
        authorize: impl FnOnce() -> Result<()>,
        progress: impl Fn(i64),
    ) -> Result<J> {
        let _lock = self.backup.operation.try_lock().ok_or_else(backup_busy)?;
        let kind = if auto { "auto" } else { "manual" };
        let stamp = Timestamp::now().to_zoned_datetime(loc.clone());
        let name = format!(
            "wallos-backup-{kind}-{}-{}.zip",
            stamp.strftime("%Y%m%d-%H%M%S"),
            random(4)
        );
        let work = temp_work(&self.backup_dir())?;
        let media = temp_work(&self.media_dir())?;
        let db_file = work.path().join("wallos.db");
        progress(5);
        let paths = access.exclusively(|| {
            authorize()?;
            schema::snapshot(&self.db.writer.lock(), &db_file)?;
            mirror_media(&self.media_dir(), media.path())
        })?;
        progress(30);
        let archive = work.path().join(&name);
        let mut z = ZipWriter::new(fs::File::create_new(&archive)?);
        let mut files = json!({});
        let mut total = 0;
        files["wallos.db"] =
            write_entry(&mut z, "wallos.db", fs::File::open(&db_file)?, &mut total)?;
        progress(55);
        for rel in paths {
            let key = format!("logos/{rel}");
            let file = open_in(media.path(), &rel)?;
            let record = write_entry(&mut z, &key, file, &mut total)?;
            files[key] = record;
        }
        let count = files.fields().len();
        files = json!({
            "version": 1,
            "created_at": stamp.strftime("%FT%T%:z").to_string(),
            "file_count": count,
            "files": files
        });
        z.start_file("manifest.json", zip_options(false))
            .map_err(zip_error)?;
        serde_json::to_writer(&mut z, &files).map_err(|_| internal("Manifest write failed."))?;
        z.finish().map_err(zip_error)?.sync_all()?;
        progress(90);
        check_backup(fs::File::open(&archive)?, None)?;
        let dest = self.backup_dir().join(&name);
        fs::hard_link(archive, &dest)?;
        sync_path(&self.backup_dir())?;
        let info = describe_backup(&name, &dest.metadata()?, loc)?;
        progress(100);
        Ok(info)
    }
}

fn mirror_media(root: &Path, dest: &Path) -> Result<Vec<String>> {
    let mut files = vec![];
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for e in fs::read_dir(dir)? {
            let entry = e?;
            let path = entry.path();
            let ty = entry.file_type()?;
            let rel = path
                .strip_prefix(root)
                .ok()
                .and_then(Path::to_str)
                .ok_or_else(|| invalid("Invalid media path."))?;
            if ty.is_dir() && rel.starts_with(WORK_PREFIX) {
                continue;
            }
            if !valid_file_name(rel) {
                return Err(invalid("Invalid media path."));
            }
            let target = dest.join(rel);
            if ty.is_dir() {
                fs::create_dir(target)?;
                pending.push(path);
                continue;
            }
            if !ty.is_file() {
                return Err(invalid("Unexpected media type."));
            }
            if files.len() + 2 >= MAX_ARCHIVE_FILES {
                return Err(invalid("Too many files."));
            }
            if fs::hard_link(&path, &target).is_err() {
                let mut dst = fs::File::create_new(target)?;
                io::copy(&mut open_in(root, rel)?, &mut dst)?;
            }
            files.push(rel.to_owned())
        }
    }
    files.sort_unstable();
    Ok(files)
}

pub fn zip_options(large: bool) -> SimpleFileOptions {
    SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .large_file(large)
        .unix_permissions(0o600)
}

fn copy_entry(name: &str, mut src: impl Read, mut out: impl Write, length: u64) -> Result<J> {
    let mut digest = Sha256::new();
    let mut size = 0u64;
    let mut chunk = vec![0; 64 << 10];
    loop {
        let n = src.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > length {
            return Err(invalid("Invalid ZIP size."));
        }
        digest.update(&chunk[..n]);
        out.write_all(&chunk[..n])?;
    }
    if size != length {
        return Err(invalid("Invalid ZIP size."));
    }
    Ok(json!({"path": name, "size_bytes": size, "sha256": hex::encode(digest.finalize())}))
}

fn write_entry(
    zip: &mut ZipWriter<fs::File>,
    name: &str,
    file: fs::File,
    total: &mut u64,
) -> Result<J> {
    let size = file.metadata()?.len();
    if size > MAX_ARCHIVE_BYTES - *total {
        return Err(invalid("Backup too large."));
    }
    *total += size;
    zip.start_file(name, zip_options(size >= 0xf000_0000))
        .map_err(zip_error)?;
    copy_entry(name, file, zip, size)
}

pub fn safe_zip<R: Read + io::Seek>(file: R, max: usize) -> Result<ZipArchive<R>> {
    let mut archive = ZipArchive::new(file).map_err(zip_error)?;
    if archive.len() > max || archive.has_duplicate_names() {
        return Err(invalid("Invalid archive file count."));
    }
    archive.validate_header_consistency().map_err(zip_error)?;
    Ok(archive)
}

pub fn check_backup(file: fs::File, output: Option<(&Path, &Path)>) -> Result<(usize, bool)> {
    let mut archive = safe_zip(file, MAX_ARCHIVE_FILES)?;
    let mut seen = HashSet::new();
    let mut files = json!({});
    let mut total = 0u64;
    let mut manifest = None;
    for i in 0..archive.len() {
        let mut f = archive.by_index(i).map_err(zip_error)?;
        let raw = f.name().map_err(zip_error)?.into_owned();
        let name = raw.strip_suffix('/').unwrap_or(&raw);
        let length = f.size();
        if !valid_file_name(name)
            || !seen.insert(name.to_owned())
            || length > MAX_ARCHIVE_BYTES - total
            || f.is_symlink()
            || f.encrypted()
        {
            return Err(invalid("Invalid ZIP path or size."));
        }
        total += length;
        let media = name
            .strip_prefix("logos/")
            .filter(|rel| valid_file_name(rel));
        if f.is_dir() && (media.is_some() || name == "logos") && length == 0 {
            continue;
        }
        if !f.is_file()
            || f.unix_mode()
                .is_some_and(|m| !matches!(m & 0o170000, 0 | 0o100000))
        {
            return Err(invalid("Only regular files are supported."));
        }
        if name == "manifest.json" {
            manifest = Some(strict(read_limit(&mut f, 32 << 20)?)?);
            continue;
        }
        if name == "metadata.json" {
            copy_entry(name, &mut f, io::sink(), length)?;
            continue;
        }
        let path = if name == "wallos.db" {
            output.map(|(db, _)| db.join(name))
        } else if let Some(rel) = media {
            output.map(|(_, logos)| logos.join(rel))
        } else {
            return Err(invalid("Unexpected archive entry."));
        };
        files[name] = if let Some(path) = path {
            fs::create_dir_all(path.parent().unwrap())?;
            let mut dst = fs::File::create_new(path)?;
            let entry = copy_entry(name, &mut f, &mut dst, length)?;
            dst.sync_all()?;
            entry
        } else {
            copy_entry(name, &mut f, io::sink(), length)?
        };
    }
    if files["wallos.db"]["size_bytes"].i() < 512 {
        return Err(invalid("Missing database."));
    }
    let count = files.fields().len();
    if let Some(manifest) = &manifest {
        if manifest["version"] != 1
            || manifest["file_count"].i() != count as i64
            || manifest["files"].fields().len() != count
        {
            return Err(invalid("Backup file count mismatch."));
        }
        if manifest["files"] != files {
            return Err(invalid("Backup file checksum mismatch."));
        }
    }
    Ok((count, manifest.is_some()))
}
