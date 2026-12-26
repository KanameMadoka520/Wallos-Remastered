//! Machine-readable contract used for both discovery and argument validation.
use crate::*;
pub static CATALOG: LazyLock<Vec<J>> = LazyLock::new(|| {
    let tools: Vec<J> = serde_json::from_str(include_str!("../catalog.json")).expect("catalog");
    let mut names = HashSet::new();
    for t in &tools {
        let name = t["name"].s();
        assert!(name.starts_with("wallos_") && names.insert(name));
    }
    tools
});
pub fn tool_by_name(name: &str) -> Result<&'static J> {
    CATALOG
        .iter()
        .find(|t| t["name"] == name)
        .ok_or_else(|| fault(404, "unknown_tool", "Tool not found."))
}
static PATTERNS: LazyLock<HashMap<String, Regex>> = LazyLock::new(|| {
    fn collect(schema: &J, out: &mut HashMap<String, Regex>) {
        if let Some(p) = schema["pattern"].as_str() {
            out.entry(p.to_owned())
                .or_insert_with(|| Regex::new(p).expect("catalog pattern"));
        }
        for v in schema.fields().values().chain(schema.items()) {
            collect(v, out)
        }
    }
    let mut out = HashMap::new();
    for t in CATALOG.iter() {
        collect(&t["inputSchema"], &mut out)
    }
    out
});
pub fn validate(v: &J, schema: &J, path: &str) -> Result<()> {
    let bad = |reason: &str| invalid(format!("{path}: {reason}."));
    let typ = match v {
        J::Null => "null",
        J::Bool(_) => "boolean",
        J::String(_) => "string",
        J::Object(_) => "object",
        J::Array(_) => "array",
        J::Number(n) if n.is_i64() => "integer",
        J::Number(_) => "number",
    };
    let allowed = |k: &str| schema["type"] == k || schema["type"].items().iter().any(|e| e == k);
    if !(allowed(typ) || typ == "integer" && allowed("number")) {
        return Err(bad("unexpected type"));
    }
    if v.is_null() {
        return Ok(());
    }
    let choices = schema["enum"].items();
    if !choices.is_empty() && !choices.iter().any(|e| e.text() == v.text()) {
        return Err(bad("unsupported value"));
    }
    match v {
        J::Object(m) => {
            for k in schema["required"].items() {
                if !m.contains_key(k.s()) {
                    return Err(bad(&format!("missing {}", k.s())));
                }
            }
            for (k, w) in m {
                let child = schema["properties"]
                    .get(k)
                    .ok_or_else(|| bad("unknown field"))?;
                validate(w, child, &format!("{path}.{k}"))?;
            }
        }
        J::Array(xs) => {
            if !(schema["minItems"].i()..=schema["maxItems"].or_num(1000))
                .contains(&(xs.len() as i64))
            {
                return Err(bad("invalid array length"));
            }
            for w in xs {
                validate(w, &schema["items"], &format!("{path}[]"))?
            }
        }
        J::String(s) => {
            if s.contains('\0')
                || !(schema["minLength"].i()..=schema["maxLength"].or_num(100000))
                    .contains(&(s.len() as i64))
            {
                return Err(bad("invalid UTF-8 or length in bytes"));
            }
            if let Some(p) = schema["pattern"].as_str()
                && !PATTERNS[p].is_match(s)
            {
                return Err(bad("invalid format"));
            }
            if schema["format"] == "date" && date(s).is_none() {
                return Err(bad("expected a real YYYY-MM-DD date"));
            }
        }
        J::Number(_) => {
            let x = v.f();
            if schema.has("minimum") && x < schema["minimum"].f()
                || schema.has("maximum") && x > schema["maximum"].f()
                || schema.has("exclusiveMinimum") && x <= schema["exclusiveMinimum"].f()
            {
                return Err(bad("out of range"));
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_tools_have_known_scopes_and_valid_patterns() {
        assert!(!PATTERNS.is_empty());
        assert!(CATALOG.len() >= 57);
        for t in CATALOG.iter() {
            assert!(
                required_scopes(t).iter().all(|k| SCOPES.contains(k)),
                "{}",
                t["name"]
            )
        }
    }
}
