use crate::*;
impl Page<'_> {
    pub fn mobile_dictionary(&self, label: &str, write: bool) -> Web {
        let kind = if label == "folders" {
            "subscription_pages"
        } else {
            label
        };
        if !write {
            let result = self.read(|u| {
                let mut result = json!({"title": label});
                if label == "folders" {
                    result[label] = u.rows("SELECT p.id,p.name,p.color,p.sort_order AS \"order\",count(s.id) AS count FROM \
                                    subscription_pages p LEFT JOIN subscriptions s
                                    ON s.subscription_page_id=p.id AND s.user_id=p.user_id AND \
                                    s.lifecycle_status='active'
                                    WHERE p.user_id=? GROUP BY p.id ORDER BY p.sort_order,p.id", bind![u.uid])?.into();
                    return Ok(result);
                }
                let mut refs = self.reference_view(u)?;
                u.used_references(&mut refs)?;
                let key = match kind {
                    "payment_methods" => "paymentMethods",
                    "household" => "members",
                    _ => kind,
                };
                result[label] = refs.take_key(key);
                if let Some(items) = result[label].as_array_mut() {
                    for item in items {
                        item["in_use"] = item.take_key("used").yes().into();
                        item.take_key("user_id");
                    }
                }
                if label == "currencies" {
                    result["main_currency"] = self.user["main_currency"].clone()
                }
                Ok(result)
            })?;
            return self.success(result);
        }
        self.private_guard()?;
        let a = &self.input;
        let action = a["action"].s();
        let key = match label {
            "folders" => "folderId",
            "currencies" => "currencyId",
            "payment_methods" => "paymentId",
            "categories" => "categoryId",
            "household" => "memberId",
            _ => return Ok(not_found()),
        };
        let mut id = if matches!(action, "delete" | "edit") {
            a.get(key)
                .filter(|v| !v.is_null())
                .unwrap_or(&a["id"])
                .id()?
        } else {
            0
        };
        let fields = ref_fields(kind)?.0;
        let mut changes = a.pick(fields);
        if changes["name"].s().trim().len() > 512 {
            return Err(invalid("Name is too long."));
        }
        let mut media = MediaChanges::new(self.app);
        let mut logo = String::new();
        if kind == "payment_methods" && matches!(action, "add" | "edit") {
            let raw = first_field(a, "icon_url icon-url").s().trim();
            let data = if !raw.is_empty() {
                self.logo_bytes(raw)?
            } else if let [file] = self.file_list("paymenticon").as_slice() {
                file.read(8 << 20)?
            } else {
                vec![]
            };
            if !data.is_empty() {
                logo = media.store_icon(&data, "", 192)?
            }
            if !a["enabled"].is_null() {
                changes["enabled"] = i64::from(a["enabled"].yes()).into()
            } else if id == 0 {
                changes["enabled"] = 1.into()
            }
        }
        self.write(|u| {
            match action {
                "sort" => {
                    if !matches!(
                        kind,
                        "subscription_pages" | "categories" | "payment_methods"
                    ) {
                        return Err(invalid("Cannot reorder these entries."));
                    }
                    u.reorder(kind, &as_ids(&a["ids"])?)?;
                }
                "delete" => {
                    u.reference(kind, id)?;
                    if kind == "subscription_pages" {
                        u.exec("UPDATE subscriptions SET subscription_page_id=NULL WHERE subscription_page_id=? \
                                AND user_id=?", bind![id, u.uid])?;
                    }
                    u.delete_reference(kind, id)?;
                }
                "add" | "edit" => {
                    if id > 0 {
                        let old = u.reference(kind, id)?;
                        if !a["expected_version"].is_null() {
                            old.check(&a["expected_version"])?
                        }
                        changes = present_reference(kind, old).pick(fields).merge(changes);
                    } else if kind == "currencies" && changes["rate"].is_null() {
                        changes["rate"] = "1".into()
                    }
                    id = u.save_ref(kind, id, &changes)?;
                    if action == "add" && matches!(kind, "payment_methods" | "categories") {
                        let next =
                            u.val(
                                &format!("SELECT max(\"order\") FROM {kind} WHERE user_id=?"),
                                bind![u.uid],
                            )?
                            .i() + 1;
                        u.save(kind, id, &json!({"order": next}))?;
                    }
                    if !logo.is_empty() {
                        u.save(kind, id, &json!({"icon": logo}))?;
                    }
                }
                _ => return Err(invalid("Invalid action.")),
            }
            Ok(())
        })?;
        media.commit(self.app);
        self.success(json!({(key): id, "id": id, "message": self.t("success")}))
    }
}
