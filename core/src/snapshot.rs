//! Present one consistent account snapshot. Each query loads a whole set of
//! related records. Keep card history bounded, even for daily subscriptions.
use crate::*;
#[derive(Default, Clone, Debug, serde::Serialize)]
pub struct Filter {
    pub page: i64,
    pub members: Vec<i64>,
    pub categories: Vec<i64>,
    #[serde(rename = "payments")]
    pub methods: Vec<i64>,
    pub state: String,
    pub renewal: String,
    pub paid: String,
    pub sort: String,
    pub bottom: bool,
}

impl Filter {
    pub fn valid(&self) -> bool {
        self.page >= -1
            && self.members.len() + self.categories.len() + self.methods.len() <= 1000
            && matches!(self.state.as_str(), "" | "1" | "0")
            && matches!(self.renewal.as_str(), "" | "1" | "0" | "onetime")
            && matches!(self.paid.as_str(), "" | "paid" | "unpaid")
    }

    pub fn share(&self, sub: &J) -> f64 {
        let mut share = 1.;
        for (ids, key) in [
            (&self.members, "payer_ids"),
            (&self.categories, "category_ids"),
        ] {
            if let Some(first) = ids.first() {
                let refs = sub[key].items();
                if !refs.iter().any(|r| r.i() == *first) {
                    return 0.;
                }
                share /= refs.len() as f64
            }
        }
        share
    }
}

pub fn sort_column(sort: &str) -> &'static str {
    match sort {
        "name" | "alphanumeric" => "name",
        "id" => "id DESC",
        "price" => "price DESC",
        "next_payment" => "next_payment",
        "category_id" => "category_id",
        "payer_user_id" => "payer_user_id",
        "payment_method_id" => "payment_method_id",
        "inactive" => "inactive",
        "renewal_type" => "auto_renew",
        _ => "sort_order",
    }
}

#[derive(Default)]
pub struct CardFacts {
    pub window: Window,
    pub effective: J,
    pub current: J,
    pub latest_date: String,
    pub latest_code: String,
    pub latest_amount: f64,
    pub count: usize,
    pub due_paid: bool,
    pub undo: i64,
    pub total: f64,
    pub original: f64,
    pub code: String,
    pub mixed: bool,
    pub missing_rate: bool,
    pub images: Vec<J>,
}

impl CardFacts {
    // Visit ordered ledger rows without constructing or cloning a JSON map
    // for every historical payment. Keep the two projections shown on a card.
    fn add(&mut self, row: &rusqlite::Row<'_>, due: &str) -> Result<()> {
        self.count += 1;
        self.latest_date = row.get(2)?;
        self.latest_amount = row.get(3)?;
        self.latest_code = row.get(4)?;
        if row.get_ref(8)?.as_str().ok() != Some("paid") {
            return Ok(());
        }
        let date = row.get_ref(1)?.as_str().unwrap_or_default();
        let main: f64 = row.get(7)?;
        let (code, available) = payment_currency(
            &self.latest_code,
            row.get_ref(5)?.as_str().unwrap_or_default(),
            row.get(6)?,
        );
        self.due_paid |= date == due;
        if self.window.available && date == self.window.cycle_start {
            self.current = json!({
                "amount_main_snapshot": main,
                "amount_original": self.latest_amount,
                "currency_code_snapshot": self.latest_code
            });
        }
        self.total += main;
        self.missing_rate |= !available;
        if !code.is_empty() {
            if self.code.is_empty() {
                self.code = code;
            } else {
                self.mixed |= self.code != code;
            }
            self.original += self.latest_amount;
        }
        Ok(())
    }
}

pub struct CardList {
    pub subs: Vec<J>,
    pub facts: HashMap<i64, CardFacts>,
    pub rules: Rules,
    pub main_code: String,
}

pub type Paid = HashMap<i64, HashSet<String>>;
pub struct Calendar {
    pub subs: Vec<J>,
    pub paid: Paid,
    pub dates: HashMap<i64, Vec<String>>,
    pub prices: HashMap<i64, HashMap<String, J>>,
}

pub fn compare_events(a: &J, b: &J) -> std::cmp::Ordering {
    a["date"]
        .s()
        .cmp(b["date"].s())
        .then(a["id"].i().cmp(&b["id"].i()))
}

impl Calendar {
    pub fn is_paid(&self, id: i64, day: &str) -> bool {
        self.paid.get(&id).is_some_and(|p| p.contains(day))
    }

    pub fn events(&self, after: i64) -> Vec<J> {
        let mut events = vec![];
        for sub in &self.subs {
            let id = sub["id"].i();
            if id <= after {
                continue;
            }
            for day in &self.dates[&id] {
                let price = self.prices[&id][day]
                    .pick("amount_main amount_original currency_code currency_id");
                events.push(price.merge(json!({
                    "id": id,
                    "subscription_id": id,
                    "name": decoded(sub["name"].s()),
                    "date": day,
                    "paid": self.is_paid(id,day),
                    "auto_renew": sub["auto_renew"].yes()
                })))
            }
        }
        events
    }
}

const SUB_COLUMNS: &str = "s.id,s.name,s.logo,s.price,s.currency_id,
            CAST(s.next_payment AS TEXT) AS next_payment,s.cycle,s.frequency,s.notes,
            s.payment_method_id,s.payer_user_id,s.category_id,s.notify,s.url,s.inactive,
            s.notify_days_before,s.user_id,CAST(s.cancellation_date AS TEXT) AS cancellation_date,
            s.replacement_subscription_id,s.start_date,s.auto_renew,s.detail_image,
            s.detail_image_urls,s.sort_order,s.lifecycle_status,s.trashed_at,s.scheduled_delete_at,
            s.exclude_from_stats,s.manual_cycle_used_value_main,s.manual_cycle_used_value_cycle_start,
            s.subscription_page_id,s.logo_text_color,s.logo_variant,s.anchor_date";

/// For ordinary paged views only IDs, ordering, search and filter counters
/// need to see the entire list. A derived sort may need the full ledger.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardLoad {
    All,
    WithMenu,
    Fragment,
    OrderedIds,
}

impl Unit<'_> {
    pub fn read_subs(&self, f: &Filter, calendar: bool, show_paid: bool) -> Result<Vec<J>> {
        let columns = "s.id,s.name,s.logo,s.price,s.currency_id,
            CAST(s.next_payment AS TEXT) AS next_payment,s.cycle,s.frequency,s.notes,
            s.payment_method_id,s.payer_user_id,s.category_id,s.notify,s.url,s.inactive,
            s.notify_days_before,s.user_id,CAST(s.cancellation_date AS TEXT) AS cancellation_date,
            s.replacement_subscription_id,s.start_date,s.auto_renew,s.detail_image,
            s.detail_image_urls,s.sort_order,s.lifecycle_status,s.trashed_at,s.scheduled_delete_at,
            s.exclude_from_stats,s.manual_cycle_used_value_main,s.manual_cycle_used_value_cycle_start,
            s.subscription_page_id,s.logo_text_color,s.logo_variant,s.anchor_date";
        self.select_subs(f, calendar, show_paid, columns)
    }

    pub fn report_subs(&self, f: &Filter, show_paid: bool) -> Result<Vec<J>> {
        // Long notes, URLs and attachments are not inputs to a cost report.
        let columns = "s.id,s.name,s.price,s.currency_id,s.cycle,s.frequency,s.start_date,
            CAST(s.next_payment AS TEXT) AS next_payment,s.anchor_date,s.auto_renew,
            s.payment_method_id,s.payer_user_id,s.category_id,s.inactive,s.exclude_from_stats,
            CAST(s.cancellation_date AS TEXT) AS cancellation_date,s.logo,s.logo_variant,s.logo_text_color";
        self.select_subs(f, false, show_paid, columns)
    }

    fn select_subs(
        &self,
        f: &Filter,
        calendar: bool,
        show_paid: bool,
        columns: &'static str,
    ) -> Result<Vec<J>> {
        if !f.valid() {
            return Err(invalid("Invalid filters."));
        }
        let mut q = format!("SELECT {columns}");
        if show_paid {
            q.push_str(&format!(",{} AS due_paid", paid_for_due("s")))
        }
        q.push_str(" FROM subscriptions s WHERE user_id=? AND lifecycle_status='active'");
        let mut args = bind![self.uid];
        match f.page {
            0 => {}
            -1 => q.push_str(" AND coalesce(s.subscription_page_id,0)=0"),
            id => {
                q.push_str(" AND s.subscription_page_id=?");
                args.push(id.into())
            }
        }
        for (r, ids) in RELATIONS.into_iter().zip([&f.members, &f.categories]) {
            if ids.is_empty() {
                continue;
            }
            q.push_str(&format!(
                " AND (s.{} IN (SELECT value FROM json_each(?)) OR EXISTS (SELECT 1 FROM {} r JOIN {} ref ON ref.id=r.{3} AND ref.user_id=s.user_id WHERE r.subscription_id=s.id AND r.{3} IN (SELECT value FROM json_each(?))))",
                r.primary, r.table, r.reference, r.column
            ));
            let data = compact(ids);
            args.push(data.clone().into());
            args.push(data.into());
        }
        if !f.methods.is_empty() {
            q.push_str(" AND s.payment_method_id IN (SELECT value FROM json_each(?))");
            args.push(compact(&f.methods).into())
        }
        if calendar || !f.state.is_empty() {
            q.push_str(" AND s.inactive=?");
            args.push(i64::from(!calendar && f.state == "1").into())
        }
        if !f.paid.is_empty() {
            q.push_str(&format!(" AND {}=?", paid_for_due("s")));
            args.push(i64::from(f.paid == "paid").into())
        }
        match f.renewal.as_str() {
            "onetime" => q.push_str(" AND s.cycle=5"),
            "0" | "1" => {
                q.push_str(" AND s.auto_renew=? AND s.cycle!=5");
                args.push(i64::from(f.renewal == "1").into())
            }
            _ => {}
        }
        let col = sort_column(&f.sort);
        let mut order = vec![col];
        if calendar {
            order = vec!["sort_order"]
        } else {
            if col != "inactive" {
                if f.bottom && !matches!(col, "category_id" | "payer_user_id" | "payment_method_id")
                {
                    order.insert(0, "inactive")
                } else {
                    order.push("inactive")
                }
            }
            if !matches!(col, "next_payment" | "sort_order") {
                order.push("next_payment")
            }
        }
        order.push("id");
        q.push_str(" ORDER BY ");
        q.push_str(&order.join(","));
        self.rows(&q, args)
    }

    pub fn list_cards(
        &self,
        f: &Filter,
        main: i64,
        load: CardLoad,
        select: impl FnOnce(Vec<J>) -> Vec<J>,
    ) -> Result<CardList> {
        let mut candidates = match load {
            CardLoad::All => self.read_subs(f, false, false)?,
            CardLoad::OrderedIds => self.select_subs(f, false, false, "s.id,s.cycle")?,
            _ => self.select_subs(
                f,
                false,
                false,
                "s.id,s.name,s.cycle,s.price,s.currency_id,s.frequency,s.inactive,
                 s.payer_user_id,s.category_id,s.payment_method_id",
            )?,
        };
        if matches!(load, CardLoad::All | CardLoad::WithMenu) {
            let ids = compact(&record_ids(&candidates));
            self.relations(&mut candidates, &ids)?;
        }
        let mut subs = select(candidates);
        let ids = compact(&record_ids(&subs));
        if load != CardLoad::All && !subs.is_empty() {
            // Drive the lookup from the ordered page of IDs. A long note or
            // image list on a different page must not be materialized here.
            let mut rows = self.rows(
                &format!(
                    "SELECT {SUB_COLUMNS} FROM json_each(?) pos
                     CROSS JOIN subscriptions s ON s.id=pos.value
                     WHERE s.user_id=? AND s.lifecycle_status='active'
                     ORDER BY pos.key"
                ),
                bind![ids, self.uid],
            )?;
            if rows.len() != subs.len() {
                return Err(missing("Subscription"));
            }
            if load == CardLoad::WithMenu {
                for (row, mut thin) in rows.iter_mut().zip(subs) {
                    for rel in RELATIONS {
                        row[rel.list] = thin.take_key(rel.list);
                    }
                }
            } else {
                self.relations(&mut rows, &ids)?;
            }
            subs = rows;
        }
        let pricing = self.pricing(&ids)?;
        let main_code = pricing
            .rates
            .get(&main)
            .map(|r| r["code"].text())
            .unwrap_or_default();
        let mut facts = HashMap::with_capacity(subs.len());
        let mut dues = HashMap::with_capacity(subs.len());
        for sub in &subs {
            let id = sub["id"].i();
            dues.insert(id, sub["next_payment"].s());
            let s = Schedule::from(sub);
            let window = s.window(self.today());
            let effective = if window.available {
                pricing.at(sub, &s, &window.cycle_start)
            } else {
                J::Null
            };
            facts.insert(
                id,
                CardFacts {
                    window,
                    effective,
                    ..Default::default()
                },
            );
        }
        if !subs.is_empty() {
            let mut query = self.conn.prepare_cached(
                "SELECT subscription_id,due_date,paid_at,amount_original,currency_code_snapshot,
                        \
                 main_currency_code_snapshot,fx_rate_to_main_snapshot,amount_main_snapshot,status
                 FROM subscription_payment_records
                 WHERE user_id=? AND subscription_id IN (SELECT value FROM \
                 json_each(?))
                 ORDER BY subscription_id,paid_at,id",
            )?;
            let mut rows = query.query((self.uid, &ids))?;
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                if let Some(fact) = facts.get_mut(&id) {
                    fact.add(row, dues[&id])?;
                }
            }
            let args = bind![self.uid, ids];
            for fact in facts.values_mut() {
                fact.total = rounded(fact.total, 2);
                fact.original = rounded(fact.original, 2)
            }
            for r in self.rows(
                "SELECT * FROM subscription_uploaded_images WHERE user_id=? AND subscription_id \
                 IN (SELECT value FROM json_each(?)) ORDER BY subscription_id,sort_order,id",
                args.clone(),
            )? {
                if let Some(fact) = facts.get_mut(&r["subscription_id"].i()) {
                    fact.images.push(r)
                }
            }
            for r in self.rows(
                "SELECT subscription_id,max(payment_id) AS payment_id FROM \
                 subscription_paid_actions WHERE user_id=? AND subscription_id IN (SELECT value \
                 FROM json_each(?)) GROUP BY subscription_id",
                args,
            )? {
                if let Some(fact) = facts.get_mut(&r["subscription_id"].i()) {
                    fact.undo = r["payment_id"].i()
                }
            }
        }
        Ok(CardList {
            subs,
            facts,
            rules: pricing.rules,
            main_code,
        })
    }

    pub fn paid_dates(&self, ids: &str, begin: Date, end: Date) -> Result<Paid> {
        let mut out = Paid::new();
        let mut q = self.conn.prepare_cached(
            "SELECT subscription_id,due_date FROM subscription_payment_records WHERE \
             user_id=? AND status='paid' AND subscription_id IN (SELECT value FROM \
             json_each(?)) AND due_date>=? AND due_date<?",
        )?;
        let mut rows = q.query((self.uid, ids, begin.to_string(), end.to_string()))?;
        while let Some(r) = rows.next()? {
            out.entry(r.get(0)?).or_default().insert(r.get(1)?);
        }
        Ok(out)
    }

    pub fn calendar(&self, month: &str, f: &Filter) -> Result<Calendar> {
        let begin = month_date_str(month)?;
        self.calendar_range(f, begin, shift_month(begin, 1), 3)
    }

    pub fn calendar_range(
        &self,
        f: &Filter,
        begin: Date,
        end: Date,
        years: i64,
    ) -> Result<Calendar> {
        if !(1..=101).contains(&years) || begin >= end || day_distance(end, begin) > 93 {
            return Err(invalid("Invalid calendar range."));
        }
        let subs = self.read_subs(f, true, false)?;
        let ids = compact(&record_ids(&subs));
        let pricing = self.pricing(&ids)?;
        let paid = self.paid_dates(&ids, begin, end)?;
        let mut dates = HashMap::with_capacity(subs.len());
        let mut prices = HashMap::with_capacity(subs.len());
        for sub in &subs {
            let id = sub["id"].i();
            let sch = Schedule::from(sub);
            let days = sch.dates(begin, end, years);
            prices.insert(
                id,
                days.iter()
                    .map(|d| (d.clone(), pricing.at(sub, &sch, d)))
                    .collect(),
            );
            dates.insert(id, days);
        }
        Ok(Calendar {
            subs,
            paid,
            dates,
            prices,
        })
    }
}

pub fn month_date_str(s: &str) -> Result<Date> {
    date(&format!("{s}-01")).ok_or_else(|| invalid("Expected a valid month."))
}
