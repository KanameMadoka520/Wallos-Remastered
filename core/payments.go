package main

import (
	"strings"
)

func (u *unit) payment(sid, id int) row {
	r := u.must("Payment", "SELECT * FROM subscription_payment_records WHERE id=? AND subscription_id=? AND user_id=?", id, sid, u.uid)
	return presentPayment(r)
}
func presentPayment(r row) row {
	r = omit(r, "user_id")
	_, r["main_currency_conversion_available"] = paymentInfo(r)
	return r
}
func (u *unit) paid(sid int, date string) bool {
	return u.val("SELECT 1 FROM subscription_payment_records WHERE user_id=? AND subscription_id=? AND due_date=? AND status='paid' LIMIT 1", u.uid, sid, date) != nil
}
func (u *unit) savePayment(sid, id int, data row, advance bool) int {
	sub := u.owned("subscriptions", sid)
	if sub["lifecycle_status"] != "active" {
		fail(fault(409, "in_recycle_bin", "Restore the subscription before editing."))
	}
	if id > 0 {
		u.payment(sid, id)
	}
	due, when := trimmed(data["due_date"]), trimmed(data["paid_at"])
	if !validDate(due) || !validDate(when) || when > iso(u.now) {
		fail(invalid("Invalid payment date. paid_at must not be in the future."))
	}
	amount := number(data["amount_original"])
	if !(amount > 0 && amount <= 1e9) {
		fail(invalid("Invalid payment amount."))
	}
	cid, method := integer(data["currency_id"]), integer(data["payment_method_id"])
	currency := u.reference("currencies", cid)
	if method > 0 {
		u.reference("payment_methods", method)
	} else if method < 0 {
		fail(invalid("Invalid payment method."))
	}
	main := u.reference("currencies", integer(u.budget()["main_currency"]))
	rate := number(currency["rate"])
	if !positiveRate(rate) {
		fail(invalid("Missing exchange rate."))
	}
	if u.val("SELECT 1 FROM subscription_payment_records WHERE user_id=? AND subscription_id=? AND due_date=? AND id<>? LIMIT 1", u.uid, sid, due, id) != nil {
		fail(fault(409, "duplicate_payment", "A payment for this due date already exists. Read it and update it instead."))
	}
	fields := row{"subscription_id": sid, "due_date": due, "paid_at": when, "amount_original": amount, "currency_id": cid,
		"currency_code_snapshot": currency["code"], "main_currency_code_snapshot": main["code"], "fx_rate_to_main_snapshot": rate,
		"amount_main_snapshot": amount / rate, "payment_method_id": method, "status": "paid", "note": trimmed(data["note"])}
	// A note-only edit must not revalue an old payment at today's exchange rate.
	if id > 0 {
		prior := u.payment(sid, id)
		if integer(prior["currency_id"]) == cid && number(prior["amount_original"]) == amount {
			for _, k := range []string{"currency_code_snapshot", "main_currency_code_snapshot", "fx_rate_to_main_snapshot", "amount_main_snapshot"} {
				fields[k] = prior[k]
			}
		}
	}
	id = u.save("subscription_payment_records", id, fields)
	if advance {
		u.advanceAfter(sub, due)
	}
	return id
}
func (u *unit) advanceAfter(sub row, due string) {
	s := recurrence(sub)
	d, ok := parseDate(due)
	if !s.valid || s.cycle == 5 || !ok || s.due.After(d) {
		return
	}
	k := s.distance(s.due, d)
	if !s.at(s.due, s.anchor, k).After(d) {
		k++
	}
	if k > 10000 {
		fail(fault(400, "schedule_range_exceeded", "Schedule advance exceeds 10,000 cycles."))
	}
	next := s.at(s.due, s.anchor, k)
	if !next.After(d) || !validDate(iso(next)) {
		paidFailure("schedule_changed")
	}
	patch := row{"next_payment": iso(next)}
	if (s.cycle == 3 || s.cycle == 4) && sub["anchor_date"] == nil && s.anchor.Day() > 28 {
		patch["anchor_date"] = iso(s.anchor)
	}
	u.save("subscriptions", integer(sub["id"]), patch)
}

func (u *unit) price(sub row, date string) row {
	sid := integer(sub["id"])
	snap := snapshot{ctx: u.ctx, tx: u.tx, q: request{Account: int64(u.uid)}}
	rules, rates, e := snap.pricing(jsonIDs([]int{sid}))
	fail(e)
	return priceAt(sub, recurrence(sub), rules[sid], date, rates)
}
func paidFailure(code string) {
	fail(fault(409, code, "Payment is unavailable or changed. Read the current subscription and payment history."))
}
func (u *unit) paidState(sid, pid int) string {
	state := u.one(`SELECT s.next_payment,s.start_date,s.cycle,s.frequency,s.price,s.currency_id AS sub_currency,
 s.payment_method_id AS sub_method,s.lifecycle_status,s.inactive,p.*
 FROM subscriptions s JOIN subscription_payment_records p ON s.id=p.subscription_id AND s.user_id=p.user_id
 WHERE s.user_id=? AND s.id=? AND p.id=?`, u.uid, sid, pid)
	if state == nil {
		paidFailure("schedule_changed")
	}
	return version(state)
}
func (u *unit) latestPaid(sid int) row {
	return u.one(`SELECT a.*,p.due_date,p.amount_original,p.currency_code_snapshot FROM subscription_paid_actions a
 JOIN subscription_payment_records p ON p.id=a.payment_id AND p.user_id=a.user_id AND p.subscription_id=a.subscription_id
 WHERE a.user_id=? AND a.subscription_id=? ORDER BY a.payment_id DESC LIMIT 1`, u.uid, sid)
}
func (u *unit) paidQuote(sid int, action, due string, pid int) row {
	sub := u.one("SELECT * FROM subscriptions WHERE id=? AND user_id=? AND lifecycle_status='active' AND inactive=0", sid, u.uid)
	if sub == nil || !validDate(due) || str(sub["next_payment"]) != due {
		paidFailure("schedule_changed")
	}
	quote := row{"id": sid, "action": action, "due_date": due, "name": decoded(sub["name"]), "payment_method_id": sub["payment_method_id"]}
	switch action {
	case "mark":
		if u.paid(sid, due) {
			paidFailure("already_paid")
		}
		price := u.price(sub, due)
		if number(price["amount_original"]) <= 0 || str(price["currency_code"]) == "" {
			paidFailure("no_amount")
		}
		s := recurrence(sub)
		next := due
		if !s.valid {
			paidFailure("schedule_changed")
		}
		if s.cycle != 5 {
			for k := 1; ; k++ {
				d := s.at(s.due, s.anchor, k)
				if k > 10000 || !validDate(iso(d)) || !d.After(s.due) {
					paidFailure("schedule_changed")
				}
				next = iso(d)
				if !u.paid(sid, next) {
					break
				}
			}
		}
		quote = merge(quote, row{"amount": price["amount_original"], "currency": price["currency_code"], "currency_id": price["currency_id"], "next_payment": next, "paid_at": iso(u.now)})
	case "undo":
		entry := u.latestPaid(sid)
		if pid < 1 || integer(entry["payment_id"]) != pid || !same(str(entry["after_hash"]), u.paidState(sid, pid)) {
			paidFailure("schedule_changed")
		}
		previous, e := readJSON([]byte(str(entry["previous_state"])))
		if e != nil || obj(previous)["next_payment"] != entry["due_date"] {
			paidFailure("schedule_changed")
		}
		quote = merge(quote, row{"payment_id": pid, "amount": entry["amount_original"], "currency": entry["currency_code_snapshot"], "next_payment": entry["due_date"]})
	default:
		paidFailure("invalid_action")
	}
	return versioned(quote)
}
func (u *unit) deletePayment(sid, pid int) {
	n, e := u.exec("DELETE FROM subscription_payment_records WHERE user_id=? AND subscription_id=? AND id=?", u.uid, sid, pid).RowsAffected()
	fail(e)
	if n != 1 {
		fail(missing("Payment"))
	}
}
func (u *unit) applyPaid(quote row) row {
	sid := integer(quote["id"])
	pid := integer(quote["payment_id"])
	undo := quote["action"] == "undo"
	if undo {
		u.deletePayment(sid, pid)
	} else {
		pid = u.savePayment(sid, 0, merge(quote, row{"amount_original": quote["amount"]}), false)
	}
	if quote["next_payment"] != quote["due_date"] {
		if u.edit("subscriptions", row{"next_payment": quote["next_payment"]}, "id=? AND user_id=? AND next_payment=?", sid, u.uid, quote["due_date"]) != 1 {
			paidFailure("schedule_changed")
		}
	}
	if !undo {
		u.insert("subscription_paid_actions", row{"payment_id": pid, "user_id": u.uid, "subscription_id": sid, "previous_state": compact(row{"next_payment": quote["due_date"]}), "after_hash": u.paidState(sid, pid), "created_at": u.now.Unix()})
	}
	return row{"id": sid, "payment_id": pid, "next_payment": quote["next_payment"], "amount": quote["amount"], "currency": quote["currency"], "undone": undo}
}

func (u *unit) searchPayments(a row, summary bool) row {
	from, to := str(a["from"]), str(a["to"])
	if from != "" && to != "" && from > to {
		fail(invalid("Invalid date range."))
	}
	clause := " FROM subscription_payment_records p JOIN subscriptions s ON s.id=p.subscription_id AND s.user_id=p.user_id WHERE p.user_id=? AND p.id>?"
	args := []any{u.uid, integer(a["after_id"])}
	for k, cond := range map[string]string{"from": "p.paid_at>=", "to": "p.paid_at<=", "subscription_id": "p.subscription_id=", "payment_method_id": "p.payment_method_id="} {
		if a[k] != nil {
			clause += " AND " + cond + "?"
			args = append(args, a[k])
		}
	}
	if summary {
		res := row{"from": from, "to": to}
		for label, field := range map[string]string{"original": "currency_code_snapshot,round(sum(p.amount_original),2)", "main": "main_currency_code_snapshot,round(sum(p.amount_main_snapshot),2)"} {
			parts := strings.SplitN(field, ",", 2)
			res[label] = u.rows("SELECT p."+parts[0]+" AS code,"+parts[1]+" AS total,count(*) AS payments"+clause+" AND p.status='paid' GROUP BY p."+parts[0]+" ORDER BY code", args...)
		}
		return res
	}
	limit := integer(coalesce(a["limit"], 50))
	records := u.rows("SELECT p.*"+clause+" ORDER BY p.id LIMIT ?", append(args, limit+1)...)
	for i, r := range records {
		records[i] = versioned(presentPayment(r))
	}
	return pageResult("payments", records, limit)
}
func (u *unit) paymentTool(name string, a row) row {
	sid, id := integer(a["subscription_id"]), integer(a["id"])
	if sid > 0 {
		u.owned("subscriptions", sid)
	}
	switch name {
	case "payments_list", "payments_search", "payments_summary":
		return u.searchPayments(a, name == "payments_summary")
	}
	state := u.state(sid)
	sub := activeSubscription(state)
	if name == "payments_quote" {
		quote := u.paidQuote(sid, str(a["action"]), str(sub["next_payment"]), integer(a["payment_id"]))
		return row{"quote": quote, "subscription_version": version(state)}
	}
	if name == "payments_update" || name == "payments_delete" {
		checkVersion(u.payment(sid, id), a["expected_version"])
	} else {
		checkVersion(state, a["expected_version"])
	}
	out := row{}
	switch name {
	case "payments_mark_paid", "payments_undo_paid":
		action := "mark"
		if name == "payments_undo_paid" {
			confirm(id, a["confirm_id"])
			action = "undo"
		}
		out = u.applyPaid(u.paidQuote(sid, action, str(a["expected_due_date"]), id))
	case "payments_delete":
		confirm(id, a["confirm_id"])
		u.deletePayment(sid, id)
		out["deleted_id"] = id
	case "payments_create", "payments_update":
		id = u.savePayment(sid, id, obj(a["data"]), a["advance_next_payment"] == true)
		out["payment"] = versioned(u.payment(sid, id))
	default:
		fail(invalid("Unknown tool."))
	}
	out["subscription_version"] = version(u.state(sid))
	return out
}
