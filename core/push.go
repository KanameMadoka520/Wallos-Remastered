package main

import (
	"context"
	"crypto/ecdh"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"encoding/base64"
	"encoding/pem"
	"net/url"
	"strings"
	"time"
	"unicode/utf8"

	webpush "github.com/SherClockHolmes/webpush-go"
)

func validPushEndpoint(raw string) bool {
	v, e := url.Parse(raw)
	if e != nil || len(raw) > 2048 || strings.ContainsAny(raw, " \t\r\n") || v.Scheme != "https" || v.User != nil || v.Fragment != "" || (v.Port() != "" && v.Port() != "443") {
		return false
	}
	host := strings.ToLower(v.Hostname())
	for _, vendor := range []string{"fcm.googleapis.com", "push.services.mozilla.com", "push.apple.com", "notify.windows.com"} {
		if host == vendor || strings.HasSuffix(host, "."+vendor) {
			return true
		}
	}
	return false
}
func validPushKeys(point, auth string) bool {
	if len(point) != 87 || len(auth) != 22 {
		return false
	}
	key, e := base64.RawURLEncoding.Strict().DecodeString(point)
	if e != nil {
		return false
	}
	if _, e = ecdh.P256().NewPublicKey(key); e != nil {
		return false
	}
	b, e := base64.RawURLEncoding.Strict().DecodeString(auth)
	return e == nil && len(b) == 16
}

// Retain the OpenSSL PEM representation so installed service workers and
// previously enrolled devices continue to use the original VAPID identity.
func (u *unit) vapid() row {
	if keys := u.one("SELECT * FROM push_vapid WHERE id=1"); keys != nil {
		return keys
	}
	k, e := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	fail(e)
	priv, e := x509.MarshalPKCS8PrivateKey(k)
	fail(e)
	pub, e := k.PublicKey.ECDH()
	fail(e)
	u.exec("INSERT OR IGNORE INTO push_vapid(id,public_key,private_key) VALUES (1,?,?)", base64.RawURLEncoding.EncodeToString(pub.Bytes()), string(pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: priv})))
	return u.must("VAPID key", "SELECT * FROM push_vapid WHERE id=1")
}
func vapidSecret(keys row) string {
	block, _ := pem.Decode([]byte(str(keys["private_key"])))
	if block == nil {
		return ""
	}
	var key *ecdsa.PrivateKey
	if block.Type == "EC PRIVATE KEY" {
		key, _ = x509.ParseECPrivateKey(block.Bytes)
	} else {
		v, _ := x509.ParsePKCS8PrivateKey(block.Bytes)
		key, _ = v.(*ecdsa.PrivateKey)
	}
	if key == nil || key.Curve != elliptic.P256() {
		return ""
	}
	k, e := key.ECDH()
	if e != nil || base64.RawURLEncoding.EncodeToString(k.PublicKey().Bytes()) != keys["public_key"] {
		return ""
	}
	return base64.RawURLEncoding.EncodeToString(k.Bytes())
}
func pushName(v any) string {
	name := trimmed(v)
	if name == "" || !simpleValue(name, 320) || utf8.RuneCountInString(name) > 80 {
		fail(invalid("Choose a device name between 1 and 80 characters."))
	}
	return name
}
func (p *page) deviceHash() string {
	if s := p.cookie("wallos_push_device"); token64.MatchString(s) {
		return hashText(s)
	}
	return ""
}
func (p *page) syncBrowser(u *unit, uid int) {
	if digest := p.deviceHash(); digest != "" {
		u.exec("DELETE FROM push_subscriptions WHERE device_hash=? AND user_id<>?", digest, uid)
	}
}
func (p *page) webPush() {
	a := p.rowIn
	privacy := truth(p.settings["screenshot_privacy_mode"])
	action := filled(a["action"], "status")
	if privacy && action != "status" {
		p.privateGuard()
	}
	hash := p.deviceHash()
	cookie := ""
	testing := 0
	result := row{}
	p.write(func(u *unit) {
		p.syncBrowser(u, p.uid)
		switch action {
		case "status":
		case "save":
			u.updateSetting("push_notifications", row{"enabled": strictInt(a["enabled"], 0, 1), "show_details": strictInt(a["show_details"], 0, 1)})
		case "register":
			host := p.r.URL.Hostname()
			if host == "" {
				if site, e := url.Parse(p.base()); e == nil {
					host = site.Hostname()
				}
			}
			if !p.secure() && host != "localhost" && host != "127.0.0.1" && host != "::1" {
				fail(invalid("Web Push requires HTTPS."))
			}
			data := obj(a["subscription"])
			keys := obj(data["keys"])
			endpoint, point, auth := str(data["endpoint"]), str(keys["p256dh"]), str(keys["auth"])
			if !validPushEndpoint(endpoint) || !validPushKeys(point, auth) {
				fail(invalid("Invalid browser subscription."))
			}
			if hash == "" {
				cookie = randomHex(32)
				hash = hashText(cookie)
			}
			if u.val("SELECT 1 FROM push_subscriptions WHERE endpoint=? AND (device_hash<>? OR user_id<>?)", endpoint, hash, u.uid) != nil {
				fail(fault(409, "device_conflict", "Recreate this browser subscription."))
			}
			if integer(u.val("SELECT count(*) FROM push_subscriptions WHERE user_id=? AND device_hash<>?", u.uid, hash)) >= 20 {
				fail(invalid("Remove a device before adding another."))
			}
			u.exec(`INSERT INTO push_subscriptions(user_id,endpoint,p256dh,auth,device_hash,device_name,created_at)
    VALUES(?,?,?,?,?,?,unixepoch()) ON CONFLICT(device_hash) DO UPDATE SET endpoint=excluded.endpoint,p256dh=excluded.p256dh,
    auth=excluded.auth,device_name=excluded.device_name,failure_count=0 WHERE user_id=excluded.user_id`, u.uid, endpoint, point, auth, hash, pushName(a["device_name"]))
			u.updateSetting("push_notifications", row{"enabled": 1})
		case "remove", "rename", "test":
			id := asID(a["id"])
			device := u.owned("push_subscriptions", id)
			switch action {
			case "remove":
				u.exec("DELETE FROM push_subscriptions WHERE user_id=? AND id=?", u.uid, id)
				if hash == device["device_hash"] {
					cookie = "-"
					hash = ""
				}
			case "rename":
				u.edit("push_subscriptions", row{"device_name": pushName(a["device_name"])}, "id=? AND user_id=?", id, u.uid)
			case "test":
				if int64(integer(device["last_attempt_at"])) > time.Now().Unix()-60 {
					fail(fault(429, "rate_limit", "Wait one minute before testing again."))
				}
				testing = id
				u.exec("UPDATE push_subscriptions SET last_attempt_at=unixepoch() WHERE user_id=? AND id=?", u.uid, id)
			}
		default:
			fail(invalid("Invalid Web Push action."))
		}
		devices := []row{}
		settings := row{"enabled": 0, "show_details": 0}
		if !privacy {
			devices = u.rows("SELECT id,device_name,device_hash,created_at,last_used_at,last_status FROM push_subscriptions WHERE user_id=? ORDER BY created_at,id", u.uid)
			for _, d := range devices {
				d["current"] = d["device_hash"] == hash
				delete(d, "device_hash")
			}
			settings = merge(settings, pick(u.ownedSetting("push_notifications"), "enabled", "show_details"))
		}
		result = row{"public_key": u.vapid()["public_key"], "devices": devices, "settings": settings}
	})
	if cookie == "-" {
		p.setCookie("wallos_push_device", "", -1, true)
	} else if cookie != "" {
		p.setCookie("wallos_push_device", cookie, 365*86400, true)
	}
	if testing > 0 && !p.app.pushOne(p.ctx, p.uid, testing, "test", row{}, p.lang) {
		fail(fault(502, "push_failed", p.t("webpush_test_failed", "Push provider did not accept the notification.")))
	}
	p.success(result)
}

func sendPush(ctx context.Context, client webpush.HTTPClient, device, keys row, subject string, payload row) int {
	endpoint, point, auth := str(device["endpoint"]), str(device["p256dh"]), str(device["auth"])
	priv := vapidSecret(keys)
	if !validPushEndpoint(endpoint) || !validPushKeys(point, auth) || priv == "" {
		return 0
	}
	resp, e := webpush.SendNotificationWithContext(ctx, []byte(compact(payload)), &webpush.Subscription{Endpoint: endpoint, Keys: webpush.Keys{P256dh: point, Auth: auth}}, &webpush.Options{
		HTTPClient: client, TTL: 86400, Subscriber: subject, VAPIDPublicKey: str(keys["public_key"]), VAPIDPrivateKey: priv})
	if e != nil {
		return 0
	}
	resp.Body.Close()
	return resp.StatusCode
}

func (app *application) pushOne(ctx context.Context, uid, id int, kind string, sub row, lang string) bool {
	return app.pushVia(ctx, destinations{}.client(15*time.Second), uid, id, kind, sub, lang)
}

func (app *application) pushVia(ctx context.Context, client webpush.HTTPClient, uid, id int, kind string, sub row, lang string) bool {
	day, key := str(sub["next_payment"]), "webpush_reminder_body"
	switch kind {
	case "test":
		day = time.Now().UTC().Format("2006-01-02-15-04")
		key = "test_notification"
	case "cancellation":
		day = str(sub["cancellation_date"])
		key = "webpush_cancellation_body"
	}
	event := kind + ":" + str(integer(sub["id"])) + ":" + day
	var device, keys row
	var delivered bool
	subject := app.publicURL
	body := tr(lang, key)
	fail(app.db.with(ctx, uid, true, func(u *unit) {
		setting := u.ownedSetting("push_notifications")
		if kind != "test" && !truth(setting["enabled"]) {
			return
		}
		current := u.one(`SELECT d.* FROM push_subscriptions d JOIN user a ON a.id=d.user_id
   WHERE d.id=? AND d.user_id=? AND a.account_status='active'`, id, uid)
		if current == nil {
			return
		}
		u.exec(`INSERT INTO push_delivery_claims(device_id,event_key,claimed_at) VALUES(?,?,unixepoch())
   ON CONFLICT(device_id,event_key) DO UPDATE SET claimed_at=excluded.claimed_at, attempts=attempts+1
   WHERE delivered_at IS NULL AND attempts<3 AND claimed_at<=unixepoch()-300`, id, event)
		if integer(u.val("SELECT changes()")) != 1 {
			delivered = kind != "test" && u.val("SELECT delivered_at FROM push_delivery_claims WHERE device_id=? AND event_key=?", id, event) != nil
			return
		}
		if kind != "test" && truth(setting["show_details"]) {
			name := []rune(decoded(sub["name"]))
			body += " " + string(name[:min(100, len(name))]) + " · " + day
		}
		device = current
		keys = u.vapid()
		if subject == "" {
			subject = str(u.val("SELECT server_url FROM admin LIMIT 1"))
		}
		if !strings.HasPrefix(subject, "https://") || !webURL(subject) {
			subject = "https://wallosapp.com"
		}
	}))
	if device == nil {
		return delivered
	}
	status := sendPush(ctx, client, device, keys, subject, row{"title": "Wallos", "body": body, "url": "index.php", "tag": "wallos-" + kind + "-" + str(integer(sub["id"]))})
	ok := status >= 200 && status < 300
	fail(app.db.with(ctx, uid, true, func(u *unit) {
		if status == 404 || status == 410 {
			u.exec("DELETE FROM push_subscriptions WHERE id=? AND user_id=? AND endpoint=?", id, uid, device["endpoint"])
			return
		}
		if ok {
			u.exec("UPDATE push_delivery_claims SET delivered_at=unixepoch() WHERE device_id=? AND event_key=?", id, event)
			u.exec("UPDATE push_subscriptions SET last_attempt_at=unixepoch(),last_used_at=unixepoch(),last_status=?,failure_count=0 WHERE id=? AND user_id=? AND endpoint=?", status, id, uid, device["endpoint"])
		} else {
			u.exec("UPDATE push_subscriptions SET last_attempt_at=unixepoch(),last_status=?,failure_count=failure_count+1 WHERE id=? AND user_id=? AND endpoint=?", status, id, uid, device["endpoint"])
		}
	}))
	return ok
}
