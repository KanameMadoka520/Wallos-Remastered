package main

import (
	"fmt"
	"net/http"
	"strings"
	"time"
)

func (u *unit) rotateCalendar(action string) any {
	u.exec("DELETE FROM app_calendars WHERE user_id=?", u.uid)
	switch action {
	case "revoke":
		u.exec("DELETE FROM calendar_tokens WHERE user_id=?", u.uid)
		return nil
	case "rotate":
		token := "wcal_" + randomHex(32)
		u.exec("INSERT INTO calendar_tokens(user_id,digest,created_at) VALUES(?,?,unixepoch()) ON CONFLICT(user_id) DO UPDATE SET digest=excluded.digest,created_at=excluded.created_at", u.uid, hashText(token))
		return token
	}
	fail(invalid("Invalid calendar action."))
	return nil
}
func (p *page) calendarToken() {
	p.privateGuard()
	var token any
	p.write(func(u *unit) { token = u.rotateCalendar(str(p.rowIn["action"])) })
	p.success(row{"token": token, "active": token != nil})
}
func icalEscape(s string) string {
	return strings.NewReplacer("\\", "\\\\", "\r\n", "\\n", "\r", "\\n", "\n", "\\n", ",", "\\,", ";", "\\;").Replace(s)
}
func icalLine(line string) string {
	var b strings.Builder
	n := 0
	for _, ch := range line {
		if ch == '\r' || ch == '\n' || ch == 0 {
			continue
		}
		size := len(string(ch))
		if n+size > 75 {
			b.WriteString("\r\n ")
			n = 1
		}
		b.WriteRune(ch)
		n += size
	}
	b.WriteString("\r\n")
	return b.String()
}
func (u *unit) lookup(kind string) map[int]row {
	if refFields[kind] == nil {
		fail(invalid("Invalid reference type."))
	}
	results := map[int]row{}
	for _, r := range u.rows("SELECT * FROM "+ident(kind)+" WHERE user_id=? ORDER BY id", u.uid) {
		if kind != "subscription_pages" {
			r["name"] = decoded(r["name"])
		}
		if r["symbol"] != nil {
			r["symbol"] = decoded(r["symbol"])
		}
		results[integer(r["id"])] = r
	}
	return results
}
func relationNames(ids []int, lookup map[int]row) string {
	names := []string{}
	for _, id := range ids {
		if item := lookup[id]; item != nil {
			names = append(names, str(item["name"]))
		}
	}
	return strings.Join(names, ", ")
}
func (u *unit) iCalendar(sid int, convert bool) string {
	snap := u.snap(filters{Sort: "next_payment"})
	var subs []row
	var ids []int
	if sid == 0 {
		var e error
		subs, ids, e = snap.subscriptions(true)
		fail(e)
	} else {
		sub := u.owned("subscriptions", sid)
		if sub["lifecycle_status"] != "active" {
			fail(missing("Subscription"))
		}
		subs = []row{sub}
		ids = []int{sid}
	}
	fail(snap.relations(subs, jsonIDs(ids)))
	members, categories, methods, currencies := u.lookup("household"), u.lookup("categories"), u.lookup("payment_methods"), u.lookup("currencies")
	rules, rates, e := snap.pricing(jsonIDs(ids))
	fail(e)
	days := integer(u.val("SELECT days FROM notification_settings WHERE user_id=? ORDER BY rowid LIMIT 1", u.uid))
	var out strings.Builder
	add := func(lines ...string) {
		for _, line := range lines {
			out.WriteString(icalLine(line))
		}
	}
	add("BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//Wallos//iCalendar//EN", "NAME:Wallos", "X-WR-CALNAME:Wallos")
	stamp := time.Now().UTC().Format("20060102T150405Z")
	for _, sub := range subs {
		id := integer(sub["id"])
		due, ok := parseDate(str(sub["next_payment"]))
		if !ok {
			continue
		}
		end := due.AddDate(0, 0, 1)
		if end.Year() > 9999 {
			continue
		}
		price := priceAt(sub, recurrence(sub), rules[id], iso(due), rates)
		amount, cid := number(price["amount_original"]), integer(price["currency_id"])
		if convert && positiveRate(price["fx_rate_to_main"]) {
			amount = number(price["amount_main"])
			cid = int(snap.mainID)
		}
		desc := fmt.Sprintf("Price: %s%.2f\nCategory: %s\nPayment Method: %s\nPayer: %s\nNotes: %s", str(currencies[cid]["symbol"]), amount, relationNames(ints(sub["category_ids"]), categories), str(methods[integer(sub["payment_method_id"])]["name"]), relationNames(ints(sub["payer_ids"]), members), decoded(sub["notes"]))
		add("BEGIN:VEVENT", "UID:wallos-subscription-"+str(id)+"@wallos", "DTSTAMP:"+stamp,
			"SUMMARY:"+icalEscape(decoded(sub["name"])), "DESCRIPTION:"+icalEscape(desc),
			"DTSTART;VALUE=DATE:"+due.Format("20060102"), "DTEND;VALUE=DATE:"+end.Format("20060102"),
			"LOCATION:"+icalEscape(decoded(sub["url"])))
		trigger := integer(sub["notify_days_before"])
		if trigger == -1 {
			trigger = days
		} else if trigger == 0 {
			trigger = 1
		}
		add("BEGIN:VALARM", "TRIGGER:-P"+str(max(0, trigger))+"D", "ACTION:DISPLAY", "DESCRIPTION:Reminder", "END:VALARM", "END:VEVENT")
	}
	add("END:VCALENDAR")
	return out.String()
}
func (p *page) sendCalendar(value string) {
	p.w.Header().Set("Content-Type", "text/calendar; charset=utf-8")
	p.w.Header().Set("Content-Disposition", `attachment; filename="wallos.ics"`)
	p.w.Header().Set("Referrer-Policy", "no-referrer")
	_, _ = p.w.Write([]byte(value))
}
func (p *page) calendarFeed() {
	p.parse(64 << 10)
	q := p.r.URL.Query()
	var data string
	token, provided := p.rowIn["token"]
	if q.Has("token") {
		token = q.Get("token")
		provided = true
	}
	fail(p.app.db.with(p.ctx, 0, false, func(u *unit) {
		if provided {
			t := str(token)
			if strings.HasPrefix(t, "wcal_") && token64.MatchString(strings.TrimPrefix(t, "wcal_")) {
				u.uid = integer(u.val("SELECT u.id FROM calendar_tokens t JOIN user u ON u.id=t.user_id WHERE t.digest=?1 AND u.account_status='active' UNION ALL SELECT u.id FROM app_calendars t JOIN user u ON u.id=t.user_id WHERE t.digest=?1 AND u.account_status='active' AND (u.api_key='v2:'||t.owner OR EXISTS(SELECT 1 FROM app_access s WHERE s.user_id=u.id AND s.digest=t.owner AND s.expires_at>unixepoch()))", hashText(t)))
			}
		} else if key := p.apiKey(); key != "" {
			u.uid = integer(u.mobileAccount(key)["id"])
		}
		if u.uid == 0 {
			fail(fault(401, "unauthorized", "Invalid calendar link."))
		}
		u.localize()
		data = u.iCalendar(0, truth(p.rowIn["convert_currency"]))
	}))
	p.sendCalendar(data)
}
func (p *page) apiKey() string {
	if v := p.r.Header.Get("Authorization"); strings.HasPrefix(v, "Bearer ") {
		return strings.TrimSpace(v[7:])
	}
	if v := p.r.Header.Get("X-API-Key"); v != "" {
		return strings.TrimSpace(v)
	}
	if p.r.Method == http.MethodPost {
		return trimmed(coalesce(p.rowIn["api_key"], p.rowIn["apiKey"]))
	}
	return ""
}
