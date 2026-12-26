//! Compact, account-owned projections for agent clients.
use crate::*;
fn converted(mut price: J) -> J {
    if !positive_rate(price["fx_rate_to_main"].f()) {
        price["amount_main"] = J::Null
    }
    price
}

impl Unit<'_> {
    pub fn cancellations(&self, a: &J) -> Result<J> {
        let (start, end) = (a["from"].s(), a["to"].s());
        if start > end {
            return Err(invalid("Start date must not follow end date."));
        }
        let limit = a["limit"].or_num(50);
        let mut records = self.rows(
            "SELECT id,name,cast(cancellation_date AS TEXT) \
             cancellation_date,cast(next_payment AS TEXT) next_payment,auto_renew
             FROM subscriptions WHERE user_id=? AND id>? AND inactive=0 AND \
             lifecycle_status='active'
             AND cycle<>5 AND cancellation_date BETWEEN ? AND ? ORDER BY id LIMIT ?",
            bind![self.uid, a["after_id"].i(), start, end, limit + 1],
        )?;
        for r in &mut records {
            r["name"] = decoded(r["name"].s()).into()
        }
        Ok(page_result("reminders", records, limit))
    }

    pub fn set_links(&self, a: &J) -> Result<J> {
        let id = a["id"].i();
        let state = self.state(id)?;
        active_sub(&state)?;
        state.check(&a["expected_version"])?;
        let limit = self
            .val(
                "SELECT subscription_image_external_url_limit FROM admin",
                vec![],
            )?
            .or_num(10)
            .clamp(0, 50);
        let mut links = vec![];
        for item in a["urls"].items() {
            let s = item.s();
            let bad = || invalid("Use distinct HTTPS image links on the standard port.");
            let dest = url::Url::parse(s).map_err(|_| bad())?;
            if !web_url(s)
                || dest.scheme() != "https"
                || dest.fragment().is_some()
                || dest.port().is_some()
                || links.contains(&s)
            {
                return Err(bad());
            }
            if !public_host(&dest) {
                return Err(invalid("Use a public image host."));
            }
            links.push(s)
        }
        if links.len() as i64 > limit {
            return Err(invalid("Too many image links for this installation."));
        }
        self.save(
            "subscriptions",
            id,
            &json!({"detail_image_urls": compact(&links)}),
        )?;
        Ok(json!({"subscription": present_sub(&self.state(id)?), "links": links, "limit": limit}))
    }

    pub fn overview(&self, a: &J) -> Result<J> {
        let mut page = self.list_page(a, false, true)?;
        let pricing = self.pricing(&compact(&record_ids(page["subscriptions"].items())))?;
        if let J::Array(subs) = &mut page["subscriptions"] {
            for sub in subs {
                let price =
                    converted(pricing.at(sub, &Schedule::from(sub), sub["next_payment"].s()));
                *sub = sub
                    .pick("id next_payment cycle frequency auto_renew inactive lifecycle_status")
                    .merge(price.pick("amount_original currency_code amount_main"))
                    .merge(json!({"name": decoded(sub["name"].s())}));
            }
        }
        page["main_currency"] = self.budget()?["main_currency"].clone();
        Ok(page)
    }

    pub fn upcoming_schedule(&self, a: &J) -> Result<J> {
        let id = a["id"].i();
        let state = self.state(id)?;
        let sub = active_sub(&state)?;
        let s = Schedule::from(sub);
        if !s.valid || sub["inactive"].yes() {
            return Err(invalid(
                "Expected an enabled subscription with a valid billing cycle.",
            ));
        }
        let paid: HashSet<_> = state["payments"]
            .items()
            .iter()
            .filter(|r| r["status"] == "paid")
            .map(|r| r["due_date"].s())
            .collect();
        let rates = by_id(self.rows(
            "SELECT id,rate,code FROM currencies WHERE user_id=?",
            bind![self.uid],
        )?);
        let mut out = vec![];
        for i in 0..a["count"].or_num(12) {
            let Some(d) = s.checked_at(s.due, s.anchor, i) else {
                break;
            };
            if !(1..=9999).contains(&d.year()) {
                break;
            }
            let due = d.to_string();
            let price = converted(price_at(
                sub,
                &s,
                state["price_rules"].items(),
                &due,
                &rates,
            ));
            out.push(
                price
                    .pick("amount_original currency_id currency_code amount_main")
                    .merge(json!({
                        "due_date": due,
                        "paid": paid.contains(due.as_str()),
                        "rule_id": price["matched_rule"]["id"]
                    })),
            );
            if s.cycle == 5 {
                break;
            }
        }
        Ok(json!({
            "subscription_id": id,
            "version": version(&state),
            "cycles": out,
            "cancellation_reminder": sub["cancellation_date"],
            "main_currency": self.budget()?["main_currency"],
            "auto_renew": sub["auto_renew"].yes(),
            "timezone": self.now.time_zone().iana_name().unwrap_or("UTC")
        }))
    }

    pub fn review(&self, a: &J) -> Result<J> {
        let n = a["limit"].or_num(50);
        let rows = self.rows(
            &format!("SELECT \
                      s.id,s.name,s.cycle,s.frequency,s.next_payment,s.anchor_date,s.start_date,s.cancellation_date,s.auto_renew,
                      c.rate,{} AS paid FROM subscriptions s LEFT JOIN currencies c ON \
                      c.user_id=s.user_id AND c.id=s.currency_id
                      WHERE s.user_id=? AND s.id>? AND s.inactive=0 AND s.lifecycle_status='active' \
                      ORDER BY s.id", paid_for_due("s")),
            bind![self.uid, a["after_id"].i()],
        )?;
        let today = self.today().to_string();
        let mut out = vec![];
        for s in rows {
            let due = s["next_payment"].s();
            let mut flags = Vec::new();
            let start = s["start_date"].s();
            if !Schedule::from(&s).valid
                || !start.trim().is_empty() && (date(start).is_none() || start > due)
            {
                flags.push("invalid_schedule")
            } else if s["cycle"].i() != 5 {
                if s["paid"].yes() {
                    flags.push("paid_without_renewal")
                } else if due < today.as_str() {
                    flags.push("past_due")
                }
            }
            if date(s["cancellation_date"].s()).is_some_and(|d| d < self.today()) {
                flags.push("past_cancellation_reminder")
            }
            if !positive_rate(s["rate"].f()) {
                flags.push("missing_rate")
            }
            if !flags.is_empty() {
                out.push(json!({
                    "id": s["id"],
                    "name": decoded(s["name"].s()),
                    "next_payment": due,
                    "reasons": flags
                }));
                if out.len() as i64 > n {
                    break;
                }
            }
        }
        Ok(page_result("checks", out, n).merge(json!({
            "today": today,
            "timezone": self.now.time_zone().iana_name().unwrap_or("UTC")
        })))
    }

    pub fn compare_payments(&self, a: &J) -> Result<J> {
        let first = month_date_str(a["baseline"].s())?;
        let second = month_date_str(a["month"].s())?;
        if first == second || first.year() == 9999 || second.year() == 9999 {
            return Err(invalid("Choose two different calendar months."));
        }
        let mut rows = self.rows(
            "SELECT p.currency_code_snapshot AS code,
 round(sum(CASE WHEN paid_at>=?1 AND paid_at<?2 THEN amount_original ELSE 0 \
             END),2) AS baseline,
 round(sum(CASE WHEN paid_at>=?3 AND paid_at<?4 THEN amount_original ELSE 0 \
             END),2) AS current
             FROM subscription_payment_records p JOIN subscriptions s ON \
             s.id=p.subscription_id AND s.user_id=p.user_id
             WHERE p.user_id=?5 AND p.status='paid' AND ((paid_at>=?1 AND paid_at<?2) OR \
             (paid_at>=?3 AND paid_at<?4))
             GROUP BY p.currency_code_snapshot ORDER BY code",
            bind![
                first.to_string(),
                shift_month(first, 1).to_string(),
                second.to_string(),
                shift_month(second, 1).to_string(),
                self.uid
            ],
        )?;
        for r in &mut rows {
            let (prev, cur) = (r["baseline"].f(), r["current"].f());
            r["difference"] = rounded(cur - prev, 2).into();
            r["percent_change"] = if prev > 0. {
                rounded((cur - prev) / prev * 100., 2).into()
            } else {
                J::Null
            };
        }
        Ok(a.clone().merge(json!({"amounts": rows})))
    }

    pub fn convert(&self, a: &J) -> Result<J> {
        let from = self.reference("currencies", a["from_currency_id"].i())?;
        let to = self.reference("currencies", a["to_currency_id"].i())?;
        if !positive_rate(from["rate"].f()) || !positive_rate(to["rate"].f()) {
            return Err(invalid("Missing exchange rate."));
        }
        let rate = to["rate"].f() / from["rate"].f();
        Ok(json!({
            "from": from["code"],
            "to": to["code"],
            "rate": rate,
            "amount": a["amount"],
            "converted": rounded(a["amount"].f()*rate,6),
            "last_refresh": self.val("SELECT max(date) FROM last_exchange_update WHERE user_id=?",bind![self.uid])?
        }))
    }

    pub fn cost_history(&self, a: &J) -> Result<J> {
        let n = a["limit"].or_num(50);
        let history = self.rows(
            "SELECT t.id,t.date,t.cost AS annual_original,t.currency AS currency_id,c.code,
             CASE WHEN cast(c.rate AS REAL)>0 THEN round(t.cost/cast(c.rate AS REAL),2) END \
             AS annual_main,
             CASE WHEN cast(c.rate AS REAL)>0 THEN round(t.cost/(12.0*cast(c.rate AS \
             REAL)),2) END AS monthly_main
             FROM total_yearly_cost t LEFT JOIN currencies c ON c.user_id=t.user_id AND \
             c.id=cast(t.currency AS INTEGER)
             WHERE t.user_id=? AND t.id>? ORDER BY t.id LIMIT ?",
            bind![self.uid, a["after_id"].i(), n + 1],
        )?;
        Ok(page_result("history", history, n).merge(self.budget()?.pick("main_currency")))
    }
}
