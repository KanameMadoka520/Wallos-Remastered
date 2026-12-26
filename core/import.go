package main

import (
	"bytes"
	"encoding/base64"
	"image"
	"path"
	"regexp"
	"slices"
	"strings"
	"time"
)

// A file can reference only IDs declared in the same document. Never interpret
// them as local database IDs or use an imported file name as a disk path.
type importPlan struct {
	doc      row
	lists    map[string][]row
	ids      map[string]map[int]int
	logos    map[string]string
	files    map[int][]row
	oldLogos map[string]bool
	media    *mediaChanges
	decoded  int
	pixels   int64
	warnings []string
}

var transferTables = []string{"currencies", "categories", "household", "payment_methods", "folders", "subscriptions"}

func importText(v any, limit int) string {
	if v == nil {
		return ""
	}
	s, ok := v.(string)
	if !ok || len(s) > limit || strings.ContainsRune(s, 0) {
		fail(invalid("Invalid text value in account data."))
	}
	return s
}
func importRows(v any, limit int) []row {
	if v == nil {
		return []row{}
	}
	list := array(v)
	if list == nil || len(list) > limit {
		fail(invalid("Invalid list in account data."))
	}
	rows := make([]row, 0, len(list))
	for _, item := range list {
		if obj(item) == nil {
			fail(invalid("Invalid record."))
		}
		rows = append(rows, merge(obj(item)))
	}
	return rows
}
func newImport(doc row) *importPlan {
	if doc["format"] != dataFormat || integer(doc["version"]) != 1 {
		fail(invalid("Choose an unmodified wallos-user-data version 1 document."))
	}
	if own := obj(doc["remastered"]); own != nil && (integer(own["version"]) != 1 || !truth(own["embedded"])) {
		fail(invalid("This file is incomplete or from a newer release."))
	}
	plan := &importPlan{doc: doc, lists: map[string][]row{}, ids: map[string]map[int]int{}, logos: map[string]string{}, files: map[int][]row{}, oldLogos: map[string]bool{}, warnings: []string{}}
	for _, key := range transferTables {
		if doc[key] == nil {
			fail(invalid("Missing " + key + " list."))
		}
		plan.lists[key] = importRows(doc[key], 5000)
		plan.ids[key] = map[int]int{}
		for _, r := range plan.lists[key] {
			if typeOf(r["id"]) != "integer" {
				fail(invalid("Invalid record ID."))
			}
			id := asID(r["id"])
			if _, exists := plan.ids[key][id]; exists {
				fail(invalid("Repeated record ID in " + key + "."))
			}
			plan.ids[key][id] = 0
		}
	}
	if _, ok := plan.ids["currencies"][asID(doc["main_currency"])]; !ok {
		fail(invalid("Missing main currency."))
	}
	plan.lists["cost_history"] = importRows(doc["cost_history"], 50000)
	return plan
}
func (plan *importPlan) ref(table string, v any) int {
	id := plan.ids[table][asID(v)]
	if id == 0 {
		fail(invalid("Missing reference in " + table + "."))
	}
	return id
}
func (plan *importPlan) optional(table string, v any) any {
	if v == nil || str(v) == "0" || str(v) == "" {
		return nil
	}
	return plan.ref(table, v)
}
func (plan *importPlan) refList(table string, list any) []int {
	out := []int{}
	if list != nil && array(list) == nil {
		fail(invalid("Expected reference list."))
	}
	for _, value := range array(list) {
		id := plan.ref(table, value)
		if !slices.Contains(out, id) {
			out = append(out, id)
		}
		if len(out) > 100 {
			fail(invalid("Too many references."))
		}
	}
	if len(out) == 0 {
		records := plan.lists[table]
		if len(records) == 0 {
			fail(invalid("A subscription needs an entry in " + table + "."))
		}
		out = append(out, plan.ref(table, records[0]["id"]))
	}
	return out
}
func (plan *importPlan) picture(name string, maxBytes int, logo bool) []byte {
	data := str(obj(plan.doc["images"])[name])
	if len(data) == 0 || len(data) > base64.StdEncoding.EncodedLen(maxBytes) {
		fail(invalid("Missing or oversized account image."))
	}
	b, e := base64.StdEncoding.Strict().DecodeString(data)
	if e != nil || len(b) > maxBytes {
		fail(invalid("Invalid account image."))
	}
	plan.decoded += len(b)
	cfg, _, e := image.DecodeConfig(bytes.NewReader(b))
	if e != nil || cfg.Width <= 0 || cfg.Width > 8000 || cfg.Height <= 0 || cfg.Height > 8000 || logo && cfg.Width*cfg.Height > 16000000 {
		fail(invalid("Invalid image dimensions."))
	}
	plan.pixels += int64(cfg.Width * cfg.Height)
	if plan.pixels > 400000000 || plan.decoded > 72<<20 {
		fail(invalid("Image size limit exceeded."))
	}
	return b
}
func (plan *importPlan) prepareImages(p *page) {
	logo := func(v any) {
		name := importText(v, 256)
		if name == "" || plan.logos[name] != "" {
			return
		}
		if name != path.Base(name) || strings.Contains(name, "\\") {
			fail(invalid("Invalid image reference."))
		}
		data := plan.picture(name, 8<<20, true)
		p.processImage(func() {
			// Decode every imported logo. Only known raster formats may be served.
			_, typ := readPicture(data, true)
			plan.logos[name] = plan.media.put("", "."+typ, bytes.NewReader(data))
		})
	}
	policy := p.mediaPolicy()
	for _, method := range plan.lists["payment_methods"] {
		logo(method["image"])
	}
	for _, sub := range plan.lists["subscriptions"] {
		logo(sub["logo"])
		logo(sub["logo_variant"])
		id := integer(sub["id"])
		files := importRows(obj(sub["remastered"])["attachments"], 100)
		if len(files) > 0 && (p.group() == "free" || p.group() == "trusted" && len(files) > integer(policy["limit"])) {
			fail(fault(403, "media_limit", "Attachment count exceeds account permissions."))
		}
		for i, file := range files {
			data := plan.picture(importText(file["image"], 256), integer(policy["bytes"]), false)
			var r row
			p.processImage(func() { r = plan.media.storePicture(data, importText(file["original_name"], 1024), false, false) })
			r["compressed"] = integer(truth(file["compressed"]))
			r["upload_sequence"] = integer(coalesce(file["upload_sequence"], i+1))
			r["sort_order"] = integer(coalesce(file["sort_order"], i+1))
			if created := importTimestamp(file["created_at"]); created != "" {
				r["created_at"] = created
			}
			plan.files[id] = append(plan.files[id], r)
		}
	}
}
func importTimestamp(v any) string {
	s := importText(v, 40)
	if s == "" {
		return ""
	}
	if _, e := time.Parse(time.DateTime, s); e != nil {
		if _, e = time.Parse(time.RFC3339, s); e != nil {
			fail(invalid("Invalid timestamp."))
		}
	}
	return s
}
func (p *page) replaceData(doc row) row {
	plan := newImport(doc)
	plan.media = &mediaChanges{root: p.uploadRoot()}
	defer plan.media.close()
	var rev string
	p.read(func(u *unit) { rev = u.transferRevision() })
	plan.prepareImages(p)
	var result row
	p.write(func(u *unit) {
		if u.transferRevision() != rev {
			fail(conflict())
		}
		result = plan.apply(p, u)
	})
	plan.media.commit(p)
	p.removeUnlinkedLogos(plan.media.root, plan.oldLogos)
	return result
}

var replaceable = []string{"subscription_payment_records", "subscription_price_rules", "subscription_uploaded_images", "subscriptions", "subscription_pages", "categories", "household", "payment_methods", "currencies", "total_yearly_cost"}

func (u *unit) transferRevision() string {
	// Protect edits made while an uploaded archive was decoded. No media or
	// network operations hold the write transaction.
	parts := row{"budget": u.budget()}
	for _, table := range replaceable {
		parts[table] = version(u.rows("SELECT * FROM "+ident(table)+" WHERE user_id=? ORDER BY id", u.uid))
	}
	for _, table := range []string{"subscription_categories", "subscription_payers"} {
		parts[table] = version(u.rows("SELECT l.* FROM "+ident(table)+" l JOIN subscriptions s ON s.id=l.subscription_id WHERE s.user_id=? ORDER BY s.id,l.position", u.uid))
	}
	return version(parts)
}
func (plan *importPlan) apply(p *page, u *unit) row {
	removed := integer(u.val("SELECT count(*) FROM subscriptions WHERE user_id=?", u.uid))
	for _, r := range u.rows("SELECT logo,logo_variant FROM subscriptions WHERE user_id=?1 UNION ALL SELECT icon,NULL FROM payment_methods WHERE user_id=?1", u.uid) {
		for _, v := range r {
			if name := trimmed(v); name != "" {
				plan.oldLogos[strings.TrimPrefix(name, logoFolder)] = true
			}
		}
	}
	plan.media.remove = u.rows("SELECT path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE user_id=?", u.uid)
	keep := map[string]int{"currencies": integer(u.budget()["main_currency"])}
	for _, kind := range []string{"categories", "household"} {
		if len(plan.lists[kind]) > 0 {
			keep[kind] = integer(u.val("SELECT min(id) FROM "+kind+" WHERE user_id=?", u.uid))
		}
	}
	for _, table := range replaceable {
		u.exec("DELETE FROM "+ident(table)+" WHERE user_id=? AND id<>?", u.uid, keep[table])
	}
	u.exec("DELETE FROM subscription_bulk_requests WHERE user_id=?", u.uid)
	u.exec("DELETE FROM ai_recommendations WHERE user_id=?", u.uid)
	u.exec("DELETE FROM last_exchange_update WHERE user_id=?", u.uid)
	plan.references(u, keep)
	added := row{}
	for _, table := range transferTables {
		added[table] = len(plan.lists[table])
	}
	for _, sub := range plan.lists["subscriptions"] {
		plan.subscription(p, u, sub, added)
	}
	for _, sub := range plan.lists["subscriptions"] {
		if replacement := plan.optional("subscriptions", sub["replacement_subscription_id"]); replacement != nil {
			id := plan.ref("subscriptions", sub["id"])
			if replacement == id || !truth(sub["inactive"]) {
				fail(invalid("Invalid replacement subscription."))
			}
			u.save("subscriptions", id, row{"replacement_subscription_id": replacement})
		}
	}
	for _, item := range plan.lists["cost_history"] {
		if !validDate(str(item["date"])) || decimal(item["cost"]) < 0 {
			fail(invalid("Invalid cost history."))
		}
		u.save("total_yearly_cost", 0, row{"date": item["date"], "currency": str(plan.ref("currencies", item["currency_id"])), "cost": decimal(item["cost"])})
	}
	added["cost_history"] = len(plan.lists["cost_history"])
	b := obj(plan.doc["budget"])
	values := budgetValues(row{"budget": b["monthly"], "yearly_budget": b["yearly"], "period_budget": b["period"], "budget_period_type": filled(b["period_type"], "monthly"), "budget_period_anchor_date": filled(b["period_anchor_date"], iso(u.now)), "budget_period_second_day": coalesce(b["period_second_day"], 16), "use_custom_period": truth(b["use_custom_period"])})
	u.edit("user", values, "id=?", u.uid)
	return row{"added": added, "removed_subscriptions": removed, "notes": plan.warnings}
}

var shippedIcon = regexp.MustCompile(`^images/uploads/icons/[A-Za-z0-9._-]+\.png$`)

func (plan *importPlan) references(u *unit, keep map[string]int) {
	for _, key := range []string{"currencies", "categories", "household", "folders", "payment_methods"} {
		table := key
		if table == "folders" {
			table = "subscription_pages"
		}
		items := plan.lists[key]
		primary := 0
		for _, r := range items {
			if primary == 0 || primary > integer(r["id"]) {
				primary = integer(r["id"])
			}
		}
		if key == "currencies" {
			primary = asID(plan.doc["main_currency"])
		}
		// Replace the main currency first, without temporarily breaking its FK.
		if key == "currencies" {
			slices.SortStableFunc(items, func(a, b row) int { return integer(integer(b["id"]) == primary) - integer(integer(a["id"]) == primary) })
		}
		for i, item := range items {
			old := asID(item["id"])
			local := 0
			if old == primary {
				local = keep[table]
			}
			data := row{"name": importText(item["name"], 1024)}
			switch table {
			case "currencies":
				data["symbol"] = importText(item["symbol"], 64)
				data["code"] = importText(item["code"], 16)
				data["rate"] = decimal(coalesce(item["rate"], 1))
				if old == primary {
					data["rate"] = 1
				}
			case "household":
				data["email"] = importText(item["email"], 254)
			case "subscription_pages":
				data["color"] = importText(item["color"], 16)
			case "payment_methods":
				data["enabled"] = integer(truth(coalesce(item["enabled"], 1)))
			}
			id := u.writeReference(table, local, data, true)
			plan.ids[key][old] = id
			if table == "payment_methods" || table == "categories" {
				fields := row{"order": i + 1}
				if table == "payment_methods" {
					icon := importText(item["icon"], 255)
					if shippedIcon.MatchString(icon) {
						fields["icon"] = icon
					} else if file := plan.logos[str(item["image"])]; file != "" {
						fields["icon"] = logoFolder + file
					}
				}
				u.save(table, id, fields)
			}
		}
	}
}

func nullableDate(v any) any {
	if v == nil || v == "" {
		return nil
	}
	if !validDate(str(v)) {
		fail(invalid("Invalid date in account data."))
	}
	return v
}
func (plan *importPlan) subscription(p *page, u *unit, src, counts row) {
	old := asID(src["id"])
	ext := obj(src["remastered"])
	cycle, freq := strictInt(src["cycle"], 1, 5), strictInt(src["frequency"], 1, 366)
	if cycle == 5 {
		freq = 1
	}
	rawURL := strings.TrimSpace(importText(src["url"], 4096))
	if rawURL != "" && !webURL(rawURL) && strings.Contains(rawURL, ".") && !strings.Contains(rawURL, ":") && webURL("https://"+rawURL) {
		rawURL = "https://" + rawURL
	}
	fields := row{
		"name": importText(src["name"], 1024), "price": decimal(src["price"]), "currency_id": plan.ref("currencies", src["currency_id"]),
		"frequency": freq, "cycle": cycle, "start_date": nullableDate(src["start_date"]), "next_payment": nullableDate(src["next_payment"]), "anchor_date": nullableDate(src["anchor_date"]),
		"cancellation_date": nullableDate(src["cancellation_date"]), "payment_method_id": plan.optional("payment_methods", src["payment_method_id"]), "subscription_page_id": plan.optional("folders", src["folder_id"]),
		"auto_renew": cycle != 5 && truth(src["auto_renew"]), "inactive": truth(src["inactive"]), "notify": truth(src["notify"]), "notify_days_before": strictInt(coalesce(src["notify_days_before"], -1), -1, 366),
		"notes": importText(src["notes"], 256<<10), "url": rawURL, "category_ids": plan.refList("categories", src["category_ids"]), "payer_ids": plan.refList("household", src["payer_ids"]), "exclude_from_stats": truth(ext["exclude_from_stats"]),
	}
	id := u.copySub(fields)
	plan.ids["subscriptions"][old] = id
	media := row{"logo": plan.logos[str(src["logo"])]}
	if name := plan.logos[str(src["logo_variant"])]; name != "" {
		media["logo_variant"] = name
	}
	if theme := importText(src["logo_text_color"], 16); theme != "" {
		if !slices.Contains([]string{"black", "white", "dark", "light"}, theme) && !hexColor.MatchString(theme) {
			fail(invalid("Invalid logo theme."))
		}
		media["logo_text_color"] = theme
	}
	if ext["sort_order"] != nil {
		media["sort_order"] = strictInt(ext["sort_order"], -1<<31, 1<<31-1)
	}
	if v := importText(ext["detail_image"], 2048); v != "" {
		if !webURL(v) {
			fail(invalid("Invalid external image."))
		}
		media["detail_image"] = v
	}
	if values := ext["detail_image_urls"]; values != nil {
		raw := strings.Join(splitField(values), "\n")
		media["detail_image_urls"] = compact(detailURLs(raw, integer(p.mediaPolicy()["external"])))
	}
	if ext["manual_cycle_used_value_main"] != nil {
		value := decimal(ext["manual_cycle_used_value_main"])
		if value < 0 || value > 1e12 {
			fail(invalid("Invalid usage."))
		}
		media["manual_cycle_used_value_main"] = value
		media["manual_cycle_used_value_cycle_start"] = str(nullableDate(ext["manual_cycle_used_value_cycle_start"]))
	}
	u.save("subscriptions", id, media)
	for _, file := range plan.files[old] {
		file["subscription_id"] = id
		u.save("subscription_uploaded_images", 0, file)
		counts["attachments"] = integer(counts["attachments"]) + 1
	}
	rules := importRows(ext["price_rules"], 100)
	for _, r := range rules {
		r["currency_id"] = plan.ref("currencies", r["currency_id"])
		r["note"] = importText(r["note"], 4096)
	}
	sub := u.owned("subscriptions", id)
	if len(rules) > 0 {
		u.setRules(sub, array(rules))
	}
	counts["price_rules"] = integer(counts["price_rules"]) + len(rules)
	payments := importRows(ext["payments"], 50000)
	seen := map[string]bool{}
	for _, payment := range payments {
		due := str(payment["due_date"])
		if seen[due] {
			fail(invalid("Repeated payment date."))
		}
		seen[due] = true
		plan.payment(u, id, payment)
	}
	if paid := nullableDate(src["paid_at"]); paid != nil && len(payments) == 0 {
		due := str(src["next_payment"])
		price := u.price(sub, due)
		if positiveRate(price["amount_original"]) {
			u.savePayment(id, 0, merge(price, row{"due_date": due, "paid_at": paid, "payment_method_id": sub["payment_method_id"]}), false)
			counts["payments"] = integer(counts["payments"]) + 1
		}
	}
	counts["payments"] = integer(counts["payments"]) + len(payments)
	switch filled(ext["lifecycle_status"], "active") {
	case "active":
	case "trashed":
		trash, scheduled := importTimestamp(ext["trashed_at"]), importTimestamp(ext["scheduled_delete_at"])
		if trash == "" || scheduled == "" || trash > scheduled {
			fail(invalid("Invalid recycle bin dates."))
		}
		u.save("subscriptions", id, row{"lifecycle_status": "trashed", "trashed_at": trash, "scheduled_delete_at": scheduled})
	default:
		fail(invalid("Invalid lifecycle state."))
	}
}

// Imported payment snapshots are historical facts, not recalculations using
// today's provider. Validate every foreign key and scalar before insertion.
func (plan *importPlan) payment(u *unit, id int, v row) {
	if !validDate(str(v["due_date"])) || !validDate(str(v["paid_at"])) || v["status"] != "paid" {
		fail(invalid("Invalid payment record."))
	}
	data := row{"subscription_id": id, "paid_at": v["paid_at"], "due_date": v["due_date"], "currency_id": plan.ref("currencies", v["currency_id"]),
		"payment_method_id": integer(plan.optional("payment_methods", v["payment_method_id"])), "note": importText(v["note"], 65536), "status": "paid"}
	for _, k := range []string{"currency_code_snapshot", "main_currency_code_snapshot"} {
		if !currencyCode.MatchString(importText(v[k], 16)) {
			fail(invalid("Invalid payment currency."))
		}
		data[k] = v[k]
	}
	for _, k := range []string{"amount_original", "amount_main_snapshot", "fx_rate_to_main_snapshot"} {
		n := decimal(v[k])
		if !positiveRate(n) {
			fail(invalid("Invalid payment snapshot."))
		}
		data[k] = n
	}
	if stamp := importTimestamp(v["created_at"]); stamp != "" {
		data["created_at"] = stamp
	}
	u.save("subscription_payment_records", 0, data)
}
