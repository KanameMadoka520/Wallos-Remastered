//! Request-local browser and mobile state. Keep uploaded files on private
//! temporary storage, re-check authorization on the database snapshot used.
use crate::*;
use std::io::Write;
use std::time::{Instant, SystemTime};
pub type Web = Result<Resp>;
pub const SESSION_AGE: i64 = 30 * 24 * 60 * 60;
const READ_ROUTES: &[&str] = &[
    "endpoints/subscriptionpages",
    "endpoints/subscription/get",
    "endpoints/subscription/getcalendar",
    "endpoints/subscription/exportcalendar",
    "endpoints/subscription/paymenthistory",
    "endpoints/subscriptions/get",
    "endpoints/subscriptions/export",
    "endpoints/media/subscriptionimage",
    "endpoints/user/export_uploaded_images",
    "endpoints/admin/downloadbackup",
    "endpoints/admin/backupstatus",
    "endpoints/admin/runtimeobservability",
    "endpoints/admin/accesslogs",
    "endpoints/admin/securityanomalies",
    "endpoints/payments/get",
    "endpoints/logos/search",
    "endpoints/payments/search",
];
const UPLOAD_ROUTES: &[&str] = &[
    "endpoints/subscription/add",
    "endpoints/user/save_user",
    "endpoints/db/import",
    "endpoints/user/import_data",
    "endpoints/payments/add",
];
pub fn browser_route(path: &str) -> bool {
    static ENDPOINT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^endpoints/(?:subscriptionpages|(?:admin|agent|ai|categories|client|cronjobs|currency|db|household|logos|media|notifications|payments|settings|subscription|subscriptions|user)/[a-z0-9_]{1,60})$").unwrap()
    });
    matches!(
        path,
        "index"
            | "admin"
            | "settings"
            | "profile"
            | "calendar"
            | "stats"
            | "agent"
            | "subscriptions"
            | "about"
            | "logos"
            | "custom.css"
            | "login"
            | "logout"
            | "totp"
            | "passwordreset"
            | "verifyemail"
            | "registration"
            | "app_login"
            | "manifest"
            | "manifest.json"
            | "oidc/login"
            | "includes/oidc/oidc_login"
    ) || path.starts_with("api/")
        || ENDPOINT.is_match(path)
}

pub fn demo_restricted(route: &str, read: bool, installed: bool) -> bool {
    [
        "endpoints/admin/",
        "endpoints/db/",
        "endpoints/cronjobs/",
        "endpoints/agent/",
        "endpoints/notifications/",
        "endpoints/ai/",
    ]
    .iter()
    .any(|s| route.starts_with(s))
        || matches!(
            route,
            "admin"
                | "agent"
                | "endpoints/user/export_uploaded_images"
                | "endpoints/subscriptions/export"
                | "endpoints/subscription/exportcalendar"
                | "passwordreset"
                | "verifyemail"
                | "endpoints/settings/deleteaccount"
                | "endpoints/settings/google_search"
                | "endpoints/settings/google_search_usage"
                | "endpoints/logos/google_search"
                | "endpoints/currency/fixer_api_key"
                | "endpoints/currency/update_exchange"
        )
        || route == "registration" && installed && !read
        || route.starts_with("endpoints/user/") && route != "endpoints/user/budget"
}

pub fn expired() -> Fault {
    fault(
        401,
        "session_expired",
        "Your session expired. Please sign in again.",
    )
}

pub fn token64(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
}

pub fn as_ids(v: &J) -> Result<Vec<i64>> {
    if let Some(s) = v.as_str() {
        if s.is_empty() {
            return Ok(vec![]);
        }
        if s.starts_with('[') {
            return strict(s)?.items().iter().map(J::id).collect();
        }
        return s.split(',').map(|s| int_range(s, 1, MAX_ID)).collect();
    }
    v.items().iter().map(J::id).collect()
}

pub fn same_origin(origin: &str, base: &str) -> bool {
    let (Ok(a), Ok(b)) = (url::Url::parse(origin), url::Url::parse(base)) else {
        return false;
    };
    a.username().is_empty()
        && a.password().is_none()
        && matches!(a.scheme(), "http" | "https")
        && a.origin() == b.origin()
}

pub fn interpolate(label: &str, args: &[J]) -> String {
    static TAG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"%(?:([1-9][0-9]?)\$)?(?:[0-9]*\.?[0-9]*)?[sdif%]").unwrap());
    let mut index = 0;
    TAG.replace_all(label, |caps: &regex::Captures| {
        if &caps[0] == "%%" {
            return "%".to_owned();
        }
        let i = caps
            .get(1)
            .map(|p| p.as_str().parse::<usize>().unwrap() - 1)
            .unwrap_or_else(|| {
                index += 1;
                index - 1
            });
        args.get(i)
            .map(J::text)
            .unwrap_or_else(|| caps[0].to_owned())
    })
    .into_owned()
}

pub fn encoded(s: &str) -> String {
    urlencoding::encode(s).into_owned()
}

pub fn unquote(s: &str) -> String {
    urlencoding::decode(&s.replace('+', " "))
        .map(|s| s.into_owned())
        .unwrap_or_default()
}

pub fn series(a: i64, b: i64) -> Vec<i64> {
    (a..=b).collect()
}

pub struct Upload {
    pub key: String,
    pub name: String,
    pub size: usize,
    pub file: tempfile::NamedTempFile,
}

impl Upload {
    pub fn read(&self, limit: usize) -> Result<Vec<u8>> {
        if self.size < 1 || self.size > limit {
            return Err(invalid("Invalid upload size."));
        }
        Ok(fs::read(self.file.path())?)
    }
}

fn multipart(r: &Req, limit: usize) -> Result<(Form, Vec<Upload>)> {
    let bad = || invalid("Invalid or oversized upload.");
    let boundary = multer::parse_boundary(r.h("content-type")).map_err(|_| bad())?;
    let body = r.take_body(limit)?;
    block_on_body(async move {
        let constraints = multer::Constraints::new()
            .size_limit(multer::SizeLimit::new().whole_stream(limit as u64));
        let mut parts =
            multer::Multipart::with_constraints(body.into_data_stream(), boundary, constraints);
        let mut data = Form::new();
        let mut files = vec![];
        let mut remaining = 4usize << 20;
        let mut count = 0;
        while let Some(mut item) = parts.next_field().await.map_err(|_| bad())? {
            count += 1;
            if count > 1000 {
                return Err(bad());
            }
            let key = item.name().ok_or_else(bad)?.to_owned();
            if key.len() > 512 || key.contains('\0') {
                return Err(bad());
            }
            if let Some(name) = item
                .file_name()
                .map(str::to_owned)
                .filter(|s| !s.is_empty())
            {
                if files.len() >= 256 {
                    return Err(bad());
                }
                let mut file = tempfile::Builder::new()
                    .prefix("wallos-upload-")
                    .tempfile()?;
                let mut size = 0;
                while let Some(chunk) = item.chunk().await.map_err(|_| bad())? {
                    file.write_all(&chunk)?;
                    size += chunk.len();
                }
                file.flush()?;
                files.push(Upload {
                    key,
                    name,
                    size,
                    file,
                })
            } else {
                let mut bytes = Vec::new();
                while let Some(chunk) = item.chunk().await.map_err(|_| bad())? {
                    remaining = remaining.checked_sub(chunk.len()).ok_or_else(bad)?;
                    bytes.extend_from_slice(&chunk)
                }
                data.entry(key)
                    .or_default()
                    .push(String::from_utf8(bytes).map_err(|_| bad())?);
            }
        }
        Ok((data, files))
    })
}

pub struct Page<'a> {
    pub app: &'a App,
    pub req: &'a Req,
    pub access: Access<'a>,
    pub path: &'a str,
    pub uid: i64,
    pub csrf: String,
    pub session: String,
    pub lang: String,
    pub user: J,
    pub settings: J,
    pub admin: J,
    pub input: J,
    pub files: Vec<Upload>,
    pub now: ZonedDateTime,
    pub api: bool,
    pub bound_key: String,
    pub headers: HeaderMap,
}

impl App {
    pub fn blank_page<'a>(&'a self, r: &'a Req, access: Access<'a>, path: &'a str) -> Page<'a> {
        Page {
            app: self,
            req: r,
            access,
            path,
            uid: 0,
            csrf: String::new(),
            session: String::new(),
            lang: "zh_cn".into(),
            user: J::Null,
            settings: J::Null,
            admin: J::Null,
            input: json!({}),
            files: vec![],
            now: Timestamp::now().to_zoned_datetime(Tz::UTC),
            api: false,
            bound_key: String::new(),
            headers: HeaderMap::new(),
        }
    }

    pub fn web<'a>(&'a self, r: &'a Req, access: Access<'a>) -> Resp {
        let raw = r.path.strip_prefix('/').unwrap_or_default();
        let path = if raw.is_empty() {
            "index"
        } else {
            raw.strip_suffix(".php").unwrap_or(raw)
        };
        if !(browser_route(path)
            || r.method == Method::GET
                && r.query.contains_key("code")
                && r.query.contains_key("state"))
        {
            return not_found();
        }
        let start = Instant::now();
        let mut p = self.blank_page(r, access, path);
        let (mut out, err) = match p.route() {
            Ok(r) => (r, None),
            Err(e) => {
                let code = e.code;
                (p.error(public_error(e)), Some(code))
            }
        };
        p.log_activity(start, out.status(), err);
        out.headers_mut().extend(p.headers);
        out
    }
}

impl Page<'_> {
    pub fn get(&self) -> bool {
        self.req.get()
    }

    pub fn q(&self, name: &str) -> &str {
        self.req.q(name)
    }

    pub fn t(&self, k: &str) -> String {
        tr(&self.lang, k, "")
    }

    pub fn tf(&self, k: &str, fallback: &str) -> String {
        tr(&self.lang, k, fallback)
    }

    pub fn msg(&self, k: &str, args: &[J]) -> String {
        interpolate(&self.t(k), args)
    }

    pub fn today(&self) -> Date {
        self.now.date()
    }

    pub fn privacy(&self) -> bool {
        self.settings["screenshot_privacy_mode"].yes()
    }

    pub fn private_guard(&self) -> Result<()> {
        if self.privacy() {
            return Err(fault(
                403,
                "screenshot_privacy_mode_blocked",
                self.t("screenshot_privacy_mode_blocked"),
            ));
        }
        Ok(())
    }

    pub fn error(&self, e: Fault) -> Resp {
        let mut v = json!({
            "success": false,
            "status": "Error",
            "code": e.code,
            "message": e.message,
            "error": e.message
        });
        if self.api {
            v["title"] = e.message.clone().into()
        }
        if let Some(status) = e.provider_status {
            v["provider_status"] = status.into()
        }
        if self.path == "endpoints/agent/keys" {
            v["error"] = e.json()
        }
        if e.code == "session_expired" {
            v.extend_from(json!({"session_expired": true, "redirect": "login.php"}))
        }
        json_reply(e.status, v)
    }

    pub fn json(&self, v: J) -> Web {
        let compress = self.get()
            && matches!(
                self.path,
                "endpoints/subscriptions/get"
                    | "endpoints/subscription/getcalendar"
                    | "endpoints/subscription/paymenthistory"
                    | "endpoints/admin/accesslogs"
                    | "endpoints/admin/securityanomalies"
                    | "api/subscriptions/get_subscriptions"
                    | "api/subscriptions/get_subscription"
            );
        Ok(dynamic_reply(
            self.req,
            JSON,
            compact(&v).into_bytes(),
            compress,
        ))
    }

    pub fn success(&self, data: J) -> Web {
        let mut base = json!({"success": true, "status": "Success"});
        if self.api {
            base.extend_from(json!({"title": "Success", "notes": []}))
        }
        self.json(base.merge(data))
    }

    pub fn header(&mut self, key: &'static str, value: &str) {
        if let Ok(v) = HeaderValue::from_str(value) {
            self.headers.insert(key, v);
        }
    }

    pub fn secure(&self) -> bool {
        self.app.public_url.starts_with("https://")
            || self.app.trusted(self.req.peer)
                && self
                    .req
                    .h("x-forwarded-proto")
                    .eq_ignore_ascii_case("https")
    }

    pub fn base(&self) -> String {
        if !self.app.public_url.is_empty() {
            return self.app.public_url.clone();
        }
        format!(
            "{}://{}",
            if self.secure() { "https" } else { "http" },
            self.req.h("host")
        )
    }

    pub fn set_cookie(&mut self, name: &str, value: &str, seconds: i64, private: bool) {
        if self.api {
            return;
        }
        let mut s = format!("{name}={value}; Path=/; SameSite=Lax");
        if private {
            s.push_str("; HttpOnly")
        }
        if self.secure() {
            s.push_str("; Secure")
        }
        if seconds != 0 {
            let expiry = if seconds > 0 {
                SystemTime::now() + Duration::from_secs(seconds as u64)
            } else {
                SystemTime::UNIX_EPOCH + Duration::from_secs(1)
            };
            s.push_str(&format!(
                "; Max-Age={}; Expires={}",
                seconds.max(0),
                httpdate::fmt_http_date(expiry)
            ))
        }
        if let Ok(v) = HeaderValue::from_str(&s) {
            self.headers.append(header::SET_COOKIE, v);
        }
    }

    pub fn cookie(&self, name: &str) -> &str {
        if self.api {
            return "";
        }
        for h in self.req.headers.get_all("cookie") {
            for raw in h.to_str().unwrap_or_default().split(';') {
                if let Some((k, v)) = raw.trim().split_once('=')
                    && k == name
                {
                    return v.trim_matches('"');
                }
            }
        }
        ""
    }

    pub fn local_login(&self) -> bool {
        let ip = self.req.peer;
        let private = match ip {
            std::net::IpAddr::V4(v) => v.is_private(),
            std::net::IpAddr::V6(v) => v.is_unique_local(),
        };
        (private || ip.is_loopback())
            && !self.app.trusted(ip)
            && !self.req.headers.keys().any(|k| {
                k.as_str().starts_with("x-forwarded-")
                    || matches!(
                        k.as_str(),
                        "forwarded" | "x-real-ip" | "cf-connecting-ip" | "true-client-ip"
                    )
            })
    }

    pub fn check_origin(&self) -> Result<()> {
        if self.req.h("sec-fetch-site") == "cross-site" {
            return Err(fault(
                403,
                "origin_forbidden",
                "Cross-site changes are blocked.",
            ));
        }
        if self.req.count("origin") > 0
            && (self.req.count("origin") != 1 || !same_origin(self.req.h("origin"), &self.base()))
        {
            return Err(fault(403, "origin_forbidden", "Unexpected origin."));
        }
        Ok(())
    }

    pub fn require_csrf(&self) -> Result<()> {
        self.check_origin()?;
        let mut token = self.req.h("x-csrf-token");
        if token.is_empty() {
            token = self.input["csrf_token"].s()
        }
        if self.csrf.is_empty() || !same(token, &self.csrf) {
            return Err(fault(400, "invalid_csrf", "Invalid CSRF token"));
        }
        Ok(())
    }

    pub fn require_admin(&self) -> Result<()> {
        if self.uid != 1 {
            return Err(fault(403, "forbidden", "Administrator access required."));
        }
        Ok(())
    }

    pub fn require_post(&mut self) -> Result<()> {
        if self.req.method != Method::POST {
            self.header("allow", "POST");
            return Err(fault(405, "invalid_request_method", "Use POST."));
        }
        Ok(())
    }

    pub fn parse(&mut self, limit: usize) -> Result<()> {
        if self.get() {
            self.input = fields_form(&self.req.query);
            return Ok(());
        }
        if self.req.count("content-type") > 1 {
            return Err(invalid("Ambiguous Content-Type."));
        }
        self.input = match self.req.media_type().as_str() {
            "application/json" => {
                let value = strict(self.req.bytes(limit)?)?;
                if !value.is_object() {
                    return Err(invalid("Expected a JSON object."));
                }
                value
            }
            "multipart/form-data" => {
                let (map, files) = multipart(self.req, limit)?;
                self.files = files;
                fields_form(&map)
            }
            "" | "application/x-www-form-urlencoded" => {
                fields_form(&url_form(&self.req.bytes(limit)?))
            }
            _ => {
                return Err(fault(
                    415,
                    "unsupported_media_type",
                    "Unsupported Content-Type.",
                ));
            }
        };
        Ok(())
    }

    pub fn file_list(&self, k: &str) -> Vec<&Upload> {
        self.files
            .iter()
            .filter(|v| v.key.strip_suffix("[]").unwrap_or(&v.key) == k)
            .collect()
    }

    pub fn charge_uploads(&self) -> Result<()> {
        self.charge(
            "image_upload",
            self.files.len() as i64,
            self.files.iter().map(|f| f.size as i64).sum(),
        )
    }

    pub fn route(&mut self) -> Web {
        if !self.get() && self.req.method != Method::POST {
            return Err(fault(405, "invalid_request_method", "Choose GET or POST."));
        }
        if self.path == "api/subscriptions/get_ical_feed" {
            return self.calendar_feed();
        }
        if self.path.starts_with("api/") {
            return self.mobile();
        }
        self.load()?;
        if self.path == "app_login" {
            return self.app_consent();
        }
        if self.path == "index"
            && self.uid > 0
            && self.get()
            && !self.cookie("wallos_app").is_empty()
            && !self.req.query.contains_key("code")
        {
            return redirect("/app_login.php");
        }
        if enabled("DEMO_MODE", false)
            && demo_restricted(self.path, self.get(), self.admin["installed"].yes())
        {
            return Err(fault(403, "demo", "Unavailable in demo mode."));
        }
        if self.path == "endpoints/db/import" {
            return self.bootstrap_restore();
        }
        if matches!(self.path, "manifest" | "manifest.json") {
            return self.manifest();
        }
        if self.get() && self.req.query.contains_key("code") && self.req.query.contains_key("state")
            || self.path.starts_with("includes/oidc/")
            || self.path.starts_with("oidc/")
        {
            return self.oidc();
        }
        if matches!(
            self.path,
            "login" | "registration" | "totp" | "passwordreset" | "verifyemail"
        ) {
            return self.public();
        }
        let endpoint = self.path.starts_with("endpoints/");
        if self.uid == 0 {
            if endpoint {
                return Err(expired());
            }
            return redirect(if self.admin["installed"].yes() {
                "/login.php"
            } else {
                "/registration.php"
            });
        }
        if matches!(
            self.path,
            "endpoints/db/restore" | "endpoints/db/backup" | "admin"
        ) || self.path.starts_with("endpoints/admin/")
        {
            self.require_admin()?
        }
        self.charge("backend_request", 1, 0)?;
        if self.path == "logout" {
            return self.logout();
        }
        if !self.get() || endpoint {
            if !READ_ROUTES.contains(&self.path) {
                self.require_post()?
            }
            let limit = if self.req.media_type() == "multipart/form-data" {
                match self.path {
                    "endpoints/db/restore" => 1 << 30,
                    s if UPLOAD_ROUTES.contains(&s) => 128 << 20,
                    _ => 4 << 20,
                }
            } else {
                4 << 20
            };
            self.parse(limit)?;
            if !self.get() {
                self.require_csrf()?;
                if self.path == "endpoints/subscription/add" {
                    self.charge_uploads()?
                }
            }
        }
        if endpoint {
            self.endpoint()
        } else {
            self.render_page()
        }
    }
}
