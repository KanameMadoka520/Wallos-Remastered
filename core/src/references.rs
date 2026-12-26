use crate::*;
pub const REF_KINDS: [&str; 5] = [
    "categories",
    "household",
    "currencies",
    "payment_methods",
    "subscription_pages",
];
pub fn ref_fields(kind: &str) -> Result<(&'static str, &'static str)> {
    Ok(match kind {
        "categories" => ("name", "category_id"),
        "household" => ("name email", "payer_user_id"),
        "currencies" => ("name symbol code rate", "currency_id"),
        "payment_methods" => ("name enabled", "payment_method_id"),
        "subscription_pages" => ("name color", "subscription_page_id"),
        _ => {
            return Err(fault(
                400,
                "read_only_dictionary",
                "Cycles and frequencies are read-only.",
            ));
        }
    })
}

pub fn valid_email(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 254
        && !s.contains(['\r', '\n', ' ', '\t'])
        && s.parse::<lettre::Address>().is_ok()
}

pub fn hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
}

pub fn positive_rate(n: f64) -> bool {
    n > 0. && n <= 1e15
}

pub fn uncategorized(rows: &[J]) -> i64 {
    let Some(first) = rows.iter().min_by_key(|r| r["id"].i()) else {
        return 0;
    };
    let name = decoded(first["name"].s()).trim().to_lowercase();
    if !name.is_empty()
        && (LANGUAGES
            .fields()
            .values()
            .any(|l| l["no_category"].s().to_lowercase() == name)
            || DEFAULTS.fields().values().any(|l| {
                l["categories"]
                    .items()
                    .iter()
                    .any(|c| c["key"] == "no_category" && c["name"].s().to_lowercase() == name)
            }))
    {
        return first["id"].i();
    }
    0
}

pub fn present_reference(kind: &str, r: J) -> J {
    let mut p = r.versioned();
    if kind != "subscription_pages" {
        for k in ["name", "symbol"] {
            if !p[k].is_null() {
                // The historic frequencies.name column has INTEGER affinity.
                // Expose its label as text after hashing the original row.
                p[k] = decoded(&p[k].text()).into()
            }
        }
    }
    p
}

pub fn page_result(label: &str, mut rows: Vec<J>, limit: i64) -> J {
    let mut next = J::Null;
    if rows.len() > limit as usize && limit > 0 {
        rows.truncate(limit as usize);
        next = rows.last().unwrap()["id"].clone();
    }
    let mut out = json!({"next_after_id": next});
    out[label] = rows.into();
    out
}

impl Unit<'_> {
    pub fn reference(&self, kind: &str, id: i64) -> Result<J> {
        ref_fields(kind)?;
        self.owned(kind, id)
    }

    pub fn budget(&self) -> Result<J> {
        self.must("Account", "SELECT \
                              main_currency,budget,yearly_budget,period_budget,budget_period_type,budget_period_anchor_date,budget_period_second_day,use_custom_period \
                              FROM user WHERE id=?", bind![self.uid])
    }

    pub fn next_order(&self, kind: &str) -> Result<i64> {
        Ok(self
            .val(
                &format!(
                    "SELECT coalesce(max(sort_order),0)+1 FROM {} WHERE user_id=?",
                    ident(kind)?
                ),
                bind![self.uid],
            )?
            .i())
    }

    pub fn save_ref(&self, kind: &str, id: i64, data: &J) -> Result<i64> {
        self.write_ref(kind, id, data, false)
    }

    pub fn write_ref(&self, kind: &str, id: i64, data: &J, importing: bool) -> Result<i64> {
        let mut fields = data.pick(ref_fields(kind)?.0);
        let name = data["name"].s().trim();
        if fields.fields().len() != data.fields().len() || name.is_empty() || name.contains('\0') {
            return Err(invalid("Unsupported or empty reference fields."));
        }
        let old = if id > 0 {
            self.reference(kind, id)?
        } else {
            J::Null
        };
        match kind {
            "subscription_pages" => {
                let n = name.split_whitespace().collect::<Vec<_>>().join(" ");
                if n.chars().count() > 40 {
                    return Err(invalid("Page name must fit 40 characters."));
                }
                if self.val("SELECT 1 FROM subscription_pages WHERE user_id=? AND id<>? AND name=? COLLATE \
                             NOCASE LIMIT 1", bind![self.uid, id, n])?.yes() {
                    return Err(fault(409, "duplicate_page", "This page already exists."));
                }
                fields["name"] = n.into();
                if let Some(color) = data.get("color") {
                    if !color.s().is_empty() && !hex_color(color.s()) {
                        return Err(invalid("Invalid color."));
                    }
                    fields["color"] = color.s().to_ascii_lowercase().into();
                }
                if id == 0 {
                    fields["sort_order"] = self.next_order(kind)?.into()
                } else {
                    fields["updated_at"] = self.now.timestamp().strftime("%F %T").to_string().into()
                }
            }
            "household" => {
                let email = fields["email"].s();
                if !email.is_empty() && !valid_email(email) {
                    return Err(invalid("Invalid household email."));
                }
            }
            "payment_methods" if id == 0 => {
                fields["icon"] = json!("images/uploads/icons/banktransfer.png")
            }
            "currencies" => {
                let code = fields["code"].s().trim().to_ascii_uppercase();
                if !(2..=12).contains(&code.len())
                    || !code.bytes().all(|c| c.is_ascii_alphanumeric())
                    || fields["symbol"].s().trim().is_empty()
                    || !positive_rate(fields["rate"].f())
                {
                    return Err(invalid("Currency requires code, symbol and positive rate."));
                }
                if !importing && !old["code"].s().eq_ignore_ascii_case(&code) {
                    if self.val("SELECT 1 FROM currencies WHERE user_id=? AND id<>? AND code=? COLLATE NOCASE \
                                 LIMIT 1", bind![self.uid, id, code])?.yes() {
                        return Err(fault(
                            409,
                            "duplicate_currency",
                            "Currency code already exists.",
                        ));
                    }
                    if id > 0 && self.ref_usage(kind, id)?["in_use"].yes() {
                        return Err(fault(
                            409,
                            "reference_in_use",
                            "Cannot change the code of a currency in use.",
                        ));
                    }
                }
                if id > 0 && self.budget()?["main_currency"].i() == id && fields["rate"].f() != 1. {
                    return Err(invalid("Main currency rate must be 1."));
                }
                fields["code"] = code.into();
                fields["rate"] = fields["rate"].text().into();
                fields["symbol"] = stored(fields["symbol"].s()).into();
            }
            _ => {}
        }
        if kind != "subscription_pages" {
            fields["name"] = stored(name).into()
        }
        self.save(kind, id, &fields)
    }

    pub fn ref_usage(&self, kind: &str, id: i64) -> Result<J> {
        self.reference(kind, id)?;
        let field = ref_fields(kind)?.1;
        let extra = match kind {
            "categories" => {
                " OR EXISTS (SELECT 1 FROM subscription_categories sc WHERE sc.subscription_id=s.id AND sc.category_id=?2)"
            }
            "household" => {
                " OR EXISTS (SELECT 1 FROM subscription_payers sp WHERE sp.subscription_id=s.id AND sp.payer_id=?2)"
            }
            _ => "",
        };
        let ids: Vec<i64> = self
            .rows(&format!("SELECT id FROM subscriptions s WHERE user_id=?1 AND (s.{field}=?2{extra}) ORDER \
                            BY id"), bind![self.uid, id])?
            .iter()
            .map(|r| r["id"].i())
            .collect();
        let payments = if matches!(kind, "payment_methods" | "currencies") {
            self.val(
                &format!(
                    "SELECT count(*) FROM subscription_payment_records WHERE user_id=? AND \
                     {field}=?"
                ),
                bind![self.uid, id],
            )?
            .i()
        } else {
            0
        };
        let rules = if kind == "currencies" {
            self.val(
                "SELECT count(*) FROM subscription_price_rules WHERE user_id=? AND \
                 currency_id=?",
                bind![self.uid, id],
            )?
            .i()
        } else {
            0
        };
        let main = kind == "currencies" && self.budget()?["main_currency"].i() == id;
        Ok(json!({
            "subscription_ids": ids,
            "payments": payments,
            "rules": rules,
            "main_currency": main,
            "in_use": main||!ids.is_empty()||payments+rules>0
        }))
    }

    pub fn delete_reference(&self, kind: &str, id: i64) -> Result<()> {
        if self.ref_usage(kind, id)?["in_use"].yes() {
            return Err(fault(
                409,
                "reference_in_use",
                "Reference is in use. Reassign dependent records first.",
            ));
        }
        if matches!(kind, "household" | "categories")
            && id
                == self
                    .val(
                        &format!("SELECT min(id) FROM {kind} WHERE user_id=?"),
                        bind![self.uid],
                    )?
                    .i()
        {
            return Err(fault(
                409,
                "reference_in_use",
                "The default reference must be retained.",
            ));
        }
        self.exec(
            &format!("DELETE FROM {} WHERE id=? AND user_id=?", ident(kind)?),
            bind![id, self.uid],
        )?;
        Ok(())
    }

    pub fn ref_tool(&self, name: &str, a: &J) -> Result<J> {
        let kind = a["kind"].s();
        let id = a["id"].i();
        if name == "references_list" {
            let mut args = bind![a["after_id"].i()];
            let mut q = format!("SELECT * FROM {} WHERE id>?", ident(kind)?);
            if !matches!(kind, "cycles" | "frequencies") {
                ref_fields(kind)?;
                q.push_str(" AND user_id=?");
                args.push(self.uid.into())
            }
            let limit = a["limit"].or_num(50);
            args.push((limit + 1).into());
            let rows = self
                .rows(&(q + " ORDER BY id LIMIT ?"), args)?
                .into_iter()
                .map(|r| present_reference(kind, r))
                .collect();
            return Ok(page_result("references", rows, limit));
        }
        if name == "references_usage" {
            return self.ref_usage(kind, id);
        }
        if id > 0 {
            self.reference(kind, id)?.check(&a["expected_version"])?
        }
        match name {
            "references_delete" => {
                confirm(id, &a["confirm_id"])?;
                self.delete_reference(kind, id)?;
                Ok(json!({"deleted_id": id}))
            }
            "references_save" => {
                let id = self.save_ref(kind, id, &a["data"])?;
                Ok(json!({"reference": present_reference(kind,self.reference(kind,id)?)}))
            }
            _ => Err(invalid("Unknown tool.")),
        }
    }
}

pub fn decimal(v: &J) -> Result<f64> {
    v.text()
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or_else(|| invalid("Invalid number."))
}

pub fn budget_values(a: &J) -> Result<J> {
    let mut out = json!({});
    for k in ["budget", "yearly_budget", "period_budget"] {
        if a.has(k) {
            let n = if a[k].text().trim().is_empty() {
                0.
            } else {
                decimal(&a[k])?
            };
            if !(0.0..=1e12).contains(&n) {
                return Err(invalid("Invalid budget."));
            }
            out[k] = rounded(n, 2).into()
        }
    }
    if a.has("budget_period_type") {
        let t = a["budget_period_type"].s();
        if !matches!(t, "weekly" | "fortnightly" | "semimonthly" | "monthly") {
            return Err(invalid("Invalid period."));
        }
        out["budget_period_type"] = t.into()
    }
    if a.has("budget_period_anchor_date") {
        if date(a["budget_period_anchor_date"].s()).is_none() {
            return Err(invalid("Invalid anchor date."));
        }
        out["budget_period_anchor_date"] = a["budget_period_anchor_date"].clone()
    }
    if a.has("budget_period_second_day") {
        out["budget_period_second_day"] =
            int_range(&a["budget_period_second_day"].text(), 1, 31)?.into()
    }
    if a.has("use_custom_period") {
        out["use_custom_period"] = i64::from(a["use_custom_period"].yes()).into()
    }
    if out.fields().is_empty() {
        return Err(invalid("Expected a budget."));
    }
    Ok(out)
}

impl Unit<'_> {
    pub fn reorder(&self, table: &str, ids: &[i64]) -> Result<()> {
        if ids.is_empty() || ids.len() > 5000 {
            return Err(invalid("Invalid list."));
        }
        let column = ident(if matches!(table, "payment_methods" | "categories") {
            "order"
        } else {
            "sort_order"
        })?;
        let grid = table == "subscriptions";
        let extra = if grid {
            " AND lifecycle_status='active'"
        } else {
            ""
        };
        let table = ident(table)?;
        let current = self.rows(
            &format!("SELECT id FROM {table} WHERE user_id=?{extra} ORDER BY {column},id"),
            bind![self.uid],
        )?;
        let selected: HashSet<_> = ids.iter().copied().collect();
        let mut ordered = if grid {
            Vec::with_capacity(current.len())
        } else {
            ids.to_vec()
        };
        let mut i = 0;
        for r in current {
            let id = r["id"].i();
            if selected.contains(&id) {
                if grid {
                    ordered.push(ids[i])
                }
                i += 1
            } else {
                ordered.push(id)
            }
        }
        if i != ids.len() {
            return Err(invalid("Invalid or duplicate identifiers."));
        }
        self.exec(
            &format!(
                "UPDATE {table} AS t SET {column}=seq.key+1 FROM json_each(?) AS seq WHERE \
                 t.id=seq.value AND t.user_id=? AND t.{column} IS NOT seq.key+1"
            ),
            bind![compact(&ordered), self.uid],
        )?;
        Ok(())
    }
}
