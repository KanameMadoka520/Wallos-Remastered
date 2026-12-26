//! Build a reminder plan on a single snapshot. Delivery may take seconds,
//! so release the database reader before talking to any external service.
use crate::*;
struct Alert {
    sub: J,
    vars: J,
    line: String,
    recipients: Vec<String>,
}

#[derive(Default)]
struct Dispatch {
    channels: HashMap<&'static str, J>,
    devices: Vec<i64>,
    destinations: Destinations,
    alerts: Vec<Alert>,
    owner: String,
    summary: String,
}

impl Page<'_> {
    fn reminder_plan(&self, u: &Unit, cancel: bool) -> Result<Dispatch> {
        let shared = self.app.instance(u)?;
        let mut plan = Dispatch {
            owner: self.user["email"].text(),
            destinations: u.outbound()?,
            ..Default::default()
        };
        for kind in NOTICE_KINDS {
            let cfg = u.owned_setting(&format!("{kind}_notifications"))?;
            if !cfg["enabled"].yes() {
                continue;
            }
            if kind == "push" {
                plan.devices = record_ids(&u.rows(
                    "SELECT id FROM push_subscriptions WHERE user_id=?",
                    bind![u.uid],
                )?);
            } else {
                plan.channels
                    .insert(kind, resolve_notice(kind, cfg, &shared));
            }
        }
        if plan.devices.is_empty() && plan.channels.is_empty() {
            return Ok(plan);
        }
        let prefs = u.owned_setting("notification_settings")?;
        let today = u.today();
        let lead = prefs["days"].or_num(1);
        if !cancel && prefs["period_summary_at_period_start"].yes() {
            let (begin, end) = period(today, &u.budget()?);
            if begin == today {
                let stats = u.analytics(&Filter::default(), Analysis::PeriodNotice)?;
                plan.summary = format!(
                    "{} · {begin} – {end} · {}",
                    self.t("amount_needed_this_period"),
                    money_code(stats.period_amount, stats.code())
                )
            }
        }
        let filter = if cancel {
            "cancellation_date=? AND cycle<>5"
        } else {
            "notify=1 AND next_payment>=? AND NOT EXISTS(SELECT 1 FROM subscription_payment_records r
   WHERE r.user_id=s.user_id AND r.subscription_id=s.id AND r.due_date=s.next_payment AND r.status='paid')"
        };
        let mut due = u.rows(
            &format!(
                "SELECT s.* FROM subscriptions s WHERE user_id=? AND inactive=0 AND \
                 lifecycle_status='active' AND {filter} ORDER BY next_payment,id"
            ),
            bind![u.uid, today.to_string()],
        )?;
        if !cancel {
            due.retain(|sub| {
                let custom = sub["notify_days_before"].i();
                date(sub["next_payment"].s()).is_some_and(|d| {
                    day_distance(d, today) == if custom < 0 { lead } else { custom }
                })
            });
        }
        if due.is_empty() {
            return Ok(plan);
        }
        let ids = compact(&record_ids(&due));
        u.relations(&mut due, &ids)?;
        let pricing = u.pricing(&ids)?;
        let members = u.lookup("household")?;
        let categories = u.lookup("categories")?;
        for sub in due {
            let price = pricing.at(&sub, &Schedule::from(&sub), sub["next_payment"].s());
            let day = if cancel {
                sub["cancellation_date"].s()
            } else {
                sub["next_payment"].s()
            };
            let payer = rel_names(&members, &sub["payer_ids"]);
            let mut recipients = vec![];
            for (i, id) in sub["payer_ids"].items().iter().enumerate() {
                let mut address = lookup(&members, id.i())["email"].s().trim();
                if address.is_empty() && i == 0 {
                    address = &plan.owner
                }
                if valid_email(address) && !recipients.iter().any(|r| r == address) {
                    recipients.push(address.into())
                }
            }
            if recipients.is_empty() {
                recipients.push(plan.owner.clone())
            }
            let name = decoded(sub["name"].s());
            let amount = money_code(price["amount_original"].f(), price["currency_code"].s());
            let lead = day_distance(date(day).unwrap_or(today), today);
            let vars = json!({
                "days_until": lead,
                "subscription_name": name,
                "subscription_price": amount,
                "subscription_currency": price["currency_code"],
                "subscription_date": day,
                "subscription_days_until_payment": lead,
                "subscription_category": rel_names(&categories,&sub["category_ids"]),
                "subscription_payer": payer,
                "subscription_notes": decoded(sub["notes"].s()),
                "subscription_url": decoded(sub["url"].s()),
                "period_summary": ""
            });
            let mut line = format!("{day} · {name} · {amount}");
            if !payer.is_empty() {
                line.push_str(" · ");
                line.push_str(&payer)
            }
            plan.alerts.push(Alert {
                sub,
                vars,
                line,
                recipients,
            })
        }
        Ok(plan)
    }

    pub fn reminders(&self, cancel: bool) -> Result<()> {
        let plan = self.read(|u| self.reminder_plan(u, cancel))?;
        if plan.alerts.is_empty() && plan.summary.is_empty() {
            return Ok(());
        }
        let (kind, title, intro) = if cancel {
            (
                "cancellation",
                self.tf("cancellation_notification", "Wallos"),
                self.t("notification_cancellation_intro"),
            )
        } else {
            (
                "renewal",
                self.tf("wallos_notification", "Wallos"),
                self.t("notification_renewals_intro"),
            )
        };
        let mut failed = false;
        for alert in &plan.alerts {
            for &id in &plan.devices {
                if !self
                    .app
                    .push_one(self.uid, id, kind, &alert.sub, &self.lang)?
                {
                    failed = true
                }
            }
        }
        for k in NOTICE_KINDS {
            let Some(cfg) = plan.channels.get(k) else {
                continue;
            };
            let mut deliver =
                |mut lines: Vec<String>, to: Vec<String>, mut vars: J, period: bool| {
                    if !lines.is_empty() {
                        lines.insert(0, intro.clone())
                    }
                    if period && !plan.summary.is_empty() {
                        lines.push(plan.summary.clone());
                        vars["period_summary"] = plan.summary.clone().into()
                    }
                    if lines.is_empty() {
                        return;
                    }
                    let msg = Notice {
                        title: title.clone(),
                        text: lines.join("\n"),
                        recipients: to,
                        vars,
                        cancellation: cancel,
                    };
                    if !deliver_notice(&plan.destinations, k, cfg, &msg) {
                        failed = true
                    }
                };
            match k {
                "webhook" => {
                    for (i, alert) in plan.alerts.iter().enumerate() {
                        deliver(vec![alert.line.clone()], vec![], alert.vars.clone(), i == 0)
                    }
                    if plan.alerts.is_empty() {
                        deliver(vec![], vec![], json!({}), true)
                    }
                }
                "email" => {
                    let mut groups: BTreeMap<&str, Vec<String>> = BTreeMap::new();
                    if !plan.summary.is_empty() {
                        groups.insert(&plan.owner, vec![]);
                    }
                    let extra = split_emails(cfg["other_emails"].s());
                    for alert in &plan.alerts {
                        let mut seen = HashSet::new();
                        for email in alert.recipients.iter().chain(&extra) {
                            if valid_email(email) && seen.insert(email) {
                                groups.entry(email).or_default().push(alert.line.clone())
                            }
                        }
                    }
                    for (email, lines) in groups {
                        deliver(
                            lines,
                            vec![email.to_owned()],
                            json!({}),
                            email == plan.owner,
                        )
                    }
                }
                _ => deliver(
                    plan.alerts.iter().map(|a| a.line.clone()).collect(),
                    vec![],
                    json!({}),
                    true,
                ),
            }
        }
        if failed {
            return Err(fault(
                502,
                "notification_failed",
                "One or more reminders were not accepted.",
            ));
        }
        Ok(())
    }
}
