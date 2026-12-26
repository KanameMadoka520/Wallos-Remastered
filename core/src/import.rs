//! Each document has a private ID namespace. Validate the complete graph,
//! decode files to new random names, and re-check the revision before making
//! the single transaction that replaces the caller's data.
use crate::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
const TABLES: [&str; 6] = [
    "currencies",
    "categories",
    "household",
    "payment_methods",
    "folders",
    "subscriptions",
];
const REPLACEABLE: [&str; 10] = [
    "subscription_payment_records",
    "subscription_price_rules",
    "subscription_uploaded_images",
    "subscriptions",
    "subscription_pages",
    "categories",
    "household",
    "payment_methods",
    "currencies",
    "total_yearly_cost",
];
struct Import<'a> {
    doc: &'a J,
    ids: HashMap<&'static str, HashMap<i64, i64>>,
    logos: HashMap<String, String>,
    files: HashMap<i64, Vec<J>>,
    old_logos: HashSet<String>,
    media: MediaChanges,
    decoded: usize,
    pixels: u64,
}

fn text(v: &J, limit: usize) -> Result<&str> {
    if v.is_null() {
        return Ok("");
    }
    v.as_str()
        .filter(|s| s.len() <= limit && !s.contains('\0'))
        .ok_or_else(|| invalid("Invalid text value in account data."))
}

fn rows(v: &J, limit: usize) -> Result<&[J]> {
    if v.is_null() {
        return Ok(&[]);
    }
    if !v.is_array() || v.items().len() > limit {
        return Err(invalid("Invalid list in account data."));
    }
    if v.items().iter().any(|r| !r.is_object()) {
        return Err(invalid("Invalid record."));
    }
    Ok(v.items())
}

fn timestamp(v: &J) -> Result<&str> {
    let s = text(v, 40)?;
    if s.is_empty() || DateTime::strptime("%F %T", s).is_ok() || s.parse::<Timestamp>().is_ok() {
        return Ok(s);
    }
    Err(invalid("Invalid timestamp."))
}

fn nullable_date(v: &J) -> Result<J> {
    if v.is_null() || v == "" {
        return Ok(J::Null);
    }
    if date(v.s()).is_none() {
        return Err(invalid("Invalid date in account data."));
    }
    Ok(v.clone())
}

impl Page<'_> {
    pub fn replace_data(&self, doc: &J) -> Result<J> {
        let mut plan = Import::new(self.app, doc)?;
        let rev = self.read(|u| u.transfer_revision())?;
        plan.prepare_images(self)?;
        let result = self.write(|u| {
            if u.transfer_revision()? != rev {
                return Err(conflict());
            }
            plan.apply(self, u)
        })?;
        plan.media.commit(self.app);
        self.app.remove_unlinked_logos(plan.old_logos);
        Ok(result)
    }
}

impl Unit<'_> {
    fn transfer_revision(&self) -> Result<String> {
        let mut parts = json!({"budget": self.budget()?});
        for table in REPLACEABLE {
            parts[table] = version(&J::Array(self.rows(
                &format!("SELECT * FROM {table} WHERE user_id=? ORDER BY id"),
                bind![self.uid],
            )?))
            .into();
        }
        for table in ["subscription_categories", "subscription_payers"] {
            parts[table] =
                version(&J::Array(self.rows(&format!("SELECT l.* FROM {table} l JOIN subscriptions s ON s.id=l.subscription_id WHERE \
                                    s.user_id=? ORDER BY s.id,l.position"), bind![self.uid])?)).into()
        }
        Ok(version(&parts))
    }
}

impl<'a> Import<'a> {
    fn new(app: &App, doc: &'a J) -> Result<Self> {
        if doc["format"] != DATA_FORMAT || doc["version"].i() != 1 {
            return Err(invalid(
                "Choose an unmodified wallos-user-data version 1 document.",
            ));
        }
        let ext = &doc["remastered"];
        if !ext.is_null() && (ext["version"].i() != 1 || !ext["embedded"].yes()) {
            return Err(invalid("This file is incomplete or from a newer release."));
        }
        let mut ids = HashMap::new();
        for key in TABLES {
            if doc[key].is_null() {
                return Err(invalid(format!("Missing {key} list.")));
            }
            let mut seen = HashMap::new();
            for r in rows(&doc[key], 5000)? {
                if !r["id"].is_i64() {
                    return Err(invalid("Invalid record ID."));
                }
                if seen.insert(r["id"].id()?, 0).is_some() {
                    return Err(invalid(format!("Repeated record ID in {key}.")));
                }
            }
            ids.insert(key, seen);
        }
        if !ids["currencies"].contains_key(&doc["main_currency"].id()?) {
            return Err(invalid("Missing main currency."));
        }
        rows(&doc["cost_history"], 50000)?;
        Ok(Self {
            doc,
            ids,
            logos: HashMap::new(),
            files: HashMap::new(),
            old_logos: HashSet::new(),
            media: MediaChanges::new(app),
            decoded: 0,
            pixels: 0,
        })
    }

    fn reference(&self, table: &str, v: &J) -> Result<i64> {
        self.ids[table]
            .get(&v.id()?)
            .copied()
            .filter(|&id| id > 0)
            .ok_or_else(|| invalid(format!("Missing reference in {table}.")))
    }

    fn optional(&self, table: &str, v: &J) -> Result<J> {
        if matches!(v.text().as_str(), "" | "0") {
            return Ok(J::Null);
        }
        Ok(self.reference(table, v)?.into())
    }

    fn ref_list(&self, table: &str, list: &J) -> Result<Vec<i64>> {
        if !list.is_null() && !list.is_array() {
            return Err(invalid("Expected reference list."));
        }
        let mut out = vec![];
        for item in list.items() {
            let id = self.reference(table, item)?;
            if !out.contains(&id) {
                out.push(id)
            }
            if out.len() > 100 {
                return Err(invalid("Too many references."));
            }
        }
        if out.is_empty() {
            let first = self.doc[table]
                .items()
                .first()
                .ok_or_else(|| invalid(format!("A subscription needs an entry in {table}.")))?;
            out.push(self.reference(table, &first["id"])?);
        }
        Ok(out)
    }

    fn picture(&mut self, name: &str, max: usize, logo: bool) -> Result<Vec<u8>> {
        let data = self.doc["images"][name].s();
        if data.is_empty() || data.len() > max.div_ceil(3) * 4 {
            return Err(invalid("Missing or oversized account image."));
        }
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| invalid("Invalid account image."))?;
        if bytes.len() > max {
            return Err(invalid("Invalid account image."));
        }
        let bad = || invalid("Invalid image dimensions.");
        let (w, h) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .map_err(|_| bad())?
            .into_dimensions()
            .map_err(|_| bad())?;
        if w == 0 || h == 0 || w > 8000 || h > 8000 || logo && w * h > 16000000 {
            return Err(bad());
        }
        self.decoded += bytes.len();
        self.pixels += u64::from(w * h);
        if self.pixels > 400000000 || self.decoded > 72 << 20 {
            return Err(invalid("Image size limit exceeded."));
        }
        Ok(bytes)
    }

    fn import_logo(&mut self, v: &J) -> Result<()> {
        let name = text(v, 256)?;
        if name.is_empty() || self.logos.contains_key(name) {
            return Ok(());
        }
        if name != basename(name) {
            return Err(invalid("Invalid image reference."));
        }
        let data = self.picture(name, 8 << 20, true)?;
        let kind = {
            let _permit = IMAGE_DECODER.lock();
            read_picture(&data, true)?.1
        };
        self.logos
            .insert(name.to_owned(), self.media.put("", kind, &data[..])?);
        Ok(())
    }

    fn prepare_images(&mut self, p: &Page) -> Result<()> {
        let policy = p.media_policy();
        let doc = self.doc;
        for method in doc["payment_methods"].items() {
            self.import_logo(&method["image"])?
        }
        for sub in doc["subscriptions"].items() {
            self.import_logo(&sub["logo"])?;
            self.import_logo(&sub["logo_variant"])?;
            let id = sub["id"].i();
            let files = rows(&sub["remastered"]["attachments"], 100)?;
            if !files.is_empty()
                && (p.group() == "free"
                    || p.group() == "trusted" && files.len() > policy["limit"].i() as usize)
            {
                return Err(fault(
                    403,
                    "media_limit",
                    "Attachment count exceeds account permissions.",
                ));
            }
            for (i, file) in files.iter().enumerate() {
                let data = self.picture(
                    text(&file["image"], 256)?,
                    policy["bytes"].i() as usize,
                    false,
                )?;
                let mut r = self.media.store_picture(
                    data,
                    text(&file["original_name"], 1024)?,
                    false,
                    false,
                )?;
                r["compressed"] = i64::from(file["compressed"].yes()).into();
                for k in ["upload_sequence", "sort_order"] {
                    r[k] = file[k].or_num(i as i64 + 1).into()
                }
                let created = timestamp(&file["created_at"])?;
                if !created.is_empty() {
                    r["created_at"] = created.into()
                }
                self.files.entry(id).or_default().push(r);
            }
        }
        Ok(())
    }

    fn apply(&mut self, p: &Page, u: &Unit) -> Result<J> {
        let doc = self.doc;
        let removed = u
            .val(
                "SELECT count(*) FROM subscriptions WHERE user_id=?",
                bind![u.uid],
            )?
            .i();
        for r in u.rows(
            "SELECT logo,logo_variant FROM subscriptions WHERE user_id=?1 UNION ALL SELECT \
             icon,NULL FROM payment_methods WHERE user_id=?1",
            bind![u.uid],
        )? {
            for name in r
                .fields()
                .values()
                .map(|v| v.s().trim())
                .filter(|s| !s.is_empty())
            {
                self.old_logos
                    .insert(name.trim_start_matches(LOGO_FOLDER).into());
            }
        }
        self.media.remove = u.rows(
            "SELECT path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE \
             user_id=?",
            bind![u.uid],
        )?;
        let mut keep = HashMap::from([("currencies", u.budget()?["main_currency"].i())]);
        for k in ["categories", "household"] {
            if !doc[k].items().is_empty() {
                keep.insert(
                    k,
                    u.val(
                        &format!("SELECT min(id) FROM {k} WHERE user_id=?"),
                        bind![u.uid],
                    )?
                    .i(),
                );
            }
        }
        for table in REPLACEABLE {
            u.exec(
                &format!("DELETE FROM {table} WHERE user_id=? AND id<>?"),
                bind![u.uid, keep.get(table).copied().unwrap_or(0)],
            )?;
        }
        for table in [
            "subscription_bulk_requests",
            "ai_recommendations",
            "last_exchange_update",
        ] {
            u.exec(
                &format!("DELETE FROM {table} WHERE user_id=?"),
                bind![u.uid],
            )?;
        }
        self.references(u, &keep)?;
        let mut added = json!({});
        for table in TABLES {
            added[table] = doc[table].items().len().into()
        }
        for sub in doc["subscriptions"].items() {
            self.subscription(p, u, sub, &mut added)?
        }
        for sub in doc["subscriptions"].items() {
            let replacement =
                self.optional("subscriptions", &sub["replacement_subscription_id"])?;
            if !replacement.is_null() {
                let id = self.reference("subscriptions", &sub["id"])?;
                if replacement == id || !sub["inactive"].yes() {
                    return Err(invalid("Invalid replacement subscription."));
                }
                u.save(
                    "subscriptions",
                    id,
                    &json!({"replacement_subscription_id": replacement}),
                )?;
            }
        }
        for item in doc["cost_history"].items() {
            let cost = decimal(&item["cost"])?;
            if date(item["date"].s()).is_none() || cost < 0. {
                return Err(invalid("Invalid cost history."));
            }
            u.save(
                "total_yearly_cost",
                0,
                &json!({
                    "date": item["date"],
                    "currency": self.reference("currencies",&item["currency_id"])?.to_string(),
                    "cost": cost
                }),
            )?;
        }
        added["cost_history"] = doc["cost_history"].items().len().into();
        let b = &doc["budget"];
        let values = budget_values(&json!({
            "budget": b["monthly"],
            "yearly_budget": b["yearly"],
            "period_budget": b["period"],
            "budget_period_type": b["period_type"].or_text("monthly"),
            "budget_period_anchor_date": b["period_anchor_date"].or_text(&u.today().to_string()),
            "budget_period_second_day": if b["period_second_day"].is_null(){json!(16)}else{b["period_second_day"].clone()},
            "use_custom_period": b["use_custom_period"].yes()
        }))?;
        u.edit("user", &values, "id=?", bind![u.uid])?;
        Ok(json!({"added": added, "removed_subscriptions": removed, "notes": []}))
    }

    fn references(&mut self, u: &Unit, keep: &HashMap<&str, i64>) -> Result<()> {
        static ICON: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^images/uploads/icons/[A-Za-z0-9._-]+\.png$").unwrap());
        for key in [
            "currencies",
            "categories",
            "household",
            "folders",
            "payment_methods",
        ] {
            let table = if key == "folders" {
                "subscription_pages"
            } else {
                key
            };
            let mut items: Vec<_> = self.doc[key].items().iter().collect();
            let primary = if key == "currencies" {
                self.doc["main_currency"].id()?
            } else {
                self.ids[key].keys().min().copied().unwrap_or_default()
            };
            if key == "currencies" {
                items.sort_by_key(|r| r["id"].i() != primary)
            }
            for (i, item) in items.into_iter().enumerate() {
                let old = item["id"].id()?;
                let local = if old == primary {
                    keep.get(table).copied().unwrap_or_default()
                } else {
                    0
                };
                let mut data = json!({"name": text(&item["name"],1024)?});
                match table {
                    "currencies" => {
                        data["symbol"] = text(&item["symbol"], 64)?.into();
                        data["code"] = text(&item["code"], 16)?.into();
                        data["rate"] = if item["rate"].is_null() || old == primary {
                            1.into()
                        } else {
                            decimal(&item["rate"])?.into()
                        };
                    }
                    "household" => data["email"] = text(&item["email"], 254)?.into(),
                    "subscription_pages" => data["color"] = text(&item["color"], 16)?.into(),
                    "payment_methods" => {
                        data["enabled"] =
                            i64::from(item["enabled"].is_null() || item["enabled"].yes()).into()
                    }
                    _ => {}
                }
                let id = u.write_ref(table, local, &data, true)?;
                self.ids.get_mut(key).unwrap().insert(old, id);
                if matches!(table, "payment_methods" | "categories") {
                    let mut fields = json!({"order": i+1});
                    if table == "payment_methods" {
                        let icon = text(&item["icon"], 255)?;
                        if ICON.is_match(icon) {
                            fields["icon"] = icon.into()
                        } else if let Some(file) = self.logos.get(item["image"].s()) {
                            fields["icon"] = format!("{LOGO_FOLDER}{file}").into()
                        }
                    }
                    u.save(table, id, &fields)?;
                }
            }
        }
        Ok(())
    }

    fn subscription(&mut self, p: &Page, u: &Unit, src: &J, counts: &mut J) -> Result<()> {
        let old = src["id"].id()?;
        let ext = &src["remastered"];
        let cycle = int_range(&src["cycle"].text(), 1, 5)?;
        let mut freq = int_range(&src["frequency"].text(), 1, 366)?;
        if cycle == 5 {
            freq = 1
        }
        let mut raw = text(&src["url"], 4096)?.trim().to_owned();
        if !raw.is_empty()
            && !web_url(&raw)
            && raw.contains('.')
            && !raw.contains(':')
            && web_url(&format!("https://{raw}"))
        {
            raw = format!("https://{raw}")
        }
        let days = if src["notify_days_before"].is_null() {
            -1
        } else {
            int_range(&src["notify_days_before"].text(), -1, 366)?
        };
        let fields = json!({
            "name": text(&src["name"],1024)?,
            "price": decimal(&src["price"])?,
            "currency_id": self.reference("currencies",&src["currency_id"])?,
            "frequency": freq,
            "cycle": cycle,
            "start_date": nullable_date(&src["start_date"])?,
            "next_payment": nullable_date(&src["next_payment"])?,
            "anchor_date": nullable_date(&src["anchor_date"])?,
            "cancellation_date": nullable_date(&src["cancellation_date"])?,
            "payment_method_id": self.optional("payment_methods",&src["payment_method_id"])?,
            "subscription_page_id": self.optional("folders",&src["folder_id"])?,
            "auto_renew": cycle!=5&&src["auto_renew"].yes(),
            "inactive": src["inactive"].yes(),
            "notify": src["notify"].yes(),
            "notify_days_before": days,
            "notes": text(&src["notes"],256<<10)?,
            "url": raw,
            "category_ids": self.ref_list("categories",&src["category_ids"])?,
            "payer_ids": self.ref_list("household",&src["payer_ids"])?,
            "exclude_from_stats": ext["exclude_from_stats"].yes()
        });
        let id = u.copy_sub(&fields)?;
        self.ids.get_mut("subscriptions").unwrap().insert(old, id);
        let mut media = json!({
            "logo": self.logos.get(src["logo"].s()).map(String::as_str).unwrap_or_default()
        });
        if let Some(name) = self.logos.get(src["logo_variant"].s()) {
            media["logo_variant"] = name.clone().into()
        }
        let theme = text(&src["logo_text_color"], 16)?;
        if !theme.is_empty() {
            if !matches!(theme, "black" | "white" | "dark" | "light") && !hex_color(theme) {
                return Err(invalid("Invalid logo theme."));
            }
            media["logo_text_color"] = theme.into();
        }
        if !ext["sort_order"].is_null() {
            media["sort_order"] =
                int_range(&ext["sort_order"].text(), i32::MIN.into(), i32::MAX.into())?.into()
        }
        let detail = text(&ext["detail_image"], 2048)?;
        if !detail.is_empty() {
            if !web_url(detail) {
                return Err(invalid("Invalid external image."));
            }
            media["detail_image"] = detail.into();
        }
        if !ext["detail_image_urls"].is_null() {
            let raw = split_field(&ext["detail_image_urls"])?.join("\n");
            media["detail_image_urls"] = compact(&detail_urls(
                &raw,
                p.media_policy()["external"].i() as usize,
            )?)
            .into();
        }
        if !ext["manual_cycle_used_value_main"].is_null() {
            let value = decimal(&ext["manual_cycle_used_value_main"])?;
            if !(0.0..=1e12).contains(&value) {
                return Err(invalid("Invalid usage."));
            }
            media["manual_cycle_used_value_main"] = value.into();
            media["manual_cycle_used_value_cycle_start"] =
                nullable_date(&ext["manual_cycle_used_value_cycle_start"])?
                    .text()
                    .into();
        }
        u.save("subscriptions", id, &media)?;
        if let Some(files) = self.files.remove(&old) {
            for mut file in files {
                file["subscription_id"] = id.into();
                u.save("subscription_uploaded_images", 0, &file)?;
                counts["attachments"] = (counts["attachments"].i() + 1).into();
            }
        }
        let mut rules = rows(&ext["price_rules"], 100)?.to_vec();
        for r in &mut rules {
            r["currency_id"] = self.reference("currencies", &r["currency_id"])?.into();
            r["note"] = text(&r["note"], 4096)?.into();
        }
        let sub = u.owned("subscriptions", id)?;
        if !rules.is_empty() {
            u.set_rules(&sub, &rules)?
        }
        counts["price_rules"] = (counts["price_rules"].i() + rules.len() as i64).into();
        let payments = rows(&ext["payments"], 50000)?;
        let mut seen = HashSet::new();
        for payment in payments {
            if !seen.insert(payment["due_date"].s()) {
                return Err(invalid("Repeated payment date."));
            }
            self.payment(u, id, payment)?;
        }
        let paid = nullable_date(&src["paid_at"])?;
        if !paid.is_null() && payments.is_empty() {
            let due = src["next_payment"].s();
            let price = u.price(&sub, due)?;
            if positive_rate(price["amount_original"].f()) {
                u.save_payment(
                    id,
                    0,
                    &price.merge(json!({
                        "due_date": due,
                        "paid_at": paid,
                        "payment_method_id": sub["payment_method_id"]
                    })),
                    false,
                )?;
                counts["payments"] = (counts["payments"].i() + 1).into();
            }
        }
        counts["payments"] = (counts["payments"].i() + payments.len() as i64).into();
        match ext["lifecycle_status"].or_text("active").as_str() {
            "active" => {}
            "trashed" => {
                let trash = timestamp(&ext["trashed_at"])?;
                let scheduled = timestamp(&ext["scheduled_delete_at"])?;
                if trash.is_empty() || scheduled.is_empty() || trash > scheduled {
                    return Err(invalid("Invalid recycle bin dates."));
                }
                u.save(
                    "subscriptions",
                    id,
                    &json!({
                        "lifecycle_status": "trashed",
                        "trashed_at": trash,
                        "scheduled_delete_at": scheduled
                    }),
                )?;
            }
            _ => return Err(invalid("Invalid lifecycle state.")),
        }
        Ok(())
    }
    // Historical amounts and FX snapshots are not today's exchange rates.
    fn payment(&self, u: &Unit, id: i64, v: &J) -> Result<()> {
        if date(v["due_date"].s()).is_none()
            || date(v["paid_at"].s()).is_none()
            || v["status"] != "paid"
        {
            return Err(invalid("Invalid payment record."));
        }
        let mut data = json!({
            "subscription_id": id,
            "paid_at": v["paid_at"],
            "due_date": v["due_date"],
            "currency_id": self.reference("currencies",&v["currency_id"])?,
            "payment_method_id": self.optional("payment_methods",&v["payment_method_id"])?.i(),
            "note": text(&v["note"],65536)?,
            "status": "paid"
        });
        for k in ["currency_code_snapshot", "main_currency_code_snapshot"] {
            let code = text(&v[k], 16)?;
            if !(2..=12).contains(&code.len())
                || !code
                    .bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            {
                return Err(invalid("Invalid payment currency."));
            }
            data[k] = code.into()
        }
        for k in [
            "amount_original",
            "amount_main_snapshot",
            "fx_rate_to_main_snapshot",
        ] {
            let n = decimal(&v[k])?;
            if !positive_rate(n) {
                return Err(invalid("Invalid payment snapshot."));
            }
            data[k] = n.into()
        }
        let created = timestamp(&v["created_at"])?;
        if !created.is_empty() {
            data["created_at"] = created.into()
        }
        u.save("subscription_payment_records", 0, &data)?;
        Ok(())
    }
}
