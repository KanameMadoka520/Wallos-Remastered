//! Precompiled MiniJinja views. Only server-drawn icons, sanitized Markdown
//! and explicitly escaped strings used inside scripts or style blocks may
//! bypass HTML autoescaping. No dynamic include paths or template sources.
use crate::*;
use include_dir::{Dir, include_dir};
use minijinja::{AutoEscape, Environment, UndefinedBehavior, Value as V, context, value::Serde};
use std::fmt::Write as _;
static FILES: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/views");
static VIEWS: LazyLock<Result<Environment<'static>>> = LazyLock::new(templates);
pub fn views() -> Result<&'static Environment<'static>> {
    VIEWS.as_ref().map_err(Clone::clone)
}

pub fn render(name: &str, v: &J) -> Result<String> {
    let env = views()?;
    env.get_template(name)
        .and_then(|t| t.render(context!(root=>Serde(v))))
        .map_err(|e| {
            eprintln!(
                "template {} at {}: {}",
                e.name().unwrap_or(name),
                e.line().unwrap_or(0),
                e.kind()
            );
            internal("Page rendering failed.")
        })
}

fn plain(v: &V) -> String {
    if v.is_none() || v.is_undefined() {
        String::new()
    } else {
        v.to_string()
    }
}

fn safe_url(s: &str) -> String {
    let raw = s.trim();
    if raw.contains('\\') || raw.chars().any(|c| c.is_control()) || raw.starts_with("//") {
        return String::new();
    }
    if raw
        .split(['/', '?', '#'])
        .next()
        .is_some_and(|part| part.contains(':'))
        && !web_url(raw)
        && !raw.to_ascii_lowercase().starts_with("mailto:")
    {
        return String::new();
    }
    url_part(raw)
}

fn url_part(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&*+,;=%".contains(&b) {
            s.push(b as char)
        } else {
            write!(s, "%{b:02x}").unwrap()
        }
    }
    s
}

fn js_string(raw: &str) -> String {
    let mut s = String::with_capacity(raw.len());
    for c in raw.encode_utf16() {
        if (32..127).contains(&c) && !matches!(c, 34 | 38 | 39 | 60 | 62 | 92 | 96) {
            s.push(c as u8 as char)
        } else {
            write!(s, "\\u{c:04x}").unwrap()
        }
    }
    s
}

fn css_string(raw: &str) -> V {
    let mut s = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c.is_alphanumeric() || c == ' ' {
            s.push(c)
        } else {
            write!(s, "\\{:x} ", c as u32).unwrap()
        }
    }
    V::from_safe_string(s)
}

fn css_value(v: &V) -> String {
    static ALLOWED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:[0-9]{1,3}|(?:background-color:)?#[a-fA-F0-9]{6}(?:;flex-grow:[0-9]+(?:\.[0-9]+)?)?)$").unwrap()
    });
    let s = plain(v);
    if ALLOWED.is_match(&s) {
        s
    } else {
        String::new()
    }
}

pub fn icon(name: &str) -> String {
    let key = name.replace('/', "-");
    if key.is_empty()
        || !key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
    {
        return String::new();
    }
    let size = match key.as_str() {
        "logo" => "2146 798",
        "manual" | "automatic" => "50 50",
        "export_ical" | "websearch" => "24 24",
        s if s.starts_with("mobile-menu-") => "50 50",
        _ => "48 48",
    };
    format!(
        r#"<svg class="wallos-icon" aria-hidden="true" focusable="false" viewBox="0 0 {size}"><use href="images/siteicons/sprite.svg?v={VERSION}#wallos-icon-{key}"></use></svg>"#
    )
}

pub fn notes_html(raw: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, html};
    static CLEAN: LazyLock<ammonia::Builder<'static>> = LazyLock::new(|| {
        let mut b = ammonia::Builder::default();
        b.url_schemes(["http", "https", "mailto"].into_iter().collect())
            .link_rel(Some("noopener noreferrer"));
        b
    });
    if raw.is_empty() {
        return String::new();
    }
    let mut buf = String::with_capacity(raw.len() + 32);
    let events = Parser::new_ext(raw, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH)
        .filter_map(|ev| match ev {
            Event::Html(_) | Event::InlineHtml(_) => None,
            Event::SoftBreak => Some(Event::HardBreak),
            v => Some(v),
        });
    html::push_html(&mut buf, events);
    CLEAN
        .clean(&buf)
        .to_string()
        .replace("<a ", "<a target=\"_blank\" ")
}

fn templates() -> Result<Environment<'static>> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Chainable);
    env.set_auto_escape_callback(|_| AutoEscape::Html);
    // Attribute and text escaping preserves literal URL separators. The
    // JavaScript, CSS, Markdown and SVG filters have their own context rules.
    env.set_formatter(|out, state, v| {
        if v.is_undefined() || v.is_none() {
            return Ok(());
        }
        if !v.is_safe()
            && matches!(state.auto_escape(), AutoEscape::Html)
            && let Some(s) = v.as_str()
        {
            out.write_str(&html_escape::encode_quoted_attribute(s))?;
            return Ok(());
        }
        minijinja::escape_formatter(out, state, v)
    });
    env.remove_filter("safe");
    env.add_function(
        "tr",
        |lang: &str, key: &V, default: Option<&str>| match key.as_str() {
            Some(name) => tr(lang, name, default.unwrap_or_default()),
            None => tr(lang, &plain(key), default.unwrap_or_default()),
        },
    );
    env.add_function("same", |a: &V, b: &V| plain(a) == plain(b));
    env.add_function("truth", |v: &V| truth(&plain(v)));
    env.add_function("fallback", |a: &V, b: &V| {
        let s = plain(a);
        if s.trim().is_empty() { plain(b) } else { s }
    });
    // Compile trusted, static sprite references once. Dynamic names still
    // go through the same whitelist and never populate an unbounded cache.
    let constant_icon = Regex::new(r#"icon\("([a-z0-9_/-]+)"\)"#).unwrap();
    let mut sprites = HashMap::new();
    for file in FILES.files() {
        for entry in constant_icon.captures_iter(file.contents_utf8().unwrap()) {
            let name = entry.get(1).unwrap().as_str();
            sprites
                .entry(name)
                .or_insert_with(|| V::from_safe_string(icon(name)));
        }
    }
    env.add_function("icon", move |key: &str| {
        sprites
            .get(key)
            .cloned()
            .unwrap_or_else(|| V::from_safe_string(icon(key)))
    });
    env.add_filter("query_escape", |v: &V| encoded(&plain(v)));
    env.add_filter("url_part", |v: &V| url_part(&plain(v)));
    env.add_filter("safe_url", |v: &V| safe_url(&plain(v)));
    env.add_filter("jsstr", |v: &V| js_string(&plain(v)));
    env.add_filter("jsattr", |v: &V| compact(v));
    env.add_filter("css_string", css_string);
    env.add_filter("css_value", css_value);
    env.add_filter("markdown", |v: &V| {
        V::from_safe_string(notes_html(v.as_str().unwrap_or_default()))
    });
    for file in FILES.files() {
        let name = file.path().to_str().unwrap();
        env.add_template(name, file.contents_utf8().unwrap())
            .map_err(|e| internal(format!("Template {name} failed to compile: {e}")))?;
    }
    Ok(env)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compile_and_escape() {
        let env = views().unwrap();
        let untrusted = "</script><img src=x onerror=alert(0)>'\"";
        let out = env
            .render_named_str(
                "check.html",
                "{{ v }} {{ v|tojson }} {{ v|jsstr }} {{ v|css_string }}",
                context!(v=>untrusted),
            )
            .unwrap();
        assert!(!out.contains("<img") && !out.contains("</script>"));
        assert_eq!(safe_url("JaVaScRiPt:alert(1)"), "");
        assert_eq!(safe_url("data:text/html,test"), "");
        assert_eq!(safe_url("//test.invalid"), "");
        assert_eq!(
            safe_url("images/uploads/logos/icon.png"),
            "images/uploads/logos/icon.png"
        );
        assert!(
            !notes_html("[click](javascript:alert)\n<script>x</script>").contains("javascript:")
        );
        assert!(notes_html("**ok**").contains("<strong>ok</strong>"));
    }
}
