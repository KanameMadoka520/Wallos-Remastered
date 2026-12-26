package main

import (
	"context"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
)

func TestAppServiceProfiles(t *testing.T) {
	c := apiFixture(t)
	secret := randomHex(24)
	providers := []any{row{"ai_type": "chatgpt", "api_key": secret, "model": "example-a"}, row{"ai_type": "ollama", "ollama_host": "https://example.test", "model": "example-b"}}
	save := row{"ai_enabled": true, "providers": providers, "active_provider": 1, "ai_run_schedule": "weekly"}
	ids := array(c.post("ai/set_ai_settings", save)["provider_ids"])
	if len(ids) != 2 {
		t.Fatal("missing provider ids")
	}
	rows := array(c.get("ai/get_ai")["providers"])
	if len(rows) != 2 || strings.Contains(compact(rows), secret) || !truth(obj(rows[1])["is_active"]) || obj(rows[0])["api_key"] != "********" {
		t.Fatal("wrong active or masked key")
	}
	save["providers"] = rows
	save["active_provider"] = 0
	c.post("ai/set_ai_settings", save)
	if !truth(obj(array(c.get("ai/get_ai")["providers"])[0])["is_active"]) {
		t.Fatal("switch failed")
	}
	other := str(c.post("users/login", row{"username": "upstream-test-2", "password": c.creds["password"]})["api_key"])
	c.request("POST", "ai/set_ai_settings", save, other, 404)
	obj(rows[1])["id"] = ids[0]
	c.request("POST", "ai/set_ai_settings", save, c.key, 400)
	if len(array(c.get("ai/get_ai")["providers"])) != 2 {
		t.Fatal("could not roll back")
	}
	c.request("POST", "ai/get_models", row{"api_key": c.key}, "", 401)
	c.request("POST", "ai/get_models", row{"api_key": c.key, "type": "chatgpt"}, c.key, 400)
	c.post("ai/set_ai_settings", row{"providers": []row{}})
	if len(array(c.get("ai/get_ai")["providers"])) != 0 {
		t.Fatal("provider not removed")
	}
}
func TestAppServicePreferences(t *testing.T) {
	c := apiFixture(t)
	secret := randomHex(24)
	c.post("notifications/set_notification_settings", row{"channel": "general", "days": 3})
	c.post("notifications/set_notification_settings", row{"channel": "push", "enabled": true})
	c.post("notifications/set_notification_settings", row{"channel": "telegram", "bot_token": "123:" + secret, "chat_id": "999", "enabled": true})
	c.post("notifications/set_notification_settings", row{"channel": "telegram", "enabled": false})
	r := obj(c.get("notifications/get_notification_settings")["notification_settings"])
	if integer(r["days"]) != 3 || truth(obj(r["telegram_notifications"])["enabled"]) || !truth(obj(r["push_notifications"])["enabled"]) || strings.Contains(compact(r), secret) {
		t.Fatal("incorrect notification settings")
	}
	c.post("fixer/set_fixer", row{"provider": 2})
	if integer(obj(c.get("fixer/get_fixer")["fixer"])["provider"]) != 2 {
		t.Fatal("missing currency provider")
	}
	c.request("POST", "logos/set_google_search_key", row{"api_key": c.key}, "", 401)
	c.post("logos/set_google_search_key", row{"api_key": secret})
	response := c.get("logos/get_search_settings")
	if !truth(response["google_configured"]) || strings.Contains(compact(response), secret) {
		t.Fatal("key disclosure")
	}
	c.post("logos/set_google_search_key", row{"api_key": ""})
	c.request("POST", "logos/search_logos", row{"source": "google", "search": "example"}, c.key, 400)
	c.request("POST", "logos/search_logos", row{"source": "unknown", "search": "example"}, c.key, 400)
}
func TestPaidImageSearchCaching(t *testing.T) {
	key := randomHex(32)
	raw := row{"images_results": []row{{"thumbnail": "https://media.example/icon.png"}, {"original": "https://media.example/icon.png"}, {"original": "https://media.example/?key=" + key}, {"original": "data:text/plain,abc"}}}
	var calls atomic.Int32
	var c imageQueryCache
	var g sync.WaitGroup
	for range 24 {
		g.Go(func() {
			items, e := c.find(context.Background(), "same", func() ([]row, error) { calls.Add(1); return parseGoogleImages(key, []byte(compact(raw))) })
			if e != nil || len(items) != 1 || strings.Contains(compact(items), key) {
				t.Error("wrong results")
			}
		})
	}
	g.Wait()
	if calls.Load() != 1 {
		t.Fatal("charged more than once")
	}
}
