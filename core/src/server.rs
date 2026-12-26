//! Small HTTP/1 server. Asset responses stay on the async workers. Body
//! limits are chosen by the authenticated route before reading large uploads.
//! Blocking SQLite, file and rendering work run on bounded worker threads.
use crate::*;
pub use axum::{
    body::Body,
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::Response as Resp,
};
pub use bytes::Bytes;
use hyper::{Request, body::Incoming, server::conn::http1, service::service_fn};
use hyper_util::rt::{TokioIo, TokioTimer};
use ipnet::IpNet;
use std::cell::RefCell;
use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::Ordering;
use tokio::sync::Semaphore;
use tokio::time::timeout;
pub const TEXT: &str = "text/plain; charset=utf-8";
pub const JSON: &str = "application/json; charset=utf-8";
pub const HTML: &str = "text/html; charset=utf-8";
pub type Form = BTreeMap<String, Vec<String>>;
pub fn url_form(raw: &[u8]) -> Form {
    let mut params = Form::new();
    for (k, v) in url::form_urlencoded::parse(raw) {
        params
            .entry(k.into_owned())
            .or_default()
            .push(v.into_owned());
    }
    params
}

pub fn fields_form(map: &Form) -> J {
    let mut out = json!({});
    for (k, values) in map {
        if k.ends_with("[]") || values.len() > 1 {
            out[k.strip_suffix("[]").unwrap_or(k)] = json!(values)
        } else if let Some(v) = values.first() {
            out[k] = v.clone().into()
        }
    }
    out
}

pub fn first<'a>(map: &'a Form, k: &str) -> &'a str {
    map.get(k)
        .and_then(|v| v.first())
        .map(String::as_str)
        .unwrap_or_default()
}

pub fn too_big() -> Fault {
    fault(
        413,
        "payload_too_large",
        "Request body exceeds the allowed size.",
    )
}

pub fn public_error(e: Fault) -> Fault {
    if e.status == 500 {
        eprintln!("wallos: operation failed ({})", e.code);
        return internal("Operation failed. Check server logs.");
    }
    e
}

pub fn set_header(r: &mut Resp, key: &'static str, value: &str) {
    if let Ok(v) = HeaderValue::from_str(value) {
        r.headers_mut().insert(key, v);
    }
}

pub fn with_header(mut r: Resp, key: &'static str, value: &str) -> Resp {
    set_header(&mut r, key, value);
    r
}

pub fn reply(status: u16, mime: &str, data: impl Into<Body>) -> Resp {
    let mut r = Resp::new(data.into());
    *r.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    if !mime.is_empty() {
        set_header(&mut r, "content-type", mime)
    }
    match status {
        429 => set_header(&mut r, "retry-after", "60"),
        503 => set_header(&mut r, "retry-after", "5"),
        _ => {}
    }
    r
}

pub fn json_reply(status: u16, data: J) -> Resp {
    reply(status, JSON, compact(&data))
}

pub fn not_found() -> Resp {
    reply(404, TEXT, "404 page not found\n")
}

pub fn redirect(location: &str) -> Result<Resp> {
    let header = HeaderValue::from_str(location).map_err(|_| invalid("Invalid redirect."))?;
    let mut r = reply(303, HTML, Body::empty());
    r.headers_mut().insert(header::LOCATION, header);
    Ok(r)
}

fn protect(mut r: Resp) -> Resp {
    for (k, v) in [
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "SAMEORIGIN"),
        (
            "content-security-policy",
            "object-src 'none'; base-uri 'self'; frame-ancestors 'self'",
        ),
        ("referrer-policy", "same-origin"),
        ("cache-control", "private, no-store"),
    ] {
        r.headers_mut()
            .entry(k)
            .or_insert(HeaderValue::from_static(v));
    }
    r
}

pub struct Req {
    pub method: Method,
    pub path: String,
    pub query: Form,
    pub headers: HeaderMap,
    pub peer: IpAddr,
    pub client: String,
    pub body: RefCell<Option<Body>>,
}

impl Req {
    pub fn internal() -> Req {
        Req {
            method: Method::POST,
            path: "/".into(),
            query: Form::new(),
            headers: HeaderMap::new(),
            peer: IpAddr::from([127, 0, 0, 1]),
            client: "127.0.0.1".into(),
            body: RefCell::new(None),
        }
    }

    fn new(app: &App, r: Request<Incoming>, addr: SocketAddr) -> Result<Req> {
        let (parts, body) = r.into_parts();
        let path = urlencoding::decode(parts.uri.path())
            .map_err(|_| invalid("Invalid path."))?
            .into_owned();
        if !path.starts_with('/')
            || path.contains(['\0', '\\'])
            || path.starts_with("//")
            || path.split('/').any(|p| p == "." || p == "..")
        {
            return Err(invalid("Invalid path."));
        }
        let raw_query = parts.uri.query().unwrap_or_default().to_owned();
        let peer = addr.ip().to_canonical();
        let mut ip = peer;
        for v in parts.headers.get_all("x-forwarded-for").iter().rev() {
            for s in v.to_str().unwrap_or_default().split(',').rev() {
                if !app.trusted(ip) {
                    break;
                }
                let Ok(next) = s.trim().parse::<IpAddr>() else {
                    ip = peer;
                    break;
                };
                ip = next.to_canonical();
            }
        }
        let query = url_form(raw_query.as_bytes());
        Ok(Req {
            method: parts.method,
            path,
            query,
            headers: parts.headers,
            peer,
            client: ip.to_string(),
            body: RefCell::new(Some(Body::new(body))),
        })
    }

    pub fn get(&self) -> bool {
        matches!(self.method, Method::GET | Method::HEAD)
    }

    pub fn h(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    }

    pub fn count(&self, name: &str) -> usize {
        self.headers.get_all(name).iter().count()
    }

    pub fn q(&self, name: &str) -> &str {
        first(&self.query, name)
    }

    pub fn media_type(&self) -> String {
        self.h("content-type")
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    }

    pub fn take_body(&self, limit: usize) -> Result<Body> {
        if self
            .h("content-length")
            .parse::<u64>()
            .is_ok_and(|n| n > limit as u64)
        {
            return Err(too_big());
        }
        self.body
            .borrow_mut()
            .take()
            .ok_or_else(|| invalid("Request body already read."))
    }

    pub fn bytes(&self, limit: usize) -> Result<Bytes> {
        let body = self.take_body(limit)?;
        block_on_body(async move {
            axum::body::to_bytes(body, limit)
                .await
                .map_err(|_| too_big())
        })
    }
}

pub fn block_on_body<T>(f: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::runtime::Handle::current().block_on(async {
        timeout(Duration::from_secs(120), f)
            .await
            .map_err(|_| fault(408, "timeout", "Request timed out."))?
    })
}

pub struct Access<'a> {
    pub db: &'a Db,
    guard: RefCell<Option<parking_lot::RwLockReadGuard<'a, ()>>>,
}

impl<'a> Access<'a> {
    pub fn new(db: &'a Db) -> Self {
        Self {
            db,
            guard: RefCell::new(Some(db.gate.read())),
        }
    }
    // Reuse the enclosing operation's lease. A nested job must not queue a
    // second read while a restore is waiting for the outer reader.
    pub fn nested(&self) -> Access<'_> {
        Access {
            db: self.db,
            guard: RefCell::new(None),
        }
    }

    pub fn exclusively<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let mut guard = self.guard.borrow_mut();
        drop(
            guard.take().ok_or_else(|| {
                internal("Only the outer operation may acquire exclusive access.")
            })?,
        );
        let exclusive = self.db.gate.write();
        let result = f();
        *guard = Some(parking_lot::RwLockWriteGuard::downgrade(exclusive));
        result
    }
}

pub struct App {
    pub db: Db,
    pub search_cache: ImageCache,
    pub backup: BackupState,
    pub root: PathBuf,
    pub public_url: String,
    pub proxies: Vec<IpNet>,
    pub assets: Assets,
    pub workers: Arc<Semaphore>,
    pub oidc_managed: J,
    pub discovery: J,
    pub managed: J,
}

impl App {
    pub fn open(root: PathBuf, path: &Path, existing: bool) -> Result<App> {
        startup_recovery(&root, path)?;
        let db = Db::open(path, existing)?;
        let trusted = env("WALLOS_TRUSTED_PROXIES", "");
        let proxies = trusted
            .split(',')
            .filter_map(|s| {
                s.trim()
                    .parse()
                    .ok()
                    .or_else(|| s.trim().parse::<IpAddr>().ok().map(IpNet::from))
            })
            .collect();
        let public_url = env("WALLOS_BASE_URL", "").trim_end_matches('/').to_owned();
        if !public_url.is_empty() && !web_url(&public_url) {
            return Err(invalid("Invalid WALLOS_BASE_URL."));
        }
        Ok(App {
            db,
            search_cache: ImageCache::default(),
            backup: BackupState::default(),
            root,
            assets: Assets::default(),
            oidc_managed: json!({}),
            discovery: J::Null,
            managed: json!({}),
            public_url,
            proxies,
            workers: Arc::new(Semaphore::new(48)),
        })
    }

    pub fn trusted(&self, ip: IpAddr) -> bool {
        self.proxies.iter().any(|net| net.contains(&ip))
    }

    pub fn media_dir(&self) -> PathBuf {
        self.root.join("images/uploads/logos")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn prepare(&mut self) -> Result<()> {
        self.load_instance()?;
        self.load_provider()?;
        views()?;
        self.assets = Assets::load(&self.root)?;
        for dir in [self.media_dir(), self.backup_dir()] {
            fs::create_dir_all(&dir)?;
            if !dir.symlink_metadata()?.is_dir() {
                return Err(internal("Expected a storage directory."));
            }
        }
        Ok(())
    }

    fn health(&self, req: &Req) -> Resp {
        if !req.get() {
            return with_header(
                reply(405, TEXT, "Method not allowed\n"),
                "allow",
                "GET, HEAD",
            );
        }
        let ok = self.db.probe();
        let status = if ok { 200 } else { 503 };
        if req.path == "/health.php" {
            reply(status, TEXT, if ok { "OK" } else { "NOT_READY" })
        } else {
            json_reply(
                status,
                json!({
                    "ok": ok,
                    "status": if ok{"ok"}else{"not_ready"},
                    "version": VERSION
                }),
            )
        }
    }

    fn dispatch(&self, req: &Req) -> Resp {
        let access = Access::new(&self.db);
        if matches!(req.path.as_str(), "/health" | "/health.php") {
            return self.health(req);
        }
        if self.db.unavailable.load(Ordering::Acquire) {
            return json_reply(503, json!({"ok": false}));
        }
        if let Some(rel) = req.path.strip_prefix("/images/uploads/logos/") {
            return self.logo(req, rel);
        }
        match req.path.as_str() {
            "/api/agent/mcp" | "/api/agent/mcp.php" => self.agent_http(req, true),
            "/api/agent/v1" | "/api/agent/v1/" | "/api/agent/v1/index.php" => {
                self.agent_http(req, false)
            }
            _ => self.web(req, access),
        }
    }

    async fn handle(
        self: Arc<Self>,
        r: Request<Incoming>,
        addr: SocketAddr,
    ) -> std::result::Result<Resp, Infallible> {
        let req = match Req::new(&self, r, addr) {
            Ok(v) => v,
            Err(_) => return Ok(protect(not_found())),
        };
        if let Some(asset) = self.assets.serve(&req) {
            return Ok(protect(asset));
        }
        let Ok(slot) = self.workers.clone().try_acquire_owned() else {
            return Ok(protect(json_reply(503, json!({"ok": false}))));
        };
        let response = tokio::task::spawn_blocking(move || {
            let _slot = slot;
            self.dispatch(&req)
        })
        .await
        .unwrap_or_else(|_| json_reply(500, json!({"success": false, "error": "Internal error."})));
        Ok(protect(response))
    }
}

pub fn address(bind: &str, local: bool) -> String {
    if bind.starts_with(':') {
        format!("{}{bind}", if local { "127.0.0.1" } else { "0.0.0.0" })
    } else {
        bind.to_owned()
    }
}

pub fn health_probe(bind: &str) -> Result<()> {
    use std::io::{BufRead, Write};
    use std::net::{TcpStream, ToSocketAddrs};
    let host = address(bind, true);
    let addr = host
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| internal("Invalid address."))?;
    let timeout = Duration::from_secs(4);
    let mut conn = TcpStream::connect_timeout(&addr, timeout)?;
    conn.set_read_timeout(Some(timeout))?;
    conn.set_write_timeout(Some(timeout))?;
    write!(
        conn,
        "GET /health.php HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )?;
    let mut status = String::new();
    std::io::BufReader::new(conn).read_line(&mut status)?;
    if status.split_whitespace().nth(1) != Some("200") {
        return Err(internal("Unhealthy."));
    }
    Ok(())
}

pub fn serve(mut app: App, bind: &str, cron: bool) -> Result<()> {
    app.prepare()?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(
            std::thread::available_parallelism()
                .map_or(2, usize::from)
                .clamp(2, 8),
        )
        .max_blocking_threads(96)
        .enable_all()
        .build()?;
    let app = Arc::new(app);
    let out = rt.block_on(listen(app, bind, cron));
    rt.shutdown_timeout(Duration::from_secs(2));
    out
}

async fn listen(app: Arc<App>, bind: &str, cron: bool) -> Result<()> {
    use tokio::{
        net::TcpListener,
        signal::unix::{SignalKind, signal},
        task::JoinSet,
    };
    let listener = TcpListener::bind(address(bind, false)).await?;
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut quit = signal(SignalKind::quit())?;
    let mut tasks = JoinSet::new();
    let sockets = Arc::new(Semaphore::new(768));
    let (shutdown, mut stop) = tokio::sync::watch::channel(false);
    if cron {
        tasks.spawn(app.clone().schedule(stop.clone()));
    }
    eprintln!(
        "Wallos {VERSION} running on {} (scheduled jobs {cron})",
        listener.local_addr()?
    );
    loop {
        tokio::select! {
            _ = term.recv() => break,
            _ = interrupt.recv() => break,
            _ = quit.recv() => break,
            Some(_) = tasks.join_next() => {},
            connection = listener.accept() => {
                let (stream, addr) = match connection {
                    Ok(pair) => pair,
                    Err(error) => {
                        // A reset during accept or a temporary resource shortage
                        // should not terminate every other in-flight request.
                        eprintln!("accept: {}", error.kind());
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        continue;
                    }
                };
                let Ok(permit) = sockets.clone().try_acquire_owned() else { continue };
                let _ = stream.set_nodelay(true);
                let app = app.clone();
                let mut stopping = stop.clone();
                tasks.spawn(async move {
                    let _slot = permit;
                    let service = service_fn(move |request| app.clone().handle(request, addr));
                    let conn = http1::Builder::new()
                        .timer(TokioTimer::new())
                        .header_read_timeout(Duration::from_secs(8))
                        .max_buf_size(32768)
                        .serve_connection(TokioIo::new(stream), service);
                    tokio::pin!(conn);
                    tokio::select! {
                        _ = &mut conn => {},
                        _ = stopping.changed() => {
                            conn.as_mut().graceful_shutdown();
                            let _ = conn.await;
                        }
                    }
                });
            }
        }
    }
    let _ = shutdown.send(true);
    let _ = stop.changed().await;
    let _ = timeout(Duration::from_secs(25), async {
        while tasks.join_next().await.is_some() {}
    })
    .await;
    Ok(())
}
