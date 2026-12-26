package main

import (
	"cmp"
	"slices"
	"strings"
	"time"
)

func period(today time.Time, budget row) (begin, end time.Time) {
	anchor, ok := parseDate(str(budget["budget_period_anchor_date"]))
	if !ok {
		anchor = today
	}
	s := schedule{frequency: 1, cycle: 3}
	switch budget["budget_period_type"] {
	case "weekly":
		s.cycle = 2
	case "semimonthly":
		second := integer(budget["budget_period_second_day"])
		if second < 1 || second > 31 {
			second = 16
		}
		// Both salaries can land on the same short-month end. Select the
		// latest start and earliest later start so no empty period is emitted.
		for offset := -1; offset <= 1; offset++ {
			month := monthStart(today).AddDate(0, offset, 0)
			last := month.AddDate(0, 1, -1).Day()
			for _, day := range []int{anchor.Day(), second} {
				start := month.AddDate(0, 0, min(day, last)-1)
				if !start.After(today) && start.After(begin) {
					begin = start
				}
				if start.After(today) && (end.IsZero() || start.Before(end)) {
					end = start
				}
			}
		}
		return begin, end.AddDate(0, 0, -1)
	case "fortnightly":
		s.cycle = 2
		s.frequency = 2
	}
	n := s.distance(anchor, today)
	if s.at(anchor, anchor, n).After(today) {
		n--
	}
	return s.at(anchor, anchor, n), s.at(anchor, anchor, n+1).AddDate(0, 0, -1)
}
func monthStart(d time.Time) time.Time {
	return time.Date(d.Year(), d.Month(), 1, 0, 0, 0, 0, time.UTC)
}
func monthValue(r row, price float64) float64 {
	p := price / float64(max(1, integer(r["frequency"])))
	switch integer(r["cycle"]) {
	case 1:
		return p * 30
	case 2:
		return p * 4.35
	case 3:
		return p
	case 4:
		return p / 12
	}
	return 0
}
func (u *unit) snap(f filters) snapshot {
	account := u.budget()
	start, end := period(u.today(), account)
	return snapshot{periodStart: iso(start), ctx: u.ctx, tx: u.tx, q: request{Account: int64(u.uid), Filter: f, Today: iso(u.now), PeriodEnd: iso(end), Years: 3}, mainID: int64(integer(account["main_currency"]))}
}
func (u *unit) analytics(f filters) row { v, e := u.snap(f).analytics(); fail(e); return v }
func (u *unit) calendar(month string, f filters) row {
	if !validDate(month + "-01") {
		fail(invalid("Expected a valid month."))
	}
	s := u.snap(f)
	s.q.Month = month
	v, e := s.calendar()
	fail(e)
	return v
}
func calendarEvents(cal row, after int) []row {
	paid := cal["paid"].(map[int]map[string]bool)
	prices := cal["prices"].(map[int]map[string]row)
	dates := cal["dates"].(map[int][]string)
	out := []row{}
	for _, sub := range cal["subscriptions"].([]row) {
		id := integer(sub["id"])
		if id <= after {
			continue
		}
		for _, date := range dates[id] {
			price := pick(prices[id][date], "amount_main", "amount_original", "currency_code", "currency_id")
			out = append(out, merge(price, row{"id": id, "subscription_id": id, "name": decoded(sub["name"]), "date": date, "paid": paid[id][date], "auto_renew": integer(sub["auto_renew"]) == 1}))
		}
	}
	return out
}
func compareEvents(a, b row) int {
	return cmp.Or(strings.Compare(str(a["date"]), str(b["date"])), cmp.Compare(integer(a["id"]), integer(b["id"])))
}
func (u *unit) calendarPage(a row) row {
	events := calendarEvents(u.calendar(str(a["month"]), filters{}), integer(a["after_id"]))
	// Never split the same subscription between pages. ID is the stable cursor.
	slices.SortFunc(events, func(a, b row) int {
		return cmp.Or(cmp.Compare(integer(a["id"]), integer(b["id"])), compareEvents(a, b))
	})
	limit := integer(coalesce(a["limit"], 50))
	var cursor any
	if len(events) > limit {
		for limit < len(events) && events[limit]["id"] == events[limit-1]["id"] {
			limit++
		}
		if limit < len(events) {
			events = events[:limit]
			cursor = events[limit-1]["id"]
		}
	}
	slices.SortFunc(events, compareEvents)
	return row{"month": a["month"], "events": events, "next_after_id": cursor, "timezone": u.now.Location().String()}
}
func cycleValue(sub row, w window, price, current row) row {
	if !w.Available {
		return row{"available": false, "window": w}
	}
	main, original, code := number(price["amount_main"]), number(price["amount_original"]), str(price["currency_code"])
	if current != nil {
		main = number(current["amount_main_snapshot"])
		original = number(current["amount_original"])
		code = str(current["currency_code_snapshot"])
	}
	main, original = rounded(main, 2), rounded(original, 2)
	part := rounded(float64(w.Remaining)/float64(max(1, w.Total)), 6)
	used := 0.0
	if sub["manual_cycle_used_value_cycle_start"] == w.Start {
		used = min(main, max(0, rounded(number(sub["manual_cycle_used_value_main"]), 2)))
	}
	remaining := min(rounded(main*part, 2), rounded(main-used, 2))
	origRemaining := rounded(original*part, 2)
	if main > 0 && used > 0 {
		origRemaining = min(origRemaining, rounded(original*(main-used)/main, 2))
	}
	return row{"available": true, "window": w, "manual_used_value_main": used, "remaining_value_main": remaining, "remaining_value_original": origRemaining, "currency_code": code, "current_cycle_value_main": main, "current_cycle_value_original": original, "from_ledger": current != nil}
}
func (u *unit) usage(id int) row {
	sub := u.owned("subscriptions", id)
	w := recurrence(sub).window(u.today())
	paid := u.one("SELECT * FROM subscription_payment_records WHERE user_id=? AND subscription_id=? AND status='paid' AND due_date=? ORDER BY paid_at DESC,id DESC LIMIT 1", u.uid, id, w.Start)
	return cycleValue(sub, w, u.price(sub, w.Start), paid)
}

func (u *unit) budgetReport(stats, b row) row {
	d := u.today()
	month := monthStart(d)
	start, end := period(d, b)
	monthEnd := iso(month.AddDate(0, 1, -1))
	actualYear, actualMonth, actualPeriod, estimatedYear, estimatedMonth := 0., 0., 0., 0., 0.
	shares := stats["shares"].(map[int]float64)
	for _, p := range stats["actual"].([]row) {
		share, ok := shares[integer(p["subscription_id"])]
		if !ok {
			share = 1
		}
		date := str(p["paid_at"])
		amount := reportAmount(p) * share
		actualYear += amount
		if date >= iso(month) && date <= monthEnd {
			actualMonth += amount
		}
		if date >= iso(start) && date <= iso(end) {
			actualPeriod += amount
		}
	}
	if extra, ok := stats["period_previous"].([]row); ok {
		for _, p := range extra {
			share, ok := shares[integer(p["subscription_id"])]
			if !ok {
				share = 1
			}
			actualPeriod += reportAmount(p) * share
		}
	}
	for id, entries := range stats["year_items"].(map[int][]row) {
		for _, entry := range entries {
			amount := number(entry["amount_main"]) * shares[id]
			estimatedYear += amount
			if str(entry["date"]) <= monthEnd {
				estimatedMonth += amount
			}
		}
	}
	metrics := func(key string, actual, forecast float64) row {
		budget := number(b[key])
		return row{"budget": budget, "actual": rounded(actual, 2), "forecast": rounded(forecast, 2), "expected": rounded(actual+forecast, 2), "remaining": rounded(budget-actual-forecast, 2), "configured": budget > 0}
	}
	return row{"main_currency": b["main_currency"], "month": metrics("budget", actualMonth, estimatedMonth), "year": metrics("yearly_budget", actualYear, estimatedYear),
		"period": merge(metrics("period_budget", actualPeriod, number(stats["period_amount"])), row{"type": b["budget_period_type"], "from": iso(start), "to": iso(end)})}
}
func (u *unit) breakdown(group string, f filters) row {
	snap := u.snap(f)
	subs, ids, e := snap.subscriptions(false)
	fail(e)
	fail(snap.relations(subs, jsonIDs(ids)))
	rules, rates, e := snap.pricing(jsonIDs(ids))
	fail(e)
	kind := map[string]string{"category": "categories", "payer": "household", "payment_method": "payment_methods", "subscription_page": "subscription_pages"}[group]
	names := map[int]string{}
	for _, r := range u.rows("SELECT id,name FROM "+ident(kind)+" WHERE user_id=?", u.uid) {
		name := str(r["name"])
		if kind != "subscription_pages" {
			name = decoded(name)
		}
		names[integer(r["id"])] = name
	}
	amounts := map[int]float64{}
	total := 0.0
	for _, sub := range subs {
		if integer(sub["inactive"]) != 0 || integer(sub["exclude_from_stats"]) != 0 || integer(sub["cycle"]) == 5 {
			continue
		}
		refs := []int{integer(sub[refColumn[kind]])}
		if group == "payer" || group == "category" {
			refs = ints(sub[group+"_ids"])
		}
		if len(refs) == 0 {
			refs = []int{0}
		}
		price := priceAt(sub, recurrence(sub), rules[integer(sub["id"])], str(sub["next_payment"]), rates)
		cost := monthValue(sub, number(price["amount_main"])) * shareFor(sub, f)
		total += cost
		for _, id := range refs {
			amounts[id] += cost / float64(len(refs))
		}
	}
	parts := []row{}
	for id, amount := range amounts {
		parts = append(parts, row{"id": id, "name": names[id], "amount_main": rounded(amount, 2)})
	}
	slices.SortFunc(parts, func(a, b row) int {
		return cmp.Or(cmp.Compare(number(b["amount_main"]), number(a["amount_main"])), cmp.Compare(integer(a["id"]), integer(b["id"])))
	})
	return row{"group_by": group, "main_currency": snap.mainID, "monthly_total": rounded(total, 2), "groups": parts}
}
func (u *unit) reportTool(name string, a row) row {
	id := integer(a["id"])
	switch name {
	case "calendar_month":
		return u.calendarPage(a)
	case "subscriptions_usage_get":
		return u.usage(id)
	case "price_preview":
		return u.price(u.owned("subscriptions", id), str(a["date"]))
	case "subscriptions_find_duplicates":
		groups := map[string][]int{}
		titles := map[string]string{}
		for _, r := range u.rows("SELECT id,name FROM subscriptions WHERE user_id=? AND lifecycle_status='active' ORDER BY id", u.uid) {
			title := decoded(r["name"])
			key := strings.ToLower(strings.Join(strings.Fields(title), " "))
			groups[key] = append(groups[key], integer(r["id"]))
			titles[key] = title
		}
		out := []row{}
		for key, ids := range groups {
			if len(ids) > 1 && ids[0] > integer(a["after_id"]) {
				out = append(out, row{"id": ids[0], "name": titles[key], "ids": ids})
			}
		}
		slices.SortFunc(out, func(a, b row) int { return cmp.Compare(integer(a["id"]), integer(b["id"])) })
		return pageResult("groups", out, integer(coalesce(a["limit"], 50)))
	case "statistics_breakdown":
		return u.breakdown(str(a["group_by"]), filters{})
	case "budgets_progress":
		return u.budgetReport(u.analytics(filters{}), u.budget())
	case "statistics_forecast":
		stats := u.analytics(filters{})
		projection := stats["projection"].(map[string]float64)
		m := monthStart(u.today())
		months := []row{}
		for i := 1; i <= integer(coalesce(a["months"], 12)); i++ {
			key := m.AddDate(0, i, 0).Format("2006-01")
			months = append(months, row{"month": key, "amount_main": rounded(projection[key], 2)})
		}
		return row{"main_currency": u.budget()["main_currency"], "months": months}
	}
	fail(invalid("Unsupported report."))
	return nil
}
