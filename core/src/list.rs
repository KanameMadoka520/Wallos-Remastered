//! Server-rendered cards and their incremental navigation contract.
use crate::*;
static BULK: LazyLock<J> =
    LazyLock::new(|| serde_json::from_str(include_str!("../bulk.json")).unwrap());
const PAGE_SIZE: usize = 48;
const PAGE_THRESHOLD: usize = PAGE_SIZE * 2;
#[derive(Default, serde::Serialize)]
struct CardWindow {
    enabled: bool,
    paged: bool,
    current: usize,
    pages: usize,
    first: usize,
    last: usize,
    total: usize,
    #[serde(skip)]
    requested: String,
    #[serde(skip)]
    search: String,
}

impl CardWindow {
    fn new(page: &Page, full: bool) -> Result<Self> {
        let mut requested = page.q("card_page").to_owned();
        if requested.is_empty() && !full {
            requested = "all".to_owned()
        }
        let search = if page.get() {
            String::new()
        } else {
            page.input["card_search"].s().trim().to_lowercase()
        };
        if search.len() > 1024 {
            return Err(invalid("Search text too long."));
        }
        Ok(Self {
            requested,
            search,
            ..Default::default()
        })
    }

    fn select(&mut self, mut rows: Vec<J>, display: impl Fn(&J) -> String) -> Vec<J> {
        self.enabled = rows.len() > PAGE_THRESHOLD;
        self.paged = self.enabled && self.requested != "all";
        if self.paged && !self.search.is_empty() {
            rows.retain(|r| display(r).to_lowercase().contains(&self.search))
        }
        self.total = rows.len();
        self.first = usize::from(!rows.is_empty());
        self.last = self.total;
        self.pages = 1;
        self.current = 1;
        if !self.paged {
            return rows;
        }
        self.pages = self.total.div_ceil(PAGE_SIZE).max(1);
        self.current = self
            .requested
            .parse()
            .unwrap_or(1usize)
            .clamp(1, self.pages);
        let start = (self.current - 1) * PAGE_SIZE;
        self.last = (start + PAGE_SIZE).min(self.total);
        self.first += start;
        rows.truncate(self.last);
        rows.drain(..start);
        rows
    }
}

/// Populate all filter entries before paging, including entries only found on
/// the last page. Screenshot mode withholds the actual payment method.
pub fn mark_menu(refs: &mut J, subs: &[J], privacy: bool) {
    for (key, col) in [
        ("members", "payer_ids"),
        ("categories", "category_ids"),
        ("paymentMethods", "payment_method_id"),
    ] {
        if privacy && key == "paymentMethods" {
            continue;
        }
        let mut counts = HashMap::<i64, i64>::new();
        for sub in subs {
            if sub[col].is_array() {
                for v in sub[col].items() {
                    *counts.entry(v.i()).or_default() += 1
                }
            } else {
                *counts.entry(sub[col].i()).or_default() += 1
            }
        }
        if let Some(rows) = refs[key].as_array_mut() {
            for r in rows {
                r["count"] = counts.get(&r["id"].i()).copied().unwrap_or_default().into()
            }
        }
    }
}

pub fn price_in_main(sub: &J, fx: &ById, main: i64) -> f64 {
    let cid = sub["currency_id"].i();
    let value = sub["price"].f();
    let rate = lookup(fx, cid)["rate"].f();
    if cid != main && positive_rate(rate) {
        value / rate
    } else {
        value
    }
}

pub fn by_price(rows: &mut [J], fx: &ById, main: i64, bottom: bool, monthly: bool) {
    let amounts: HashMap<i64, f64> = rows
        .iter()
        .map(|s| {
            let price = price_in_main(s, fx, main);
            (
                s["id"].i(),
                if monthly && s["cycle"].i() != 5 {
                    month_value(s, price)
                } else {
                    price
                },
            )
        })
        .collect();
    rows.sort_by(|a, b| {
        (bottom && a["inactive"].yes())
            .cmp(&(bottom && b["inactive"].yes()))
            .then_with(|| amounts[&b["id"].i()].total_cmp(&amounts[&a["id"].i()]))
    });
}

pub fn rel_names(items: &ById, ids: &J) -> String {
    ids.items()
        .iter()
        .filter_map(|id| items.get(&id.i()).map(|r| r["name"].s()))
        .collect::<Vec<_>>()
        .join(", ")
}

impl Page<'_> {
    pub fn media_policy(&self) -> J {
        let mb = self.admin["subscription_image_max_size_mb"]
            .or_num(10)
            .clamp(1, 50);
        let limit = self.admin["trusted_subscription_upload_limit"]
            .or_num(1)
            .clamp(0, 20);
        let external = self.admin["subscription_image_external_url_limit"]
            .or_num(10)
            .clamp(0, 50);
        let types = ".jpg, .jpeg, .png, .webp";
        let notice = match self.group() {
            "admin" => self.t("subscription_image_admin_notice"),
            "trusted" => self.msg("subscription_image_trusted_notice_dynamic", &[limit.into()]),
            _ => self.msg("subscription_image_free_notice_dynamic", &[external.into()]),
        };
        json!({
            "mb": mb,
            "bytes": mb<<20,
            "limit": limit,
            "external": external,
            "types": types,
            "accept": ".jpg,.jpeg,.png,.webp,image/jpeg,image/png,image/webp",
            "tooLarge": self.msg("subscription_image_too_large_dynamic",&[mb.into()]),
            "tooMany": self.msg("subscription_image_upload_limit_dynamic",&[limit.into()]),
            "placeholder": self.msg("subscription_image_external_urls_placeholder_dynamic",&[external.into()]),
            "notice": self.msg("subscription_image_limits_notice_dynamic",&[mb.into(),types.into(),external.into()]),
            "groupNotice": notice
        })
    }

    pub fn subscription_preferences(&self) -> J {
        let mut cols = self.settings["subscription_display_columns"].i();
        if !(1..=3).contains(&cols) {
            cols = 1
        }
        let v = self.settings["subscription_value_visibility"].parse_or(J::Null);
        let metrics = !["invested", "remaining", "used"]
            .iter()
            .all(|&k| v[k] == false);
        json!({
            "displayColumns": cols,
            "valueVisibility": {
                "metrics": if v["metrics"].is_null(){metrics}else{v["metrics"].yes()},
                "payment_records": v["payment_records"].is_null()||v["payment_records"].yes()
            },
            "imageLayout": {
                "form": layout_mode(&self.settings["subscription_image_layout_form"]),
                "detail": layout_mode(&self.settings["subscription_image_layout_detail"])
            }
        })
    }

    pub fn save_subscription_preferences(&mut self) -> Web {
        let a = &self.input;
        let cols = int_range(&a["display_columns"].text(), 1, 3)?;
        let v = &a["value_visibility"];
        let visibility = json!({
            "metrics": v["metrics"].is_null()||v["metrics"].yes(),
            "payment_records": v["payment_records"].is_null()||v["payment_records"].yes()
        });
        let update = json!({
            "subscription_display_columns": cols,
            "subscription_value_visibility": compact(&visibility),
            "subscription_image_layout_form": layout_mode(&a["image_layout_form"]),
            "subscription_image_layout_detail": layout_mode(&a["image_layout_detail"])
        });
        self.write(|u| u.settings(&update))?;
        self.settings.extend_from(update);
        self.success(json!({"preferences": self.subscription_preferences()}))
    }

    pub fn filter_query(&self) -> Result<Filter> {
        let query = |k: &str, alt: &str| {
            let v = self.q(k);
            if v.is_empty() { self.q(alt) } else { v }
        };
        let ids = |k: &str, alias: &str| {
            query(k, alias)
                .split(',')
                .filter_map(|v| v.parse::<i64>().ok().filter(|n| *n > 0))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        };
        let mut sort = self.cookie("sortOrder");
        if sort_column(sort) == "sort_order"
            && !matches!(sort, "payment_total_main" | "remaining_value")
        {
            sort = "manual_order"
        }
        let f = Filter {
            members: ids("members", "member"),
            categories: ids("categories", "category"),
            methods: ids("payments", "payment"),
            state: if self.settings["hide_disabled"].yes() {
                "0"
            } else {
                self.q("state")
            }
            .into(),
            renewal: query("renewalType", "renewal_type").into(),
            sort: sort.into(),
            bottom: self.settings["disabled_to_bottom"].yes(),
            ..Default::default()
        };
        if !f.valid() {
            return Err(invalid("Invalid subscription filter."));
        }
        Ok(f)
    }

    fn page_labels(&self) -> J {
        let mut labels = json!({});
        for (k, name) in [
            ("pagesTitle", "subscription_pages"),
            ("manage", "subscription_pages_manage"),
            ("all", "subscription_page_all"),
            ("unassigned", "subscription_page_unassigned"),
            ("fieldLabel", "subscription_page_field_label"),
            ("add", "subscription_page_add"),
            ("empty", "subscription_page_empty"),
            ("namePlaceholder", "subscription_page_name_placeholder"),
            ("deleteConfirm", "subscription_page_delete_confirm"),
            ("saveAction", "subscription_page_save_name"),
            ("manageHint", "subscription_page_manage_hint"),
        ] {
            labels[k] = self.t(name).into()
        }
        let (drag, delete) = match self.lang.as_str() {
            "zh_cn" => ("拖动排序分页", "删除分页"),
            "zh_tw" => ("拖曳排序分頁", "刪除分頁"),
            _ => ("Drag to reorder pages", "Delete Page"),
        };
        labels.merge(json!({"dragHandleTitle": drag, "deleteAction": delete}))
    }

    pub fn subscription_page(&self, v: &mut J, full: bool) -> Result<()> {
        let mut f = self.filter_query()?;
        let privacy = self.privacy();
        if !privacy {
            f.paid = self.q("paidStatus").into();
            if !f.valid() {
                return Err(invalid("Invalid payment filter."));
            }
        }
        let mut window = CardWindow::new(self, full)?;
        let derived = (privacy && f.sort == "price")
            || matches!(f.sort.as_str(), "payment_total_main" | "remaining_value");
        let mut active = "all";
        let main = self.user["main_currency"].i();
        let (refs, state, mut data, mut trash, choices) = self.read(|u| {
            let mut refs = self.reference_view(u)?;
            let mut state = self.page_summary(u, refs["pages"].items())?;
            let filter = self.q("subscription_page");
            if filter == "unassigned" {
                active = filter;
                f.page = -1
            }
            if let Some(pages) = state["pages"].as_array_mut() {
                for page in pages {
                    if page["id"].text() == filter {
                        f.page = page["id"].i();
                        active = filter
                    }
                    if privacy {
                        page["name"] = format!(
                            "{} {}",
                            self.tf("subscription_page_field_label", "Page"),
                            page["id"].i()
                        )
                        .into()
                    }
                }
            }
            state["currentFilter"] = active.into();
            let load = if derived || window.requested == "all" || state["counts"]["all"].i() <= PAGE_THRESHOLD as i64 {
                CardLoad::All
            } else if full {
                CardLoad::WithMenu
            } else if window.search.is_empty() && f.sort != "price" {
                CardLoad::OrderedIds
            } else {
                CardLoad::Fragment
            };
            let data = u.list_cards(&f, main, load, |mut subs| {
                if full {
                    mark_menu(&mut refs, &subs, privacy)
                }
                if derived {
                    return subs;
                }
                if f.sort == "price" {
                    by_price(
                        &mut subs,
                        &index(&refs["currencies"]),
                        main,
                        f.bottom,
                        self.settings["monthly_price"].yes(),
                    )
                }
                if !privacy && subs.len() > PAGE_THRESHOLD {
                    subs.sort_by_key(|s| s["cycle"].i() == 5)
                }
                window.select(subs, |s| {
                    if privacy {
                        self.masked(s)["name"].text()
                    } else {
                        decoded(s["name"].s())
                    }
                })
            })?;
            let trash = if full {
                u.rows(
                    "SELECT \
                     id,name,price,currency_id,logo,trashed_at,scheduled_delete_at,CAST(next_payment \
                     AS TEXT) AS next_payment,exclude_from_stats FROM subscriptions WHERE user_id=? \
                     AND lifecycle_status='trashed' ORDER BY trashed_at DESC,id DESC",
                    bind![u.uid],
                )?
            } else {
                vec![]
            };
            // The replacement picker is hidden unless a subscription is
            // inactive. Send compact data, not a second list of DOM nodes.
            let mut choices = Vec::new();
            if full {
                let mut query = u.conn.prepare_cached(
                    "SELECT id, name FROM subscriptions WHERE user_id=? AND inactive=0 AND
                     lifecycle_status='active' ORDER BY name COLLATE NOCASE,id",
                )?;
                let mut rows = query.query([u.uid])?;
                while let Some(row) = rows.next()? {
                    let id = row.get::<_, i64>(0)?;
                    let name = if privacy {
                        self.masked(&json!({"id":id})).take_key("name")
                    } else {
                        decoded(row.get_ref(1)?.as_str().unwrap_or_default()).into()
                    };
                    choices.push(json!([id.to_string(), name]));
                }
            }
            Ok((refs, state, data, trash, choices))
        })?;
        v.extend_from(refs);
        v.extend_from(state.clone());
        let mut cards = self.make_cards(&mut data, &f, v, derived);
        if derived {
            cards = window.select(cards, |r| r["name"].text())
        }
        self.card_groups(&mut cards, &f.sort, v);
        // Keep only presentation data after filtering, ordering and grouping.
        for card in &mut cards {
            if let Some(fields) = card.as_object_mut() {
                fields.retain(|name, _| {
                    !matches!(
                        name.as_str(),
                        "user_id"
                            | "cycle"
                            | "frequency"
                            | "price"
                            | "currency_id"
                            | "start_date"
                            | "cancellation_date"
                            | "next_payment"
                            | "anchor_date"
                            | "inactive"
                            | "sort_order"
                            | "notify"
                            | "notify_days_before"
                            | "replacement_subscription_id"
                            | "detail_image"
                            | "detail_image_urls"
                            | "lifecycle_status"
                            | "trashed_at"
                            | "scheduled_delete_at"
                            | "manual_cycle_used_value_main"
                            | "manual_cycle_used_value_cycle_start"
                            | "subscription_page_id"
                            | "payment_method_id"
                            | "category_id"
                            | "category_ids"
                            | "payer_user_id"
                            | "payer_ids"
                            | "logo_text_color"
                            | "payment_total_main"
                            | "remaining_value"
                    )
                });
            }
        }
        v["cards"] = J::Array(cards);
        // Pre-upgrade tabs render fragments directly and cannot activate <template>.
        // Negotiate only the fragment format. Full pages always load the matching JS.
        v["deferCardDetails"] = (full || self.q("defer_details") == "1").into();
        v["state"] = state;
        v.extend_from(json!({
            "pager": window,
            "filter": active,
            "filters": f,
            "sort": f.sort,
            "mobile": self.settings["mobile_nav"].yes(),
            "settings": self.settings
        }));
        if !full {
            return Ok(());
        }
        let rates = index(&v["currencies"]);
        let currency = lookup(&rates, main);
        for r in &mut trash {
            if privacy {
                *r = self.masked(r)
            }
            r["name"] = decoded(r["name"].s()).into();
            r["logo"] = logo_url(&r["logo"]).into();
            r["price"] = money_code(
                r["price"].f(),
                lookup(&rates, r["currency_id"].i())["code"].s(),
            )
            .into();
        }
        let lang = if v["zh"].yes() { "zh" } else { "en" };
        let pref = self.subscription_preferences();
        let actions: Vec<J> = ["bold", "italic", "list", "link"]
            .into_iter()
            .zip(["bold", "italic", "list-ul", "link"])
            .map(|(k, icon)| {
                json!({
                    "action": k,
                    "label": self.t(&format!("notes_{k}")),
                    "icon": icon
                })
            })
            .collect();
        v["choices"] = J::Array(choices);
        v.extend_from(json!({
            "noCategory": uncategorized(v["categories"].items()),
            "preferences": pref,
            "columns": pref["displayColumns"],
            "visible": pref["valueVisibility"],
            "trash": trash,
            "strings": self.page_labels(),
            "bulk": BULK[lang],
            "pageNameMax": 40,
            "group": self.group(),
            "canUpload": self.group()!="free",
            "policy": self.media_policy(),
            "timezone": self.settings["user_timezone"].s(),
            "tools": actions,
            "add": self.req.query.contains_key("add"),
            "cycles": self.cycles(),
            "mainSymbol": currency["symbol"].or_text(currency["code"].s())
        }));
        Ok(())
    }

    pub fn list_fragment(&self) -> Web {
        let mut v = self.base_view();
        self.subscription_page(&mut v, false)?;
        if self.q("format") == "json" {
            self.success(json!({
                "html": render("cards-fragment.html",&v)?,
                "current_filter": v["filter"],
                "visible_count": v["cards"].items().len(),
                "pager": v["pager"],
                "pages": v["pages"],
                "counts": v["counts"]
            }))
        } else {
            self.html("cards-fragment.html", &v)
        }
    }

    fn make_cards(&self, data: &mut CardList, f: &Filter, v: &J, derived: bool) -> Vec<J> {
        let members = index(&v["members"]);
        let categories = index(&v["categories"]);
        let methods = index(&v["paymentMethods"]);
        let fx = index(&v["currencies"]);
        let mut cards = Vec::with_capacity(data.subs.len());
        for mut sub in std::mem::take(&mut data.subs) {
            if self.privacy() {
                sub = self.masked(&sub)
            }
            let id = sub["id"].i();
            let currency = lookup(&fx, sub["currency_id"].i());
            let mut code = currency["code"].s();
            let mut price = sub["price"].f();
            let raw = money_code(price, code);
            if self.settings["convert_currency"].yes() && positive_rate(currency["rate"].f()) {
                price = price_in_main(&sub, &fx, self.user["main_currency"].i());
                code = &data.main_code;
            }
            let once = sub["cycle"].i() == 5;
            let auto = sub["auto_renew"].yes();
            let inactive = sub["inactive"].yes();
            if self.settings["monthly_price"].yes() && !once {
                price = month_value(&sub, price)
            }
            let method = lookup(&methods, sub["payment_method_id"].i());
            let renewal = if once {
                "One-time"
            } else if auto {
                "automatically_renews"
            } else {
                "manual_renewal"
            };
            let mut extra = String::new();
            for (on, tag) in [
                (inactive, " inactive"),
                (!auto, " manual"),
                (once, " one-time"),
                (sub["exclude_from_stats"].yes(), " no-stats"),
            ] {
                if on {
                    extra.push_str(tag)
                }
            }
            let mut url = decoded(sub["url"].s());
            if !url.is_empty() && !url.contains("://") {
                url.insert_str(0, "https://")
            }
            if !web_url(&url) {
                url.clear()
            }
            let display = money_code(price, code);
            if self.settings["show_original_price"].yes() && display != raw {
                sub["original"] = raw.into()
            }
            let notes = sub.take_key("notes");
            if !notes.s().trim().is_empty() {
                sub["rendered"] = decoded(notes.s()).into();
            }
            sub.extend_from(json!({
                "name": decoded(sub["name"].s()),
                "logo": logo_url(&sub["logo"]),
                "logo_variant": logo_url(&sub["logo_variant"]),
                "native": native_theme(&sub),
                "billing_cycle": self.cycle_label(&sub),
                "once": once,
                "renew": !inactive&&!auto&&!once,
                "due_date": sub["next_payment"],
                "displayDate": self.display_date(sub["next_payment"].s()),
                "displayPrice": display,
                "price": price,
                "extra": extra,
                "renewalTitle": self.t(renewal),
                "payment_method_icon": logo_url(&method["icon"]),
                "payment_method_name": method["name"].s(),
                "categories": rel_names(&categories,&sub["category_ids"]),
                "payers": rel_names(&members,&sub["payer_ids"]),
                "progress": 0,
                "total": money_code(0.,&data.main_code),
                "url": url
            }));
            if !self.privacy() {
                self.card_details(&mut sub, id, data, &fx)
            }
            cards.push(sub)
        }
        cards.sort_by(|a, b| {
            a["once"].yes().cmp(&b["once"].yes()).then_with(|| {
                if !derived {
                    return std::cmp::Ordering::Equal;
                }
                (f.bottom && a["inactive"].yes())
                    .cmp(&(f.bottom && b["inactive"].yes()))
                    .then_with(|| b[&f.sort].f().total_cmp(&a[&f.sort].f()))
            })
        });
        cards
    }

    fn card_groups(&self, cards: &mut [J], sort: &str, v: &J) {
        let group = match sort {
            "payer_user_id" => Some(index(&v["members"])),
            "category_id" => Some(index(&v["categories"])),
            "payment_method_id" => Some(index(&v["paymentMethods"])),
            _ => None,
        };
        let mut last = -1;
        let mut once = false;
        for card in cards {
            let mut titles = vec![];
            if card["once"].yes() && !once {
                titles.push(self.tf("lifetime_purchases", "Lifetime Purchases"));
                once = true;
                last = -1
            }
            let key = card[sort].i();
            if let Some(ref refs) = group
                && key != last
            {
                if let Some(r) = refs.get(&key) {
                    titles.push(r["name"].text())
                }
                last = key
            }
            card["titles"] = json!(titles)
        }
    }

    fn card_details(&self, card: &mut J, id: i64, data: &CardList, fx: &ById) {
        let facts = &data.facts[&id];
        let uploads: Vec<J> = facts
            .images
            .iter()
            .map(|img| self.image_data(img))
            .collect();
        let urls = card["detail_image_urls"].parse_or(J::Null);
        let external: Vec<_> = urls
            .items()
            .iter()
            .map(Fields::s)
            .filter(|s| web_url(s))
            .collect();
        card["mediaCount"] = (uploads.len() + external.len()).into();
        card["uploads"] = J::Array(uploads);
        card["external"] = json!(external);
        let labels: Vec<J> = data
            .rules
            .get(&id)
            .into_iter()
            .flatten()
            .map(|r| {
                let label = format!(
                    "{} · {}",
                    rule_text(&r.omit("note"), &self.lang),
                    money_code(r["price"].f(), lookup(fx, r["currency_id"].i())["code"].s())
                );
                json!({"label": label, "note": decoded(r["note"].s())})
            })
            .collect();
        card["ruleCount"] = self
            .msg(
                "subscription_price_rules_count_dynamic",
                &[labels.len().into()],
            )
            .into();
        card["rules"] = J::Array(labels);
        card["canPay"] = (!card["inactive"].yes() && date(card["due_date"].s()).is_some()).into();
        card["paid"] = facts.due_paid.into();
        card["undo"] = facts.undo.into();
        if facts.count > 0 {
            card["paymentCount"] = self
                .msg(
                    "subscription_payment_history_count_dynamic",
                    &[facts.count.into()],
                )
                .into();
            card["latest"] = facts.latest_date.clone().into();
            card["latestLabel"] = money_code(facts.latest_amount, &facts.latest_code).into();
        }
        let main = &data.main_code;
        card["payment_total_main"] = facts.total.into();
        card["total"] = if !facts.missing_rate {
            money_code(facts.total, main)
        } else if !facts.mixed && !facts.code.is_empty() {
            money_code(facts.original, &facts.code)
        } else {
            self.t("subscription_payment_exchange_rate_missing")
        }
        .into();
        let w = &facts.window;
        card["progress"] = w.progress.clamp(0, 100).into();
        let val = cycle_value(card, w, &facts.effective, &facts.current);
        if !val["available"].yes() {
            return;
        }
        let amount = val["remaining_value_main"].f();
        card["remaining_value"] = amount.into();
        card["remaining"] = money_code(amount, main).into();
        card["days"] = self
            .msg(
                "subscription_remaining_value_days_dynamic",
                &[
                    w.remaining_days.into(),
                    w.total_days.into(),
                    format!(
                        "{:.2}",
                        100. * w.remaining_days as f64 / w.total_days.max(1) as f64
                    )
                    .into(),
                ],
            )
            .into();
        card["source"] = if val["from_ledger"].yes() {
            self.t("subscription_payment_latest_record")
        } else {
            rule_text(&facts.effective["matched_rule"], &self.lang)
        }
        .into();
        let used = val["manual_used_value_main"].f();
        if used > 0. {
            card["used"] = money_code(used, main).into();
            card["unused"] = money_code(val["current_cycle_value_main"].f() - used, main).into();
            card["mode"] = self.t("subscription_manual_used_value_manual_badge").into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filtered_page_never_searches_hidden_names() {
        let mut w = CardWindow {
            requested: "9".into(),
            search: "secret".into(),
            ..Default::default()
        };
        let rows: Vec<J> = (0..100)
            .map(|id| json!({"id": id, "name": "secret"}))
            .collect();
        let visible = w.select(rows.clone(), |_| "Sample".into());
        assert!(visible.is_empty());
        assert_eq!((w.current, w.first, w.last, w.pages), (1, 0, 0, 1));
        assert_eq!(w.select(rows, |s| s["name"].text()).len(), 4);
        assert_eq!((w.current, w.first, w.last, w.pages), (3, 97, 100, 3))
    }

    #[test]
    fn page_filter_keeps_payment_and_window_on_the_selected_subscription() -> Result<()> {
        let (_dir, db) = fixture::fresh();
        fixture::seed_accounts(&db)?;
        db.write(1, |u| {
            let mut last = 0;
            for i in 0..=PAGE_THRESHOLD {
                let sub = agent_tests::sample()
                    .merge(json!({"name": format!("Card {i}"), "price": 1000-i}));
                last = u.save_sub(&J::Null, &sub)?;
            }
            u.save_payment(
                last,
                0,
                &json!({
                    "amount_original": 5,
                    "currency_id": 100,
                    "due_date": "2024-01-31",
                    "paid_at": "2024-01-31"
                }),
                false,
            )?;
            for (load, page, search) in [
                (CardLoad::All, "3", ""),
                (CardLoad::WithMenu, "3", ""),
                (CardLoad::OrderedIds, "3", ""),
                (CardLoad::Fragment, "1", "card 96"),
            ] {
                let mut w = CardWindow {
                    requested: page.into(),
                    search: search.into(),
                    ..Default::default()
                };
                let data = u.list_cards(
                    &Filter {
                        sort: "id".into(),
                        ..Default::default()
                    },
                    100,
                    load,
                    |mut subs| {
                        if load != CardLoad::All {
                            assert!(subs.iter().all(|row| !row.has("notes")));
                        }
                        subs.sort_by_key(|r| r["id"].i());
                        w.select(subs, |r| r["name"].text())
                    },
                )?;
                assert_eq!(w.current.to_string(), page);
                assert_eq!(data.subs.len(), 1);
                assert_eq!(data.subs[0]["id"], last);
                assert!(data.subs[0].has("notes"));
                assert_eq!(data.subs[0]["payer_ids"], json!([100]));
                assert_eq!(data.subs[0]["category_ids"], json!([100]));
                assert_eq!(data.facts.len(), 1);
                let fact = &data.facts[&last];
                assert!(fact.due_paid && fact.window.available && !fact.effective.is_null());
                assert_eq!((fact.count, fact.total, fact.latest_amount), (1, 5., 5.));
            }
            Ok(())
        })
    }
}
