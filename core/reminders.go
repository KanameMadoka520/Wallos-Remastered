package main

import (
	"slices"
	"strings"
)

type alert struct {
	sub        row
	vars       row
	line       string
	recipients []string
}
type dispatch struct {
	channels       map[string]row
	devices        []int
	destinations   destinations
	alerts         []alert
	owner, summary string
}

func (p *page) reminderPlan(u *unit, cancel bool) *dispatch {
	shared := p.app.instance(u)
	plan := &dispatch{channels: map[string]row{}, destinations: u.outbound(), owner: str(p.user["email"])}
	for _, kind := range noticeKinds {
		cfg := u.ownedSetting(kind + "_notifications")
		if !truth(cfg["enabled"]) {
			continue
		}
		if kind == "push" {
			for _, d := range u.rows("SELECT id FROM push_subscriptions WHERE user_id=?", u.uid) {
				plan.devices = append(plan.devices, integer(d["id"]))
			}
		} else {
			plan.channels[kind] = resolveNotice(kind, cfg, shared)
		}
	}
	if len(plan.devices) == 0 && len(plan.channels) == 0 {
		return plan
	}
	prefs := u.ownedSetting("notification_settings")
	today := u.today()
	defaultLead := integer(coalesce(prefs["days"], 1))
	b := u.budget()
	if !cancel && truth(prefs["period_summary_at_period_start"]) {
		begin, end := period(today, b)
		if begin.Equal(today) {
			stats := u.analytics(filters{})
			code := str(u.val("SELECT code FROM currencies WHERE id=? AND user_id=?", b["main_currency"], u.uid))
			plan.summary = p.t("amount_needed_this_period") + " · " + iso(begin) + " – " + iso(end) + " · " + moneyCode(stats["period_amount"], code)
		}
	}
	sql := `SELECT s.* FROM subscriptions s WHERE user_id=? AND inactive=0 AND lifecycle_status='active' `
	args := []any{u.uid, iso(today)}
	if cancel {
		sql += "AND cancellation_date=? AND cycle<>5"
	} else {
		sql += `AND notify=1 AND next_payment>=? AND NOT EXISTS(SELECT 1 FROM subscription_payment_records r
   WHERE r.user_id=s.user_id AND r.subscription_id=s.id AND r.due_date=s.next_payment AND r.status='paid')`
	}
	subs := u.rows(sql+" ORDER BY next_payment,id", args...)
	ids := []int{}
	due := []row{}
	for _, sub := range subs {
		if !cancel {
			date, ok := parseDate(str(sub["next_payment"]))
			lead := integer(sub["notify_days_before"])
			if lead < 0 {
				lead = defaultLead
			}
			if !ok || days(today, date) != lead {
				continue
			}
		}
		due = append(due, sub)
		ids = append(ids, integer(sub["id"]))
	}
	if len(ids) == 0 {
		return plan
	}
	s := u.snap(filters{})
	fail(s.relations(due, jsonIDs(ids)))
	rules, rates, e := s.pricing(jsonIDs(ids))
	fail(e)
	members, cats := u.lookup("household"), u.lookup("categories")
	for _, sub := range due {
		id := integer(sub["id"])
		dueDate := str(sub["next_payment"])
		price := priceAt(sub, recurrence(sub), rules[id], dueDate, rates)
		date := dueDate
		if cancel {
			date = str(sub["cancellation_date"])
		}
		d, _ := parseDate(date)
		payers := ints(sub["payer_ids"])
		payer := relationNames(payers, members)
		recipients := []string{}
		for i, mid := range payers {
			address := trimmed(members[mid]["email"])
			if address == "" && i == 0 {
				address = plan.owner
			}
			if validEmail(address) && !slices.Contains(recipients, address) {
				recipients = append(recipients, address)
			}
		}
		if len(recipients) == 0 {
			recipients = append(recipients, plan.owner)
		}
		name := decoded(sub["name"])
		amount := moneyCode(price["amount_original"], str(price["currency_code"]))
		lead := days(today, d)
		vars := row{"days_until": lead, "subscription_name": name, "subscription_price": amount, "subscription_currency": price["currency_code"],
			"subscription_date": date, "subscription_days_until_payment": lead, "subscription_category": relationNames(ints(sub["category_ids"]), cats), "subscription_payer": payer,
			"subscription_notes": decoded(sub["notes"]), "subscription_url": decoded(sub["url"]), "period_summary": ""}
		line := date + " · " + name + " · " + amount
		if payer != "" {
			line += " · " + payer
		}
		plan.alerts = append(plan.alerts, alert{sub, vars, line, recipients})
	}
	return plan
}
func (p *page) reminders(cancel bool) {
	var plan *dispatch
	p.read(func(u *unit) { plan = p.reminderPlan(u, cancel) })
	if len(plan.alerts) == 0 && plan.summary == "" {
		return
	}
	kind, title, intro := "renewal", p.t("wallos_notification", "Wallos"), p.t("notification_renewals_intro")
	if cancel {
		kind = "cancellation"
		title = p.t("cancellation_notification", "Wallos")
		intro = p.t("notification_cancellation_intro")
	}
	failed := false
	for _, item := range plan.alerts {
		for _, id := range plan.devices {
			if !p.app.pushOne(p.ctx, p.uid, id, kind, item.sub, p.lang) {
				failed = true
			}
		}
	}
	for _, k := range noticeKinds {
		cfg := plan.channels[k]
		if cfg == nil {
			continue
		}
		deliver := func(lines []string, to []string, vars row, period bool) {
			if len(lines) > 0 {
				lines = append([]string{intro}, lines...)
			}
			if period && plan.summary != "" {
				lines = append(lines, plan.summary)
				vars = merge(vars, row{"period_summary": plan.summary})
			}
			if len(lines) == 0 {
				return
			}
			if !deliverNotice(p.ctx, plan.destinations, k, cfg, noticeMessage{title, strings.Join(lines, "\n"), to, vars, cancel}) {
				failed = true
			}
		}
		switch k {
		case "webhook":
			for i, item := range plan.alerts {
				deliver([]string{item.line}, nil, item.vars, i == 0)
			}
			if len(plan.alerts) == 0 {
				deliver(nil, nil, row{}, true)
			}
		case "email":
			groups := map[string][]string{}
			if plan.summary != "" {
				groups[plan.owner] = []string{}
			}
			for _, item := range plan.alerts {
				seen := []string{}
				for _, email := range append(slices.Clone(item.recipients), splitEmails(str(cfg["other_emails"]))...) {
					if !validEmail(email) || slices.Contains(seen, email) {
						continue
					}
					seen = append(seen, email)
					groups[email] = append(groups[email], item.line)
				}
			}
			for email, lines := range groups {
				deliver(lines, []string{email}, nil, email == plan.owner)
			}
		default:
			lines := []string{}
			for _, item := range plan.alerts {
				lines = append(lines, item.line)
			}
			deliver(lines, nil, nil, true)
		}
	}
	if failed {
		fail(fault(502, "notification_failed", "One or more reminders were not accepted."))
	}
}
