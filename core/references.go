package main

import (
	"net/mail"
	"regexp"
	"slices"
	"strings"
	"unicode/utf8"
)

var refFields = map[string][]string{
	"categories": {"name"}, "household": {"name", "email"}, "currencies": {"name", "symbol", "code", "rate"},
	"payment_methods": {"name", "enabled"}, "subscription_pages": {"name", "color"},
}
var refColumn = map[string]string{
	"categories": "category_id", "household": "payer_user_id", "currencies": "currency_id", "payment_methods": "payment_method_id", "subscription_pages": "subscription_page_id",
}
var hexColor = regexp.MustCompile("^#[a-fA-F0-9]{6}$")
var currencyCode = regexp.MustCompile("^[A-Z0-9]{2,12}$")

func validEmail(s string) bool {
	a, e := mail.ParseAddress(s)
	return e == nil && a.Address == s && len(s) <= 254 && !strings.ContainsAny(s, "\r\n")
}
func (u *unit) reference(kind string, id int) row {
	if _, ok := refFields[kind]; !ok {
		fail(fault(400, "read_only_dictionary", "Cycles and frequencies are read-only."))
	}
	return u.owned(kind, id)
}
func (u *unit) budget() row {
	return u.must("Account", "SELECT main_currency,budget,yearly_budget,period_budget,budget_period_type,budget_period_anchor_date,budget_period_second_day,use_custom_period FROM user WHERE id=?", u.uid)
}
func (u *unit) nextOrder(kind string) int {
	return integer(u.val("SELECT coalesce(max(sort_order),0)+1 FROM "+ident(kind)+" WHERE user_id=?", u.uid))
}
func (u *unit) saveReference(kind string, id int, data row) int {
	return u.writeReference(kind, id, data, false)
}
func (u *unit) writeReference(kind string, id int, data row, importing bool) int {
	fields := pick(data, refFields[kind]...)
	if len(fields) != len(data) || trimmed(fields["name"]) == "" || strings.ContainsRune(str(fields["name"]), 0) {
		fail(invalid("Unsupported or empty reference fields."))
	}
	var old row
	if id > 0 {
		old = u.reference(kind, id)
	}
	switch kind {
	case "subscription_pages":
		name := strings.Join(strings.Fields(str(fields["name"])), " ")
		if utf8.RuneCountInString(name) > 40 {
			fail(invalid("Page name must fit 40 characters."))
		}
		if u.val("SELECT 1 FROM subscription_pages WHERE user_id=? AND id<>? AND name=? COLLATE NOCASE LIMIT 1", u.uid, id, name) != nil {
			fail(fault(409, "duplicate_page", "This page already exists."))
		}
		fields["name"] = name
		if c, ok := fields["color"]; ok {
			if str(c) != "" && !hexColor.MatchString(str(c)) {
				fail(invalid("Invalid color."))
			}
			fields["color"] = strings.ToLower(str(c))
		}
		if id == 0 {
			fields["sort_order"] = u.nextOrder(kind)
		} else {
			fields["updated_at"] = u.now.UTC().Format("2006-01-02 15:04:05")
		}
	case "household":
		if s := str(fields["email"]); s != "" && !validEmail(s) {
			fail(invalid("Invalid household email."))
		}
	case "payment_methods":
		if id == 0 {
			fields["icon"] = "images/uploads/icons/banktransfer.png"
		}
	case "currencies":
		code := strings.ToUpper(trimmed(fields["code"]))
		if !currencyCode.MatchString(code) || trimmed(fields["symbol"]) == "" || !positiveRate(fields["rate"]) {
			fail(invalid("Currency requires code, symbol and positive rate."))
		}
		if !importing && u.val("SELECT 1 FROM currencies WHERE user_id=? AND id<>? AND code=? COLLATE NOCASE LIMIT 1", u.uid, id, code) != nil && u.val("SELECT 1 FROM currencies WHERE user_id=? AND id=? AND code=? COLLATE NOCASE", u.uid, id, code) == nil {
			fail(fault(409, "duplicate_currency", "Currency code already exists."))
		}
		if id > 0 && !importing && !strings.EqualFold(str(old["code"]), code) && truth(u.refUsage(kind, id)["in_use"]) {
			fail(fault(409, "reference_in_use", "Cannot change the code of a currency in use."))
		}
		if id > 0 && integer(u.budget()["main_currency"]) == id && number(fields["rate"]) != 1 {
			fail(invalid("Main currency rate must be 1."))
		}
		fields["code"] = code
		fields["rate"] = str(fields["rate"])
		fields["symbol"] = stored(fields["symbol"])
	case "categories":
	default:
		fail(invalid("Invalid dictionary."))
	}
	if kind != "subscription_pages" {
		fields["name"] = stored(fields["name"])
	}
	return u.save(kind, id, fields)
}
func positiveRate(v any) bool { n := number(v); return n > 0 && n <= 1e15 }
func (u *unit) refUsage(kind string, id int) row {
	u.reference(kind, id)
	cond := "s." + ident(refColumn[kind]) + "=?2"
	switch kind {
	case "categories":
		cond += " OR EXISTS (SELECT 1 FROM subscription_categories sc WHERE sc.subscription_id=s.id AND sc.category_id=?2)"
	case "household":
		cond += " OR EXISTS (SELECT 1 FROM subscription_payers sp WHERE sp.subscription_id=s.id AND sp.payer_id=?2)"
	}
	rows := u.rows("SELECT id FROM subscriptions s WHERE user_id=?1 AND ("+cond+") ORDER BY id", u.uid, id)
	ids := []int{}
	for _, r := range rows {
		ids = append(ids, integer(r["id"]))
	}
	payments, rules, main := 0, 0, false
	if kind == "payment_methods" || kind == "currencies" {
		payments = integer(u.val("SELECT count(*) FROM subscription_payment_records WHERE user_id=? AND "+ident(refColumn[kind])+"=?", u.uid, id))
	}
	if kind == "currencies" {
		rules = integer(u.val("SELECT count(*) FROM subscription_price_rules WHERE user_id=? AND currency_id=?", u.uid, id))
		main = integer(u.budget()["main_currency"]) == id
	}
	return row{"subscription_ids": ids, "payments": payments, "rules": rules, "main_currency": main, "in_use": main || len(ids) > 0 || payments+rules > 0}
}

// The first category may have been renamed for a real project in a
// Remastered installation. Only treat a known placeholder as exclusive.
func uncategorizedCategory(entries []row) int {
	var first row
	for _, r := range entries {
		if first == nil || integer(r["id"]) < integer(first["id"]) {
			first = r
		}
	}
	if first == nil {
		return 0
	}
	name := strings.TrimSpace(decoded(first["name"]))
	if name == "" {
		return 0
	}
	for _, lang := range languages {
		if strings.EqualFold(name, lang["no_category"]) {
			return integer(first["id"])
		}
	}
	for _, lang := range defaults {
		for _, category := range lang["categories"] {
			if category["key"] == "no_category" && strings.EqualFold(name, str(category["name"])) {
				return integer(first["id"])
			}
		}
	}
	return 0
}

func (u *unit) deleteReference(kind string, id int) {
	usage := u.refUsage(kind, id)
	if usage["in_use"] == true {
		fail(fault(409, "reference_in_use", "Reference is in use. Reassign dependent records first."))
	}
	// Protect the default payer and category per account across web, app and MCP.
	if (kind == "household" || kind == "categories") && id == integer(u.val("SELECT min(id) FROM "+ident(kind)+" WHERE user_id=?", u.uid)) {
		fail(fault(409, "reference_in_use", "The default reference must be retained."))
	}
	u.exec("DELETE FROM "+ident(kind)+" WHERE id=? AND user_id=?", id, u.uid)
}
func presentReference(kind string, r row) row {
	p := versioned(r)
	if kind != "subscription_pages" {
		for _, k := range []string{"name", "symbol"} {
			if p[k] != nil {
				p[k] = decoded(p[k])
			}
		}
	}
	return p
}
func pageResult(label string, rows []row, limit int) row {
	var next any
	if len(rows) > limit {
		next = rows[limit-1]["id"]
		rows = rows[:limit]
	}
	return row{label: rows, "next_after_id": next}
}
func (u *unit) referenceTool(name string, a row) row {
	kind := str(a["kind"])
	id := integer(a["id"])
	if name == "references_list" {
		q := "SELECT * FROM " + ident(kind) + " WHERE id>?"
		args := []any{integer(a["after_id"])}
		if !slices.Contains([]string{"cycles", "frequencies"}, kind) {
			if refFields[kind] == nil {
				fail(invalid("Invalid kind."))
			}
			q += " AND user_id=?"
			args = append(args, u.uid)
		}
		limit := integer(coalesce(a["limit"], 50))
		rows := u.rows(q+" ORDER BY id LIMIT ?", append(args, limit+1)...)
		for i, r := range rows {
			rows[i] = presentReference(kind, r)
		}
		return pageResult("references", rows, limit)
	}
	if name == "references_usage" {
		return u.refUsage(kind, id)
	}
	if id > 0 {
		checkVersion(u.reference(kind, id), a["expected_version"])
	}
	if name == "references_delete" {
		confirm(id, a["confirm_id"])
		u.deleteReference(kind, id)
		return row{"deleted_id": id}
	}
	if name != "references_save" {
		fail(invalid("Unknown tool."))
	}
	if refFields[kind] == nil {
		fail(fault(400, "read_only_dictionary", "Cycles and frequencies are read-only."))
	}
	id = u.saveReference(kind, id, obj(a["data"]))
	return row{"reference": presentReference(kind, u.reference(kind, id))}
}
