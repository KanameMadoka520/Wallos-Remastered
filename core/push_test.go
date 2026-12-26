package main

import (
	"bytes"
	"crypto/ecdsa"
	"crypto/x509"
	"encoding/pem"
	"io"
	"net/http"
	"strings"
	"testing"
)

// Exercise the actual sender, stopping at the HTTP boundary. Never contact
// a push vendor, including when a test runs inside the offline image build.
type pushRecorder struct {
	t             *testing.T
	calls, status int
}

func (p *pushRecorder) Do(r *http.Request) (*http.Response, error) {
	p.calls++
	b, e := io.ReadAll(r.Body)
	r.Body.Close()
	if e != nil || len(b) < 100 || bytes.Contains(b, []byte("private fixture")) || !strings.HasPrefix(r.Header.Get("Authorization"), "vapid t=") || r.Header.Get("TTL") != "86400" || r.Header.Get("Content-Encoding") != "aes128gcm" || r.URL.Hostname() != "fcm.googleapis.com" {
		p.t.Fatal("incorrect push request")
	}
	return &http.Response{StatusCode: p.status, Body: http.NoBody}, nil
}

func TestWebPushDelivery(t *testing.T) {
	c := apiFixture(t)
	d, ctx := c.app.db, t.Context()
	tx := func(fn func(u *unit)) {
		t.Helper()
		if e := d.with(ctx, 1, true, fn); e != nil {
			t.Fatal(e)
		}
	}
	var id int
	tx(func(u *unit) {
		keys := u.vapid()
		if vapidSecret(keys) == "" || vapidSecret(u.vapid()) != vapidSecret(keys) {
			t.Fatal("VAPID identity not persistent")
		}
		block, _ := pem.Decode([]byte(str(keys["private_key"])))
		key, e := x509.ParsePKCS8PrivateKey(block.Bytes)
		if e != nil {
			t.Fatal(e)
		}
		legacy, e := x509.MarshalECPrivateKey(key.(*ecdsa.PrivateKey))
		if e != nil {
			t.Fatal(e)
		}
		u.exec("UPDATE push_vapid SET private_key=? WHERE id=1", string(pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: legacy})))
		if vapidSecret(u.vapid()) != vapidSecret(keys) {
			t.Fatal("unsupported legacy VAPID key")
		}
		u.updateSetting("push_notifications", row{"enabled": 1, "show_details": 1})
		id = u.insert("push_subscriptions", row{"endpoint": "https://fcm.googleapis.com/fcm/send/fixture", "user_id": 1, "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "auth": "BTBZMqHH6r4Tts7J_aSIgg", "device_hash": hashText("device"), "created_at": u.now.Unix()})
	})
	fake := &pushRecorder{t: t, status: 201}
	sub := row{"name": "private fixture", "id": 9, "next_payment": "2027-01-02", "cancellation_date": "2027-01-02"}
	send := func(uid int, kind string) bool { return c.app.pushVia(ctx, fake, uid, id, kind, sub, "en") }
	if send(2, "renewal") || fake.calls != 0 {
		t.Fatal("other user device")
	}
	if !send(1, "renewal") || !send(1, "renewal") || fake.calls != 1 {
		t.Fatal("duplicate reminder")
	}
	fake.status = 503
	if send(1, "cancellation") || send(1, "cancellation") || fake.calls != 2 {
		t.Fatal("backoff")
	}
	advance := func() { tx(func(u *unit) { u.exec("UPDATE push_delivery_claims SET claimed_at=claimed_at-301") }) }
	for i := 0; i < 3; i++ {
		advance()
		if send(1, "cancellation") {
			t.Fatal("error not reported")
		}
	}
	if fake.calls != 4 {
		t.Fatal("retry budget")
	}
	advance()
	if !send(1, "renewal") || fake.calls != 4 {
		t.Fatal("delivered claim repeated")
	}
	fake.status = 410
	sub["next_payment"] = "2027-02-02"
	if send(1, "renewal") || fake.calls != 5 {
		t.Fatal("vendor expiration")
	}
	tx(func(u *unit) {
		if u.val("SELECT 1 FROM push_subscriptions WHERE id=?", id) != nil || u.val("SELECT 1 FROM push_delivery_claims WHERE device_id=?", id) != nil {
			t.Fatal("expired device retained")
		}
	})
}
