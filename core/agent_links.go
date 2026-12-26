package main

import (
	"net/netip"
	"net/url"
	"slices"
	"strings"
)

func (u *unit) cancellationReminders(a row) row {
	start, end := str(a["from"]), str(a["to"])
	if start > end {
		fail(invalid("Start date must not follow end date."))
	}
	limit := integer(coalesce(a["limit"], 50))
	records := u.rows(`SELECT id,name,cast(cancellation_date AS TEXT) cancellation_date,cast(next_payment AS TEXT) next_payment,auto_renew
 FROM subscriptions WHERE user_id=? AND id>? AND inactive=0 AND lifecycle_status='active'
 AND cycle<>5 AND cancellation_date BETWEEN ? AND ? ORDER BY id LIMIT ?`, u.uid, integer(a["after_id"]), start, end, limit+1)
	for _, r := range records {
		r["name"] = decoded(r["name"])
	}
	return pageResult("reminders", records, limit)
}

// This tool changes only external links. It never accepts a path, sends an
// HTTP request, stages a file or discloses a private attachment.
func (u *unit) setImageLinks(a row) row {
	id := integer(a["id"])
	state := u.state(id)
	activeSubscription(state)
	checkVersion(state, a["expected_version"])
	limit := min(50, max(0, integer(coalesce(u.val("SELECT subscription_image_external_url_limit FROM admin"), 10))))
	links := []string{}
	for _, v := range array(a["urls"]) {
		address := str(v)
		parsed, e := url.Parse(address)
		if e != nil || !webURL(address) || parsed.Scheme != "https" || parsed.Fragment != "" || parsed.Port() != "" && parsed.Port() != "443" || slices.Contains(links, address) {
			fail(invalid("Use distinct HTTPS image links on the standard port."))
		}
		host := strings.TrimSuffix(strings.ToLower(parsed.Hostname()), ".")
		if ip, err := netip.ParseAddr(host); err == nil {
			if !publicAddress(ip) {
				fail(invalid("Use a public image host."))
			}
		} else if !strings.Contains(host, ".") || strings.HasSuffix(host, ".localhost") || strings.HasSuffix(host, ".local") {
			fail(invalid("Use a public image host."))
		}
		links = append(links, address)
	}
	if len(links) > limit {
		fail(invalid("Too many image links for this installation."))
	}
	u.save("subscriptions", id, row{"detail_image_urls": compact(links)})
	return row{"subscription": presentSubscription(u.state(id)), "links": links, "limit": limit}
}
