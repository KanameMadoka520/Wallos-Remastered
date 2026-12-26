package main

import (
	"fmt"
	"maps"
	"time"
)

func (p *page) calendarPageView(v row) {
	today, _ := parseDate(iso(p.now))
	y, mon, _ := today.Date()
	m := int(mon)
	if n := integer(p.r.URL.Query().Get("month")); n >= 1 && n <= 12 {
		m = n
	}
	if n := integer(p.r.URL.Query().Get("year")); n >= today.Year()-100 && n <= today.Year()+100 {
		y = n
	}
	first := time.Date(y, time.Month(m), 1, 0, 0, 0, 0, time.UTC)
	last := first.AddDate(0, 1, -1)
	periodStart, periodEnd := period(today, p.user)
	custom := truth(p.user["use_custom_period"]) && !truth(v["privacy"]) && !last.Before(periodStart) && !first.After(periodEnd)
	weekday := []string{"sun", "mon", "tue", "wed", "thu", "fri", "sat"}
	offset := int(first.Weekday())
	if !truth(p.settings["week_starts_sunday"]) {
		weekday = append(weekday[1:], "sun")
		offset = (offset + 6) % 7
	}
	months := []row{}
	for n := 1; n <= 12; n++ {
		months = append(months, row{"number": n, "label": p.t(fmt.Sprintf("month-%02d", n))})
	}
	current := y == today.Year() && m == int(mon)
	weeks := make([][]row, (offset+last.Day()+6)/7)
	for i := range weeks {
		weeks[i] = make([]row, 7)
		for j := range weeks[i] {
			weeks[i][j] = row{}
		}
	}
	for n := 1; n <= last.Day(); n++ {
		i := n - 1 + offset
		weeks[i/7][i%7] = row{"inPeriod": custom && !first.AddDate(0, 0, n-1).Before(periodStart) && !first.AddDate(0, 0, n-1).After(periodEnd), "day": n, "today": current && today.Day() == n, "items": []row{}}
	}
	var cal row
	var code string
	var budget float64
	p.read(func(u *unit) {
		s := u.snap(filters{})
		s.q.Month = first.Format("2006-01")
		s.q.Years = max(1, y-today.Year()+1)
		var e error
		cal, e = s.calendar()
		fail(e)
		code = str(u.val("SELECT code FROM currencies WHERE id=? AND user_id=?", p.user["main_currency"], u.uid))
		budget = number(p.user["budget"])
		if custom {
			report := obj(u.budgetReport(u.analytics(filters{}), u.budget())["period"])
			v["payPeriod"] = row{"from": report["from"], "to": report["to"], "due": moneyCode(report["forecast"], code), "actual": moneyCode(report["actual"], code), "expected": moneyCode(report["expected"], code)}
			budget = 0
			if truth(report["configured"]) && number(report["remaining"]) < 0 {
				v["over"] = moneyCode(-number(report["remaining"]), code)
			}
		}
		v["hasLink"] = u.val("SELECT 1 FROM calendar_tokens WHERE user_id=?1 UNION ALL SELECT 1 FROM app_calendars WHERE user_id=?1 LIMIT 1", u.uid) != nil
	})
	subs := listIndex(cal["subscriptions"])
	count, total, due := 0, 0.0, 0.0
	privacy := truth(v["privacy"])
	if privacy {
		budget = 0
	}
	// The occurrence date is the key used by both the calendar and the
	// payment dialog. A second settings row must never create a second tile.
	type occurrence struct {
		id   int
		date string
	}
	seen := map[occurrence]bool{}
	for _, event := range calendarEvents(cal, 0) {
		id, date := integer(event["id"]), str(event["date"])
		if seen[occurrence{id, date}] {
			continue
		}
		seen[occurrence{id, date}] = true
		d, ok := parseDate(date)
		if !ok || d.Before(first) || d.After(last) {
			continue
		}
		sub := subs[id]
		if privacy {
			masked := p.masked(sub)
			event["name"] = masked["name"]
			event["amount_main"] = masked["price"]
			event["amount_original"] = masked["price"]
			event["currency_code"] = code
		}
		next := str(sub["next_payment"])
		paid := truth(event["paid"])
		delta := days(today, d)
		state, key := "upcoming", "days_until"
		switch {
		case paid:
			state, key = "completed", "completed"
		case date < next:
			state, key = "past-schedule", "past_schedule"
		case date > next && next < iso(today):
			state, key = "blocked", "handle_previous_first"
		case delta < 0:
			state, key = "overdue", "overdue_days"
			delta = -delta
		case delta == 0:
			state, key = "today", "due_today"
		case date > next:
			key = "forecast_days"
		}
		title := p.msg("calendar_renewal_"+key, delta)
		price := moneyCode(event["amount_original"], filled(event["currency_code"], code))
		event["state"] = state
		event["countdown"] = title
		event["label"] = price
		event["title"] = str(event["name"]) + " · " + price + " · " + title
		if integer(sub["cycle"]) != 5 {
			event["renewal"] = p.t("manual_renewal")
			if truth(event["auto_renew"]) {
				event["renewal"] = p.t("automatically_renews")
			}
		}
		idx := d.Day() - 1 + offset
		cell := weeks[idx/7][idx%7]
		if current && !paid && date == next {
			event["due"] = true
			cell["due"] = true
		}
		cell["items"] = append(cell["items"].([]row), event)
		count++
		total += number(event["amount_main"])
		if !paid && !d.Before(today) {
			due += number(event["amount_main"])
		}
		if number(cal["prices"].(map[int]map[string]row)[id][date]["fx_rate_to_main"]) <= 0 && str(event["currency_code"]) != code && !privacy {
			v["missing"] = true
		}
	}
	if budget > 0 && total > budget {
		v["over"] = moneyCode(total-budget, code)
	}
	maps.Copy(v, row{"year": y, "month": m, "thisMonth": int(mon), "thisYear": today.Year(), "current": current, "years": series(min(y, today.Year()-10), max(y, today.Year()+15)), "months": months, "prev": p.t("month-" + first.AddDate(0, -1, 0).Format("01")), "next": p.t("month-" + first.AddDate(0, 1, 0).Format("01")), "weekdays": weekday, "weeks": weeks, "count": count, "due": moneyCode(due, code), "total": moneyCode(total, code)})
}
