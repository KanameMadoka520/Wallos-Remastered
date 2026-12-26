//! One set of schedules feeds dashboard, budget, reports and agent forecasts.
//! The payment date determines spend. The due date suppresses projections.
use crate::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Analysis {
    Dashboard,
    Statistics,
    Budget,
    Projection,
    PeriodNotice,
}

pub struct Expense {
    pub subscription: i64,
    pub name: String,
    pub due_date: String,
    pub paid_at: String,
    pub amount: f64,
}

pub struct Forecast {
    pub date: String,
    pub amount: f64,
}

pub struct Stats {
    pub subs: Vec<J>,
    pub pricing: Pricing,
    pub budget: J,
    pub actual: Vec<Expense>,
    pub previous: Vec<Expense>,
    pub year: BTreeMap<i64, Vec<Forecast>>,
    pub period: BTreeMap<i64, Vec<Forecast>>,
    pub projection: BTreeMap<String, f64>,
    pub shares: HashMap<i64, f64>,
    pub period_amount: f64,
}

impl Stats {
    pub fn main(&self) -> i64 {
        self.budget["main_currency"].i()
    }

    pub fn share(&self, id: i64) -> f64 {
        self.shares.get(&id).copied().unwrap_or(1.)
    }

    pub fn code(&self) -> &str {
        self.pricing
            .rates
            .get(&self.main())
            .map(|r| r["code"].s())
            .unwrap_or_default()
    }

    pub fn forecast(&self, key: &str) -> f64 {
        self.projection.get(key).copied().unwrap_or_default()
    }
}

pub fn month_key(d: Date) -> String {
    d.strftime("%Y-%m").to_string()
}

impl Unit<'_> {
    pub fn analytics(&self, f: &Filter, view: Analysis) -> Result<Stats> {
        let include_all = matches!(view, Analysis::Dashboard | Analysis::Statistics);
        let project = matches!(view, Analysis::Statistics | Analysis::Projection);
        let history = include_all || view == Analysis::Budget;
        if f.members.len() > 1
            || f.categories.len() > 1
            || f.methods.len() > 1
            || !f.state.is_empty()
            || f.page != 0
            || !f.renewal.is_empty()
            || !f.paid.is_empty()
        {
            return Err(invalid("Invalid statistics filters."));
        }
        let filtered = !f.members.is_empty() || !f.categories.is_empty() || !f.methods.is_empty();
        let today = self.today();
        let budget = self.budget()?;
        let (start, finish) = period(today, &budget);
        if finish < today || day_distance(finish, today) > 31 {
            return Err(invalid("Invalid budget period."));
        }
        let year = today.strftime("%Y").to_string();
        let month = month_start(today);
        // Statistics uses the next twelve whole months. The dashboard and
        // budget only need this year plus any billing period crossing New Year.
        let end = if project {
            shift_month(month, 13)
        } else if view == Analysis::PeriodNotice {
            finish + days(1)
        } else {
            month_date(i64::from(today.year()) + 1, 1, 1).max(finish + days(1))
        };
        let next_month = shift_month(month, 1).to_string();
        let finish = finish.to_string();
        let mut subs = self.report_subs(f, include_all)?;
        if !include_all {
            subs.retain(|s| !s["exclude_from_stats"].yes())
        }
        let linked = compact(&record_ids(&subs));
        if include_all || filtered {
            self.relations(&mut subs, &linked)?;
        }
        let pricing = self.pricing(&linked)?;
        let shares: HashMap<_, _> = subs
            .iter()
            .filter(|s| !s["exclude_from_stats"].yes())
            .map(|s| (s["id"].i(), f.share(s)))
            .collect();
        let ids = if shares.len() == subs.len() {
            linked
        } else {
            compact(&shares.keys().copied().collect::<Vec<_>>())
        };
        let mut actual = vec![];
        let mut previous = vec![];
        if history {
            // Some older accounts have multiple rows for one currency code.
            // Prefer a payment's exact currency ID. For code-only historical
            // snapshots use a stable, positive fallback, never HashMap order.
            let mut rates: HashMap<&str, (i64, f64)> = HashMap::new();
            for (&id, currency) in &pricing.rates {
                let code = currency["code"].s();
                let rate = currency["rate"].f();
                if positive_rate(rate) && rates.get(code).is_none_or(|(key, _)| id < *key) {
                    rates.insert(code, (id, rate));
                }
            }
            let rate_for = |id, code: &str| {
                pricing
                    .rates
                    .get(&id)
                    .filter(|currency| currency["code"].s() == code)
                    .map(|currency| currency["rate"].f())
                    .filter(|&rate| positive_rate(rate))
                    .or_else(|| rates.get(code).map(|&(_, rate)| rate))
            };
            let main = pricing
                .rates
                .get(&budget["main_currency"].i())
                .map(|r| r["code"].s())
                .unwrap_or_default();
            let jan = format!("{year}-01-01");
            let since = jan.clone().min(start.to_string());
            let mut query = String::from(
                "SELECT p.subscription_id,p.due_date,p.paid_at,s.name,
                        p.amount_main_snapshot,p.main_currency_code_snapshot,
                        p.amount_original,p.currency_code_snapshot,p.currency_id
                 FROM subscription_payment_records p JOIN subscriptions s
                     ON s.id=p.subscription_id AND s.user_id=p.user_id
                 WHERE p.user_id=? AND p.status='paid' AND s.exclude_from_stats=0
                     AND p.paid_at>=? AND p.paid_at<=?",
            );
            let mut args = bind![self.uid, since, format!("{year}-12-31")];
            if filtered {
                query.push_str(" AND p.subscription_id IN (SELECT value FROM json_each(?))");
                args.push(ids.clone().into())
            }
            query.push_str(" ORDER BY p.paid_at DESC,p.id DESC");
            let mut statement = self.conn.prepare_cached(&query)?;
            let mut rows = statement.query(rusqlite::params_from_iter(args))?;
            while let Some(row) = rows.next()? {
                // Preserve the original main-currency snapshot. Conversion is
                // only necessary after an account changes its main currency.
                let saved: f64 = row.get(4)?;
                let code = row.get_ref(5)?.as_str().unwrap_or_default();
                let amount = if code.is_empty() || main.is_empty() || code == main {
                    saved
                } else {
                    let id = row.get::<_, i64>(8)?;
                    let original = row.get_ref(7)?.as_str().unwrap_or_default();
                    if let Some(rate) = rate_for(id, code) {
                        saved / rate
                    } else if let Some(rate) = rate_for(id, original) {
                        row.get::<_, f64>(6)? / rate
                    } else {
                        0.
                    }
                };
                let expense = Expense {
                    subscription: row.get(0)?,
                    due_date: row.get(1)?,
                    paid_at: row.get(2)?,
                    name: row.get(3)?,
                    amount,
                };
                if expense.paid_at < jan {
                    previous.push(expense)
                } else {
                    actual.push(expense)
                }
            }
        }
        let paid = self.paid_dates(&ids, today, end)?;
        let mut items = BTreeMap::<i64, Vec<Forecast>>::new();
        let mut period = BTreeMap::<i64, Vec<Forecast>>::new();
        let mut projection = BTreeMap::new();
        let mut period_amount = 0.;
        for r in &subs {
            let id = r["id"].i();
            let Some(share) = shares.get(&id) else {
                continue;
            };
            if r["inactive"].i() != 0 {
                continue;
            }
            let sch = Schedule::from(r);
            let mut raw = r["price"].f();
            if let Some(rate) = pricing
                .rates
                .get(&r["currency_id"].i())
                .map(|r| r["rate"].f())
                .filter(|x| *x > 0.)
            {
                raw /= rate
            }
            let rules = pricing.rules.get(&id);
            for day in sch.forecast(today, end, r["auto_renew"].yes()) {
                if paid.get(&id).is_some_and(|p| p.contains(&day)) {
                    continue;
                }
                // Match rules without allocating an entire JSON price object
                // per occurrence. Per-charge amounts round independently.
                let line = match rules {
                    Some(rules) => {
                        let price = matched_price_rule(&sch, rules, &day).unwrap_or(r);
                        let rate = pricing
                            .rates
                            .get(&price["currency_id"].i())
                            .map_or(0., |c| c["rate"].f());
                        main_charge(price["price"].f(), rate)
                    }
                    None => raw,
                };
                if day <= finish {
                    period_amount += line * share;
                    if include_all && !day.starts_with(&year) {
                        period.entry(id).or_default().push(Forecast {
                            date: day.clone(),
                            amount: line,
                        });
                    }
                }
                if project && day >= next_month && day.as_bytes().get(4) == Some(&b'-') {
                    *projection.entry(day[..7].to_string()).or_default() += line * share
                }
                if history && day.starts_with(&year) {
                    items.entry(id).or_default().push(Forecast {
                        date: day,
                        amount: rounded(line, 2),
                    });
                }
            }
        }
        Ok(Stats {
            subs,
            pricing,
            budget,
            actual,
            previous,
            year: items,
            period,
            projection,
            shares,
            period_amount: rounded(period_amount, 2),
        })
    }

    pub fn budget_report(&self, stats: &Stats) -> J {
        let b = &stats.budget;
        let today = self.today();
        let month = month_start(today);
        let end_month = (shift_month(month, 1) - days(1)).to_string();
        let (start, end) = period(today, b);
        let (start, end, month) = (start.to_string(), end.to_string(), month.to_string());
        let (mut year_actual, mut monthly, mut current, mut yearly_forecast, mut month_forecast) =
            (0., 0., 0., 0., 0.);
        for p in &stats.actual {
            let amount = p.amount * stats.share(p.subscription);
            let day = p.paid_at.as_str();
            year_actual += amount;
            if day >= month.as_str() && day <= end_month.as_str() {
                monthly += amount
            }
            if day >= start.as_str() && day <= end.as_str() {
                current += amount
            }
        }
        for p in &stats.previous {
            current += p.amount * stats.share(p.subscription)
        }
        for (id, rows) in &stats.year {
            for r in rows {
                let amount = r.amount * stats.share(*id);
                yearly_forecast += amount;
                if r.date <= end_month {
                    month_forecast += amount
                }
            }
        }
        let metrics = |key: &str, actual: f64, forecast: f64| {
            let budget = b[key].f();
            json!({
                "budget": budget,
                "actual": rounded(actual,2),
                "forecast": rounded(forecast,2),
                "expected": rounded(actual+forecast,2),
                "remaining": rounded(budget-actual-forecast,2),
                "configured": budget>0.
            })
        };
        json!({
            "main_currency": b["main_currency"],
            "month": metrics("budget",monthly,month_forecast),
            "year": metrics("yearly_budget",year_actual,yearly_forecast),
            "period": metrics("period_budget",current,stats.period_amount).merge(json!({"type":b["budget_period_type"],"from":start,"to":end}))
        })
    }
}

// Equal-width histogram bins with Sturges' rule. Include the final upper edge.
pub fn price_histogram(prices: &[f64]) -> Vec<J> {
    let clean: Vec<_> = prices
        .iter()
        .copied()
        .filter(|v| v.is_finite() && *v >= 0.)
        .collect();
    if clean.is_empty() {
        return vec![];
    }
    let low = clean.iter().copied().fold(f64::INFINITY, f64::min);
    let high = clean.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if low == high {
        return vec![json!({"label":low.to_string(),"y":clean.len()})];
    }
    let count = (((clean.len() as f64).log2() + 1.).ceil() as usize).min(20);
    let width = (high - low) / count as f64;
    let mut bins = vec![0; count];
    for v in clean {
        let mut idx = (v - low) / (high - low) * count as f64;
        if (idx - idx.round()).abs() < 1e-12 {
            idx = idx.round()
        }
        bins[(idx as usize).min(count - 1)] += 1;
    }
    let precision = ((-width.log10()).ceil() + 2.).clamp(0., 10.) as usize;
    let label = |n: f64| {
        let s = format!("{n:.precision$}");
        if precision > 0 {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    };
    bins.into_iter()
        .enumerate()
        .map(|(i, n)| {
            let a = low + i as f64 * width;
            let b = if i + 1 == count {
                high
            } else {
                low + (i + 1) as f64 * width
            };
            json!({"label": format!("{}–{}",label(a),label(b)), "y": n})
        })
        .collect()
}

pub fn rank_points(rows: &mut [J]) {
    rows.sort_by(|a, b| {
        b["y"]
            .f()
            .total_cmp(&a["y"].f())
            .then(a["label"].s().cmp(b["label"].s()))
            .then(a["id"].i().cmp(&b["id"].i()))
    })
}

pub fn cost_split(parts: HashMap<String, f64>) -> Vec<J> {
    let mut out: Vec<J> = parts
        .into_iter()
        .filter(|(_, v)| *v > 0.)
        .map(|(k, v)| json!({"label": k, "y": rounded(v,2)}))
        .collect();
    rank_points(&mut out);
    out
}

pub fn cost_insights(today: Date, stats: &Stats) -> J {
    let mut cycles = HashMap::new();
    let mut currencies = HashMap::new();
    let mut years = BTreeMap::<String, usize>::new();
    let mut prices = vec![];
    let mut lifetime = vec![];
    let (mut total_age, mut total_lifetime, mut monthly) = (0., 0., 0.);
    let (mut manual, mut missing_rate, mut recurring) = (0, 0, 0);
    let (mut cheapest, mut oldest) = (J::Null, J::Null);
    for sub in &stats.subs {
        if sub["exclude_from_stats"].yes() {
            continue;
        }
        let start = date(sub["start_date"].s()).filter(|d| *d <= today);
        if let Some(d) = start {
            *years.entry(d.strftime("%Y").to_string()).or_default() += 1
        }
        if sub["inactive"].yes() || sub["cycle"].i() == 5 {
            continue;
        }
        recurring += 1;
        if !sub["auto_renew"].yes() {
            manual += 1
        }
        let (id, cid) = (sub["id"].i(), sub["currency_id"].i());
        let fx = stats.pricing.rates.get(&cid).unwrap_or(&J::Null);
        let rate = if cid == stats.main() {
            1.
        } else {
            fx["rate"].f()
        };
        if !positive_rate(rate) {
            missing_rate += 1;
            continue;
        }
        let value = month_value(sub, sub["price"].f() / rate) * stats.share(id);
        prices.push(value);
        monthly += value;
        *cycles.entry(sub["cycle"].text()).or_default() += value;
        *currencies.entry(fx["code"].text()).or_default() += value;
        let name = decoded(sub["name"].s());
        if cheapest.is_null() || value < cheapest["monthly"].f() {
            cheapest = json!({"name": name, "id": id, "monthly": value})
        }
        let Some(start) = start else { continue };
        let length = day_distance(today, start) as f64;
        let age = length / 365.25;
        let amount = value * length / 30.44;
        total_age += age;
        total_lifetime += amount;
        lifetime.push(json!({"label": name, "id": id, "y": rounded(amount,2)}));
        if oldest.is_null() || age > oldest["years"].f() {
            oldest = json!({
                "name": name,
                "id": id,
                "years": age,
                "start_date": start.to_string()
            })
        }
    }
    rank_points(&mut lifetime);
    let count = lifetime.len();
    lifetime.truncate(10);
    let starts: Vec<_> = years
        .into_iter()
        .map(|(label, y)| json!({"label": label, "y": y}))
        .collect();
    let mut out = json!({
        "currency": stats.code(),
        "reference_date": today.to_string(),
        "missing_rate_count": missing_rate,
        "active_recurring": recurring,
        "monthly": rounded(monthly,2),
        "cost_per_day": rounded(monthly*12./365.25,2),
        "manual_renewals": manual,
        "monthly_by_cycle_id": cost_split(cycles),
        "monthly_by_currency": cost_split(currencies),
        "monthly_price_histogram": price_histogram(&prices),
        "new_by_start_year": starts,
        "lifetime_estimate": rounded(total_lifetime,2),
        "lifetime_estimate_top": lifetime
    });
    if !cheapest.is_null() {
        cheapest["monthly"] = rounded(cheapest["monthly"].f(), 2).into();
        out["cheapest"] = cheapest
    }
    if !oldest.is_null() {
        oldest["years"] = rounded(oldest["years"].f(), 1).into();
        out["oldest"] = oldest;
        out["average_age_years"] = rounded(total_age / count as f64, 1).into()
    }
    let budget = stats.budget["budget"].f();
    let (mut peak, mut over) = (0., 0);
    for i in 1..=12 {
        let key = month_key(shift_month(month_start(today), i));
        let value = rounded(stats.forecast(&key), 2);
        if value > peak {
            peak = value;
            out["peak_month"] = json!({"month": key, "forecast": peak})
        }
        if budget > 0. && value > budget {
            over += 1
        }
    }
    if budget > 0. && peak > 0. {
        out["months_over_budget"] = over.into()
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn histogram_edges() {
        assert!(price_histogram(&[-5., f64::NAN]).is_empty());
        assert_eq!(price_histogram(&[1., 1.]), [json!({"label":"1","y":2})]);
        for scale in [0.01, 1., 1e8] {
            let h = price_histogram(&[0., scale, scale * 2., scale * 3.]);
            assert_eq!(h.iter().map(|r| r["y"].i()).collect::<Vec<_>>(), [1, 1, 2]);
        }
    }
}
