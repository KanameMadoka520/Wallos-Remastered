package main

import (
	"bytes"
	"context"
	"encoding/json"
	"net"
	"net/http"
	"net/url"
	"os"
	"slices"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"
)

func (u *unit) outbound() destinations {
	d := destinations{allowed: map[string]bool{}}
	a := u.one("SELECT local_webhook_notifications_allowlist AS hosts,allow_standard_users_local_webhooks AS global FROM admin LIMIT 1")
	if u.uid != 1 && !truth(a["global"]) {
		return d
	}
	hosts := str(a["hosts"])
	if raw, ok := os.LookupEnv("SSRF_ALLOWLIST"); ok {
		hosts = raw
	}
	for _, raw := range strings.FieldsFunc(hosts, func(r rune) bool { return r == ',' || r == ';' || unicode.IsSpace(r) }) {
		host, port, e := net.SplitHostPort(raw)
		if e == nil && integer(port) > 0 && integer(port) < 65536 {
			d.allowed[strings.ToLower(net.JoinHostPort(host, port))] = true
		}
	}
	return d
}
func (d destinations) permits(raw string) bool {
	if len(raw) > 4096 || !webURL(raw) {
		return false
	}
	u, e := url.Parse(raw)
	if e != nil || u.Fragment != "" {
		return false
	}
	port := u.Port()
	if port == "" {
		port = "443"
		if u.Scheme == "http" {
			port = "80"
		}
	}
	host := strings.ToLower(u.Hostname())
	if d.allowed[net.JoinHostPort(host, port)] {
		return true
	}
	if strings.HasSuffix(host, ".localhost") || host == "localhost" {
		return false
	}
	if ip := net.ParseIP(host); ip != nil {
		return ip.IsGlobalUnicast() && !ip.IsPrivate() && !ip.IsLoopback()
	}
	return true
}
func (u *unit) aiProfile(id any) row {
	if id == nil {
		return u.one("SELECT * FROM ai_settings WHERE user_id=? AND is_active=1 LIMIT 1", u.uid)
	}
	n := strictInt(id, 0, 1<<53-1)
	if n == 0 {
		return nil
	}
	return u.owned("ai_settings", n)
}
func simpleValue(raw any, limit int) bool {
	s, ok := raw.(string)
	return ok && utf8.ValidString(s) && len(s) <= limit && strings.IndexFunc(s, unicode.IsControl) == -1
}
func validProvider(config row, d destinations, model bool) error {
	provider := str(config["type"])
	if !slices.Contains([]string{"ollama", "openai-compatible", "chatgpt", "gemini", "openrouter"}, provider) || !simpleValue(config["api_key"], 8192) || model && (!simpleValue(config["model"], 512) || trimmed(config["model"]) == "") {
		return invalid("Invalid provider settings.")
	}
	if provider == "ollama" || provider == "openai-compatible" {
		base := str(config["url"])
		if !d.permits(base) || strings.ContainsAny(base, "?#") {
			return fault(400, "invalid_host", "Invalid or disallowed model host.")
		}
		if strings.HasPrefix(base, "http://") && trimmed(config["api_key"]) != "" {
			u, _ := url.Parse(base)
			if !d.allowed[strings.ToLower(net.JoinHostPort(u.Hostname(), filled(u.Port(), "80")))] {
				return invalid("Use HTTPS when sending credentials.")
			}
		}
	} else if trimmed(config["api_key"]) == "" {
		return fault(400, "invalid_api_key", "Enter a key for this provider.")
	}
	return nil
}
func providerConfig(a, old row, d destinations, model bool) row {
	for _, k := range []string{"ai_type", "type", "api_key", "ollama_host", "model", "ai_run_schedule", "profile_name"} {
		if v, ok := a[k]; ok && !simpleValue(v, 8192) {
			fail(invalid("Invalid provider setting."))
		}
	}
	provider := trimmed(coalesce(a["ai_type"], a["type"]))
	base := ""
	if provider == "ollama" || provider == "openai-compatible" {
		base = strings.TrimRight(trimmed(a["ollama_host"]), "/")
	}
	key := trimmed(a["api_key"])
	if key == "" && provider == old["type"] && base == strings.TrimRight(trimmed(old["url"]), "/") {
		key = str(old["api_key"])
	}
	if provider == "ollama" {
		key = ""
	}
	config := row{"type": provider, "url": base, "api_key": key, "model": trimmed(a["model"]), "enabled": integer(truth(a["ai_enabled"])), "run_schedule": filled(a["ai_run_schedule"], "manual"), "profile_name": trimmed(coalesce(a["profile_name"], old["profile_name"]))}
	if !slices.Contains([]string{"manual", "weekly", "monthly"}, str(config["run_schedule"])) || utf8.RuneCountInString(str(config["profile_name"])) > 80 {
		fail(invalid("Invalid schedule or profile name."))
	}
	if v := a["ai_enabled"]; v != nil && !slices.Contains([]string{"false", "true", "0", "1"}, str(v)) {
		fail(invalid("Invalid enabled flag."))
	}
	fail(validProvider(config, d, model))
	return config
}
func (p *page) saveAI() {
	a := p.rowIn
	action := filled(a["action"], "save")
	result := row{"message": p.t("success")}
	p.write(func(u *unit) {
		old := u.aiProfile(a["profile_id"])
		id := integer(old["id"])
		switch action {
		case "delete":
			if id == 0 {
				fail(invalid("Choose an existing provider."))
			}
			u.exec("DELETE FROM ai_settings WHERE id=? AND user_id=?", id, u.uid)
			id = 0
		case "save", "activate":
			if action == "save" {
				config := providerConfig(a, old, u.outbound(), true)
				id = u.save("ai_settings", id, config)
			} else if id == 0 {
				fail(invalid("Choose an existing provider."))
			}
			if action == "activate" || old == nil || truth(old["is_active"]) {
				u.exec("UPDATE ai_settings SET is_active=0 WHERE user_id=? AND is_active=1", u.uid)
				u.save("ai_settings", id, row{"is_active": 1})
			}
		default:
			fail(invalid("Invalid provider action."))
		}
		active := u.aiProfile(nil)
		if id == 0 {
			id = integer(active["id"])
		}
		result["profiles"] = u.publicProfiles()
		result["enabled"] = truth(active["enabled"])
		result["selected_id"] = id
	})
	p.success(result)
}
func (p *page) aiEndpoint() {
	p.privateGuard()
	switch p.path {
	case "endpoints/ai/save_settings":
		p.saveAI()
	case "endpoints/ai/fetch_models":
		var d destinations
		var config row
		p.read(func(u *unit) {
			d = u.outbound()
			config = providerConfig(p.rowIn, u.aiProfile(p.rowIn["profile_id"]), d, false)
		})
		p.success(row{"models": fetchModels(p.ctx, config, d)})
	case "endpoints/ai/delete_recommendation":
		p.write(func(u *unit) {
			id := asID(p.rowIn["id"])
			u.owned("ai_recommendations", id)
			u.exec("DELETE FROM ai_recommendations WHERE id=? AND user_id=?", id, u.uid)
		})
		p.success(row{"message": p.t("success")})
	case "endpoints/ai/generate_recommendations":
		p.generate()
	case "endpoints/ai/translate_categories":
		p.translateCategories()
	default:
		fail(missing("AI operation"))
	}
}
func providerError() error {
	return fault(502, "provider_error", "The model provider did not return a valid result.")
}
func modelRequest(ctx context.Context, config row, d destinations, prompt string) ([]byte, error) {
	if e := validProvider(config, d, prompt != ""); e != nil {
		return nil, e
	}
	typ, model, key := str(config["type"]), str(config["model"]), str(config["api_key"])
	base := strings.TrimRight(str(config["url"]), "/")
	switch typ {
	case "gemini":
		base = "https://generativelanguage.googleapis.com/v1beta"
	case "chatgpt":
		base = "https://api.openai.com/v1"
	case "openrouter":
		base = "https://openrouter.ai/api/v1"
	}
	endpoint, method := base+"/models", "GET"
	var body []byte
	if typ == "ollama" {
		endpoint = base + "/api/tags"
	}
	if prompt != "" {
		method = "POST"
		endpoint = base + "/chat/completions"
		payload := row{"model": model, "messages": []row{{"role": "user", "content": prompt}}, "stream": false}
		switch typ {
		case "gemini":
			endpoint = base + "/models/" + url.PathEscape(strings.TrimPrefix(model, "models/")) + ":generateContent"
			payload = row{"contents": []row{{"parts": []row{{"text": prompt}}}}}
		case "ollama":
			endpoint = base + "/api/generate"
			payload = row{"model": model, "prompt": prompt, "stream": false}
		}
		body = []byte(compact(payload))
	}
	req, e := http.NewRequestWithContext(ctx, method, endpoint, bytes.NewReader(body))
	if e != nil {
		return nil, providerError()
	}
	req.Header.Set("Accept", "application/json")
	req.Header.Set("Content-Type", "application/json")
	if key != "" {
		if typ == "gemini" {
			req.Header.Set("x-goog-api-key", key)
		} else {
			req.Header.Set("Authorization", "Bearer "+key)
		}
	}
	resp, e := d.client(60 * time.Second).Do(req)
	if e != nil {
		return nil, failedModel(resp)
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return nil, failedModel(resp)
	}
	data, e := readLimit(resp.Body, 2<<20)
	if e != nil || len(data) == 0 || key != "" && len(key) >= 8 && bytes.Contains(data, []byte(key)) {
		return nil, providerError()
	}
	return data, nil
}
func fetchModels(ctx context.Context, config row, d destinations) []row {
	data, e := modelRequest(ctx, config, d, "")
	fail(e)
	var result row
	fail(json.Unmarshal(data, &result))
	models := []row{}
	seen := map[string]bool{}
	for _, v := range array(coalesce(result["data"], result["models"])) {
		entry := obj(v)
		id := coalesce(entry["id"], entry["name"])
		label := coalesce(entry["displayName"], entry["name"], id)
		if !simpleValue(id, 512) || !simpleValue(label, 512) || trimmed(id) == "" || seen[str(id)] {
			continue
		}
		seen[str(id)] = true
		models = append(models, row{"id": strings.TrimPrefix(str(id), "models/"), "name": label})
		if len(models) == 4096 {
			break
		}
	}
	if len(models) == 0 {
		fail(providerError())
	}
	return models
}
