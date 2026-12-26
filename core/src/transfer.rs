//! User-scoped Wallos v1 JSON with Remastered extensions for full history,
//! price rules, lifecycle, attachment metadata and manual usage. Never export
//! credentials or account settings. Read media after releasing the DB reader.
use crate::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
pub const DATA_FORMAT: &str = "wallos-user-data";
const DOCUMENT_LIMIT: usize = 112 << 20;
static TRANSFERS: Mutex<()> = Mutex::new(());
fn transfer_slot() -> Result<parking_lot::MutexGuard<'static, ()>> {
    TRANSFERS
        .try_lock()
        .ok_or_else(|| fault(429, "busy", "Another data transfer is in progress."))
}

fn export_size() -> Fault {
    fault(413, "export_size", "Use a full backup for this account.")
}

#[derive(Default)]
struct ExportFiles(BTreeMap<String, (String, usize)>);
impl ExportFiles {
    fn logo(&mut self, v: &J) -> J {
        let name = v.s().trim().trim_start_matches(LOGO_FOLDER);
        if name != basename(name) || !valid_logo(name) {
            return J::Null;
        }
        self.0.insert(name.into(), (name.into(), 8 << 20));
        name.into()
    }

    fn images(self, root: &Path) -> Result<J> {
        let mut remaining = 72 << 20;
        let mut images = json!({});
        for (key, (rel, limit)) in self.0 {
            let f = open_in(root, &rel).map_err(|_| {
                fault(
                    409,
                    "file_missing",
                    "An account image is missing. Check the media volume before exporting.",
                )
            })?;
            let info = f.metadata()?;
            if !info.is_file() || info.len() == 0 || info.len() > limit.min(remaining) as u64 {
                return Err(export_size());
            }
            let bytes = read_limit(f, info.len() as usize)?;
            remaining -= bytes.len();
            images[key] = STANDARD.encode(bytes).into();
        }
        Ok(images)
    }
}

impl Page<'_> {
    pub fn export_data(&self) -> Web {
        self.export_guard()?;
        if enabled("DEMO_MODE", false) {
            return Err(fault(403, "demo", "Data export disabled in demo mode."));
        }
        let _permit = transfer_slot()?;
        let embed = self.input["images"].text() != "0" && self.input["images"] != false;
        let doc = self.account_document(embed)?;
        if !self.api && self.input["download"].yes() {
            let raw = serde_json::to_vec(&doc).map_err(|_| export_size())?;
            if raw.len() > DOCUMENT_LIMIT {
                return Err(export_size());
            }
            return Ok(with_header(
                reply(200, JSON, raw),
                "content-disposition",
                &format!("attachment; filename=\"wallos-{}.json\"", self.today()),
            ));
        }
        let mut out = json!({"title": "data"});
        out["data"] = doc;
        self.success(out)
    }

    pub fn account_document(&self, embed: bool) -> Result<J> {
        let mut files = ExportFiles::default();
        let mut doc = self.read(|u| {
            if u.val(
                "SELECT count(*) FROM subscriptions WHERE user_id=?",
                bind![u.uid],
            )?
            .i() > 5000
            {
                return Err(export_size());
            }
            let b = u.budget()?;
            let mut doc = json!({
                "format": DATA_FORMAT,
                "version": 1,
                "main_currency": b["main_currency"],
                "budget": {
                    "monthly": b["budget"].f(),
                    "yearly": b["yearly_budget"].f(),
                    "period": b["period_budget"].f(),
                    "period_type": b["budget_period_type"],
                    "period_anchor_date": b["budget_period_anchor_date"],
                    "period_second_day": b["budget_period_second_day"],
                    "use_custom_period": b["use_custom_period"].yes()
                },
                "remastered": {"version": 1, "embedded": embed},
                "images": {}
            });
            let refs = self.reference_view(u)?;
            for (key, table, fields) in [
                ("currencies", "currencies", "id name symbol code rate"),
                ("categories", "categories", "id name"),
                ("members", "household", "id name email"),
                ("pages", "folders", "id name color"),
                ("paymentMethods", "payment_methods", "id name enabled"),
            ] {
                let mut records = vec![];
                for item in refs[key].items() {
                    let mut r = item.pick(fields);
                    match key {
                        "members" => r["email"] = decoded(item["email"].s()).into(),
                        "currencies" => r["rate"] = item["rate"].f().into(),
                        "paymentMethods" => {
                            r["enabled"] = item["enabled"].yes().into();
                            if item["icon"].s().starts_with("images/uploads/icons/") {
                                r["icon"] = item["icon"].clone()
                            } else {
                                r["image"] = files.logo(&item["icon"])
                            }
                        }
                        _ => {}
                    }
                    records.push(r);
                }
                doc[table] = records.into();
            }
            let mut history = u.rows("SELECT date,cost,currency AS currency_id FROM total_yearly_cost WHERE user_id=? \
                                    ORDER BY date,id", bind![u.uid])?;
            for c in &mut history {
                c["cost"] = c["cost"].f().into();
                c["currency_id"] = c["currency_id"].i().into()
            }
            doc["cost_history"] = history.into();
            let mut attachments: HashMap<i64, Vec<J>> = HashMap::new();
            for file in u.rows("SELECT * FROM subscription_uploaded_images WHERE user_id=? ORDER BY \
                                subscription_id,sort_order,id", bind![u.uid])? {
                let id = file["subscription_id"].i();
                let key = format!("attachment-{}", file["id"].i());
                let path = file["path"].s();
                if !valid_media(path) {
                    return Err(invalid("Invalid attachment reference."));
                }
                files.0.insert(
                    key.clone(),
                    (path[LOGO_FOLDER.len()..].to_owned(), 50 << 20),
                );
                attachments
                    .entry(id)
                    .or_default()
                    .push(file.pick("original_name upload_sequence sort_order compressed created_at").merge(json!({"image": key})));
            }
            let mut records = vec![];
            let states = u.states(u.rows("SELECT * FROM subscriptions WHERE user_id=? ORDER BY id", bind![u.uid])?)?;
            for mut state in states {
                let sub = state.take_key("subscription");
                let id = sub["id"].i();
                let mut item = sub.pick("id currency_id next_payment cycle notify_days_before payment_method_id category_ids payer_ids logo_text_color");
                item["frequency"] = sub["frequency"].i().max(1).into();
                item["price"] = sub["price"].f().into();
                for k in ["name", "notes", "url"] {
                    item[k] = decoded(sub[k].s()).into()
                }
                for k in ["start_date", "anchor_date", "cancellation_date"] {
                    item[k] = if date(sub[k].s()).is_some() {
                        sub[k].clone()
                    } else {
                        J::Null
                    }
                }
                for k in ["auto_renew", "notify", "inactive"] {
                    item[k] = sub[k].yes().into()
                }
                for k in ["logo", "logo_variant"] {
                    item[k] = files.logo(&sub[k])
                }
                item["folder_id"] = opt_id(sub["subscription_page_id"].i());
                item["replacement_subscription_id"] =
                    opt_id(sub["replacement_subscription_id"].i());
                item["paid_at"] = J::Null;
                let mut ext = sub.pick("exclude_from_stats sort_order detail_image_urls detail_image manual_cycle_used_value_main manual_cycle_used_value_cycle_start lifecycle_status trashed_at scheduled_delete_at");
                for key in ["price_rules", "payments"] {
                    let mut values = state.take_key(key);
                    if let Some(rows) = values.as_array_mut() {
                        for v in rows {
                            if key == "payments"
                                && v["due_date"] == sub["next_payment"]
                                && v["status"] == "paid"
                            {
                                item["paid_at"] = v["paid_at"].clone()
                            }
                            for k in ["id", "user_id", "subscription_id"] {
                                v.take_key(k);
                            }
                        }
                    }
                    ext[key] = values;
                }
                ext["attachments"] = attachments.remove(&id).unwrap_or_default().into();
                item["remastered"] = ext;
                records.push(item);
            }
            doc["subscriptions"] = records.into();
            Ok(doc)
        })?;
        if embed {
            doc["images"] = files.images(&self.app.media_dir())?
        }
        Ok(doc)
    }

    fn read_transfer(&mut self) -> Result<J> {
        let raw = match self.file_list("file").as_slice() {
            [file] => file.read(DOCUMENT_LIMIT)?,
            [] if self.api => match self.input.take_key("data") {
                doc @ J::Object(_) => return Ok(doc),
                J::String(s) => s.into_bytes(),
                _ => vec![],
            },
            _ => vec![],
        };
        if raw.is_empty() || raw.len() > DOCUMENT_LIMIT {
            return Err(invalid("Select a Wallos JSON file up to 112 MiB."));
        }
        if let Ok(doc @ J::Object(_)) = strict(raw) {
            Ok(doc)
        } else {
            Err(invalid("Invalid data document."))
        }
    }

    pub fn import_data(&mut self) -> Web {
        self.export_guard()?;
        if enabled("DEMO_MODE", false) {
            return Err(fault(403, "demo", "Data import disabled in demo mode."));
        }
        if !self.api {
            self.confirm_account(self.input["current_password"].s())?
        }
        let _permit = transfer_slot()?;
        let doc = self.read_transfer()?;
        let mut result = self.replace_data(&doc)?;
        result["message"] = self
            .tf("import_data_success", "Import complete.")
            .replace("{added}", &result["added"]["subscriptions"].text())
            .into();
        result["title"] = "Data imported".into();
        self.success(result)
    }
}

impl App {
    pub fn remove_unlinked_logos(&self, logos: HashSet<String>) {
        let _ = self.db.read(0, |u| {
            for name in logos {
                if name != basename(&name) || !valid_logo(&name) {
                    continue;
                }
                if u.val(
                    "SELECT EXISTS(
                     SELECT 1 FROM subscriptions WHERE logo IN (?1,?2) OR logo_variant IN \
                     (?1,?2)
                     UNION ALL SELECT 1 FROM payment_methods WHERE icon IN (?1,?2)
                     UNION ALL SELECT 1 FROM uploaded_avatars WHERE path IN (?1,?2)
                     UNION ALL SELECT 1 FROM user WHERE avatar IN (?1,?2))",
                    bind![name, format!("{LOGO_FOLDER}{name}")],
                )?
                .i() == 0
                {
                    let _ = remove_in(&self.media_dir(), &name);
                }
            }
            Ok(())
        });
    }
}
