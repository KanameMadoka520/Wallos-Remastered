//! JSON shared by the public APIs, SQLite projections and the HTML presenter.
//! Only values explicitly selected by a presenter leave the service.
use crate::*;
use serde::de::{DeserializeSeed, Deserializer, Error as _, MapAccess, SeqAccess, Visitor};
use sha2::{Digest, Sha256};
use std::fmt::{self, Write};
use subtle::ConstantTimeEq;

pub const MAX_ID: i64 = 9007199254740991;
pub fn env(key: &str, fallback: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.trim().to_owned())
        .unwrap_or_else(|| fallback.to_owned())
}

pub fn enabled(key: &str, default: bool) -> bool {
    match env(key, "").to_ascii_lowercase().as_str() {
        "1" | "yes" | "true" | "on" => true,
        "0" | "no" | "false" | "off" => false,
        _ => default,
    }
}

pub fn random(n: usize) -> String {
    let mut secret = vec![0; n];
    getrandom::fill(&mut secret).expect("system random source");
    hex::encode(secret)
}

pub fn sha(s: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(s.as_ref()))
}

pub fn same(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

pub fn now() -> i64 {
    Timestamp::now().as_second()
}

pub fn tz(s: &str) -> Tz {
    Tz::get(s).unwrap_or(Tz::UTC)
}

/// Signed whole days between two civil dates, independent of DST.
pub fn day_distance(later: Date, earlier: Date) -> i64 {
    later.duration_since(earlier).as_secs() / 86_400
}

/// A fixed length for civil date arithmetic or UTC retention deadlines.
pub fn days(n: i64) -> SignedDuration {
    SignedDuration::from_secs(n.saturating_mul(86_400))
}

pub fn date(s: &str) -> Option<Date> {
    if s.len() != 10
        || !s.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 4 | 7) {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
    {
        return None;
    }
    Date::new(
        s[0..4].parse().ok()?,
        s[5..7].parse().ok()?,
        s[8..10].parse().ok()?,
    )
    .ok()
    .filter(|d| d.year() > 0)
}

pub fn stored(s: &str) -> String {
    s.trim()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#039;")
}

pub fn decoded(s: &str) -> String {
    html_escape::decode_html_entities(s).into_owned()
}

pub fn web_url(raw: &str) -> bool {
    !raw.contains(['\\', ' ', '\t', '\n', '\r'])
        && !raw.chars().any(char::is_control)
        && url::Url::parse(raw).is_ok_and(|u| {
            matches!(u.scheme(), "http" | "https")
                && u.host().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        })
        && raw.split_once("://").is_some_and(|(_, r)| {
            !r.starts_with('/') && !r.split(['/', '?', '#']).next().unwrap_or("").contains('@')
        })
}

pub fn truth(s: &str) -> bool {
    matches!(
        s.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on" | "enabled"
    )
}

pub fn compact(v: &impl serde::Serialize) -> String {
    serde_json::to_string(v).expect("JSON data")
}

pub fn opt_id(id: i64) -> J {
    if id > 0 { J::from(id) } else { J::Null }
}

pub fn int_range(raw: &str, lo: i64, hi: i64) -> Result<i64> {
    raw.trim()
        .parse::<i64>()
        .ok()
        .filter(|n| (lo..=hi).contains(n))
        .ok_or_else(|| invalid("Invalid integer."))
}

pub trait Fields {
    fn s(&self) -> &str;
    fn text(&self) -> String;
    fn i(&self) -> i64;
    fn f(&self) -> f64;
    fn yes(&self) -> bool;
    fn or_text(&self, default: &str) -> String;
    fn or_num(&self, default: i64) -> i64;
    fn id(&self) -> Result<i64>;
    fn ids(&self) -> Vec<i64>;
    fn items(&self) -> &[J];
    fn fields(&self) -> &serde_json::Map<String, J>;
    fn has(&self, k: &str) -> bool;
    fn take_key(&mut self, k: &str) -> J;
    fn pick(&self, keys: &str) -> J;
    fn omit(&self, keys: &str) -> J;
    fn extend_from(&mut self, other: J);
    fn merge(self, other: J) -> J;
    fn parse_or(&self, default: J) -> J;
    fn versioned(self) -> J;
    fn check(&self, requested: &J) -> Result<()>;
}

impl Fields for J {
    fn s(&self) -> &str {
        self.as_str().unwrap_or("")
    }

    fn text(&self) -> String {
        match self {
            J::String(s) => s.clone(),
            J::Null => String::new(),
            J::Number(v) if v.is_f64() => self.f().to_string(),
            _ => self.to_string(),
        }
    }

    fn i(&self) -> i64 {
        match self {
            J::Bool(b) => i64::from(*b),
            J::Number(n) => n
                .as_i64()
                .unwrap_or_else(|| n.as_f64().filter(|x| x.fract() == 0.).unwrap_or(0.) as i64),
            J::String(s) => s.parse().unwrap_or(0),
            _ => 0,
        }
    }

    fn f(&self) -> f64 {
        self.as_f64()
            .or_else(|| self.s().parse().ok())
            .filter(|n| n.is_finite())
            .unwrap_or(0.)
    }

    fn yes(&self) -> bool {
        match self {
            J::Number(_) => self.i() == 1,
            J::Bool(b) => *b,
            J::String(s) => truth(s),
            _ => false,
        }
    }

    fn or_text(&self, d: &str) -> String {
        let s = self.text();
        if s.trim().is_empty() {
            d.to_string()
        } else {
            s
        }
    }

    fn or_num(&self, d: i64) -> i64 {
        if self.is_null() { d } else { self.i() }
    }

    fn id(&self) -> Result<i64> {
        int_range(&self.text(), 1, MAX_ID)
    }

    fn ids(&self) -> Vec<i64> {
        self.items().iter().map(J::i).collect()
    }

    fn items(&self) -> &[J] {
        self.as_array().map(Vec::as_slice).unwrap_or_default()
    }

    fn fields(&self) -> &serde_json::Map<String, J> {
        static EMPTY: LazyLock<serde_json::Map<String, J>> = LazyLock::new(serde_json::Map::new);
        self.as_object().unwrap_or(&EMPTY)
    }

    fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }

    fn take_key(&mut self, k: &str) -> J {
        self.as_object_mut()
            .and_then(|m| m.remove(k))
            .unwrap_or_default()
    }

    fn pick(&self, keys: &str) -> J {
        J::Object(
            keys.split_whitespace()
                .filter_map(|k| self.get(k).map(|v| (k.to_owned(), v.clone())))
                .collect(),
        )
    }

    fn omit(&self, keys: &str) -> J {
        let mut o = self.clone();
        for k in keys.split_whitespace() {
            o.take_key(k);
        }
        o
    }

    fn extend_from(&mut self, other: J) {
        if let J::Object(m) = other {
            if let J::Object(map) = self {
                map.extend(m)
            } else {
                *self = J::Object(m)
            }
        }
    }

    fn merge(mut self, other: J) -> J {
        self.extend_from(other);
        self
    }

    fn parse_or(&self, default: J) -> J {
        serde_json::from_str(self.s()).unwrap_or(default)
    }

    fn versioned(mut self) -> J {
        let tag = version(&self);
        self["version"] = tag.into();
        self
    }

    fn check(&self, expected: &J) -> Result<()> {
        if !same(&version(self), expected.s()) {
            return Err(conflict());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct Fault {
    pub provider_status: Option<u16>,
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

impl Fault {
    pub fn json(&self) -> J {
        json!({"code": self.code, "message": self.message})
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Fault {}
pub fn fault(status: u16, code: &'static str, message: impl Into<String>) -> Fault {
    Fault {
        status,
        code,
        message: message.into(),
        provider_status: None,
    }
}

pub fn internal(msg: impl Into<String>) -> Fault {
    fault(500, "internal_error", msg)
}

pub fn invalid(msg: impl Into<String>) -> Fault {
    fault(400, "invalid_arguments", msg)
}

pub fn missing(what: &str) -> Fault {
    fault(
        404,
        "not_found",
        format!("{what} not found in this account."),
    )
}

pub fn conflict() -> Fault {
    fault(
        409,
        "conflict",
        "The object changed. Read it again and reconsider the requested edit.",
    )
}

pub fn confirm(id: i64, check: &J) -> Result<()> {
    if id < 1 || id != check.i() {
        return Err(fault(
            400,
            "confirmation_mismatch",
            "Confirm the exact target id.",
        ));
    }
    Ok(())
}

impl From<std::io::Error> for Fault {
    fn from(e: std::io::Error) -> Self {
        internal(format!("Storage error ({:?}).", e.kind()))
    }
}

impl From<rusqlite::Error> for Fault {
    fn from(e: rusqlite::Error) -> Self {
        use rusqlite::ErrorCode::*;
        match e.sqlite_error_code() {
            Some(ConstraintViolation) => {
                fault(500, "constraint_error", "Database constraint violation.")
            }
            Some(DatabaseBusy | DatabaseLocked) => {
                fault(503, "busy", "Database is busy. Retry later.")
            }
            _ => {
                #[cfg(debug_assertions)]
                eprintln!("SQLite error: {e:?}");
                internal("Database operation failed.")
            }
        }
    }
}

// Serde's default Value reader keeps the last duplicate. Requests must reject
// duplicates before signature, idempotency, scope and field validation.
struct Strict(u8);
impl<'de> DeserializeSeed<'de> for Strict {
    type Value = J;
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> std::result::Result<J, D::Error> {
        if self.0 > 64 {
            return Err(D::Error::custom("Too many nested values."));
        }
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Strict {
    type Value = J;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON")
    }

    fn visit_i64<E>(self, v: i64) -> std::result::Result<J, E> {
        Ok(J::from(v))
    }

    fn visit_u64<E>(self, v: u64) -> std::result::Result<J, E> {
        Ok(if v > i64::MAX as u64 {
            (v as f64).into()
        } else {
            v.into()
        })
    }

    fn visit_f64<E>(self, v: f64) -> std::result::Result<J, E> {
        Ok(v.into())
    }

    fn visit_bool<E>(self, v: bool) -> std::result::Result<J, E> {
        Ok(v.into())
    }

    fn visit_str<E>(self, v: &str) -> std::result::Result<J, E> {
        Ok(v.into())
    }

    fn visit_unit<E>(self) -> std::result::Result<J, E> {
        Ok(J::Null)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> std::result::Result<J, A::Error> {
        let mut out = Vec::new();
        while let Some(v) = a.next_element_seed(Strict(self.0 + 1))? {
            out.push(v)
        }
        Ok(J::Array(out))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> std::result::Result<J, A::Error> {
        let mut out = serde_json::Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if out.contains_key(&k) {
                return Err(A::Error::custom("Repeated field."));
            }
            out.insert(k, a.next_value_seed(Strict(self.0 + 1))?);
        }
        Ok(J::Object(out))
    }
}

pub fn strict(data: impl AsRef<[u8]>) -> Result<J> {
    let mut d = serde_json::Deserializer::from_slice(data.as_ref());
    let v = Strict(1)
        .deserialize(&mut d)
        .map_err(|_| invalid("Invalid JSON."))?;
    d.end().map_err(|_| invalid("Trailing JSON."))?;
    Ok(v)
}

// Existing client versions hash the legacy sorted JSON representation,
// including escaped slashes, UTF-16 surrogate pairs and fractional zeros.
pub fn canonical(v: &J) -> String {
    fn quoted(s: &str, b: &mut String) {
        b.push('"');
        for c in s.encode_utf16() {
            match c {
                34 | 47 | 92 => {
                    b.push('\\');
                    b.push(c as u8 as char)
                }
                8 => b.push_str("\\b"),
                9 => b.push_str("\\t"),
                10 => b.push_str("\\n"),
                12 => b.push_str("\\f"),
                13 => b.push_str("\\r"),
                32..=127 => b.push(c as u8 as char),
                _ => write!(b, "\\u{c:04x}").unwrap(),
            }
        }
        b.push('"')
    }

    fn emit(v: &J, b: &mut String) {
        match v {
            J::Null => b.push_str("null"),
            J::Bool(x) => b.push_str(if *x { "true" } else { "false" }),
            J::String(s) => quoted(s, b),
            J::Number(n) if n.is_f64() => {
                let f = v.f();
                let a = f.abs();
                if a >= 1e17 || (a > 0. && a < 1e-4) {
                    let exp = format!("{f:e}");
                    let (base, e) = exp.split_once('e').unwrap();
                    b.push_str(base);
                    if !base.contains('.') {
                        b.push_str(".0")
                    }
                    b.push('e');
                    if !e.starts_with('-') {
                        b.push('+')
                    }
                    b.push_str(e);
                } else {
                    write!(b, "{f}").unwrap();
                    if f.fract() == 0. {
                        b.push_str(".0")
                    }
                }
            }
            J::Number(n) => write!(b, "{n}").unwrap(),
            J::Array(xs) => {
                b.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        b.push(',')
                    }
                    emit(x, b)
                }
                b.push(']')
            }
            J::Object(m) => {
                b.push('{');
                let mut entries: Vec<_> = m.iter().collect();
                entries.sort_unstable_by_key(|(k, _)| *k);
                for (i, (k, x)) in entries.into_iter().enumerate() {
                    if i > 0 {
                        b.push(',')
                    }
                    quoted(k, b);
                    b.push(':');
                    emit(x, b)
                }
                b.push('}')
            }
        }
    }
    let mut out = String::new();
    emit(v, &mut out);
    out
}

pub fn version(v: &J) -> String {
    sha(canonical(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archived_hash_contract() {
        let v = strict(r#"{"z":[1.0,1e-8,0.0,1234.56],"a":{},"b":"<您好/🌐>&"}"#).unwrap();
        assert_eq!(
            canonical(&v),
            r#"{"a":{},"b":"<\u60a8\u597d\/\ud83c\udf10>&","z":[1.0,1.0e-8,0.0,1234.56]}"#
        );
        for v in [
            "{",
            "[]{}",
            r#"{"a":1,"a":2}"#,
            "1e9999",
            &format!("{}{}", "[".repeat(65), "]".repeat(65)),
        ] {
            assert!(strict(v).is_err())
        }
    }
}
