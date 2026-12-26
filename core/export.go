package main

import "fmt"

// Keep the column order and keys used by existing JSON and CSV consumers.
type exportRecord struct {
	Name          string
	Cycle         string `json:"Payment Cycle"`
	Due           string `json:"Next Payment"`
	Renewal       string
	Category      string
	Method        string `json:"Payment Method"`
	Payers        string `json:"Paid By"`
	Price         string
	Notes         string
	URL           string
	State         string
	Notifications string
	Cancellation  string `json:"Cancellation Date"`
	Active        string
	Start         string `json:"Start Date"`
	Currency      string
	Page          string
}

func exportPeriod(cycle, frequency int) string {
	if cycle < 1 || cycle > 4 {
		return "One-time"
	}
	if frequency <= 1 {
		return []string{"Daily", "Weekly", "Monthly", "Yearly"}[cycle-1]
	}
	return fmt.Sprintf("Every %d %s", frequency, []string{"Days", "Weeks", "Months", "Years"}[cycle-1])
}
func (p *page) exportSubscriptions() {
	p.exportGuard()
	records := []exportRecord{}
	p.read(func(u *unit) {
		refs := p.referenceView(u)
		curr, cats, people, methods, pages := listIndex(refs["currencies"]), listIndex(refs["categories"]), listIndex(refs["members"]), listIndex(refs["paymentMethods"]), listIndex(refs["pages"])
		rows := u.rows("SELECT * FROM subscriptions WHERE user_id=? AND lifecycle_status='active' ORDER BY id", u.uid)
		ids := make([]int, len(rows))
		for i, s := range rows {
			ids[i] = integer(s["id"])
		}
		snap := snapshot{ctx: u.ctx, tx: u.tx, q: request{Account: int64(u.uid)}}
		fail(snap.relations(rows, jsonIDs(ids)))
		for _, s := range rows {
			currency := curr[integer(s["currency_id"])]
			r := exportRecord{Name: decoded(s["name"]), Cycle: exportPeriod(integer(s["cycle"]), integer(s["frequency"])), Due: str(s["next_payment"]), Renewal: "Manual",
				Category: relationNames(ints(s["category_ids"]), cats), Method: str(methods[integer(s["payment_method_id"])]["name"]), Payers: relationNames(ints(s["payer_ids"]), people),
				Price: str(currency["symbol"]) + str(s["price"]), Notes: decoded(s["notes"]), URL: decoded(s["url"]), State: "Enabled", Notifications: "Disabled", Cancellation: str(s["cancellation_date"]), Active: "Yes", Start: str(s["start_date"]), Currency: str(currency["code"]), Page: str(pages[integer(s["subscription_page_id"])]["name"])}
			if truth(s["auto_renew"]) {
				r.Renewal = "Automatic"
			}
			if truth(s["notify"]) {
				r.Notifications = "Enabled"
			}
			if truth(s["inactive"]) {
				r.State = "Disabled"
				r.Active = "No"
			}
			records = append(records, r)
		}
	})
	p.success(row{"subscriptions": records})
}
