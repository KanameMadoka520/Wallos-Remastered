package main

import (
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

func TestClientRegistration(t *testing.T) {
	d := freshDB(t)
	app := &application{db: d, root: t.TempDir()}
	c := &appClient{t: t, app: app}
	options := func(new, open bool) {
		t.Helper()
		v := c.get("users/login_options")
		if v["no_users"] != new || v["registration"] != open {
			t.Fatalf("bad setup or registration status (new=%v open=%v)", v["no_users"], v["registration"])
		}
	}
	options(true, true)
	newUser := func(name string) row {
		pass := randomHex(12)
		return row{"username": name, "password": pass, "confirm_password": pass, "email": name + "@example.invalid", "main_currency": "CNY", "language": "zh_cn"}
	}
	first := newUser("first")
	bad := merge(first, row{"main_currency": "NOTACURRENCY"})
	c.request("POST", "users/register", bad, "", 400)
	options(true, true)
	c.post("users/register", first)
	options(false, false)
	second := newUser("second")
	c.request("POST", "users/register", second, "", 403)
	if e := d.with(t.Context(), 1, true, func(u *unit) {
		if str(u.val("SELECT c.code FROM user u JOIN currencies c ON c.user_id=u.id AND c.id=u.main_currency WHERE u.id=1")) != "CNY" {
			t.Fatal("wrong currency")
		}
		if !truth(u.ownedSetting("settings")["remove_background"]) {
			t.Fatal("new-account logo processing default")
		}
		u.exec("UPDATE admin SET registrations_open=1,invite_only_registration=1,require_email_verification=1,max_users=3")
		u.exec("INSERT INTO invite_codes(code,max_uses) VALUES('private-fixture',1)")
	}); e != nil {
		t.Fatal(e)
	}
	options(false, true)
	c.request("POST", "users/register", second, "", 400)
	second["invite_code"] = "private-fixture"
	if !truth(c.post("users/register", second)["require_validation"]) {
		t.Fatal("required verification was bypassed")
	}
	c.request("POST", "users/login", pick(second, "username", "password"), "", 403)
	c.request("POST", "users/register", merge(newUser("third"), row{"invite_code": "private-fixture"}), "", 400)
	var token string
	if e := d.read.QueryRow("SELECT token FROM email_verification WHERE user_id=2").Scan(&token); e != nil {
		t.Fatal(e)
	}
	verify := func(valid bool) {
		req := httptest.NewRequest(http.MethodGet, "http://localhost/verifyemail.php?token="+token+"&email=second@example.invalid", nil)
		w := httptest.NewRecorder()
		app.ServeHTTP(w, req)
		if w.Header().Get("Location") != "/login.php?validated="+str(valid) {
			t.Fatal("unexpected verification response", w.Code)
		}
	}
	verify(true)
	verify(false)
	device := str(c.post("users/login", pick(second, "username", "password"))["api_key"])
	c.request("GET", "users/get_user", nil, device, 200)
	if e := d.with(t.Context(), 1, true, func(u *unit) {
		u.eraseAccount(2)
		u.exec("UPDATE admin SET invite_only_registration=0,require_email_verification=0")
	}); e != nil {
		t.Fatal(e)
	}
	c.post("users/register", newUser("third"))
	var uid int
	if e := d.read.QueryRow("SELECT id FROM user WHERE username='third'").Scan(&uid); e != nil || uid != 3 {
		t.Fatal("deleted user id reused")
	}
	c.request("GET", "users/get_user", nil, device, 401)
	if e := integrity(t.Context(), d.read); e != nil {
		t.Fatal(e)
	}
}

func TestRememberExpiry(t *testing.T) {
	c := apiFixture(t)
	app := c.app
	// Expired session cookies alone cannot authenticate a protected endpoint.
	_, e := app.db.write.Exec("UPDATE web_sessions SET expires_at=? WHERE user_id=1", time.Now().Unix()-10)
	if e != nil {
		t.Fatal(e)
	}
	r := httptest.NewRequest("GET", "http://localhost/endpoints/subscriptions/get.php", nil)
	r.AddCookie(&http.Cookie{Name: "PHPSESSID", Value: "wallos-upstream-owner"})
	w := httptest.NewRecorder()
	app.ServeHTTP(w, r)
	if w.Code != 401 {
		t.Fatal("expired session accepted", w.Code)
	}
}
