use crate::*;
fn sample(rows: &[J]) -> &[J] {
    &rows[..rows.len().min(20)]
}

impl Page<'_> {
    fn make_variants(&self, item: &J) -> Result<bool> {
        if MEDIA_PATHS[1..]
            .iter()
            .all(|&k| self.app.open_media(item[k].s()).is_ok())
        {
            return Ok(false);
        }
        let source = item["path"].s();
        let mut media = MediaChanges::new(self.app);
        media.remove.push(item.clone());
        let changes = {
            let _permit = IMAGE_DECODER.lock();
            let data = read_limit(self.app.open_media(source)?, 50 << 20)?;
            let (src, _) = read_picture(&data, false)?;
            media.variants(src, source.to_owned(), data.len())?
        };
        self.write(|u| {
            if u.edit(
                "subscription_uploaded_images",
                &changes,
                "id=? AND user_id=? AND path=? AND preview_path IS ? AND thumbnail_path IS ?",
                bind![
                    item["id"],
                    self.uid,
                    source,
                    item["preview_path"],
                    item["thumbnail_path"]
                ],
            )? != 1
            {
                return Err(invalid("Image changed."));
            }
            Ok(())
        })?;
        media.commit(self.app);
        Ok(true)
    }

    pub fn generate_variants(&self) -> Web {
        self.private_guard()?;
        let items = self.read(|u| {
            u.rows(
                "SELECT id,path,preview_path,thumbnail_path FROM subscription_uploaded_images \
                 WHERE user_id=?",
                bind![self.uid],
            )
        })?;
        let (mut generated, mut skipped, mut failed) = (0, 0, 0);
        for item in items {
            match self.make_variants(&item) {
                Ok(true) => generated += 1,
                Ok(false) => skipped += 1,
                Err(_) => failed += 1,
            }
        }
        self.success(json!({
            "generatedCount": generated,
            "skippedCount": skipped,
            "failedCount": failed,
            "message": self.msg("subscription_image_generate_variants_success",&[generated.into(),skipped.into(),failed.into()])
        }))
    }

    pub fn unused_logos(&self) -> Result<Vec<String>> {
        let used: HashSet<_> = self
            .read(|u| {
                u.rows(
                    "SELECT logo AS name FROM subscriptions UNION SELECT logo_variant FROM \
                     subscriptions UNION SELECT icon FROM payment_methods UNION SELECT avatar FROM \
                     user UNION SELECT path FROM uploaded_avatars",
                    vec![],
                )
            })?
            .into_iter()
            .map(|r| basename(r["name"].s()).to_owned())
            .collect();
        let mut names = vec![];
        for entry in fs::read_dir(self.app.media_dir())? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if entry.file_type()?.is_file() && !used.contains(&name) && valid_logo(&name) {
                names.push(name)
            }
        }
        Ok(names)
    }

    pub fn cleanup_logos(&self) -> Web {
        let n = self.access.exclusively(|| {
            let names = self.unused_logos()?;
            for name in &names {
                remove_in(&self.app.media_dir(), name)?
            }
            Ok(names.len())
        })?;
        self.success(json!({"message": self.t("success"), "deleted": n, "count": n}))
    }

    fn disk_media(&self) -> Result<BTreeMap<String, i64>> {
        let mut files = BTreeMap::new();
        let root = self.app.root.join(PRIVATE_MEDIA);
        if !root.try_exists()? {
            return Ok(files);
        }
        let mut pending = vec![root];
        while let Some(dir) = pending.pop() {
            if !dir.symlink_metadata()?.is_dir() {
                continue;
            }
            for entry in fs::read_dir(dir)? {
                let entry = entry?;
                let path = entry.path();
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !kind.is_file() {
                    continue;
                }
                let Some(rel) = path
                    .strip_prefix(&self.app.root)
                    .ok()
                    .and_then(Path::to_str)
                else {
                    continue;
                };
                if valid_media(rel) {
                    files.insert(rel.to_owned(), entry.metadata()?.len() as i64);
                }
            }
        }
        Ok(files)
    }

    pub fn media_maintenance(&self, action: &str) -> Result<J> {
        let files = self.disk_media()?;
        let items = self.read(|u| {
            u.rows(
                "SELECT id,user_id,subscription_id,path,preview_path,thumbnail_path FROM \
                 subscription_uploaded_images ORDER BY id",
                vec![],
            )
        })?;
        let mut indexed = HashSet::new();
        let (mut missing, mut variants, mut big, mut orphan) = (vec![], vec![], vec![], vec![]);
        let mut issues = BTreeMap::new();
        let mut issue = |uid: i64, k: &str| {
            let row = issues.entry(uid).or_insert_with(|| json!({"user_id": uid}));
            row[k] = (row[k].i() + 1).into();
            row["total_issues"] = (row["total_issues"].i() + 1).into()
        };
        let (mut unused, mut excess, mut missing_rows, mut over_rows) = (0i64, 0i64, 0, 0);
        let mut edits = HashMap::new();
        for item in &items {
            for col in MEDIA_PATHS {
                let path = item[col].s();
                if !path.is_empty() {
                    indexed.insert(path);
                }
            }
            let main = item["path"].s();
            let uid = item["user_id"].i();
            let info = json!({
                "user_id": uid,
                "subscription_id": item["subscription_id"],
                "image_id": item["id"],
                "path": main
            });
            let Some(&size) = files.get(main) else {
                missing.push(info);
                issue(uid, "missing_original_rows");
                continue;
            };
            let (mut not_found, mut oversized) = (false, false);
            for &k in &MEDIA_PATHS[1..] {
                let path = item[k].s();
                let count = files.get(path).copied();
                if count.is_some_and(|v| v <= size) {
                    continue;
                }
                let bytes = count.unwrap_or_default();
                let record = info.clone().merge(json!({
                    "variant": k,
                    "path": path,
                    "original_size_label": byte_size(size),
                    "variant_size_label": byte_size(bytes),
                    "variant_size_bytes": bytes
                }));
                if count.is_none() {
                    variants.push(record);
                    issue(uid, "missing_variant_files");
                    not_found = true
                } else {
                    big.push(record);
                    issue(uid, "oversized_variants");
                    oversized = true;
                    excess += bytes - size;
                    edits.entry(item["id"].i()).or_insert_with(|| json!({}))[k] = main.into()
                }
            }
            missing_rows += i32::from(not_found);
            over_rows += i32::from(oversized);
        }
        for (name, &size) in &files {
            if !indexed.contains(name.as_str()) {
                orphan.push(json!({
                    "path": name,
                    "size_bytes": size,
                    "size_label": byte_size(size)
                }));
                unused += size
            }
        }
        orphan.sort_by_key(|r| std::cmp::Reverse(r["size_bytes"].i()));
        let mut users: Vec<_> = issues.into_values().collect();
        users.sort_by_key(|r| std::cmp::Reverse(r["total_issues"].i()));
        let mut result = json!({
            "audit": {
                "generated_at": self.now.strftime("%F %T").to_string(),
                "disk_files": files.len(),
                "indexed_files": indexed.len(),
                "indexed_rows": items.len(),
                "missing_original_rows": missing.len(),
                "missing_original_samples": sample(&missing),
                "missing_variant_file_samples": sample(&variants),
                "missing_variant_files": variants.len(),
                "missing_variant_rows": missing_rows,
                "orphan_bytes": unused,
                "orphan_details": orphan,
                "orphan_files": orphan.len(),
                "orphan_largest_samples": sample(&orphan),
                "orphan_samples": sample(&orphan),
                "orphan_size_label": byte_size(unused),
                "oversized_variant_bytes": excess,
                "oversized_variant_rows": over_rows,
                "oversized_variant_samples": sample(&big),
                "oversized_variant_size_label": byte_size(excess),
                "oversized_variants": big.len(),
                "reclaimable_bytes_estimate": unused+excess,
                "reclaimable_size_estimate_label": byte_size(unused+excess),
                "user_issue_summary": users
            }
        });
        match action {
            "cleanup_subscription_image_orphans" => {
                let mut recovered = 0;
                let mut bad = vec![];
                for item in &orphan {
                    let name = item["path"].s();
                    if remove_in(&self.app.media_dir(), &name[LOGO_FOLDER.len()..]).is_err() {
                        bad.push(name)
                    } else {
                        recovered += item["size_bytes"].i()
                    }
                }
                result["orphan_cleanup_result"] = json!({
                    "deleted_files": orphan.len()-bad.len(),
                    "deleted_size_label": byte_size(recovered),
                    "failed_files": bad.len(),
                    "failed_samples": bad
                })
            }
            "reuse_oversized_subscription_image_variants" => {
                let mut media = MediaChanges::new(self.app);
                self.write(|u| {
                    for item in &items {
                        if let Some(changes) = edits.get(&item["id"].i()) {
                            u.edit(
                                "subscription_uploaded_images",
                                changes,
                                "id=? AND user_id=?",
                                bind![item["id"], item["user_id"]],
                            )?;
                            media.remove.push(item.clone())
                        }
                    }
                    Ok(())
                })?;
                media.commit(self.app);
                result["oversized_variant_result"] = json!({
                    "checked_rows": items.len(),
                    "updated_rows": edits.len(),
                    "reused_variants": big.len(),
                    "missing_originals": missing.len()
                })
            }
            _ => {}
        }
        Ok(result)
    }
}
