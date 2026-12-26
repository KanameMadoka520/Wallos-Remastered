package main

import (
	"net/http"
	"net/http/httptest"
	"testing"
)

func TestCardSortUsesComparablePrice(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	p := transferFixture(t, t.TempDir(), d, 1)
	p.api = false
	p.session = hashText("wallos-upstream-owner")
	p.r = httptest.NewRequest("GET", "/subscriptions.php", nil)
	p.r.AddCookie(&http.Cookie{Name: "sortOrder", Value: "price"})
	p.write(func(u *unit) {
		for _, r := range []row{
			{"name": "EUR", "price": 55},
			{"name": "CNY", "currency_id": 102, "price": 72},
			{"name": "Annual", "currency_id": 101, "price": 110, "cycle": 4},
		} {
			u.saveSub(nil, merge(sampleSubscription(), r))
		}
	})
	for _, convert := range []bool{false, true} {
		for _, monthly := range []bool{false, true} {
			p.settings["convert_currency"] = convert
			p.settings["monthly_price"] = monthly
			want := []string{"Annual", "EUR", "CNY"}
			if monthly {
				want = []string{"EUR", "CNY", "Annual"}
			}
			v := row{}
			p.subscriptionPage(v, false)
			cards := v["cards"].([]row)
			if len(cards) != 3 {
				t.Fatalf("expected 3, found %d", len(cards))
			}
			for i, k := range want {
				if cards[i]["name"] != k {
					t.Fatalf("convert %t monthly %t: card %d = %v want %v", convert, monthly, i, cards[i]["name"], k)
				}
				if k == "CNY" && ((convert && number(cards[i]["price"]) != 9) || (!convert && number(cards[i]["price"]) != 72)) {
					t.Fatal("sorting changed displayed price")
				}
			}
		}
		p.read(func(u *unit) {
			f := filters{Sort: "price"}
			subs, _, err := u.snap(f).subscriptions(false)
			fail(err)
			out := u.subscriptionDocuments(subs, convert, f)
			if out[0]["name"] != "Annual" || out[1]["name"] != "EUR" {
				t.Fatal("inconsistent app price order")
			}
		})
	}
}

func TestPagedLedgerKeepsSelectedIDs(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	p := transferFixture(t, t.TempDir(), d, 1)
	p.write(func(u *unit) {
		ids := make([]int, 0)
		for i := 0; i < cardPageThreshold+1; i++ {
			ids = append(ids, u.saveSub(nil, merge(sampleSubscription(), row{"name": "Card " + str(i), "price": 1000 - i})))
		}
		id := ids[len(ids)-1]
		u.savePayment(id, 0, row{"amount_original": 5, "currency_id": 100, "due_date": "2024-01-31", "paid_at": "2024-01-31"}, false)
		w := &cardWindow{requested: "3"}
		data, err := u.snap(filters{Sort: "price"}).listCards(func(records []row) []row {
			return w.selectPage(records, nil)
		})
		fail(err)
		if w.Current != 3 || len(data.Subscriptions) != 1 || integer(data.Subscriptions[0]["id"]) != id || !data.DuePaid[id] || !data.Windows[id].Available || data.Effective[id] == nil || data.Windows[ids[0]].Available {
			t.Fatal("cycle data or payment linked to a different page")
		}
		selected, e := u.snap(filters{Sort: "price"}).listCards(func(records []row) []row {
			return (&cardWindow{requested: "1", search: "card 96"}).selectPage(records, func(r row) string { return str(r["name"]) })
		})
		fail(e)
		if !selected.DuePaid[id] || !selected.Windows[id].Available {
			t.Fatal("filtered payment or window lost")
		}
	})
}
