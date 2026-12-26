package main

import (
	"strings"
)

func (p *page) mobileDictionary(label string, write bool) {
	a := p.rowIn
	kind := label
	if label == "folders" {
		kind = "subscription_pages"
	}
	if !write {
		result := row{"title": label}
		p.read(func(u *unit) {
			if label == "folders" {
				result[label] = u.rows(`SELECT p.id,p.name,p.color,p.sort_order AS "order",count(s.id) AS count FROM subscription_pages p LEFT JOIN subscriptions s
     ON s.subscription_page_id=p.id AND s.user_id=p.user_id AND s.lifecycle_status='active'
     WHERE p.user_id=? GROUP BY p.id ORDER BY p.sort_order,p.id`, u.uid)
				return
			}
			refs := p.referenceView(u)
			u.usedReferences(refs)
			key := kind
			if kind == "payment_methods" {
				key = "paymentMethods"
			}
			if kind == "household" {
				key = "members"
			}
			items := refs[key].([]row)
			for _, r := range items {
				r["in_use"] = truth(r["used"])
				delete(r, "used")
				delete(r, "user_id")
			}
			result[label] = items
			if label == "currencies" {
				result["main_currency"] = p.user["main_currency"]
			}
		})
		p.success(result)
		return
	}
	p.privateGuard()
	action := str(a["action"])
	idKey := map[string]string{"folders": "folderId", "currencies": "currencyId", "payment_methods": "paymentId", "categories": "categoryId", "household": "memberId"}[label]
	id := 0
	if action == "delete" || action == "edit" {
		id = asID(coalesce(a[idKey], a["id"]))
	}
	changes := pick(a, refFields[kind]...)
	if len(trimmed(changes["name"])) > 512 {
		fail(invalid("Name is too long."))
	}
	media := &mediaChanges{}
	defer media.close()
	logo := ""
	if kind == "payment_methods" && (action == "add" || action == "edit") {
		var data []byte
		if raw := trimmed(coalesce(a["icon_url"], a["icon-url"])); raw != "" {
			data = p.logoBytes(raw)
		} else if files := p.fileList("paymenticon"); len(files) == 1 {
			data = readUpload(files[0], 8<<20)
		}
		if len(data) > 0 {
			media.root = p.uploadRoot()
			p.processImage(func() { img, _ := readPicture(data, true); logo = logoFolder + media.storePNG("", shrink(img, 192)) })
		}
		if a["enabled"] != nil {
			changes["enabled"] = integer(truth(a["enabled"]))
		} else if id == 0 {
			changes["enabled"] = 1
		}
	}
	p.write(func(u *unit) {
		switch action {
		case "sort":
			if kind != "subscription_pages" && kind != "categories" && kind != "payment_methods" {
				fail(invalid("Cannot reorder these entries."))
			}
			u.reorder(kind, asIDs(a["ids"]))
		case "delete":
			u.reference(kind, id)
			if kind == "subscription_pages" {
				u.exec("UPDATE subscriptions SET subscription_page_id=NULL WHERE subscription_page_id=? AND user_id=?", id, u.uid)
			}
			u.deleteReference(kind, id)
		case "add", "edit":
			if id > 0 {
				old := u.reference(kind, id)
				if a["expected_version"] != nil {
					checkVersion(old, a["expected_version"])
				}
				changes = merge(pick(presentReference(kind, old), refFields[kind]...), changes)
				if kind == "currencies" && !strings.EqualFold(str(old["code"]), str(changes["code"])) && truth(u.refUsage(kind, id)["in_use"]) {
					fail(invalid("Cannot change a currency code in use."))
				}
			} else if kind == "currencies" && changes["rate"] == nil {
				changes["rate"] = "1"
			}
			id = u.saveReference(kind, id, changes)
			if action == "add" && (kind == "payment_methods" || kind == "categories") {
				u.save(kind, id, row{"order": integer(u.val(`SELECT max("order") FROM `+kind+" WHERE user_id=?", u.uid)) + 1})
			}
			if logo != "" {
				u.save(kind, id, row{"icon": logo})
			}
		default:
			fail(invalid("Invalid action."))
		}
	})
	media.commit(p)
	p.success(row{idKey: id, "id": id, "message": p.t("success")})
}
