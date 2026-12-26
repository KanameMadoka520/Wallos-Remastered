package main

import "strings"

func (p *page) manageDictionary(kind string) {
	p.privateGuard()
	a := p.rowIn
	action := str(a["action"])
	idKey := map[string]string{"currencies": "currencyId", "household": "memberId", "categories": "categoryId"}[kind]
	result := row{"message": p.t("success")}
	p.write(func(u *unit) {
		switch action {
		case "add":
			fields := row{"name": stored(map[string]string{"currencies": "Currency", "household": "Member", "categories": "Category"}[kind])}
			if kind == "categories" {
				fields["order"] = integer(u.val(`SELECT max("order") FROM categories WHERE user_id=?`, u.uid)) + 1
			}
			if kind == "currencies" {
				fields = merge(fields, row{"code": "COI", "symbol": "$", "rate": "1"})
			}
			id := u.save(kind, 0, fields)
			result[idKey] = id
			result["id"] = id
			if kind == "household" {
				result["householdId"] = id
			}
		case "edit":
			id := asID(a[idKey])
			old := u.reference(kind, id)
			if len(trimmed(a["name"])) > 512 {
				fail(invalid("Invalid name."))
			}
			values := pick(a, "name")
			if kind == "household" && a["email"] != nil {
				values["email"] = trimmed(a["email"])
			}
			if kind == "currencies" {
				values["rate"] = old["rate"]
				values["code"] = a["code"]
				values["symbol"] = a["symbol"]
				if truth(u.refUsage(kind, id)["in_use"]) && !strings.EqualFold(str(a["code"]), str(old["code"])) {
					fail(invalid("Cannot change a currency code in use."))
				}
			}
			u.saveReference(kind, id, values)
			result["id"] = id
		case "delete":
			id := asID(a[idKey])
			u.deleteReference(kind, id)
		case "sort":
			if kind != "categories" {
				fail(invalid("Only categories can be sorted here."))
			}
			u.reorder(kind, asIDs(a["categoryIds"]))
		default:
			fail(invalid("Invalid dictionary action."))
		}
	})
	p.success(result)
}
func (p *page) paymentMethods() {
	action := strings.TrimPrefix(p.path, "endpoints/payments/")
	a := p.rowIn
	if action == "get" {
		v := p.baseView()
		p.read(func(u *unit) {
			refs := p.referenceView(u)
			u.usedReferences(refs)
			for _, r := range refs["paymentMethods"].([]row) {
				r["icon"] = logoURL(r["icon"])
			}
			v["paymentMethods"] = refs["paymentMethods"]
		})
		p.html("payment-methods", v)
		return
	}
	p.privateGuard()
	result := row{"message": p.t("success")}
	m := &mediaChanges{}
	defer m.close()
	icon := ""
	if action == "add" {
		files := p.fileList("paymenticon")
		var data []byte
		if raw := trimmed(a["icon-url"]); raw != "" {
			data = p.logoBytes(raw)
		} else if len(files) == 1 {
			data = readUpload(files[0], 8<<20)
		}
		if len(data) == 0 || trimmed(a["paymentname"]) == "" {
			fail(invalid("Payment name and icon are required."))
		}
		m.root = p.uploadRoot()
		p.processImage(func() { img, _ := readPicture(data, true); icon = logoFolder + m.storePNG("", shrink(img, 192)) })
	}
	p.write(func(u *unit) {
		const kind = "payment_methods"
		switch action {
		case "add":
			id := u.saveReference(kind, 0, row{"name": trimmed(a["paymentname"]), "enabled": 1})
			u.save(kind, id, row{"icon": icon, "order": integer(u.val(`SELECT max("order") FROM payment_methods WHERE user_id=?`, u.uid)) + 1})
			result["id"] = id
			result["paymentId"] = id
		case "toggle":
			id := asID(a["paymentId"])
			enabled := truth(a["enabled"])
			if !enabled && truth(u.refUsage(kind, id)["in_use"]) {
				fail(invalid(p.t("cant_delete_payment_method_in_use")))
			}
			u.save(kind, id, row{"enabled": integer(enabled)})
		case "delete":
			u.deleteReference(kind, asID(a["id"]))
		case "sort":
			u.reorder(kind, asIDs(a["paymentMethodIds"]))
		case "rename":
			u.saveReference(kind, asID(a["paymentId"]), pick(a, "name"))
		default:
			fail(missing("Payment action"))
		}
	})
	m.commit(p)
	p.success(result)
}
