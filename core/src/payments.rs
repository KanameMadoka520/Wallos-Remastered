//! Payment history stores the exchange rate and currency names at payment
//! time. An edit that leaves the amount and currency alone keeps that snapshot.
use crate::*;
pub fn payment_info(r: &J) -> (String, bool) {
    payment_currency(
        r["currency_code_snapshot"].s(),
        r["main_currency_code_snapshot"].s(),
        r["fx_rate_to_main_snapshot"].f(),
    )
}

pub fn payment_currency(code: &str, main: &str, rate: f64) -> (String, bool) {
    let code = code.trim().to_uppercase();
    let main = main.trim().to_uppercase();
    let available = code.is_empty()
        || main.is_empty()
        || main == code
        || rate > 0. && (rate - 1.).abs() > 0.000001;
    (code, available)
}

pub fn present_payment(mut r: J) -> J {
    r.take_key("user_id");
    r["main_currency_conversion_available"] = payment_info(&r).1.into();
    r
}

pub fn paid_error(code: &'static str) -> Fault {
    fault(
        409,
        code,
        "Payment is unavailable or changed. Read the current subscription and payment history.",
    )
}

pub fn schedule_changed() -> Fault {
    paid_error("schedule_changed")
}

pub type Rules = HashMap<i64, Vec<J>>;
pub struct Pricing {
    pub rules: Rules,
    pub rates: ById,
}

impl Pricing {
    pub fn at(&self, r: &J, s: &Schedule, day: &str) -> J {
        price_at(
            r,
            s,
            self.rules
                .get(&r["id"].i())
                .map(Vec::as_slice)
                .unwrap_or_default(),
            day,
            &self.rates,
        )
    }
}

impl Unit<'_> {
    pub fn pricing(&self, ids: &str) -> Result<Pricing> {
        let mut rules = Rules::new();
        let mut rates = ById::new();
        for c in self.rows(
            "SELECT id,code,coalesce(rate,1) AS rate FROM currencies WHERE user_id=?",
            bind![self.uid],
        )? {
            rates.insert(c["id"].i(), c);
        }
        for r in self.rows(
            "SELECT * FROM subscription_price_rules WHERE user_id=? AND enabled=1 AND \
             subscription_id IN (SELECT value FROM json_each(?)) ORDER BY \
             subscription_id,priority,id",
            bind![self.uid, ids],
        )? {
            rules.entry(r["subscription_id"].i()).or_default().push(r);
        }
        Ok(Pricing { rules, rates })
    }

    pub fn price(&self, sub: &J, day: &str) -> Result<J> {
        Ok(self
            .pricing(&compact(&[sub["id"].i()]))?
            .at(sub, &Schedule::from(sub), day))
    }

    pub fn payment(&self, sid: i64, id: i64) -> Result<J> {
        Ok(present_payment(self.must(
            "Payment",
            "SELECT * FROM subscription_payment_records WHERE id=? AND subscription_id=? AND \
             user_id=?",
            bind![id, sid, self.uid],
        )?))
    }

    pub fn paid(&self, sid: i64, due: &str) -> Result<bool> {
        Ok(self
            .val(
                "SELECT 1 FROM subscription_payment_records WHERE user_id=? AND \
                 subscription_id=? AND due_date=? AND status='paid' LIMIT 1",
                bind![self.uid, sid, due],
            )?
            .yes())
    }

    pub fn save_payment(&self, sid: i64, id: i64, data: &J, advance: bool) -> Result<i64> {
        let sub = self.owned("subscriptions", sid)?;
        if sub["lifecycle_status"] != "active" {
            return Err(fault(
                409,
                "in_recycle_bin",
                "Restore the subscription before editing.",
            ));
        }
        let prior = if id > 0 {
            self.payment(sid, id)?
        } else {
            J::Null
        };
        let due = data["due_date"].s().trim();
        let when = data["paid_at"].s().trim();
        if date(due).is_none() || date(when).is_none_or(|d| d > self.today()) {
            return Err(invalid(
                "Invalid payment date. paid_at must not be in the future.",
            ));
        }
        let amount = data["amount_original"].f();
        if !(amount > 0. && amount <= 1e9) {
            return Err(invalid("Invalid payment amount."));
        }
        let cid = data["currency_id"].i();
        let method = data["payment_method_id"].i();
        let curr = self.reference("currencies", cid)?;
        if method > 0 {
            self.reference("payment_methods", method)?;
        } else if method < 0 {
            return Err(invalid("Invalid payment method."));
        }
        let main = self.reference("currencies", self.budget()?["main_currency"].i())?;
        let rate = curr["rate"].f();
        if !positive_rate(rate) {
            return Err(invalid("Missing exchange rate."));
        }
        if self
            .val(
                "SELECT 1 FROM subscription_payment_records WHERE user_id=? AND \
                 subscription_id=? AND due_date=? AND id<>? LIMIT 1",
                bind![self.uid, sid, due, id],
            )?
            .yes()
        {
            return Err(fault(
                409,
                "duplicate_payment",
                "A payment for this due date already exists. Read it and update it instead.",
            ));
        }
        let mut fields = json!({
            "subscription_id": sid,
            "due_date": due,
            "paid_at": when,
            "amount_original": amount,
            "currency_id": cid,
            "currency_code_snapshot": curr["code"],
            "main_currency_code_snapshot": main["code"],
            "fx_rate_to_main_snapshot": rate,
            "amount_main_snapshot": amount/rate,
            "payment_method_id": method,
            "status": "paid",
            "note": data["note"].s().trim()
        });
        if id > 0 && prior["currency_id"].i() == cid && prior["amount_original"].f() == amount {
            fields.extend_from(prior.pick("currency_code_snapshot main_currency_code_snapshot fx_rate_to_main_snapshot amount_main_snapshot"));
        }
        let id = self.save("subscription_payment_records", id, &fields)?;
        if advance {
            self.advance_after(&sub, due)?
        }
        Ok(id)
    }

    pub fn advance_after(&self, sub: &J, due: &str) -> Result<()> {
        let s = Schedule::from(sub);
        let Some(day) = date(due) else { return Ok(()) };
        if !s.valid || s.cycle == 5 || s.due > day {
            return Ok(());
        }
        let mut k = s.distance(s.due, day);
        if s.at(s.due, s.anchor, k) <= day {
            k += 1
        }
        if k > 10000 {
            return Err(fault(
                400,
                "schedule_range_exceeded",
                "Schedule advance exceeds 10,000 cycles.",
            ));
        }
        let next = s
            .checked_at(s.due, s.anchor, k)
            .ok_or_else(schedule_changed)?;
        if next <= day {
            return Err(schedule_changed());
        }
        let mut patch = json!({"next_payment": next.to_string()});
        if matches!(s.cycle, 3 | 4) && sub["anchor_date"].is_null() && s.anchor.day() > 28 {
            patch["anchor_date"] = s.anchor.to_string().into()
        }
        self.save("subscriptions", sub["id"].i(), &patch)?;
        Ok(())
    }

    pub fn paid_state(&self, sid: i64, pid: i64) -> Result<String> {
        let r = self.one(
            "SELECT s.next_payment,s.start_date,s.cycle,s.frequency,s.price,s.currency_id AS \
             sub_currency,
             s.payment_method_id AS sub_method,s.lifecycle_status,s.inactive,p.*
             FROM subscriptions s JOIN subscription_payment_records p ON \
             s.id=p.subscription_id AND s.user_id=p.user_id
             WHERE s.user_id=? AND s.id=? AND p.id=?",
            bind![self.uid, sid, pid],
        )?;
        if r.is_null() {
            return Err(schedule_changed());
        }
        Ok(version(&r))
    }

    pub fn latest_paid(&self, sid: i64) -> Result<J> {
        self.one(
            "SELECT a.*,p.due_date,p.amount_original,p.currency_code_snapshot FROM \
             subscription_paid_actions a
             JOIN subscription_payment_records p ON p.id=a.payment_id AND \
             p.user_id=a.user_id AND p.subscription_id=a.subscription_id
             WHERE a.user_id=? AND a.subscription_id=? ORDER BY a.payment_id DESC LIMIT 1",
            bind![self.uid, sid],
        )
    }

    pub fn paid_quote(&self, sid: i64, action: &str, due: &str, pid: i64) -> Result<J> {
        let sub = self.one(
            "SELECT * FROM subscriptions WHERE id=? AND user_id=? AND \
             lifecycle_status='active' AND inactive=0",
            bind![sid, self.uid],
        )?;
        if sub.is_null() || date(due).is_none() || sub["next_payment"] != due {
            return Err(schedule_changed());
        }
        let mut quote = json!({
            "id": sid,
            "action": action,
            "due_date": due,
            "name": decoded(sub["name"].s()),
            "payment_method_id": sub["payment_method_id"]
        });
        match action {
            "mark" => {
                if self.paid(sid, due)? {
                    return Err(paid_error("already_paid"));
                }
                let price = self.price(&sub, due)?;
                if price["amount_original"].f() <= 0. || price["currency_code"].s().is_empty() {
                    return Err(paid_error("no_amount"));
                }
                let s = Schedule::from(&sub);
                let mut next = due.to_string();
                if !s.valid {
                    return Err(schedule_changed());
                }
                if s.cycle != 5 {
                    for k in 1.. {
                        let d = s
                            .checked_at(s.due, s.anchor, k)
                            .ok_or_else(schedule_changed)?;
                        if k > 10000 || d <= s.due {
                            return Err(schedule_changed());
                        }
                        next = d.to_string();
                        if !self.paid(sid, &next)? {
                            break;
                        }
                    }
                }
                quote.extend_from(json!({
                    "amount": price["amount_original"],
                    "currency": price["currency_code"],
                    "currency_id": price["currency_id"],
                    "next_payment": next,
                    "paid_at": self.today().to_string()
                }))
            }
            "undo" => {
                let e = self.latest_paid(sid)?;
                if pid < 1
                    || e["payment_id"].i() != pid
                    || !same(e["after_hash"].s(), &self.paid_state(sid, pid)?)
                {
                    return Err(schedule_changed());
                }
                let prev = strict(e["previous_state"].s()).map_err(|_| schedule_changed())?;
                if prev["next_payment"] != e["due_date"] {
                    return Err(schedule_changed());
                }
                quote.extend_from(json!({
                    "payment_id": pid,
                    "amount": e["amount_original"],
                    "currency": e["currency_code_snapshot"],
                    "next_payment": e["due_date"]
                }))
            }
            _ => return Err(paid_error("invalid_action")),
        }
        Ok(quote.versioned())
    }

    pub fn delete_payment(&self, sid: i64, pid: i64) -> Result<()> {
        if self.exec(
            "DELETE FROM subscription_payment_records WHERE user_id=? AND subscription_id=? \
             AND id=?",
            bind![self.uid, sid, pid],
        )? != 1
        {
            return Err(missing("Payment"));
        }
        Ok(())
    }

    pub fn apply_paid(&self, q: &J) -> Result<J> {
        let sid = q["id"].i();
        let mut pid = q["payment_id"].i();
        let undo = q["action"] == "undo";
        if undo {
            self.delete_payment(sid, pid)?
        } else {
            pid = self.save_payment(
                sid,
                0,
                &q.clone().merge(json!({"amount_original": q["amount"]})),
                false,
            )?;
        }
        if q["next_payment"] != q["due_date"]
            && self.edit(
                "subscriptions",
                &q.pick("next_payment"),
                "id=? AND user_id=? AND next_payment=?",
                bind![sid, self.uid, q["due_date"]],
            )? != 1
        {
            return Err(schedule_changed());
        }
        if !undo {
            self.insert(
                "subscription_paid_actions",
                &json!({
                    "payment_id": pid,
                    "user_id": self.uid,
                    "subscription_id": sid,
                    "previous_state": compact(&json!({"next_payment":q["due_date"]})),
                    "after_hash": self.paid_state(sid,pid)?,
                    "created_at": self.now.timestamp().as_second()
                }),
            )?;
        }
        Ok(json!({
            "id": sid,
            "payment_id": pid,
            "next_payment": q["next_payment"],
            "amount": q["amount"],
            "currency": q["currency"],
            "undone": undo
        }))
    }

    pub fn search_payments(&self, a: &J, summary: bool) -> Result<J> {
        let (from, to) = (a["from"].s(), a["to"].s());
        if !from.is_empty() && !to.is_empty() && from > to {
            return Err(invalid("Invalid date range."));
        }
        let mut clause = " FROM subscription_payment_records p JOIN subscriptions s ON s.id=p.subscription_id AND s.user_id=p.user_id WHERE p.user_id=? AND p.id>?".to_owned();
        let mut args = bind![self.uid, a["after_id"].i()];
        for (k, cond) in [
            ("from", "p.paid_at>="),
            ("to", "p.paid_at<="),
            ("subscription_id", "p.subscription_id="),
            ("payment_method_id", "p.payment_method_id="),
        ] {
            if !a[k].is_null() {
                clause.push_str(&format!(" AND {cond}?"));
                args.push(param(&a[k]))
            }
        }
        if summary {
            let mut res = json!({"from": from, "to": to});
            for (label, code, col) in [
                ("original", "currency_code_snapshot", "amount_original"),
                (
                    "main",
                    "main_currency_code_snapshot",
                    "amount_main_snapshot",
                ),
            ] {
                res[label] = self
                    .rows(
                        &format!(
                            "SELECT p.{code} AS code,round(sum(p.{col}),2) AS total,count(*) AS \
                             payments{clause} AND p.status='paid' GROUP BY p.{code} ORDER BY code"
                        ),
                        args.clone(),
                    )?
                    .into();
            }
            return Ok(res);
        }
        let limit = a["limit"].or_num(50);
        args.push((limit + 1).into());
        let rows = self.rows(&format!("SELECT p.*{clause} ORDER BY p.id LIMIT ?"), args)?;
        Ok(page_result(
            "payments",
            rows.into_iter()
                .map(|r| present_payment(r).versioned())
                .collect(),
            limit,
        ))
    }

    pub fn payment_tool(&self, name: &str, a: &J) -> Result<J> {
        let sid = a["subscription_id"].i();
        let mut id = a["id"].i();
        if matches!(
            name,
            "payments_list" | "payments_search" | "payments_summary"
        ) {
            if sid > 0 {
                self.owned("subscriptions", sid)?;
            }
            return self.search_payments(a, name == "payments_summary");
        }
        let state = self.state(sid)?;
        let sub = active_sub(&state)?;
        if name == "payments_quote" {
            return Ok(json!({
                "quote": self.paid_quote(sid,a["action"].s(),sub["next_payment"].s(),a["payment_id"].i())?,
                "subscription_version": version(&state)
            }));
        }
        if matches!(name, "payments_update" | "payments_delete") {
            self.payment(sid, id)?.check(&a["expected_version"])?
        } else {
            state.check(&a["expected_version"])?
        }
        let mut out = json!({});
        match name {
            "payments_mark_paid" | "payments_undo_paid" => {
                let action = if name == "payments_undo_paid" {
                    confirm(id, &a["confirm_id"])?;
                    "undo"
                } else {
                    "mark"
                };
                out = self.apply_paid(&self.paid_quote(
                    sid,
                    action,
                    a["expected_due_date"].s(),
                    id,
                )?)?;
            }
            "payments_delete" => {
                confirm(id, &a["confirm_id"])?;
                self.delete_payment(sid, id)?;
                out["deleted_id"] = id.into()
            }
            "payments_create" | "payments_update" => {
                id = self.save_payment(sid, id, &a["data"], a["advance_next_payment"] == true)?;
                out["payment"] = self.payment(sid, id)?.versioned()
            }
            _ => return Err(invalid("Unknown tool.")),
        }
        out["subscription_version"] = version(&self.state(sid)?).into();
        Ok(out)
    }
}

impl Unit<'_> {
    pub fn renew(&self, sid: i64, expected: &str) -> Result<J> {
        let sub = self.one(
            "SELECT * FROM subscriptions WHERE id=? AND user_id=? AND auto_renew=0 AND \
             inactive=0 AND cycle!=5 AND lifecycle_status='active'",
            bind![sid, self.uid],
        )?;
        if sub.is_null() || sub["next_payment"] != expected || !Schedule::from(&sub).valid {
            return Err(schedule_changed());
        }
        let today = self.today().to_string();
        if !self.paid(sid, expected)? {
            let price = self.price(&sub, expected)?;
            if price["amount_original"].f() > 0. {
                self.save_payment(
                    sid,
                    0,
                    &price.merge(json!({
                        "due_date": expected,
                        "paid_at": today,
                        "payment_method_id": sub["payment_method_id"]
                    })),
                    false,
                )?;
            }
        }
        self.advance_after(&sub, expected.max(&today))?;
        Ok(json!({"id": sid}))
    }
    // Only rewind across a consecutive sequence of paid cycles. Unrelated
    // historical corrections must not move a manually revised schedule.
    pub fn reconcile(&self, sub: &J, affected: &[&str]) -> Result<()> {
        let s = Schedule::from(sub);
        if !s.valid || s.cycle == 5 {
            return Ok(());
        }
        let id = sub["id"].i();
        let paid: HashSet<_> = self
            .rows(
                "SELECT due_date FROM subscription_payment_records WHERE user_id=? AND \
                 subscription_id=? AND status='paid'",
                bind![self.uid, id],
            )?
            .into_iter()
            .map(|r| r["due_date"].text())
            .collect();
        let mut k = 0;
        for v in affected {
            let Some(day) = date(v).filter(|d| *d < s.due) else {
                continue;
            };
            for i in (-2400..0).rev() {
                let prev = s.at(s.due, s.anchor, i);
                if prev == day {
                    k = k.min(i);
                    break;
                }
                if prev < day || !paid.contains(&prev.to_string()) {
                    break;
                }
            }
        }
        while paid.contains(
            &s.checked_at(s.due, s.anchor, k)
                .ok_or_else(schedule_changed)?
                .to_string(),
        ) {
            k += 1;
            if k > 10000 {
                return Err(schedule_changed());
            }
        }
        let next = s
            .checked_at(s.due, s.anchor, k)
            .ok_or_else(schedule_changed)?;
        if !(1..=9999).contains(&next.year()) {
            return Err(schedule_changed());
        }
        let mut patch = json!({"next_payment": next.to_string()});
        if sub["manual_cycle_used_value_cycle_start"]
            != Schedule::from(&sub.clone().merge(patch.clone()))
                .window(self.today())
                .cycle_start
        {
            patch.extend_from(json!({
                "manual_cycle_used_value_main": 0,
                "manual_cycle_used_value_cycle_start": ""
            }))
        }
        self.save("subscriptions", id, &patch)?;
        Ok(())
    }
}
