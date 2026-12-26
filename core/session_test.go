package main

import (
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"
)

func TestSessionLifetime(t *testing.T) {
	c := apiFixture(t)
	for _, remember := range []bool{false, true} {
		input := url.Values{"username": {str(c.creds["username"])}, "password": {str(c.creds["password"])}}
		if remember {
			input.Set("remember", "on")
		}
		req := httptest.NewRequest("POST", "https://wallos.test/login.php", strings.NewReader(input.Encode()))
		req.Header.Set("Origin", "https://wallos.test")
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		w := httptest.NewRecorder()
		c.app.ServeHTTP(w, req)
		var sid, keep *http.Cookie
		for _, cookie := range w.Result().Cookies() {
			if cookie.Name == "PHPSESSID" {
				sid = cookie
			}
			if cookie.Name == "wallos_login" && cookie.MaxAge > 0 {
				keep = cookie
			}
		}
		if sid == nil || !sid.HttpOnly || !sid.Secure || (sid.MaxAge > 0) != remember || (keep != nil) != remember {
			t.Fatalf("incorrect remember policy, login code %d, remember %t", w.Code, remember)
		}
		var csrf string
		err := c.app.db.write.QueryRow("UPDATE web_sessions SET created_at=unixepoch()-7200 WHERE digest=? RETURNING csrf", hashText(sid.Value)).Scan(&csrf)
		if err != nil {
			t.Fatal(err)
		}
		post := func(origin, token string, want int) {
			t.Helper()
			r := httptest.NewRequest("POST", "https://wallos.test/endpoints/user/calendar_token.php", strings.NewReader("action=revoke"))
			r.AddCookie(sid)
			r.Header.Set("X-CSRF-Token", token)
			r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
			r.Header.Set("Origin", origin)
			rec := httptest.NewRecorder()
			c.app.ServeHTTP(rec, r)
			if rec.Code != want {
				t.Fatalf("got %d want %d", rec.Code, want)
			}
		}
		post("https://wallos.test", csrf, 200)
		post("https://wallos.test", "stale", 400)
		post("https://foreign.invalid", csrf, 403)
		post("https://wallos.test", csrf, 200)
		if _, e := c.app.db.write.Exec("UPDATE user SET session_version=lower(hex(randomblob(16))) WHERE id=1"); e != nil {
			t.Fatal(e)
		}
		post("https://wallos.test", csrf, 401)
	}
}

func TestPrivateAndMissingPaths(t *testing.T) {
	c := apiFixture(t)
	var initial int
	if e := c.app.db.read.QueryRow("SELECT count(*) FROM request_logs").Scan(&initial); e != nil {
		t.Fatal(e)
	}
	for _, path := range []string{"/db/wallos.db", "/backups/archive.zip", "/scripts/missing.js", "/images/missing.png", "/core/schema/baseline.sql", "/.env", "/endpoints/unknown", "/favicon.ico", "/images/uploads/logos/subscription-media/example.jpg"} {
		req := httptest.NewRequest("GET", "https://wallos.test"+path, nil)
		rec := httptest.NewRecorder()
		c.app.ServeHTTP(rec, req)
		if rec.Code != 404 || rec.Header().Get("Location") != "" || rec.Header().Get("Set-Cookie") != "" {
			t.Error(path, rec.Code)
		}
	}
	var n int
	if err := c.app.db.read.QueryRow("SELECT count(*) FROM request_logs").Scan(&n); err != nil || n != initial {
		t.Fatal("missing files must not create log writes", n, err)
	}
	for _, path := range []string{"/subscriptions", "/subscriptions.php", "/agent.php", "/"} {
		req := httptest.NewRequest("GET", "https://wallos.test"+path, nil)
		rec := httptest.NewRecorder()
		c.app.ServeHTTP(rec, req)
		if rec.Code != 303 || rec.Header().Get("Location") != "/login.php" {
			t.Error(path, rec.Code)
		}
	}
}

func TestReadinessContract(t *testing.T) {
	d := freshDB(t)
	app := &application{db: d}
	check := func(expected int, word string) {
		t.Helper()
		for _, path := range []string{"/health", "/health.php"} {
			rec := httptest.NewRecorder()
			app.ServeHTTP(rec, httptest.NewRequest("GET", path, nil))
			if rec.Code != expected || path == "/health.php" && rec.Body.String() != word || path == "/health" && !strings.Contains(rec.Body.String(), `"ok":`+str(expected == 200)) {
				t.Fatal(path, rec.Code, rec.Body.String())
			}
		}
	}
	check(200, "OK")
	d.unavailable.Store(true)
	check(503, "NOT_READY")
	d.unavailable.Store(false)
	if _, e := d.write.Exec("UPDATE cycles SET days=999 WHERE id=5"); e != nil {
		t.Fatal(e)
	}
	check(503, "NOT_READY")
	if _, e := d.write.Exec("UPDATE cycles SET days=0 WHERE id=5;DROP INDEX idx_subscriptions_user_notify_inactive"); e != nil {
		t.Fatal(e)
	}
	if verifyStructure(t.Context(), d.read, true) == nil {
		t.Fatal("missing index accepted")
	}
}

func TestAccountTrashDoesNotRestoreAccess(t *testing.T) {
	c := apiFixture(t)
	d, ctx := c.app.db, t.Context()
	var key string
	if e := d.with(ctx, 2, true, func(u *unit) {
		key = str(u.createKey("independent client", []string{"subscriptions:read"}, 1)["token"])
		u.exec("UPDATE user SET api_key=? WHERE id=2", randomHex(24))
		u.exec("INSERT INTO calendar_tokens VALUES(2,?,unixepoch())", hashText(randomHex(32)))
		u.exec("INSERT INTO push_subscriptions(user_id,endpoint,p256dh,auth,device_hash,created_at) VALUES(2,?,'test','test',?,unixepoch())", "https://fcm.googleapis.com/fcm/send/fixture", hashText(randomHex(32)))
		u.exec("INSERT INTO push_delivery_claims(device_id,event_key,claimed_at) SELECT id,'test',unixepoch() FROM push_subscriptions WHERE user_id=2")
	}); e != nil {
		t.Fatal(e)
	}
	valid := func(token string) bool {
		k, e := d.authenticateAgent(ctx, "Bearer "+token, "127.0.0.1")
		return e == nil && k != nil
	}
	if !valid(key) {
		t.Fatal("missing initial grant")
	}
	c.post("admin/delete_user", row{"userId": 2, "current_password": c.creds["password"]})
	for _, restore := range []bool{false, true} {
		if restore {
			if _, e := d.write.Exec("UPDATE user SET account_status='active' WHERE id=2"); e != nil {
				t.Fatal(e)
			}
		}
		if valid(key) || !valid(str(c.agent["token"])) {
			t.Fatal("incorrect grant after account lifecycle change", restore)
		}
		if e := d.with(ctx, 1, false, func(u *unit) {
			for _, table := range []string{"calendar_tokens", "push_subscriptions", "web_sessions", "app_access", "app_calendars"} {
				if u.val("SELECT 1 FROM "+ident(table)+" WHERE user_id=2") != nil {
					t.Errorf("remaining %s after restore=%v", table, restore)
				}
			}
			if u.val("SELECT 1 FROM push_delivery_claims") != nil || u.val("SELECT 1 FROM agent_keys WHERE user_id=2 AND revoked_at IS NOT NULL") == nil || u.val("SELECT api_key FROM user WHERE id=2") != nil {
				t.Error("old token or push claim survived account trash")
			}
		}); e != nil {
			t.Fatal(e)
		}
	}
}

func TestVerifyRequiresCompleteSafeguards(t *testing.T) {
	d := freshDB(t)
	if _, e := d.write.Exec("DROP TRIGGER native_account_trash; CREATE TRIGGER native_account_trash AFTER UPDATE ON user BEGIN SELECT 1; END"); e != nil {
		t.Fatal(e)
	}
	if verifyStructure(t.Context(), d.read, true) == nil {
		t.Fatal("accepted a different trigger with a valid name")
	}
	if _, e := d.write.Exec("DROP TRIGGER native_account_trash"); e != nil {
		t.Fatal(e)
	}
	if verifyStructure(t.Context(), d.read, true) == nil {
		t.Fatal("accepted missing safeguard")
	}
}
