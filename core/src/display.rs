//! Shared account projections for HTML, fragments and the mobile application.
use crate::*;
pub const LOGO_FOLDER: &str = "images/uploads/logos/";
pub const PRIVATE_MEDIA: &str = "images/uploads/logos/subscription-media/";
pub const MEDIA_PATHS: [&str; 3] = ["path", "preview_path", "thumbnail_path"];
pub const CYCLES: [&str; 5] = ["Daily", "Weekly", "Monthly", "Yearly", "One-time"];
const UNITS: [&str; 5] = ["days", "weeks", "months", "years", "One-time"];
pub fn money_code(value: f64, code: &str) -> String {
    let symbol = match code {
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        "JPY" | "CNY" => "¥",
        "INR" => "₹",
        "KRW" => "₩",
        "TWD" => "NT$",
        "HKD" => "HK$",
        _ => return format!("{code} {value:.2}"),
    };
    format!("{symbol}{value:.2}")
}

pub fn logo_url(value: &J) -> String {
    let raw = value.s().trim();
    if (raw.starts_with("images/") && !raw.contains("..") && !raw.contains('\\'))
        || (raw.starts_with("https://") && web_url(raw))
    {
        return raw.to_owned();
    }
    if raw.is_empty() || raw.contains(['/', '\\', '?', '#']) || raw == "." || raw == ".." {
        return String::new();
    }
    format!("{LOGO_FOLDER}{raw}")
}

pub fn native_theme(sub: &J) -> &'static str {
    if sub["logo_text_color"] == "dark" {
        "light"
    } else {
        "dark"
    }
}

pub fn rule_text(rule: &J, lang: &str) -> String {
    if rule.is_null() {
        return tr(lang, "metric_explanation_regular_price_source", "");
    }
    let note = rule["note"].s().trim();
    if !note.is_empty() {
        return note.to_owned();
    }
    match rule["rule_type"].s() {
        "date_range" => format!("{} – {}", rule["start_date"].s(), rule["end_date"].s()),
        "one_time" => rule["start_date"].text(),
        _ if lang.starts_with("zh") => format!("前 {} 期", rule["max_cycles"].text()),
        _ => format!("First {} cycles", rule["max_cycles"].text()),
    }
}

pub fn valid_media(rel: &str) -> bool {
    let Some(sub) = rel.strip_prefix(PRIVATE_MEDIA) else {
        return false;
    };
    !rel.contains(['\\', '\0'])
        && !rel.contains("/.")
        && rel.len() <= 1024
        && sub.split('/').count() <= 3
        && !sub.split('/').any(str::is_empty)
        && matches!(
            sub.rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .as_deref(),
            Some("png" | "jpeg" | "jpg" | "webp" | "gif")
        )
}

impl App {
    pub fn open_media(&self, rel: &str) -> Result<fs::File> {
        if !valid_media(rel) {
            return Err(missing("Image"));
        }
        open_in(&self.root, rel)
    }
}

pub fn bytes_label(n: i64) -> String {
    if n < 1 {
        return String::new();
    }
    if n < 1024 {
        return format!("{n} B");
    }
    let mut val = n as f64;
    for unit in ["KB", "MB", "GB", "TB"] {
        val /= 1024.;
        if val < 1024. {
            return format!("{val:.1} {unit}");
        }
    }
    String::new()
}

pub fn image_data(image: &J) -> J {
    let base = format!(
        "endpoints/media/subscriptionimage.php?id={}&variant=",
        image["id"].i()
    );
    image
        .omit("path preview_path thumbnail_path user_id")
        .merge(json!({
            "thumbnail_url": format!("{base}thumbnail"),
            "preview_url": format!("{base}preview"),
            "original_url": format!("{base}original"),
            "access_url": format!("{base}preview"),
            "download_url": format!("{base}original&download=1")
        }))
}

pub fn index(items: &J) -> ById {
    by_id(items.items().to_vec())
}

pub fn lookup(items: &ById, id: i64) -> &J {
    items.get(&id).unwrap_or(&J::Null)
}

pub fn layout_mode(value: &J) -> &'static str {
    if value == "grid" { "grid" } else { "focus" }
}

impl Unit<'_> {
    pub fn settings(&self, values: &J) -> Result<()> {
        self.update_setting("settings", values)
    }
}

impl Page<'_> {
    pub fn image_data(&self, image: &J) -> J {
        let mut r = image_data(image);
        let mut variants = json!({});
        for (key, col) in ["original", "preview", "thumbnail"]
            .into_iter()
            .zip(MEDIA_PATHS)
        {
            let name = image[col].or_text(image["path"].s());
            let mut n = image["file_size"].i();
            let reused = name == image["path"].s();
            if (!reused || n < 1)
                && let Ok(f) = self.app.open_media(&name)
                && let Ok(meta) = f.metadata()
            {
                n = meta.len() as i64
            }
            let label = bytes_label(n);
            r[format!("{key}_size_bytes")] = n.into();
            r[format!("{key}_size_label")] = json!(label);
            r[format!("{key}_reused_original")] = reused.into();
            variants[key] = json!({"bytes": n, "label": label});
        }
        r["variant_sizes"] = variants;
        r
    }

    pub fn group(&self) -> &'static str {
        if self.uid == 1 {
            "admin"
        } else if self.user["user_group"] == "trusted" {
            "trusted"
        } else {
            "free"
        }
    }

    pub fn reference_view(&self, u: &Unit) -> Result<J> {
        let mut result = json!({});
        for (key, table, label, order) in [
            ("members", "household", "member", "id"),
            ("categories", "categories", "category", "\"order\",id"),
            ("currencies", "currencies", "", "id"),
            (
                "paymentMethods",
                "payment_methods",
                "payment_method",
                "\"order\",id",
            ),
            ("pages", "subscription_pages", "page", "sort_order,id"),
        ] {
            let mut rows = u.rows(
                &format!("SELECT * FROM {table} WHERE user_id=? ORDER BY {order}"),
                bind![u.uid],
            )?;
            for r in &mut rows {
                if table != "subscription_pages" {
                    r["name"] = decoded(r["name"].s()).into()
                }
                if table == "currencies" {
                    r["symbol"] = decoded(r["symbol"].s()).into()
                } else if self.privacy() {
                    r["name"] = format!("{} {}", self.t(label), r["id"].i()).into();
                    if table == "payment_methods" {
                        r["icon"] = json!("images/uploads/icons/banktransfer.png")
                    }
                    r.take_key("email");
                }
            }
            result[key] = J::Array(rows);
        }
        Ok(result)
    }

    pub fn cycles(&self) -> Vec<J> {
        CYCLES
            .iter()
            .enumerate()
            .map(|(i, k)| json!({"id": i+1, "name": self.t(k)}))
            .collect()
    }

    pub fn cycle_label(&self, sub: &J) -> String {
        let (n, f) = (sub["cycle"].i(), sub["frequency"].i());
        if !(1..=5).contains(&n) {
            return self.tf("unknown", "Unknown");
        }
        let idx = n as usize - 1;
        if f < 2 || n == 5 {
            self.t(CYCLES[idx])
        } else {
            format!("{f} {}", self.t(UNITS[idx]))
        }
    }

    pub fn display_date(&self, s: &str) -> String {
        let Some(day) = date(s) else {
            return s.to_owned();
        };
        if self.lang.starts_with("zh") {
            day.strftime("%Y年%-m月%-d日").to_string()
        } else if self.lang == "en" {
            day.strftime("%b %-d, %Y").to_string()
        } else {
            day.to_string()
        }
    }

    pub fn lookups<'a>(&self, refs: &J, subs: impl Iterator<Item = &'a J>) -> J {
        let mut labels = json!({"inactive": self.t("disabled"), "one_time": self.t("One-time")});
        for k in [
            "automatic",
            "manual_renewal",
            "enabled",
            "disabled",
            "on_due_date",
            "day_before",
            "days_before",
            "none",
        ] {
            labels[k] = self.t(k).into()
        }
        let mut cycles = json!({});
        for (i, k) in CYCLES.iter().enumerate() {
            cycles[(i + 1).to_string()] = json!({"one": self.t(k), "many": self.t(UNITS[i])})
        }
        let mut look = json!({"cycles": cycles, "i18n": labels, "subscriptionNames": {}});
        for key in [
            "members",
            "categories",
            "currencies",
            "paymentMethods",
            "pages",
        ] {
            let mut rows = json!({});
            for r in refs[key].items() {
                rows[r["id"].text()] = match key {
                    "currencies" => r.pick("symbol code"),
                    "paymentMethods" => r.pick("name icon"),
                    _ => r["name"].clone(),
                }
            }
            look[key] = rows;
        }
        for sub in subs {
            look["subscriptionNames"][sub["id"].text()] = decoded(sub["name"].s()).into()
        }
        look
    }

    pub fn masked(&self, sub: &J) -> J {
        let id = sub["id"].i();
        let seed = u32::from_str_radix(&sha(format!("{}|{id}", self.session))[..8], 16)
            .unwrap_or_default();
        let (name, notes) = if self.lang.starts_with("zh") {
            ("示例订阅", "仅供截图的虚构内容")
        } else {
            ("Sample subscription", "Fictional subscription data")
        };
        let start =
            shift_month(month_start(self.today()), -1) + days(i64::from(self.today().day()) - 1);
        json!({
            "id": id,
            "name": format!("{name} {:03}",seed%1000),
            "notes": notes,
            "notes_html": notes,
            "logo": "",
            "price": (1+seed%1000)as f64/10.,
            "url": "",
            "currency_id": self.user["main_currency"],
            "currency": "¤",
            "cycle": 3,
            "frequency": 1,
            "auto_renew": seed%2,
            "start_date": start.to_string(),
            "next_payment": (self.today()+days(i64::from(seed%27+1))).to_string(),
            "inactive": 0,
            "category_ids": sub["category_ids"].ids(),
            "payer_ids": sub["payer_ids"].ids(),
            "detail_image_urls": [],
            "price_rules": [],
            "payment_records": [],
            "uploaded_images": []
        })
    }

    pub fn page_summary(&self, u: &Unit, pages: &[J]) -> Result<J> {
        let hide = self.settings["hide_disabled"].yes();
        let main = self.user["main_currency"].i();
        let mut counts = HashMap::<i64, i64>::new();
        let mut monthly = HashMap::<i64, f64>::new();
        let mut missing_rate = HashSet::new();
        let mut total = 0;
        let groups = u.rows(
            "SELECT coalesce(s.subscription_page_id,0) AS \
             page,s.cycle,s.frequency,s.currency_id,c.rate,
   count(*) AS n,sum(CASE WHEN s.inactive=0 AND s.exclude_from_stats=0 AND \
             s.cycle<>5 THEN s.price ELSE 0 END) AS price
             FROM subscriptions s LEFT JOIN currencies c ON c.user_id=s.user_id AND \
             s.currency_id=c.id
             WHERE s.user_id=? AND s.lifecycle_status='active' AND (?=0 OR s.inactive=0)
             GROUP BY 1,s.cycle,s.frequency,s.currency_id",
            bind![u.uid, hide],
        )?;
        for row in groups {
            let (id, n) = (row["page"].i(), row["n"].i());
            *counts.entry(id).or_default() += n;
            total += n;
            if self.privacy() || row["price"].f() == 0. {
                continue;
            }
            let rate = if row["currency_id"].i() == main {
                1.
            } else {
                row["rate"].f()
            };
            if rate <= 0. {
                missing_rate.extend([id, -1]);
                continue;
            }
            let amount = month_value(&row, row["price"].f() / rate);
            *monthly.entry(id).or_default() += amount;
            *monthly.entry(-1).or_default() += amount;
        }
        let code = if !self.privacy() && !pages.is_empty() {
            u.val(
                "SELECT code FROM currencies WHERE id=? AND user_id=?",
                bind![main, u.uid],
            )?
            .text()
        } else {
            String::new()
        };
        let suffix = if self.lang == "en" {
            "mo".to_owned()
        } else {
            self.t("monthly")
        };
        let display = |id: i64| {
            if code.is_empty() {
                String::new()
            } else if missing_rate.contains(&id) {
                "—".to_owned()
            } else {
                format!(
                    "{} / {suffix}",
                    money_code(*monthly.get(&id).unwrap_or(&0.), &code)
                )
            }
        };
        let mut rows = pages.to_vec();
        for r in &mut rows {
            let id = r["id"].i();
            r["subscription_count"] = counts.get(&id).copied().unwrap_or_default().into();
            r["monthly_total"] = display(id).into()
        }
        Ok(json!({
            "pages": rows,
            "counts": {
                "all": total,
                "unassigned": counts.get(&0).copied().unwrap_or_default(),
                "monthly_all": display(-1),
                "monthly_unassigned": display(0)
            }
        }))
    }
}
