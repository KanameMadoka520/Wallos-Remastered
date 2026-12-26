package main

import (
	"cmp"
	_ "embed"
	"encoding/json"
	"fmt"
	"html/template"
	"maps"
	"regexp"
	"slices"
	"strconv"
	"strings"
)

//go:embed bulk.json
var bulkLabels []byte
var bulkMessages map[string]row

func init() {
	if e := json.Unmarshal(bulkLabels, &bulkMessages); e != nil {
		panic(e)
	}
}

// Existing languages include positional PHP placeholders. Only insert plain
// values, without interpreting a translation as markup or a printf program.
var placeholder = regexp.MustCompile(`%(?:([1-9][0-9]?)\$)?(?:[0-9]*\.?[0-9]*)?[sdif%]`)

func interpolate(label string, args ...any) string {
	index := 0
	return placeholder.ReplaceAllStringFunc(label, func(tag string) string {
		if tag == "%%" {
			return "%"
		}
		i := index
		if pos := strings.IndexByte(tag, '$'); pos > 0 {
			i = integer(tag[1:pos]) - 1
		} else {
			index++
		}
		if i >= len(args) || i < 0 {
			return tag
		}
		return str(args[i])
	})
}
func (p *page) msg(key string, args ...any) string { return interpolate(p.t(key), args...) }
func series(a, b int) []int {
	result := make([]int, 0, b-a+1)
	for i := a; i <= b; i++ {
		result = append(result, i)
	}
	return result
}
func listIndex(items any) map[int]row {
	values := map[int]row{}
	for _, v := range array(items) {
		it := obj(v)
		values[integer(it["id"])] = it
	}
	return values
}
func (p *page) mediaPolicy() row {
	get := func(key string, def, minN, maxN int) int {
		return max(minN, min(integer(coalesce(p.admin[key], def)), maxN))
	}
	mb := get("subscription_image_max_size_mb", 10, 1, 50)
	limit := get("trusted_subscription_upload_limit", 1, 0, 20)
	external := get("subscription_image_external_url_limit", 10, 0, 50)
	types := ".jpg, .jpeg, .png, .webp"
	message := p.msg("subscription_image_free_notice_dynamic", external)
	switch p.group() {
	case "admin":
		message = p.t("subscription_image_admin_notice")
	case "trusted":
		message = p.msg("subscription_image_trusted_notice_dynamic", limit)
	}
	return row{"mb": mb, "bytes": mb << 20, "limit": limit, "external": external, "types": types, "accept": ".jpg,.jpeg,.png,.webp,image/jpeg,image/png,image/webp", "tooLarge": p.msg("subscription_image_too_large_dynamic", mb), "tooMany": p.msg("subscription_image_upload_limit_dynamic", limit), "placeholder": p.msg("subscription_image_external_urls_placeholder_dynamic", external), "notice": p.msg("subscription_image_limits_notice_dynamic", mb, types, external), "groupNotice": message}
}
func (p *page) subscriptionPreferences() row {
	columns := integer(p.settings["subscription_display_columns"])
	if columns < 1 || columns > 3 {
		columns = 1
	}
	var visible row
	_ = json.Unmarshal([]byte(str(p.settings["subscription_value_visibility"])), &visible)
	metrics := !(visible["invested"] == false && visible["remaining"] == false && visible["used"] == false)
	mode := func(which string) string {
		if p.settings["subscription_image_layout_"+which] == "grid" {
			return "grid"
		}
		return "focus"
	}
	return row{"displayColumns": columns, "valueVisibility": row{"metrics": truth(coalesce(visible["metrics"], metrics)), "payment_records": truth(coalesce(visible["payment_records"], true))}, "imageLayout": row{"form": mode("form"), "detail": mode("detail")}}
}
func (p *page) filterQuery() filters {
	q := p.r.URL.Query()
	ids := func(primary, alias string) []int {
		out := []int{}
		for _, s := range strings.Split(filled(q.Get(primary), q.Get(alias)), ",") {
			if n, e := strconv.Atoi(s); e == nil && n > 0 {
				out = append(out, n)
			}
		}
		slices.Sort(out)
		return slices.Compact(out)
	}
	f := filters{Members: ids("members", "member"), Categories: ids("categories", "category"), Methods: ids("payments", "payment"), State: q.Get("state"), Renewal: filled(q.Get("renewalType"), q.Get("renewal_type")), Sort: p.cookie("sortOrder"), Bottom: truth(p.settings["disabled_to_bottom"])}
	if truth(p.settings["hide_disabled"]) {
		f.State = "0"
	}
	if f.Sort != "payment_total_main" && f.Sort != "remaining_value" && sortColumns[f.Sort] == "" {
		f.Sort = "manual_order"
	}
	if !f.valid() {
		fail(invalid("Invalid subscription filter."))
	}
	return f
}
func (p *page) pageLabels() row {
	labels := row{}
	for k, name := range map[string]string{"pagesTitle": "subscription_pages", "manage": "subscription_pages_manage", "all": "subscription_page_all", "unassigned": "subscription_page_unassigned", "fieldLabel": "subscription_page_field_label", "add": "subscription_page_add", "empty": "subscription_page_empty", "namePlaceholder": "subscription_page_name_placeholder", "deleteConfirm": "subscription_page_delete_confirm", "saveAction": "subscription_page_save_name", "manageHint": "subscription_page_manage_hint"} {
		labels[k] = p.t(name)
	}
	labels["dragHandleTitle"] = "Drag to reorder pages"
	labels["deleteAction"] = "Delete Page"
	if p.lang == "zh_cn" {
		labels["dragHandleTitle"] = "拖动排序分页"
		labels["deleteAction"] = "删除分页"
	} else if p.lang == "zh_tw" {
		labels["dragHandleTitle"] = "拖曳排序分頁"
		labels["deleteAction"] = "刪除分頁"
	}
	return labels
}
func (p *page) cycles() []row {
	out := []row{}
	for i, k := range []string{"Daily", "Weekly", "Monthly", "Yearly", "One-time"} {
		out = append(out, row{"id": i + 1, "name": p.t(k)})
	}
	return out
}
func (p *page) cycleLabel(sub row) string {
	n, f := integer(sub["cycle"]), integer(sub["frequency"])
	if n < 1 || n > 5 {
		return p.t("unknown", "Unknown")
	}
	if f < 2 || n == 5 {
		return p.t([]string{"", "Daily", "Weekly", "Monthly", "Yearly", "One-time"}[n])
	}
	return str(f) + " " + p.t([]string{"", "days", "weeks", "months", "years"}[n])
}
func (p *page) displayDate(s any) string {
	d, ok := parseDate(str(s))
	if !ok {
		return str(s)
	}
	if strings.HasPrefix(p.lang, "zh") {
		return d.Format("2006年1月2日")
	}
	if p.lang == "en" {
		return d.Format("Jan 2, 2006")
	}
	return iso(d)
}
func (p *page) subscriptionPage(v row, full bool) {
	f := p.filterQuery()
	if !truth(p.settings["screenshot_privacy_mode"]) {
		f.Paid = p.r.URL.Query().Get("paidStatus")
		if !f.valid() {
			fail(invalid("Invalid payment filter."))
		}
	}
	window := p.newCardWindow(full)
	derived := (f.Sort == "price" && truth(p.settings["screenshot_privacy_mode"])) || f.Sort == "payment_total_main" || f.Sort == "remaining_value"
	v["pager"] = window
	privacy := truth(p.settings["screenshot_privacy_mode"])
	active := "all"
	var data *listResult
	var trash, choices []row
	var refs, state row
	p.read(func(u *unit) {
		refs = p.referenceView(u)
		state = p.pageSummary(u, refs["pages"].([]row))
		filter := p.r.URL.Query().Get("subscription_page")
		if filter == "unassigned" {
			active = filter
			f.Page = -1
		}
		for _, r := range state["pages"].([]row) {
			if str(r["id"]) == filter {
				f.Page = int64(integer(r["id"]))
				active = filter
			}
			if privacy {
				r["name"] = p.t("subscription_page_field_label", "Page") + " " + str(r["id"])
			}
		}
		state["currentFilter"] = active
		var e error
		var limit func([]row) []row
		if !derived {
			limit = func(records []row) []row {
				if f.Sort == "price" {
					sortByPrice(records, listIndex(refs["currencies"]), integer(p.user["main_currency"]), f.Bottom, truth(p.settings["monthly_price"]))
				}
				return p.selectCards(window, refs, full, privacy, records)
			}
		}
		data, e = u.snap(f).listCards(limit)
		fail(e)
		if full {
			trash = u.rows("SELECT id,name,price,currency_id,logo,trashed_at,scheduled_delete_at,CAST(next_payment AS TEXT) AS next_payment,exclude_from_stats FROM subscriptions WHERE user_id=? AND lifecycle_status='trashed' ORDER BY trashed_at DESC,id DESC", u.uid)
			choices = u.rows("SELECT id,name FROM subscriptions WHERE user_id=? AND inactive=0 AND lifecycle_status='active' ORDER BY name COLLATE NOCASE,id", u.uid)
		}
	})
	maps.Copy(v, refs)
	maps.Copy(v, state)
	cards := p.makeCards(data, f, v, privacy, derived)
	maps.Copy(v, row{"state": state, "filter": active, "filters": f, "sort": f.Sort, "cards": cards, "mobile": truth(p.settings["mobile_nav"]), "settings": p.settings})
	if !full {
		return
	}
	rates := listIndex(refs["currencies"])
	currency := rates[integer(p.user["main_currency"])]
	for i, r := range trash {
		if privacy {
			r = p.masked(r)
			trash[i] = r
		}
		r["name"] = decoded(r["name"])
		r["logo"] = logoURL(r["logo"])
		r["price"] = moneyCode(r["price"], str(rates[integer(r["currency_id"])]["code"]))
	}
	for _, r := range choices {
		if privacy {
			r["name"] = p.masked(r)["name"]
		} else {
			r["name"] = decoded(r["name"])
		}
	}
	lang := "en"
	if v["zh"] == true {
		lang = "zh"
	}
	v["noCategory"] = uncategorizedCategory(refs["categories"].([]row))
	pref := p.subscriptionPreferences()
	actions := []row{}
	for i, key := range []string{"bold", "italic", "list", "link"} {
		actions = append(actions, row{"action": key, "label": p.t("notes_" + key), "icon": []string{"bold", "italic", "list-ul", "link"}[i]})
	}
	maps.Copy(v, row{"preferences": pref, "columns": pref["displayColumns"], "visible": pref["valueVisibility"], "trash": trash, "strings": p.pageLabels(), "bulk": bulkMessages[lang], "pageNameMax": 40, "group": p.group(), "canUpload": p.group() != "free", "policy": p.mediaPolicy(), "timezone": str(p.settings["user_timezone"]), "frequencies": series(1, 366), "days": series(2, 180), "tools": actions, "add": p.r.URL.Query().Has("add"), "cycles": p.cycles(), "choices": choices, "mainSymbol": filled(currency["symbol"], str(currency["code"]))})
}
func (p *page) listFragment() {
	v := p.baseView()
	p.subscriptionPage(v, false)
	if p.r.URL.Query().Get("format") == "json" {
		p.success(row{"html": p.fragment("cards-fragment", v), "current_filter": v["filter"], "visible_count": len(v["cards"].([]row)), "pager": v["pager"], "pages": v["pages"], "counts": v["counts"]})
	} else {
		p.html("cards-fragment", v)
	}
}
func (p *page) makeCards(data *listResult, f filters, v row, privacy, derived bool) []row {
	members, categories, methods, fx := listIndex(v["members"]), listIndex(v["categories"]), listIndex(v["paymentMethods"]), listIndex(v["currencies"])
	rel := func(group map[int]row, ids []int) string {
		names := []string{}
		for _, id := range ids {
			if r := group[id]; r != nil {
				r["count"] = integer(r["count"]) + 1
				names = append(names, str(r["name"]))
			}
		}
		return strings.Join(names, ", ")
	}
	cards := make([]row, 0, len(data.Subscriptions))
	for _, sub := range data.Subscriptions {
		if privacy {
			sub = p.masked(sub)
		}
		id, cid := integer(sub["id"]), integer(sub["currency_id"])
		code := str(fx[cid]["code"])
		price := number(sub["price"])
		rawPrice := moneyCode(price, code)
		if truth(p.settings["convert_currency"]) && positiveRate(fx[cid]["rate"]) {
			price = priceInMain(sub, fx, integer(p.user["main_currency"]))
			code = data.MainCode
		}
		once, auto, inactive := integer(sub["cycle"]) == 5, truth(sub["auto_renew"]), truth(sub["inactive"])
		if truth(p.settings["monthly_price"]) && !once {
			price = monthValue(sub, price)
		}
		method := methods[integer(sub["payment_method_id"])]
		card := merge(sub, row{"name": decoded(sub["name"]), "logo": logoURL(sub["logo"]), "logo_variant": logoURL(sub["logo_variant"]), "native": nativeTheme(sub), "billing_cycle": p.cycleLabel(sub), "once": once, "renew": !inactive && !auto && !once, "due_date": sub["next_payment"], "displayDate": p.displayDate(sub["next_payment"]), "displayPrice": moneyCode(price, code), "price": price, "extra": "", "renewalTitle": p.t("automatically_renews"), "payment_method_icon": logoURL(method["icon"]), "payment_method_name": rel(methods, []int{integer(sub["payment_method_id"])}), "categories": rel(categories, ints(sub["category_ids"])), "payers": rel(members, ints(sub["payer_ids"])), "progress": 0, "total": moneyCode(0, data.MainCode)})
		if !auto {
			card["renewalTitle"] = p.t("manual_renewal")
		}
		if once {
			card["renewalTitle"] = p.t("One-time")
		}
		if truth(p.settings["show_original_price"]) && card["displayPrice"] != rawPrice {
			card["original"] = rawPrice
		}
		for i, on := range []bool{inactive, !auto, once, truth(sub["exclude_from_stats"])} {
			if on {
				card["extra"] = str(card["extra"]) + []string{" inactive", " manual", " one-time", " no-stats"}[i]
			}
		}
		url := decoded(sub["url"])
		if url != "" && !strings.Contains(url, "://") {
			url = "https://" + url
		}
		if !webURL(url) {
			url = ""
		}
		card["url"] = url
		if trimmed(sub["notes"]) != "" {
			card["rendered"] = template.HTML(notesHTML(decoded(sub["notes"])))
		}
		if !privacy {
			p.cardDetails(card, id, data, fx)
		}
		cards = append(cards, card)
	}
	slices.SortStableFunc(cards, func(a, b row) int {
		if once := cmp.Compare(integer(a["once"]), integer(b["once"])); once != 0 {
			return once
		}
		switch f.Sort {
		case "price", "payment_total_main", "remaining_value":
			if !derived {
				return 0
			}
			if diff := cmp.Compare(integer(a["inactive"]), integer(b["inactive"])); f.Bottom && diff != 0 {
				return diff
			}
			return cmp.Compare(number(b[f.Sort]), number(a[f.Sort]))
		}
		return 0
	})
	if derived {
		cards = v["pager"].(*cardWindow).selectPage(cards, func(r row) string { return str(r["name"]) })
	}
	group := map[string]map[int]row{"payer_user_id": members, "category_id": categories, "payment_method_id": methods}[f.Sort]
	last, one := -1, false
	for _, card := range cards {
		titles := []string{}
		if truth(card["once"]) && !one {
			titles = append(titles, p.t("lifetime_purchases", "Lifetime Purchases"))
			one = true
			last = -1
		}
		if key := integer(card[f.Sort]); group != nil && key != last {
			if r := group[key]; r != nil {
				titles = append(titles, str(r["name"]))
			}
			last = key
		}
		card["titles"] = titles
	}
	return cards
}
func (p *page) cardDetails(card row, id int, data *listResult, fx map[int]row) {
	uploads, external := []row{}, []string{}
	for _, image := range data.Images[id] {
		uploads = append(uploads, p.imageData(image))
	}
	var urls []string
	_ = json.Unmarshal([]byte(str(card["detail_image_urls"])), &urls)
	for _, url := range urls {
		if webURL(url) {
			external = append(external, url)
		}
	}
	card["uploads"] = uploads
	card["external"] = external
	card["mediaCount"] = len(uploads) + len(external)
	labels := []row{}
	for _, r := range data.Rules[id] {
		label := ruleText(omit(r, "note"), p.lang) + " · " + moneyCode(r["price"], str(fx[integer(r["currency_id"])]["code"]))
		labels = append(labels, row{"label": label, "note": template.HTML(notesHTML(decoded(r["note"])))})
	}
	card["rules"] = labels
	card["ruleCount"] = p.msg("subscription_price_rules_count_dynamic", len(labels))
	card["canPay"] = !truth(card["inactive"]) && validDate(str(card["due_date"]))
	card["paid"] = data.DuePaid[id]
	card["undo"] = data.Undo[id]
	if n := data.Counts[id]; n > 0 {
		card["paymentCount"] = p.msg("subscription_payment_history_count_dynamic", n)
		latest := data.Recent[id][0]
		card["latest"] = latest
		card["latestLabel"] = moneyCode(latest["amount_original"], str(latest["currency_code_snapshot"]))
	}
	main := data.MainCode
	card["payment_total_main"] = data.Totals[id]
	card["total"] = moneyCode(data.Totals[id], main)
	if total := data.Summary[id]; total != nil && !total.Convertible {
		if total.Original.Available {
			card["total"] = moneyCode(total.Original.Amount, total.Original.Code)
		} else {
			card["total"] = p.t("subscription_payment_exchange_rate_missing")
		}
	}
	w := data.Windows[id]
	card["progress"] = max(0, min(w.Progress, 100))
	value := cycleValue(card, w, data.Effective[id], data.Current[id])
	if !truth(value["available"]) {
		return
	}
	card["remaining_value"] = number(value["remaining_value_main"])
	card["remaining"] = moneyCode(value["remaining_value_main"], main)
	card["days"] = p.msg("subscription_remaining_value_days_dynamic", w.Remaining, w.Total, fmt.Sprintf("%.2f", 100*float64(w.Remaining)/float64(max(w.Total, 1))))
	card["source"] = ruleText(obj(data.Effective[id]["matched_rule"]), p.lang)
	if truth(value["from_ledger"]) {
		card["source"] = p.t("subscription_payment_latest_record")
	}
	used := number(value["manual_used_value_main"])
	if used > 0 {
		card["used"] = moneyCode(used, main)
		card["unused"] = moneyCode(number(value["current_cycle_value_main"])-used, main)
		card["mode"] = p.t("subscription_manual_used_value_manual_badge")
	}
}

func (p *page) saveSubscriptionPreferences() {
	a := p.rowIn
	cols := strictInt(a["display_columns"], 1, 3)
	layout := func(name string) string {
		if a[name] == "grid" {
			return "grid"
		}
		return "focus"
	}
	visible := obj(a["value_visibility"])
	visibility := row{"metrics": truth(coalesce(visible["metrics"], true)), "payment_records": truth(coalesce(visible["payment_records"], true))}
	update := row{"subscription_display_columns": cols, "subscription_value_visibility": compact(visibility), "subscription_image_layout_form": layout("image_layout_form"), "subscription_image_layout_detail": layout("image_layout_detail")}
	p.write(func(u *unit) { u.settings(update) })
	maps.Copy(p.settings, update)
	p.success(row{"preferences": p.subscriptionPreferences()})
}
func (u *unit) settings(values row) {
	if u.edit("settings", values, "user_id=?", u.uid) == 0 {
		u.insert("settings", merge(values, row{"user_id": u.uid}))
	}
}
