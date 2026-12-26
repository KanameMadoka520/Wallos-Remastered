//! Agent credentials never cross account boundaries. Recheck grants in the
//! operation's own transaction so that a revoked key cannot race a write.
use crate::*;
pub const SCOPES: [&str; 12] = [
    "subscriptions:read",
    "subscriptions:write",
    "subscriptions:delete",
    "payments:read",
    "payments:write",
    "payments:delete",
    "references:read",
    "references:write",
    "references:delete",
    "budgets:read",
    "budgets:write",
    "audit:read",
];
pub const DEFAULT_SCOPES: &str = "subscriptions:read,payments:read,references:read,budgets:read";
pub struct Key {
    pub id: i64,
    pub uid: i64,
    pub limit: i64,
    pub grants: Vec<String>,
    pub digest: String,
}

pub fn unauthorized() -> Fault {
    fault(401, "unauthorized", "A valid agent Bearer key is required.")
}

pub fn unique<T: Eq>(items: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut out = Vec::new();
    for v in items {
        if !out.contains(&v) {
            out.push(v)
        }
    }
    out
}

pub fn required_scopes(tool: &J) -> Vec<&str> {
    unique(std::iter::once(tool["scope"].s()).chain(tool["requires"].items().iter().map(J::s)))
}

impl Key {
    pub fn has(&self, k: &str) -> bool {
        self.grants.iter().any(|g| g == k)
    }

    pub fn missing<'a>(&self, tool: &'a J) -> Vec<&'a str> {
        required_scopes(tool)
            .into_iter()
            .filter(|s| !self.has(s))
            .collect()
    }

    pub fn available(&self) -> Vec<J> {
        CATALOG
            .iter()
            .filter(|tool| self.missing(tool).is_empty())
            .map(|tool| tool.omit("scope requires"))
            .collect()
    }
}

impl Unit<'_> {
    pub fn create_key(&self, name: &str, scopes: &[&str], days: i64) -> Result<J> {
        let name = name.trim();
        if name.is_empty() || name.len() > 100 || !(1..=365).contains(&days) {
            return Err(fault(
                400,
                "invalid_key",
                "Name (1–100 bytes) and expiry (1–365 days) are required.",
            ));
        }
        if scopes.is_empty() || scopes.len() > SCOPES.len() {
            return Err(fault(
                400,
                "invalid_scope",
                "Choose explicitly supported scopes.",
            ));
        }
        let mut grants: Vec<String> = scopes.iter().map(|s| s.to_string()).collect();
        for s in scopes {
            if !SCOPES.contains(s) {
                return Err(fault(400, "invalid_scope", "Unknown scope."));
            }
            if let Some((group, mode)) = s.split_once(':') {
                if mode != "read" {
                    grants.push(format!("{group}:read"))
                }
                if group == "payments" {
                    grants.push("subscriptions:read".into())
                }
            }
        }
        let grants = unique(grants);
        let token = format!("wls_{}", random(32));
        let expires = self.now.timestamp().as_second() + days * 86400;
        let id = self.save(
            "agent_keys",
            0,
            &json!({
                "name": name,
                "token_hash": sha(&token),
                "token_prefix": &token[..12],
                "scopes": compact(&grants),
                "expires_at": expires,
                "created_at": self.now.timestamp().as_second()
            }),
        )?;
        Ok(json!({"id": id, "token": token, "scopes": grants, "expires_at": expires}))
    }

    pub fn list_keys(&self) -> Result<Vec<J>> {
        self.rows(
            "SELECT \
             id,name,token_prefix,scopes,expires_at,revoked_at,created_at,last_used_at FROM \
             agent_keys WHERE user_id=? ORDER BY id DESC",
            bind![self.uid],
        )
    }

    pub fn revoke_key(&self, id: i64) -> Result<()> {
        self.must(
            "Key",
            "SELECT id FROM agent_keys WHERE id=? AND user_id=?",
            bind![id, self.uid],
        )?;
        self.exec(
            "UPDATE agent_keys SET revoked_at=unixepoch() WHERE id=? AND user_id=? AND \
             revoked_at IS NULL",
            bind![id, self.uid],
        )?;
        Ok(())
    }

    pub fn get_key(&self, digest: &str) -> Result<Option<Key>> {
        if digest.is_empty() {
            return Ok(None);
        }
        let r = self.one(
            "SELECT k.id,k.user_id,k.rate_limit,k.scopes FROM agent_keys k JOIN user u ON \
             u.id=k.user_id
             WHERE k.token_hash=? AND k.revoked_at IS NULL AND k.expires_at>? AND \
             u.account_status='active'",
            bind![digest, self.now.timestamp().as_second()],
        )?;
        let Ok(grants) = serde_json::from_str::<Vec<String>>(r["scopes"].s()) else {
            return Ok(None);
        };
        Ok(Some(Key {
            id: r["id"].i(),
            uid: r["user_id"].i(),
            limit: r["rate_limit"].i(),
            grants,
            digest: digest.to_string(),
        }))
    }

    pub fn audit(&self, key_id: i64, name: &str, a: &J, status: &str, result: &J) -> Result<()> {
        let changes = if a["changes"].is_null() {
            &a["data"]
        } else {
            &a["changes"]
        };
        let mut fields: Vec<_> = changes.fields().keys().map(String::as_str).collect();
        if !a["urls"].is_null() {
            fields.push("detail_image_urls")
        }
        if !a["rules"].is_null() {
            fields.push("price_rules")
        }
        let mut target = if a["id"].is_null() {
            &a["subscription_id"]
        } else {
            &a["id"]
        };
        let mut after = &result["subscription_version"];
        for k in ["subscription", "payment", "reference", "budgets"] {
            if result[k].is_object() {
                if !result[k]["id"].is_null() {
                    target = &result[k]["id"]
                }
                after = &result[k]["version"];
            }
        }
        self.insert(
            "agent_audit",
            &json!({
                "user_id": self.uid,
                "key_id": opt_id(key_id),
                "tool": name,
                "request_id": a["request_id"].s(),
                "status": status,
                "target_id": target,
                "changed_fields": compact(&fields),
                "before_version": a["expected_version"],
                "after_version": after,
                "created_at": self.now.timestamp().as_second()
            }),
        )?;
        Ok(())
    }
}

impl Db {
    pub fn authenticate_agent(&self, auth: &str, ip: &str) -> Result<Key> {
        let hash = auth
            .strip_prefix("Bearer wls_")
            .filter(|s| s.len() == 64 && s.bytes().all(|c| matches!(c,b'0'..=b'9'|b'a'..=b'f')))
            .map(|_| sha(&auth[7..]))
            .unwrap_or_default();
        self.write(0, |u| {
            let key = u.get_key(&hash)?;
            let (bucket, limit) = match &key {
                Some(k) => (format!("key:{}", k.id), k.limit),
                None => (format!("ip:{}", sha(ip)), 30),
            };
            let count = u
                .val(
                    "INSERT INTO agent_rate_limits(bucket,window_start,count) VALUES (?,?,1)
                     ON CONFLICT(bucket) DO UPDATE SET count=CASE WHEN \
                     window_start=excluded.window_start THEN count+1 ELSE 1 END, \
                     window_start=excluded.window_start RETURNING count",
                    bind![bucket, u.now.timestamp().as_second() / 60 * 60],
                )?
                .i();
            // An authentication failure must still commit its rate-limit increment.
            if count > limit {
                return Ok(Err(fault(
                    429,
                    "rate_limited",
                    "Too many requests. Retry after the next minute.",
                )));
            }
            let Some(k) = key else {
                return Ok(Err(unauthorized()));
            };
            u.exec(
                "UPDATE agent_keys SET last_used_at=? WHERE id=?",
                bind![u.now.timestamp().as_second(), k.id],
            )?;
            Ok(Ok(k))
        })?
    }

    pub fn agent_key_cli(&self, args: &[String]) -> Result<()> {
        let usage = || {
            invalid(
                "usage: agent-key --user ID (--list | --revoke KEY_ID | --name LABEL [--days N] [--scopes LIST])",
            )
        };
        let (mut uid, mut name, mut scopes, mut days, mut revoke, mut list) =
            (0, "", DEFAULT_SCOPES, 30, 0, false);
        let mut it = args.iter();
        while let Some(k) = it.next() {
            if !k.starts_with('-') {
                return Err(usage());
            }
            let (key, value) = k
                .trim_start_matches('-')
                .split_once('=')
                .map_or((k.trim_start_matches('-'), None), |(k, v)| (k, Some(v)));
            let mut arg = || {
                value
                    .or_else(|| it.next().map(String::as_str))
                    .ok_or_else(usage)
            };
            match key {
                "user" => uid = int_range(arg()?, 1, MAX_ID)?,
                "name" => name = arg()?,
                "scopes" => scopes = arg()?,
                "days" => days = int_range(arg()?, 1, 365)?,
                "revoke" => revoke = int_range(arg()?, 1, MAX_ID)?,
                "list" if value.is_none() => list = true,
                _ => return Err(usage()),
            }
        }
        if uid <= 0 || list && revoke > 0 || (list || revoke > 0) && !name.is_empty() {
            return Err(usage());
        }
        let out = self.transact(uid, !list, |u| {
            u.must(
                "Active account",
                "SELECT id FROM user WHERE id=? AND account_status='active'",
                bind![uid],
            )?;
            if list {
                return Ok(json!({"keys": u.list_keys()?}));
            }
            if revoke > 0 {
                u.revoke_key(revoke)?;
                return Ok(json!({"revoked_id": revoke}));
            }
            u.create_key(
                name,
                &scopes.split(',').map(str::trim).collect::<Vec<_>>(),
                days,
            )
        })?;
        println!("{}", compact(&out));
        Ok(())
    }
}
