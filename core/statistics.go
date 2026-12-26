package main

import (
	"maps"
	"math"
	"strconv"
	"strings"
)

func (p *page) budgetMetrics(r *rollup) []row {
	month, year := obj(r.budget["month"]), obj(r.budget["year"])
	dueKey, paidKey := "amount_due", "actual_paid_this_month"
	custom := truth(p.user["use_custom_period"]) && !truth(p.settings["screenshot_privacy_mode"])
	if custom {
		month = obj(r.budget["period"])
		dueKey = "amount_due_this_period"
		paidKey = "metric_explanation_actual_paid_total"
	}
	out := []row{p.metric(r, dueKey, month["forecast"], "currency", "currentForecast"), p.metric(r, paidKey, month["actual"], "currency", "currentActual"), p.metric(r, "actual_paid_this_year", year["actual"], "currency", "actual"), p.metric(r, "projected_yearly_spend", year["expected"], "currency", "forecast")}
	if custom {
		for _, card := range out[:2] {
			card["subtitle"] = str(month["from"]) + " – " + str(month["to"])
		}
	}
	for _, k := range []string{"month", "year", "period"} {
		m := obj(r.budget[k])
		if !truth(m["configured"]) {
			continue
		}
		prefix := k + "ly"
		set := "subscriptions"
		spent := r.monthly
		subtitle := ""
		if k == "year" {
			spent = number(m["expected"])
			set = "forecast"
		}
		if k == "period" {
			prefix = k
			spent = number(m["forecast"])
			set = "currentForecast"
			subtitle = str(m["from"]) + " – " + str(m["to"])
		}
		limit := number(m["budget"])
		if limit <= 0 {
			continue
		}
		price, key := limit, prefix+"_budget"
		if k == "period" {
			price = spent
			key = "period_amount_needed"
		}
		remaining := limit - spent
		label := prefix + "_budget_remaining"
		if remaining < 0 {
			label = prefix + "_amount_over_budget"
		}
		for _, metric := range []row{p.metric(r, key, price, "currency", set), p.metric(r, prefix+"_budget_used", spent*100/limit, "percentage", set), p.metric(r, label, math.Abs(remaining), "currency", set)} {
			metric["subtitle"] = subtitle
			out = append(out, metric)
		}
	}
	return out
}
func (p *page) statsPage(v row) {
	f := p.filterQuery()
	for _, ids := range [][]int{f.Members, f.Categories, f.Methods} {
		if len(ids) > 1 {
			fail(invalid("Select one member, category and payment method."))
		}
	}
	f.State = ""
	f.Renewal = ""
	var r *rollup
	var refs row
	var historical []row
	p.read(func(u *unit) {
		r = p.rollup(u, f)
		refs = p.referenceView(u)
		if !truth(v["privacy"]) && len(f.Members)+len(f.Methods)+len(f.Categories) == 0 {
			historical = u.rows(`SELECT t.date AS label,round(t.cost/(12.0*cast(c.rate AS REAL)),2) AS y
 FROM total_yearly_cost t JOIN currencies c ON c.user_id=t.user_id AND c.id=cast(t.currency AS INTEGER)
 WHERE t.user_id=? AND cast(c.rate AS REAL)>0 ORDER BY t.date,t.id`, u.uid)
		}
	})
	maps.Copy(v, refs)
	v["filters"] = f
	v["metricSets"] = r.sets()
	metrics := []row{p.metric(r, "active_subscriptions", r.active, "number", ""), p.metric(r, "monthly_cost", r.monthly, "currency", "subscriptions"), p.metric(r, "yearly_cost", r.monthly*12, "currency", "subscriptions"), p.metric(r, "average_monthly", r.monthly/float64(max(1, r.active)), "currency", "subscriptions")}
	if r.highest != nil {
		item := p.metric(r, "most_expensive", r.highest["monthly_equivalent"], "currency", "subscriptions")
		item["subtitle"] = r.highest["name"]
		metrics = append(metrics, item)
	}
	metrics = append(metrics, p.budgetMetrics(r)...)
	if len(r.cancellations) > 0 {
		metrics = append(metrics, p.metric(r, "upcoming_cancellations", len(r.cancellations), "number", ""), p.metric(r, "potential_monthly_savings", r.pendingSavings, "currency", "subscriptions"), p.metric(r, "potential_yearly_savings", r.pendingSavings*12, "currency", "subscriptions"))
	}
	metrics = append(metrics, p.metric(r, "inactive_subscriptions", r.inactive, "number", "savings"), p.metric(r, "monthly_savings", r.savings, "currency", "savings"), p.metric(r, "yearly_savings", r.savings*12, "currency", "savings"))
	extra := r.insights
	trends, history := []row{}, []row{}
	tile := func(key string, value any, format string, subtitle any) row {
		m := p.metric(r, key, value, format, "")
		if subtitle != nil {
			m["subtitle"] = subtitle
		}
		return m
	}
	if extra != nil {
		if integer(extra["missing_rate_count"]) > 0 {
			v["ratesWarning"] = p.t("subscription_payment_exchange_rate_missing")
		}
		if r.active > 0 {
			metrics = append(metrics, tile("cost_per_day", extra["cost_per_day"], "currency", nil), tile("manual_renewals", extra["manual_renewals"], "number", nil))
		}
		if cheap := obj(extra["cheapest"]); cheap != nil {
			metrics = append(metrics, tile("cheapest_subscription", cheap["monthly"], "currency", cheap["name"]))
		}
		if peak := obj(extra["peak_month"]); peak != nil {
			trends = append(trends, tile("heaviest_month", peak["forecast"], "currency", peak["month"]))
			if n := extra["months_over_budget"]; n != nil {
				trends = append(trends, tile("months_over_budget", n, "number", nil))
			}
		}
		// Compare against the last actual point in the previous calendar month.
		// The history sampler can run weekly or be missing entire months.
		prev := monthStart(p.now).AddDate(0, -1, 0).Format("2006-01")
		for i := len(historical) - 1; i >= 0; i-- {
			if strings.HasPrefix(str(historical[i]["label"]), prev+"-") {
				last := number(historical[i]["y"])
				delta := rounded(r.monthly-last, 2)
				text := prev
				if last > 0 {
					text += " · " + money(100*delta/last) + "%"
				}
				trends = append(trends, tile("vs_last_month", delta, "currency", text))
				break
			}
		}
		if oldest := obj(extra["oldest"]); oldest != nil {
			history = append(history, tile("all_time_spend", extra["lifetime_estimate"], "currency", p.t("estimated_from_current_prices")), tile("oldest_subscription", oldest["years"], "number", oldest["name"]), tile("average_subscription_age", extra["average_age_years"], "number", nil))
		}
	}
	v["metrics"] = metrics
	graphs := []row{}
	graph := func(id, title, info, kind string, points []row) {
		if len(points) > 0 {
			graphs = append(graphs, row{"id": id + "Chart", "title": p.t(title), "info": info, "points": points, "kind": kind, "wide": kind != "pie", "counts": kind == "count"})
		}
	}
	if len(historical) > 1 {
		graph("totalMonthlyCost", "total_cost_trend", p.t("monthly_cost"), "line", historical)
	}
	selected := []string{}
	for i, k := range []string{"members", "categories", "paymentMethods"} {
		parts := r.parts[k]
		filter := [][]int{f.Members, f.Categories, f.Methods}[i]
		points := []row{}
		for _, it := range refs[k].([]row) {
			id := integer(it["id"])
			if len(filter) > 0 && filter[0] == id {
				selected = append(selected, str(it["name"]))
			}
			if value := parts[id]; value > 0 {
				points = append(points, row{"y": rounded(value, 2), "label": it["name"]})
			}
		}
		graph([]string{"memberSplit", "categorySplit", "paymentMethidSplit"}[i], []string{"household_split", "category_split", "payment_method_split"}[i], p.t("monthly_cost"), "pie", points)
	}
	for _, k := range []string{"month", "year", "period"} {
		m := obj(r.budget[k])
		if !truth(m["configured"]) {
			continue
		}
		budget := number(m["budget"])
		amount := r.monthly
		info := moneyCode(budget, r.code)
		if k == "year" {
			points := []row{}
			for i, axis := range []string{"actual", "forecast", "remaining"} {
				if value := number(m[axis]); value > 0 {
					points = append(points, row{"label": p.t([]string{"actual_paid_this_year", "amount_due", "yearly_budget_remaining"}[i]), "y": value, "color": []string{"#788bea", "#f4a261", "#35ae8a"}[i]})
				}
			}
			graph("yearlyBudgetBreakdown", "yearly_budget_breakdown", info, "budget", points)
		} else {
			id, key := "budgetVsCost", "cost_vs_budget"
			if k == "period" {
				id, key, amount = "periodBudgetVsCost", "cost_vs_period_budget", number(m["forecast"])
				info = str(m["from"]) + " – " + str(m["to"]) + " (" + info + ")"
			}
			graph(id, key, info, "pie", []row{{"label": p.t("monthly_cost"), "y": rounded(amount, 2)}, {"label": p.t("monthly_budget_remaining"), "y": max(0, rounded(budget-amount, 2))}})
		}
	}
	if r.active > 0 {
		points := []row{}
		for i := 1; i <= 12; i++ {
			key := monthStart(p.now).AddDate(0, i, 0).Format("2006-01")
			points = append(points, row{"label": key, "y": rounded(r.projection[key], 2)})
		}
		graph("rollingProjection", "rolling_projection", p.t("rolling_projection_info"), "line", points)
	}
	if extra != nil {
		cycles := extra["monthly_by_cycle_id"].([]row)
		for _, c := range cycles {
			code := integer(c["label"])
			if code >= 1 && code <= 4 {
				c["label"] = p.t([]string{"Daily", "Weekly", "Monthly", "Yearly"}[code-1])
			}
		}
		if len(cycles) > 1 {
			graph("cycleSplit", "billing_cycle_split", p.t("monthly_cost"), "pie", cycles)
		}
		if currencies := extra["monthly_by_currency"].([]row); len(currencies) > 1 {
			graph("currencySplit", "currency_split", p.t("monthly_cost"), "pie", currencies)
		}
		if integer(extra["active_recurring"])-integer(extra["missing_rate_count"]) >= 3 {
			graph("priceHistogram", "price_distribution", p.t("monthly_cost")+" · "+r.code, "count", extra["monthly_price_histogram"].([]row))
		}
		if years := extra["new_by_start_year"].([]row); len(years) > 1 {
			graph("newPerYear", "new_subscriptions_per_year", p.t("subscriptions"), "count", years)
		}
		if spend := extra["lifetime_estimate_top"].([]row); len(spend) > 1 {
			graph("lifetimeSpend", "lifetime_spend", p.t("estimated_from_current_prices"), "rank", spend)
		}
	}
	split := map[string][]row{}
	for _, g := range graphs {
		id := "stats-graphs"
		switch str(g["id"]) {
		case "newPerYearChart", "lifetimeSpendChart":
			id = "stats-history"
		case "rollingProjectionChart", "totalMonthlyCostChart":
			id = "stats-trends"
		}
		for _, point := range g["points"].([]row) {
			if truth(g["counts"]) {
				point["display"] = strconv.Itoa(integer(point["y"]))
			} else {
				point["display"] = moneyCode(point["y"], r.code)
			}
		}
		split[id] = append(split[id], g)
	}
	links := []row{{"id": "stats-overview", "label": p.t("general_statistics")}}
	groups := []row{}
	for _, group := range []struct {
		id, title string
		tiles     []row
	}{
		{"stats-trends", "trends_and_forecast", trends}, {"stats-graphs", "split_views", nil}, {"stats-history", "history_and_lifetime", history},
	} {
		if len(group.tiles)+len(split[group.id]) == 0 {
			continue
		}
		label := p.t(group.title)
		links = append(links, row{"id": group.id, "label": label})
		groups = append(groups, row{"id": group.id, "label": label, "tiles": group.tiles, "charts": split[group.id]})
	}
	v["statGroups"] = groups
	v["tableLabel"] = p.t("details")
	maps.Copy(v, row{"graphs": graphs, "sections": links, "code": r.code, "subtitle": strings.Join(selected, " · ")})
}
