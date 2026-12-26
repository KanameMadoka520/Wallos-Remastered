package main

import (
	"slices"
)

func (u *unit) insightTool(name string, a row) row {
	switch name {
	case "subscriptions_overview":
		return u.overview(a)
	case "subscriptions_schedule":
		return u.upcomingSchedule(a)
	case "subscriptions_review":
		return u.review(a)
	case "calendar_agenda":
		return u.agenda(a)
	case "currencies_convert":
		from, to := u.reference("currencies", integer(a["from_currency_id"])), u.reference("currencies", integer(a["to_currency_id"]))
		if !positiveRate(from["rate"]) || !positiveRate(to["rate"]) {
			fail(invalid("Missing exchange rate."))
		}
		rate := number(to["rate"]) / number(from["rate"])
		return row{"from": from["code"], "to": to["code"], "rate": rate, "amount": a["amount"], "converted": rounded(number(a["amount"])*rate, 6), "last_refresh": u.val("SELECT max(date) FROM last_exchange_update WHERE user_id=?", u.uid)}
	case "statistics_cost_history":
		n := integer(coalesce(a["limit"], 50))
		history := u.rows(`SELECT t.id,t.date,t.cost AS annual_original,t.currency AS currency_id,c.code,
  CASE WHEN cast(c.rate AS REAL)>0 THEN round(t.cost/cast(c.rate AS REAL),2) END AS annual_main,
  CASE WHEN cast(c.rate AS REAL)>0 THEN round(t.cost/(12.0*cast(c.rate AS REAL)),2) END AS monthly_main
  FROM total_yearly_cost t LEFT JOIN currencies c ON c.user_id=t.user_id AND c.id=cast(t.currency AS INTEGER)
  WHERE t.user_id=? AND t.id>? ORDER BY t.id LIMIT ?`, u.uid, integer(a["after_id"]), n+1)
		return merge(pageResult("history", history, n), row{"main_currency": u.budget()["main_currency"]})
	case "payments_get":
		return row{"payment": versioned(u.payment(integer(a["subscription_id"]), integer(a["id"])))}
	case "payments_compare":
		return u.comparePayments(a)
	}
	fail(invalid("Unknown tool."))
	return nil
}

// Compact per-page lookup. In particular do not load notes, attachments,
// payment history or compute optimistic versions just to browse names and prices.
func (u *unit) overview(a row) row {
	page := u.listPage(a, false, true)
	subs := page["subscriptions"].([]row)
	ids := make([]int, 0, len(subs))
	for _, sub := range subs {
		ids = append(ids, integer(sub["id"]))
	}
	snap := snapshot{ctx: u.ctx, tx: u.tx, q: request{Account: int64(u.uid)}}
	rules, rates, e := snap.pricing(jsonIDs(ids))
	fail(e)
	for i, sub := range subs {
		price := priceAt(sub, recurrence(sub), rules[integer(sub["id"])], str(sub["next_payment"]), rates)
		if !positiveRate(price["fx_rate_to_main"]) {
			price["amount_main"] = nil
		}
		subs[i] = merge(pick(sub, "id", "next_payment", "cycle", "frequency", "auto_renew", "inactive", "lifecycle_status"), pick(price, "amount_original", "currency_code", "amount_main"), row{"name": decoded(sub["name"])})
	}
	page["main_currency"] = u.budget()["main_currency"]
	return page
}

func (u *unit) upcomingSchedule(a row) row {
	id := integer(a["id"])
	state := u.state(id)
	sub := activeSubscription(state)
	s := recurrence(sub)
	if !s.valid || truth(sub["inactive"]) {
		fail(invalid("Expected an enabled subscription with a valid billing cycle."))
	}
	paid := map[string]bool{}
	for _, p := range state["payments"].([]row) {
		if p["status"] == "paid" {
			paid[str(p["due_date"])] = true
		}
	}
	rates := map[int]row{}
	for _, c := range u.rows("SELECT id,rate,code FROM currencies WHERE user_id=?", u.uid) {
		rates[integer(c["id"])] = c
	}
	out := []row{}
	for i := 0; i < integer(coalesce(a["count"], 12)); i++ {
		due := iso(s.at(s.due, s.anchor, i))
		// cancellation_date schedules a notification. Only an explicit change
		// of subscription state stops renewals in Wallos.
		if !validDate(due) {
			break
		}
		price := priceAt(sub, s, state["price_rules"].([]row), due, rates)
		if !positiveRate(price["fx_rate_to_main"]) {
			price["amount_main"] = nil
		}
		out = append(out, merge(pick(price, "amount_original", "currency_id", "currency_code", "amount_main"), row{"due_date": due, "paid": paid[due], "rule_id": obj(price["matched_rule"])["id"]}))
		if s.cycle == 5 {
			break
		}
	}
	return row{"subscription_id": id, "version": version(state), "cycles": out, "cancellation_reminder": sub["cancellation_date"], "main_currency": u.budget()["main_currency"], "auto_renew": truth(sub["auto_renew"]), "timezone": u.now.Location().String()}
}
func (u *unit) review(a row) row {
	n := integer(coalesce(a["limit"], 50))
	rows := u.rows(`SELECT s.id,s.name,s.cycle,s.frequency,s.next_payment,s.anchor_date,s.start_date,s.cancellation_date,s.auto_renew,
 c.rate,EXISTS(SELECT 1 FROM subscription_payment_records p WHERE p.user_id=s.user_id AND p.subscription_id=s.id AND p.due_date=s.next_payment AND p.status='paid') AS paid
 FROM subscriptions s LEFT JOIN currencies c ON c.user_id=s.user_id AND c.id=s.currency_id
 WHERE s.user_id=? AND s.id>? AND s.inactive=0 AND s.lifecycle_status='active' ORDER BY s.id`, u.uid, integer(a["after_id"]))
	out := []row{}
	today := iso(u.now)
	for _, s := range rows {
		due := str(s["next_payment"])
		flags := []string{}
		if !recurrence(s).valid || trimmed(s["start_date"]) != "" && (!validDate(str(s["start_date"])) || str(s["start_date"]) > due) {
			flags = append(flags, "invalid_schedule")
		} else if integer(s["cycle"]) != 5 {
			if truth(s["paid"]) {
				flags = append(flags, "paid_without_renewal")
			} else if due < today {
				flags = append(flags, "past_due")
			}
		}
		if validDate(str(s["cancellation_date"])) && str(s["cancellation_date"]) < today {
			flags = append(flags, "past_cancellation_reminder")
		}
		if !positiveRate(s["rate"]) {
			flags = append(flags, "missing_rate")
		}
		if len(flags) > 0 {
			out = append(out, row{"id": s["id"], "name": decoded(s["name"]), "next_payment": due, "reasons": flags})
			if len(out) > n {
				break
			}
		}
	}
	return merge(pageResult("checks", out, n), row{"today": today, "timezone": u.now.Location().String()})
}
func (u *unit) comparePayments(a row) row {
	first, ok := parseDate(str(a["baseline"]) + "-01")
	second, ok2 := parseDate(str(a["month"]) + "-01")
	if !ok || !ok2 || first == second || first.Year() == 9999 || second.Year() == 9999 {
		fail(invalid("Choose two different calendar months."))
	}
	entries := u.rows(`SELECT p.currency_code_snapshot AS code,
 round(sum(CASE WHEN paid_at>=?1 AND paid_at<?2 THEN amount_original ELSE 0 END),2) AS baseline,
 round(sum(CASE WHEN paid_at>=?3 AND paid_at<?4 THEN amount_original ELSE 0 END),2) AS current
 FROM subscription_payment_records p JOIN subscriptions s ON s.id=p.subscription_id AND s.user_id=p.user_id
 WHERE p.user_id=?5 AND p.status='paid' AND ((paid_at>=?1 AND paid_at<?2) OR (paid_at>=?3 AND paid_at<?4))
 GROUP BY p.currency_code_snapshot ORDER BY code`, iso(first), iso(first.AddDate(0, 1, 0)), iso(second), iso(second.AddDate(0, 1, 0)), u.uid)
	for _, entry := range entries {
		prev, cur := number(entry["baseline"]), number(entry["current"])
		entry["difference"] = rounded(cur-prev, 2)
		entry["percent_change"] = nil
		if prev > 0 {
			entry["percent_change"] = rounded((cur-prev)/prev*100, 2)
		}
	}
	return merge(a, row{"amounts": entries})
}

func (u *unit) agenda(a row) row {
	start, _ := parseDate(str(a["from"]))
	end, _ := parseDate(str(a["to"]))
	if end.Before(start) || days(start, end) > 92 || end.Year() == 9999 {
		fail(invalid("Choose a range of up to 93 days."))
	}
	after, paired := a["after_date"]
	if paired != (a["after_id"] != nil) {
		fail(invalid("Pass both cursor fields."))
	}
	if paired {
		d, _ := parseDate(str(after))
		if d.Before(start) || d.After(end) {
			fail(invalid("Cursor outside the selected range."))
		}
		start = d
	}
	n := integer(coalesce(a["limit"], 50))
	snap := u.snap(filters{})
	page := row{"next_after_date": nil, "next_after_id": nil, "timezone": u.now.Location().String(), "main_currency": snap.mainID}
	events := []row{}
	// Use the web calendar's exact occurrence/price engine. A date plus id
	// cursor cannot skip another charge on the same day. Bound peak memory
	// for accounts containing many daily renewals.
	for d := start; !d.After(end); {
		last := d.AddDate(0, 0, 14)
		if last.After(end) {
			last = end.AddDate(0, 0, 1)
		}
		data, err := snap.calendarRange(d, last)
		fail(err)
		batch := calendarEvents(data, 0)
		slices.SortFunc(batch, compareEvents)
		for _, event := range batch {
			if paired && event["date"] == after && integer(event["id"]) <= integer(a["after_id"]) {
				continue
			}
			if len(events) == n {
				tail := events[n-1]
				page["next_after_date"] = tail["date"]
				page["next_after_id"] = tail["id"]
				page["events"] = events
				return page
			}
			events = append(events, event)
		}
		d = last
	}
	page["events"] = events
	return page
}
