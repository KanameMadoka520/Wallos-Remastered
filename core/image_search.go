package main

import (
	"context"
	"encoding/json"
	"net/url"
	"regexp"
	"strings"
	"sync"
	"time"
)

// Avoid charging a provider twice when a dialog reopens or concurrent requests
// ask the same question. Keys and queries are kept out of the cache index.
type imageQueryCache struct {
	mu    sync.Mutex
	items map[string]*imageBatch
}
type imageBatch struct {
	ready   chan struct{}
	expires time.Time
	results []row
	err     error
}

func (c *imageQueryCache) find(ctx context.Context, key string, fetch func() ([]row, error)) ([]row, error) {
	c.mu.Lock()
	now := time.Now()
	if c.items == nil {
		c.items = make(map[string]*imageBatch)
	}
	for k, e := range c.items {
		if now.After(e.expires) {
			delete(c.items, k)
		}
	}
	if cached := c.items[key]; cached != nil {
		c.mu.Unlock()
		select {
		case <-ctx.Done():
			return nil, ctx.Err()
		case <-cached.ready:
			return cached.results, cached.err
		}
	}
	if len(c.items) >= 256 {
		for k, entry := range c.items {
			select {
			case <-entry.ready:
				delete(c.items, k)
			default:
				continue
			}
			break
		}
	}
	if len(c.items) >= 256 {
		c.mu.Unlock()
		return nil, fault(429, "busy", "Please retry shortly.")
	}
	next := &imageBatch{ready: make(chan struct{}), expires: now.Add(10 * time.Minute)}
	c.items[key] = next
	c.mu.Unlock()
	next.results, next.err = fetch()
	c.mu.Lock()
	if next.err != nil {
		delete(c.items, key)
	}
	close(next.ready)
	c.mu.Unlock()
	return next.results, next.err
}

func imageAPIError() error {
	return fault(502, "image_search", "Could not fetch results. Check your SerpAPI account and quota.")
}

var imageKeyFormat = regexp.MustCompile("^[A-Za-z0-9_-]{20,256}$")

func (p *page) imageKey() string {
	var key string
	p.read(func(u *unit) { key = trimmed(u.ownedSetting("google_search")["api_key"]) })
	return key
}

func (p *page) googleSettings(action string) {
	p.privateGuard()
	switch action {
	case "set_google_search_key":
		value, ok := p.rowIn["api_key"].(string)
		key := strings.TrimSpace(value)
		if !ok || key != "" && (!imageKeyFormat.MatchString(key) || strings.HasPrefix(key, "wls_") || strings.HasPrefix(key, mobileKeyPrefix)) {
			fail(invalid("Expected a SerpAPI key or an empty string."))
		}
		p.write(func(u *unit) {
			if key == "" {
				u.exec("DELETE FROM google_search WHERE user_id=?", u.uid)
			} else {
				u.updateSetting("google_search", row{"api_key": key})
			}
		})
		p.success(row{"google_configured": key != "", "message": p.t("success")})
	case "get_search_settings":
		p.success(row{"google_configured": p.imageKey() != ""})
	case "get_search_usage":
		key := p.imageKey()
		if key == "" {
			fail(invalid("No SerpAPI key saved."))
		}
		b, e := (destinations{}).fetch(p.ctx, "https://serpapi.com/account?api_key="+url.QueryEscape(key), 512<<10)
		var usage row
		if e != nil || json.Unmarshal(b, &usage) != nil || usage["this_month_usage"] == nil {
			fail(imageAPIError())
		}
		p.success(row{"used": integer(usage["this_month_usage"]), "total": integer(usage["searches_per_month"]), "left": integer(usage["plan_searches_left"])})
	}
}

func parseGoogleImages(key string, data []byte) ([]row, error) {
	var response row
	if json.Unmarshal(data, &response) != nil || response["error"] != nil {
		return nil, imageAPIError()
	}
	results := []row{}
	seen := map[string]bool{}
	valid := func(link string) bool {
		return strings.HasPrefix(link, "https://") && len(link) <= 4096 && !strings.Contains(link, key) && webURL(link)
	}
	for _, item := range array(response["images_results"]) {
		r := obj(item)
		name := filled(r["original"], str(r["thumbnail"]))
		thumb := str(r["thumbnail"])
		if seen[name] || !valid(name) {
			continue
		}
		if !valid(thumb) {
			thumb = name
		}
		seen[name] = true
		results = append(results, row{"thumbnail": thumb, "image": name, "width": integer(r["original_width"]), "height": integer(r["original_height"]), "provider": "google"})
		if len(results) == 12 {
			break
		}
	}
	return results, nil
}

func (p *page) googleIcons(query string) []row {
	key := p.imageKey()
	if key == "" {
		fail(invalid("No SerpAPI key saved."))
	}
	id := hashText(compact([]any{p.uid, key, query}))
	items, err := p.app.searchCache.find(p.ctx, id, func() ([]row, error) {
		params := url.Values{"engine": {"google_images"}, "q": {query + " logo"}, "api_key": {key}, "safe": {"active"}, "imgar": {"w"}}
		b, e := (destinations{}).fetch(p.ctx, "https://serpapi.com/search.json?"+params.Encode(), 3<<20)
		if e != nil {
			return nil, imageAPIError()
		}
		return parseGoogleImages(key, b)
	})
	fail(err)
	return items
}
