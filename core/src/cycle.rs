//! Civil dates avoid daylight-saving shifts. Month boundaries always clamp
//! the original anchor, including when a short month intervenes.
use crate::*;
pub type ById = HashMap<i64, J>;
pub fn month_start(d: Date) -> Date {
    d.first_of_month()
}

fn checked_month(year: i64, month: i64, day: i8) -> Option<Date> {
    let n = month.checked_sub(1)?;
    let y = year.checked_add(n.div_euclid(12))?.try_into().ok()?;
    let m = (n.rem_euclid(12) + 1) as i8;
    let first = Date::new(y, m, 1).ok()?;
    Date::new(y, m, day.clamp(1, first.days_in_month())).ok()
}

pub fn month_date(year: i64, month: i64, day: i8) -> Date {
    checked_month(year, month, day).unwrap_or_else(|| {
        if year.saturating_add(month.saturating_sub(1).div_euclid(12)) < 0 {
            Date::MIN
        } else {
            Date::MAX
        }
    })
}

pub fn shift_month(d: Date, n: i64) -> Date {
    month_date(
        d.year() as i64,
        i64::from(d.month()).saturating_add(n),
        d.day(),
    )
}

pub fn rounded(n: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    let x = n * scale;
    let v = if x.abs() < 1e14 {
        if x.is_sign_negative() {
            x.next_down()
        } else {
            x.next_up()
        }
    } else {
        x
    };
    v.round() / scale
}

pub fn month_value(row: &J, price: f64) -> f64 {
    let p = price / row["frequency"].i().max(1) as f64;
    match row["cycle"].i() {
        1 => p * 30.,
        2 => p * 4.35,
        3 => p,
        4 => p / 12.,
        _ => 0.,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Schedule {
    pub cycle: i64,
    pub frequency: i64,
    pub start: Date,
    pub due: Date,
    pub anchor: Date,
    pub has_start: bool,
    pub valid: bool,
}

#[derive(Default, Debug, serde::Serialize)]
pub struct Window {
    pub available: bool,
    pub cycle_start: String,
    pub cycle_end: String,
    pub total_days: i64,
    pub remaining_days: i64,
    pub progress: i64,
}

impl Schedule {
    pub fn from(r: &J) -> Self {
        let cycle = r["cycle"].i();
        let frequency = r["frequency"].i();
        let first = date(r["start_date"].s());
        let parsed = date(r["next_payment"].s());
        let due = parsed.unwrap_or_default();
        let valid = parsed.is_some()
            && (1..=5).contains(&cycle)
            && (cycle == 5 || (1..=1000000).contains(&frequency));
        let mut s = Self {
            cycle,
            frequency,
            start: first.unwrap_or(due),
            has_start: first.is_some(),
            due,
            anchor: due,
            valid,
        };
        if valid {
            if s.has_start && s.occurrence(due) > 0 {
                s.anchor = s.start
            }
            if matches!(cycle, 3 | 4)
                && let Some(a) = date(r["anchor_date"].s())
                && s.at(due, a, 0) == due
            {
                s.anchor = a
            }
        }
        s
    }

    /// Compute from the original anchor. Writes use the checked variant so
    /// an occurrence beyond year 9999 never becomes a fictitious Dec 31.
    pub fn checked_at(&self, base: Date, anchor: Date, k: i64) -> Option<Date> {
        let n = k.checked_mul(self.frequency)?;
        match self.cycle {
            1 | 2 => base
                .checked_add(days(n.checked_mul(if self.cycle == 2 { 7 } else { 1 })?))
                .ok(),
            3 => checked_month(
                base.year().into(),
                i64::from(base.month()).checked_add(n)?,
                anchor.day(),
            ),
            4 => checked_month(
                i64::from(base.year()).checked_add(n)?,
                anchor.month().into(),
                anchor.day(),
            ),
            _ => Some(base),
        }
    }

    pub fn at(&self, base: Date, anchor: Date, k: i64) -> Date {
        self.checked_at(base, anchor, k)
            .unwrap_or(if k < 0 { Date::MIN } else { Date::MAX })
    }

    pub fn distance(&self, from: Date, to: Date) -> i64 {
        let years = i64::from(to.year() - from.year());
        let n = match self.cycle {
            1 | 2 => day_distance(to, from),
            3 => years * 12 + i64::from(to.month()) - i64::from(from.month()),
            4 => years,
            _ => return 0,
        };
        n.div_euclid(self.frequency.max(1) * if self.cycle == 2 { 7 } else { 1 })
    }

    pub fn occurrence(&self, d: Date) -> i64 {
        if !self.valid || d < self.start {
            return 0;
        }
        if d == self.start {
            return 1;
        }
        if !self.has_start || self.cycle == 5 {
            return 0;
        }
        let k = self.distance(self.start, d);
        if self.checked_at(self.start, self.start, k) == Some(d) {
            k + 1
        } else {
            0
        }
    }

    #[cfg(test)]
    pub fn next(&self) -> Date {
        self.at(self.due, self.anchor, 1)
    }

    pub fn window(&self, today: Date) -> Window {
        if !self.valid || self.cycle == 5 {
            return Window::default();
        }
        let mut start = self.at(self.due, self.anchor, -1);
        if self.has_start {
            start = start.max(self.start)
        }
        if !(1..=9999).contains(&start.year()) {
            return Window::default();
        }
        let total = day_distance(self.due, start).max(1);
        let left = day_distance(self.due, today).clamp(0, total);
        Window {
            available: true,
            cycle_start: start.to_string(),
            cycle_end: self.due.to_string(),
            total_days: total,
            remaining_days: left,
            progress: 100 * (total - left) / total,
        }
    }

    fn span(&self, begin: Date, end: Date, once: bool) -> Vec<String> {
        if !self.valid || begin >= end || self.start >= end {
            return vec![];
        }
        if once || self.cycle == 5 {
            return if self.due >= begin.max(self.start) && self.due < end {
                vec![self.due.to_string()]
            } else {
                vec![]
            };
        }
        let mut out = Vec::new();
        for k in self.distance(self.due, begin.max(self.start)).. {
            let d = self.at(self.due, self.anchor, k);
            if d >= end {
                break;
            }
            if d >= begin.max(self.start) {
                out.push(d.to_string())
            }
        }
        out
    }

    pub fn dates(&self, begin: Date, end: Date, years: i64) -> Vec<String> {
        self.span(
            begin,
            end.min(shift_month(self.due, years.saturating_mul(12)).saturating_add(days(1))),
            false,
        )
    }

    pub fn forecast(&self, begin: Date, end: Date, auto: bool) -> Vec<String> {
        self.span(begin.max(self.due), end, !auto)
    }
}

pub fn period(today: Date, budget: &J) -> (Date, Date) {
    let anchor = date(budget["budget_period_anchor_date"].s()).unwrap_or(today);
    let (cycle, frequency) = match budget["budget_period_type"].s() {
        "weekly" => (2, 1),
        "fortnightly" => (2, 2),
        "semimonthly" => {
            let second = match budget["budget_period_second_day"].i() {
                n @ 1..=31 => n as i8,
                _ => 16,
            };
            let mut begin = Date::MIN;
            let mut end = Date::MAX;
            for offset in -1..=1 {
                for day in [anchor.day(), second] {
                    let d = month_date(today.year() as i64, i64::from(today.month()) + offset, day);
                    if d <= today {
                        begin = begin.max(d)
                    } else {
                        end = end.min(d)
                    }
                }
            }
            return (begin, end - days(1));
        }
        _ => (3, 1),
    };
    let s = Schedule {
        cycle,
        frequency,
        start: anchor,
        due: anchor,
        anchor,
        has_start: true,
        valid: true,
    };
    let mut n = s.distance(anchor, today);
    if s.at(anchor, anchor, n) > today {
        n -= 1
    }
    (
        s.at(anchor, anchor, n),
        s.at(anchor, anchor, n + 1) - days(1),
    )
}

pub fn matched_price_rule<'a>(s: &Schedule, rules: &'a [J], due: &str) -> Option<&'a J> {
    rules.iter().find(|r| {
        if r.has("enabled") && !r["enabled"].yes() {
            return false;
        }
        let a = r["start_date"].s();
        let b = r["end_date"].s();
        match r["rule_type"].s() {
            "one_time" => due == a,
            "date_range" => (a.is_empty() || due >= a) && (b.is_empty() || due <= b),
            "first_n_cycles" => {
                date(due).is_some_and(|d| (1..=r["max_cycles"].i()).contains(&s.occurrence(d)))
            }
            _ => false,
        }
    })
}

pub fn main_charge(amount: f64, rate: f64) -> f64 {
    rounded(if rate > 0. { amount / rate } else { amount }, 2)
}

pub fn price_at(sub: &J, s: &Schedule, rules: &[J], due: &str, rates: &ById) -> J {
    let matched = matched_price_rule(s, rules, due);
    let price = matched.unwrap_or(sub);
    let currency = price["currency_id"].i();
    let amount = price["price"].f();
    let fx = rates.get(&currency).unwrap_or(&J::Null);
    let rate = fx["rate"].f();
    json!({
        "amount_original": rounded(amount,2),
        "amount_main": main_charge(amount, rate),
        "currency_id": currency,
        "currency_code": fx["code"].s(),
        "fx_rate_to_main": rate,
        "matched_rule": matched
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn day(s: &str) -> Date {
        date(s).unwrap()
    }

    #[test]
    fn monthly_payment_returns_to_original_day() {
        let s = Schedule::from(&json!({
            "cycle": 3,
            "frequency": 1,
            "start_date": "2024-01-31",
            "next_payment": "2024-02-29"
        }));
        assert_eq!(s.next(), day("2024-03-31"));
        assert_eq!(
            s.dates(day("2024-01-01"), day("2024-04-01"), 1),
            ["2024-01-31", "2024-02-29", "2024-03-31"]
        );
        assert_eq!(s.window(day("2024-02-01")).total_days, 29);
        assert_eq!(
            s.forecast(day("2024-01-01"), day("2024-04-01"), false),
            ["2024-02-29"]
        );
        assert_eq!(rounded(1.005, 2), 1.01);
    }

    #[test]
    fn one_event_per_due_date() {
        let s = Schedule::from(&json!({
            "cycle": 3,
            "frequency": 1,
            "start_date": "2013-01-31",
            "next_payment": "2036-12-31"
        }));
        for m in 1..=12 {
            let a = month_date(2027, m, 1);
            let b = shift_month(a, 1);
            assert_eq!(s.dates(a, b, 3).len(), 1)
        }
        let d = day("2026-02-28");
        assert_eq!(
            period(
                d,
                &json!({"budget_period_type":"semimonthly","budget_period_anchor_date":"2026-01-31","budget_period_second_day":30})
            ),
            (d, day("2026-03-29"))
        );
    }

    #[test]
    fn supported_zones_survive_offline_builds() {
        let missing: Vec<_> = ZONES.iter().filter(|z| Tz::get(z).is_err()).collect();
        assert!(
            missing.is_empty(),
            "Missing bundled time zones: {missing:?}"
        );
        assert_eq!(tz("Asia/Shanghai").iana_name(), Some("Asia/Shanghai"));
        assert_eq!(tz("UTC").iana_name(), Some("UTC"));
        assert_eq!(tz("invalid").iana_name(), Some("UTC"));
    }

    #[test]
    fn civil_days_are_independent_of_clock_changes() {
        let zone = tz("America/New_York");
        for (start, end, hours) in [
            ("2026-03-08", "2026-03-09", 23),
            ("2026-11-01", "2026-11-02", 25),
        ] {
            let a = day(start);
            let b = day(end);
            let midnight = |d: Date| zone.to_timestamp(d.at(0, 0, 0, 0)).unwrap();
            assert_eq!(midnight(b).duration_since(midnight(a)).as_hours(), hours);
            assert_eq!(day_distance(b, a), 1);
            let schedule = Schedule::from(&json!({"next_payment":start,"cycle":1,"frequency":1}));
            assert_eq!(schedule.next(), b);
        }
        let local = |v: &str| zone.to_ambiguous_timestamp(DateTime::strptime("%FT%R", v).unwrap());
        for stamp in ["2026-03-08T02:30", "2026-11-01T01:30"] {
            assert!(local(stamp).unambiguous().is_err());
        }
        assert_eq!(
            local("2026-11-01T01:30")
                .earlier()
                .unwrap()
                .strftime("%F %T")
                .to_string(),
            "2026-11-01 05:30:00"
        );
    }

    #[test]
    fn calendar_does_not_duplicate_out_of_range_dates() {
        for cycle in 1..=4 {
            let s =
                Schedule::from(&json!({"cycle":cycle, "frequency":1,"next_payment":"9999-12-31"}));
            assert_eq!(s.checked_at(s.due, s.anchor, 1), None);
            assert_eq!(s.checked_at(s.due, s.anchor, i64::MAX), None);
            assert_eq!(
                s.dates(day("9999-12-01"), day("9999-12-31"), 10000),
                Vec::<String>::new()
            );
        }
        let annual = Schedule::from(&json!({"cycle":4,"frequency":1,"next_payment":"2024-02-29"}));
        assert_eq!(annual.at(annual.due, annual.anchor, 1), day("2025-02-28"));
        assert_eq!(annual.at(annual.due, annual.anchor, 4), day("2028-02-29"));
        assert!(date("2026-02-29").is_none());
        assert!(date("0000-01-01").is_none());
    }
}
