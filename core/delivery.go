package main

import (
	"context"
	"encoding/json"
	"net/http"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"time"
)

type noticeMessage struct {
	title, text  string
	recipients   []string
	vars         row
	cancellation bool
}

func customHeaders(raw string) (http.Header, bool) {
	h := http.Header{}
	if strings.TrimSpace(raw) == "" {
		return h, true
	}
	if len(raw) > 64<<10 {
		return nil, false
	}
	set := func(name, value string) bool {
		name = http.CanonicalHeaderKey(strings.TrimSpace(name))
		value = strings.TrimSpace(value)
		if name == "" || strings.ContainsAny(name, "\r\n: \t") || !simpleValue(value, 16384) || len(h) >= 64 {
			return false
		}
		if slices.Contains([]string{"Host", "Connection", "Content-Length", "Transfer-Encoding", "Proxy-Authorization", "Proxy-Connection", "Upgrade", "Trailer", "Te", "Expect", "Forwarded", "X-Forwarded-For"}, name) {
			return false
		}
		h.Add(name, value)
		return true
	}
	line := func(s string) bool { k, v, ok := strings.Cut(s, ":"); return ok && set(k, v) }
	if x, e := readJSON([]byte(raw)); e == nil {
		switch val := x.(type) {
		case row:
			for name, v := range val {
				if obj(v) != nil || array(v) != nil || v == nil || !set(name, str(v)) {
					return nil, false
				}
			}
		case []any:
			for _, v := range val {
				if !line(str(v)) {
					return nil, false
				}
			}
		default:
			return nil, false
		}
	} else {
		for _, s := range strings.Split(strings.ReplaceAll(raw, "\r\n", "\n"), "\n") {
			if trimmed(s) != "" && !line(s) {
				return nil, false
			}
		}
	}
	return h, true
}

var placeholderRE = regexp.MustCompile(`\{\{([a-z_]+)\}\}`)

func renderWebhook(payload string, values row) string {
	isJSON := strings.HasPrefix(trimmed(payload), "{") || strings.HasPrefix(trimmed(payload), "[")
	return placeholderRE.ReplaceAllStringFunc(payload, func(token string) string {
		val, ok := values[token[2:len(token)-2]]
		if !ok {
			return token
		}
		v := str(val)
		if isJSON {
			quoted := compact(v)
			return quoted[1 : len(quoted)-1]
		}
		return v
	})
}

var sctpPattern = regexp.MustCompile(`^sctp([0-9]+)t`)

func deliverNotice(ctx context.Context, d destinations, kind string, cfg row, m noticeMessage) bool {
	if !validNotice(kind, cfg, d) {
		return false
	}
	if kind == "email" {
		return sendMail(ctx, d, cfg, m.recipients, m.title, m.text) == nil
	}
	field := func(key string) string { return trimmed(cfg[key]) }
	hdr := http.Header{}
	method, endpoint, data := "POST", "", ""
	var form = url.Values{}
	switch kind {
	case "telegram":
		endpoint = "https://api.telegram.org/bot" + field("bot_token") + "/sendMessage"
		data = compact(row{"chat_id": field("chat_id"), "text": m.text, "disable_web_page_preview": true})
	case "pushover":
		endpoint = "https://api.pushover.net/1/messages.json"
		form.Set("user", field("user_key"))
		form.Set("token", field("token"))
		form.Set("title", m.title)
		form.Set("message", m.text)
	case "pushplus":
		endpoint = "https://www.pushplus.plus/send"
		data = compact(row{"token": field("token"), "title": m.title, "content": m.text, "template": "txt"})
	case "serverchan":
		key := field("sendkey")
		endpoint = "https://sctapi.ftqq.com/" + key + ".send"
		if match := sctpPattern.FindStringSubmatch(key); match != nil {
			endpoint = "https://" + match[1] + ".push.ft07.com/send/" + key + ".send"
		}
		form.Set("text", m.title)
		form.Set("desp", m.text)
	case "ntfy":
		endpoint = strings.TrimRight(field("host"), "/") + "/" + field("topic")
		hdr, _ = customHeaders(field("headers"))
		if hdr.Get("Title") == "" {
			hdr.Set("Title", "Wallos")
		}
		data = m.text
	case "gotify":
		endpoint = strings.TrimRight(field("url"), "/") + "/message"
		hdr.Set("X-Gotify-Key", field("token"))
		data = compact(row{"message": m.text, "title": m.title, "priority": 5})
	case "discord":
		endpoint = field("webhook_url")
		data = compact(row{"content": m.text, "username": filled(cfg["bot_username"], "Wallos"), "avatar_url": field("bot_avatar_url"), "allowed_mentions": row{"parse": []string{}}})
	case "mattermost":
		endpoint = field("webhook_url")
		data = compact(row{"text": m.text, "username": filled(cfg["bot_username"], "Wallos"), "icon_emoji": field("bot_icon_emoji")})
	case "webhook":
		endpoint = field("url")
		method = filled(cfg["request_method"], "POST")
		hdr, _ = customHeaders(field("headers"))
		payload := field("payload")
		if m.cancellation {
			payload = filled(cfg["cancelation_payload"], payload)
		}
		if method != "GET" {
			if payload == "" {
				data = compact(merge(m.vars, row{"title": m.title, "message": m.text}))
			} else {
				data = renderWebhook(payload, m.vars)
			}
		}
	default:
		return false
	}
	if !d.permits(endpoint) {
		return false
	}
	if len(form) > 0 {
		data = form.Encode()
		hdr.Set("Content-Type", "application/x-www-form-urlencoded")
	}
	if data != "" && hdr.Get("Content-Type") == "" {
		if json.Valid([]byte(data)) {
			hdr.Set("Content-Type", "application/json")
		} else {
			hdr.Set("Content-Type", "text/plain; charset=utf-8")
		}
	}
	req, e := http.NewRequestWithContext(ctx, method, endpoint, strings.NewReader(data))
	if e != nil {
		return false
	}
	req.Header = hdr
	req.Header.Set("User-Agent", "Wallos/"+release)
	if truth(cfg["ignore_ssl"]) {
		// Compatibility option restricted to a single deployment-approved host
		// and port. Never available to shared credentials or redirected requests.
		if !d.specificHost(endpoint) {
			return false
		}
		d.allowSelfSigned = true
	}
	resp, e := d.client(15 * time.Second).Do(req)
	if e != nil {
		return false
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return false
	}
	// A few providers return 200 even when the API rejected the message.
	if kind == "telegram" || kind == "serverchan" || kind == "pushplus" || kind == "pushover" {
		b, e := readLimit(resp.Body, 65536)
		if e != nil {
			return false
		}
		var result row
		if e = json.Unmarshal(b, &result); e != nil {
			return false
		}
		switch kind {
		case "telegram":
			return truth(result["ok"])
		case "serverchan":
			return result["code"] != nil && integer(result["code"]) == 0 || result["errno"] != nil && integer(result["errno"]) == 0
		case "pushplus":
			return integer(result["code"]) == 200
		case "pushover":
			return integer(result["status"]) == 1
		}
	}
	return true
}
