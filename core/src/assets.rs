//! Public assets stay in shared, immutable Bytes buffers. Build ordered
//! stylesheet and deferred script groups at startup, preserving font-relative
//! URLs. User CSS, private media and navigation responses never enter the map.
use crate::*;
use libdeflater::{CompressionLvl, Compressor};
use rustix::fs::{Mode, OFlags, open, openat};
use std::io::{Read, Seek, Write};
use std::time::SystemTime;
#[derive(Default)]
pub struct Assets(HashMap<String, Asset>);
pub struct Asset {
    pub plain: Bytes,
    gzip: Option<Bytes>,
    brotli: Option<Bytes>,
    tag: String,
    mime: String,
    modified: SystemTime,
}
// Each caller already has a bounded, contiguous body. The output buffer
// can never grow beyond it. Incompressible data travels unchanged.
fn gzip(data: &[u8], level: i32) -> Option<Bytes> {
    let mut encoder = Compressor::new(CompressionLvl::new(level).ok()?);
    let mut out = vec![0; data.len()];
    let n = encoder.gzip_compress(data, &mut out).ok()?;
    out.truncate(n);
    (n < data.len()).then(|| Bytes::from(out))
}

fn brotli_static(data: &[u8]) -> Option<Bytes> {
    let mut out = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(
            &mut out,
            16384,
            if cfg!(debug_assertions) { 2 } else { 5 },
            20,
        );
        w.write_all(data).ok()?;
    }
    (out.len() < data.len()).then(|| Bytes::from(out))
}

fn mime(path: &str) -> String {
    match path.rsplit('.').next().unwrap_or_default() {
        "js" | "mjs" => "text/javascript; charset=utf-8".into(),
        "css" => "text/css; charset=utf-8".into(),
        "txt" => TEXT.into(),
        _ => mime_guess::from_path(path)
            .first_or_octet_stream()
            .to_string(),
    }
}

impl Asset {
    fn new(name: &str, data: Vec<u8>, modified: SystemTime) -> Asset {
        let tag = format!("W/\"{}\"", &sha(&data)[..24]);
        let compress = data.len() > 256
            && [".js", ".css", ".mjs", ".svg"]
                .iter()
                .any(|k| name.ends_with(k));
        let (gzip, brotli) = if compress {
            (
                gzip(&data, if cfg!(debug_assertions) { 1 } else { 6 }),
                brotli_static(&data),
            )
        } else {
            (None, None)
        };
        Self {
            tag,
            mime: mime(name),
            plain: Bytes::from(data),
            gzip,
            brotli,
            modified,
        }
    }
}

fn public_path(path: &str) -> bool {
    static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:(?:styles|scripts|webfonts)/[a-zA-Z0-9_./-]+\.(?:css|js|mjs|woff2?|ttf|otf)|images/wallossolid(?:white)?\.png|images/(?:icon|siteicons|siteimages|avatars|screenshots|uploads/icons)/[^\\]+\.(?:avif|gif|ico|jpe?g|png|svg|webp)|service-worker\.js|robots\.txt)$").unwrap()
    });
    !path.split('/').any(|p| p.starts_with('.')) && PATTERN.is_match(path)
}

impl Assets {
    pub fn load(root: &Path) -> Result<Self> {
        let mut files = Self::default();
        for name in [
            "scripts",
            "styles",
            "webfonts",
            "images",
            "service-worker.js",
            "robots.txt",
        ] {
            files.add(root, name)?
        }
        let groups: BTreeMap<String, Vec<String>> =
            serde_json::from_str(include_str!("../assets.json")).expect("asset groups");
        for (key, names) in groups {
            let dir = key.split_once('/').unwrap().0;
            let ext = key.rsplit_once('.').unwrap().1;
            let mut data = Vec::new();
            let mut modified = SystemTime::UNIX_EPOCH;
            for name in names {
                let path = format!("/{dir}/{name}.{ext}");
                let Some(file) = files.0.get(&path) else {
                    if !root.join(dir).exists() {
                        continue;
                    }
                    return Err(internal(format!("Missing distribution asset: {path}")));
                };
                if !data.is_empty() {
                    data.extend_from_slice(if ext == "js" { b"\n;\n" } else { b"\n" })
                }
                data.extend_from_slice(&file.plain);
                modified = modified.max(file.modified);
            }
            if !data.is_empty() {
                files
                    .0
                    .insert(format!("/{key}"), Asset::new(&key, data, modified));
            }
        }
        Ok(files)
    }

    fn add(&mut self, root: &Path, rel: &str) -> Result<()> {
        if rel == "images/uploads/logos" {
            return Ok(());
        }
        let path = root.join(rel);
        let meta = match path.symlink_metadata() {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        if meta.is_dir() {
            for entry in path.read_dir()? {
                let name = entry?.file_name();
                let Some(name) = name.to_str() else { continue };
                if !name.starts_with('.') {
                    self.add(root, &format!("{rel}/{name}"))?
                }
            }
        } else if meta.is_file() && meta.len() <= 16 << 20 && public_path(rel) {
            self.0.insert(
                format!("/{rel}"),
                Asset::new(rel, fs::read(path)?, meta.modified()?),
            );
        }
        Ok(())
    }

    pub fn serve(&self, r: &Req) -> Option<Resp> {
        let file = self.0.get(&r.path)?;
        if !r.get() {
            return Some(with_header(
                reply(405, TEXT, "Method not allowed"),
                "allow",
                "GET, HEAD",
            ));
        }
        let cache = if r.path == "/service-worker.js" {
            "no-cache, max-age=0, must-revalidate"
        } else if !r.q("v").is_empty() {
            "public, max-age=31536000, immutable"
        } else {
            "public, max-age=3600"
        };
        let mut encoding = "";
        let mut body = &file.plain;
        if r.h("range").is_empty() && file.gzip.is_some() {
            let (br, gz) = encodings(r);
            if let Some(b) = file.brotli.as_ref().filter(|_| br > 0. && br >= gz) {
                body = b;
                encoding = "br"
            } else if let Some(b) = file.gzip.as_ref().filter(|_| gz > 0.) {
                body = b;
                encoding = "gzip"
            }
        }
        let mut resp = if unmodified(r, &file.tag, file.modified) {
            reply(304, "", Body::empty())
        } else {
            let mut out = range_response(r, body.len() as u64, &file.mime, |start, len| {
                Ok(Body::from(
                    body.slice(start as usize..(start + len) as usize),
                ))
            })
            .unwrap_or_else(|_| not_found());
            if !encoding.is_empty() {
                set_header(&mut out, "content-encoding", encoding)
            }
            out
        };
        if file.gzip.is_some() {
            set_header(&mut resp, "vary", "Accept-Encoding")
        }
        set_header(&mut resp, "cache-control", cache);
        set_header(&mut resp, "etag", &file.tag);
        set_header(
            &mut resp,
            "last-modified",
            &httpdate::fmt_http_date(file.modified),
        );
        Some(resp)
    }
}

pub fn encodings(r: &Req) -> (f32, f32) {
    let (mut br, mut gzip, mut wildcard) = (None, None, 0.);
    for line in r.headers.get_all("accept-encoding") {
        for part in line.to_str().unwrap_or_default().split(',') {
            let (name, params) = part.split_once(';').unwrap_or((part, ""));
            let q = if params.is_empty() {
                1.
            } else {
                params
                    .split_once('=')
                    .filter(|(k, _)| k.trim().eq_ignore_ascii_case("q"))
                    .and_then(|(_, v)| v.trim().parse::<f32>().ok())
                    .filter(|v| (0.0..=1.0).contains(v))
                    .unwrap_or(0.)
            };
            match name.trim().to_ascii_lowercase().as_str() {
                "gzip" => gzip = Some(q),
                "br" => br = Some(q),
                "*" => wildcard = q,
                _ => {}
            }
        }
    }
    (br.unwrap_or(wildcard), gzip.unwrap_or(wildcard))
}

pub fn dynamic_reply(req: &Req, mime: &str, data: Vec<u8>, compress: bool) -> Resp {
    if !compress {
        return reply(200, mime, data);
    }
    let mut response = if data.len() > 1536
        && encodings(req).1 > 0.
        && let Some(zipped) = gzip(&data, 3)
    {
        with_header(reply(200, mime, zipped), "content-encoding", "gzip")
    } else {
        reply(200, mime, data)
    };
    set_header(&mut response, "vary", "Accept-Encoding");
    response
}

fn unmodified(r: &Req, tag: &str, mtime: SystemTime) -> bool {
    if !r.h("if-none-match").is_empty() {
        return r.h("if-none-match").split(',').any(|s| {
            s.trim() == "*"
                || !tag.is_empty()
                    && s.trim().trim_start_matches("W/") == tag.trim_start_matches("W/")
        });
    }
    httpdate::parse_http_date(r.h("if-modified-since"))
        .is_ok_and(|since| mtime < since + Duration::from_secs(1))
}

fn byte_range(raw: &str, n: u64) -> Option<(u64, u64)> {
    let (start, end) = raw.strip_prefix("bytes=")?.split_once('-')?;
    if n == 0 {
        return None;
    }
    if start.is_empty() {
        let len = end.parse::<u64>().ok()?.min(n);
        return (len > 0).then_some((n - len, len));
    }
    let a = start.parse::<u64>().ok()?;
    let b = if end.is_empty() {
        n - 1
    } else {
        end.parse::<u64>().ok()?.min(n - 1)
    };
    if a > b {
        return None;
    }
    Some((a, b - a + 1))
}

fn range_response(r: &Req, n: u64, mime: &str, get: impl FnOnce(u64, u64) -> Result<Body>) -> Web {
    let requested = r.h("range");
    let partial = !requested.is_empty() && r.h("if-range").is_empty();
    let (offset, len) = if partial {
        let Some(range) = byte_range(requested, n) else {
            return Ok(with_header(
                reply(416, TEXT, "Invalid range."),
                "content-range",
                &format!("bytes */{n}"),
            ));
        };
        range
    } else {
        (0, n)
    };
    let body = if r.method == Method::HEAD {
        Body::empty()
    } else {
        get(offset, len)?
    };
    let mut out = reply(if partial { 206 } else { 200 }, mime, body);
    set_header(&mut out, "accept-ranges", "bytes");
    set_header(&mut out, "content-length", &len.to_string());
    if partial {
        set_header(
            &mut out,
            "content-range",
            &format!("bytes {offset}-{}/{n}", offset + len - 1),
        )
    }
    Ok(out)
}

pub fn serve_file(req: &Req, mut file: fs::File, mime: &str) -> Web {
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Ok(not_found());
    }
    let mtime = meta.modified()?;
    if req.get() && unmodified(req, "", mtime) {
        return Ok(reply(304, "", Body::empty()));
    }
    let mut out = range_response(req, meta.len(), mime, |offset, len| {
        if offset > 0 {
            file.seek(std::io::SeekFrom::Start(offset))?;
        }
        if len <= 256 * 1024 {
            let mut data = Vec::with_capacity(len as usize);
            file.take(len).read_to_end(&mut data)?;
            return Ok(Body::from(data));
        }
        use tokio::io::AsyncReadExt;
        Ok(Body::from_stream(tokio_util::io::ReaderStream::new(
            tokio::fs::File::from_std(file).take(len),
        )))
    })?;
    set_header(&mut out, "last-modified", &httpdate::fmt_http_date(mtime));
    Ok(out)
}

pub fn open_in(root: &Path, rel: &str) -> Result<fs::File> {
    let read = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
    let mut dir =
        open(root, read | OFlags::DIRECTORY, Mode::empty()).map_err(|_| missing("File"))?;
    let mut parts = rel.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() || matches!(part, "." | "..") || part.contains(['\\', '\0']) {
            return Err(missing("File"));
        }
        let flags = if parts.peek().is_some() {
            read | OFlags::DIRECTORY
        } else {
            read
        };
        dir = openat(&dir, part, flags, Mode::empty()).map_err(|_| missing("File"))?;
    }
    let file = fs::File::from(dir);
    if !file.metadata()?.is_file() {
        return Err(missing("File"));
    }
    Ok(file)
}

impl App {
    pub fn logo(&self, r: &Req, rel: &str) -> Resp {
        if !r.get() {
            return with_header(reply(405, TEXT, "Method not allowed"), "allow", "GET, HEAD");
        }
        if !valid_logo(rel) {
            return not_found();
        }
        let Ok(mut result) =
            open_in(&self.media_dir(), rel).and_then(|f| serve_file(r, f, &mime(rel)))
        else {
            return not_found();
        };
        set_header(
            &mut result,
            "content-security-policy",
            "default-src 'none'; style-src 'unsafe-inline'; sandbox",
        );
        set_header(&mut result, "cache-control", "private, max-age=3600");
        result
    }
}

impl Assets {
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    pub fn contains(&self, rel: &str) -> bool {
        self.0.contains_key(&format!("/{rel}"))
    }
}

pub fn valid_logo(rel: &str) -> bool {
    static LOGO: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:[A-Za-z0-9_-]+/)?[^/\\]+\.(?i:gif|ico|jpe?g|png|svg|webp|avif)$").unwrap()
    });
    LOGO.is_match(rel)
        && !rel.starts_with("subscription-media/")
        && !rel.starts_with('.')
        && !rel.contains("/.")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        assert_eq!(byte_range("bytes=10-20", 14), Some((10, 4)));
        assert_eq!(byte_range("bytes=-400", 221), Some((0, 221)));
        for s in ["bytes=8-5", "bytes=1-2,4-5", "bytes=-0", "bytes=15-"] {
            assert_eq!(byte_range(s, 14), None)
        }
    }

    #[test]
    fn private_assets_stay_private() {
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("/etc/hosts", dir.path().join("test.png")).unwrap();
        assert!(open_in(dir.path(), "test.png").is_err());
        assert!(!public_path(
            "images/uploads/logos/subscription-media/foo.png"
        ));
        assert!(!public_path("scripts/.env.js"));
    }
}
