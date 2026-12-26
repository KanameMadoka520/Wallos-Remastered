package main

import (
	"math"
	"slices"
	"strings"
	"time"
)

// Fetch all dependent rows once per page. Never join two one-to-many
// collections: that would multiply dates, amounts and version inputs.
func (u *unit) states(subs []row) []row {
	states := make([]row, 0, len(subs))
	ids := make([]int, 0, len(subs))
	lookup := make(map[int]row)
	if len(subs) == 0 {
		return states
	}
	for _, sub := range subs {
		id := integer(sub["id"])
		if integer(sub["user_id"]) != u.uid || id < 1 || lookup[id] != nil {
			fail(missing("Subscription"))
		}
		ids = append(ids, id)
		// Do not invalidate optimistic versions created before billing anchors.
		if sub["anchor_date"] == nil {
			delete(sub, "anchor_date")
		}
		v := row{"subscription": sub, "price_rules": []row{}, "payments": []row{}}
		lookup[id] = v
		states = append(states, v)
	}
	group := jsonIDs(ids)
	snap := snapshot{ctx: u.ctx, tx: u.tx, q: request{Account: int64(u.uid)}}
	fail(snap.relations(subs, group))
	for _, item := range []struct{ key, table, order string }{{"price_rules", "subscription_price_rules", "priority,id"}, {"payments", "subscription_payment_records", "id"}} {
		fail(scanRows(u.ctx, u.tx, "SELECT * FROM "+item.table+" WHERE user_id=? AND subscription_id IN (SELECT value FROM json_each(?)) ORDER BY "+item.order, []any{u.uid, group}, func(r row) {
			state := lookup[integer(r["subscription_id"])]
			state[item.key] = append(state[item.key].([]row), r)
		}))
	}
	return states
}
func (u *unit) state(id int) row { return u.states([]row{u.owned("subscriptions", id)})[0] }
func (u *unit) stateBatch(ids []int) map[int]row {
	vals := u.states(u.rows("SELECT * FROM subscriptions WHERE user_id=? AND id IN (SELECT value FROM json_each(?))", u.uid, jsonIDs(ids)))
	res := map[int]row{}
	for _, v := range vals {
		res[integer(obj(v["subscription"])["id"])] = v
	}
	return res
}
func activeSubscription(state row) row {
	r := obj(state["subscription"])
	if r == nil {
		fail(missing("Subscription"))
	}
	if r["lifecycle_status"] != "active" {
		fail(fault(409, "in_recycle_bin", "Restore the subscription before editing."))
	}
	return r
}
func presentSubscription(state row) row {
	r := omit(obj(state["subscription"]), "logo", "logo_variant", "detail_image")
	for _, k := range []string{"name", "notes", "url"} {
		r[k] = decoded(r[k])
	}
	r["price_rules"] = state["price_rules"]
	r["version"] = version(state)
	return r
}
func (u *unit) listPage(a row, upcoming, compactOnly bool) row {
	limit := integer(coalesce(a["limit"], 50))
	columns := "*"
	if compactOnly {
		columns = "id,name,next_payment,anchor_date,start_date,cycle,frequency,auto_renew,inactive,lifecycle_status,currency_id,price"
	}
	query := "SELECT " + columns + " FROM subscriptions WHERE user_id=? AND id>?"
	args := []any{u.uid, integer(a["after_id"])}
	if status := filled(a["status"], "active"); status != "all" {
		query += " AND lifecycle_status=?"
		args = append(args, status)
	}
	if a["query"] != nil {
		field := filled(a["query_field"], "name")
		conditions := []string{}
		for _, col := range []string{"name", "notes", "url"} {
			if field == "all" || col == field {
				conditions = append(conditions, "instr(lower("+col+"),lower(?))>0")
				args = append(args, stored(a["query"]))
			}
		}
		if len(conditions) == 0 {
			fail(invalid("Invalid search field."))
		}
		query += " AND (" + strings.Join(conditions, " OR ") + ")"
	}
	for _, rel := range relations {
		if id := a[rel.primary]; id != nil {
			query += " AND (" + rel.primary + "=? OR EXISTS (SELECT 1 FROM " + rel.table + " r WHERE r.subscription_id=subscriptions.id AND r." + rel.column + "=?))"
			args = append(args, id, id)
		}
	}
	for _, k := range []string{"subscription_page_id", "payment_method_id", "inactive", "auto_renew"} {
		if v := a[k]; v != nil {
			query += " AND " + k + "=?"
			args = append(args, v)
		}
	}
	if state := str(a["payment_status"]); state != "" {
		query += " AND " + paidForDue("subscriptions") + "=?"
		args = append(args, state == "paid")
	}
	if upcoming {
		query += " AND inactive=0 AND next_payment<=? AND next_payment<>''"
		args = append(args, iso(u.now.AddDate(0, 0, integer(coalesce(a["days"], 30)))))
		if a["include_overdue"] == false {
			query += " AND next_payment>=?"
			args = append(args, iso(u.now))
		}
	}
	rows := u.rows(query+" ORDER BY id LIMIT ?", append(args, limit+1)...)
	return pageResult("subscriptions", rows, limit)
}
func (u *unit) listTool(a row, upcoming bool) row {
	page := u.listPage(a, upcoming, false)
	subs := page["subscriptions"].([]row)
	for i, s := range u.states(subs) {
		subs[i] = presentSubscription(s)
	}
	return page
}

type relation struct{ list, primary, table, column, ref string }

var relations = []relation{
	{"payer_ids", "payer_user_id", "subscription_payers", "payer_id", "household"},
	{"category_ids", "category_id", "subscription_categories", "category_id", "categories"},
}

func (u *unit) relationIDs(rel relation, changes, old row) []int {
	ids := ints(old[rel.list])
	if v, ok := changes[rel.list]; ok {
		ids = ints(v)
		if primary, ok := changes[rel.primary]; ok && (len(ids) == 0 || integer(primary) != ids[0]) {
			fail(invalid("Primary reference must match the first list entry."))
		}
	} else if v, ok := changes[rel.primary]; ok {
		ids = append([]int{integer(v)}, ids...)
	}
	res := []int{}
	for _, id := range ids {
		if id <= 0 {
			fail(invalid("Invalid reference ID."))
		}
		if !slices.Contains(res, id) {
			res = append(res, id)
		}
	}
	if len(res) < 1 || len(res) > 100 {
		fail(invalid("Select between 1 and 100 references."))
	}
	if integer(u.val("SELECT count(*) FROM "+rel.ref+" WHERE user_id=? AND id IN (SELECT value FROM json_each(?))", u.uid, jsonIDs(res))) != len(res) {
		fail(missing("Reference"))
	}
	// An unrelated edit and a legacy round trip keep the original links.
	if rel.list == "category_ids" && len(res) > 1 && !slices.Equal(res, ints(old[rel.list])) {
		fallback := uncategorizedCategory(u.rows("SELECT id,name FROM categories WHERE user_id=? ORDER BY id LIMIT 1", u.uid))
		if fallback > 0 {
			res = slices.DeleteFunc(res, func(id int) bool { return id == fallback })
		}
	}
	return res
}
func (u *unit) syncRelations(id int, ids map[string][]int) {
	for _, rel := range relations {
		u.exec("DELETE FROM "+rel.table+" WHERE subscription_id=?", id)
		u.exec("INSERT INTO "+rel.table+"(subscription_id,"+rel.column+",position) SELECT ?,value,key FROM json_each(?)", id, jsonIDs(ids[rel.list]))
	}
}

var subEditable = []string{"name", "price", "currency_id", "next_payment", "start_date", "anchor_date", "cycle", "frequency", "notes", "url", "payment_method_id", "payer_user_id", "category_id", "payer_ids", "category_ids", "subscription_page_id", "replacement_subscription_id", "notify", "notify_days_before", "inactive", "exclude_from_stats", "auto_renew", "cancellation_date"}

func (u *unit) saveSub(old row, data row) int {
	id := integer(old["id"])
	fields := pick(data, subEditable...)
	if len(fields) == 0 || len(fields) != len(data) {
		fail(invalid("Unsupported or empty subscription fields."))
	}
	if id > 0 && (integer(old["user_id"]) != u.uid || old["lifecycle_status"] != "active") {
		fail(missing("Subscription"))
	}
	ids := map[string][]int{}
	for _, rel := range relations {
		vals := u.relationIDs(rel, fields, old)
		fields[rel.primary] = vals[0]
		ids[rel.list] = vals
		delete(fields, rel.list)
	}
	for _, k := range []string{"name", "notes", "url"} {
		if fields[k] != nil {
			if strings.ContainsRune(str(fields[k]), 0) {
				fail(invalid("Null bytes are forbidden."))
			}
			fields[k] = stored(fields[k])
		}
	}
	if id == 0 {
		fields = merge(row{"notes": "", "url": "", "notify": 0, "notify_days_before": 0, "inactive": 0, "auto_renew": integer(fields["cycle"]) != 5, "exclude_from_stats": 0, "lifecycle_status": "active", "sort_order": u.nextOrder("subscriptions")}, fields)
	}
	if anchor := str(fields["anchor_date"]); anchor != "" && !validDate(anchor) {
		fail(invalid("Invalid billing anchor."))
	}
	if fields["next_payment"] != nil && old["next_payment"] != fields["next_payment"] {
		if _, specified := fields["anchor_date"]; !specified {
			fields["anchor_date"] = nil
		}
	}
	sub := merge(old, fields)
	if trimmed(sub["name"]) == "" {
		fail(invalid("Name cannot be blank."))
	}
	if p := number(sub["price"]); math.IsNaN(p) || p < 0 || p > 1e9 {
		fail(invalid("Invalid price."))
	}
	for _, kind := range []string{"currencies", "payment_methods", "subscription_pages"} {
		field := refColumn[kind]
		if (kind == "subscription_pages" || kind == "payment_methods") && sub[field] == nil {
			continue
		}
		u.reference(kind, integer(sub[field]))
	}
	start, due := str(sub["start_date"]), str(sub["next_payment"])
	if !validDate(due) || start != "" && (!validDate(start) || start > due) {
		fail(invalid("Invalid date range. start_date must not be after next_payment."))
	}
	if s := str(sub["cancellation_date"]); s != "" && !validDate(s) {
		fail(invalid("Invalid cancellation date."))
	}
	if s := decoded(sub["url"]); s != "" && !webURL(s) {
		if sub["url"] != old["url"] {
			if !strings.Contains(s, ".") || strings.Contains(s, ":") || !webURL("https://"+s) {
				fail(invalid("Use an HTTP(S) URL without embedded credentials."))
			}
			fields["url"] = stored("https://" + s)
		}
	}
	if rid := integer(sub["replacement_subscription_id"]); rid != 0 {
		alt := u.owned("subscriptions", rid)
		if rid == id || alt["lifecycle_status"] != "active" || integer(sub["inactive"]) != 1 {
			fail(invalid("Replacement must be a different active owned subscription and requires inactive=true."))
		}
	}
	if !recurrence(sub).valid || integer(sub["frequency"]) > 10000 {
		fail(invalid("Invalid billing interval."))
	}
	if integer(sub["cycle"]) == 5 && integer(sub["auto_renew"]) == 1 {
		fail(invalid("One-time subscriptions require auto_renew=false."))
	}
	id = u.save("subscriptions", id, fields)
	u.syncRelations(id, ids)
	return id
}

func (u *unit) trashSub(sub row, trash bool) {
	id := integer(sub["id"])
	if integer(sub["user_id"]) != u.uid {
		fail(missing("Subscription"))
	}
	if trash {
		if sub["lifecycle_status"] != "active" {
			fail(fault(409, "invalid_state", "Subscription is already in the recycle bin."))
		}
		u.save("subscriptions", id, row{"lifecycle_status": "trashed", "trashed_at": u.now.Format(time.DateTime), "scheduled_delete_at": u.now.AddDate(0, 0, 180).Format(time.DateTime)})
		u.exec("UPDATE subscriptions SET replacement_subscription_id=NULL WHERE user_id=? AND replacement_subscription_id=?", u.uid, id)
	} else {
		if sub["lifecycle_status"] != "trashed" {
			fail(fault(409, "invalid_state", "Subscription is not in the recycle bin."))
		}
		u.save("subscriptions", id, row{"lifecycle_status": "active", "trashed_at": "", "scheduled_delete_at": ""})
	}
}

func (u *unit) setRules(sub row, entries []any) {
	id := integer(sub["id"])
	if id < 1 || integer(sub["user_id"]) != u.uid {
		fail(missing("Subscription"))
	}
	if len(entries) > 100 {
		fail(invalid("Too many price rules."))
	}
	u.exec("DELETE FROM subscription_price_rules WHERE subscription_id=? AND user_id=?", id, u.uid)
	for i, r := range entries {
		rule := obj(r)
		start, end := trimmed(rule["start_date"]), trimmed(rule["end_date"])
		cycles := integer(rule["max_cycles"])
		currency := integer(coalesce(rule["currency_id"], sub["currency_id"]))
		price := number(rule["price"])
		u.reference("currencies", currency)
		if !(price > 0 && price <= 1e9) || start != "" && !validDate(start) || end != "" && !validDate(end) || start != "" && end != "" && end < start {
			fail(invalid("Invalid price rule amount or dates."))
		}
		switch rule["rule_type"] {
		case "one_time":
			if start == "" {
				fail(invalid("One-time price rules require a date."))
			}
			end = ""
			cycles = 0
		case "date_range":
			if start == "" && end == "" {
				fail(invalid("Select a start or end date."))
			}
			cycles = 0
		case "first_n_cycles":
			if cycles < 1 || cycles > 10000 {
				fail(invalid("Invalid number of cycles."))
			}
			start = ""
			end = ""
		default:
			fail(invalid("Invalid price rule type."))
		}
		u.save("subscription_price_rules", 0, row{"subscription_id": id, "rule_type": rule["rule_type"], "price": price, "currency_id": currency, "start_date": start, "end_date": end, "max_cycles": cycles, "note": trimmed(rule["note"]), "priority": i + 1, "enabled": integer(coalesce(rule["enabled"], 1)) == 1})
	}
}

// Preserve recorded category sets when importing or cloning a ledger, even
// when an older release allowed the placeholder alongside real categories.
// No ID is supplied, so saveSub still inserts and checks all owned references.
func (u *unit) copySub(data row) int { return u.saveSub(pick(data, "category_ids"), data) }
func (u *unit) cloneSub(state row, name string) int {
	source := activeSubscription(state)
	data := pick(source, subEditable...)
	for _, k := range []string{"url", "notes"} {
		data[k] = decoded(data[k])
	}
	data["name"] = name
	id := u.copySub(data)
	u.setRules(u.owned("subscriptions", id), array(state["price_rules"]))
	return id
}

func (u *unit) bulkSubs(name string, a row, keyID int) row {
	targets := array(a["targets"])
	ids := []int{}
	for _, v := range targets {
		id := integer(obj(v)["id"])
		if id <= 0 || slices.Contains(ids, id) {
			fail(invalid("Duplicate or invalid target."))
		}
		ids = append(ids, id)
	}
	if len(ids) < 1 || len(ids) > 100 {
		fail(invalid("Invalid number of targets."))
	}
	if name == "subscriptions_bulk_trash" {
		compared := ints(a["confirm_ids"])
		slices.Sort(compared)
		ordered := slices.Clone(ids)
		slices.Sort(ordered)
		if !slices.Equal(ordered, compared) {
			fail(fault(400, "confirmation_mismatch", "Confirm every selected subscription."))
		}
	}
	before := u.stateBatch(ids)
	positions := []int{}
	for i, id := range ids {
		state := before[id]
		if state == nil {
			fail(missing("Subscription"))
		}
		checkVersion(state, obj(targets[i])["expected_version"])
		if name != "subscriptions_bulk_restore" {
			activeSubscription(state)
		}
		positions = append(positions, integer(obj(state["subscription"])["sort_order"]))
	}
	slices.Sort(positions)
	for i, id := range ids {
		sub := obj(before[id]["subscription"])
		switch name {
		case "subscriptions_bulk_trash", "subscriptions_bulk_restore":
			u.trashSub(sub, name == "subscriptions_bulk_trash")
		case "subscriptions_bulk_update":
			u.saveSub(sub, obj(a["changes"]))
		case "subscriptions_reorder":
			u.save("subscriptions", id, row{"sort_order": positions[i]})
		default:
			fail(invalid("Invalid batch operation."))
		}
	}
	out := []row{}
	after := u.stateBatch(ids)
	for i, id := range ids {
		result := presentSubscription(after[id])
		out = append(out, result)
		action := "wallos_" + name
		if keyID == 0 {
			action = "browser." + action
		}
		u.audit(keyID, action, merge(a, obj(targets[i])), "committed", row{"subscription": result})
	}
	return row{"subscriptions": out, "count": len(out), "atomic": true}
}
func (u *unit) subscriptionsTool(name string, a row, keyID int) row {
	id := integer(a["id"])
	switch name {
	case "subscriptions_list", "subscriptions_upcoming":
		return u.listTool(a, name == "subscriptions_upcoming")
	case "subscriptions_create":
		id = u.saveSub(nil, obj(a["data"]))
	case "subscriptions_bulk_update", "subscriptions_bulk_trash", "subscriptions_bulk_restore", "subscriptions_reorder":
		return u.bulkSubs(name, a, keyID)
	default:
		state := u.state(id)
		source := obj(state["subscription"])
		if name == "subscriptions_get" {
			return row{"subscription": presentSubscription(state)}
		}
		checkVersion(state, a["expected_version"])
		switch name {
		case "subscriptions_update":
			u.saveSub(activeSubscription(state), obj(a["changes"]))
		case "subscriptions_trash":
			confirm(id, a["confirm_id"])
			u.trashSub(source, true)
		case "subscriptions_restore":
			u.trashSub(source, false)
		case "subscriptions_clone":
			id = u.cloneSub(state, str(a["name"]))
		case "price_rules_set":
			u.setRules(activeSubscription(state), array(a["rules"]))
		case "subscriptions_usage_set":
			win := recurrence(activeSubscription(state)).window(u.today())
			start := win.Start
			if a["used_value"] == nil {
				start = ""
			} else if start == "" {
				fail(invalid("No current billing cycle."))
			}
			u.save("subscriptions", id, row{"manual_cycle_used_value_main": a["used_value"], "manual_cycle_used_value_cycle_start": start})
		default:
			fail(invalid("Unknown tool."))
		}
	}
	return row{"subscription": presentSubscription(u.state(id))}
}
func (u *unit) today() time.Time { d, _ := parseDate(iso(u.now)); return d }
