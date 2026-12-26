package main

import (
	"encoding/base64"
	"encoding/json"
	"net/http"
	"os"
	"path"
	"strings"
)

const dataFormat = "wallos-user-data"
const accountDocumentLimit = 112 << 20

var accountTransfers = make(chan struct{}, 1)

func transferSlot() func() {
	select {
	case accountTransfers <- struct{}{}:
		return func() { <-accountTransfers }
	default:
		fail(fault(429, "busy", "Another data transfer is in progress."))
	}
	return nil
}

// The common document is Wallos v1. The nested Remastered extensions retain
// fields with no upstream equivalent and deliberately exclude credentials,
// session state, private server paths and provider settings.
func (p *page) exportData() {
	p.exportGuard()
	if enabled("DEMO_MODE", false) {
		fail(fault(403, "demo", "Data export disabled in demo mode."))
	}
	defer transferSlot()()
	embed := str(p.rowIn["images"]) != "0" && p.rowIn["images"] != false
	var doc row
	p.read(func(u *unit) { doc = p.accountDocument(u, embed) })
	if !p.api && truth(p.rowIn["download"]) {
		p.w.Header().Set("Content-Type", "application/json")
		p.w.Header().Set("Content-Disposition", `attachment; filename="wallos-`+iso(p.now)+`.json"`)
		_ = json.NewEncoder(p.w).Encode(doc)
		return
	}
	p.success(row{"title": "data", "data": doc})
}
func optionalDate(v any) any {
	if s := str(v); validDate(s) {
		return s
	}
	return nil
}
func (p *page) accountDocument(u *unit, embed bool) row {
	b := u.budget()
	doc := row{"format": dataFormat, "version": 1, "main_currency": b["main_currency"],
		"budget":     row{"monthly": number(b["budget"]), "yearly": number(b["yearly_budget"]), "period": number(b["period_budget"]), "period_type": b["budget_period_type"], "period_anchor_date": b["budget_period_anchor_date"], "period_second_day": b["budget_period_second_day"], "use_custom_period": truth(b["use_custom_period"])},
		"remastered": row{"version": 1, "embedded": embed}}
	refs := p.referenceView(u)
	images := row{}
	doc["images"] = images
	root := p.uploadRoot()
	defer root.Close()
	remaining := int64(72 << 20)
	addFile := func(key, rel string, limit int64) {
		if !embed || images[key] != nil {
			return
		}
		f, e := root.Open(rel)
		if e != nil {
			fail(fault(409, "file_missing", "An account image is missing. Check the media volume before exporting."))
		}
		defer f.Close()
		info, e := f.Stat()
		fail(e)
		if !info.Mode().IsRegular() || info.Size() <= 0 || info.Size() > min(remaining, limit) {
			fail(fault(413, "export_size", "Use a full backup for this account."))
		}
		data, e := readLimit(f, info.Size())
		fail(e)
		remaining -= int64(len(data))
		images[key] = base64.StdEncoding.EncodeToString(data)
	}
	logo := func(v any) any {
		name := strings.TrimPrefix(trimmed(v), logoFolder)
		if name == "" {
			return nil
		}
		if path.Base(name) != name || !logoPath.MatchString(logoFolder+name) {
			return nil
		}
		addFile(name, name, 8<<20)
		return name
	}
	for _, ref := range []struct {
		key, table string
		fields     []string
	}{
		{"currencies", "currencies", []string{"id", "name", "symbol", "code", "rate"}},
		{"categories", "categories", []string{"id", "name"}},
		{"members", "household", []string{"id", "name", "email"}},
		{"pages", "folders", []string{"id", "name", "color"}},
		{"paymentMethods", "payment_methods", []string{"id", "name", "enabled"}},
	} {
		records := []row{}
		for _, item := range refs[ref.key].([]row) {
			record := pick(item, ref.fields...)
			switch ref.key {
			case "members":
				record["email"] = decoded(item["email"])
			case "currencies":
				record["rate"] = number(item["rate"])
			case "paymentMethods":
				record["enabled"] = truth(item["enabled"])
				if icon := str(item["icon"]); strings.HasPrefix(icon, "images/uploads/icons/") {
					record["icon"] = icon
				} else {
					record["image"] = logo(icon)
				}
			}
			records = append(records, record)
		}
		doc[ref.table] = records
	}
	history := []row{}
	for _, cost := range u.rows("SELECT date,cost,currency FROM total_yearly_cost WHERE user_id=? ORDER BY date,id", u.uid) {
		history = append(history, row{"date": str(cost["date"]), "cost": number(cost["cost"]), "currency_id": integer(cost["currency"])})
	}
	doc["cost_history"] = history
	attachments := map[int][]row{}
	for _, file := range u.rows("SELECT * FROM subscription_uploaded_images WHERE user_id=? ORDER BY subscription_id,sort_order,id", u.uid) {
		id := integer(file["subscription_id"])
		key := "attachment-" + str(file["id"])
		if !validMedia(str(file["path"])) {
			fail(invalid("Invalid attachment reference."))
		}
		addFile(key, strings.TrimPrefix(str(file["path"]), logoFolder), 50<<20)
		attachments[id] = append(attachments[id], merge(pick(file, "original_name", "upload_sequence", "sort_order", "compressed", "created_at"), row{"image": key}))
	}
	records := []row{}
	states := u.states(u.rows("SELECT * FROM subscriptions WHERE user_id=? ORDER BY id", u.uid))
	for _, state := range states {
		sub := obj(state["subscription"])
		id := integer(sub["id"])
		item := pick(sub, "id", "currency_id", "next_payment", "cycle", "notify_days_before", "payment_method_id", "category_ids", "payer_ids", "logo_text_color")
		item["frequency"] = max(1, integer(sub["frequency"]))
		item["price"] = number(sub["price"])
		for _, k := range []string{"name", "notes", "url"} {
			item[k] = decoded(sub[k])
		}
		for _, k := range []string{"start_date", "anchor_date", "cancellation_date"} {
			item[k] = optionalDate(sub[k])
		}
		for _, k := range []string{"auto_renew", "notify", "inactive"} {
			item[k] = truth(sub[k])
		}
		for _, k := range []string{"logo", "logo_variant"} {
			item[k] = logo(sub[k])
		}
		item["folder_id"] = idValue(sub["subscription_page_id"])
		item["replacement_subscription_id"] = idValue(sub["replacement_subscription_id"])
		item["paid_at"] = nil
		ext := pick(sub, "exclude_from_stats", "sort_order", "detail_image_urls", "detail_image", "manual_cycle_used_value_main", "manual_cycle_used_value_cycle_start", "lifecycle_status", "trashed_at", "scheduled_delete_at")
		for _, key := range []string{"price_rules", "payments"} {
			values := []row{}
			for _, v := range state[key].([]row) {
				if key == "payments" && v["due_date"] == sub["next_payment"] && v["status"] == "paid" {
					item["paid_at"] = v["paid_at"]
				}
				values = append(values, omit(v, "id", "user_id", "subscription_id"))
			}
			ext[key] = values
		}
		ext["attachments"] = coalesceFiles(attachments[id])
		item["remastered"] = ext
		records = append(records, item)
	}
	doc["subscriptions"] = records
	if len(records) > 5000 {
		fail(fault(413, "export_size", "Use a full backup for this account."))
	}
	return doc
}
func coalesceFiles(files []row) []row {
	if files == nil {
		return []row{}
	}
	return files
}

func (p *page) readTransfer() row {
	files := p.fileList("file")
	var raw []byte
	if len(files) == 1 {
		raw = readUpload(files[0], accountDocumentLimit)
	} else if len(files) == 0 && p.api {
		if doc := obj(p.rowIn["data"]); doc != nil {
			return doc
		}
		raw = []byte(str(p.rowIn["data"]))
	}
	if len(raw) == 0 || len(raw) > accountDocumentLimit {
		fail(invalid("Select a Wallos JSON file up to 112 MiB."))
	}
	value, e := readJSON(raw)
	if e != nil || obj(value) == nil {
		fail(invalid("Invalid data document."))
	}
	return obj(value)
}
func (p *page) importData() {
	p.exportGuard()
	if enabled("DEMO_MODE", false) {
		fail(fault(http.StatusForbidden, "demo", "Data import disabled in demo mode."))
	}
	if !p.api {
		p.confirmAccount(str(p.rowIn["current_password"]))
	}
	defer transferSlot()()
	doc := p.readTransfer()
	summary := p.replaceData(doc)
	summary["message"] = strings.ReplaceAll(p.t("import_data_success", "Import complete."), "{added}", str(obj(summary["added"])["subscriptions"]))
	summary["title"] = "Data imported"
	p.success(summary)
}

// Old logo names must never unlink files used by another subscription,
// payment method or avatar. Call only after the replacement has committed.
func (p *page) removeUnlinkedLogos(root *os.Root, names map[string]bool) {
	for name := range names {
		if path.Base(name) != name || !logoPath.MatchString(logoFolder+name) {
			continue
		}
		var n int
		if e := p.app.db.read.QueryRowContext(p.ctx, `SELECT EXISTS(
 SELECT 1 FROM subscriptions WHERE logo IN (?1,?2) OR logo_variant IN (?1,?2)
 UNION ALL SELECT 1 FROM payment_methods WHERE icon IN (?1,?2)
 UNION ALL SELECT 1 FROM uploaded_avatars WHERE path IN (?1,?2)
 UNION ALL SELECT 1 FROM user WHERE avatar IN (?1,?2))`, name, logoFolder+name).Scan(&n); e == nil && n == 0 {
			_ = root.Remove(name)
		}
	}
}
