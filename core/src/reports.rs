//! Financial projections and daily agenda shared by HTML, mobile and MCP.
use crate::*;
pub fn cycle_value(sub: &J, w: &Window, price: &J, current: &J) -> J {
    if !w.available {
        return json!({"available": false, "window": w});
    }
    let ledger = !current.is_null();
    let (main, original, code) = if ledger {
        (
            current["amount_main_snapshot"].f(),
            current["amount_original"].f(),
            current["currency_code_snapshot"].s(),
        )
    } else {
        (
            price["amount_main"].f(),
            price["amount_original"].f(),
            price["currency_code"].s(),
        )
    };
    let (main, original) = (rounded(main, 2), rounded(original, 2));
    let part = rounded(w.remaining_days as f64 / w.total_days.max(1) as f64, 6);
    let used = if sub["manual_cycle_used_value_cycle_start"] == w.cycle_start {
        rounded(sub["manual_cycle_used_value_main"].f(), 2)
            .max(0.)
            .min(main)
    } else {
        0.
    };
    let remaining = rounded(main * part, 2).min(rounded(main - used, 2));
    let mut orig = rounded(original * part, 2);
    if main > 0. && used > 0. {
        orig = orig.min(rounded(original * (main - used) / main, 2))
    }
    json!({
        "available": true,
        "window": w,
        "manual_used_value_main": used,
        "remaining_value_main": remaining,
        "remaining_value_original": orig,
        "currency_code": code,
        "current_cycle_value_main": main,
        "current_cycle_value_original": original,
        "from_ledger": ledger
    })
}

impl Unit<'_> {
    pub fn usage(&self, id: i64) -> Result<J> {
        let sub = self.owned("subscriptions", id)?;
        let w = Schedule::from(&sub).window(self.today());
        let paid = self.one(
            "SELECT * FROM subscription_payment_records WHERE user_id=? AND \
             subscription_id=? AND status='paid' AND due_date=? ORDER BY paid_at DESC,id DESC \
             LIMIT 1",
            bind![self.uid, id, w.cycle_start],
        )?;
        Ok(cycle_value(
            &sub,
            &w,
            &self.price(&sub, &w.cycle_start)?,
            &paid,
        ))
    }

    pub fn calendar_page(&self, a: &J) -> Result<J> {
        let mut events = self
            .calendar(a["month"].s(), &Filter::default())?
            .events(a["after_id"].i());
        events.sort_by(|x, y| {
            x["id"]
                .i()
                .cmp(&y["id"].i())
                .then_with(|| compare_events(x, y))
        });
        let mut n = a["limit"].or_num(50).max(1) as usize;
        let mut cursor = J::Null;
        while n < events.len() && events[n]["id"] == events[n - 1]["id"] {
            n += 1
        }
        if n < events.len() {
            events.truncate(n);
            cursor = events[n - 1]["id"].clone()
        }
        events.sort_by(compare_events);
        Ok(json!({
            "month": a["month"],
            "events": events,
            "next_after_id": cursor,
            "timezone": self.now.time_zone().iana_name().unwrap_or("UTC")
        }))
    }

    pub fn agenda(&self, a: &J) -> Result<J> {
        let (mut start, end) = (
            date(a["from"].s()).ok_or_else(|| invalid("Invalid date."))?,
            date(a["to"].s()).ok_or_else(|| invalid("Invalid date."))?,
        );
        if end < start || day_distance(end, start) > 92 || end.year() == 9999 {
            return Err(invalid("Choose a range of up to 93 days."));
        }
        let paired = a.has("after_date");
        if paired == a["after_id"].is_null() {
            return Err(invalid("Pass both cursor fields."));
        }
        if paired {
            start = date(a["after_date"].s())
                .filter(|d| *d >= start && *d <= end)
                .ok_or_else(|| invalid("Cursor outside the selected range."))?
        }
        let n = a["limit"].or_num(50).max(1) as usize;
        let mut page = json!({
            "next_after_date": null,
            "next_after_id": null,
            "timezone": self.now.time_zone().iana_name().unwrap_or("UTC"),
            "main_currency": self.budget()?["main_currency"]
        });
        let mut events: Vec<J> = vec![];
        'pages: while start <= end {
            let next = start
                .saturating_add(days(14))
                .min(end.saturating_add(days(1)));
            let mut batch = self
                .calendar_range(&Filter::default(), start, next, 3)?
                .events(0);
            batch.sort_by(compare_events);
            for e in batch {
                if paired && e["date"] == a["after_date"] && e["id"].i() <= a["after_id"].i() {
                    continue;
                }
                if events.len() == n {
                    page["next_after_date"] = events[n - 1]["date"].clone();
                    page["next_after_id"] = events[n - 1]["id"].clone();
                    break 'pages;
                }
                events.push(e)
            }
            start = next;
        }
        page["events"] = events.into();
        Ok(page)
    }

    pub fn breakdown(&self, group: &str, f: &Filter) -> Result<J> {
        let kind = match group {
            "category" => "categories",
            "payer" => "household",
            "payment_method" => "payment_methods",
            "subscription_page" => "subscription_pages",
            _ => return Err(invalid("Unknown grouping.")),
        };
        let mut subs = self.read_subs(f, false, false)?;
        let ids = compact(&record_ids(&subs));
        self.relations(&mut subs, &ids)?;
        let pricing = self.pricing(&ids)?;
        let mut names = HashMap::new();
        for r in self.rows(
            &format!("SELECT id,name FROM {kind} WHERE user_id=?"),
            bind![self.uid],
        )? {
            names.insert(
                r["id"].i(),
                if kind == "subscription_pages" {
                    r["name"].text()
                } else {
                    decoded(r["name"].s())
                },
            );
        }
        let mut amounts = BTreeMap::<i64, f64>::new();
        let mut total = 0.;
        let scalar = ref_fields(kind)?.1;
        for sub in subs {
            if sub["inactive"].yes() || sub["exclude_from_stats"].yes() || sub["cycle"].i() == 5 {
                continue;
            }
            let mut refs = match group {
                "category" => sub["category_ids"].ids(),
                "payer" => sub["payer_ids"].ids(),
                _ => vec![sub[scalar].i()],
            };
            if refs.is_empty() {
                refs.push(0)
            }
            let price = pricing.at(&sub, &Schedule::from(&sub), sub["next_payment"].s());
            let cost = month_value(&sub, price["amount_main"].f()) * f.share(&sub);
            total += cost;
            for &id in &refs {
                *amounts.entry(id).or_default() += cost / refs.len() as f64
            }
        }
        let mut groups = amounts
            .into_iter()
            .map(|(id, amount)| {
                json!({
                    "id": id,
                    "name": names.remove(&id).unwrap_or_default(),
                    "amount_main": rounded(amount,2)
                })
            })
            .collect::<Vec<_>>();
        groups.sort_by(|a, b| {
            b["amount_main"]
                .f()
                .total_cmp(&a["amount_main"].f())
                .then(a["id"].i().cmp(&b["id"].i()))
        });
        Ok(json!({
            "group_by": group,
            "main_currency": self.budget()?["main_currency"],
            "monthly_total": rounded(total,2),
            "groups": groups
        }))
    }

    pub fn report_tool(&self, name: &str, a: &J) -> Result<J> {
        let id = a["id"].i();
        match name {
            "calendar_month" => self.calendar_page(a),
            "calendar_agenda" => self.agenda(a),
            "subscriptions_usage_get" => self.usage(id),
            "price_preview" => self.price(&self.owned("subscriptions", id)?, a["date"].s()),
            "subscriptions_find_duplicates" => {
                let mut groups = HashMap::<String, (String, Vec<i64>)>::new();
                for r in self.rows("SELECT id,name FROM subscriptions WHERE user_id=? AND lifecycle_status='active' \
                                    ORDER BY id", bind![self.uid])? {
                    let name = decoded(r["name"].s());
                    let k = name
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase();
                    let e = groups.entry(k).or_default();
                    e.0 = name;
                    e.1.push(r["id"].i());
                }
                let mut out = groups
                    .into_values()
                    .filter(|(_, ids)| ids.len() > 1 && ids[0] > a["after_id"].i())
                    .map(|(name, ids)| json!({"id": ids[0], "name": name, "ids": ids}))
                    .collect::<Vec<_>>();
                out.sort_by_key(|r| r["id"].i());
                Ok(page_result("groups", out, a["limit"].or_num(50)))
            }
            "statistics_breakdown" => self.breakdown(a["group_by"].s(), &Filter::default()),
            "budgets_progress" => {
                Ok(self.budget_report(&self.analytics(&Filter::default(), Analysis::Budget)?))
            }
            "statistics_summary" => Ok(cost_insights(
                self.today(),
                &self.analytics(&Filter::default(), Analysis::Projection)?,
            )),
            "statistics_forecast" => {
                let stats = self.analytics(&Filter::default(), Analysis::Projection)?;
                let m = month_start(self.today());
                let months = (1..=a["months"].or_num(12))
                    .map(|i| {
                        let k = month_key(shift_month(m, i));
                        json!({"month": k, "amount_main": rounded(stats.forecast(&k),2)})
                    })
                    .collect::<Vec<_>>();
                Ok(json!({"months": months, "main_currency": stats.main()}))
            }
            _ => Err(invalid("Unsupported report.")),
        }
    }
}
