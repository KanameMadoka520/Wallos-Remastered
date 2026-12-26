package main

import (
	"fmt"
	"slices"
	"strings"
	"time"
)

func (p *page) mobileSubscriptions(method string) {
	p.privateGuard()
	a := p.rowIn
	result := row{}
	p.read(func(u *unit) {
		switch method {
		case "subscriptions/get_monthly_cost", "subscriptions/get_period_budget":
			result = u.costDocument(a, method)
			return
		case "subscriptions/get_subscription":
			sub := u.owned("subscriptions", asID(coalesce(a["id"], a["subscription_id"], a["subscriptionId"])))
			if sub["lifecycle_status"] != "active" {
				fail(missing("Subscription"))
			}
			result = row{"title": "subscription", "subscription": u.subscriptionDocuments([]row{sub}, truth(a["convert_currency"]), filters{})[0]}
			return
		}
		f := filters{Members: asIDs(a["member"]), Categories: asIDs(a["category"]), Methods: asIDs(a["payment"]), Sort: filled(a["sort"], "next_payment"),
			Bottom: truth(a["disabled_to_bottom"]), State: trimmed(a["state"]), Paid: filled(a["paidStatus"], trimmed(a["payment_status"])), Page: int64(integer(a["folder_id"]))}
		if !f.valid() || sortColumns[f.Sort] == "" {
			fail(invalid("Invalid subscription filter."))
		}
		subscriptions := []row{}
		ids := []int{u.uid}
		if truth(a["all-user-subscription"]) {
			p.requireAdmin()
			ids = []int{}
			users := u.rows("SELECT id,username,main_currency FROM user WHERE account_status='active' ORDER BY id")
			for _, r := range users {
				ids = append(ids, integer(r["id"]))
			}
			result["users"] = users
		}
		for _, uid := range ids {
			owner := *u
			owner.uid = uid
			subs, _, e := owner.snap(f).subscriptions(false)
			fail(e)
			subscriptions = append(subscriptions, owner.subscriptionDocuments(subs, truth(a["convert_currency"]), f)...)
		}
		result["subscriptions"] = subscriptions
		result["title"] = "subscriptions"
	})
	p.success(result)
}
func (u *unit) subscriptionDocuments(subs []row, convert bool, f filters) []row {
	out := []row{}
	if len(subs) == 0 {
		return out
	}
	members, categories, methods, fx := u.lookup("household"), u.lookup("categories"), u.lookup("payment_methods"), u.lookup("currencies")
	mainID := 0
	if convert || f.Sort == "price" {
		mainID = integer(u.val("SELECT main_currency FROM user WHERE id=?", u.uid))
		if f.Sort == "price" {
			sortByPrice(subs, fx, mainID, f.Bottom, false)
		}
	}
	names := func(ids []int, lookup map[int]row) []string {
		names := []string{}
		for _, id := range ids {
			names = append(names, str(lookup[id]["name"]))
		}
		return names
	}
	for _, state := range u.states(subs) {
		sub := obj(state["subscription"])
		v := presentSubscription(state)
		v["logo"] = sub["logo"]
		v["folder_id"] = sub["subscription_page_id"]
		v["payer_user_ids"] = sub["payer_ids"]
		v["payer_user_names"] = names(ints(sub["payer_ids"]), members)
		v["payer_user_name"] = filled(members[integer(sub["payer_user_id"])]["name"], "Unknown member")
		v["category_names"] = names(ints(sub["category_ids"]), categories)
		v["category_name"] = filled(categories[integer(sub["category_id"])]["name"], "No category")
		v["payment_method_name"] = filled(methods[integer(sub["payment_method_id"])]["name"], "Unknown payment method")
		if convert {
			v["price"] = rounded(priceInMain(sub, fx, mainID), 2)
		}
		v["paid_at"] = nil
		for _, payment := range state["payments"].([]row) {
			if payment["status"] == "paid" && payment["due_date"] == sub["next_payment"] {
				v["paid_at"] = payment["paid_at"]
			}
		}
		out = append(out, v)
	}
	return out
}
func (u *unit) costDocument(a row, method string) row {
	monthly := method == "subscriptions/get_monthly_cost"
	budget := u.budget()
	today := u.today()
	if raw := trimmed(a["reference_date"]); raw != "" {
		day, ok := parseDate(raw)
		if !ok {
			fail(invalid("Invalid reference date."))
		}
		today = day
	}
	start, end := period(today, budget)
	if monthly {
		month := strictInt(coalesce(a["month"], int(today.Month())), 1, 12)
		year := strictInt(coalesce(a["year"], today.Year()), 1, 9999)
		start = time.Date(year, time.Month(month), 1, 0, 0, 0, 0, time.UTC)
		end = start.AddDate(0, 1, -1)
	}
	snap := u.snap(filters{State: "0"})
	subs, ids, e := snap.subscriptions(false)
	fail(e)
	rules, fx, e := snap.pricing(jsonIDs(ids))
	fail(e)
	cur := u.reference("currencies", integer(budget["main_currency"]))
	result := row{"currency_code": cur["code"], "currency_symbol": decoded(cur["symbol"])}
	total, remaining := 0., 0.
	for _, sub := range subs {
		if truth(sub["exclude_from_stats"]) {
			continue
		}
		schedule := recurrence(sub)
		for _, day := range schedule.dates(start, end.AddDate(0, 0, 1), 10000) {
			amount := number(priceAt(sub, schedule, rules[integer(sub["id"])], day, fx)["amount_main"])
			total += amount
			if day >= iso(today) {
				remaining += amount
			}
		}
	}
	if monthly {
		return merge(result, row{"title": "monthly_cost", "monthly_cost": fmt.Sprintf("%.2f", total), "localized_monthly_cost": str(result["currency_symbol"]) + money(total)})
	}
	amount := number(budget["period_budget"])
	return merge(result, omit(budget, "main_currency", "budget", "yearly_budget"), row{"title": "period_budget", "period_start": iso(start), "period_end": iso(end), "period_label": iso(start) + " – " + iso(end), "reference_date": iso(today),
		"amount_needed_this_period": rounded(remaining, 2), "amount_needed_full_period": rounded(total, 2), "amount_remaining_this_period": rounded(max(0, amount-remaining), 2),
		"amount_over_budget": rounded(max(0, remaining-amount), 2), "is_over_budget": amount > 0 && remaining > amount})
}
func mobileForm(a, old row) row {
	data := pick(old, subEditable...)
	for _, key := range []string{"name", "notes", "url"} {
		if data[key] != nil {
			data[key] = decoded(data[key])
		}
	}
	if len(old) == 0 {
		data = row{"cycle": 3, "frequency": 1, "auto_renew": true, "next_payment": a["next_payment"]}
	}
	data = merge(data, pick(a, subEditable...))
	for _, key := range []string{"id", "expected_version", "record_initial_payment", "manual_cycle_used_value_main", "subscription_price_rules_json", "notifications"} {
		if a[key] != nil {
			data[key] = a[key]
		}
	}
	if a["price_rules"] != nil {
		data["subscription_price_rules_json"] = a["price_rules"]
	}
	if a["folder_id"] != nil {
		data["subscription_page_id"] = a["folder_id"]
	}
	if a["payer_user_ids"] != nil {
		data["payer_ids"] = a["payer_user_ids"]
	}
	for _, rel := range relations {
		if a[rel.list] != nil || rel.list == "payer_ids" && a["payer_user_ids"] != nil {
			ids := asIDs(data[rel.list])
			if len(ids) < 1 {
				fail(invalid("Expected at least one relation."))
			}
			if a[rel.primary] == nil {
				data[rel.primary] = ids[0]
			}
		} else if v := a[rel.primary]; v != nil {
			// A legacy scalar edit changes the primary. Retain every existing
			// secondary member or category, while retiring the old primary.
			ids := ints(old[rel.list])
			if len(ids) > 0 {
				ids = ids[1:]
			}
			next := asID(v)
			data[rel.list] = append([]int{next}, slices.DeleteFunc(ids, func(id int) bool { return id == next })...)
		}
	}
	return data
}

func normalizePrimary(data row) {
	for _, rel := range relations {
		v, ok := data[rel.primary]
		if !ok {
			continue
		}
		t := trimmed(v)
		if array(v) != nil || strings.Contains(t, ",") || strings.HasPrefix(t, "[") {
			ids := asIDs(v)
			if len(ids) == 0 {
				delete(data, rel.primary)
				continue
			}
			data[rel.list], data[rel.primary] = ids, ids[0]
		}
	}
}
func (p *page) mobileChangeSub(method string) {
	p.privateGuard()
	a := p.rowIn
	op := strings.TrimPrefix(method, "subscriptions/")
	if op == "set_subscriptions" {
		op = str(a["action"])
		if !slices.Contains([]string{"add", "edit", "delete", "restore"}, op) {
			fail(invalid("Invalid action."))
		}
	}
	if op == "bulk_edit" {
		p.mobileBulk()
		return
	}
	id := 0
	if op != "add" {
		id = asID(coalesce(a["subscriptionId"], a["id"], a["subscription_id"]))
		a["id"] = id
	} else {
		delete(a, "id")
	}
	normalizePrimary(a)
	if op == "add" || op == "edit" {
		if a["logo_url"] != nil {
			a["logo-url"] = a["logo_url"]
		}
		p.chargeUploads()
	}
	mediaOp := op
	if op == "edit" {
		mediaOp = "add"
	}
	files := p.mediaPlan(mediaOp)
	defer files.close()
	result := row{"message": p.t("success")}
	p.write(func(u *unit) {
		var state, old row
		if id != 0 {
			state = u.state(id)
			if a["expected_version"] != nil {
				checkVersion(state, a["expected_version"])
			}
			if op != "restore" {
				old = activeSubscription(state)
			}
		}
		switch op {
		case "add", "edit":
			data := mobileForm(a, old)
			if id == 0 {
				if trimmed(data["start_date"]) == "" {
					data["start_date"] = min(iso(u.now), str(data["next_payment"]))
				}
				if data["payer_user_id"] == nil {
					data["payer_user_id"] = u.val("SELECT min(id) FROM household WHERE user_id=?", u.uid)
				}
				if data["category_id"] == nil {
					data["category_id"] = u.val("SELECT min(id) FROM categories WHERE user_id=?", u.uid)
				}
			}
			if truth(a["remove_logo"]) && files.sub["logo"] == nil {
				files.sub["logo"] = ""
				files.sub["logo_variant"] = ""
			}
			id = u.webFormSub(data)
			files.apply(p, u, id, 0)
		case "clone":
			source := id
			id = u.cloneSub(state, filled(a["name"], decoded(old["name"])))
			u.save("subscriptions", id, pick(old, "logo", "logo_text_color", "logo_variant", "detail_image_urls"))
			files.apply(p, u, id, source)
		case "delete", "restore":
			u.trashSub(obj(state["subscription"]), op == "delete")
		case "renew":
			u.renew(id, filled(a["due_date"], str(old["next_payment"])))
		case "mark_paid", "unmark_paid":
			u.mobilePaid(old, op == "mark_paid", trimmed(a["due_date"]))
		}
		result["id"] = id
		result["subscriptionId"] = id
		result["version"] = version(u.state(id))
	})
	files.commit(p)
	p.success(result)
}

// The app toggles a paid flag without advancing the due date. Represent it in
// the shared ledger. Undo can only touch the still-unchanged entry it created.
func (u *unit) mobilePaid(sub row, mark bool, expected string) {
	sid := integer(sub["id"])
	due := str(sub["next_payment"])
	if integer(sub["cycle"]) == 5 || truth(sub["inactive"]) || expected != "" && expected != due {
		paidFailure("schedule_changed")
	}
	record := u.one("SELECT id,status FROM subscription_payment_records WHERE user_id=? AND subscription_id=? AND due_date=?", u.uid, sid, due)
	if mark {
		if record["status"] == "paid" {
			return
		}
		price := u.price(sub, due)
		pid := u.savePayment(sid, 0, merge(price, row{"due_date": due, "paid_at": iso(u.now), "payment_method_id": sub["payment_method_id"]}), false)
		u.insert("app_paid_marks", row{"payment_id": pid, "after_hash": u.paidState(sid, pid)})
	} else if record != nil {
		pid := integer(record["id"])
		digest := str(u.val("SELECT after_hash FROM app_paid_marks WHERE payment_id=?", pid))
		if digest == "" || !same(digest, u.paidState(sid, pid)) {
			paidFailure("schedule_changed")
		}
		u.deletePayment(sid, pid)
	}
}
func (p *page) mobileBulk() {
	ids := asIDs(p.rowIn["ids"])
	if len(ids) < 1 || len(ids) > 500 {
		fail(invalid("Select between 1 and 500 subscriptions."))
	}
	action := str(p.rowIn["action"])
	value := p.rowIn["value"]
	change := row{}
	switch action {
	case "enable_notifications", "disable_notifications":
		change["notify"] = integer(action == "enable_notifications")
	case "set_notify_days":
		change["notify_days_before"] = strictInt(value, -1, 180)
	case "set_category":
		change["category_ids"] = []int{asID(value)}
	case "set_payment_method":
		change["payment_method_id"] = idValue(strictInt(value, 0, 1<<53-1))
	case "delete":
	default:
		fail(invalid("Invalid bulk action."))
	}
	p.write(func(u *unit) {
		states := u.stateBatch(ids)
		if len(states) != len(ids) {
			fail(invalid("Invalid or duplicate subscription IDs."))
		}
		for _, id := range ids {
			sub := activeSubscription(states[id])
			if action == "delete" {
				u.trashSub(sub, true)
			} else {
				u.saveSub(sub, change)
			}
		}
	})
	p.success(row{"count": len(ids), "message": p.t("success")})
}
