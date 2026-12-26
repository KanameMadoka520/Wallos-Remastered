//! Subscription invariants shared by browser, mobile and MCP commands.
use crate::*;
pub const SUB_EDITABLE: &str = "name price currency_id next_payment start_date anchor_date cycle frequency notes url payment_method_id payer_user_id category_id payer_ids category_ids subscription_page_id replacement_subscription_id notify notify_days_before inactive exclude_from_stats auto_renew cancellation_date";
#[derive(Clone, Copy)]
pub struct Relation {
    pub list: &'static str,
    pub primary: &'static str,
    pub table: &'static str,
    pub column: &'static str,
    pub reference: &'static str,
}
pub const RELATIONS: [Relation; 2] = [
    Relation {
        list: "payer_ids",
        primary: "payer_user_id",
        table: "subscription_payers",
        column: "payer_id",
        reference: "household",
    },
    Relation {
        list: "category_ids",
        primary: "category_id",
        table: "subscription_categories",
        column: "category_id",
        reference: "categories",
    },
];
pub fn active_sub(state: &J) -> Result<&J> {
    let r = &state["subscription"];
    if r.is_null() {
        return Err(missing("Subscription"));
    }
    if r["lifecycle_status"] != "active" {
        return Err(fault(
            409,
            "in_recycle_bin",
            "Restore the subscription before editing.",
        ));
    }
    Ok(r)
}

pub fn present_sub(state: &J) -> J {
    let mut r = state["subscription"].omit("logo logo_variant detail_image");
    for k in ["name", "notes", "url"] {
        r[k] = decoded(r[k].s()).into()
    }
    r["price_rules"] = state["price_rules"].clone();
    r["version"] = version(state).into();
    r
}

pub fn paid_for_due(alias: &str) -> String {
    format!(
        "EXISTS (SELECT 1 FROM subscription_payment_records pr WHERE pr.user_id={alias}.user_id AND pr.subscription_id={alias}.id AND pr.due_date={alias}.next_payment AND pr.status='paid')"
    )
}

pub fn record_ids(rows: &[J]) -> Vec<i64> {
    rows.iter().map(|r| r["id"].i()).collect()
}

pub fn valid_targets(targets: &[J], max: usize) -> Result<Vec<i64>> {
    if targets.is_empty() || targets.len() > max {
        return Err(invalid("Invalid number of targets."));
    }
    let ids = record_ids(targets);
    let mut used = HashSet::new();
    if ids.iter().any(|id| *id < 1 || !used.insert(*id)) {
        return Err(invalid("Duplicate or invalid target."));
    }
    Ok(ids)
}

pub fn confirm_ids(ids: &[i64], confirm: &J) -> Result<()> {
    let mut a = ids.to_vec();
    let mut b = confirm.ids();
    a.sort_unstable();
    b.sort_unstable();
    if a != b {
        return Err(fault(
            400,
            "confirmation_mismatch",
            "Confirm every selected record.",
        ));
    }
    Ok(())
}

impl Unit<'_> {
    pub fn relations(&self, subs: &mut [J], ids: &str) -> Result<()> {
        if subs.is_empty() {
            return Ok(());
        }
        for rel in RELATIONS {
            let mut per = HashMap::<i64, Vec<i64>>::with_capacity(subs.len());
            for r in subs.iter() {
                let id = r[rel.primary].i();
                per.insert(r["id"].i(), if id > 0 { vec![id] } else { Vec::new() });
            }
            let sql = format!(
                "SELECT r.subscription_id,r.{0} AS ref_id FROM {1} r JOIN {2} ref ON \
                 ref.id=r.{0} AND ref.user_id=? WHERE r.subscription_id IN (SELECT value FROM \
                 json_each(?)) ORDER BY r.subscription_id,r.position,ref_id",
                rel.column, rel.table, rel.reference
            );
            let mut q = self.conn.prepare_cached(&sql)?;
            let mut pairs = q.query((self.uid, ids))?;
            while let Some(row) = pairs.next()? {
                let key = row.get::<_, i64>(0)?;
                let linked = row.get::<_, i64>(1)?;
                if let Some(selected) = per.get_mut(&key)
                    && !selected.contains(&linked)
                {
                    selected.push(linked)
                }
            }
            for sub in subs.iter_mut() {
                sub[rel.list] = per.remove(&sub["id"].i()).unwrap_or_default().into()
            }
        }
        Ok(())
    }
    // Never join the two many-to-many sets or the payment ledger in one SELECT.
    // A row must contribute exactly once to a date, amount and optimistic version.
    pub fn states(&self, mut subs: Vec<J>) -> Result<Vec<J>> {
        if subs.is_empty() {
            return Ok(vec![]);
        }
        let ids = record_ids(&subs);
        let mut lookup = HashMap::with_capacity(ids.len());
        for (i, s) in subs.iter_mut().enumerate() {
            if s["user_id"].i() != self.uid || ids[i] < 1 || lookup.insert(ids[i], i).is_some() {
                return Err(missing("Subscription"));
            }
            if s["anchor_date"].is_null() {
                s.take_key("anchor_date");
            }
        }
        let group = compact(&ids);
        self.relations(&mut subs, &group)?;
        let mut states: Vec<J> = subs
            .into_iter()
            .map(|s| {
                let mut v = json!({"price_rules": [], "payments": []});
                v["subscription"] = s;
                v
            })
            .collect();
        for (key, table, order) in [
            ("price_rules", "subscription_price_rules", "priority,id"),
            ("payments", "subscription_payment_records", "id"),
        ] {
            for child in self.rows(&format!("SELECT * FROM {table} WHERE user_id=? AND subscription_id IN (SELECT value FROM \
                                    json_each(?)) ORDER BY {order}"), bind![self.uid, group])? {
                if let Some(i) = lookup.get(&child["subscription_id"].i()) {
                    states[*i][key].as_array_mut().unwrap().push(child)
                }
            }
        }
        Ok(states)
    }

    pub fn state(&self, id: i64) -> Result<J> {
        self.states(vec![self.owned("subscriptions", id)?])?
            .pop()
            .ok_or_else(|| missing("Subscription"))
    }

    pub fn state_batch(&self, ids: &[i64]) -> Result<ById> {
        Ok(self
            .states(self.rows(
                "SELECT * FROM subscriptions WHERE user_id=? AND id IN (SELECT value FROM \
                 json_each(?))",
                bind![self.uid, compact(&ids)],
            )?)?
            .into_iter()
            .map(|s| (s["subscription"]["id"].i(), s))
            .collect())
    }

    pub fn list_page(&self, a: &J, upcoming: bool, summary: bool) -> Result<J> {
        let limit = a["limit"].or_num(50);
        let columns = if summary {
            "id,name,next_payment,anchor_date,start_date,cycle,frequency,auto_renew,inactive,lifecycle_status,currency_id,price"
        } else {
            "*"
        };
        let mut q = format!("SELECT {columns} FROM subscriptions WHERE user_id=? AND id>?");
        let mut args = bind![self.uid, a["after_id"].i()];
        let status = a["status"].or_text("active");
        if status != "all" {
            q.push_str(" AND lifecycle_status=?");
            args.push(status.into())
        }
        if !a["query"].is_null() {
            let field = a["query_field"].or_text("name");
            let mut parts = vec![];
            for col in ["name", "notes", "url"] {
                if field == "all" || field == col {
                    parts.push(format!("instr(lower({col}),lower(?))>0"));
                    args.push(stored(a["query"].s()).into())
                }
            }
            if parts.is_empty() {
                return Err(invalid("Invalid search field."));
            }
            q += &format!(" AND ({})", parts.join(" OR "));
        }
        for r in RELATIONS {
            if !a[r.primary].is_null() {
                q += &format!(
                    " AND ({}=? OR EXISTS (SELECT 1 FROM {} r WHERE r.subscription_id=subscriptions.id AND r.{}=?))",
                    r.primary, r.table, r.column
                );
                args.extend(bind![a[r.primary], a[r.primary]]);
            }
        }
        for k in [
            "subscription_page_id",
            "payment_method_id",
            "inactive",
            "auto_renew",
        ] {
            if !a[k].is_null() {
                q += &format!(" AND {k}=?");
                args.push(param(&a[k]))
            }
        }
        if let Some(s) = a["payment_status"].as_str() {
            q += &format!(" AND {}=?", paid_for_due("subscriptions"));
            args.extend(bind![s == "paid"])
        }
        if upcoming {
            q.push_str(" AND inactive=0 AND next_payment<=? AND next_payment<>''");
            args.push(
                (self.today() + days(a["days"].or_num(30)))
                    .to_string()
                    .into(),
            );
            if a["include_overdue"] == false {
                q.push_str(" AND next_payment>=?");
                args.push(self.today().to_string().into())
            }
        }
        args.push((limit + 1).into());
        Ok(page_result(
            "subscriptions",
            self.rows(&(q + " ORDER BY id LIMIT ?"), args)?,
            limit,
        ))
    }

    pub fn list_tool(&self, a: &J, upcoming: bool) -> Result<J> {
        let mut p = self.list_page(a, upcoming, false)?;
        if let J::Array(subs) = p.take_key("subscriptions") {
            p["subscriptions"] = J::Array(self.states(subs)?.iter().map(present_sub).collect())
        }
        Ok(p)
    }

    pub fn relation_ids(&self, r: Relation, changes: &J, old: &J) -> Result<Vec<i64>> {
        let original = old[r.list].ids();
        let mut ids = original.clone();
        if changes.has(r.list) {
            ids = changes[r.list].ids();
            if changes.has(r.primary) && ids.first().copied() != Some(changes[r.primary].i()) {
                return Err(invalid(
                    "Primary reference must match the first list entry.",
                ));
            }
        } else if changes.has(r.primary) {
            ids.insert(0, changes[r.primary].i())
        }
        let mut seen = HashSet::new();
        ids.retain(|v| seen.insert(*v));
        if ids.iter().any(|v| *v <= 0) {
            return Err(invalid("Invalid reference ID."));
        }
        if !(1..=100).contains(&ids.len()) {
            return Err(invalid("Select between 1 and 100 references."));
        }
        if self
            .val(
                &format!(
                    "SELECT count(*) FROM {} WHERE user_id=? AND id IN (SELECT value FROM \
                     json_each(?))",
                    r.reference
                ),
                bind![self.uid, compact(&ids)],
            )?
            .i()
            != ids.len() as i64
        {
            return Err(missing("Reference"));
        }
        if r.list == "category_ids" && ids.len() > 1 && ids != original {
            let fallback = uncategorized(&self.rows(
                "SELECT id,name FROM categories WHERE user_id=? ORDER BY id LIMIT 1",
                bind![self.uid],
            )?);
            ids.retain(|v| *v != fallback);
        }
        Ok(ids)
    }

    pub fn sync_relations(&self, id: i64, ids: &J) -> Result<()> {
        for r in RELATIONS {
            self.exec(
                &format!("DELETE FROM {} WHERE subscription_id=?", r.table),
                bind![id],
            )?;
            self.exec(
                &format!(
                    "INSERT INTO {}(subscription_id,{},position) SELECT ?,value,key FROM \
                     json_each(?)",
                    r.table, r.column
                ),
                bind![id, compact(&ids[r.list])],
            )?;
        }
        Ok(())
    }

    pub fn save_sub(&self, old: &J, data: &J) -> Result<i64> {
        let id = old["id"].i();
        let mut fields = data.pick(SUB_EDITABLE);
        if fields.fields().is_empty() || fields.fields().len() != data.fields().len() {
            return Err(invalid("Unsupported or empty subscription fields."));
        }
        if id > 0 && (old["user_id"].i() != self.uid || old["lifecycle_status"] != "active") {
            return Err(missing("Subscription"));
        }
        let mut ids = json!({});
        for r in RELATIONS {
            let vals = self.relation_ids(r, &fields, old)?;
            fields[r.primary] = vals[0].into();
            ids[r.list] = vals.into();
            fields.take_key(r.list);
        }
        for k in ["name", "notes", "url"] {
            if !fields[k].is_null() {
                if fields[k].s().contains('\0') {
                    return Err(invalid("Null bytes are forbidden."));
                }
                fields[k] = stored(fields[k].s()).into()
            }
        }
        if id == 0 {
            fields = json!({
                "notes": "",
                "url": "",
                "notify": 0,
                "notify_days_before": 0,
                "inactive": 0,
                "auto_renew": fields["cycle"].i()!=5,
                "exclude_from_stats": 0,
                "lifecycle_status": "active",
                "sort_order": self.next_order("subscriptions")?
            })
            .merge(fields)
        }
        if !fields["anchor_date"].s().is_empty() && date(fields["anchor_date"].s()).is_none() {
            return Err(invalid("Invalid billing anchor."));
        }
        if !fields["next_payment"].is_null()
            && old["next_payment"] != fields["next_payment"]
            && !fields.has("anchor_date")
        {
            fields["anchor_date"] = J::Null
        }
        let sub = old.clone().merge(fields.clone());
        if sub["name"].s().trim().is_empty() {
            return Err(invalid("Name cannot be blank."));
        }
        if sub["price"].is_null() || !(0.0..=1e9).contains(&sub["price"].f()) {
            return Err(invalid("Invalid price."));
        }
        for kind in ["currencies", "payment_methods", "subscription_pages"] {
            let k = ref_fields(kind)?.1;
            if kind != "currencies" && sub[k].is_null() {
                continue;
            }
            self.reference(kind, sub[k].i())?;
        }
        let start = sub["start_date"].s();
        let due = sub["next_payment"].s();
        if date(due).is_none() || !start.is_empty() && (date(start).is_none() || start > due) {
            return Err(invalid(
                "Invalid date range. start_date must not be after next_payment.",
            ));
        }
        if !sub["cancellation_date"].s().is_empty() && date(sub["cancellation_date"].s()).is_none()
        {
            return Err(invalid("Invalid cancellation date."));
        }
        let raw = decoded(sub["url"].s());
        if !raw.is_empty() && !web_url(&raw) && sub["url"] != old["url"] {
            let full = format!("https://{raw}");
            if !raw.contains('.') || raw.contains(':') || !web_url(&full) {
                return Err(invalid("Use an HTTP(S) URL without embedded credentials."));
            }
            fields["url"] = stored(&full).into()
        }
        let rid = sub["replacement_subscription_id"].i();
        if rid != 0
            && (self.owned("subscriptions", rid)?["lifecycle_status"] != "active"
                || rid == id
                || !sub["inactive"].yes())
        {
            return Err(invalid(
                "Replacement must be a different active owned subscription and requires inactive=true.",
            ));
        }
        if !Schedule::from(&sub).valid || sub["frequency"].i() > 10000 {
            return Err(invalid("Invalid billing interval."));
        }
        if sub["cycle"].i() == 5 && sub["auto_renew"].yes() {
            return Err(invalid("One-time subscriptions require auto_renew=false."));
        }
        let id = self.save("subscriptions", id, &fields)?;
        self.sync_relations(id, &ids)?;
        Ok(id)
    }

    pub fn trash_sub(&self, sub: &J, trash: bool) -> Result<()> {
        let id = sub["id"].i();
        if sub["user_id"].i() != self.uid {
            return Err(missing("Subscription"));
        }
        if trash {
            if sub["lifecycle_status"] != "active" {
                return Err(fault(
                    409,
                    "invalid_state",
                    "Subscription is already in the recycle bin.",
                ));
            }
            let local = self.now.datetime();
            self.save(
                "subscriptions",
                id,
                &json!({
                    "lifecycle_status": "trashed",
                    "trashed_at": local.strftime("%F %T").to_string(),
                    "scheduled_delete_at": (local+days(180)).strftime("%F %T").to_string()
                }),
            )?;
            self.exec(
                "UPDATE subscriptions SET replacement_subscription_id=NULL WHERE user_id=? AND \
                 replacement_subscription_id=?",
                bind![self.uid, id],
            )?;
        } else {
            if sub["lifecycle_status"] != "trashed" {
                return Err(fault(
                    409,
                    "invalid_state",
                    "Subscription is not in the recycle bin.",
                ));
            }
            self.save(
                "subscriptions",
                id,
                &json!({
                    "lifecycle_status": "active",
                    "trashed_at": "",
                    "scheduled_delete_at": ""
                }),
            )?;
        }
        Ok(())
    }

    pub fn set_rules(&self, sub: &J, entries: &[J]) -> Result<()> {
        let id = sub["id"].i();
        if id < 1 || sub["user_id"].i() != self.uid {
            return Err(missing("Subscription"));
        }
        if entries.len() > 100 {
            return Err(invalid("Too many price rules."));
        }
        self.exec(
            "DELETE FROM subscription_price_rules WHERE subscription_id=? AND user_id=?",
            bind![id, self.uid],
        )?;
        for (i, r) in entries.iter().enumerate() {
            let mut start = r["start_date"].s().trim();
            let mut end = r["end_date"].s().trim();
            let mut cycles = r["max_cycles"].i();
            let currency = r["currency_id"].or_num(sub["currency_id"].i());
            let price = r["price"].f();
            self.reference("currencies", currency)?;
            if !(price > 0. && price <= 1e9)
                || !start.is_empty() && date(start).is_none()
                || !end.is_empty() && (date(end).is_none() || end < start)
            {
                return Err(invalid("Invalid price rule amount or dates."));
            }
            match r["rule_type"].s() {
                "one_time" => {
                    if start.is_empty() {
                        return Err(invalid("One-time price rules require a date."));
                    }
                    end = "";
                    cycles = 0
                }
                "date_range" => {
                    if start.is_empty() && end.is_empty() {
                        return Err(invalid("Select a start or end date."));
                    }
                    cycles = 0
                }
                "first_n_cycles" => {
                    if !(1..=10000).contains(&cycles) {
                        return Err(invalid("Invalid number of cycles."));
                    }
                    start = "";
                    end = ""
                }
                _ => return Err(invalid("Invalid price rule type.")),
            }
            self.save(
                "subscription_price_rules",
                0,
                &json!({
                    "subscription_id": id,
                    "rule_type": r["rule_type"],
                    "price": price,
                    "currency_id": currency,
                    "start_date": start,
                    "end_date": end,
                    "max_cycles": cycles,
                    "note": r["note"].s().trim(),
                    "priority": i+1,
                    "enabled": r["enabled"].or_num(1)==1
                }),
            )?;
        }
        Ok(())
    }

    pub fn copy_sub(&self, data: &J) -> Result<i64> {
        self.save_sub(&data.pick("category_ids"), data)
    }

    pub fn clone_sub(&self, state: &J, name: &str) -> Result<i64> {
        let mut data = active_sub(state)?.pick(SUB_EDITABLE);
        for k in ["url", "notes"] {
            data[k] = decoded(data[k].s()).into()
        }
        data["name"] = name.into();
        let id = self.copy_sub(&data)?;
        self.set_rules(
            &self.owned("subscriptions", id)?,
            state["price_rules"].items(),
        )?;
        Ok(id)
    }

    pub fn bulk_subs(&self, name: &str, a: &J, key_id: i64) -> Result<J> {
        let targets = a["targets"].items();
        let ids = valid_targets(targets, 100)?;
        if name == "subscriptions_bulk_trash" {
            confirm_ids(&ids, &a["confirm_ids"])?;
        }
        let before = self.state_batch(&ids)?;
        let mut positions = Vec::new();
        for (target, id) in targets.iter().zip(&ids) {
            let state = before.get(id).ok_or_else(|| missing("Subscription"))?;
            state.check(&target["expected_version"])?;
            if name != "subscriptions_bulk_restore" {
                active_sub(state)?;
            }
            positions.push(state["subscription"]["sort_order"].i());
        }
        positions.sort_unstable();
        for (&id, order) in ids.iter().zip(positions) {
            let sub = &before[&id]["subscription"];
            match name {
                "subscriptions_bulk_trash" | "subscriptions_bulk_restore" => {
                    self.trash_sub(sub, name == "subscriptions_bulk_trash")?
                }
                "subscriptions_bulk_update" => {
                    self.save_sub(sub, &a["changes"])?;
                }
                "subscriptions_reorder" => {
                    self.save("subscriptions", id, &json!({"sort_order": order}))?;
                }
                _ => return Err(invalid("Invalid batch operation.")),
            }
        }
        let after = self.state_batch(&ids)?;
        let action = format!("{}wallos_{name}", if key_id == 0 { "browser." } else { "" });
        let mut out = Vec::new();
        for (target, id) in targets.iter().zip(&ids) {
            let r = present_sub(after.get(id).ok_or_else(|| missing("Subscription"))?);
            self.audit(
                key_id,
                &action,
                &a.clone().merge(target.clone()),
                "committed",
                &json!({"subscription": r}),
            )?;
            out.push(r)
        }
        Ok(json!({"subscriptions": out, "count": out.len(), "atomic": true}))
    }

    pub fn sub_tool(&self, name: &str, a: &J, key_id: i64) -> Result<J> {
        let mut id = a["id"].i();
        match name {
            "subscriptions_list" | "subscriptions_upcoming" => {
                return self.list_tool(a, name == "subscriptions_upcoming");
            }
            "subscriptions_create" => id = self.save_sub(&J::Null, &a["data"])?,
            "subscriptions_bulk_update"
            | "subscriptions_bulk_trash"
            | "subscriptions_bulk_restore"
            | "subscriptions_reorder" => return self.bulk_subs(name, a, key_id),
            _ => {
                let state = self.state(id)?;
                if name == "subscriptions_get" {
                    return Ok(json!({"subscription": present_sub(&state)}));
                }
                state.check(&a["expected_version"])?;
                match name {
                    "subscriptions_update" => {
                        self.save_sub(active_sub(&state)?, &a["changes"])?;
                    }
                    "subscriptions_trash" => {
                        confirm(id, &a["confirm_id"])?;
                        self.trash_sub(&state["subscription"], true)?;
                    }
                    "subscriptions_restore" => self.trash_sub(&state["subscription"], false)?,
                    "subscriptions_clone" => id = self.clone_sub(&state, a["name"].s())?,
                    "price_rules_set" => self.set_rules(active_sub(&state)?, a["rules"].items())?,
                    "subscriptions_usage_set" => {
                        let start = if a["used_value"].is_null() {
                            String::new()
                        } else {
                            let win = Schedule::from(active_sub(&state)?).window(self.today());
                            if win.cycle_start.is_empty() {
                                return Err(invalid("No current billing cycle."));
                            }
                            win.cycle_start
                        };
                        self.save(
                            "subscriptions",
                            id,
                            &json!({
                                "manual_cycle_used_value_main": a["used_value"],
                                "manual_cycle_used_value_cycle_start": start
                            }),
                        )?;
                    }
                    _ => return Err(invalid("Unknown tool.")),
                }
            }
        }
        Ok(json!({"subscription": present_sub(&self.state(id)?)}))
    }
}
