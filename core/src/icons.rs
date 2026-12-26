//! Public icon indexes are shared and may be served stale on upstream
//! errors. Paid queries use a separate account-scoped, bounded cache.
use crate::*;
use std::sync::OnceLock;
type SearchResult = Arc<Vec<J>>;
type Batch = Arc<OnceLock<Result<SearchResult>>>;
#[derive(Default)]
pub struct ImageCache(Mutex<HashMap<String, (i64, Batch)>>);
impl ImageCache {
    fn find(&self, key: String, fetch: impl FnOnce() -> Result<Vec<J>>) -> Result<SearchResult> {
        let time = now();
        let cell = {
            let mut items = self.0.lock();
            items.retain(|_, (until, v)| *until > time || v.get().is_none());
            if items.len() >= 256 && !items.contains_key(&key) {
                let victim = items
                    .iter()
                    .filter(|(_, (_, v))| v.get().is_some())
                    .min_by_key(|(_, entry)| entry.0)
                    .map(|(k, _)| k.clone())
                    .ok_or_else(|| fault(429, "busy", "Please retry shortly."))?;
                items.remove(&victim);
            }
            items
                .entry(key.clone())
                .or_insert_with(|| (time + 600, Arc::default()))
                .1
                .clone()
        };
        let result = cell.get_or_init(|| fetch().map(Arc::new)).clone();
        if result.is_err() {
            let mut items = self.0.lock();
            if items.get(&key).is_some_and(|(_, v)| Arc::ptr_eq(&cell, v)) {
                items.remove(&key);
            }
        }
        result
    }
}

#[derive(Default)]
struct Index {
    expires: i64,
    retry: i64,
    items: Arc<Vec<Icon>>,
}

struct Icon {
    name: String,
    slug: String,
    query: String,
}

struct Catalog {
    source: &'static str,
    base: &'static str,
    file: &'static str,
    index: Mutex<Index>,
}
static CATALOGS: LazyLock<[Catalog; 2]> = LazyLock::new(|| {
    [
        Catalog {
            source: "selfhst",
            base: "https://raw.githubusercontent.com/selfhst/icons/main/",
            file: "index.json",
            index: Mutex::default(),
        },
        Catalog {
            source: "dashboardicons",
            base: "https://raw.githubusercontent.com/homarr-labs/dashboard-icons/main/",
            file: "tree.json",
            index: Mutex::default(),
        },
    ]
});
fn label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && !s.chars().any(char::is_control)
}

impl Catalog {
    fn parse(&self, bytes: &[u8]) -> Option<Vec<Icon>> {
        let data = strict(bytes).ok()?;
        let selfhst = self.file == "index.json";
        let entries = if selfhst {
            data.items()
        } else {
            data["png"].items()
        };
        if entries.len() > 24000 {
            return None;
        }
        let mut seen = HashSet::new();
        let mut items = vec![];
        for entry in entries {
            let (slug, name) = if selfhst {
                if entry["PNG"] != "Yes" {
                    continue;
                }
                let slug = entry["Reference"].s();
                (slug, entry["Name"].or_text(slug))
            } else {
                let Some(s) = entry.s().strip_suffix(".png") else {
                    continue;
                };
                if s.ends_with("-light") || s.ends_with("-dark") {
                    continue;
                }
                (s, s.to_owned())
            };
            if slug.len() > 128
                || !slug
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                || slug.contains("..")
                || !slug
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                || !label(&name)
                || !seen.insert(slug)
            {
                continue;
            }
            let query = format!("{name}\n{slug}").to_lowercase();
            items.push(Icon {
                name,
                slug: slug.into(),
                query,
            });
        }
        (!items.is_empty()).then_some(items)
    }

    fn load(&self) -> (Option<Arc<Vec<Icon>>>, bool) {
        let time = now();
        let mut index = self.index.lock();
        if time > index.expires && time > index.retry {
            index.retry = time + 60;
            if let Ok(data) =
                Destinations::default().fetch(&format!("{}{}", self.base, self.file), 4 << 20)
                && let Some(items) = self.parse(&data)
            {
                index.items = Arc::new(items);
                index.expires = time + 3600
            }
        }
        if time - index.expires >= 23 * 3600 {
            (None, true)
        } else {
            (Some(index.items.clone()), time > index.expires)
        }
    }
}

impl Page<'_> {
    pub fn search_icons(&mut self) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let query = a["search"].s().trim().to_owned();
        if !label(&query) || query.chars().count() > 128 {
            return Err(invalid("Invalid icon query."));
        }
        let source = a["source"].or_text("web");
        let provider = match self.path {
            "endpoints/logos/icon_search" if source == "all" => "icons",
            "endpoints/logos/google_search" => "google",
            _ => source.as_str(),
        };
        if matches!(provider, "web" | "all" | "brave" | "duckduckgo" | "google") {
            let items = if provider == "google" {
                if !self.api {
                    self.require_post()?
                }
                self.google_icons(&query)?
            } else {
                Arc::new(web_images(&query, provider))
            };
            let urls: Vec<_> = items.iter().map(|it| it["image"].s()).collect();
            return self.success(json!({"results": &*items, "imageUrls": urls}));
        }
        if !matches!(provider, "selfhst" | "dashboardicons" | "icons") {
            return Err(invalid("Unknown provider."));
        }
        let page = if a["page"].is_null() {
            1
        } else {
            int_range(&a["page"].text(), 1, 250)?
        } as usize;
        let limit = if a["limit"].is_null() {
            24
        } else {
            int_range(&a["limit"].text(), 1, 48)?
        } as usize;
        let mut sets = vec![];
        let mut stale = false;
        for c in CATALOGS
            .iter()
            .filter(|c| provider == "icons" || c.source == provider)
        {
            let (items, old) = c.load();
            stale |= old;
            if let Some(items) = items {
                sets.push((c, items))
            }
        }
        if sets.is_empty() {
            return Err(fault(
                503,
                "catalog_unavailable",
                self.tf("logo_catalog_failed", "Icon catalog unavailable."),
            ));
        }
        let q = query.to_lowercase();
        let mut matches = vec![];
        for (catalog, items) in &sets {
            for icon in items.iter().filter(|icon| icon.query.contains(&q)) {
                let exact = icon.query.split('\n').any(|s| s == q);
                matches.push((!exact, icon, *catalog))
            }
        }
        matches.sort_by_key(|(partial, icon, _)| (*partial, icon.slug.len(), icon.slug.as_str()));
        let start = (page - 1) * limit;
        let results: Vec<_> = matches
            .iter()
            .skip(start)
            .take(limit)
            .map(|(_, i, c)| {
                let link = format!("{}png/{}.png", c.base, i.slug);
                json!({
                    "name": i.name,
                    "slug": i.slug,
                    "image": link,
                    "thumbnail": link,
                    "provider": c.source
                })
            })
            .collect();
        self.success(json!({
            "results": results,
            "has_more": start+results.len()<matches.len(),
            "page": page,
            "limit": limit,
            "total": matches.len(),
            "stale": stale
        }))
    }

    fn image_key(&self) -> Result<String> {
        self.read(|u| {
            Ok(u.owned_setting("google_search")?["api_key"]
                .s()
                .trim()
                .to_owned())
        })
    }

    pub fn google_settings(&self, action: &str) -> Web {
        self.private_guard()?;
        match action {
            "set_google_search_key" => {
                let key = self.input["api_key"]
                    .as_str()
                    .ok_or_else(|| invalid("Expected a SerpAPI key or an empty string."))?
                    .trim();
                if !key.is_empty()
                    && (!(20..=256).contains(&key.len())
                        || !key
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
                        || key.starts_with("wls_")
                        || key.starts_with(MOBILE_PREFIX))
                {
                    return Err(invalid("Expected a SerpAPI key or an empty string."));
                }
                self.write(|u| {
                    if key.is_empty() {
                        u.exec("DELETE FROM google_search WHERE user_id=?", bind![u.uid])?;
                        Ok(())
                    } else {
                        u.update_setting("google_search", &json!({"api_key": key}))
                    }
                })?;
                self.success(json!({
                    "google_configured": !key.is_empty(),
                    "message": self.t("success")
                }))
            }
            "get_search_settings" => {
                self.success(json!({"google_configured": !self.image_key()?.is_empty()}))
            }
            "get_search_usage" => {
                let key = self.image_key()?;
                if key.is_empty() {
                    return Err(invalid("No SerpAPI key saved."));
                }
                let raw = Destinations::default()
                    .fetch(
                        &format!("https://serpapi.com/account?api_key={}", encoded(&key)),
                        512 << 10,
                    )
                    .map_err(|_| image_api_error())?;
                let usage = strict(raw).map_err(|_| image_api_error())?;
                if usage["this_month_usage"].is_null() {
                    return Err(image_api_error());
                }
                self.success(json!({
                    "used": usage["this_month_usage"].i(),
                    "total": usage["searches_per_month"].i(),
                    "left": usage["plan_searches_left"].i()
                }))
            }
            _ => Err(missing("Image search setting")),
        }
    }

    fn google_icons(&self, query: &str) -> Result<SearchResult> {
        let key = self.image_key()?;
        if key.is_empty() {
            return Err(invalid("No SerpAPI key saved."));
        }
        let id = sha(compact(&json!([self.uid, key, query])));
        self.app.search_cache.find(id, || {
            let url = format!("https://serpapi.com/search.json?engine=google_images&q={}&api_key={}&safe=active&imgar=w", encoded(&format!("{query} logo")), encoded(&key));
            let data = Destinations::default()
                .fetch(&url, 3 << 20)
                .map_err(|_| image_api_error())?;
            google_images(&key, &data)
        })
    }
}

fn image_api_error() -> Fault {
    fault(
        502,
        "image_search",
        "Could not fetch results. Check your SerpAPI account and quota.",
    )
}

fn valid_image(link: &str) -> bool {
    link.starts_with("https://") && link.len() <= 4096 && web_url(link)
}

fn google_images(key: &str, data: &[u8]) -> Result<Vec<J>> {
    let response = strict(data).map_err(|_| image_api_error())?;
    if !response["error"].is_null() {
        return Err(image_api_error());
    }
    let mut results = vec![];
    let mut seen = HashSet::new();
    let valid = |link: &str| valid_image(link) && !link.contains(key);
    for r in response["images_results"].items() {
        let mut thumb = r["thumbnail"].s();
        let name = r["original"].or_text(thumb);
        if !valid(&name) || !seen.insert(name.clone()) {
            continue;
        }
        if !valid(thumb) {
            thumb = &name
        }
        results.push(json!({
            "thumbnail": thumb,
            "image": name,
            "width": r["original_width"].i(),
            "height": r["original_height"].i(),
            "provider": "google"
        }));
        if results.len() == 12 {
            break;
        }
    }
    Ok(results)
}

fn web_images(query: &str, source: &str) -> Vec<J> {
    static KEY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"vqd=["']?([0-9a-zA-Z_-]{8,180})"#).unwrap());
    static IMAGES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i)<img[^>]{0,512}\bsrc=["'](https://[^"'<> ]+)["']"#).unwrap()
    });
    let q = encoded(&format!("{query} logo"));
    let d = Destinations::media();
    let mut results = vec![];
    let mut seen = HashSet::new();
    let start = std::time::Instant::now();
    let fetch = |url: &str, limit| -> Option<Vec<u8>> {
        let left = 17u64.checked_sub(start.elapsed().as_secs())?;
        d.request("GET", url, &[], vec![], limit, left)
            .ok()?
            .bytes()
            .ok()
    };
    let mut add = |out: &mut Vec<J>, src: &str, thumb: &str| {
        if out.len() >= 48 || !valid_image(src) || !seen.insert(src.to_owned()) {
            return;
        }
        out.push(json!({"thumbnail": if valid_image(thumb){thumb}else{src}, "image": src}))
    };
    if source != "brave"
        && let Some(data) = fetch(&format!("https://duckduckgo.com/?q={q}&ia=images"), 1 << 20)
        && let Some(m) = KEY.captures(&String::from_utf8_lossy(&data))
        && let Some(raw) = fetch(
            &format!(
                "https://duckduckgo.com/i.js?q={q}&vqd={}&o=json&l=us-en&p=1",
                &m[1]
            ),
            3 << 20,
        )
        && let Ok(doc) = strict(raw)
    {
        for r in doc["results"].items() {
            add(&mut results, r["image"].s(), r["thumbnail"].s())
        }
    }
    if results.is_empty()
        && source != "duckduckgo"
        && let Some(data) = fetch(&format!("https://search.brave.com/images?q={q}"), 4 << 20)
    {
        for m in IMAGES
            .captures_iter(&String::from_utf8_lossy(&data))
            .take(80)
        {
            add(&mut results, &decoded(&m[1]), "")
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn billed_queries_are_coalesced_but_failures_are_not_cached() {
        let cache = ImageCache::default();
        let count = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| {
                    let v = cache
                        .find("account".into(), || {
                            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            Ok(vec![json!(1)])
                        })
                        .unwrap();
                    assert_eq!(v[0], 1)
                });
            }
        });
        assert_eq!(count.into_inner(), 1);
        assert!(
            cache
                .find("other".into(), || Err(image_api_error()))
                .is_err()
        );
        assert!(cache.find("other".into(), || Ok(vec![])).is_ok());
        let rows=google_images("secret",br#"{"images_results":[{"original":"https://example.com/secret"},{"original":"https://example.com/ok","thumbnail":"https://example.com/secret"}]}"#).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["thumbnail"], "https://example.com/ok");
    }
}
