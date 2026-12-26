//! Validate all targets before writing in the enclosing transaction. Payment
//! versions identify individual ledger entries, subscription versions include
//! all of their entries and rules.
use crate::*;
const PAYMENT_SUMMARY: &str = "id subscription_id version due_date amount_original currency_id";
fn target_id(t: &J) -> i64 {
    t["subscription_id"].or_num(t["id"].i())
}

impl Unit<'_> {
    pub fn collection_tool(&self, key: &Key, name: &str, a: &J) -> Result<J> {
        if name == "references_reorder" {
            return self.order_references(key.id, a);
        }
        if name == "subscriptions_get_many" {
            let ids = a["ids"].ids();
            let states = self.state_batch(&ids)?;
            let mut seen = HashSet::new();
            let mut out = vec![];
            for id in ids {
                if !seen.insert(id) {
                    return Err(invalid("Duplicate subscription id."));
                }
                out.push(present_sub(
                    states.get(&id).ok_or_else(|| missing("Subscription"))?,
                ))
            }
            return Ok(json!({"subscriptions": out, "count": out.len()}));
        }
        let items = a["items"].items();
        let mut ids = Vec::new();
        let create = name == "subscriptions_bulk_create";
        if create {
            for item in items {
                ids.push(self.save_sub(&J::Null, item)?)
            }
        } else {
            let payments = name == "payments_bulk_create";
            for item in items {
                let id = target_id(item);
                if !ids.contains(&id) {
                    ids.push(id)
                } else if !payments {
                    return Err(invalid("Duplicate subscription id."));
                }
            }
            let states = self.state_batch(&ids)?;
            for item in items {
                let state = states
                    .get(&target_id(item))
                    .ok_or_else(|| missing("Subscription"))?;
                active_sub(state)?;
                state.check(&item["expected_version"])?;
            }
            if payments {
                return self.create_payments(key.id, a, &ids);
            }
            for item in items {
                self.save_sub(active_sub(&states[&target_id(item)])?, &item["changes"])?;
            }
        }
        let after = self.state_batch(&ids)?;
        let mut out = vec![];
        for (item, id) in items.iter().zip(ids) {
            let detail = if create {
                json!({"data": item})
            } else {
                item.clone()
            };
            let saved = present_sub(after.get(&id).ok_or_else(|| missing("Subscription"))?);
            self.audit(
                key.id,
                &format!("wallos_{name}"),
                &detail.merge(a.pick("request_id")),
                "committed",
                &json!({"subscription": saved}),
            )?;
            out.push(saved.pick("id version name next_payment inactive price currency_id"))
        }
        Ok(json!({"subscriptions": out, "count": out.len(), "atomic": true}))
    }

    fn create_payments(&self, key: i64, a: &J, ids: &[i64]) -> Result<J> {
        let mut out = vec![];
        for item in a["items"].items() {
            let sid = item["subscription_id"].i();
            let pid = self.save_payment(sid, 0, &item["data"], false)?;
            let saved = self.payment(sid, pid)?.versioned();
            self.audit(
                key,
                "wallos_payments_bulk_create",
                &item.clone().merge(a.pick("request_id")),
                "committed",
                &json!({"payment": saved}),
            )?;
            out.push(saved.pick(PAYMENT_SUMMARY))
        }
        self.payment_batch_result(ids, out)
    }

    fn payment_batch_result(&self, ids: &[i64], out: Vec<J>) -> Result<J> {
        let after = self.state_batch(ids)?;
        let versions = ids
            .iter()
            .map(|id| json!({"id": id, "version": version(&after[id])}))
            .collect::<Vec<_>>();
        Ok(json!({"payments": out, "subscriptions": versions, "count": out.len(), "atomic": true}))
    }

    fn order_references(&self, key: i64, a: &J) -> Result<J> {
        let kind = a["kind"].s();
        if !matches!(
            kind,
            "categories" | "payment_methods" | "subscription_pages"
        ) {
            return Err(invalid("Unknown ordered dictionary."));
        }
        let targets = a["targets"].items();
        let owned = || -> Result<ById> {
            Ok(by_id(self.rows(
                &format!("SELECT * FROM {kind} WHERE user_id=?"),
                bind![self.uid],
            )?))
        };
        let before = owned()?;
        if before.len() != targets.len() {
            return Err(conflict());
        }
        let ids = record_ids(targets);
        for (item, id) in targets.iter().zip(&ids) {
            before
                .get(id)
                .ok_or_else(|| missing("Reference"))?
                .check(&item["expected_version"])?;
        }
        self.reorder(kind, &ids)?;
        let mut after = owned()?;
        let mut refs = vec![];
        for (i, (item, id)) in targets.iter().zip(&ids).enumerate() {
            let saved =
                present_reference(kind, after.remove(id).ok_or_else(|| missing("Reference"))?);
            self.audit(
                key,
                "wallos_references_reorder",
                &item
                    .clone()
                    .merge(a.pick("request_id"))
                    .merge(json!({"changes": {"order": i+1}})),
                "committed",
                &json!({"reference": saved}),
            )?;
            refs.push(saved.pick("id version order sort_order"))
        }
        Ok(json!({"references": refs, "kind": kind, "atomic": true, "count": refs.len()}))
    }

    pub fn change_payments(&self, key: i64, name: &str, a: &J) -> Result<J> {
        let items = a["items"].items();
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        let remove = name == "payments_bulk_delete";
        for item in items {
            let (sid, id) = (item["subscription_id"].i(), item["id"].i());
            if !seen.insert(id) {
                return Err(invalid("Duplicate payment id."));
            }
            if !ids.contains(&sid) {
                if self.owned("subscriptions", sid)?["lifecycle_status"] != "active" {
                    return Err(fault(
                        409,
                        "in_recycle_bin",
                        "Restore the subscription before editing.",
                    ));
                }
                ids.push(sid);
            }
            self.payment(sid, id)?.check(&item["expected_version"])?;
            if remove {
                confirm(id, &item["confirm_id"])?;
            }
        }
        let mut out = vec![];
        for item in items {
            let (sid, id) = (item["subscription_id"].i(), item["id"].i());
            let result = if remove {
                self.delete_payment(sid, id)?;
                json!({"id": id, "subscription_id": sid, "deleted": true})
            } else {
                self.save_payment(sid, id, &item["data"], false)?;
                self.payment(sid, id)?.versioned().pick(PAYMENT_SUMMARY)
            };
            self.audit(
                key,
                &format!("wallos_{name}"),
                &item.clone().merge(a.pick("request_id")),
                "committed",
                &json!({"payment": result}),
            )?;
            out.push(result);
        }
        self.payment_batch_result(&ids, out)
    }
}

pub fn by_id(rows: Vec<J>) -> ById {
    rows.into_iter().map(|r| (r["id"].i(), r)).collect()
}
