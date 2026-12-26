package main

import (
	"testing"
	"time"
)

// A folder is a grouping of complete subscriptions. An AJAX filter, a page
// boundary, or the presence of two categories must not change its totals.
func TestPageSummaryAndCurrentDue(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	p := transferFixture(t, t.TempDir(), d, 1)
	p.now = time.Date(2026, 1, 15, 12, 0, 0, 0, time.UTC)
	p.write(func(u *unit) {
		folder := u.saveReference("subscription_pages", 0, row{"name": "Home", "color": "#1100aa"})
		create := func(name string, fields row) int {
			return u.saveSub(nil, merge(sampleSubscription(), row{"name": name, "subscription_page_id": folder, "auto_renew": false, "next_payment": "2026-01-15", "start_date": "2025-01-15"}, fields))
		}
		paid := create("Already recorded", row{"cancellation_date": "2026-01-20"})
		open := create("Still open", row{"currency_id": 101, "price": 132.0, "cycle": 4})
		create("Elsewhere", row{"subscription_page_id": nil, "price": 8})
		create("Disabled", row{"inactive": true, "price": 900})
		create("Excluded", row{"exclude_from_stats": true, "price": 500})
		create("One-off", row{"cycle": 5, "price": 500})
		for id, due := range map[int]string{paid: "2026-01-15", open: "2025-01-15"} {
			u.savePayment(id, 0, row{"amount_original": 5, "currency_id": 100, "due_date": due, "paid_at": "2026-01-12"}, false)
		}
		summary := func() row { return p.pageSummary(u, []row{{"id": folder}}) }
		p.settings["hide_disabled"] = 0
		state := summary()
		page := state["pages"].([]row)[0]
		if page["subscription_count"] != 5 || page["monthly_total"] != "€35.00 / mo" || obj(state["counts"])["monthly_all"] != "€43.00 / mo" {
			t.Fatal(state)
		}
		p.settings["hide_disabled"] = 1
		if integer(summary()["pages"].([]row)[0]["subscription_count"]) != 4 {
			t.Fatal("hidden subscription still counted")
		}
		p.settings["screenshot_privacy_mode"] = 1
		if state := summary(); state["pages"].([]row)[0]["monthly_total"] != "" || obj(state["counts"])["monthly_all"] != "" {
			t.Fatal("privacy leaked total")
		}
		p.settings["screenshot_privacy_mode"] = 0
		byDue := func(status string) []int {
			_, ids, e := u.snap(filters{Paid: status, Page: int64(folder)}).subscriptions(false)
			fail(e)
			return ids
		}
		if got := byDue("paid"); len(got) != 1 || got[0] != paid {
			t.Fatal(got)
		}
		if got := byDue("unpaid"); len(got) != 4 {
			t.Fatal(got)
		}
		for _, compact := range []bool{false, true} {
			list := u.listPage(row{"payment_status": "paid"}, false, compact)["subscriptions"].([]row)
			if len(list) != 1 || integer(list[0]["id"]) != paid {
				t.Fatal("wrong MCP payment filter")
			}
		}
		r := p.rollup(u, filters{})
		has := func(rows []row, id int) bool {
			for _, v := range rows {
				if integer(v["id"]) == id {
					return true
				}
			}
			return false
		}
		if has(r.upcoming, paid) || !has(r.upcoming, open) || !has(r.cancellations, paid) {
			t.Fatal("upcoming or cancellation state disagrees with ledger")
		}
		u.now = u.now.AddDate(0, 0, 1)
		r = p.rollup(u, filters{})
		if has(r.overdue, paid) || !has(r.overdue, open) {
			t.Fatal("overdue state disagrees with ledger")
		}
		u.exec("UPDATE currencies SET rate='0' WHERE id=101 AND user_id=1")
		if summary()["pages"].([]row)[0]["monthly_total"] != "—" {
			t.Fatal("lost rate reports partial total")
		}
	})
	if (filters{Paid: "unknown"}).valid() {
		t.Fatal("invalid payment filter")
	}
}
