package main

import (
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"testing"

	"golang.org/x/oauth2"
)

type appClient struct {
	t            *testing.T
	app          *application
	creds, agent row
	key          string
}

func apiFixture(t *testing.T) *appClient {
	t.Helper()
	d := freshDB(t)
	credentials, agent := seedAccounts(t, d)
	app := &application{db: d, root: t.TempDir(), files: map[string]assetFile{"/images/avatars/0.svg": {}}}
	if e := os.MkdirAll(filepath.Join(app.root, logoFolder), 0700); e != nil {
		t.Fatal(e)
	}
	c := &appClient{t: t, app: app, creds: credentials, agent: agent}
	c.key = str(c.post("users/login", pick(credentials, "username", "password"))["api_key"])
	return c
}
func (c *appClient) request(method, path string, data row, key string, code int) row {
	c.t.Helper()
	req := httptest.NewRequest(method, "http://localhost/api/"+path+".php", strings.NewReader(compact(data)))
	req.Header.Set("Content-Type", "application/json")
	if key != "" {
		req.Header.Set("Authorization", "Bearer "+key)
	}
	w := httptest.NewRecorder()
	c.app.ServeHTTP(w, req)
	var doc row
	e := json.Unmarshal(w.Body.Bytes(), &doc)
	if e != nil || w.Code != code || (w.Code == 200) != truth(doc["success"]) || w.Header().Get("Set-Cookie") != "" {
		c.t.Fatalf("route %s returned %d (want %d), error %s %s, parse %v", path, w.Code, code, doc["code"], doc["message"], e)
	}
	return doc
}
func (c *appClient) post(path string, a row) row {
	c.t.Helper()
	return c.request("POST", path, a, c.key, 200)
}
func (c *appClient) get(path string) row {
	c.t.Helper()
	return c.request("GET", path, nil, c.key, 200)
}
func TestAppSubscriptions(t *testing.T) {
	c := apiFixture(t)
	if trimmed(c.key) == "" {
		t.Fatal("missing device token")
	}
	for _, method := range []string{"status/version", "users/get_user", "settings/get_settings", "users/get_avatars", "categories/get_categories", "payment_methods/get_payment_methods", "folders/get_folders", "currencies/get_currencies", "household/get_household"} {
		c.get(method)
	}
	if c.get("users/get_calendar_token")["token"] != c.get("users/get_calendar_token")["token"] {
		t.Fatal("unstable calendar token")
	}
	c.post("users/set_budget", row{"monthly_budget": 300, "yearly_budget": 3600, "use_custom_period": 1, "budget_period_type": "semimonthly", "budget_period_anchor_date": "2024-01-01", "budget_period_second_day": 16, "period_budget": 80})
	c.post("settings/set_settings", row{"mobile_nav": 1, "dark_theme": 1})
	cat := c.post("categories/set_categories", row{"action": "add", "name": "Travel"})["categoryId"]
	folder := c.post("folders/set_folders", row{"action": "add", "name": "Work", "color": "#657799"})["folderId"]
	entry := merge(sampleSubscription(), row{"category_id": []any{100, cat}, "folder_id": folder, "auto_renew": false, "cancellation_date": "2024-02-01", "action": "add"})
	id := c.post("subscriptions/set_subscriptions", entry)["subscriptionId"]
	get := func() row {
		t.Helper()
		return obj(c.post("subscriptions/get_subscription", row{"id": id})["subscription"])
	}
	before := get()
	if before["name"] != entry["name"] || before["folder_id"] != folder || len(array(before["category_ids"])) != 2 {
		t.Fatal("client data did not round trip")
	}
	c.post("subscriptions/set_subscriptions", row{"action": "edit", "id": id, "price": "42", "expected_version": before["version"]})
	if number(get()["price"]) != 42 || len(array(get()["category_ids"])) != 2 {
		t.Fatal("lost fields after PATCH")
	}
	c.request("POST", "subscriptions/set_subscriptions", row{"action": "edit", "id": id, "price": "43", "expected_version": before["version"]}, c.key, 409)
	list := c.post("subscriptions/get_subscriptions", row{"category": str(cat)})
	if len(array(list["subscriptions"])) != 1 {
		t.Fatal("multi-category lookup")
	}
	price := c.post("subscriptions/get_monthly_cost", row{"month": 2, "year": 2024})
	if number(price["monthly_cost"]) != 42 {
		t.Fatalf("monthly %v", price)
	}
	cost := c.post("subscriptions/get_period_budget", row{"reference_date": "2024-02-16"})
	if number(cost["amount_needed_this_period"]) != 42 {
		t.Fatalf("period %v", cost)
	}
	c.post("subscriptions/mark_paid", row{"id": id})
	c.post("subscriptions/mark_paid", row{"id": id})
	if get()["paid_at"] == nil || get()["next_payment"] != "2024-01-31" {
		t.Fatal("mark moved schedule or missing")
	}
	c.post("subscriptions/unmark_paid", row{"id": id})
	if get()["paid_at"] != nil {
		t.Fatal("paid state did not revert")
	}
	c.post("subscriptions/renew", row{"id": id})
	c.post("subscriptions/bulk_edit", row{"ids": []any{id}, "action": "set_notify_days", "value": 5})
	copy := c.post("subscriptions/clone", row{"id": id})["subscriptionId"]
	if copy == id {
		t.Fatal("clone id")
	}
	c.post("subscriptions/bulk_edit", row{"ids": []any{id, copy}, "action": "delete"})
	if len(array(c.get("subscriptions/get_subscriptions")["subscriptions"])) != 0 {
		t.Fatal("trash not empty")
	}
	c.post("subscriptions/set_subscriptions", row{"action": "restore", "id": id})
	c.post("folders/set_folders", row{"action": "delete", "id": folder})
	if get()["folder_id"] != nil {
		t.Fatal("folder did not detach")
	}
}
func TestSeparateClientGrants(t *testing.T) {
	c := apiFixture(t)
	other := str(c.post("users/login", row{"username": "upstream-test-2", "password": c.creds["password"]})["api_key"])
	c.request("GET", "users/get_user", nil, str(c.agent["token"]), 401)
	c.request("GET", "admin/get_users", nil, other, 403)
	legacy := randomHex(24)
	if _, e := c.app.db.write.Exec("UPDATE user SET api_key=? WHERE id=2", legacy); e != nil {
		t.Fatal(e)
	}
	c.request("GET", "users/get_user", nil, other, 401)
	c.request("GET", "users/get_user", nil, legacy, 200)
	c.request("POST", "users/set_budget", row{"budget": 1}, legacy, 403)
	c.request("GET", "users/set_budget", nil, c.key, 405)
	c.request("GET", "users/get_user", nil, "", 401)
	before := c.key
	newKey := str(c.post("users/regenerate_api_key", row{"current_password": c.creds["password"]})["apiKey"])
	c.request("GET", "users/get_user", nil, before, 401)
	c.request("POST", "users/set_budget", row{"budget": 2}, newKey, 200)
	c.request("GET", "users/get_user", nil, "v2:"+hashText(newKey), 401)
}
func TestAppBrowserExchange(t *testing.T) {
	c := apiFixture(t)
	sid := obj(obj(c.creds["sessions"])["1"])
	browser := func(path string, data url.Values, cookie *http.Cookie) *http.Response {
		method := "GET"
		if data != nil {
			method = "POST"
		}
		req := httptest.NewRequest(method, "http://localhost/app_login.php"+path, strings.NewReader(data.Encode()))
		req.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		req.AddCookie(&http.Cookie{Name: "PHPSESSID", Value: str(sid["id"])})
		if cookie != nil {
			req.AddCookie(cookie)
		}
		w := httptest.NewRecorder()
		c.app.ServeHTTP(w, req)
		return w.Result()
	}
	for _, allow := range []bool{false, true} {
		verifier := oauth2.GenerateVerifier()
		init := browser("?challenge="+oauth2.S256ChallengeFromVerifier(verifier)+"&state=state123", nil, nil)
		if init.StatusCode != 200 || len(init.Cookies()) != 1 {
			t.Fatalf("consent page: %d", init.StatusCode)
		}
		var buf strings.Builder
		_, _ = io.Copy(&buf, init.Body)
		flow := regexp.MustCompile(`name="flow" value="(\w+)"`).FindStringSubmatch(buf.String())
		if len(flow) < 2 {
			t.Fatal("flow missing")
		}
		r := browser("", url.Values{"flow": {flow[1]}, "csrf_token": {str(sid["csrf"])}, "allow": {"1"}}, init.Cookies()[0])
		loc, e := r.Location()
		if e != nil || loc.Scheme != "wallos" || loc.Host != "auth" || loc.Query().Get("state") != "state123" {
			t.Fatal("callback")
		}
		code := loc.Query().Get("code")
		if allow {
			c.post("users/app_token", row{"code": code, "verifier": verifier})
		} else {
			c.request("POST", "users/app_token", row{"code": code, "verifier": oauth2.GenerateVerifier()}, "", 401)
		}
		c.request("POST", "users/app_token", row{"code": code, "verifier": verifier}, "", 401)
	}
}
