package main

import (
	"math"
	"reflect"
	"slices"
	"testing"
)

func TestScaleIndependentPriceBins(t *testing.T) {
	counts := func(amounts ...float64) []int {
		n := []int{}
		for _, point := range priceHistogram(amounts) {
			n = append(n, integer(point["y"]))
		}
		return n
	}
	if !slices.Equal(counts(-1, math.Inf(1), math.NaN(), 3, 3), []int{2}) {
		t.Fatal("degenerate price interval")
	}
	a := counts(0, 0.01, 0.02, 0.03, 0.04, 0.05, 0.06, 0.08)
	b := counts(0, 100, 200, 300, 400, 500, 600, 800)
	if !slices.Equal(a, b) || !slices.Equal(a, []int{2, 2, 2, 2}) {
		t.Fatalf("prices changed distribution with currency: %v %v", a, b)
	}
}

func TestCostInsightsMatchWebAndAgent(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	p := transferFixture(t, t.TempDir(), d, 1)
	p.path = "stats"
	p.now = date("2026-01-03")
	p.write(func(u *unit) {
		u.exec("UPDATE user SET budget=9 WHERE id=1")
		create := func(name string, fields row) {
			u.saveSub(nil, merge(sampleSubscription(), row{"name": name, "auto_renew": true, "next_payment": "2026-02-01", "start_date": "2025-02-01"}, fields))
		}
		create("Oldest & Lowest", row{"start_date": "2020-02-01", "price": 10})
		create("Annual", row{"cycle": 4, "currency_id": 101, "price": 264, "auto_renew": false})
		create("Disabled", row{"inactive": true, "price": 500})
		create("One-off", row{"cycle": 5, "auto_renew": false, "price": 900})
		create("Excluded", row{"exclude_from_stats": true, "price": 9900, "start_date": "2013-01-01"})
		r := p.rollup(u, filters{})
		doc := u.agentStatisticsSummary()
		if !reflect.DeepEqual(r.insights, doc) || number(doc["monthly"]) != 30 || rounded(r.monthly, 2) != 30 || integer(doc["manual_renewals"]) != 1 || integer(doc["months_over_budget"]) != 12 || obj(doc["peak_month"])["month"] != "2026-02" {
			t.Fatal("web and MCP projections disagree", doc, r.monthly)
		}
		if len(doc["new_by_start_year"].([]row)) != 2 || len(doc["monthly_by_cycle_id"].([]row)) != 2 || len(doc["monthly_by_currency"].([]row)) != 2 {
			t.Fatal("wrong grouping")
		}
		if obj(doc["oldest"])["name"] != "Oldest & Lowest" || number(obj(doc["cheapest"])["monthly"]) != 10 || number(doc["lifetime_estimate"]) <= 0 {
			t.Fatal(doc)
		}
		p.settings["screenshot_privacy_mode"] = 1
		if p.rollup(u, filters{}).insights != nil {
			t.Fatal("raw analytics in privacy mode")
		}
	})
}
