package main

import (
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/pquerna/otp/totp"
)

func TestClientTransferAndReferenceData(t *testing.T) {
	c := apiFixture(t)
	member := c.post("household/set_household", row{"action": "add", "name": "Travel"})["memberId"]
	method := c.post("payment_methods/set_payment_methods", row{"action": "add", "name": "Credit"})["paymentId"]
	money := c.post("currencies/set_currencies", row{"action": "add", "name": "Test", "symbol": "T", "code": "ABC", "rate": 5})["currencyId"]
	c.post("payment_methods/sort_payment_methods", row{"paymentMethodIds": []any{method, 100}})
	if obj(array(c.get("payment_methods/get_payment_methods")["payment_methods"])[0])["name"] != "Credit" {
		t.Fatal("method order")
	}
	c.request("POST", "household/set_household", row{"action": "edit", "memberId": 200, "name": "Other"}, c.key, 404)
	c.request("POST", "currencies/set_currencies", row{"action": "delete", "currencyId": 100}, c.key, 409)
	c.request("POST", "currencies/update_rates", row{"force": true}, c.key, 400)
	if _, e := c.app.db.write.Exec("INSERT INTO exchange_usage VALUES(1,40,120)"); e != nil {
		t.Fatal(e)
	}
	if integer(c.get("fixer/get_usage")["used"]) != 40 {
		t.Fatal("exchange usage")
	}
	c.post("subscriptions/set_subscriptions", merge(sampleSubscription(), row{"action": "add", "name": "Travel", "currency_id": money, "payment_method_id": method, "payer_user_id": member}))
	doc := obj(c.get("data/export_data")["data"])
	if doc["format"] != dataFormat || len(array(doc["subscriptions"])) != 1 {
		t.Fatal("bad export")
	}
	c.request("POST", "data/import_data", row{"data": merge(doc, row{"version": -1})}, c.key, 400)
	if len(array(c.get("subscriptions/get_subscriptions")["subscriptions"])) != 1 {
		t.Fatal("invalid import changed data")
	}
	obj(array(doc["subscriptions"])[0])["name"] = "Portable"
	c.post("data/import_data", row{"data": doc})
	got := obj(array(c.get("subscriptions/get_subscriptions")["subscriptions"])[0])
	if got["name"] != "Portable" || got["payer_user_name"] != "Travel" || got["payment_method_name"] != "Credit" {
		t.Fatal("lost reference or name")
	}
}

func TestClientIdentityLifecycle(t *testing.T) {
	c := apiFixture(t)
	c.post("users/set_profile", row{"firstname": "June & May", "main_currency": 102})
	if user := obj(c.get("users/get_user")["user"]); user["firstname"] != "June & May" || integer(user["main_currency"]) != 102 {
		t.Fatal("profile")
	}
	name := "sample.png"
	file := filepath.Join(c.app.root, avatarDir, name)
	if err := os.MkdirAll(filepath.Dir(file), 0700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(file, []byte("test-avatar"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, err := c.app.db.write.Exec("INSERT INTO uploaded_avatars(user_id,path) VALUES(1,?)", avatarDir+name); err != nil {
		t.Fatal(err)
	}
	c.post("users/set_profile", row{"avatar": avatarDir + name})
	c.request("POST", "users/delete_avatar", row{"avatar": name}, c.key, 409)
	c.post("users/set_profile", row{"avatar": "images/avatars/0.svg"})
	c.post("users/delete_avatar", row{"avatar": name})
	if _, e := os.Stat(file); !os.IsNotExist(e) {
		t.Fatal("removed avatar retained")
	}
	password := c.creds["password"]
	prior := str(c.request("POST", "users/login", pick(c.creds, "username", "password"), "", 200)["api_key"])
	otp := c.post("users/set_totp", row{"action": "generate"})
	code, e := totp.GenerateCode(str(otp["secret"]), time.Now())
	if e != nil {
		t.Fatal(e)
	}
	verify := row{"action": "verify", "totpSecret": otp["secret"], "totpCode": code}
	c.request("POST", "users/set_totp", verify, c.key, 403)
	codes := array(c.post("users/set_totp", merge(verify, row{"current_password": password}))["backupCodes"])
	if len(codes) != 10 {
		t.Fatal("backup codes")
	}
	c.request("GET", "users/get_user", nil, prior, 401)
	c.post("users/set_totp", row{"action": "disable", "totpCode": codes[0], "current_password": password})
	c.request("POST", "users/delete_account", row{"userId": 1, "current_password": password}, c.key, 403)
	other := str(c.request("POST", "users/login", row{"username": "upstream-test-2", "password": password}, "", 200)["api_key"])
	c.request("POST", "users/delete_account", row{"userId": 2, "current_password": password}, other, 200)
	c.request("GET", "users/get_user", nil, other, 401)
	c.post("users/logout", row{})
	c.request("GET", "users/get_user", nil, c.key, 401)
}

func TestClientChannelBoundaries(t *testing.T) {
	c := apiFixture(t)
	if _, err := c.app.db.write.Exec(`INSERT INTO ai_recommendations(id,user_id,type,title,description) VALUES(1,1,'test','test','test'),(2,2,'other','other','other')`); err != nil {
		t.Fatal(err)
	}
	c.request("POST", "ai/delete_recommendation", row{"id": 2}, c.key, 404)
	c.post("ai/delete_recommendation", row{"id": 1})
	c.request("GET", "logos/get_search_usage", nil, c.key, 400)
	c.request("GET", "payment_methods/search_icons", nil, c.key, 400)
	t.Setenv("no_proxy", "*")
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(200) }))
	defer srv.Close()
	t.Setenv("SSRF_ALLOWLIST", strings.TrimPrefix(srv.URL, "http://"))
	c.post("notifications/test_notification", row{"channel": "webhook", "url": srv.URL, "request_method": "POST"})
}
