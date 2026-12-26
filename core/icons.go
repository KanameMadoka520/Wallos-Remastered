package main

import (
	"cmp"
	"context"
	"encoding/json"
	"html"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"
)

type iconEntry struct{ Name, Slug string }
type iconCatalog struct {
	mu             sync.Mutex
	repo, index    string
	expires, retry time.Time
	list           []iconEntry
}

var iconSources = map[string]*iconCatalog{
	"selfhst":        {repo: "selfhst/icons", index: "index.json"},
	"dashboardicons": {repo: "homarr-labs/dashboard-icons", index: "tree.json"},
}
var iconSlug = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9_.-]{0,127}$`)

func iconLabel(s string) bool {
	return len(s) > 0 && len(s) <= 256 && utf8.ValidString(s) && strings.IndexFunc(s, unicode.IsControl) == -1
}
func (c *iconCatalog) base() string { return "https://raw.githubusercontent.com/" + c.repo + "/main/" }
func (c *iconCatalog) parseIndex(b []byte) []iconEntry {
	value, e := readJSON(b)
	if e != nil {
		return nil
	}
	self := c.index == "index.json"
	if !self {
		value = obj(value)["png"]
	}
	entries := array(value)
	if len(entries) > 24000 {
		return nil
	}
	seen := map[string]bool{}
	items := []iconEntry{}
	for _, v := range entries {
		name, slug := "", ""
		if self {
			record := obj(v)
			if record["PNG"] != "Yes" {
				continue
			}
			slug = str(record["Reference"])
			name = filled(record["Name"], slug)
		} else {
			var ok bool
			slug, ok = strings.CutSuffix(str(v), ".png")
			if !ok || strings.HasSuffix(slug, "-light") || strings.HasSuffix(slug, "-dark") {
				continue
			}
			name = slug
		}
		if seen[slug] || !iconSlug.MatchString(slug) || strings.Contains(slug, "..") || !iconLabel(name) {
			continue
		}
		items = append(items, iconEntry{name, slug})
		seen[slug] = true
	}
	return items
}
func (c *iconCatalog) load(ctx context.Context) ([]iconEntry, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	now := time.Now()
	if now.After(c.expires) && now.After(c.retry) {
		c.retry = now.Add(time.Minute)
		data, e := (destinations{}).fetch(ctx, c.base()+c.index, 4<<20)
		if e == nil {
			if items := c.parseIndex(data); len(items) > 0 {
				c.list = items
				c.expires = now.Add(time.Hour)
			}
		}
	}
	if now.Sub(c.expires) >= 23*time.Hour {
		return nil, true
	}
	return c.list, now.After(c.expires)
}
func (p *page) searchIcons() {
	p.privateGuard()
	a := p.rowIn
	query := strings.TrimSpace(str(a["search"]))
	if !iconLabel(query) || utf8.RuneCountInString(query) > 128 {
		fail(invalid("Invalid icon query."))
	}
	provider := filled(a["source"], "web")
	if p.path == "endpoints/logos/icon_search" && provider == "all" {
		provider = "icons"
	}
	if p.path == "endpoints/logos/google_search" {
		provider = "google"
	}
	if provider == "web" || provider == "all" || provider == "brave" || provider == "duckduckgo" || provider == "google" {
		var items []row
		if provider == "google" {
			if !p.api {
				p.requirePost()
			}
			items = p.googleIcons(query)
		} else {
			items = webImages(p.ctx, query, provider)
		}
		urls := []string{}
		for _, it := range items {
			urls = append(urls, str(it["image"]))
		}
		p.success(row{"results": items, "imageUrls": urls})
		return
	}
	if iconSources[provider] == nil && provider != "icons" {
		fail(invalid("Unknown provider."))
	}
	page := strictInt(coalesce(a["page"], 1), 1, 250)
	limit := strictInt(coalesce(a["limit"], 24), 1, 48)
	providers := []string{provider}
	if provider == "icons" {
		providers = []string{"selfhst", "dashboardicons"}
	}
	q := strings.ToLower(query)
	type match struct {
		iconEntry
		provider string
	}
	matches := []match{}
	loaded, stale := false, false
	for _, key := range providers {
		items, old := iconSources[key].load(p.ctx)
		stale = stale || old
		loaded = loaded || items != nil
		for _, v := range items {
			if strings.Contains(strings.ToLower(v.Name), q) || strings.Contains(strings.ToLower(v.Slug), q) {
				matches = append(matches, match{v, key})
			}
		}
	}
	if !loaded {
		fail(fault(503, "catalog_unavailable", p.t("logo_catalog_failed", "Icon catalog unavailable.")))
	}
	exact := func(v match) int { return integer(strings.EqualFold(v.Name, q) || strings.EqualFold(v.Slug, q)) }
	slices.SortFunc(matches, func(a, b match) int {
		return cmp.Or(cmp.Compare(exact(b), exact(a)), cmp.Compare(len(a.Slug), len(b.Slug)), strings.Compare(a.Slug, b.Slug))
	})
	results := []row{}
	start := min(len(matches), (page-1)*limit)
	for _, it := range matches[start:min(start+limit, len(matches))] {
		link := iconSources[it.provider].base() + "png/" + it.Slug + ".png"
		results = append(results, row{"name": it.Name, "slug": it.Slug, "image": link, "thumbnail": link, "provider": it.provider})
	}
	p.success(row{"results": results, "has_more": start+len(results) < len(matches), "page": page, "limit": limit, "total": len(matches), "stale": stale})
}

var imageSearchKey = regexp.MustCompile(`vqd=["']?([0-9a-zA-Z_-]{8,180})`)
var imageSources = regexp.MustCompile(`(?i)<img[^>]{0,512}\bsrc=["'](https://[^"'<> ]+)["']`)

func webImages(ctx context.Context, query, source string) []row {
	query += " logo"
	d := destinations{media: true}
	ctx, cancel := context.WithTimeout(ctx, 17*time.Second)
	defer cancel()
	results := []row{}
	seen := map[string]bool{}
	add := func(src, thumb string) {
		if len(results) >= 48 || !webURL(src) || seen[src] || !strings.HasPrefix(src, "https://") || len(src) > 4096 {
			return
		}
		if !webURL(thumb) || !strings.HasPrefix(thumb, "https://") {
			thumb = src
		}
		results = append(results, row{"thumbnail": thumb, "image": src})
		seen[src] = true
	}
	var data []byte
	if source != "brave" {
		data, _ = d.fetch(ctx, "https://duckduckgo.com/?q="+url.QueryEscape(query)+"&ia=images", 1<<20)
		if match := imageSearchKey.FindSubmatch(data); len(match) == 2 {
			params := url.Values{"q": {query}, "vqd": {string(match[1])}, "o": {"json"}, "l": {"us-en"}, "p": {"1"}}
			data, _ = d.fetch(ctx, "https://duckduckgo.com/i.js?"+params.Encode(), 3<<20)
			var r struct {
				Results []struct{ Image, Thumbnail string }
			}
			if json.Unmarshal(data, &r) == nil {
				for _, image := range r.Results {
					add(image.Image, image.Thumbnail)
				}
			}
		}
	}
	if len(results) == 0 && source != "duckduckgo" {
		data, _ = d.fetch(ctx, "https://search.brave.com/images?q="+url.QueryEscape(query), 4<<20)
		for _, match := range imageSources.FindAllStringSubmatch(string(data), 80) {
			add(html.UnescapeString(match[1]), "")
		}
	}
	return results
}
