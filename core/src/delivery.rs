use crate::*;
pub struct Notice {
    pub title: String,
    pub text: String,
    pub recipients: Vec<String>,
    pub vars: J,
    pub cancellation: bool,
}

type HeaderList = Vec<(String, String)>;
pub fn custom_headers(raw: &str) -> Result<HeaderList> {
    let error = || invalid("Invalid notification headers.");
    let mut out = vec![];
    if raw.trim().is_empty() {
        return Ok(out);
    }
    if raw.len() > 64 << 10 {
        return Err(error());
    }
    let mut set = |name: &str, value: &str| -> Result<()> {
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim();
        if name.parse::<axum::http::HeaderName>().is_err()
            || value.len() > 16384
            || value.chars().any(char::is_control)
            || out.len() >= 64
            || matches!(
                name.as_str(),
                "host"
                    | "connection"
                    | "content-length"
                    | "transfer-encoding"
                    | "proxy-authorization"
                    | "proxy-connection"
                    | "upgrade"
                    | "trailer"
                    | "te"
                    | "expect"
                    | "forwarded"
                    | "x-forwarded-for"
            )
        {
            return Err(error());
        }
        out.push((name, value.to_owned()));
        Ok(())
    };
    let mut line = |s: &str| {
        let (k, v) = s.split_once(':').ok_or_else(error)?;
        set(k, v)
    };
    match strict(raw) {
        Ok(J::Object(o)) => {
            for (k, v) in o {
                if v.is_object() || v.is_array() || v.is_null() {
                    return Err(error());
                }
                set(&k, &v.text())?;
            }
        }
        Ok(J::Array(items)) => {
            for v in items {
                line(v.s())?
            }
        }
        Ok(_) => return Err(error()),
        Err(_) if raw.trim_start().starts_with(['{', '[']) => return Err(error()),
        Err(_) => {
            for s in raw.lines().filter(|s| !s.trim().is_empty()) {
                line(s)?
            }
        }
    }
    Ok(out)
}

pub fn render_webhook(payload: &str, values: &J) -> String {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\{([a-z_]+)\}\}").unwrap());
    let json = payload.trim_start().starts_with(['{', '[']);
    RE.replace_all(payload, |cap: &regex::Captures| {
        let Some(v) = values.get(&cap[1]) else {
            return cap[0].to_owned();
        };
        if json {
            let quoted = compact(&v.text());
            quoted[1..quoted.len() - 1].to_owned()
        } else {
            v.text()
        }
    })
    .into_owned()
}

pub fn deliver_notice(d: &Destinations, kind: &str, cfg: &J, m: &Notice) -> bool {
    if !valid_notice(kind, cfg, d) {
        return false;
    }
    if kind == "email" {
        return send_mail(d, cfg, &m.recipients, &m.title, &m.text).is_ok();
    }
    send_notice(d, kind, cfg, m).unwrap_or(false)
}

fn send_notice(d: &Destinations, kind: &str, cfg: &J, m: &Notice) -> Result<bool> {
    let field = |k: &str| cfg[k].s().trim();
    let mut headers = vec![];
    let mut method = "POST";
    let mut form = vec![];
    let (endpoint, data) = match kind {
        "telegram" => (
            format!(
                "https://api.telegram.org/bot{}/sendMessage",
                field("bot_token")
            ),
            compact(&json!({
                "chat_id": field("chat_id"),
                "text": m.text,
                "disable_web_page_preview": true
            })),
        ),
        "pushover" => {
            form = vec![
                ("user", field("user_key")),
                ("token", field("token")),
                ("title", &m.title),
                ("message", &m.text),
            ];
            (
                "https://api.pushover.net/1/messages.json".into(),
                String::new(),
            )
        }
        "pushplus" => (
            "https://www.pushplus.plus/send".into(),
            compact(&json!({
                "token": field("token"),
                "title": m.title,
                "content": m.text,
                "template": "txt"
            })),
        ),
        "serverchan" => {
            let key = field("sendkey");
            let endpoint = match key.strip_prefix("sctp").and_then(|s| s.split_once('t')) {
                Some((n, _)) if !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()) => {
                    format!("https://{n}.push.ft07.com/send/{key}.send")
                }
                _ => format!("https://sctapi.ftqq.com/{key}.send"),
            };
            form = vec![("text", &m.title), ("desp", &m.text)];
            (endpoint, String::new())
        }
        "ntfy" => {
            headers = custom_headers(field("headers"))?;
            if !headers.iter().any(|(k, _)| k == "title") {
                headers.push(("title".into(), "Wallos".into()))
            }
            (
                format!("{}/{}", field("host").trim_end_matches('/'), field("topic")),
                m.text.clone(),
            )
        }
        "gotify" => {
            headers.push(("x-gotify-key".into(), field("token").into()));
            (
                format!("{}/message", field("url").trim_end_matches('/')),
                compact(&json!({"message": m.text, "title": m.title, "priority": 5})),
            )
        }
        "discord" => (
            field("webhook_url").into(),
            compact(&json!({
                "content": m.text,
                "username": cfg["bot_username"].or_text("Wallos"),
                "avatar_url": field("bot_avatar_url"),
                "allowed_mentions": {"parse": []}
            })),
        ),
        "mattermost" => (
            field("webhook_url").into(),
            compact(&json!({
                "text": m.text,
                "username": cfg["bot_username"].or_text("Wallos"),
                "icon_emoji": field("bot_icon_emoji")
            })),
        ),
        "webhook" => {
            if !field("request_method").is_empty() {
                method = field("request_method")
            }
            headers = custom_headers(field("headers"))?;
            let payload = if m.cancellation && !field("cancelation_payload").is_empty() {
                field("cancelation_payload")
            } else {
                field("payload")
            };
            let data = if method == "GET" {
                String::new()
            } else if payload.is_empty() {
                compact(
                    &m.vars
                        .clone()
                        .merge(json!({"title": m.title, "message": m.text})),
                )
            } else {
                render_webhook(payload, &m.vars)
            };
            (field("url").into(), data)
        }
        _ => return Ok(false),
    };
    let data = if form.is_empty() {
        data
    } else {
        headers.push((
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        ));
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish()
    };
    if !data.is_empty() && !headers.iter().any(|(k, _)| k == "content-type") {
        headers.push((
            "content-type".into(),
            if serde_json::from_str::<J>(&data).is_ok() {
                "application/json"
            } else {
                "text/plain; charset=utf-8"
            }
            .into(),
        ))
    }
    let mut d = d.clone();
    if cfg["ignore_ssl"].yes() {
        if !d.specific_host(&endpoint) {
            return Err(denied());
        }
        d.allow_self_signed = true;
    }
    let remote = d.request(method, &endpoint, &headers, data.into_bytes(), 65536, 15)?;
    if !remote.ok() {
        return Ok(false);
    }
    if !matches!(kind, "serverchan" | "telegram" | "pushplus" | "pushover") {
        return Ok(true);
    }
    let result = remote.json()?;
    Ok(match kind {
        "telegram" => result["ok"].yes(),
        "serverchan" => ["code", "errno"].iter().any(|&k| result[k].text() == "0"),
        "pushplus" => result["code"].i() == 200,
        "pushover" => result["status"].i() == 1,
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn escaped_webhook_and_destination_binding() {
        let data = json!({"name": "A\"B\r\n{{name}}"});
        let s = render_webhook(r#"{"text":"{{name}}"}"#, &data);
        assert_eq!(strict(s).unwrap()["text"], data["name"]);
        for raw in [
            "Host: example.com",
            "Connection: keep-alive",
            r#"{"Expect":"100-Continue"}"#,
            r#"["X-a: a\r\nB: c"]"#,
        ] {
            assert!(custom_headers(raw).is_err())
        }
        let shared = json!({"ntfy_server": "https://example.com", "ntfy_headers": "foo:bar"});
        assert!(
            resolve_notice("ntfy", json!({"host":"https://example.org"}), &shared)["headers"]
                .is_null()
        );
    }
}
