//! Stateless JSON-RPC. Protocol metadata never substitutes for the bearer key.
use crate::*;
const PROTOCOLS: [&str; 4] = ["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"];
fn server_info() -> J {
    json!({"name": "wallos-remastered", "version": VERSION})
}

fn name_header(s: &str) -> Option<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    if !s.bytes().all(|b| (32..=126).contains(&b)) {
        return None;
    }
    if let Some(v) = s
        .strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
    {
        return String::from_utf8(STANDARD.decode(v).ok()?).ok();
    }
    Some(s.to_owned())
}

fn envelope(r: &Req, method: &str, params: &J) -> std::result::Result<bool, J> {
    let header = r.h("mcp-protocol-version");
    let meta = &params["_meta"];
    let body = meta["io.modelcontextprotocol/protocolVersion"].s();
    let mismatch = || {
        json!({
            "code": -32020,
            "message": "Required MCP headers are missing or do not match the request."
        })
    };
    let malformed = || {
        json!({
            "code": -32602,
            "message": "Provide protocolVersion and clientCapabilities in params._meta."
        })
    };
    if r.count("mcp-protocol-version") > 1 {
        return Err(mismatch());
    }
    if !header.is_empty() && !PROTOCOLS.contains(&header) {
        return Err(json!({
            "code": -32022,
            "message": "Unsupported protocol version",
            "data": {"supported": PROTOCOLS, "requested": header}
        }));
    }
    let modern = header == PROTOCOLS[0] || body == PROTOCOLS[0];
    if modern && body.is_empty() {
        return Err(malformed());
    }
    if modern && header.is_empty() || !body.is_empty() && header != body {
        return Err(mismatch());
    }
    if modern && !meta["io.modelcontextprotocol/clientCapabilities"].is_object() {
        return Err(malformed());
    }
    if (modern || r.count("mcp-method") > 0)
        && (r.count("mcp-method") != 1 || method.is_empty() || r.h("mcp-method") != method)
    {
        return Err(mismatch());
    }
    let named = matches!(method, "tools/call" | "resources/read" | "prompts/get");
    if modern && named || r.count("mcp-name") > 0 {
        if !named || r.count("mcp-name") != 1 {
            return Err(mismatch());
        }
        let expected = &params[if method == "resources/read" {
            "uri"
        } else {
            "name"
        }];
        if name_header(r.h("mcp-name")).is_none_or(|s| s.is_empty() || s != *expected) {
            return Err(mismatch());
        }
    }
    Ok(modern)
}

fn rpc_error(id: &J, code: i64, msg: &str, status: u16) -> Resp {
    json_reply(
        status,
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {"code": code, "message": msg}
        }),
    )
}

fn rejected(e: Fault, mcp: bool, id: &J) -> Resp {
    let p = public_error(e);
    let data = if mcp {
        json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32000,
                "message": p.message,
                "data": {"code": p.code}
            }
        })
    } else {
        json!({"success": false, "error": p.json()})
    };
    let mut r = json_reply(p.status, data);
    if p.status == 401 {
        set_header(&mut r, "www-authenticate", "Bearer realm=\"Wallos agent\"")
    }
    if p.status == 405 {
        set_header(&mut r, "allow", if mcp { "POST" } else { "GET, POST" })
    }
    r
}

impl App {
    pub fn agent_http(&self, r: &Req, mcp: bool) -> Resp {
        self.agent_request(r, mcp)
            .unwrap_or_else(|e| rejected(e, mcp, &J::Null))
    }

    fn agent_request(&self, r: &Req, mcp: bool) -> Result<Resp> {
        if enabled("DEMO_MODE", false) {
            return Err(fault(403, "demo", "Unavailable in demo mode."));
        }
        if r.query.keys().any(|k| {
            matches!(
                k.to_ascii_lowercase().as_str(),
                "api_key" | "key" | "token" | "access_token"
            )
        }) {
            return Err(fault(
                400,
                "credentials_in_url",
                "Send credentials only in the Authorization header.",
            ));
        }
        let origin = r.h("origin");
        if r.count("origin") > 0
            && (r.count("origin") != 1
                || origin.is_empty()
                || !env("WALLOS_AGENT_ALLOWED_ORIGINS", "")
                    .split(',')
                    .any(|s| s.trim() == origin))
        {
            return Err(fault(
                403,
                "origin_forbidden",
                "Browser origin is not allowed.",
            ));
        }
        let auth = if r.count("authorization") == 1 {
            r.h("authorization")
        } else {
            ""
        };
        let key = self.db.authenticate_agent(auth, &r.client)?;
        if !mcp && r.method == Method::GET {
            return Ok(json_reply(
                200,
                json!({"api_version": "1", "tools": key.available()}),
            ));
        }
        if r.method != Method::POST {
            return Err(fault(
                405,
                "method_not_allowed",
                "Use POST. This stateless service does not provide an SSE stream.",
            ));
        }
        if r.media_type() != "application/json" || r.count("content-type") != 1 {
            return Err(fault(
                415,
                "unsupported_media_type",
                "Content-Type must be application/json.",
            ));
        }
        let raw = r.bytes(256 << 10)?;
        let Ok(input) = strict(raw) else {
            if mcp {
                return Ok(rpc_error(&J::Null, -32700, "Parse error", 400));
            }
            return Err(fault(400, "invalid_json", "Malformed JSON."));
        };
        if !input.is_object() {
            return Err(fault(
                400,
                "invalid_request",
                "Expected one JSON object. Batches are not supported.",
            ));
        }
        let empty = json!({});
        let args = |v: &J| {
            if v["arguments"].is_null() {
                empty.clone()
            } else {
                v["arguments"].clone()
            }
        };
        if !mcp {
            if input
                .fields()
                .keys()
                .any(|k| !matches!(k.as_str(), "tool" | "arguments"))
            {
                return Err(invalid("Expected only tool and arguments."));
            }
            let result = self.db.call_tool(&key, input["tool"].s(), &args(&input))?;
            return Ok(json_reply(200, json!({"success": true, "result": result})));
        }
        let id = &input["id"];
        if input["jsonrpc"] != "2.0"
            || !input["method"].is_string()
            || input.has("id") && !id.is_i64() && !id.is_string()
        {
            return Ok(rpc_error(&J::Null, -32600, "Invalid Request", 400));
        }
        let method = input["method"].s();
        let params = if input["params"].is_null() {
            &empty
        } else {
            &input["params"]
        };
        if !params.is_object() {
            return Ok(rpc_error(id, -32602, "params must be an object", 400));
        }
        let modern = match envelope(r, method, params) {
            Ok(v) => v,
            Err(e) => {
                return Ok(json_reply(
                    400,
                    json!({"jsonrpc": "2.0", "id": id, "error": e}),
                ));
            }
        };
        if !input.has("id") {
            if method.starts_with("notifications/") {
                return Ok(reply(202, "", Body::empty()));
            }
            return Err(fault(
                400,
                "invalid_notification",
                "Only notification methods may omit id.",
            ));
        }
        let mut result = match method {
            "server/discover" if modern => {
                json!({
                    "supportedVersions": PROTOCOLS,
                    "capabilities": {"tools": {}},
                    "instructions": INSTRUCTIONS
                })
            }
            "initialize" if !modern => {
                let mut v = params["protocolVersion"].s();
                if !PROTOCOLS[1..].contains(&v) {
                    v = PROTOCOLS[1]
                }
                json!({
                    "protocolVersion": v,
                    "capabilities": {"tools": {}},
                    "serverInfo": server_info(),
                    "instructions": INSTRUCTIONS
                })
            }
            "ping" if !modern => json!({}),
            "tools/list" => {
                if !params["cursor"].is_null() {
                    return Ok(rpc_error(
                        id,
                        -32602,
                        "This catalog does not issue cursors.",
                        400,
                    ));
                }
                json!({"tools": key.available()})
            }
            "tools/call" => {
                let name = params["name"].s();
                if modern
                    && (tool_by_name(name).is_err()
                        || !params["arguments"].is_null() && !params["arguments"].is_object())
                {
                    return Ok(rpc_error(
                        id,
                        -32602,
                        "Unknown tool or invalid call parameters.",
                        400,
                    ));
                }
                let (data, error) = match self.db.call_tool(&key, name, &args(params)) {
                    Ok(data) => (data, false),
                    Err(e) if e.status >= 500 || e.status == 401 => {
                        return Ok(rejected(e, true, id));
                    }
                    Err(e) => (json!({"error": e.json()}), true),
                };
                json!({
                    "content": [{"type": "text", "text": compact(&data)}],
                    "structuredContent": data,
                    "isError": error
                })
            }
            _ => {
                return Ok(rpc_error(
                    id,
                    -32601,
                    "Method not found",
                    if modern || method == "server/discover" {
                        404
                    } else {
                        200
                    },
                ));
            }
        };
        if modern {
            result.extend_from(json!({
                "resultType": "complete",
                "_meta": {"io.modelcontextprotocol/serverInfo": server_info()}
            }));
            if matches!(method, "server/discover" | "tools/list") {
                result.extend_from(json!({"cacheScope": "private", "ttlMs": 0}))
            }
        }
        Ok(json_reply(
            200,
            json!({"jsonrpc": "2.0", "id": id, "result": result}),
        ))
    }
}
