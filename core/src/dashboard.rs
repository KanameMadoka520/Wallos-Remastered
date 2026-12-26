//! Shared calculation for dashboard and statistics. Ledger, forecast and
//! custom periods use the same snapshot as the corresponding MCP requests.
use crate::*;
pub const PALETTE: [&str; 3] = ["#788bea", "#f4a261", "#35ae8a"];
#[derive(Default)]
pub struct Rollup {
    pub insights: J,
    pub current_actual: Vec<J>,
    pub current_forecast: Vec<J>,
    pub projection: BTreeMap<String, f64>,
    pub pending_savings: f64,
    pub highest: J,
    pub parts: [HashMap<i64, f64>; 3],
    pub monthly: f64,
    pub savings: f64,
    pub entries: Vec<J>,
    pub disabled: Vec<J>,
    pub actual: Vec<J>,
    pub projected: Vec<J>,
    pub overdue: Vec<J>,
    pub upcoming: Vec<J>,
    pub cancellations: Vec<J>,
    pub budget: J,
    pub code: String,
}

impl Rollup {
    // Transfer the existing collections into the page after the last metric
    // has been calculated. Re-serializing all payments would double the peak.
    pub fn into_sets(self) -> J {
        let mut sets = json!({});
        sets["currentActual"] = J::Array(self.current_actual);
        sets["currentForecast"] = J::Array(self.current_forecast);
        sets["subscriptions"] = J::Array(self.entries);
        sets["savings"] = J::Array(self.disabled);
        sets["actual"] = J::Array(self.actual);
        sets["forecast"] = J::Array(self.projected);
        sets
    }
}

impl Page<'_> {
    pub fn rollup(&self, u: &Unit, f: &Filter) -> Result<Rollup> {
        let view = if self.path == "stats" {
            Analysis::Statistics
        } else {
            Analysis::Dashboard
        };
        let mut stats = u.analytics(f, view)?;
        let today = u.today();
        let today_iso = today.to_string();
        let private = self.privacy();
        let custom = self.user["use_custom_period"].yes();
        let current = month_key(today);
        let year = &current[..4];
        let mut r = Rollup {
            budget: u.budget_report(&stats),
            code: stats.code().to_owned(),
            ..Default::default()
        };
        let matches_period = |day: &str| {
            if custom {
                day >= r.budget["period"]["from"].s() && day <= r.budget["period"]["to"].s()
            } else {
                day.starts_with(&current)
            }
        };
        if !private {
            if self.path == "stats" {
                r.insights = cost_insights(today, &stats)
            }
            r.projection = std::mem::take(&mut stats.projection);
            for item in stats.actual.iter().chain(stats.previous.iter()) {
                let share = stats.share(item.subscription);
                let payment = json!({
                    "paid_at": item.paid_at,
                    "due_date": item.due_date,
                    "subscription_name": decoded(&item.name),
                    "amount_main_snapshot": rounded(item.amount*share,2),
                    "main_currency_code_snapshot": r.code
                });
                if item.paid_at.starts_with(year) {
                    r.actual.push(payment.clone())
                }
                if matches_period(&item.paid_at) {
                    r.current_actual.push(payment)
                }
            }
        }
        let mut names = HashMap::new();
        for raw in &stats.subs {
            let mask;
            let sub = if private {
                mask = self.masked(raw);
                &mask
            } else {
                raw
            };
            let id = sub["id"].i();
            let due = sub["next_payment"].s();
            let name = decoded(sub["name"].s());
            let s = Schedule::from(sub);
            let price = if private {
                price_at(sub, &s, &[], due, &stats.pricing.rates)
            } else {
                stats.pricing.at(sub, &s, due)
            };
            let share = f.share(raw);
            let base = price_in_main(sub, &stats.pricing.rates, stats.main());
            let monthly = month_value(sub, base) * share;
            let disabled = sub["inactive"].yes();
            let once = sub["cycle"].i() == 5;
            let cancel = sub["cancellation_date"].s();
            if !disabled && !once {
                let display = if self.settings["convert_currency"].yes() {
                    money_code(price["amount_main"].f(), &r.code)
                } else {
                    money_code(price["amount_original"].f(), price["currency_code"].s())
                };
                let card = json!({
                    "name": name,
                    "id": id,
                    "logo": logo_url(&sub["logo"]),
                    "variant": logo_url(&sub["logo_variant"]),
                    "native": native_theme(sub),
                    "date": due,
                    "price": display
                });
                if cancel >= today_iso.as_str() {
                    r.cancellations
                        .push(card.clone().merge(json!({"date": cancel})))
                }
                if !sub["due_paid"].yes() {
                    if due >= today_iso.as_str() {
                        r.upcoming.push(card)
                    } else if !sub["auto_renew"].yes() {
                        r.overdue.push(card)
                    }
                }
            }
            if raw["exclude_from_stats"].yes() {
                continue;
            }
            let entry = json!({
                "id": id,
                "name": name,
                "currency_code": r.code,
                "billing_cycle": self.cycle_label(sub),
                "price_per_charge": rounded(base*share,2),
                "monthly_equivalent": rounded(monthly,2),
                "next_due": due
            });
            names.insert(id, name);
            if disabled {
                r.savings += monthly;
                r.disabled.push(entry);
                continue;
            }
            if once {
                continue;
            }
            r.monthly += monthly;
            if r.highest.is_null() || monthly > r.highest["monthly_equivalent"].f() {
                r.highest = entry.clone()
            }
            if cancel >= today_iso.as_str() {
                r.pending_savings += monthly
            }
            for (i, (ids, filter)) in [
                (raw["payer_ids"].ids(), &f.members),
                (raw["category_ids"].ids(), &f.categories),
                (vec![raw["payment_method_id"].i()], &f.methods),
            ]
            .into_iter()
            .enumerate()
            {
                for &id in &ids {
                    if filter.is_empty() {
                        *r.parts[i].entry(id).or_default() += monthly / ids.len() as f64
                    } else if filter.contains(&id) {
                        *r.parts[i].entry(id).or_default() += monthly
                    }
                }
            }
            r.entries.push(entry)
        }
        if private {
            for k in ["period", "month", "year"] {
                r.budget[k] = json!({
                    "actual": 0,
                    "forecast": rounded(r.monthly,2),
                    "expected": rounded(r.monthly,2)
                })
            }
        } else {
            let project = |id: i64, item: &Forecast| {
                json!({
                    "name": names.get(&id),
                    "next_due": item.date,
                    "total_amount": rounded(item.amount*stats.share(id),2),
                    "currency_code": r.code
                })
            };
            for (&id, items) in &stats.year {
                for item in items {
                    let out = project(id, item);
                    if matches_period(&item.date) {
                        r.current_forecast.push(out.clone())
                    }
                    r.projected.push(out);
                }
            }
            if custom {
                for (&id, items) in &stats.period {
                    for item in items {
                        r.current_forecast.push(project(id, item))
                    }
                }
            }
        }
        for rows in [&mut r.projected, &mut r.current_forecast] {
            rows.sort_by(|a, b| {
                a["next_due"]
                    .s()
                    .cmp(b["next_due"].s())
                    .then(a["name"].s().cmp(b["name"].s()))
            })
        }
        for rows in [&mut r.overdue, &mut r.upcoming, &mut r.cancellations] {
            rows.sort_by(|a, b| a["date"].s().cmp(b["date"].s()))
        }
        r.upcoming
            .truncate(match self.settings["upcoming_payments_limit"].i() {
                n @ (5 | 10 | 20) => n as usize,
                _ => 3,
            });
        Ok(r)
    }

    pub fn metric(&self, r: &Rollup, key: &str, value: impl Into<J>, format: &str, set: &str) -> J {
        let val = value.into();
        let title = self.t(key);
        let display = match format {
            "currency" => money_code(val.f(), &r.code),
            "percentage" => format!("{:.2}%", val.f()),
            _ => val.text(),
        };
        let kind = if format == "percentage" {
            "percent"
        } else {
            format
        };
        let mut payload = json!({
            "total": rounded(val.f(),2),
            "total_format": kind,
            "title": title,
            "formula": self.tf(&format!("{key}_explanation_formula"),&title),
            "currency_code": r.code,
            "summary_cards": [{"label": title, "format": kind, "value": val}],
            "items_ref": set
        });
        if key == "projected_yearly_spend" || key.starts_with("yearly_budget") {
            payload["item_groups"] = json!([
                {
                    "title": self.t("metric_explanation_group_actual_paid_history"),
                    "items_ref": "actual"
                },
                {
                    "title": self.t("metric_explanation_group_projected_remaining"),
                    "items_ref": "forecast"
                }
            ])
        }
        json!({
            "key": key,
            "title": title,
            "display": display,
            "details": !set.is_empty(),
            "payload": compact(&payload)
        })
    }

    pub fn budget_metrics(&self, r: &Rollup) -> Vec<J> {
        let custom = self.user["use_custom_period"].yes() && !self.privacy();
        let (month, due, paid) = if custom {
            (
                &r.budget["period"],
                "amount_due_this_period",
                "metric_explanation_actual_paid_total",
            )
        } else {
            (&r.budget["month"], "amount_due", "actual_paid_this_month")
        };
        let year = &r.budget["year"];
        let mut out = vec![
            self.metric(r, due, month["forecast"].f(), "currency", "currentForecast"),
            self.metric(r, paid, month["actual"].f(), "currency", "currentActual"),
            self.metric(
                r,
                "actual_paid_this_year",
                year["actual"].f(),
                "currency",
                "actual",
            ),
            self.metric(
                r,
                "projected_yearly_spend",
                year["expected"].f(),
                "currency",
                "forecast",
            ),
        ];
        if custom {
            for m in &mut out[..2] {
                m["subtitle"] = period_label(month).into()
            }
        }
        for k in ["month", "year", "period"] {
            let m = &r.budget[k];
            let limit = m["budget"].f();
            if !m["configured"].yes() || limit <= 0. {
                continue;
            }
            let (prefix, key, set, spent, subtitle) = match k {
                "year" => (
                    "yearly",
                    "yearly_budget",
                    "forecast",
                    m["expected"].f(),
                    String::new(),
                ),
                "period" => (
                    "period",
                    "period_amount_needed",
                    "currentForecast",
                    m["forecast"].f(),
                    period_label(m),
                ),
                _ => (
                    "monthly",
                    "monthly_budget",
                    "subscriptions",
                    r.monthly,
                    String::new(),
                ),
            };
            let price = if k == "period" { spent } else { limit };
            let remaining = limit - spent;
            let label = if remaining < 0. {
                "amount_over_budget"
            } else {
                "budget_remaining"
            };
            for mut metric in [
                self.metric(r, key, price, "currency", set),
                self.metric(
                    r,
                    &format!("{prefix}_budget_used"),
                    spent * 100. / limit,
                    "percentage",
                    set,
                ),
                self.metric(
                    r,
                    &format!("{prefix}_{label}"),
                    remaining.abs(),
                    "currency",
                    set,
                ),
            ] {
                metric["subtitle"] = json!(subtitle);
                out.push(metric)
            }
        }
        out
    }

    pub fn current_metrics(&self, r: &Rollup, stats: bool) -> Vec<J> {
        vec![
            self.metric(
                r,
                "active_subscriptions",
                r.entries.len(),
                "number",
                if stats { "" } else { "subscriptions" },
            ),
            self.metric(r, "monthly_cost", r.monthly, "currency", "subscriptions"),
            self.metric(
                r,
                "yearly_cost",
                r.monthly * 12.,
                "currency",
                "subscriptions",
            ),
        ]
    }

    pub fn savings_metrics(&self, r: &Rollup) -> Vec<J> {
        vec![
            self.metric(
                r,
                "inactive_subscriptions",
                r.disabled.len(),
                "number",
                "savings",
            ),
            self.metric(r, "monthly_savings", r.savings, "currency", "savings"),
            self.metric(r, "yearly_savings", r.savings * 12., "currency", "savings"),
        ]
    }

    pub fn dashboard(&self, v: &mut J) -> Result<()> {
        let (r, refs) = self.read(|u| {
            if !self.privacy() {
                v["recommendations"] = J::Array(u.rows(
                    "SELECT id,title,description,savings FROM ai_recommendations WHERE user_id=? \
                     ORDER BY id DESC",
                    bind![u.uid],
                )?)
            }
            Ok((self.rollup(u, &Filter::default())?, self.reference_view(u)?))
        })?;
        let group = self.group();
        let key = if group == "admin" {
            "administrator_user_group".to_owned()
        } else {
            format!("{group}_user_group")
        };
        v["group"] = group.into();
        v["groupName"] = self.t(&key).into();
        v["policy"] = if group == "trusted" {
            self.msg(
                "homepage_upload_policy_trusted_dynamic",
                &[self.admin["trusted_subscription_upload_limit"].clone()],
            )
        } else {
            self.t(&format!("homepage_upload_policy_{group}"))
        }
        .into();
        v["greeting"] = v["user"]["firstname"]
            .or_text(v["user"]["username"].s())
            .into();
        let mut cards = vec![];
        for (class, title, items) in [
            ("overdue", "overdue_renewals", &r.overdue),
            ("upcoming", "upcoming_payments", &r.upcoming),
            ("cancellation", "upcoming_cancellations", &r.cancellations),
        ] {
            if !items.is_empty() || class == "upcoming" {
                cards.push(json!({"class": class, "title": self.t(title), "items": items}))
            }
        }
        v["cards"] = J::Array(cards);
        v["lookups"] = self.lookups(&refs, r.entries.iter().chain(&r.disabled));
        let year = &r.budget["year"];
        v["metricGroups"] = json!([
            {
                "class": "budget",
                "title": self.t("your_budget"),
                "items": self.budget_metrics(&r)
            },
            {
                "class": "current",
                "title": self.t("your_subscriptions"),
                "items": self.current_metrics(&r,false)
            },
            {
                "class": "savings",
                "title": self.t("your_savings"),
                "items": self.savings_metrics(&r)
            }
        ]);
        v["segments"] = J::Array(self.budget_segments(year, &r.code));
        if year["configured"].yes() {
            v["yearly"] = money_code(year["budget"].f(), &r.code).into();
            v["projected"] = money_code(year["expected"].f(), &r.code).into()
        }
        v["metricSets"] = r.into_sets();
        Ok(())
    }

    fn budget_segments(&self, year: &J, code: &str) -> Vec<J> {
        let mut out = vec![];
        if !year["configured"].yes() {
            return out;
        }
        let scale = year["expected"].f().max(year["budget"].f()).max(1.);
        for (i, k) in ["actual", "forecast", "remaining"].into_iter().enumerate() {
            let amount = year[k].f();
            if amount <= 0. {
                continue;
            }
            let swatch = format!("background-color:{}", PALETTE[i]);
            let style = format!("{swatch};flex-grow:{:.5}", (amount / scale).max(0.01));
            out.push(json!({
                "style": style,
                "swatch": swatch,
                "label": self.t(["actual_paid_this_year","metric_explanation_projected_remaining_total","yearly_budget_remaining"][i]),
                "value": money_code(amount,code)
            }))
        }
        out
    }
}

pub fn period_label(m: &J) -> String {
    format!("{} – {}", m["from"].s(), m["to"].s())
}
