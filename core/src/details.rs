use crate::*;
impl Page<'_> {
    pub fn sub_details(&self, u: &Unit, id: i64) -> Result<J> {
        let state = u.state(id)?;
        let sub = active_sub(&state)?;
        if self.privacy() {
            return Ok(self.masked(sub));
        }
        let mut r = sub.clone().merge(present_sub(&state));
        r["subscription_page_id"] = sub["subscription_page_id"].i().into();
        let urls = sub["detail_image_urls"].parse_or(J::Null);
        r["detail_image_urls"] = J::Array(
            urls.items()
                .iter()
                .filter(|v| web_url(v.s()))
                .cloned()
                .collect(),
        );
        let images: Vec<_> = u
            .rows(
                "SELECT * FROM subscription_uploaded_images WHERE user_id=? AND \
                 subscription_id=? ORDER BY sort_order,upload_sequence,id",
                bind![u.uid, id],
            )?
            .iter()
            .map(|img| self.image_data(img))
            .collect();
        if let Some(first) = images.first() {
            r["detail_image"] = first["access_url"].clone()
        }
        r["uploaded_images"] = J::Array(images);
        r["payment_records"] = J::Array(
            u.rows(
                "SELECT * FROM subscription_payment_records WHERE user_id=? AND \
                 subscription_id=? ORDER BY paid_at DESC,id DESC LIMIT 12",
                bind![u.uid, id],
            )?
            .into_iter()
            .map(present_payment)
            .collect(),
        );
        r["remaining_value"] = u.usage(id)?;
        let undo = u.latest_paid(id)?;
        r["due_paid"] = u.paid(id, sub["next_payment"].s())?.into();
        r["undo_payment_id"] = undo["payment_id"].i().into();
        r["undo_due_date"] = undo["due_date"].clone();
        let w = Schedule::from(sub).window(u.today());
        if w.available {
            r["cycle_progress"] = w.progress.into()
        }
        r["notes_html"] = notes_html(r["notes"].s()).into();
        if self.path == "endpoints/subscription/getcalendar" {
            r["payer_user"] = rel_names(&u.lookup("household")?, &sub["payer_ids"]).into();
            r["category"] = rel_names(&u.lookup("categories")?, &sub["category_ids"]).into();
            r["payment_method"] =
                lookup(&u.lookup("payment_methods")?, sub["payment_method_id"].i())["name"].clone();
            r["currency"] =
                lookup(&u.lookup("currencies")?, sub["currency_id"].i())["symbol"].clone();
            r["price"] = format!("{:.2}", sub["price"].f()).into();
        }
        Ok(r)
    }
}

#[derive(Default)]
struct Sums {
    main: f64,
    original: f64,
    code: String,
    unavailable: bool,
    mixed: bool,
}

impl Sums {
    fn add(&mut self, v: &J) {
        self.main += v
            .get("amount_main_snapshot")
            .unwrap_or(&v["amount_main"])
            .f();
        self.unavailable |= v["main_currency_conversion_available"] == false;
        let code = v
            .get("currency_code_snapshot")
            .unwrap_or(&v["currency_code"])
            .s();
        if !code.is_empty() {
            if self.code.is_empty() {
                self.code = code.into()
            }
            self.mixed |= self.code != code;
            self.original += v["amount_original"].f()
        }
    }

    fn put(&self, r: &mut J, k: &str) {
        r[k] = rounded(self.main, 2).into();
        r[format!("{k}_main_currency_available")] = (!self.unavailable).into();
        r[format!("{k}_original")] = json!({
            "available": !self.code.is_empty()&&!self.mixed,
            "amount": rounded(self.original,2),
            "currency_code": self.code,
            "mixed_currency": self.mixed
        })
    }
}

impl Unit<'_> {
    pub fn lookup(&self, kind: &str) -> Result<ById> {
        if !REF_KINDS.contains(&kind) {
            return Err(invalid("Invalid reference type."));
        }
        let mut rows = self.rows(
            &format!("SELECT * FROM {kind} WHERE user_id=? ORDER BY id"),
            bind![self.uid],
        )?;
        for r in &mut rows {
            if kind != "subscription_pages" {
                r["name"] = decoded(r["name"].s()).into()
            }
            if !r["symbol"].is_null() {
                r["symbol"] = decoded(r["symbol"].s()).into()
            }
        }
        Ok(by_id(rows))
    }

    pub fn payment_history(&self, id: i64, a: &J) -> Result<J> {
        let sub = self.owned("subscriptions", id)?;
        if sub["lifecycle_status"] != "active" {
            return Err(missing("Subscription"));
        }
        let pricing = self.pricing(&compact(&[id]))?;
        let user = self.one(
            "SELECT main_currency,language FROM user WHERE id=?",
            bind![self.uid],
        )?;
        let main = lookup(&pricing.rates, user["main_currency"].i())["code"].s();
        let lang = user["language"].s();
        let sch = Schedule::from(&sub);
        let rows = self.rows(
            "SELECT * FROM subscription_payment_records WHERE user_id=? AND \
             subscription_id=? ORDER BY paid_at DESC,id DESC",
            bind![self.uid, id],
        )?;
        let today = self.today();
        let this = i64::from(today.year());
        let (mut min, mut max) = (this, this + 1);
        for v in [&sub["start_date"], &sub["next_payment"]]
            .into_iter()
            .chain(rows.iter().flat_map(|r| [&r["paid_at"], &r["due_date"]]))
        {
            if let Some(d) = date(v.s()) {
                let y = i64::from(d.year());
                min = min.min(y);
                max = max.max(y)
            }
        }
        let available: Vec<_> = (min..=max).rev().collect();
        let year = int_range(&a["year"].text(), min, max).unwrap_or(this);
        let months = match a["range"].i() {
            n @ (6 | 24 | 36) => n,
            _ => 12,
        };
        let mut sums: [[Sums; 3]; 12] = Default::default();
        let mut total = Sums::default();
        let mut actual = Sums::default();
        let mut expected = Sums::default();
        let mut projected = Sums::default();
        let mut paid = HashSet::new();
        let mut records = Vec::with_capacity(rows.len());
        for item in rows {
            let mut r = present_payment(item);
            let due = r["due_date"].or_text(r["paid_at"].s());
            let price = pricing.at(&sub, &sch, &due);
            r["rule_summary_current"] = rule_text(&price["matched_rule"], lang).into();
            r["expected_amount_main"] = price["amount_main"].clone();
            r["ledger_difference_main"] =
                rounded(r["amount_main_snapshot"].f() - price["amount_main"].f(), 2).into();
            r["note_html"] = notes_html(r["note"].s()).into();
            if r["status"] == "paid" {
                paid.insert(due);
                total.add(&r);
                if let Some(d) = date(r["paid_at"].s()) {
                    if i64::from(d.year()) == this {
                        actual.add(&r);
                        projected.add(&r)
                    }
                    if i64::from(d.year()) == year {
                        let s = &mut sums[(d.month() - 1) as usize];
                        s[0].add(&r);
                        s[2].add(&r)
                    }
                }
            }
            records.push(r);
        }
        let forecast = |from: Date, end: Date| {
            let mut list = vec![];
            if sub["inactive"].yes() {
                return list;
            }
            for due in sch.forecast(from, end, sub["auto_renew"].yes()) {
                if paid.contains(&due) {
                    continue;
                }
                let mut v = pricing.at(&sub, &sch, &due);
                v["due_date"] = due.into();
                v["main_currency_code"] = main.into();
                v["rule_summary"] = rule_text(&v["matched_rule"], lang).into();
                v["main_currency_conversion_available"] = payment_info(&json!({
                    "currency_code_snapshot": v["currency_code"],
                    "main_currency_code_snapshot": main,
                    "fx_rate_to_main_snapshot": v["fx_rate_to_main"]
                }))
                .1
                .into();
                list.push(v)
            }
            list
        };
        let this_year = forecast(today, month_date(this + 1, 1, 1));
        for item in &this_year {
            expected.add(item);
            projected.add(item)
        }
        if year >= this {
            let range = if year == this {
                this_year
            } else {
                forecast(month_date(year, 1, 1), month_date(year + 1, 1, 1))
            };
            for item in range {
                if let Some(d) = date(item["due_date"].s()) {
                    let s = &mut sums[(d.month() - 1) as usize];
                    s[1].add(&item);
                    s[2].add(&item)
                }
            }
        }
        let cash: Vec<_> = sums
            .into_iter()
            .enumerate()
            .map(|(m, s)| {
                let mut r = json!({"month_number": m+1});
                s[0].put(&mut r, "actual_total");
                s[1].put(&mut r, "predicted_total");
                s[2].put(&mut r, "total");
                r
            })
            .collect();
        let mut summary = json!({
            "record_count": records.len(),
            "current_year": this,
            "remaining_value": self.usage(id)?,
            "has_unavailable_exchange_snapshots": total.unavailable||projected.unavailable
        });
        total.put(&mut summary, "invested_total");
        actual.put(&mut summary, "actual_this_year_total");
        expected.put(&mut summary, "predicted_remaining_total");
        projected.put(&mut summary, "projected_total");
        let end = shift_month(month_start(today), months) + days(today.day().into());
        Ok(json!({
            "subscription": {
                "id": id,
                "name": decoded(sub["name"].s()),
                "next_payment": sub["next_payment"]
            },
            "filters": {
                "available_years": available,
                "selected_year": year,
                "selected_range_months": months
            },
            "summary": summary,
            "cashflow": cash,
            "forecast": forecast(today,end),
            "records": records
        }))
    }
}
