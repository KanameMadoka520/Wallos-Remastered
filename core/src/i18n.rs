use crate::*;
use include_dir::{Dir, include_dir};
static LOCALES: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/i18n");
pub static LANGUAGES: LazyLock<J> =
    LazyLock::new(|| serde_json::from_str(include_str!("../i18n/languages.json")).unwrap());
pub static DEFAULTS: LazyLock<J> =
    LazyLock::new(|| serde_json::from_str(include_str!("../defaults.json")).unwrap());
static DICTIONARIES: LazyLock<BTreeMap<String, LazyLockMap>> = LazyLock::new(|| {
    LANGUAGES
        .fields()
        .keys()
        .map(|k| (k.clone(), std::sync::OnceLock::new()))
        .collect()
});
type LazyLockMap = std::sync::OnceLock<BTreeMap<String, String>>;
pub fn dictionary(lang: &str) -> &'static BTreeMap<String, String> {
    let lang = if DICTIONARIES.contains_key(lang) {
        lang
    } else {
        "en"
    };
    DICTIONARIES[lang].get_or_init(|| {
        serde_json::from_slice(LOCALES.get_file(format!("{lang}.json")).unwrap().contents())
            .unwrap()
    })
}

pub fn tr(lang: &str, key: &str, fallback: &str) -> String {
    if let Some(v) = dictionary(lang).get(key).filter(|v| !v.is_empty()) {
        return v.clone();
    }
    if !fallback.is_empty() {
        return fallback.to_owned();
    }
    dictionary("en")
        .get(key)
        .cloned()
        .unwrap_or_else(|| key.replace('_', " "))
}

pub fn normalize_lang(v: &str) -> String {
    let lang = v.to_ascii_lowercase().replace('-', "_");
    match lang.as_str() {
        "ja" => "jp".into(),
        s if LANGUAGES.has(s) => lang,
        _ => String::new(),
    }
}

pub fn seed(lang: &str, kind: &str) -> &'static [J] {
    localized_group(&DEFAULTS, lang)[kind].items()
}

pub fn localized_group<'a>(groups: &'a J, lang: &str) -> &'a J {
    &groups[if groups.has(lang) { lang } else { "en" }]
}
