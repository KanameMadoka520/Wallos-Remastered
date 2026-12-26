package main

import (
	"bytes"
	"fmt"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/yuin/goldmark"
	"github.com/yuin/goldmark/extension"
	renderer "github.com/yuin/goldmark/renderer/html"
)

// Keep raw HTML and unsafe URI rendering disabled.
var noteRenderer = goldmark.New(goldmark.WithExtensions(extension.Table, extension.Strikethrough), goldmark.WithRendererOptions(renderer.WithHardWraps()))

func notesHTML(v any) string {
	var b bytes.Buffer
	if e := noteRenderer.Convert([]byte(str(v)), &b); e != nil {
		return ""
	}
	return strings.ReplaceAll(b.String(), "<a href=", `<a rel="noopener noreferrer" target="_blank" href=`)
}
func imageData(image row) row {
	r := omit(image, "path", "preview_path", "thumbnail_path", "user_id")
	base := "endpoints/media/subscriptionimage.php?id=" + str(image["id"]) + "&variant="
	r["thumbnail_url"] = base + "thumbnail"
	r["preview_url"] = base + "preview"
	r["original_url"] = base + "original"
	r["access_url"] = r["preview_url"]
	r["download_url"] = base + "original&download=1"
	return r
}
func (p *page) subDetails(u *unit, id int) row {
	state := u.state(id)
	sub := activeSubscription(state)
	if truth(p.settings["screenshot_privacy_mode"]) {
		return p.masked(sub)
	}
	r := merge(sub, presentSubscription(state))
	r["subscription_page_id"] = integer(sub["subscription_page_id"])
	r["detail_image_urls"] = []any{}
	if urls, e := readJSON([]byte(str(sub["detail_image_urls"]))); e == nil {
		r["detail_image_urls"] = array(urls)
	}
	images := u.rows("SELECT * FROM subscription_uploaded_images WHERE user_id=? AND subscription_id=? ORDER BY sort_order,upload_sequence,id", u.uid, id)
	for i, img := range images {
		images[i] = p.imageData(img)
	}
	r["uploaded_images"] = images
	if len(images) > 0 {
		r["detail_image"] = images[0]["access_url"]
	}
	records := u.rows("SELECT * FROM subscription_payment_records WHERE user_id=? AND subscription_id=? ORDER BY paid_at DESC,id DESC LIMIT 12", u.uid, id)
	for i, v := range records {
		records[i] = presentPayment(v)
	}
	r["payment_records"] = records
	r["remaining_value"] = u.usage(id)
	undo := u.latestPaid(id)
	r["due_paid"] = u.paid(id, str(sub["next_payment"]))
	r["undo_payment_id"] = integer(undo["payment_id"])
	r["undo_due_date"] = undo["due_date"]
	w := recurrence(sub).window(u.today())
	if w.Available {
		r["cycle_progress"] = w.Progress
	}
	r["notes_html"] = notesHTML(r["notes"])
	if p.path == "endpoints/subscription/getcalendar" {
		r["payer_user"] = relationNames(ints(sub["payer_ids"]), u.lookup("household"))
		r["category"] = relationNames(ints(sub["category_ids"]), u.lookup("categories"))
		r["payment_method"] = u.lookup("payment_methods")[integer(sub["payment_method_id"])]["name"]
		r["currency"] = u.lookup("currencies")[integer(sub["currency_id"])]["symbol"]
		r["price"] = fmt.Sprintf("%.2f", number(sub["price"]))
	}
	return r
}
func (p *page) masked(sub row) row {
	id := integer(sub["id"])
	seed, _ := strconv.ParseUint(hashText(p.session + "|" + str(id))[:8], 16, 32)
	name, notes := "Sample subscription", "Fictional subscription data"
	if strings.HasPrefix(p.lang, "zh") {
		name, notes = "示例订阅", "仅供截图的虚构内容"
	}
	return row{"id": id, "name": fmt.Sprintf("%s %03d", name, seed%1000), "notes": notes, "notes_html": notes, "logo": "", "price": float64(1+seed%1000) / 10,
		"url": "", "currency_id": p.user["main_currency"], "currency": "¤", "cycle": 3, "frequency": 1, "auto_renew": int(seed % 2), "start_date": iso(p.now.AddDate(0, -1, 0)),
		"next_payment": iso(p.now.AddDate(0, 0, int(seed%27+1))), "inactive": 0, "category_ids": ints(sub["category_ids"]), "payer_ids": ints(sub["payer_ids"]), "detail_image_urls": []string{}, "price_rules": []row{}, "payment_records": []row{}, "uploaded_images": []row{}}
}

type sumAmounts struct {
	main        float64
	unavailable bool
	original    originalTotal
}

func (s *sumAmounts) add(v row) {
	s.main += number(coalesce(v["amount_main_snapshot"], v["amount_main"]))
	s.unavailable = s.unavailable || v["main_currency_conversion_available"] == false
	o := &s.original
	code := str(coalesce(v["currency_code_snapshot"], v["currency_code"]))
	if code != "" {
		if o.Code == "" {
			o.Code = code
		}
		o.Mixed = o.Mixed || o.Code != code
		o.Amount += number(v["amount_original"])
		o.Available = !o.Mixed
	}
}
func (s sumAmounts) put(r row, key string) {
	r[key] = rounded(s.main, 2)
	r[key+"_main_currency_available"] = !s.unavailable
	o := s.original
	o.Amount = rounded(o.Amount, 2)
	r[key+"_original"] = o
}
func ruleText(rule row, lang string) string {
	if rule == nil {
		return tr(lang, "metric_explanation_regular_price_source")
	}
	if trimmed(rule["note"]) != "" {
		return trimmed(rule["note"])
	}
	switch rule["rule_type"] {
	case "date_range":
		return str(rule["start_date"]) + " – " + str(rule["end_date"])
	case "one_time":
		return str(rule["start_date"])
	default:
		if strings.HasPrefix(lang, "zh") {
			return "前 " + str(rule["max_cycles"]) + " 期"
		}
		return "First " + str(rule["max_cycles"]) + " cycles"
	}
}
func (u *unit) paymentHistory(id int, a row) row {
	sub := u.owned("subscriptions", id)
	if sub["lifecycle_status"] != "active" {
		fail(missing("Subscription"))
	}
	snap := u.snap(filters{})
	rules, rates, e := snap.pricing(jsonIDs([]int{id}))
	fail(e)
	main := str(rates[int(snap.mainID)]["code"])
	lang := str(u.val("SELECT language FROM user WHERE id=?", u.uid))
	sch := recurrence(sub)
	records := u.rows("SELECT * FROM subscription_payment_records WHERE user_id=? AND subscription_id=? ORDER BY paid_at DESC,id DESC", u.uid, id)
	thisYear := u.now.Year()
	minYear, maxYear := thisYear, thisYear+1
	include := func(v any) {
		if d, ok := parseDate(str(v)); ok {
			minYear = min(minYear, d.Year())
			maxYear = max(maxYear, d.Year())
		}
	}
	include(sub["start_date"])
	include(sub["next_payment"])
	for _, r := range records {
		include(r["paid_at"])
		include(r["due_date"])
	}
	available := []int{}
	for y := maxYear; y >= minYear; y-- {
		available = append(available, y)
	}
	year := integer(a["year"])
	if year < minYear || year > maxYear {
		year = thisYear
	}
	months := integer(a["range"])
	if !slices.Contains([]int{6, 12, 24, 36}, months) {
		months = 12
	}
	var sums [12][3]sumAmounts
	var total, actual, expected, projected sumAmounts
	paid := map[string]bool{}
	for i, item := range records {
		r := presentPayment(item)
		records[i] = r
		due := filled(item["due_date"], str(item["paid_at"]))
		price := priceAt(sub, sch, rules[id], due, rates)
		r["rule_summary_current"] = ruleText(obj(price["matched_rule"]), lang)
		r["expected_amount_main"] = price["amount_main"]
		r["ledger_difference_main"] = rounded(number(item["amount_main_snapshot"])-number(price["amount_main"]), 2)
		r["note_html"] = notesHTML(item["note"])
		if item["status"] != "paid" {
			continue
		}
		paid[due] = true
		total.add(r)
		if d, ok := parseDate(str(r["paid_at"])); ok {
			if d.Year() == thisYear {
				actual.add(r)
				projected.add(r)
			}
			if d.Year() == year {
				sums[d.Month()-1][0].add(r)
				sums[d.Month()-1][2].add(r)
			}
		}
	}
	forecast := func(from, end time.Time) []row {
		list := []row{}
		if truth(sub["inactive"]) {
			return list
		}
		for _, due := range sch.forecast(from, end, truth(sub["auto_renew"])) {
			if paid[due] {
				continue
			}
			v := priceAt(sub, sch, rules[id], due, rates)
			v["due_date"] = due
			v["main_currency_code"] = main
			v["rule_summary"] = ruleText(obj(v["matched_rule"]), lang)
			_, v["main_currency_conversion_available"] = paymentInfo(row{"currency_code_snapshot": v["currency_code"], "main_currency_code_snapshot": main, "fx_rate_to_main_snapshot": v["fx_rate_to_main"]})
			list = append(list, v)
		}
		return list
	}
	startOf := func(y int) time.Time { return time.Date(y, 1, 1, 0, 0, 0, 0, time.UTC) }
	for _, f := range forecast(u.today(), startOf(thisYear+1)) {
		expected.add(f)
		projected.add(f)
	}
	if year >= thisYear {
		from := startOf(year)
		if year == thisYear {
			from = u.today()
		}
		for _, f := range forecast(from, startOf(year+1)) {
			d, _ := parseDate(str(f["due_date"]))
			sums[d.Month()-1][1].add(f)
			sums[d.Month()-1][2].add(f)
		}
	}
	cash := []row{}
	for m, s := range sums {
		r := row{"month_number": m + 1}
		s[0].put(r, "actual_total")
		s[1].put(r, "predicted_total")
		s[2].put(r, "total")
		cash = append(cash, r)
	}
	summary := row{"record_count": len(records), "current_year": thisYear, "remaining_value": u.usage(id), "has_unavailable_exchange_snapshots": total.unavailable || projected.unavailable}
	total.put(summary, "invested_total")
	actual.put(summary, "actual_this_year_total")
	expected.put(summary, "predicted_remaining_total")
	projected.put(summary, "projected_total")
	return row{"subscription": row{"id": id, "name": decoded(sub["name"]), "next_payment": sub["next_payment"]},
		"filters": row{"available_years": available, "selected_year": year, "selected_range_months": months}, "summary": summary, "cashflow": cash, "forecast": forecast(u.today(), u.today().AddDate(0, months, 1)), "records": records}
}
