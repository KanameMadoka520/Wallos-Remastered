package main

import (
	"fmt"
	"html/template"

	"slices"
	"strconv"
	"strings"
)

func moneyCode(v any, code string) string {
	symbol := map[string]string{"USD": "$", "EUR": "€", "GBP": "£", "JPY": "¥", "CNY": "¥", "INR": "₹", "KRW": "₩", "TWD": "NT$", "HKD": "HK$"}[code]
	if symbol == "" {
		symbol = code + " "
	}
	return symbol + money(v)
}
func logoURL(v any) string {
	raw := trimmed(v)
	if raw == "" {
		return ""
	}
	if strings.HasPrefix(raw, "images/") && !strings.Contains(raw, "..") {
		return raw
	}
	if strings.HasPrefix(raw, "https://") && webURL(raw) {
		return raw
	}
	if strings.ContainsAny(raw, "/\\?#") {
		return ""
	}
	return "images/uploads/logos/" + raw
}
func (p *page) group() string {
	if p.uid == 1 {
		return "admin"
	}
	if p.user["user_group"] == "trusted" {
		return "trusted"
	}
	return "free"
}
func (p *page) referenceView(u *unit) row {
	result := row{}
	privacy := truth(p.settings["screenshot_privacy_mode"])
	for key, kind := range map[string]string{"members": "household", "categories": "categories", "currencies": "currencies", "paymentMethods": "payment_methods", "pages": "subscription_pages"} {
		order := "id"
		if kind == "payment_methods" || kind == "categories" {
			order = `"order",id`
		}
		if kind == "subscription_pages" {
			order = "sort_order,id"
		}
		values := u.rows("SELECT * FROM "+kind+" WHERE user_id=? ORDER BY "+order, u.uid)
		for _, r := range values {
			if kind != "subscription_pages" {
				r["name"] = decoded(r["name"])
			}
			if kind == "currencies" {
				r["symbol"] = decoded(r["symbol"])
			}
			if privacy && kind != "currencies" {
				r["name"] = p.t(map[string]string{"members": "member", "categories": "category", "paymentMethods": "payment_method", "pages": "page"}[key]) + " " + str(r["id"])
				if kind == "payment_methods" {
					r["icon"] = "images/uploads/icons/banktransfer.png"
				}
				delete(r, "email")
			}
		}
		result[key] = values
	}
	return result
}
func (p *page) lookups(refs row, subscriptions []row) row {
	look := row{}
	labels := row{}
	cycles := row{}
	for _, k := range []string{"automatic", "manual_renewal", "enabled", "disabled", "on_due_date", "day_before", "days_before", "none"} {
		labels[k] = p.t(k)
	}
	labels["inactive"] = p.t("disabled")
	labels["one_time"] = p.t("One-time")
	for i, name := range []string{"Daily", "Weekly", "Monthly", "Yearly", "One-time"} {
		cycles[str(i+1)] = row{"one": p.t(name), "many": p.t([]string{"days", "weeks", "months", "years", "One-time"}[i])}
	}
	look["cycles"] = cycles
	look["i18n"] = labels
	for _, key := range []string{"members", "categories", "currencies", "paymentMethods", "pages"} {
		r := row{}
		for _, ref := range refs[key].([]row) {
			var value any = ref["name"]
			if key == "currencies" {
				value = pick(ref, "symbol", "code")
			} else if key == "paymentMethods" {
				value = pick(ref, "name", "icon")
			}
			r[str(ref["id"])] = value
		}
		look[key] = r
	}
	names := row{}
	for _, s := range subscriptions {
		names[str(s["id"])] = decoded(s["name"])
	}
	look["subscriptionNames"] = names
	return look
}

type rollup struct {
	insights                                                               row
	currentActual, currentForecast                                         []row
	projection                                                             map[string]float64
	pendingSavings                                                         float64
	highest                                                                row
	parts                                                                  map[string]map[int]float64
	active, inactive                                                       int
	monthly, savings, oneTime                                              float64
	entries, disabled, actual, projected, overdue, upcoming, cancellations []row
	budget                                                                 row
	code                                                                   string
}

func (p *page) rollup(u *unit, f filters) *rollup {
	source := &analysisSource{}
	stats, e := u.snap(f).analyze(source)
	fail(e)
	r := &rollup{budget: u.budgetReport(stats, u.budget()), projection: stats["projection"].(map[string]float64), parts: map[string]map[int]float64{"members": {}, "categories": {}, "paymentMethods": {}}}
	shares := stats["shares"].(map[int]float64)
	currentMonth := u.now.Format("2006-01")
	custom := truth(p.user["use_custom_period"])
	periodData := obj(r.budget["period"])
	matchesPeriod := func(date string) bool {
		if custom {
			return date >= str(periodData["from"]) && date <= str(periodData["to"])
		}
		return strings.HasPrefix(date, currentMonth)
	}
	if truth(p.settings["screenshot_privacy_mode"]) {
		r.projection = map[string]float64{}
	}
	rates, subs, rules := source.rates, source.subscriptions, source.rules
	r.code = str(rates[integer(p.user["main_currency"])]["code"])
	privacy := truth(p.settings["screenshot_privacy_mode"])
	if !privacy && p.path == "stats" {
		r.insights = costInsights(u.today(), stats, rates, integer(p.user["main_currency"]), number(obj(r.budget["month"])["budget"]))
	}
	names := map[int]string{}
	if !privacy {
		for _, item := range append(slices.Clone(stats["actual"].([]row)), stats["period_previous"].([]row)...) {
			share, ok := shares[integer(item["subscription_id"])]
			if !ok {
				share = 1
			}
			payment := merge(pick(item, "paid_at", "due_date", "main_currency_code_snapshot"), row{"subscription_name": decoded(item["subscription_name"]), "amount_main_snapshot": rounded(reportAmount(item)*share, 2), "main_currency_code_snapshot": r.code})
			if strings.HasPrefix(str(item["paid_at"]), currentMonth[:4]) {
				r.actual = append(r.actual, payment)
			}
			if matchesPeriod(str(item["paid_at"])) {
				r.currentActual = append(r.currentActual, payment)
			}
		}
	}
	for _, raw := range subs {
		sub := raw
		if privacy {
			sub = p.masked(raw)
		}
		id := integer(sub["id"])
		due := str(sub["next_payment"])
		name := decoded(sub["name"])
		names[id] = name
		itemRules := rules[id]
		if privacy {
			itemRules = nil
		}
		price := priceAt(sub, recurrence(sub), itemRules, due, rates)
		amount := number(price["amount_main"])
		share := shareFor(raw, f)
		base := number(sub["price"])
		if rate := number(rates[integer(sub["currency_id"])]["rate"]); rate > 0 {
			base /= rate
		}
		monthly := monthValue(sub, base) * share
		disabled := truth(sub["inactive"])
		one := integer(sub["cycle"]) == 5
		card := row{"name": name, "id": id, "logo": logoURL(sub["logo"]), "variant": logoURL(sub["logo_variant"]), "native": nativeTheme(sub), "date": due, "price": moneyCode(price["amount_original"], str(price["currency_code"]))}
		if truth(p.settings["convert_currency"]) {
			card["price"] = moneyCode(amount, r.code)
		}
		if !disabled && !one {
			if !truth(sub["due_paid"]) && due >= iso(u.now) {
				r.upcoming = append(r.upcoming, card)
			} else if !truth(sub["due_paid"]) && !truth(sub["auto_renew"]) {
				r.overdue = append(r.overdue, card)
			}
			if end := str(sub["cancellation_date"]); end >= iso(u.now) {
				r.cancellations = append(r.cancellations, merge(card, row{"date": end}))
			}
		}
		if truth(raw["exclude_from_stats"]) {
			continue
		}
		entry := row{"id": id, "name": name, "currency_code": r.code, "billing_cycle": p.cycleLabel(sub), "price_per_charge": rounded(base*share, 2), "monthly_equivalent": rounded(monthly, 2), "next_due": due}
		if disabled {
			r.inactive++
			r.savings += monthly
			r.disabled = append(r.disabled, entry)
			continue
		}
		if one {
			r.oneTime += amount * share
			continue
		}
		r.active++
		r.monthly += monthly
		if r.highest == nil || monthly > number(r.highest["monthly_equivalent"]) {
			r.highest = entry
		}
		if end := str(sub["cancellation_date"]); end >= iso(u.now) {
			r.pendingSavings += monthly
		}
		for k, rels := range map[string][]int{"members": ints(raw["payer_ids"]), "categories": ints(raw["category_ids"]), "paymentMethods": {integer(raw["payment_method_id"])}} {
			selected := map[string][]int{"members": f.Members, "categories": f.Categories, "paymentMethods": f.Methods}[k]
			for _, id := range rels {
				if len(selected) > 0 {
					if slices.Contains(selected, id) {
						r.parts[k][id] += monthly
					}
				} else {
					r.parts[k][id] += monthly / float64(len(rels))
				}
			}
		}
		r.entries = append(r.entries, entry)
	}
	if !privacy {
		for id, items := range stats["year_items"].(map[int][]row) {
			for _, item := range items {
				item := row{"name": names[id], "next_due": item["date"], "total_amount": rounded(number(item["amount_main"])*shares[id], 2), "currency_code": r.code}
				r.projected = append(r.projected, item)
				if matchesPeriod(str(item["next_due"])) {
					r.currentForecast = append(r.currentForecast, item)
				}
			}
		}
		if custom {
			for id, items := range stats["period_items"].(map[int][]row) {
				for _, item := range items {
					if !strings.HasPrefix(str(item["date"]), currentMonth[:4]) {
						r.currentForecast = append(r.currentForecast, row{"name": names[id], "next_due": item["date"], "total_amount": rounded(number(item["amount_main"])*shares[id], 2), "currency_code": r.code})
					}
				}
			}
		}
	} else {
		for _, k := range []string{"period", "month", "year"} {
			r.budget[k] = row{"actual": 0, "forecast": rounded(r.monthly, 2), "expected": rounded(r.monthly, 2)}
		}
	}
	for _, rows := range [][]row{r.projected, r.currentForecast} {
		slices.SortFunc(rows, func(a, b row) int {
			return strings.Compare(str(a["next_due"])+str(a["name"]), str(b["next_due"])+str(b["name"]))
		})
	}
	order := func(a, b row) int { return strings.Compare(str(a["date"]), str(b["date"])) }
	for _, items := range [][]row{r.overdue, r.upcoming, r.cancellations} {
		slices.SortStableFunc(items, order)
	}
	limit := integer(p.settings["upcoming_payments_limit"])
	if !slices.Contains([]int{3, 5, 10, 20}, limit) {
		limit = 3
	}
	r.upcoming = r.upcoming[:min(limit, len(r.upcoming))]
	return r
}
func (r *rollup) sets() row {
	return row{"currentActual": r.currentActual, "currentForecast": r.currentForecast, "subscriptions": r.entries, "savings": r.disabled, "actual": r.actual, "forecast": r.projected}
}
func (p *page) metric(r *rollup, key string, value any, format, set string) row {
	title := p.t(key)
	display := str(value)
	if format == "currency" {
		display = moneyCode(value, r.code)
	}
	if format == "percentage" {
		display = money(value) + "%"
	}
	formula := p.t(key+"_explanation_formula", title)
	if format == "percentage" {
		format = "percent"
	}
	payload := row{"total": rounded(number(value), 2), "total_format": format, "title": title, "formula": formula, "currency_code": r.code, "summary_cards": []row{{"label": title, "format": format, "value": value}}, "items_ref": set}
	if key == "projected_yearly_spend" || strings.HasPrefix(key, "yearly_budget") {
		payload["item_groups"] = []row{{"title": p.t("metric_explanation_group_actual_paid_history"), "items_ref": "actual"}, {"title": p.t("metric_explanation_group_projected_remaining"), "items_ref": "forecast"}}
	}
	return row{"key": key, "title": title, "display": display, "details": set != "", "payload": compact(payload)}
}
func (p *page) dashboard(v row) {
	p.read(func(u *unit) {
		r := p.rollup(u, filters{})
		group := p.group()
		key := group + "_user_group"
		if group == "admin" {
			key = "administrator_user_group"
		}
		v["group"] = group
		v["groupName"] = p.t(key)
		v["policy"] = p.t("homepage_upload_policy_" + group)
		if group == "trusted" {
			v["policy"] = fmt.Sprintf(p.t("homepage_upload_policy_trusted_dynamic"), integer(p.admin["trusted_subscription_upload_limit"]))
		}
		v["greeting"] = filled(obj(v["user"])["firstname"], str(obj(v["user"])["username"]))
		cards := []row{}
		for _, s := range []struct {
			class, title string
			items        []row
		}{{"overdue", "overdue_renewals", r.overdue}, {"upcoming", "upcoming_payments", r.upcoming}, {"cancellation", "upcoming_cancellations", r.cancellations}} {
			if len(s.items) > 0 || s.class == "upcoming" {
				cards = append(cards, row{"class": s.class, "title": p.t(s.title), "items": s.items})
			}
		}
		v["cards"] = cards
		v["metricSets"] = r.sets()
		if !truth(v["privacy"]) {
			v["recommendations"] = u.rows("SELECT id,title,description,savings FROM ai_recommendations WHERE user_id=? ORDER BY id DESC", p.uid)
		}
		v["lookups"] = p.lookups(p.referenceView(u), append(slices.Clone(r.entries), r.disabled...))
		year := obj(r.budget["year"])
		budget := p.budgetMetrics(r)
		v["metricGroups"] = []row{
			{"class": "budget", "title": p.t("your_budget"), "items": budget},
			{"class": "current", "title": p.t("your_subscriptions"), "items": []row{p.metric(r, "active_subscriptions", r.active, "number", "subscriptions"), p.metric(r, "monthly_cost", r.monthly, "currency", "subscriptions"), p.metric(r, "yearly_cost", r.monthly*12, "currency", "subscriptions")}},
			{"class": "savings", "title": p.t("your_savings"), "items": []row{p.metric(r, "inactive_subscriptions", r.inactive, "number", "savings"), p.metric(r, "monthly_savings", r.savings, "currency", "savings"), p.metric(r, "yearly_savings", r.savings*12, "currency", "savings")}},
		}
		v["segments"] = p.budgetSegments(year, r.code)
		if truth(year["configured"]) {
			v["yearly"] = moneyCode(year["budget"], r.code)
			v["projected"] = moneyCode(year["expected"], r.code)
		}
	})
}
func (p *page) budgetSegments(year row, code string) []row {
	if !truth(year["configured"]) {
		return nil
	}
	scale := max(1., number(year["expected"]), number(year["budget"]))
	out := []row{}
	for i, key := range []string{"actual", "forecast", "remaining"} {
		amount := number(year[key])
		if amount <= 0 {
			continue
		}
		color := []string{"#788bea", "#f4a261", "#35ae8a"}[i]
		style := template.CSS("background-color:" + color + ";flex-grow:" + strconv.FormatFloat(max(.01, amount/scale), 'f', 5, 64))
		out = append(out, row{"style": style, "swatch": template.CSS("background-color:" + color), "label": p.t([]string{"actual_paid_this_year", "metric_explanation_projected_remaining_total", "yearly_budget_remaining"}[i]), "value": moneyCode(amount, code)})
	}
	return out
}
