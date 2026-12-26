//! Translate mobile requests into the same subscription transactions used
//! by the web UI. Scalar edits must keep secondary owners and categories.
use crate::*;
pub fn first_field<'a>(a: &'a J, keys: &str) -> &'a J {
    keys.split_ascii_whitespace()
        .map(|k| &a[k])
        .find(|v| !v.is_null())
        .unwrap_or(&J::Null)
}

impl Page<'_> {
    pub fn mobile_subscriptions(&self, method: &str) -> Web {
        self.private_guard()?;
        let a = &self.input;
        let convert = a["convert_currency"].yes();
        let result = self.read(|u| {
            match method {
                "subscriptions/get_monthly_cost" | "subscriptions/get_period_budget" => {
                    return u.cost_document(a, method);
                }
                "subscriptions/get_subscription" => {
                    let sub = u.owned(
                        "subscriptions",
                        first_field(a, "id subscription_id subscriptionId").id()?,
                    )?;
                    if sub["lifecycle_status"] != "active" {
                        return Err(missing("Subscription"));
                    }
                    return Ok(json!({
                        "title": "subscription",
                        "subscription": u.subscription_documents(vec![sub],convert,&Filter::default())?.pop()
                    }));
                }
                _ => {}
            }
            let f = Filter {
                members: as_ids(&a["member"])?,
                categories: as_ids(&a["category"])?,
                methods: as_ids(&a["payment"])?,
                sort: a["sort"].or_text("next_payment"),
                bottom: a["disabled_to_bottom"].yes(),
                state: a["state"].text().trim().into(),
                paid: a["paidStatus"].or_text(a["payment_status"].s().trim()),
                page: a["folder_id"].i(),
                ..Default::default()
            };
            if !f.valid() || sort_column(&f.sort) == "sort_order" {
                return Err(invalid("Invalid subscription filter."));
            }
            let mut result = json!({"title": "subscriptions"});
            let ids = if a["all-user-subscription"].yes() {
                self.require_admin()?;
                let users = u.rows("SELECT id,username,main_currency FROM user WHERE account_status='active' ORDER \
                                    BY id", vec![])?;
                let ids = record_ids(&users);
                result["users"] = users.into();
                ids
            } else {
                vec![u.uid]
            };
            let mut rows = vec![];
            for uid in ids {
                let owner = Unit { uid, now:u.now.clone(), ..*u };
                rows.extend(owner.subscription_documents(
                    owner.read_subs(&f, false, false)?,
                    convert,
                    &f,
                )?);
            }
            result["subscriptions"] = rows.into();
            Ok(result)
        })?;
        self.success(result)
    }

    pub fn mobile_change_sub(&mut self, method: &str) -> Web {
        self.private_guard()?;
        let mut op = method.trim_start_matches("subscriptions/");
        if op == "set_subscriptions" {
            op = match self.input["action"].s() {
                "add" => "add",
                "edit" => "edit",
                "delete" => "delete",
                "restore" => "restore",
                _ => return Err(invalid("Invalid action.")),
            };
        }
        if op == "bulk_edit" {
            return self.mobile_bulk();
        }
        let a = &mut self.input;
        let mut id = if op == "add" {
            a.take_key("id");
            0
        } else {
            let id = first_field(a, "subscriptionId id subscription_id").id()?;
            a["id"] = id.into();
            id
        };
        normalize_primary(a)?;
        if matches!(op, "add" | "edit") {
            if !a["logo_url"].is_null() {
                a["logo-url"] = a["logo_url"].clone()
            }
            self.charge_uploads()?;
        }
        let mut files = self.media_plan(if op == "edit" { "add" } else { op })?;
        let a = &self.input;
        let hash = self.write(|u| {
            let state = if id > 0 { u.state(id)? } else { J::Null };
            if id > 0 && !a["expected_version"].is_null() {
                state.check(&a["expected_version"])?
            }
            let old = if id > 0 && op != "restore" {
                active_sub(&state)?
            } else {
                &J::Null
            };
            match op {
                "add" | "edit" => {
                    let mut data = mobile_form(a, old)?;
                    if id == 0 {
                        if data["start_date"].s().trim().is_empty() {
                            data["start_date"] = u
                                .today()
                                .to_string()
                                .min(data["next_payment"].text())
                                .into()
                        }
                        for (key, table) in [
                            ("payer_user_id", "household"),
                            ("category_id", "categories"),
                        ] {
                            if data[key].is_null() {
                                data[key] = u.val(
                                    &format!("SELECT min(id) FROM {table} WHERE user_id=?"),
                                    bind![u.uid],
                                )?
                            }
                        }
                    }
                    if a["remove_logo"].yes() && files.sub["logo"].is_null() {
                        files.sub["logo"] = "".into();
                        files.sub["logo_variant"] = "".into()
                    }
                    id = u.web_form_sub(&data)?;
                    files.apply(self, u, id, 0)?;
                }
                "clone" => {
                    let source = id;
                    id = u.clone_sub(&state, &a["name"].or_text(&decoded(old["name"].s())))?;
                    u.save(
                        "subscriptions",
                        id,
                        &old.pick("logo logo_text_color logo_variant detail_image_urls"),
                    )?;
                    files.apply(self, u, id, source)?;
                }
                "delete" | "restore" => u.trash_sub(&state["subscription"], op == "delete")?,
                "renew" => {
                    u.renew(id, &a["due_date"].or_text(old["next_payment"].s()))?;
                }
                "mark_paid" | "unmark_paid" => {
                    u.mobile_paid(old, op == "mark_paid", a["due_date"].s().trim())?
                }
                _ => return Err(invalid("Invalid action.")),
            }
            Ok(version(&u.state(id)?))
        })?;
        files.commit(self.app);
        self.success(json!({
            "message": self.t("success"),
            "id": id,
            "subscriptionId": id,
            "version": hash
        }))
    }

    fn mobile_bulk(&self) -> Web {
        let a = &self.input;
        let ids = as_ids(&a["ids"])?;
        if !(1..=500).contains(&ids.len()) {
            return Err(invalid("Select between 1 and 500 subscriptions."));
        }
        let value = &a["value"];
        let change = match a["action"].s() {
            "enable_notifications" | "disable_notifications" => {
                json!({"notify": i64::from(a["action"]=="enable_notifications")})
            }
            "set_notify_days" => json!({"notify_days_before": int_range(&value.text(),-1,180)?}),
            "set_category" => json!({"category_ids": [value.id()?]}),
            "set_payment_method" => {
                json!({"payment_method_id": opt_id(int_range(&value.text(),0,MAX_ID)?)})
            }
            "delete" => J::Null,
            _ => return Err(invalid("Invalid bulk action.")),
        };
        self.write(|u| {
            let states = u.state_batch(&ids)?;
            if states.len() != ids.len() {
                return Err(invalid("Invalid or duplicate subscription IDs."));
            }
            for id in &ids {
                let sub = active_sub(&states[id])?;
                if change.is_null() {
                    u.trash_sub(sub, true)?
                } else {
                    u.save_sub(sub, &change)?;
                }
            }
            Ok(())
        })?;
        self.success(json!({"count": ids.len(), "message": self.t("success")}))
    }
}

impl Unit<'_> {
    fn subscription_documents(
        &self,
        mut subs: Vec<J>,
        convert: bool,
        f: &Filter,
    ) -> Result<Vec<J>> {
        if subs.is_empty() {
            return Ok(vec![]);
        }
        let members = self.lookup("household")?;
        let categories = self.lookup("categories")?;
        let methods = self.lookup("payment_methods")?;
        let (fx, main) = if convert || f.sort == "price" {
            let fx = self.lookup("currencies")?;
            let main = self
                .val("SELECT main_currency FROM user WHERE id=?", bind![self.uid])?
                .i();
            if f.sort == "price" {
                by_price(&mut subs, &fx, main, f.bottom, false)
            }
            (fx, main)
        } else {
            (ById::new(), 0)
        };
        let names = |v: &J, map: &ById| -> J {
            v.items()
                .iter()
                .map(|id| lookup(map, id.i())["name"].text())
                .collect::<Vec<_>>()
                .into()
        };
        let mut rows = Vec::with_capacity(subs.len());
        for state in self.states(subs)? {
            let sub = &state["subscription"];
            let mut v = present_sub(&state);
            v["logo"] = sub["logo"].clone();
            v["folder_id"] = sub["subscription_page_id"].clone();
            v["payer_user_ids"] = sub["payer_ids"].clone();
            v["payer_user_names"] = names(&sub["payer_ids"], &members);
            v["category_names"] = names(&sub["category_ids"], &categories);
            for (out, key, map, fallback) in [
                (
                    "payer_user_name",
                    "payer_user_id",
                    &members,
                    "Unknown member",
                ),
                ("category_name", "category_id", &categories, "No category"),
                (
                    "payment_method_name",
                    "payment_method_id",
                    &methods,
                    "Unknown payment method",
                ),
            ] {
                v[out] = lookup(map, sub[key].i())["name"].or_text(fallback).into()
            }
            if convert {
                v["price"] = rounded(price_in_main(sub, &fx, main), 2).into()
            }
            v["paid_at"] = state["payments"]
                .items()
                .iter()
                .rev()
                .find(|r| r["status"] == "paid" && r["due_date"] == sub["next_payment"])
                .map(|r| r["paid_at"].clone())
                .unwrap_or_default();
            rows.push(v)
        }
        Ok(rows)
    }

    fn cost_document(&self, a: &J, method: &str) -> Result<J> {
        let monthly = method == "subscriptions/get_monthly_cost";
        let budget = self.budget()?;
        let today = match a["reference_date"].s().trim() {
            "" => self.today(),
            v => date(v).ok_or_else(|| invalid("Invalid reference date."))?,
        };
        let (start, end) = if monthly {
            let month = if a["month"].is_null() {
                today.month() as i64
            } else {
                int_range(&a["month"].text(), 1, 12)?
            };
            let year = if a["year"].is_null() {
                today.year() as i64
            } else {
                int_range(&a["year"].text(), 1, 9999)?
            };
            let start = month_date(year, month, 1);
            (start, shift_month(start, 1) - days(1))
        } else {
            period(today, &budget)
        };
        let subs = self.read_subs(
            &Filter {
                state: "0".into(),
                ..Default::default()
            },
            false,
            false,
        )?;
        let pricing = self.pricing(&compact(&record_ids(&subs)))?;
        let cur = self.reference("currencies", budget["main_currency"].i())?;
        let symbol = decoded(cur["symbol"].s());
        let result = json!({"currency_code": cur["code"], "currency_symbol": symbol});
        let mut total = 0.;
        let mut remaining = 0.;
        let day = today.to_string();
        for sub in subs.iter().filter(|s| !s["exclude_from_stats"].yes()) {
            let s = Schedule::from(sub);
            for due in s.dates(start, end.saturating_add(days(1)), 10000) {
                let amount = pricing.at(sub, &s, &due)["amount_main"].f();
                total += amount;
                if due >= day {
                    remaining += amount
                }
            }
        }
        if monthly {
            return Ok(result.merge(json!({
                "title": "monthly_cost",
                "monthly_cost": format!("{total:.2}"),
                "localized_monthly_cost": format!("{symbol}{total:.2}")
            })));
        }
        let amount = budget["period_budget"].f();
        Ok(result
            .merge(budget.omit("main_currency budget yearly_budget"))
            .merge(json!({
                "title": "period_budget",
                "period_start": start.to_string(),
                "period_end": end.to_string(),
                "period_label": format!("{start} – {end}"),
                "reference_date": day,
                "amount_needed_this_period": rounded(remaining,2),
                "amount_needed_full_period": rounded(total,2),
                "amount_remaining_this_period": rounded((amount-remaining).max(0.),2),
                "amount_over_budget": rounded((remaining-amount).max(0.),2),
                "is_over_budget": amount>0.&&remaining>amount
            })))
    }
    // The app does not advance dates. Undo only the unchanged ledger entry it created.
    fn mobile_paid(&self, sub: &J, mark: bool, expected: &str) -> Result<()> {
        let sid = sub["id"].i();
        let due = sub["next_payment"].s();
        if sub["cycle"].i() == 5 || sub["inactive"].yes() || !expected.is_empty() && expected != due
        {
            return Err(schedule_changed());
        }
        let record = self.one(
            "SELECT id,status FROM subscription_payment_records WHERE user_id=? AND \
             subscription_id=? AND due_date=?",
            bind![self.uid, sid, due],
        )?;
        if mark {
            if record["status"] == "paid" {
                return Ok(());
            }
            let data = self.price(sub, due)?.merge(json!({
                "due_date": due,
                "paid_at": self.today().to_string(),
                "payment_method_id": sub["payment_method_id"]
            }));
            let pid = self.save_payment(sid, 0, &data, false)?;
            self.insert(
                "app_paid_marks",
                &json!({
                    "payment_id": pid,
                    "after_hash": self.paid_state(sid,pid)?
                }),
            )?;
        } else if !record.is_null() {
            let pid = record["id"].i();
            let digest = self.val(
                "SELECT after_hash FROM app_paid_marks WHERE payment_id=?",
                bind![pid],
            )?;
            if digest.s().is_empty() || !same(digest.s(), &self.paid_state(sid, pid)?) {
                return Err(schedule_changed());
            }
            self.delete_payment(sid, pid)?;
        }
        Ok(())
    }
}

fn normalize_primary(a: &mut J) -> Result<()> {
    for rel in RELATIONS {
        let v = &a[rel.primary];
        let t = v.s().trim();
        if v.is_array() || t.contains(',') || t.starts_with('[') {
            let ids = as_ids(v)?;
            if ids.is_empty() {
                a.take_key(rel.primary);
                continue;
            }
            a[rel.primary] = ids[0].into();
            a[rel.list] = ids.into();
        }
    }
    Ok(())
}

fn mobile_form(a: &J, old: &J) -> Result<J> {
    let mut data = if old.is_null() {
        json!({"cycle": 3, "frequency": 1, "auto_renew": true, "next_payment": a["next_payment"]})
    } else {
        old.pick(SUB_EDITABLE)
    };
    for k in ["name", "notes", "url"] {
        if !data[k].is_null() {
            data[k] = decoded(data[k].s()).into()
        }
    }
    data.extend_from(a.pick(SUB_EDITABLE));
    data.extend_from(a.pick("id expected_version record_initial_payment manual_cycle_used_value_main subscription_price_rules_json notifications"));
    for (src, dst) in [
        ("price_rules", "subscription_price_rules_json"),
        ("folder_id", "subscription_page_id"),
        ("payer_user_ids", "payer_ids"),
    ] {
        if !a[src].is_null() {
            data[dst] = a[src].clone()
        }
    }
    for rel in RELATIONS {
        if !a[rel.list].is_null() || rel.list == "payer_ids" && !a["payer_user_ids"].is_null() {
            let ids = as_ids(&data[rel.list])?;
            if ids.is_empty() {
                return Err(invalid("Expected at least one relation."));
            }
            if a[rel.primary].is_null() {
                data[rel.primary] = ids[0].into()
            }
        } else if !a[rel.primary].is_null() {
            let next = a[rel.primary].id()?;
            data[rel.list] = std::iter::once(next)
                .chain(
                    old[rel.list]
                        .ids()
                        .into_iter()
                        .skip(1)
                        .filter(|id| *id != next),
                )
                .collect::<Vec<_>>()
                .into();
        }
    }
    Ok(data)
}
