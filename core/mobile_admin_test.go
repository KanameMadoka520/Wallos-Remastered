package main

import (
	"archive/zip"
	"bytes"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestAppAdmin(t *testing.T) {
	c := apiFixture(t)
	secret := randomHex(24)
	password := str(c.creds["password"])
	c.app.managed = row{"ntfy_server": "https://example.test", "ntfy_headers": "Authorization: Bearer " + secret}
	c.app.oidcManaged = row{"client_secret": secret}
	info := c.get("admin/get_admin_settings")
	if strings.Contains(compact(info), secret) || obj(info["managed_fields"])["ntfy_headers"] != "WALLOS_NTFY_HEADERS" {
		t.Fatal("managed secret")
	}
	if strings.Contains(compact(c.get("admin/get_oidc_settings")), secret) {
		t.Fatal("OIDC secret")
	}
	c.post("admin/set_admin_settings", row{"max_users": 50, "telegram_bot_token": "123:" + secret, "ntfy_server": "https://example.org"})
	cfg := obj(c.get("admin/get_admin_settings")["admin_settings"])
	if integer(cfg["max_users"]) != 50 || cfg["telegram_bot_token"] != "********" || cfg["ntfy_server"] != "https://example.test" {
		t.Fatal("settings not applied")
	}
	c.request("POST", "admin/set_admin_settings", row{"max_users": 51, "local_webhook_notifications_allowlist": "*"}, c.key, 400)
	if integer(obj(c.get("admin/get_admin_settings")["admin_settings"])["max_users"]) != 50 {
		t.Fatal("settings rollback")
	}
	c.request("POST", "admin/add_user", row{}, c.key, 403)
	added := c.post("admin/add_user", row{"current_password": password, "username": "third", "email": "third@example.test", "password": "Fixture-A-Strong-pass-99"})
	id := integer(added["userId"])
	if id <= 2 || len(array(c.get("admin/get_users")["users"])) != 3 {
		t.Fatal("add user")
	}
	c.request("POST", "admin/delete_user", row{"userId": 1, "current_password": password}, c.key, 403)
	c.post("admin/delete_user", row{"userId": id, "current_password": password})
	if len(array(c.get("admin/get_users")["users"])) != 2 {
		t.Fatal("delete user")
	}
	var count int
	if e := c.app.db.read.QueryRow("SELECT count(*) FROM user WHERE id=? AND account_status='trashed'", id).Scan(&count); e != nil || count != 1 {
		t.Fatal("missing user from recycle bin")
	}
	c.request("POST", "admin/run_job", row{"job": "unknown"}, c.key, 400)
	c.post("admin/run_job", row{"job": "updatenextpayment"})
	c.post("admin/delete_unused_logos", row{})
	c.request("POST", "admin/backup", row{}, c.key, 403)
	c.request("POST", "admin/restore", row{}, c.key, 403)
	req := httptest.NewRequest("POST", "http://localhost/api/admin/backup.php", strings.NewReader(compact(row{"current_password": password})))
	req.Header.Set("Content-Type", "application/json")
	req.Header.Set("X-API-Key", c.key)
	w := httptest.NewRecorder()
	c.app.ServeHTTP(w, req)
	if _, e := zip.NewReader(bytes.NewReader(w.Body.Bytes()), int64(w.Body.Len())); e != nil || w.Code != 200 {
		t.Fatalf("invalid backup code %d, error %v", w.Code, e)
	}
}

func TestAdminCannotRetargetDeploymentSecret(t *testing.T) {
	c := apiFixture(t)
	c.app.managed = row{"smtp_password": randomHex(24)}
	c.request("POST", "admin/set_admin_settings", row{"smtp_address": "other.example.test", "smtp_port": 587, "smtp_username": "someone", "from_email": "new@example.test", "encryption": "tls", "smtp_password": "new"}, c.key, 400)
	c.request("POST", "admin/test_smtp", row{"smtp_address": "other.example.test", "smtp_port": 587, "smtp_username": "someone", "from_email": "new@example.test", "encryption": "tls", "smtp_password": "new"}, c.key, 400)
	c.app.managed = nil
	c.post("admin/set_admin_settings", row{"ntfy_server": "https://example.test", "ntfy_headers": "Authorization: Bearer " + randomHex(20)})
	c.request("POST", "admin/set_admin_settings", row{"ntfy_server": "https://other.example.test"}, c.key, 400)
	c.post("admin/set_admin_settings", row{"ntfy_server": "https://other.example.test", "clear_ntfy_headers": true})
}

func TestAdminIdentityProvider(t *testing.T) {
	c := apiFixture(t)
	secret := randomHex(24)
	c.post("admin/set_oidc_settings", row{"oidc_enabled": true, "name": "Mock", "client_id": "test", "client_secret": secret, "authorization_url": "https://provider.test/a", "token_url": "https://provider.test/t", "user_info_url": "https://provider.test/i", "redirect_url": "https://wallos.test/callback"})
	c.post("admin/set_disable_password_login", row{"disable": 1})
	cfg := c.get("admin/get_oidc_settings")
	if strings.Contains(compact(cfg), secret) || !truth(cfg["oidc_enabled"]) || !truth(obj(cfg["oidc_settings"])["password_login_disabled"]) {
		t.Fatal("invalid OIDC options")
	}
	c.request("POST", "admin/set_oidc_settings", row{"token_url": "https://another.test/t", "client_secret": "********"}, c.key, 400)
	c.post("admin/set_oidc_settings", row{"oidc_enabled": false})
}
