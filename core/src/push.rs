//! Browser subscriptions survive upgrades. Keep the existing PEM VAPID
//! identity, claim once per device/event and retry only undelivered claims.
use crate::*;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use web_push_native::{
    Auth, WebPushBuilder,
    jwt_simple::algorithms::ES256KeyPair,
    p256::{
        PublicKey, SecretKey,
        elliptic_curve::{Generate, sec1::ToSec1Point},
        pkcs8::{DecodePrivateKey, EncodePrivateKey, LineEnding},
    },
};
fn valid_endpoint(raw: &str) -> bool {
    if raw.len() > 2048 || raw.contains(['\\', ' ', '\r', '\n', '\t']) || !web_url(raw) {
        return false;
    }
    let Ok(v) = url::Url::parse(raw) else {
        return false;
    };
    if v.scheme() != "https" || v.fragment().is_some() || v.port_or_known_default() != Some(443) {
        return false;
    }
    let host = host_str(&v);
    [
        "fcm.googleapis.com",
        "push.services.mozilla.com",
        "push.apple.com",
        "notify.windows.com",
    ]
    .iter()
    .any(|&v| host == v || host.strip_suffix(v).is_some_and(|p| p.ends_with('.')))
}

fn push_keys(point: &str, auth: &str) -> Option<(PublicKey, Auth)> {
    if point.len() != 87 || auth.len() != 22 {
        return None;
    }
    Some((
        PublicKey::from_sec1_bytes(&B64.decode(point).ok()?).ok()?,
        B64.decode(auth).ok()?.try_into().ok()?,
    ))
}

fn public(key: &SecretKey) -> String {
    B64.encode(key.public_key().to_sec1_point(false).as_bytes())
}

fn generate_keys() -> Result<(String, String)> {
    let key = SecretKey::generate();
    Ok((
        public(&key),
        key.to_pkcs8_pem(LineEnding::LF)
            .map_err(|_| internal("VAPID encoding failed."))?
            .to_string(),
    ))
}

fn vapid_secret(keys: &J) -> Option<ES256KeyPair> {
    let pem = keys["private_key"].s();
    let key = if pem.contains("BEGIN EC PRIVATE KEY") {
        SecretKey::from_sec1_pem(pem).ok()?
    } else {
        SecretKey::from_pkcs8_pem(pem).ok()?
    };
    if public(&key) != keys["public_key"].s() {
        return None;
    }
    ES256KeyPair::from_bytes(&key.to_bytes()).ok()
}

impl Unit<'_> {
    fn vapid(&self) -> Result<J> {
        let keys = self.one("SELECT * FROM push_vapid WHERE id=1", vec![])?;
        if !keys.is_null() {
            return Ok(keys);
        }
        let (public, private) = generate_keys()?;
        self.exec(
            "INSERT OR IGNORE INTO push_vapid(id,public_key,private_key) VALUES (1,?,?)",
            bind![public, private],
        )?;
        self.must("VAPID key", "SELECT * FROM push_vapid WHERE id=1", vec![])
    }
}

fn device_name(v: &J) -> Result<&str> {
    let s = v.s().trim();
    if s.is_empty() || s.len() > 320 || s.chars().any(char::is_control) || s.chars().count() > 80 {
        return Err(invalid("Choose a device name between 1 and 80 characters."));
    }
    Ok(s)
}

impl Page<'_> {
    pub fn web_push(&mut self) -> Web {
        let a = &self.input;
        let privacy = self.privacy();
        let action = a["action"].or_text("status");
        if privacy && action != "status" {
            self.private_guard()?
        }
        let mut hash = self.device_hash();
        let mut cookie = None;
        let mut testing = 0;
        let result = self.write(|u| {
            self.sync_browser(u, self.uid)?;
            match action.as_str() {
                "status" => {}
                "save" => u.update_setting("push_notifications", &json!({
                    "enabled": int_range(&a["enabled"].text(),0,1)?,
                    "show_details": int_range(&a["show_details"].text(),0,1)?
                }))?,
                "register" => {
                    if !self.secure()
                        && !url::Url::parse(&self.base()).is_ok_and(|v| {
                            matches!(host_str(&v), "localhost" | "127.0.0.1" | "::1")
                        })
                    {
                        return Err(invalid("Web Push requires HTTPS."));
                    }
                    let data = &a["subscription"];
                    let keys = &data["keys"];
                    let endpoint = data["endpoint"].s();
                    let point = keys["p256dh"].s();
                    let auth = keys["auth"].s();
                    if !valid_endpoint(endpoint) || push_keys(point, auth).is_none() {
                        return Err(invalid("Invalid browser subscription."));
                    }
                    if hash.is_empty() {
                        let raw = random(32);
                        hash = sha(&raw);
                        cookie = Some(raw)
                    }
                    if !u.val("SELECT 1 FROM push_subscriptions WHERE endpoint=? AND (device_hash<>? OR \
                               user_id<>?)", bind![endpoint, hash, u.uid])?.is_null() {
                        return Err(fault(
                            409,
                            "device_conflict",
                            "Recreate this browser subscription.",
                        ));
                    }
                    if u.val("SELECT count(*) FROM push_subscriptions WHERE user_id=? AND device_hash<>?", bind![u.uid, hash])?.i() >= 20 {
                        return Err(invalid("Remove a device before adding another."));
                    }
                    u.exec(
                        "INSERT INTO \
                         push_subscriptions(user_id,endpoint,p256dh,auth,device_hash,device_name,created_at)
                         VALUES(?,?,?,?,?,?,unixepoch()) ON CONFLICT(device_hash) DO UPDATE SET \
                         endpoint=excluded.endpoint,p256dh=excluded.p256dh,
      auth=excluded.auth,device_name=excluded.device_name,failure_count=0 WHERE \
                         user_id=excluded.user_id",
                        bind![
                            u.uid,
                            endpoint,
                            point,
                            auth,
                            hash,
                            device_name(&a["device_name"])?
                        ],
                    )?;
                    u.update_setting("push_notifications", &json!({"enabled": 1}))?;
                }
                "remove" | "rename" | "test" => {
                    let id = a["id"].id()?;
                    let device = u.owned("push_subscriptions", id)?;
                    match action.as_str() {
                        "remove" => {
                            u.exec("DELETE FROM push_subscriptions WHERE user_id=? AND id=?", bind![u.uid, id])?;
                            if device["device_hash"] == hash {
                                cookie = Some(String::new());
                                hash.clear()
                            }
                        }
                        "rename" => {
                            u.edit(
                                "push_subscriptions",
                                &json!({"device_name": device_name(&a["device_name"])?}),
                                "id=? AND user_id=?",
                                bind![id, u.uid],
                            )?;
                        }
                        _ => {
                            if device["last_attempt_at"].i() > now() - 60 {
                                return Err(fault(
                                    429,
                                    "rate_limit",
                                    "Wait one minute before testing again.",
                                ));
                            }
                            testing = id;
                            u.exec("UPDATE push_subscriptions SET last_attempt_at=unixepoch() WHERE user_id=? AND \
                                    id=?", bind![u.uid, id])?;
                        }
                    }
                }
                _ => return Err(invalid("Invalid Web Push action.")),
            }
            let mut devices = vec![];
            let mut settings = json!({"enabled": 0, "show_details": 0});
            if !privacy {
                devices = u.rows("SELECT id,device_name,device_hash,created_at,last_used_at,last_status FROM \
                                  push_subscriptions WHERE user_id=? ORDER BY created_at,id", bind![u.uid])?;
                for d in &mut devices {
                    d["current"] = (d.take_key("device_hash") == hash).into()
                }
                settings.extend_from(
                    u.owned_setting("push_notifications")?
                        .pick("enabled show_details"),
                )
            }
            Ok(json!({
                "public_key": u.vapid()?["public_key"],
                "devices": devices,
                "settings": settings
            }))
        })?;
        if let Some(raw) = cookie {
            self.set_cookie(
                "wallos_push_device",
                &raw,
                if raw.is_empty() { -1 } else { 365 * 86400 },
                true,
            )
        }
        if testing > 0
            && !self
                .app
                .push_one(self.uid, testing, "test", &json!({}), &self.lang)?
        {
            return Err(fault(
                502,
                "push_failed",
                self.tf(
                    "webpush_test_failed",
                    "Push provider did not accept the notification.",
                ),
            ));
        }
        self.success(result)
    }
}

fn push_request(
    device: &J,
    keys: &J,
    subject: &str,
    payload: &J,
) -> Option<hyper::Request<Vec<u8>>> {
    let endpoint = device["endpoint"].s();
    if !valid_endpoint(endpoint) {
        return None;
    }
    let secret = vapid_secret(keys)?;
    let (point, auth) = push_keys(device["p256dh"].s(), device["auth"].s())?;
    WebPushBuilder::new(endpoint.parse().ok()?, point, auth)
        .with_valid_duration(Duration::from_secs(86400))
        .with_vapid(&secret, subject)
        .build(compact(payload))
        .ok()
}

fn send_push(device: &J, keys: &J, subject: &str, payload: &J) -> Option<u16> {
    let (parts, body) = push_request(device, keys, subject, payload)?.into_parts();
    let headers = parts
        .headers
        .iter()
        .map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
        .collect::<Option<Vec<_>>>()?;
    Some(
        Destinations::default()
            .request("POST", device["endpoint"].s(), &headers, body, 65536, 15)
            .ok()?
            .status,
    )
}

impl App {
    pub fn push_one(&self, uid: i64, id: i64, kind: &str, sub: &J, lang: &str) -> Result<bool> {
        self.push_via(uid, id, kind, sub, lang, send_push)
    }

    fn push_via(
        &self,
        uid: i64,
        id: i64,
        kind: &str,
        sub: &J,
        lang: &str,
        send: impl FnOnce(&J, &J, &str, &J) -> Option<u16>,
    ) -> Result<bool> {
        let (day, key) = match kind {
            "test" => (
                Timestamp::now().strftime("%Y-%m-%d-%H-%M").to_string(),
                "test_notification",
            ),
            "cancellation" => (sub["cancellation_date"].text(), "webpush_cancellation_body"),
            _ => (sub["next_payment"].text(), "webpush_reminder_body"),
        };
        let sid = sub["id"].i();
        let event = format!("{kind}:{sid}:{day}");
        let mut subject = self.public_url.clone();
        let mut body = tr(lang, key, "");
        let mut delivered = false;
        let claim = self.db.write(uid, |u| {
            let setting = u.owned_setting("push_notifications")?;
            if kind != "test" && !setting["enabled"].yes() {
                return Ok(None);
            }
            let current = u.one(
                "SELECT d.* FROM push_subscriptions d JOIN user a ON a.id=d.user_id
                 WHERE d.id=? AND d.user_id=? AND a.account_status='active'",
                bind![id, uid],
            )?;
            if current.is_null() {
                return Ok(None);
            }
            let n = u.exec(
                "INSERT INTO push_delivery_claims(device_id,event_key,claimed_at) \
                 VALUES(?,?,unixepoch())
                 ON CONFLICT(device_id,event_key) DO UPDATE SET \
                 claimed_at=excluded.claimed_at, attempts=attempts+1
                 WHERE delivered_at IS NULL AND attempts<3 AND claimed_at<=unixepoch()-300",
                bind![id, event],
            )?;
            if n != 1 {
                delivered = kind != "test"
                    && !u
                        .val(
                            "SELECT delivered_at FROM push_delivery_claims WHERE device_id=? AND \
                             event_key=?",
                            bind![id, event],
                        )?
                        .is_null();
                return Ok(None);
            }
            if kind != "test" && setting["show_details"].yes() {
                body.push_str(&format!(
                    " {} · {day}",
                    decoded(sub["name"].s())
                        .chars()
                        .take(100)
                        .collect::<String>()
                ))
            }
            if subject.is_empty() {
                subject = u
                    .val("SELECT server_url FROM admin LIMIT 1", vec![])?
                    .text()
            }
            if !subject.starts_with("https://") || !web_url(&subject) {
                subject = "https://wallosapp.com".into()
            }
            Ok(Some((current, u.vapid()?)))
        })?;
        let Some((device, keys)) = claim else {
            return Ok(delivered);
        };
        let status = send(
            &device,
            &keys,
            &subject,
            &json!({
                "title": "Wallos",
                "body": body,
                "url": "index.php",
                "tag": format!("wallos-{kind}-{sid}")
            }),
        )
        .unwrap_or_default();
        let success = (200..300).contains(&status);
        self.db.write(uid, |u| {
            if matches!(status, 404 | 410) {
                u.exec("DELETE FROM push_subscriptions WHERE id=? AND user_id=? AND endpoint=?", bind![id, uid, device["endpoint"]])?;
            } else if success {
                u.exec("UPDATE push_delivery_claims SET delivered_at=unixepoch() WHERE device_id=? AND \
                        event_key=?", bind![id, event])?;
                u.exec("UPDATE push_subscriptions SET \
                        last_attempt_at=unixepoch(),last_used_at=unixepoch(),last_status=?,failure_count=0 \
                        WHERE id=? AND user_id=? AND endpoint=?", bind![status, id, uid, device["endpoint"]])?;
            } else {
                u.exec("UPDATE push_subscriptions SET \
                        last_attempt_at=unixepoch(),last_status=?,failure_count=failure_count+1 WHERE \
                        id=? AND user_id=? AND endpoint=?", bind![status, id, uid, device["endpoint"]])?;
            }
            Ok(success)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn browser_can_read_push_and_existing_keys_stay_valid() {
        let (public, private) = generate_keys().unwrap();
        let keys = json!({"public_key": public, "private_key": private});
        let device = SecretKey::generate();
        let auth = [5u8; 16];
        let d = json!({
            "endpoint": "https://updates.push.services.mozilla.com/x",
            "p256dh": B64.encode(device.public_key().to_sec1_point(false).as_bytes()),
            "auth": B64.encode(auth)
        });
        let payload = json!({"title": "Wallos", "body": "付款提醒"});
        let req = push_request(&d, &keys, "https://example.com", &payload).unwrap();
        assert_eq!(req.headers()["ttl"], "86400");
        assert!(
            req.headers()["authorization"]
                .to_str()
                .unwrap()
                .contains(&public)
        );
        assert_eq!(
            strict(web_push_native::decrypt(req.into_body(), &device, &auth).unwrap()).unwrap(),
            payload
        );
        assert!(!valid_endpoint("https://notfcm.googleapis.com/push"));
        assert!(!valid_endpoint("https://push.apple.com:444/foo"));
    }
}
