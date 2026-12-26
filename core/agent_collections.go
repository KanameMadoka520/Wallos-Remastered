package main

import "slices"

// Every collection operation uses the same transaction, preview savepoint,
// idempotency key and session recheck as a single-record call. Verify all old
// versions before touching any row, even across a sequence of payment dates.
func (u *unit) collectionTool(key *keyInfo, name string, a row) row {
	if name == "references_reorder" {
		return u.orderReferences(key.id, a)
	}
	if name == "subscriptions_get_many" {
		ids := ints(a["ids"])
		data := u.stateBatch(ids)
		out := []row{}
		seen := map[int]bool{}
		for _, id := range ids {
			if seen[id] {
				fail(invalid("Duplicate subscription id."))
			}
			if data[id] == nil {
				fail(missing("Subscription"))
			}
			seen[id] = true
			out = append(out, presentSubscription(data[id]))
		}
		return row{"subscriptions": out, "count": len(out)}
	}
	items := array(a["items"])
	ids := []int{}
	payments := name == "payments_bulk_create"
	if name != "subscriptions_bulk_create" {
		for _, v := range items {
			item := obj(v)
			id := integer(coalesce(item["subscription_id"], item["id"]))
			if !slices.Contains(ids, id) {
				ids = append(ids, id)
			} else if !payments {
				fail(invalid("Duplicate subscription id."))
			}
		}
		states := u.stateBatch(ids)
		for _, v := range items {
			item := obj(v)
			id := integer(coalesce(item["subscription_id"], item["id"]))
			activeSubscription(states[id])
			checkVersion(states[id], item["expected_version"])
		}
		if payments {
			return u.createPayments(key.id, a, ids)
		}
		for _, v := range items {
			item := obj(v)
			u.saveSub(activeSubscription(states[integer(item["id"])]), obj(item["changes"]))
		}
	} else {
		for _, v := range items {
			ids = append(ids, u.saveSub(nil, obj(v)))
		}
	}
	after := u.stateBatch(ids)
	out := []row{}
	for n, id := range ids {
		item := obj(items[n])
		detail := item
		if name == "subscriptions_bulk_create" {
			detail = row{"data": item}
		}
		saved := presentSubscription(after[id])
		u.audit(key.id, "wallos_"+name, merge(detail, pick(a, "request_id")), "committed", row{"subscription": saved})
		out = append(out, pick(saved, "id", "version", "name", "next_payment", "inactive", "price", "currency_id"))
	}
	return row{"subscriptions": out, "count": len(out), "atomic": true}
}

func (u *unit) createPayments(keyID int, a row, ids []int) row {
	out := []row{}
	for _, v := range array(a["items"]) {
		item := obj(v)
		sid := integer(item["subscription_id"])
		pid := u.savePayment(sid, 0, obj(item["data"]), false)
		saved := versioned(u.payment(sid, pid))
		u.audit(keyID, "wallos_payments_bulk_create", merge(item, pick(a, "request_id")), "committed", row{"payment": saved})
		out = append(out, pick(saved, "id", "subscription_id", "version", "due_date", "amount_original", "currency_id"))
	}
	return u.paymentBatchResult(ids, out)
}
func (u *unit) paymentBatchResult(ids []int, out []row) row {
	after := u.stateBatch(ids)
	versions := []row{}
	for _, id := range ids {
		versions = append(versions, row{"id": id, "version": version(after[id])})
	}
	return row{"payments": out, "subscriptions": versions, "count": len(out), "atomic": true}
}

func (u *unit) orderReferences(keyID int, a row) row {
	kind := str(a["kind"])
	if !slices.Contains([]string{"categories", "payment_methods", "subscription_pages"}, kind) {
		fail(invalid("Unknown ordered dictionary."))
	}
	targets := array(a["targets"])
	owned := func() map[int]row {
		out := map[int]row{}
		for _, r := range u.rows("SELECT * FROM "+ident(kind)+" WHERE user_id=?", u.uid) {
			out[integer(r["id"])] = r
		}
		return out
	}
	before := owned()
	if len(before) != len(targets) {
		fail(conflict())
	}
	ids := []int{}
	for _, v := range targets {
		t := obj(v)
		id := integer(t["id"])
		if before[id] == nil {
			fail(missing("Reference"))
		}
		checkVersion(before[id], t["expected_version"])
		ids = append(ids, id)
	}
	u.reorder(kind, ids)
	after := owned()
	refs := []row{}
	for i, id := range ids {
		saved := presentReference(kind, after[id])
		u.audit(keyID, "wallos_references_reorder", merge(obj(targets[i]), pick(a, "request_id"), row{"changes": row{"order": i + 1}}), "committed", row{"reference": saved})
		refs = append(refs, pick(saved, "id", "version", "order", "sort_order"))
	}
	return row{"references": refs, "kind": kind, "atomic": true, "count": len(refs)}
}

// Versions here identify individual payment records. Validate the entire
// selection first, then write once in the existing transaction. A late failure
// (including a duplicate due date) rolls back all records and their audit rows.
func (u *unit) changePayments(keyID int, name string, a row) row {
	items := array(a["items"])
	seen := map[int]bool{}
	ids := []int{}
	remove := name == "payments_bulk_delete"
	for _, v := range items {
		item := obj(v)
		sid, id := integer(item["subscription_id"]), integer(item["id"])
		if seen[id] {
			fail(invalid("Duplicate payment id."))
		}
		seen[id] = true
		if !slices.Contains(ids, sid) {
			if u.owned("subscriptions", sid)["lifecycle_status"] != "active" {
				fail(fault(409, "in_recycle_bin", "Restore the subscription before editing."))
			}
			ids = append(ids, sid)
		}
		checkVersion(u.payment(sid, id), item["expected_version"])
		if remove {
			confirm(id, item["confirm_id"])
		}
	}
	out := []row{}
	for _, v := range items {
		item := obj(v)
		sid, id := integer(item["subscription_id"]), integer(item["id"])
		var result row
		if remove {
			u.deletePayment(sid, id)
			result = row{"id": id, "subscription_id": sid, "deleted": true}
		} else {
			u.savePayment(sid, id, obj(item["data"]), false)
			result = pick(versioned(u.payment(sid, id)), "id", "subscription_id", "version", "due_date", "amount_original", "currency_id")
		}
		u.audit(keyID, "wallos_"+name, merge(item, pick(a, "request_id")), "committed", row{"payment": result})
		out = append(out, result)
	}
	return u.paymentBatchResult(ids, out)
}
