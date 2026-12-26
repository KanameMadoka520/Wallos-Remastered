package main

import (
	"errors"
	"slices"
	"strings"
	"testing"
	"time"
)

func sampleSubscription() row {
	return row{"name": "Café 直播 & <news> \\ Plus", "price": 25, "currency_id": 100, "next_payment": "2024-01-31", "start_date": "2024-01-31", "cycle": 3, "frequency": 1, "payment_method_id": 100, "payer_user_id": 100, "category_id": 100, "notes": "<meta>", "url": "https://example.invalid/a?b=1&c=2"}
}
func TestAllAgentTools(t *testing.T) {
	d := freshDB(t)
	_, k := seedAccounts(t, d)
	ctx := t.Context()
	auth := func(token any) *keyInfo {
		key, e := d.authenticateAgent(ctx, "Bearer "+str(token), "127.0.0.1")
		if e != nil {
			t.Fatal(e)
		}
		return key
	}
	key := auth(k["token"])
	covered := map[string]bool{}
	call := func(name string, a row) row {
		t.Helper()
		name = "wallos_" + name
		covered[name] = true
		if obj(toolByName[name]["annotations"])["readOnlyHint"] == false && a["request_id"] == nil {
			a = merge(a, row{"request_id": randomHex(12)})
		}
		result, e := d.callTool(ctx, key, name, a)
		if e != nil {
			t.Fatalf("%s: %v", name, e)
		}
		if result == nil || compact(result) == "" {
			t.Fatal(name)
		}
		return result
	}
	reject := func(k *keyInfo, name string, a row, code string) {
		t.Helper()
		if obj(toolByName["wallos_"+name]["annotations"])["readOnlyHint"] == false && a["request_id"] == nil {
			a = merge(a, row{"request_id": randomHex(10)})
		}
		_, e := d.callTool(ctx, k, "wallos_"+name, a)
		var p *problem
		if !errors.As(e, &p) || p.Code != code {
			t.Fatalf("%s: want %s, got %v", name, code, e)
		}
	}
	if n := call("context", row{})["tools_available"]; n != len(catalog) {
		t.Fatal(n)
	}
	var readToken, otherToken, payToken string
	if e := d.with(ctx, 1, true, func(u *unit) {
		readToken = str(u.createKey("read", []string{"subscriptions:read"}, 5)["token"])
		payToken = str(u.createKey("payment history", []string{"payments:write"}, 5)["token"])
		u.uid = 2
		otherToken = str(u.createKey("other", agentScopes, 5)["token"])
	}); e != nil {
		t.Fatal(e)
	}
	readKey, other := auth(readToken), auth(otherToken)
	for _, tool := range readKey.available() {
		if obj(tool["annotations"])["readOnlyHint"] != true || strings.Contains(str(tool["name"]), "payments") {
			t.Fatal("unexpected permission")
		}
	}
	data := sampleSubscription()
	preview := row{"data": data, "dry_run": true, "request_id": "same-test-preview"}
	reject(readKey, "subscriptions_create", preview, "forbidden")
	for _, list := range []string{"subscriptions_overview", "subscriptions_list", "subscriptions_upcoming"} {
		reject(readKey, list, row{"payment_status": "paid"}, "forbidden")
	}
	if r := call("subscriptions_create", preview); r["dry_run"] != true {
		t.Fatal("missing dry-run flag")
	}
	if len(call("subscriptions_list", row{})["subscriptions"].([]row)) != 0 {
		t.Fatal("dry run wrote a subscription")
	}
	a := merge(preview, row{"dry_run": false})
	sub := obj(call("subscriptions_create", a)["subscription"])
	id := integer(sub["id"])
	if sub["name"] != data["name"] || sub["notes"] != data["notes"] || sub["url"] != data["url"] {
		t.Fatal("escaped text did not round trip")
	}
	if call("subscriptions_create", a)["replayed"] != true {
		t.Fatal("missing replay")
	}
	reject(key, "subscriptions_create", merge(a, row{"data": merge(data, row{"price": 9})}), "idempotency_conflict")
	reject(other, "subscriptions_get", row{"id": id}, "not_found")
	get := func(id int) row { return obj(call("subscriptions_get", row{"id": id})["subscription"]) }
	target := func(id int) row { return row{"id": id, "expected_version": get(id)["version"]} }
	for _, wrong := range []row{{"user_id": 2}, {"name": ""}, {"url": "javascript:alert(1)"}, {"inactive": "false"}, {"next_payment": "2025-02-29"}, {"category_ids": []int{}}, {"payer_ids": []int{100, 100}, "payer_user_id": 200}} {
		reject(key, "subscriptions_update", merge(target(id), row{"changes": wrong}), "invalid_arguments")
	}
	reject(key, "subscriptions_update", merge(target(id), row{"changes": row{"payer_ids": []int{100, 200}}}), "not_found")
	reject(key, "subscriptions_update", row{"id": id, "expected_version": strings.Repeat("a", 64), "changes": row{"notes": "new"}}, "conflict")
	ref := obj(call("references_save", row{"kind": "categories", "data": row{"name": "Food & Tea"}})["reference"])
	refID := integer(ref["id"])
	if refID <= 0 {
		t.Fatal("reference id")
	}
	call("references_list", row{"kind": "categories"})
	call("subscriptions_update", merge(target(id), row{"changes": row{"category_ids": []int{100, refID}}}))
	if !slices.Equal(get(id)["category_ids"].([]int), []int{100, refID}) {
		t.Fatal("relations")
	}
	if call("references_usage", row{"kind": "categories", "id": refID})["in_use"] != true {
		t.Fatal("hidden secondary reference")
	}
	refDelete := row{"id": refID, "confirm_id": refID, "expected_version": ref["version"], "kind": "categories"}
	reject(key, "references_delete", refDelete, "reference_in_use")
	call("subscriptions_update", merge(target(id), row{"changes": row{"category_ids": []int{100}}}))
	call("references_delete", refDelete)
	call("price_rules_set", merge(target(id), row{"rules": []row{{"rule_type": "first_n_cycles", "price": 8, "currency_id": 100, "max_cycles": 1}}}))
	if p := call("price_preview", row{"id": id, "date": "2024-01-31"}); number(p["amount_original"]) != 8 {
		t.Fatal(p)
	}
	call("subscriptions_usage_set", merge(target(id), row{"used_value": 3}))
	call("subscriptions_usage_get", row{"id": id})
	call("subscriptions_upcoming", row{})
	q := call("payments_quote", row{"subscription_id": id, "action": "mark"})
	if obj(q["quote"])["amount"] != 8.0 {
		t.Fatal(q)
	}
	paidRequest := func() row {
		s := get(id)
		return row{"subscription_id": id, "expected_version": s["version"], "expected_due_date": s["next_payment"]}
	}
	marked := call("payments_mark_paid", paidRequest())
	if marked["next_payment"] != "2024-02-29" {
		t.Fatal(marked)
	}
	undo := merge(paidRequest(), row{"id": marked["payment_id"], "confirm_id": marked["payment_id"]})
	reject(key, "payments_undo_paid", merge(undo, row{"confirm_id": 999}), "confirmation_mismatch")
	if r := call("payments_undo_paid", undo); r["next_payment"] != "2024-01-31" || r["undone"] != true {
		t.Fatal(r)
	}
	pay := row{"due_date": "2024-01-31", "paid_at": "2024-01-31", "amount_original": 16, "currency_id": 101, "payment_method_id": 100}
	payReq := func() row {
		return row{"subscription_id": id, "expected_version": get(id)["version"], "data": pay, "advance_next_payment": true}
	}
	reject(key, "payments_create", merge(payReq(), row{"data": merge(pay, row{"due_date": "9999-12-31"})}), "schedule_range_exceeded")
	payment := obj(call("payments_create", payReq())["payment"])
	reject(key, "payments_create", payReq(), "duplicate_payment")
	call("payments_list", row{"subscription_id": id})
	call("payments_search", row{})
	call("payments_summary", row{"from": "2024-01-01", "to": "2024-01-31"})
	if events := call("calendar_month", row{"month": "2024-01"})["events"].([]row); len(events) != 1 || events[0]["paid"] != true {
		t.Fatal(events)
	}
	updated := obj(call("payments_update", row{"subscription_id": id, "id": payment["id"], "expected_version": payment["version"], "data": merge(pay, row{"amount_original": 20})})["payment"])
	call("payments_delete", row{"subscription_id": id, "id": updated["id"], "confirm_id": updated["id"], "expected_version": updated["version"]})
	b := obj(call("budgets_get", row{})["budgets"])
	call("budgets_update", row{"expected_version": b["version"], "changes": row{"period_budget": 200, "budget_period_type": "fortnightly"}})
	call("budgets_progress", row{})
	call("statistics_forecast", row{})
	if summary := call("statistics_summary", row{}); integer(summary["active_recurring"]) == 0 || summary["monthly_price_histogram"] == nil {
		t.Fatal("missing account summary")
	}
	reject(readKey, "statistics_summary", row{}, "forbidden")
	for _, g := range []string{"category", "payer", "subscription_page", "payment_method"} {
		call("statistics_breakdown", row{"group_by": g})
	}
	id2 := integer(obj(call("subscriptions_clone", merge(target(id), row{"name": data["name"]}))["subscription"])["id"])
	if n := len(call("subscriptions_find_duplicates", row{})["groups"].([]row)); n != 1 {
		t.Fatal(n)
	}
	targets := func() row { return row{"targets": []row{target(id2), target(id)}} }
	call("subscriptions_reorder", targets())
	reject(key, "subscriptions_bulk_update", row{"targets": []row{target(id), merge(target(id2), row{"expected_version": strings.Repeat("0", 64)})}, "changes": row{"inactive": true}}, "conflict")
	if integer(get(id)["inactive"]) != 0 {
		t.Fatal("partial bulk commit")
	}
	call("subscriptions_bulk_update", merge(targets(), row{"changes": row{"inactive": true}}))
	call("subscriptions_bulk_trash", merge(targets(), row{"confirm_ids": []int{id, id2}}))
	call("subscriptions_bulk_restore", targets())
	call("subscriptions_trash", merge(target(id), row{"confirm_id": id}))
	call("subscriptions_restore", target(id))
	call("audit_list", row{})
	exerciseNewTools(t, call, reject, key, other, auth(payToken))
	if _, e := d.write.Exec("UPDATE agent_keys SET revoked_at=unixepoch() WHERE id=?", readKey.id); e != nil {
		t.Fatal(e)
	}
	reject(readKey, "subscriptions_get", row{"id": id}, "unauthorized")
	for name := range toolByName {
		if !covered[name] {
			t.Errorf("untested %s", name)
		}
	}
}
func TestAnchoredPeriod(t *testing.T) {
	for _, c := range []struct{ today, anchor, kind, start, end string }{
		{"2024-02-29", "2024-01-31", "monthly", "2024-02-29", "2024-03-30"},
		{"2025-02-27", "2025-01-31", "monthly", "2025-01-31", "2025-02-27"},
		{"2024-01-01", "2024-01-08", "fortnightly", "2023-12-25", "2024-01-07"},
	} {
		start, end := period(date(c.today), row{"budget_period_type": c.kind, "budget_period_anchor_date": c.anchor})
		if iso(start) != c.start || iso(end) != c.end || end.Before(start) || start.Location() != time.UTC {
			t.Fatal(start, end)
		}
	}
}

func exerciseNewTools(t *testing.T, call func(string, row) row, reject func(*keyInfo, string, row, string), key, other, payOnly *keyInfo) {
	t.Helper()
	get := func(id int) row { return obj(call("subscriptions_get", row{"id": id})["subscription"]) }
	old := func(id int) row { return row{"id": id, "expected_version": get(id)["version"]} }
	makeSub := func(name string) row { return merge(sampleSubscription(), row{"name": name, "auto_renew": false}) }
	items := []row{makeSub("A010"), makeSub("A011")}
	items[0]["cancellation_date"] = "2024-02-01"
	batch := row{"items": items, "request_id": "collections-test-1"}
	reject(key, "subscriptions_bulk_create", row{"items": []row{items[0], merge(items[1], row{"currency_id": 200})}}, "not_found")
	call("subscriptions_bulk_create", merge(batch, row{"dry_run": true}))
	if n := len(call("subscriptions_overview", row{"query": "A01"})["subscriptions"].([]row)); n != 0 {
		t.Fatal("preview or failed batch wrote", n)
	}
	list := call("subscriptions_bulk_create", batch)["subscriptions"].([]row)
	if len(list) != 2 || call("subscriptions_bulk_create", batch)["replayed"] != true {
		t.Fatal("duplicate records")
	}
	first, second := integer(list[0]["id"]), integer(list[1]["id"])
	reminders := call("subscriptions_cancellations", row{"from": "2024-02-01", "to": "2024-02-29"})["reminders"].([]row)
	if len(reminders) != 1 || integer(reminders[0]["id"]) != first {
		t.Fatal("cancellation notification mismatch")
	}
	if len(call("subscriptions_overview", row{"query_field": "url", "query": "example.invalid"})["subscriptions"].([]row)) < 2 {
		t.Fatal("url search")
	}
	if len(call("subscriptions_list", row{"query_field": "notes", "query": "<meta>"})["subscriptions"].([]row)) < 2 {
		t.Fatal("literal notes search")
	}
	links := merge(old(first), row{"urls": []any{"https://example.invalid/a.png"}})
	reject(other, "subscriptions_set_image_links", links, "not_found")
	reject(key, "subscriptions_set_image_links", merge(links, row{"urls": []any{"https://127.0.0.1/a"}}), "invalid_arguments")
	call("subscriptions_set_image_links", merge(links, row{"dry_run": true}))
	if get(first)["version"] != links["expected_version"] {
		t.Fatal("image preview modified record")
	}
	call("subscriptions_set_image_links", links)
	if !strings.Contains(str(get(first)["detail_image_urls"]), "example.invalid") {
		t.Fatal("image link lost")
	}
	reject(key, "subscriptions_set_image_links", links, "conflict")
	many := row{"ids": []int{second, first}}
	if call("subscriptions_get_many", many)["subscriptions"].([]row)[0]["name"] != "A011" {
		t.Fatal("order not preserved")
	}
	reject(other, "subscriptions_get_many", many, "not_found")
	reject(key, "subscriptions_get_many", row{"ids": []int{first, first}}, "invalid_arguments")
	a := merge(old(first), row{"changes": row{"price": 10}})
	b := merge(old(second), row{"changes": row{"price": 13}})
	reject(key, "subscriptions_bulk_patch", row{"items": []row{a, merge(b, row{"expected_version": strings.Repeat("a", 64)})}}, "conflict")
	if number(get(first)["price"]) != 25 {
		t.Fatal("partial bulk change")
	}
	call("subscriptions_bulk_patch", row{"items": []row{a, b}})
	lite := call("subscriptions_overview", row{"query": "A01"})["subscriptions"].([]row)
	if len(lite) != 2 || number(lite[0]["amount_original"]) != 10 || number(lite[1]["amount_original"]) != 13 || lite[0]["notes"] != nil {
		t.Fatal(lite)
	}
	projection := call("subscriptions_schedule", row{"id": first, "count": 3})
	if projection["cancellation_reminder"] != "2024-02-01" {
		t.Fatal("missing reminder")
	}
	cycles := projection["cycles"].([]row)
	if len(cycles) != 3 || cycles[1]["due_date"] != "2024-02-29" || cycles[2]["due_date"] != "2024-03-31" {
		t.Fatal(cycles)
	}
	window := row{"from": "2024-01-30", "to": "2024-03-31", "limit": 1}
	seen := map[string]bool{}
	for i := 0; i < 100; i++ {
		out := call("calendar_agenda", window)
		for _, e := range out["events"].([]row) {
			label := str(e["date"]) + "." + str(e["id"])
			if seen[label] {
				t.Fatal("duplicate event", label)
			}
			seen[label] = true
		}
		if out["next_after_id"] == nil {
			break
		}
		window["after_id"], window["after_date"] = out["next_after_id"], out["next_after_date"]
	}
	for _, id := range []int{first, second} {
		for _, cycle := range cycles {
			if !seen[str(cycle["due_date"])+"."+str(id)] {
				t.Fatal("event dropped at cursor")
			}
		}
	}
	pay := func(date string) row {
		return row{"subscription_id": first, "expected_version": get(first)["version"], "data": row{"due_date": date, "paid_at": date, "amount_original": 19.99, "currency_id": 100, "payment_method_id": 100}}
	}
	one, two := pay("2024-01-31"), pay("2024-02-29")
	reject(payOnly, "payments_create", merge(one, row{"advance_next_payment": true}), "forbidden")
	reject(key, "payments_bulk_create", row{"items": []row{one, one}}, "duplicate_payment")
	if get(first)["version"] != one["expected_version"] {
		t.Fatal("partial bulk payment")
	}
	payments := call("payments_bulk_create", row{"items": []row{one, two}})["payments"].([]row)
	if len(payments) != 2 || get(first)["next_payment"] != "2024-01-31" {
		t.Fatal("history changed schedule")
	}
	ref := pick(payments[0], "subscription_id", "id")
	record := obj(call("payments_get", ref)["payment"])
	if record["version"] != payments[0]["version"] || number(record["amount_original"]) != 19.99 {
		t.Fatal("missing snapshot")
	}
	reject(other, "payments_get", ref, "not_found")
	compare := call("payments_compare", row{"baseline": "2024-01", "month": "2024-02"})["amounts"].([]row)
	if len(compare) != 1 || number(compare[0]["difference"]) != 0 || number(compare[0]["current"]) != 19.99 {
		t.Fatal(compare)
	}
	checked := call("subscriptions_review", row{})["checks"].([]row)
	if !slices.ContainsFunc(checked, func(r row) bool {
		return integer(r["id"]) == first && slices.Contains(r["reasons"].([]string), "paid_without_renewal")
	}) {
		t.Fatal(checked)
	}
	call("subscriptions_renew", merge(old(first), row{"expected_due_date": "2024-01-31"}))
	if get(first)["next_payment"] == "2024-01-31" || len(call("payments_list", row{"subscription_id": first})["payments"].([]row)) != 2 {
		t.Fatal("failed manual renewal or duplicate payment")
	}
	edit := []row{}
	for i, r := range payments {
		info := merge(obj([]row{one, two}[i]["data"]), row{"amount_original": 9.99})
		edit = append(edit, row{"subscription_id": first, "id": r["id"], "expected_version": r["version"], "data": info})
	}
	before := get(first)["version"]
	reject(key, "payments_bulk_update", row{"items": []row{edit[0], merge(edit[1], row{"data": edit[0]["data"]})}}, "duplicate_payment")
	if get(first)["version"] != before {
		t.Fatal("payment conflict did not roll back")
	}
	reject(other, "payments_bulk_update", row{"items": edit}, "not_found")
	changed := call("payments_bulk_update", row{"items": edit})["payments"].([]row)
	remove := []row{}
	for _, r := range changed {
		if number(r["amount_original"]) != 9.99 {
			t.Fatal("payment not saved")
		}
		remove = append(remove, row{"subscription_id": first, "id": r["id"], "expected_version": r["version"], "confirm_id": r["id"]})
	}
	reject(key, "payments_bulk_update", row{"items": edit}, "conflict")
	reject(payOnly, "payments_bulk_delete", row{"items": remove}, "forbidden")
	reject(key, "payments_bulk_delete", row{"items": []row{remove[0], merge(remove[1], row{"confirm_id": remove[0]["id"]})}}, "confirmation_mismatch")
	call("payments_bulk_delete", row{"items": remove, "dry_run": true})
	if len(call("payments_list", row{"subscription_id": first})["payments"].([]row)) != 2 {
		t.Fatal("preview removed payments")
	}
	call("payments_bulk_delete", row{"items": remove})
	if len(call("payments_list", row{"subscription_id": first})["payments"].([]row)) != 0 {
		t.Fatal("payments still present")
	}
	kind := "categories"
	call("references_save", row{"kind": kind, "data": row{"name": "Last"}})
	targets := []row{}
	for _, r := range call("references_list", row{"kind": kind})["references"].([]row) {
		targets = append(targets, row{"id": r["id"], "expected_version": r["version"]})
	}
	slices.Reverse(targets)
	reject(key, "references_reorder", row{"kind": kind, "targets": targets[1:]}, "conflict")
	if out := call("references_reorder", row{"kind": kind, "targets": targets})["references"].([]row); integer(out[0]["order"]) != 1 {
		t.Fatal("reference order")
	}
	if amount := number(call("currencies_convert", row{"from_currency_id": 100, "to_currency_id": 102, "amount": 5})["converted"]); amount != 40 {
		t.Fatal(amount)
	}
	call("statistics_cost_history", row{})
}
