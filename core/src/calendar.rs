use crate::*;
impl Page<'_> {
    pub fn calendar_view(&self, v: &mut J) -> Result<()> {
        let today = self.today();
        let (ty, tm) = (i64::from(today.year()), i64::from(today.month()));
        let m = int_range(self.q("month"), 1, 12).unwrap_or(tm);
        let y = int_range(self.q("year"), ty - 100, ty + 100).unwrap_or(ty);
        let first = month_date(y, m, 1);
        let end = shift_month(first, 1);
        let last = end - days(1);
        let (lo, hi) = period(today, &self.user);
        let private = self.privacy();
        let custom = self.user["use_custom_period"].yes() && !private && last >= lo && first <= hi;
        let mut weekday = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
        let mut offset = first.weekday().to_sunday_zero_offset() as usize;
        if !self.settings["week_starts_sunday"].yes() {
            weekday.rotate_left(1);
            offset = (offset + 6) % 7
        }
        let months: Vec<J> = (1..=12)
            .map(|n| {
                json!({
                    "number": n,
                    "label": self.t(&format!("month-{n:02}"))
                })
            })
            .collect();
        let current = ty == y && tm == m;
        let mut weeks = vec![vec![json!({}); 7]; (offset + last.day() as usize).div_ceil(7)];
        for n in 1..=last.day() {
            let i = offset + n as usize - 1;
            let day = first + days(i64::from(n) - 1);
            weeks[i / 7][i % 7] = json!({
                "inPeriod": custom&&(lo..=hi).contains(&day),
                "day": n,
                "today": today==day,
                "items": []
            });
        }
        let (cal, code) = self.read(|u| {
            let cal = u.calendar_range(&Filter::default(), first, end, (y - ty + 1).max(1))?;
            let code = u
                .val(
                    "SELECT code FROM currencies WHERE id=? AND user_id=?",
                    bind![self.user["main_currency"], u.uid],
                )?
                .text();
            if custom {
                let report =
                    &u.budget_report(&u.analytics(&Filter::default(), Analysis::Budget)?)["period"];
                v["payPeriod"] = json!({
                    "from": report["from"],
                    "to": report["to"],
                    "due": money_code(report["forecast"].f(),&code),
                    "actual": money_code(report["actual"].f(),&code),
                    "expected": money_code(report["expected"].f(),&code)
                });
                if report["configured"].yes() && report["remaining"].f() < 0. {
                    v["over"] = money_code(-report["remaining"].f(), &code).into()
                }
            }
            v["hasLink"] = (!u
                .val(
                    "SELECT 1 FROM calendar_tokens WHERE user_id=?1 UNION ALL SELECT 1 FROM \
                     app_calendars WHERE user_id=?1 LIMIT 1",
                    bind![u.uid],
                )?
                .is_null())
            .into();
            Ok((cal, code))
        })?;
        let (mut count, mut total, mut due) = (0, 0., 0.);
        // An occurrence has one ledger key. Keep it unique even when old databases
        // have duplicate settings or a record participates in several relations.
        let mut seen = HashSet::new();
        for sub in &cal.subs {
            let id = sub["id"].i();
            let next = sub["next_payment"].s();
            let auto = sub["auto_renew"].yes();
            let masked = if private { self.masked(sub) } else { J::Null };
            let name = if private {
                masked["name"].text()
            } else {
                decoded(sub["name"].s())
            };
            for day in &cal.dates[&id] {
                if !seen.insert((id, day)) {
                    continue;
                }
                let Some(d) = date(day).filter(|d| *d >= first && *d < end) else {
                    continue;
                };
                let price = &cal.prices[&id][day];
                let paid = cal.is_paid(id, day);
                let (amount, original, currency) = if private {
                    (masked["price"].f(), masked["price"].f(), code.as_str())
                } else {
                    (
                        price["amount_main"].f(),
                        price["amount_original"].f(),
                        price["currency_code"].s(),
                    )
                };
                let delta = day_distance(d, today);
                let (state, key) = if paid {
                    ("completed", "completed")
                } else if day.as_str() < next {
                    ("past-schedule", "past_schedule")
                } else if day.as_str() > next && date(next).is_some_and(|n| n < today) {
                    ("blocked", "handle_previous_first")
                } else if delta < 0 {
                    ("overdue", "overdue_days")
                } else if delta == 0 {
                    ("today", "due_today")
                } else if day.as_str() > next {
                    ("upcoming", "forecast_days")
                } else {
                    ("upcoming", "days_until")
                };
                let title = renewal_label(&self.lang, key, delta.abs());
                let label =
                    money_code(original, if currency.is_empty() { &code } else { currency });
                let mut event = json!({
                    "id": id,
                    "subscription_id": id,
                    "name": name,
                    "date": day,
                    "paid": paid,
                    "auto_renew": auto,
                    "amount_main": amount,
                    "amount_original": original,
                    "currency_code": currency,
                    "state": state,
                    "countdown": title,
                    "label": label,
                    "title": format!("{name} · {label} · {title}")
                });
                if sub["cycle"].i() != 5 {
                    event["renewal"] = self
                        .t(if auto {
                            "automatically_renews"
                        } else {
                            "manual_renewal"
                        })
                        .into()
                }
                let idx = offset + d.day() as usize - 1;
                let cell = &mut weeks[idx / 7][idx % 7];
                if current && !paid && day == next {
                    event["due"] = true.into();
                    cell["due"] = true.into()
                }
                cell["items"]
                    .as_array_mut()
                    .expect("populated calendar day")
                    .push(event);
                count += 1;
                total += amount;
                if !paid && d >= today {
                    due += amount
                }
                if price["fx_rate_to_main"].f() <= 0. && currency != code && !private {
                    v["missing"] = true.into()
                }
            }
        }
        let budget = self.user["budget"].f();
        if !private && !custom && budget > 0. && total > budget {
            v["over"] = money_code(total - budget, &code).into()
        }
        v.extend_from(json!({
            "year": y,
            "month": m,
            "thisMonth": tm,
            "thisYear": ty,
            "current": current,
            "years": series(y.min(ty-10),y.max(ty+15)),
            "months": months,
            "prev": self.t(&format!("month-{:02}",shift_month(first,-1).month())),
            "next": self.t(&format!("month-{:02}",end.month())),
            "weekdays": weekday,
            "weeks": weeks,
            "count": count,
            "due": money_code(due,&code),
            "total": money_code(total,&code)
        }));
        Ok(())
    }
}

// Some translations have a single form for every count. Preserve it even
// when an English singular exists, including for partly translated locales.
fn renewal_label(lang: &str, key: &str, count: i64) -> String {
    let name = format!("calendar_renewal_{key}");
    let labels = dictionary(lang);
    let english = dictionary("en");
    let mut pattern = labels.get(&name).or_else(|| english.get(&name));
    if count == 1 {
        let single = format!("{name}_one");
        pattern = labels
            .get(&single)
            .or_else(|| {
                english
                    .get(&single)
                    .filter(|_| pattern == english.get(&name))
            })
            .or(pattern);
    }
    interpolate(
        pattern.map(String::as_str).unwrap_or(&name),
        &[count.into()],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_uses_local_day_units() {
        assert_eq!(renewal_label("en", "days_until", 1), "1 day left");
        assert_eq!(renewal_label("en", "days_until", 2), "2 days left");
        assert_eq!(renewal_label("en", "overdue_days", 1), "1 day overdue");
        assert_eq!(renewal_label("en", "forecast_days", 1), "Expected in 1 day");
        assert_eq!(renewal_label("en", "completed", 1), "Payment recorded");
        assert_eq!(renewal_label("zh_cn", "days_until", 1), "还有 1 天");
    }
}
