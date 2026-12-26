use crate::*;
impl Page<'_> {
    pub fn stats_page(&self, v: &mut J) -> Result<()> {
        let mut f = self.filter_query()?;
        if [&f.members, &f.categories, &f.methods]
            .iter()
            .any(|ids| ids.len() > 1)
        {
            return Err(invalid("Select one member, category and payment method."));
        }
        f.state.clear();
        f.renewal.clear();
        let (r, refs, historical) = self.read(|u| {
            let history = if !self.privacy()
                && f.members.is_empty()
                && f.methods.is_empty()
                && f.categories.is_empty()
            {
                u.rows(
                    "SELECT t.date AS label,round(t.cost/(12.0*cast(c.rate AS REAL)),2) AS y FROM \
                     total_yearly_cost t JOIN currencies c ON c.user_id=t.user_id AND \
                     c.id=cast(t.currency AS INTEGER) WHERE t.user_id=? AND cast(c.rate AS REAL)>0 \
                     ORDER BY t.date,t.id",
                    bind![u.uid],
                )?
            } else {
                vec![]
            };
            Ok((self.rollup(u, &f)?, self.reference_view(u)?, history))
        })?;
        v.extend_from(refs);
        v["filters"] = json!(f);
        let mut metrics = self.current_metrics(&r, true);
        metrics.push(self.metric(
            &r,
            "average_monthly",
            r.monthly / r.entries.len().max(1) as f64,
            "currency",
            "subscriptions",
        ));
        if !r.highest.is_null() {
            let mut item = self.metric(
                &r,
                "most_expensive",
                r.highest["monthly_equivalent"].f(),
                "currency",
                "subscriptions",
            );
            item["subtitle"] = r.highest["name"].clone();
            metrics.push(item)
        }
        metrics.extend(self.budget_metrics(&r));
        if !r.cancellations.is_empty() {
            metrics.extend([
                self.metric(
                    &r,
                    "upcoming_cancellations",
                    r.cancellations.len(),
                    "number",
                    "",
                ),
                self.metric(
                    &r,
                    "potential_monthly_savings",
                    r.pending_savings,
                    "currency",
                    "subscriptions",
                ),
                self.metric(
                    &r,
                    "potential_yearly_savings",
                    r.pending_savings * 12.,
                    "currency",
                    "subscriptions",
                ),
            ])
        }
        metrics.extend(self.savings_metrics(&r));
        let extra = &r.insights;
        let mut trends = vec![];
        let mut history = vec![];
        let tile = |key: &str, val: &J, format: &str, subtitle: &J| {
            let mut item = self.metric(&r, key, val.clone(), format, "");
            if !subtitle.is_null() {
                item["subtitle"] = subtitle.clone()
            }
            item
        };
        if !extra.is_null() {
            if extra["missing_rate_count"].i() > 0 {
                v["ratesWarning"] = self.t("subscription_payment_exchange_rate_missing").into()
            }
            if !r.entries.is_empty() {
                metrics.push(tile(
                    "cost_per_day",
                    &extra["cost_per_day"],
                    "currency",
                    &J::Null,
                ));
                metrics.push(tile(
                    "manual_renewals",
                    &extra["manual_renewals"],
                    "number",
                    &J::Null,
                ));
            }
            let cheap = &extra["cheapest"];
            if !cheap.is_null() {
                metrics.push(tile(
                    "cheapest_subscription",
                    &cheap["monthly"],
                    "currency",
                    &cheap["name"],
                ))
            }
            let peak = &extra["peak_month"];
            if !peak.is_null() {
                trends.push(tile(
                    "heaviest_month",
                    &peak["forecast"],
                    "currency",
                    &peak["month"],
                ));
                if !extra["months_over_budget"].is_null() {
                    trends.push(tile(
                        "months_over_budget",
                        &extra["months_over_budget"],
                        "number",
                        &J::Null,
                    ))
                }
            }
            let prev = month_key(shift_month(month_start(self.today()), -1));
            if let Some(point) = historical
                .iter()
                .rev()
                .find(|r| r["label"].s().starts_with(&format!("{prev}-")))
            {
                let last = point["y"].f();
                let delta = rounded(r.monthly - last, 2);
                let subtitle = if last > 0. {
                    format!("{prev} · {:.2}%", 100. * delta / last)
                } else {
                    prev
                };
                trends.push(tile(
                    "vs_last_month",
                    &json!(delta),
                    "currency",
                    &json!(subtitle),
                ))
            }
            let oldest = &extra["oldest"];
            if !oldest.is_null() {
                history.extend([
                    tile(
                        "all_time_spend",
                        &extra["lifetime_estimate"],
                        "currency",
                        &json!(self.t("estimated_from_current_prices")),
                    ),
                    tile(
                        "oldest_subscription",
                        &oldest["years"],
                        "number",
                        &oldest["name"],
                    ),
                    tile(
                        "average_subscription_age",
                        &extra["average_age_years"],
                        "number",
                        &J::Null,
                    ),
                ])
            }
        }
        v["metrics"] = J::Array(metrics);
        let mut graphs = vec![];
        let mut split: HashMap<&str, Vec<J>> = HashMap::new();
        let mut graph = |id: &str, title: &str, info: String, kind: &str, mut points: Vec<J>| {
            if points.is_empty() {
                return;
            }
            for p in &mut points {
                p["display"] = if kind == "count" {
                    p["y"].i().to_string()
                } else {
                    money_code(p["y"].f(), &r.code)
                }
                .into()
            }
            let target = match id {
                "newPerYear" | "lifetimeSpend" => "stats-history",
                "rollingProjection" | "totalMonthlyCost" => "stats-trends",
                _ => "stats-graphs",
            };
            let data = json!({
                "id": format!("{id}Chart"),
                "title": self.t(title),
                "info": info,
                "points": points,
                "kind": kind,
                "wide": kind!="pie",
                "counts": kind=="count"
            });
            split.entry(target).or_default().push(data.clone());
            graphs.push(data);
        };
        if historical.len() > 1 {
            graph(
                "totalMonthlyCost",
                "total_cost_trend",
                self.t("monthly_cost"),
                "line",
                historical,
            )
        }
        let mut selected = vec![];
        for (i, (key, filter, id, title)) in [
            ("members", &f.members, "memberSplit", "household_split"),
            (
                "categories",
                &f.categories,
                "categorySplit",
                "category_split",
            ),
            (
                "paymentMethods",
                &f.methods,
                "paymentMethidSplit",
                "payment_method_split",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let mut points = vec![];
            for it in v[key].items() {
                let rid = it["id"].i();
                if filter.first() == Some(&rid) {
                    selected.push(it["name"].text())
                }
                if let Some(&value) = r.parts[i].get(&rid)
                    && value > 0.
                {
                    points.push(json!({"label": it["name"], "y": rounded(value,2)}))
                }
            }
            graph(id, title, self.t("monthly_cost"), "pie", points)
        }
        for k in ["month", "year", "period"] {
            let m = &r.budget[k];
            if !m["configured"].yes() {
                continue;
            }
            let budget = m["budget"].f();
            let info = money_code(budget, &r.code);
            if k == "year" {
                let mut points = vec![];
                for (i, axis) in ["actual", "forecast", "remaining"].into_iter().enumerate() {
                    let value = m[axis].f();
                    if value > 0. {
                        points.push(json!({
                            "label": self.t(["actual_paid_this_year","amount_due","yearly_budget_remaining"][i]),
                            "y": value,
                            "color": PALETTE[i]
                        }))
                    }
                }
                graph(
                    "yearlyBudgetBreakdown",
                    "yearly_budget_breakdown",
                    info,
                    "budget",
                    points,
                )
            } else {
                let (id, key, amount, info) = if k == "period" {
                    (
                        "periodBudgetVsCost",
                        "cost_vs_period_budget",
                        m["forecast"].f(),
                        format!("{} ({info})", period_label(m)),
                    )
                } else {
                    ("budgetVsCost", "cost_vs_budget", r.monthly, info)
                };
                graph(
                    id,
                    key,
                    info,
                    "pie",
                    vec![
                        json!({"label":self.t("monthly_cost"),"y":rounded(amount,2)}),
                        json!({"label":self.t("monthly_budget_remaining"),"y":rounded(budget-amount,2).max(0.)}),
                    ],
                )
            }
        }
        if !r.entries.is_empty() {
            let points = (1..=12)
                .map(|i| {
                    let key = month_key(shift_month(month_start(self.today()), i));
                    json!({
                        "label": key,
                        "y": rounded(r.projection.get(&key).copied().unwrap_or_default(),2)
                    })
                })
                .collect();
            graph(
                "rollingProjection",
                "rolling_projection",
                self.t("rolling_projection_info"),
                "line",
                points,
            )
        }
        if !extra.is_null() {
            let mut cycles = extra["monthly_by_cycle_id"].items().to_vec();
            for c in &mut cycles {
                let code = c["label"].i();
                if (1..=4).contains(&code) {
                    c["label"] = self.t(CYCLES[code as usize - 1]).into()
                }
            }
            if cycles.len() > 1 {
                graph(
                    "cycleSplit",
                    "billing_cycle_split",
                    self.t("monthly_cost"),
                    "pie",
                    cycles,
                )
            }
            if extra["monthly_by_currency"].items().len() > 1 {
                graph(
                    "currencySplit",
                    "currency_split",
                    self.t("monthly_cost"),
                    "pie",
                    extra["monthly_by_currency"].items().to_vec(),
                )
            }
            if extra["active_recurring"].i() - extra["missing_rate_count"].i() >= 3 {
                graph(
                    "priceHistogram",
                    "price_distribution",
                    format!("{} · {}", self.t("monthly_cost"), r.code),
                    "count",
                    extra["monthly_price_histogram"].items().to_vec(),
                )
            }
            if extra["new_by_start_year"].items().len() > 1 {
                graph(
                    "newPerYear",
                    "new_subscriptions_per_year",
                    self.t("subscriptions"),
                    "count",
                    extra["new_by_start_year"].items().to_vec(),
                )
            }
            if extra["lifetime_estimate_top"].items().len() > 1 {
                graph(
                    "lifetimeSpend",
                    "lifetime_spend",
                    self.t("estimated_from_current_prices"),
                    "rank",
                    extra["lifetime_estimate_top"].items().to_vec(),
                )
            }
        }
        let mut links = vec![json!({"id":"stats-overview","label":self.t("general_statistics")})];
        let mut groups = vec![];
        for (id, title, tiles) in [
            ("stats-trends", "trends_and_forecast", trends),
            ("stats-graphs", "split_views", vec![]),
            ("stats-history", "history_and_lifetime", history),
        ] {
            let charts = split.remove(id).unwrap_or_default();
            if tiles.is_empty() && charts.is_empty() {
                continue;
            }
            let label = self.t(title);
            links.push(json!({"id": id, "label": label}));
            groups.push(json!({"id": id, "label": label, "tiles": tiles, "charts": charts}));
        }
        v["statGroups"] = J::Array(groups);
        v["graphs"] = J::Array(graphs);
        v["sections"] = J::Array(links);
        v["tableLabel"] = self.t("details").into();
        v["code"] = r.code.clone().into();
        v["metricSets"] = r.into_sets();
        v["subtitle"] = selected.join(" · ").into();
        Ok(())
    }
}
