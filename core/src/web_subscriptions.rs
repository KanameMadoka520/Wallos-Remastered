//! Browser operations reuse the versioned domain layer. Media is staged
//! before the transaction and old files are removed only after commit.
use crate::*;
pub fn json_field(v: &J) -> Result<J> {
    match v.as_str() {
        Some("") => Ok(J::Null),
        Some(s) => strict(s).map_err(|_| invalid("Invalid JSON field.")),
        None => Ok(v.clone()),
    }
}

impl Page<'_> {
    pub fn manage_keys(&self) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let action = a["action"].or_text("list");
        let result = self.with(
            matches!(action.as_str(), "create" | "revoke"),
            |u| match action.as_str() {
                "create" => u.create_key(
                    a["name"].s(),
                    &a["scopes"]
                        .items()
                        .iter()
                        .map(Fields::s)
                        .collect::<Vec<_>>(),
                    a["days"].or_num(30),
                ),
                "revoke" => {
                    let id = a["id"].id()?;
                    confirm(id, &a["confirm_id"])?;
                    u.revoke_key(id)?;
                    Ok(json!({"revoked_id": id}))
                }
                "list" => Ok(json!({"keys": u.list_keys()?})),
                "audit" => Ok(json!({
                    "audit": u.rows("SELECT id,key_id,tool,request_id,status,target_id,changed_fields,created_at FROM agent_audit WHERE user_id=? ORDER BY id DESC LIMIT 100",bind![u.uid])?
                })),
                _ => Err(invalid("Unknown key management action.")),
            },
        )?;
        self.success(json!({"result": result}))
    }

    pub fn pages(&self) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let result = self.with(!self.get(), |u| {
            let mut id = 0;
            if !self.get() {
                match a["action"].s() {
                    "create" | "update" => {
                        if a["action"] == "update" {
                            id = a["page_id"].id()?
                        }
                        id = u.save_ref("subscription_pages", id, &a.pick("name color"))?
                    }
                    "reorder" => u.reorder("subscription_pages", &as_ids(&a["page_ids"])?)?,
                    "delete" => {
                        id = a["page_id"].id()?;
                        u.reference("subscription_pages", id)?;
                        u.exec("UPDATE subscriptions SET subscription_page_id=NULL WHERE user_id=? AND \
                                subscription_page_id=?", bind![u.uid, id])?;
                        u.delete_reference("subscription_pages", id)?;
                    }
                    _ => return Err(invalid("Invalid page action.")),
                }
            }
            let rows = u.rows("SELECT id,name,color,sort_order FROM subscription_pages WHERE user_id=? ORDER \
                               BY sort_order,id", bind![u.uid])?;
            let mut result = self.page_summary(u, &rows)?;
            result["page_id"] = id.into();
            result["message"] = self.t("success").into();
            if let Some(page) = result["pages"].items().iter().find(|r| r["id"].i() == id) {
                result["page"] = page.clone()
            }
            Ok(result)
        })?;
        self.success(result)
    }

    pub fn bulk(&self) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let action = a["action"].s();
        let result = self.with(action != "inspect", |u| {
            if action == "inspect" {
                let ids = as_ids(&a["ids"])?;
                if !(1..=50).contains(&ids.len()) {
                    return Err(invalid("Select between 1 and 50 subscriptions."));
                }
                let states = u.state_batch(&ids)?;
                let mut rows = vec![];
                for id in ids {
                    let state = lookup(&states, id);
                    active_sub(state)?;
                    rows.push(present_sub(state).pick("id name version"))
                }
                return Ok(json!({"subscriptions": rows}));
            }
            let name = format!("subscriptions_bulk_{action}");
            let full = format!("wallos_{name}");
            let tool = tool_by_name(&full).map_err(|_| invalid("Invalid action."))?;
            let args = &a["arguments"];
            validate(args, &tool["inputSchema"], "arguments")?;
            let digest = version(&json!({"tool": full, "arguments": args}));
            let old = u.one(
                "SELECT request_hash,result_json FROM subscription_bulk_requests WHERE user_id=? \
                 AND request_id=?",
                bind![u.uid, args["request_id"]],
            )?;
            if !old.is_null() {
                if old["request_hash"] != digest {
                    return Err(fault(
                        409,
                        "idempotency_conflict",
                        "This request_id is already in use.",
                    ));
                }
                let mut result = strict(old["result_json"].s())?;
                result["replayed"] = true.into();
                return Ok(result);
            }
            let preview = args["dry_run"].yes();
            if preview {
                u.exec("SAVEPOINT preview", vec![])?;
            }
            let mut result = u.bulk_subs(&name, args, 0)?;
            result["dry_run"] = preview.into();
            if preview {
                u.exec("ROLLBACK TO preview", vec![])?;
                u.exec("RELEASE preview", vec![])?;
            } else {
                u.insert(
                    "subscription_bulk_requests",
                    &json!({
                        "user_id": u.uid,
                        "request_id": args["request_id"],
                        "request_hash": digest,
                        "result_json": compact(&result),
                        "created_at": u.now.timestamp().as_second()
                    }),
                )?;
            }
            Ok(result)
        })?;
        self.success(json!({"result": result}))
    }

    pub fn subscription_endpoint(&self, op: &str) -> Web {
        let a = &self.input;
        if op == "get" || op == "getcalendar" {
            let result = self.read(|u| self.sub_details(u, a["id"].id()?))?;
            return if op == "get" {
                self.json(result)
            } else {
                self.success(json!({"data": result}))
            };
        }
        self.private_guard()?;
        let mut files = self.media_plan(op)?;
        let id = self
            .write(|u| {
                let mut id = a["id"].i();
                match op {
                    "add" => {
                        id = u.web_form_sub(a)?;
                        files.apply(self, u, id, 0)?
                    }
                    "clone" => {
                        let source = u.state(a["id"].id()?)?;
                        let sub = active_sub(&source)?;
                        id = u.clone_sub(&source, &decoded(sub["name"].s()))?;
                        u.save(
                            "subscriptions",
                            id,
                            &sub.pick("logo logo_text_color logo_variant detail_image_urls"),
                        )?;
                        files.apply(self, u, id, sub["id"].i())?;
                    }
                    "delete" | "restore" => {
                        u.trash_sub(&u.owned("subscriptions", a["id"].id()?)?, op == "delete")?
                    }
                    "permanentdelete" => {
                        files.remove = u.purge_sub(&u.owned("subscriptions", a["id"].id()?)?)?
                    }
                    "reordersubscriptions" => {
                        u.reorder("subscriptions", &as_ids(&a["subscriptionIds"])?)?
                    }
                    _ => return Err(invalid("Unsupported action.")),
                }
                Ok(id)
            })
            .map_err(|e| match (op, e.code) {
                ("add" | "clone", "not_found") => invalid("Invalid subscription reference."),
                ("add" | "clone", "constraint_error") => {
                    invalid("Subscription or relation could not be saved.")
                }
                _ => e,
            })?;
        files.commit(self.app);
        self.success(json!({"id": id, "subscription_id": id, "message": self.t("success")}))
    }

    pub fn payment_endpoint(&self, op: &str) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let id = a["id"].id()?;
        let preview = a["preview"].yes();
        let result = self.with(
            !(op == "paymenthistory" || op == "paid" && preview),
            |u| match op {
                "paid" => {
                    let q = u.paid_quote(
                        id,
                        a["action"].s(),
                        a["expected_due_date"].s(),
                        a["payment_id"].i(),
                    )?;
                    if preview {
                        return Ok(json!({"quote": q}));
                    }
                    if !same(a["version"].s(), q["version"].s()) {
                        return Err(schedule_changed());
                    }
                    u.apply_paid(&q)
                }
                "renew" => u.renew(id, a["expected_due_date"].s()),
                "paymenthistory" => u.payment_history(id, a),
                "recordpayment" | "updatepayment" | "deletepayment" => {
                    let sub = u.owned("subscriptions", id)?;
                    let mut pid = 0;
                    let mut dates = vec![];
                    if op != "recordpayment" {
                        pid = a["record_id"].id()?;
                        dates.push(u.payment(id, pid)?["due_date"].text())
                    }
                    if op == "deletepayment" {
                        u.delete_payment(id, pid)?
                    } else {
                        let due = a["due_date"].or_text(a["paid_at"].s());
                        let mut data = a.clone().merge(json!({
                            "due_date": due,
                            "amount_original": decimal(&a["amount_original"])?
                        }));
                        for k in ["payment_method_id", "currency_id"] {
                            data[k] = if a[k].i() > 0 {
                                a[k].clone()
                            } else {
                                sub[k].clone()
                            }
                        }
                        pid = u.save_payment(id, pid, &data, false)?;
                        dates.push(due)
                    }
                    u.reconcile(&sub, &dates.iter().map(String::as_str).collect::<Vec<_>>())?;
                    Ok(json!({"record_id": pid}))
                }
                _ => Err(invalid("Unsupported payment action.")),
            },
        )?;
        self.success(json!({"message": self.t("success")}).merge(result))
    }
}

impl Unit<'_> {
    pub fn web_form_sub(&self, a: &J) -> Result<i64> {
        let mut old = J::Null;
        if !matches!(a["id"].text().trim(), "" | "0") {
            let state = self.state(a["id"].id()?)?;
            old = active_sub(&state)?.clone();
            if !a["expected_version"].is_null() {
                state.check(&a["expected_version"])?
            }
        }
        let create = old.is_null();
        let mut values = a.pick("name start_date next_payment notes url cancellation_date");
        if a["name"].s().trim().is_empty()
            || a["name"].s().len() > 1024
            || a["notes"].s().len() > 256 << 10
        {
            return Err(invalid("Invalid subscription name or notes."));
        }
        values["price"] = decimal(&a["price"])?.into();
        values["cycle"] = int_range(&a["cycle"].text(), 1, 5)?.into();
        values["frequency"] = int_range(&a["frequency"].text(), 1, 366)?.into();
        for k in [
            "currency_id",
            "payment_method_id",
            "category_id",
            "payer_user_id",
        ] {
            if k == "payment_method_id" && matches!(a[k].text().trim(), "" | "0") {
                if a.has(k) || create {
                    values[k] = J::Null
                }
                continue;
            }
            if k == "currency_id" || !a[k].is_null() {
                values[k] = a[k].id()?.into()
            }
        }
        for k in ["payer_ids", "category_ids"] {
            if !a[k].is_null() {
                values[k] = json!(as_ids(&a[k])?)
            }
        }
        for k in ["inactive", "auto_renew", "exclude_from_stats"] {
            values[k] = a[k].yes().into()
        }
        if values["cycle"].i() == 5 {
            values["auto_renew"] = false.into()
        }
        values["notify"] = a.get("notifications").unwrap_or(&a["notify"]).yes().into();
        values["notify_days_before"] = a["notify_days_before"].i().clamp(-1, 366).into();
        if a.has("subscription_page_id") {
            values["subscription_page_id"] = opt_id(a["subscription_page_id"].i())
        }
        values["replacement_subscription_id"] = if values["inactive"].yes() {
            opt_id(a["replacement_subscription_id"].i())
        } else {
            J::Null
        };
        let id = self.save_sub(&old, &values)?;
        let sub = self.owned("subscriptions", id)?;
        if let Some(raw) = a.get("subscription_price_rules_json") {
            let rules = json_field(raw)?;
            if !rules.is_null() && !rules.is_array() {
                return Err(invalid("Invalid price rules."));
            }
            self.set_rules(&sub, rules.items())?
        }
        if let Some(v) = a.get("manual_cycle_used_value_main") {
            let used = if v.text().trim().is_empty() {
                0.
            } else {
                rounded(decimal(v)?, 2)
            };
            if !(0.0..=1e9).contains(&used) {
                return Err(invalid("Invalid usage."));
            }
            let w = Schedule::from(&sub).window(self.today());
            self.save(
                "subscriptions",
                id,
                &json!({
                    "manual_cycle_used_value_main": used,
                    "manual_cycle_used_value_cycle_start": w.cycle_start
                }),
            )?;
        }
        if create && a["record_initial_payment"].yes() {
            let due = sub["start_date"].or_text(sub["next_payment"].s());
            if date(&due).is_none_or(|d| d > self.today()) {
                return Err(invalid("Initial payment cannot be in the future."));
            }
            let price = self.price(&sub, &due)?;
            if price["amount_original"].f() <= 0. {
                return Err(invalid("Payment must be positive."));
            }
            self.save_payment(
                id,
                0,
                &price.merge(json!({
                    "due_date": due,
                    "paid_at": due,
                    "payment_method_id": sub["payment_method_id"]
                })),
                false,
            )?;
        }
        Ok(id)
    }

    pub fn purge_sub(&self, sub: &J) -> Result<Vec<J>> {
        let id = sub["id"].i();
        if sub["lifecycle_status"] != "trashed" || sub["user_id"].i() != self.uid {
            return Err(fault(
                409,
                "invalid_state",
                "Move this subscription to the recycle bin first.",
            ));
        }
        let images = self.rows(
            "SELECT * FROM subscription_uploaded_images WHERE subscription_id=? AND \
             user_id=?",
            bind![id, self.uid],
        )?;
        self.exec(
            "UPDATE subscriptions SET replacement_subscription_id=NULL WHERE user_id=? AND \
             replacement_subscription_id=?",
            bind![self.uid, id],
        )?;
        for table in [
            "subscription_payment_records",
            "subscription_price_rules",
            "subscription_uploaded_images",
        ] {
            self.exec(
                &format!("DELETE FROM {table} WHERE user_id=? AND subscription_id=?"),
                bind![self.uid, id],
            )?;
        }
        self.exec(
            "DELETE FROM subscriptions WHERE user_id=? AND id=?",
            bind![self.uid, id],
        )?;
        Ok(images)
    }
}
