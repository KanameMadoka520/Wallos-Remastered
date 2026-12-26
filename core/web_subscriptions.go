package main

import (
	"errors"
	"math"
	"strconv"
	"strings"
)

func (p *page) endpoint() {
	switch p.path {
	case "endpoints/settings/subscription_preferences":
		p.saveSubscriptionPreferences()
	case "endpoints/media/subscriptionimage":
		p.serveImage()
	case "endpoints/subscription/reorderimages":
		p.sortMedia()
	case "endpoints/user/export_uploaded_images":
		p.exportImages()
	case "endpoints/logos/icon_search", "endpoints/logos/google_search", "endpoints/logos/search", "endpoints/payments/search":
		p.searchIcons()
	case "endpoints/user/export_data":
		p.exportData()
	case "endpoints/user/import_data":
		p.importData()
	case "endpoints/subscriptions/export":
		p.exportSubscriptions()
	case "endpoints/subscriptions/get":
		p.listFragment()
	case "endpoints/subscription/getcalendar":
		var v row
		p.read(func(u *unit) { v = p.subDetails(u, asID(p.rowIn["id"])) })
		p.success(row{"data": v})
	case "endpoints/subscription/exportcalendar":
		p.requirePost()
		p.privateGuard()
		var data string
		p.read(func(u *unit) { data = u.iCalendar(asID(p.rowIn["id"]), false) })
		p.success(row{"ics": data, "name": "Wallos"})
	case "endpoints/user/enable_totp", "endpoints/user/disable_totp":
		p.enrollOTP(p.path == "endpoints/user/enable_totp")
	case "endpoints/agent/keys":
		p.manageKeys()
	case "endpoints/subscriptionpages":
		p.pages()
	case "endpoints/subscriptions/bulkedit":
		p.bulk()
	case "endpoints/user/calendar_token":
		p.calendarToken()
	case "endpoints/subscription/paid", "endpoints/subscription/recordpayment", "endpoints/subscription/updatepayment", "endpoints/subscription/deletepayment", "endpoints/subscription/renew", "endpoints/subscription/paymenthistory":
		p.paymentEndpoint()
	case "endpoints/subscription/add", "endpoints/subscription/clone", "endpoints/subscription/get", "endpoints/subscription/delete", "endpoints/subscription/restore", "endpoints/subscription/permanentdelete", "endpoints/subscription/reordersubscriptions":
		p.subscriptionEndpoint()
	default:
		p.otherEndpoint()
	}
}
func (p *page) manageKeys() {
	p.privateGuard()
	in := p.rowIn
	action := filled(in["action"], "list")
	var result row
	p.with(action == "create" || action == "revoke", func(u *unit) {
		switch action {
		case "create":
			scopes := []string{}
			for _, v := range array(in["scopes"]) {
				scopes = append(scopes, str(v))
			}
			result = u.createKey(str(in["name"]), scopes, integer(coalesce(in["days"], 30)))
		case "revoke":
			id := asID(in["id"])
			confirm(id, in["confirm_id"])
			u.revokeKey(id)
			result = row{"revoked_id": id}
		case "list":
			result = row{"keys": u.listKeys()}
		case "audit":
			result = row{"audit": u.rows("SELECT id,key_id,tool,request_id,status,target_id,changed_fields,created_at FROM agent_audit WHERE user_id=? ORDER BY id DESC LIMIT 100", u.uid)}
		default:
			fail(invalid("Unknown key management action."))
		}
	})
	p.success(row{"result": result})
}

// Folder totals use the same normalized recurring base cost as the dashboard.
// Group before applying filters and card pagination. Missing rates make a
// monetary total unavailable rather than silently mixing denominations.
func (p *page) pageSummary(u *unit, pages []row) row {
	hide, private := truth(p.settings["hide_disabled"]), truth(p.settings["screenshot_privacy_mode"])
	counts := map[int]int{}
	total := 0
	monthly := map[int]float64{}
	missingRate := map[int]bool{}
	main := integer(p.user["main_currency"])
	const query = `SELECT coalesce(s.subscription_page_id,0) AS page, s.cycle,s.frequency,s.currency_id,c.rate,
	 count(*) AS n,sum(CASE WHEN s.inactive=0 AND s.exclude_from_stats=0 AND s.cycle<>5 THEN s.price ELSE 0 END) AS price
	 FROM subscriptions s LEFT JOIN currencies c ON c.user_id=s.user_id AND s.currency_id=c.id
	 WHERE s.user_id=? AND s.lifecycle_status='active' AND (?=0 OR s.inactive=0)
	 GROUP BY 1, s.cycle,s.frequency,s.currency_id`
	for _, group := range u.rows(query, u.uid, integer(hide)) {
		id, n := integer(group["page"]), integer(group["n"])
		counts[id] += n
		total += n
		if private || number(group["price"]) == 0 {
			continue
		}
		rate := number(group["rate"])
		if integer(group["currency_id"]) == main {
			rate = 1
		}
		if rate <= 0 {
			missingRate[id], missingRate[-1] = true, true
			continue
		}
		amount := monthValue(group, number(group["price"])/rate)
		monthly[id] += amount
		monthly[-1] += amount
	}
	code := ""
	if !private && len(pages) > 0 {
		code = str(u.val("SELECT code FROM currencies WHERE id=? AND user_id=?", main, u.uid))
	}
	display := func(id int) string {
		if code == "" {
			return ""
		}
		if missingRate[id] {
			return "—"
		}
		unit := p.t("monthly")
		if p.lang == "en" {
			unit = "mo"
		}
		return moneyCode(monthly[id], code) + " / " + unit
	}
	for _, r := range pages {
		id := integer(r["id"])
		r["subscription_count"] = counts[id]
		r["monthly_total"] = display(id)
	}
	return row{"pages": pages, "counts": row{"all": total, "unassigned": counts[0], "monthly_all": display(-1), "monthly_unassigned": display(0)}}
}
func (u *unit) reorder(table string, ids []int) {
	if len(ids) == 0 || len(ids) > 5000 {
		fail(invalid("Invalid list."))
	}
	column, extra := "sort_order", ""
	if table == "payment_methods" || table == "categories" {
		column = "order"
	} else if table == "subscriptions" {
		extra = " AND lifecycle_status='active'"
	}
	// Some mobile clients send just the methods visible in the picker.
	// Append omitted entries in existing order, rather than assigning the same
	// rank twice. For a filtered card grid, only permute visible positions.
	current := u.rows("SELECT id FROM "+ident(table)+" WHERE user_id=?"+extra+" ORDER BY "+ident(column)+",id", u.uid)
	selected := map[int]bool{}
	for _, id := range ids {
		selected[id] = true
	}
	ordered := make([]int, 0, len(current))
	if table != "subscriptions" {
		ordered = append(ordered, ids...)
	}
	i := 0
	for _, entry := range current {
		id := integer(entry["id"])
		if selected[id] {
			if table == "subscriptions" {
				ordered = append(ordered, ids[i])
			}
			i++
		} else {
			ordered = append(ordered, id)
		}
	}
	if i != len(ids) {
		fail(invalid("Invalid or duplicate identifiers."))
	}
	u.exec("UPDATE "+ident(table)+" AS t SET "+ident(column)+"=seq.key+1 FROM json_each(?) AS seq WHERE t.id=seq.value AND t.user_id=? AND t."+ident(column)+" IS NOT seq.key+1", jsonIDs(ordered), u.uid)
}
func (p *page) pages() {
	p.privateGuard()
	in := p.rowIn
	var result row
	p.with(!p.get(), func(u *unit) {
		var id int
		if !p.get() {
			switch str(in["action"]) {
			case "update", "create":
				if in["action"] == "update" {
					id = asID(in["page_id"])
				}
				id = u.saveReference("subscription_pages", id, pick(in, "name", "color"))
			case "reorder":
				u.reorder("subscription_pages", asIDs(in["page_ids"]))
			case "delete":
				id = asID(in["page_id"])
				u.reference("subscription_pages", id)
				u.exec("UPDATE subscriptions SET subscription_page_id=NULL WHERE user_id=? AND subscription_page_id=?", u.uid, id)
				u.deleteReference("subscription_pages", id)
			default:
				fail(invalid("Invalid page action."))
			}
		}
		result = p.pageSummary(u, u.rows("SELECT id,name,color,sort_order FROM subscription_pages WHERE user_id=? ORDER BY sort_order,id", u.uid))
		result["page_id"] = id
		result["message"] = p.t("success")
		for _, v := range result["pages"].([]row) {
			if integer(v["id"]) == id {
				result["page"] = v
			}
		}
	})
	p.success(result)
}
func (p *page) privateGuard() {
	if truth(p.settings["screenshot_privacy_mode"]) {
		fail(fault(403, "screenshot_privacy_mode_blocked", p.t("screenshot_privacy_mode_blocked")))
	}
}
func (p *page) bulk() {
	p.privateGuard()
	a := p.rowIn
	action := str(a["action"])
	var result row
	p.with(action != "inspect", func(u *unit) {
		if action == "inspect" {
			ids := asIDs(a["ids"])
			if len(ids) == 0 || len(ids) > 50 {
				fail(invalid("Select between 1 and 50 subscriptions."))
			}
			states := u.stateBatch(ids)
			rows := []row{}
			for _, id := range ids {
				activeSubscription(states[id])
				rows = append(rows, pick(presentSubscription(states[id]), "id", "name", "version"))
			}
			result = row{"subscriptions": rows}
			return
		}
		name := "subscriptions_bulk_" + action
		tool := toolByName["wallos_"+name]
		if tool == nil {
			fail(invalid("Invalid action."))
		}
		args := obj(a["arguments"])
		validate(args, obj(tool["inputSchema"]), "arguments")
		digest := version(row{"tool": "wallos_" + name, "arguments": args})
		if old := u.one("SELECT * FROM subscription_bulk_requests WHERE user_id=? AND request_id=?", u.uid, args["request_id"]); old != nil {
			if old["request_hash"] != digest {
				fail(fault(409, "idempotency_conflict", "This request_id is already in use."))
			}
			r, e := readJSON([]byte(str(old["result_json"])))
			fail(e)
			result = obj(r)
			result["replayed"] = true
			return
		}
		preview := truth(args["dry_run"])
		if preview {
			u.exec("SAVEPOINT preview")
		}
		result = u.bulkSubs(name, args, 0)
		result["dry_run"] = preview
		if preview {
			u.exec("ROLLBACK TO preview")
			u.exec("RELEASE preview")
			return
		}
		u.insert("subscription_bulk_requests", row{"user_id": u.uid, "request_id": args["request_id"], "request_hash": digest, "result_json": compact(result), "created_at": u.now.Unix()})
	})
	p.success(row{"result": result})
}
func decimal(v any) float64 {
	n, e := strconv.ParseFloat(strings.ReplaceAll(trimmed(v), ",", "."), 64)
	if e != nil || math.IsNaN(n) || math.IsInf(n, 0) {
		fail(invalid("Invalid number."))
	}
	return n
}
func jsonField(v any) any {
	if s, ok := v.(string); ok {
		if s == "" {
			return nil
		}
		value, e := readJSON([]byte(s))
		if e != nil {
			fail(invalid("Invalid JSON field."))
		}
		return value
	}
	return v
}
func (u *unit) webFormSub(a row) int {
	id := integer(a["id"])
	var old row
	if trimmed(a["id"]) != "" && trimmed(a["id"]) != "0" {
		id = asID(a["id"])
		state := u.state(id)
		old = activeSubscription(state)
		if a["expected_version"] != nil {
			checkVersion(state, a["expected_version"])
		}
	}
	values := pick(a, "name", "start_date", "next_payment", "notes", "url", "cancellation_date")
	if trimmed(a["name"]) == "" || len(str(a["name"])) > 1024 || len(str(a["notes"])) > 256<<10 {
		fail(invalid("Invalid subscription name or notes."))
	}
	values["price"] = decimal(a["price"])
	values["cycle"] = strictInt(a["cycle"], 1, 5)
	values["frequency"] = strictInt(a["frequency"], 1, 366)
	for _, k := range []string{"currency_id", "payment_method_id", "category_id", "payer_user_id"} {
		if k == "payment_method_id" && (trimmed(a[k]) == "" || trimmed(a[k]) == "0") {
			if _, has := a[k]; has || id == 0 {
				values[k] = nil
			}
			continue
		}
		if k == "currency_id" || a[k] != nil {
			values[k] = asID(a[k])
		}
	}
	for _, k := range []string{"payer_ids", "category_ids"} {
		if a[k] != nil {
			values[k] = asIDs(a[k])
		}
	}
	for _, k := range []string{"inactive", "auto_renew", "exclude_from_stats"} {
		values[k] = truth(a[k])
	}
	if values["cycle"] == 5 {
		values["auto_renew"] = false
	}
	values["notify"] = truth(coalesce(a["notifications"], a["notify"]))
	values["notify_days_before"] = max(-1, min(integer(a["notify_days_before"]), 366))
	if v, ok := a["subscription_page_id"]; ok {
		values["subscription_page_id"] = idValue(v)
	}
	values["replacement_subscription_id"] = nil
	if values["inactive"] == true {
		values["replacement_subscription_id"] = idValue(a["replacement_subscription_id"])
	}
	create := id == 0
	id = u.saveSub(old, values)
	sub := u.owned("subscriptions", id)
	if raw, ok := a["subscription_price_rules_json"]; ok {
		rules := jsonField(raw)
		if rules != nil && typeOf(rules) != "array" {
			fail(invalid("Invalid price rules."))
		}
		u.setRules(sub, array(rules))
	}
	if v, ok := a["manual_cycle_used_value_main"]; ok {
		used := 0.
		if trimmed(v) != "" {
			used = rounded(decimal(v), 2)
		}
		w := recurrence(sub).window(u.today())
		if used < 0 || used > 1e9 {
			fail(invalid("Invalid usage."))
		}
		u.save("subscriptions", id, row{"manual_cycle_used_value_main": used, "manual_cycle_used_value_cycle_start": w.Start})
	}
	if create && truth(a["record_initial_payment"]) {
		due := filled(sub["start_date"], str(sub["next_payment"]))
		if !validDate(due) || due > iso(u.now) {
			fail(invalid("Initial payment cannot be in the future."))
		}
		price := u.price(sub, due)
		if number(price["amount_original"]) <= 0 {
			fail(invalid("Payment must be positive."))
		}
		u.savePayment(id, 0, merge(price, row{"due_date": due, "paid_at": due, "payment_method_id": sub["payment_method_id"]}), false)
	}
	return id
}

func (u *unit) purgeSub(sub row) []row {
	id := integer(sub["id"])
	if sub["lifecycle_status"] != "trashed" || integer(sub["user_id"]) != u.uid {
		fail(fault(409, "invalid_state", "Move this subscription to the recycle bin first."))
	}
	images := u.rows("SELECT * FROM subscription_uploaded_images WHERE subscription_id=? AND user_id=?", id, u.uid)
	u.exec("UPDATE subscriptions SET replacement_subscription_id=NULL WHERE user_id=? AND replacement_subscription_id=?", u.uid, id)
	for _, table := range []string{"subscription_payment_records", "subscription_price_rules", "subscription_uploaded_images"} {
		u.exec("DELETE FROM "+table+" WHERE user_id=? AND subscription_id=?", u.uid, id)
	}
	u.exec("DELETE FROM subscriptions WHERE user_id=? AND id=?", u.uid, id)
	return images
}
func (p *page) subscriptionEndpoint() {
	a := p.rowIn
	op := strings.TrimPrefix(p.path, "endpoints/subscription/")
	if op == "get" {
		var result row
		p.read(func(u *unit) { result = p.subDetails(u, asID(a["id"])) })
		p.json(result)
		return
	}
	p.privateGuard()
	var result row
	files := p.mediaPlan(op)
	defer files.close()
	e := capture(func() {
		p.write(func(u *unit) {
			id := integer(a["id"])
			switch op {
			case "add":
				id = u.webFormSub(a)
				files.apply(p, u, id, 0)
			case "clone":
				source := u.state(asID(a["id"]))
				sub := activeSubscription(source)
				id = u.cloneSub(source, decoded(sub["name"]))
				u.save("subscriptions", id, pick(sub, "logo", "logo_text_color", "logo_variant", "detail_image_urls"))
				files.apply(p, u, id, integer(sub["id"]))
			case "delete", "restore":
				u.trashSub(u.owned("subscriptions", asID(a["id"])), op == "delete")
			case "permanentdelete":
				files.remove = u.purgeSub(u.owned("subscriptions", asID(a["id"])))
			case "reordersubscriptions":
				u.reorder("subscriptions", asIDs(a["subscriptionIds"]))
			default:
				fail(invalid("Unsupported action."))
			}
			result = row{"id": id, "subscription_id": id, "message": p.t("success")}
		})
	})
	if e != nil {
		var pr *problem
		if op == "add" || op == "clone" {
			if errors.As(e, &pr) && pr.Code == "not_found" {
				fail(invalid("Invalid subscription reference."))
			}
			if !errors.As(e, &pr) && explain(e).Status == 500 {
				fail(invalid("Subscription or relation could not be saved."))
			}
		}
		fail(e)
	}
	files.commit(p)
	p.success(result)
}
func (u *unit) renew(sid int, expected string) row {
	sub := u.one("SELECT * FROM subscriptions WHERE id=? AND user_id=? AND auto_renew=0 AND inactive=0 AND cycle!=5 AND lifecycle_status='active'", sid, u.uid)
	if sub == nil || sub["next_payment"] != expected || !validDate(expected) {
		paidFailure("schedule_changed")
	}
	s := recurrence(sub)
	if !s.valid {
		paidFailure("schedule_changed")
	}
	if !u.paid(sid, expected) {
		price := u.price(sub, expected)
		if number(price["amount_original"]) > 0 {
			u.savePayment(sid, 0, merge(price, row{"due_date": expected, "paid_at": iso(u.now), "payment_method_id": sub["payment_method_id"]}), false)
		}
	}
	u.advanceAfter(sub, max(expected, iso(u.now)))
	return row{"id": sid}
}

// Rewind only along a connected run of paid dates. An unrelated old payment
// cannot reset a manually edited schedule or skip an unpaid month.
func (u *unit) reconcile(sub row, affected ...string) {
	s := recurrence(sub)
	if !s.valid || s.cycle == 5 {
		return
	}
	id := integer(sub["id"])
	paid := map[string]bool{}
	for _, r := range u.rows("SELECT due_date FROM subscription_payment_records WHERE user_id=? AND subscription_id=? AND status='paid'", u.uid, id) {
		paid[str(r["due_date"])] = true
	}
	k := 0
	for _, v := range affected {
		if !validDate(v) || v >= iso(s.due) {
			continue
		}
		for i := -1; i >= -2400; i-- {
			prev := iso(s.at(s.due, s.anchor, i))
			if prev == v {
				k = min(k, i)
				break
			}
			if prev < v || !paid[prev] {
				break
			}
		}
	}
	for paid[iso(s.at(s.due, s.anchor, k))] {
		k++
		if k > 10000 {
			paidFailure("schedule_changed")
		}
	}
	next := iso(s.at(s.due, s.anchor, k))
	if !validDate(next) {
		paidFailure("schedule_changed")
	}
	fields := row{"next_payment": next}
	if recurrence(merge(sub, fields)).window(u.today()).Start != sub["manual_cycle_used_value_cycle_start"] {
		fields["manual_cycle_used_value_main"] = 0
		fields["manual_cycle_used_value_cycle_start"] = ""
	}
	u.save("subscriptions", id, fields)
}
func (p *page) paymentEndpoint() {
	a := p.rowIn
	op := strings.TrimPrefix(p.path, "endpoints/subscription/")
	p.privateGuard()
	id := asID(a["id"])
	var result row
	preview := truth(a["preview"])
	p.with(op != "paymenthistory" && !(op == "paid" && preview), func(u *unit) {
		switch op {
		case "paid":
			q := u.paidQuote(id, str(a["action"]), str(a["expected_due_date"]), integer(a["payment_id"]))
			if preview {
				result = row{"quote": q}
				return
			}
			if !same(str(a["version"]), str(q["version"])) {
				paidFailure("schedule_changed")
			}
			result = u.applyPaid(q)
		case "renew":
			result = u.renew(id, str(a["expected_due_date"]))
		case "paymenthistory":
			result = u.paymentHistory(id, a)
		case "recordpayment", "updatepayment", "deletepayment":
			sub := u.owned("subscriptions", id)
			var pid int
			var dates []string
			if op != "recordpayment" {
				pid = asID(a["record_id"])
				dates = append(dates, str(u.payment(id, pid)["due_date"]))
			}
			if op == "deletepayment" {
				u.deletePayment(id, pid)
			} else {
				due := filled(a["due_date"], str(a["paid_at"]))
				data := merge(a, row{"due_date": due, "amount_original": decimal(a["amount_original"]), "payment_method_id": coalesce(idValue(a["payment_method_id"]), sub["payment_method_id"]), "currency_id": coalesce(idValue(a["currency_id"]), sub["currency_id"])})
				pid = u.savePayment(id, pid, data, false)
				dates = append(dates, due)
			}
			u.reconcile(sub, dates...)
			result = row{"record_id": pid}
		default:
			fail(invalid("Unsupported payment action."))
		}
	})
	p.success(merge(row{"message": p.t("success")}, result))
}
