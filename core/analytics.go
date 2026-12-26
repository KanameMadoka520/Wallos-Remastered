package main

import (
	"slices"
	"time"
)

// A calendar can show past recurrences. A forecast may never project backwards
// past next_payment or repeat a manual purchase.
func (s schedule) forecast(from, end time.Time, auto bool) []string {
	if !s.valid {
		return nil
	}
	if s.cycle == 5 || !auto {
		if !s.due.Before(s.start) && !s.due.Before(from) && s.due.Before(end) {
			return []string{iso(s.due)}
		}
		return nil
	}
	if s.due.After(from) {
		from = s.due
	}
	if s.start.After(from) {
		from = s.start
	}
	if !from.Before(end) {
		return nil
	}
	dates := []string{}
	for k := s.distance(s.due, from); ; k++ {
		d := s.at(s.due, s.anchor, k)
		if !d.Before(end) {
			break
		}
		if !d.Before(from) {
			dates = append(dates, iso(d))
		}
	}
	return dates
}

// Equal allocation is a presentation rule. It never mutates the ledger.
func shareFor(r row, f filters) float64 {
	share := 1.0
	for _, axis := range []struct {
		refs  []int
		field string
	}{{f.Members, "payer_ids"}, {f.Categories, "category_ids"}} {
		if len(axis.refs) == 0 {
			continue
		}
		ids, _ := r[axis.field].([]int)
		if !slices.Contains(ids, axis.refs[0]) {
			return 0
		}
		share /= float64(len(ids))
	}
	return share
}

func reportAmount(p row) float64 {
	if v, ok := p["report_amount"]; ok {
		return number(v)
	}
	return number(p["amount_main_snapshot"])
}

type analysisSource struct {
	subscriptions []row
	rates         map[int]row
	rules         map[int][]row
}

func (s snapshot) analytics() (row, error) { return s.analyze(nil) }

// Supply the same snapshot to the dashboard so it can include non-statistical
// upcoming events without querying subscriptions, exchanges and links twice.
func (s snapshot) analyze(source *analysisSource) (row, error) {
	f := s.q.Filter
	if len(f.Members) > 1 || len(f.Categories) > 1 || len(f.Methods) > 1 || f.State != "" || f.Page != 0 || f.Renewal != "" || f.Paid != "" {
		return nil, errInvalid
	}
	filtered := len(f.Members)+len(f.Categories)+len(f.Methods) > 0
	today, _ := parseDate(s.q.Today)
	periodEnd, ok := parseDate(s.q.PeriodEnd)
	if !ok || periodEnd.Before(today) || days(today, periodEnd) > 31 {
		return nil, errInvalid
	}
	year := today.Format("2006")
	monthStart := time.Date(today.Year(), today.Month(), 1, 0, 0, 0, 0, time.UTC)
	end := monthStart.AddDate(0, 13, 0)
	nextMonth := iso(monthStart.AddDate(0, 1, 0))
	all, allIDs, err := s.readSubscriptions(false, source != nil)
	if err != nil {
		return nil, err
	}
	subs := make([]row, 0, len(all))
	subIDs := make([]int, 0, len(all))
	for i, sub := range all {
		if !truth(sub["exclude_from_stats"]) {
			subs = append(subs, sub)
			subIDs = append(subIDs, allIDs[i])
		}
	}
	ids := jsonIDs(subIDs)
	linked, linkedIDs := subs, ids
	if source != nil {
		linked, linkedIDs = all, jsonIDs(allIDs)
	}
	if err = s.relations(linked, linkedIDs); err != nil {
		return nil, err
	}
	rules, rates, err := s.pricing(linkedIDs)
	if err != nil {
		return nil, err
	}
	if source != nil {
		*source = analysisSource{all, rates, rules}
	}
	shares := map[int]float64{}
	for i, r := range subs {
		shares[subIDs[i]] = shareFor(r, f)
	}

	// Keep the paid-at axis separate from the due-date axis. Historical records
	// of a trashed item still count in the account total, just like pre-upgrade.
	records := []row{}
	previous := []row{}
	rateByCode := map[string]float64{}
	for _, currency := range rates {
		rateByCode[str(currency["code"])] = number(currency["rate"])
	}
	mainCode := str(rates[int(s.mainID)]["code"])
	since := year + "-01-01"
	if s.periodStart != "" && s.periodStart < since {
		since = s.periodStart
	}
	paid := map[int]map[string]bool{}
	stmt := `SELECT p.id,p.subscription_id,p.due_date,p.paid_at,p.amount_original,p.currency_code_snapshot,
 p.main_currency_code_snapshot,p.fx_rate_to_main_snapshot,p.amount_main_snapshot,p.payment_method_id,
 p.status,p.note,p.created_at,s.name AS subscription_name
 FROM subscription_payment_records p JOIN subscriptions s ON s.id=p.subscription_id AND s.user_id=p.user_id
 WHERE p.user_id=? AND p.status='paid' AND s.exclude_from_stats=0 AND p.paid_at>=? AND p.paid_at<=?`
	args := []any{s.q.Account, since, year + "-12-31"}
	if filtered {
		stmt += " AND p.subscription_id IN (SELECT value FROM json_each(?))"
		args = append(args, ids)
	}
	err = s.scan(stmt+" ORDER BY p.paid_at DESC,p.id DESC", args, func(r row) {
		_, convertible := paymentInfo(r)
		r["main_currency_conversion_available"] = convertible
		// Ledger snapshots stay untouched. Convert their original main
		// amounts only for comparisons in a different current currency.
		if code := str(r["main_currency_code_snapshot"]); code != "" && mainCode != "" && code != mainCode {
			if rate := rateByCode[code]; positiveRate(rate) {
				r["report_amount"] = number(r["amount_main_snapshot"]) / rate
			} else if rate := rateByCode[str(r["currency_code_snapshot"])]; positiveRate(rate) {
				r["report_amount"] = number(r["amount_original"]) / rate
			} else {
				r["report_amount"] = nil
				r["main_currency_conversion_available"] = false
			}
		}
		if str(r["paid_at"]) < year+"-01-01" {
			previous = append(previous, r)
		} else {
			records = append(records, r)
		}
	})
	if err != nil {
		return nil, err
	}
	err = s.scan(`SELECT subscription_id,due_date FROM subscription_payment_records WHERE user_id=? AND status='paid'
 AND subscription_id IN (SELECT value FROM json_each(?)) AND due_date>=? AND due_date<?`,
		[]any{s.q.Account, ids, iso(today), iso(end)}, func(r row) {
			id := integer(r["subscription_id"])
			if paid[id] == nil {
				paid[id] = map[string]bool{}
			}
			paid[id][str(r["due_date"])] = true
		})
	if err != nil {
		return nil, err
	}

	// Fuse the current-month, year-end, pay-period and rolling twelve-month
	// passes. Only current-year line items are needed for interactive breakdowns.
	yearItems := map[int][]row{}
	periodItems := map[int][]row{}
	projection := map[string]float64{}
	periodAmount := 0.0
	for i, r := range subs {
		if integer(r["inactive"]) != 0 {
			continue
		}
		id := subIDs[i]
		sch := recurrence(r)
		raw := number(r["price"])
		if rate := number(rates[integer(r["currency_id"])]["rate"]); rate > 0 {
			raw /= rate
		}
		for _, date := range sch.forecast(today, end, integer(r["auto_renew"]) == 1) {
			if paid[id][date] {
				continue
			}
			var effective row
			line := raw
			if len(rules[id]) != 0 || date[:4] == year {
				effective = priceAt(r, sch, rules[id], date, rates)
				if len(rules[id]) != 0 {
					line = number(effective["amount_main"])
				}
			}
			if date <= s.q.PeriodEnd {
				periodAmount += line * shares[id]
				periodItems[id] = append(periodItems[id], row{"date": date, "amount_main": line})
			}
			if date >= nextMonth {
				projection[date[:7]] += line * shares[id]
			}
			if date[:4] == year {
				yearItems[id] = append(yearItems[id], row{"date": date, "amount_main": effective["amount_main"], "matched_rule": effective["matched_rule"]})
			}
		}
	}
	return row{"subscriptions": subs, "actual": records, "period_previous": previous, "period_items": periodItems, "year_items": yearItems, "projection": projection,
		"period_amount": rounded(periodAmount, 2), "shares": shares}, nil
}
