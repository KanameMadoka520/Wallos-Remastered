//! Short, scoped SQLite transactions. Use a single IMMEDIATE writer and a
//! bounded set of read-only connections. No DB mutex is held across .await.
use crate::*;
use rusqlite::{
    Connection, OpenFlags, TransactionBehavior, params_from_iter,
    types::{Value as Param, ValueRef},
};
use std::os::unix::fs::MetadataExt;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub struct Db {
    pub path: PathBuf,
    inode: (u64, u64),
    pub writer: Mutex<Connection>,
    pub readers: Vec<Mutex<Connection>>,
    next: AtomicUsize,
    pub gate: RwLock<()>,
    pub unavailable: AtomicBool,
}

pub type Params = Vec<Param>;
pub fn param(v: &J) -> Param {
    match v {
        J::Null => Param::Null,
        J::Bool(b) => Param::Integer(*b as i64),
        J::Number(n) => n
            .as_i64()
            .map(Param::Integer)
            .unwrap_or_else(|| Param::Real(v.f())),
        _ => Param::Text(v.text()),
    }
}
macro_rules! bind {
    ($($arg:expr),* $(,)?) => {
        vec![$(crate::db::param(&serde_json::json!($arg))),*]
    };
}

pub fn ident(key: &str) -> Result<String> {
    if key.is_empty()
        || key.as_bytes()[0].is_ascii_digit()
        || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return Err(internal("Unexpected database identifier."));
    }
    Ok(format!("\"{key}\""))
}

pub fn marks(n: usize) -> String {
    std::iter::repeat_n("?", n).collect::<Vec<_>>().join(",")
}

pub fn connect(path: &Path, write: bool) -> Result<Connection> {
    let flags = if write {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    } else {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    };
    let c = Connection::open_with_flags(
        path,
        flags
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_URI,
    )?;
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA synchronous=NORMAL; \
         PRAGMA temp_store=MEMORY; PRAGMA cache_size=-4096;",
    )?;
    if !write {
        c.execute_batch("PRAGMA query_only=ON;")?
    }
    c.set_prepared_statement_cache_capacity(128);
    Ok(c)
}

impl Db {
    pub fn open(path: &Path, require_existing: bool) -> Result<Self> {
        let dir = path.parent().ok_or_else(|| invalid("Missing directory."))?;
        if !require_existing {
            fs::create_dir_all(dir)?
        }
        if journal(path).try_exists()? || dir.join(".wallos-restore-transaction").try_exists()? {
            return Err(internal("An unfinished restore requires recovery."));
        }
        if !path.try_exists()? && !require_existing {
            let f = tempfile::Builder::new()
                .prefix(".new-wallos-")
                .tempfile_in(dir)?;
            let mut c = connect(f.path(), true)?;
            schema::migrate(&mut c, true)?;
            drop(c);
            f.as_file().sync_all()?;
            fs::hard_link(f.path(), path)?;
            fs::File::open(dir)?.sync_all()?;
        }
        let meta = schema::regular(path)?;
        let mut c = connect(path, true)?;
        schema::integrity(&c)?;
        schema::migrate(&mut c, false)?;
        let mode: String = c.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        if mode != "wal" {
            return Err(internal("Cannot establish SQLite WAL mode."));
        }
        let readers = (0..6)
            .map(|_| connect(path, false).map(Mutex::new))
            .collect::<Result<_>>()?;
        Ok(Self {
            path: path.to_path_buf(),
            writer: Mutex::new(c),
            readers,
            next: AtomicUsize::new(0),
            gate: RwLock::new(()),
            unavailable: AtomicBool::new(false),
            inode: (meta.dev(), meta.ino()),
        })
    }

    pub fn healthy(&self) -> bool {
        !self.unavailable.load(Ordering::Acquire)
            && self
                .path
                .symlink_metadata()
                .is_ok_and(|f| f.is_file() && (f.dev(), f.ino()) == self.inode && f.len() > 0)
    }

    pub fn probe(&self) -> bool {
        self.healthy()
            && self
                .read(0, |u| Ok(u.val("SELECT coalesce(MAX(revision),0)=1 AND EXISTS(SELECT 1 FROM cycles WHERE id=5 \
                                    AND days=0 AND name='One-time' COLLATE NOCASE) AND EXISTS(SELECT 1 FROM \
                                    migrations WHERE migration='migrations/000087.php') AND (SELECT count(*) FROM \
                                    sqlite_schema WHERE name IN \
                                    ('admin','settings','subscriptions','user','web_sessions','agent_keys'))=6 FROM \
                                    native_migrations", vec![])?.yes()))
                .unwrap_or(false)
    }

    pub fn read<T>(&self, uid: i64, f: impl FnOnce(&mut Unit) -> Result<T>) -> Result<T> {
        self.transact(uid, false, f)
    }

    pub fn write<T>(&self, uid: i64, f: impl FnOnce(&mut Unit) -> Result<T>) -> Result<T> {
        self.transact(uid, true, f)
    }

    pub fn transact<T>(
        &self,
        uid: i64,
        write: bool,
        f: impl FnOnce(&mut Unit) -> Result<T>,
    ) -> Result<T> {
        if self.unavailable.load(Ordering::Acquire) {
            return Err(fault(503, "unavailable", "Maintenance in progress."));
        }
        let (mut con, mode) = if write {
            (self.writer.lock(), TransactionBehavior::Immediate)
        } else {
            let n = self.next.fetch_add(1, Ordering::Relaxed) % self.readers.len();
            let spare = (0..self.readers.len())
                .find_map(|i| self.readers[(i + n) % self.readers.len()].try_lock());
            (
                spare.unwrap_or_else(|| self.readers[n].lock()),
                TransactionBehavior::Deferred,
            )
        };
        let tx = con.transaction_with_behavior(mode)?;
        let out = f(&mut Unit {
            conn: &tx,
            uid,
            now: Timestamp::now().to_zoned_datetime(Tz::UTC),
        })?;
        tx.commit()?;
        Ok(out)
    }
}

pub struct Unit<'a> {
    pub conn: &'a Connection,
    pub uid: i64,
    pub now: ZonedDateTime,
}

fn value(v: ValueRef) -> J {
    match v {
        ValueRef::Null => J::Null,
        ValueRef::Integer(i) => i.into(),
        ValueRef::Real(x) => x.into(),
        ValueRef::Text(s) | ValueRef::Blob(s) => String::from_utf8_lossy(s).into_owned().into(),
    }
}

impl Unit<'_> {
    pub fn localize(&mut self) -> Result<()> {
        let t = self.val(
            "SELECT user_timezone FROM settings WHERE user_id=? ORDER BY rowid LIMIT 1",
            bind![self.uid],
        )?;
        self.now = self.now.with_time_zone(tz(t.s()));
        Ok(())
    }

    pub fn today(&self) -> Date {
        self.now.date()
    }

    pub fn val(&self, sql: &str, args: Params) -> Result<J> {
        let mut st = self.conn.prepare_cached(sql)?;
        let mut rows = st.query(params_from_iter(args))?;
        Ok(match rows.next()? {
            Some(row) => value(row.get_ref(0)?),
            None => J::Null,
        })
    }

    fn scan_rows(
        &self,
        sql: &str,
        args: Params,
        one: bool,
        mut visit: impl FnMut(J) -> Result<()>,
    ) -> Result<()> {
        let mut st = self.conn.prepare_cached(sql)?;
        let keys: Vec<String> = st.column_names().map(String::from).collect();
        let mut it = st.query(params_from_iter(args))?;
        while let Some(row) = it.next()? {
            let mut data = serde_json::Map::new();
            for (i, k) in keys.iter().enumerate() {
                data.insert(k.clone(), value(row.get_ref(i)?));
            }
            visit(J::Object(data))?;
            if one {
                break;
            }
        }
        Ok(())
    }

    fn query(&self, sql: &str, args: Params, one: bool) -> Result<Vec<J>> {
        let mut out = Vec::new();
        self.scan_rows(sql, args, one, |r| {
            out.push(r);
            Ok(())
        })?;
        Ok(out)
    }

    pub fn one(&self, sql: &str, args: Params) -> Result<J> {
        Ok(self.query(sql, args, true)?.pop().unwrap_or_default())
    }

    pub fn rows(&self, sql: &str, args: Params) -> Result<Vec<J>> {
        self.query(sql, args, false)
    }

    pub fn must(&self, what: &str, sql: &str, args: Params) -> Result<J> {
        let v = self.one(sql, args)?;
        if v.is_null() {
            return Err(missing(what));
        }
        Ok(v)
    }

    pub fn exec(&self, sql: &str, args: Params) -> Result<usize> {
        Ok(self
            .conn
            .prepare_cached(sql)?
            .execute(params_from_iter(args))?)
    }

    pub fn insert(&self, table: &str, record: &J) -> Result<i64> {
        let values = record.fields();
        if values.is_empty() {
            return Err(invalid("At least one field is required."));
        }
        let cols = values
            .keys()
            .map(|k| ident(k))
            .collect::<Result<Vec<_>>>()?;
        self.exec(
            &format!(
                "INSERT INTO {} ({}) VALUES ({})",
                ident(table)?,
                cols.join(","),
                marks(cols.len())
            ),
            values.values().map(param).collect(),
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn edit(&self, table: &str, record: &J, cond: &str, args: Params) -> Result<usize> {
        let values = record.fields();
        if values.is_empty() {
            return Err(invalid("At least one field is required."));
        }
        let cols = values
            .keys()
            .map(|k| Ok(ident(k)? + "=?"))
            .collect::<Result<Vec<_>>>()?;
        self.exec(
            &format!(
                "UPDATE {} SET {} WHERE {}",
                ident(table)?,
                cols.join(","),
                cond
            ),
            values.values().map(param).chain(args).collect(),
        )
    }

    pub fn save(&self, table: &str, id: i64, r: &J) -> Result<i64> {
        if r.fields().is_empty() {
            return Err(invalid("At least one field is required."));
        }
        if id == 0 {
            return self.insert(table, &r.clone().merge(json!({"user_id": self.uid})));
        }
        if self.edit(table, r, "id=? AND user_id=?", bind![id, self.uid])? != 1 {
            return Err(missing("Record"));
        }
        Ok(id)
    }

    pub fn owned(&self, table: &str, id: i64) -> Result<J> {
        self.must(
            "Record",
            &format!("SELECT * FROM {} WHERE id=? AND user_id=?", ident(table)?),
            bind![id, self.uid],
        )
    }
}
