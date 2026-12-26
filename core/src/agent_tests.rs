use crate::*;
use fixture::*;
pub fn sample() -> J {
    json!({
        "name": "Café 直播 & <news> \\ Plus",
        "price": 25,
        "currency_id": 100,
        "next_payment": "2024-01-31",
        "start_date": "2024-01-31",
        "cycle": 3,
        "frequency": 1,
        "payment_method_id": 100,
        "payer_user_id": 100,
        "category_id": 100,
        "notes": "<meta>",
        "url": "https://example.invalid/a?b=1&c=2"
    })
}

fn request(d: &Db, k: &Key, name: &str, mut a: J) -> Result<J> {
    let full = format!("wallos_{name}");
    if tool_by_name(&full)?["annotations"]["readOnlyHint"] == false && !a.has("request_id") {
        a["request_id"] = random(12).into()
    }
    d.call_tool(k, &full, &a)
}

#[test]
fn all_tools() -> Result<()> {
    let (_dir, d) = fresh();
    let (_, saved) = seed_accounts(&d)?;
    let auth = |v: &J| d.authenticate_agent(&format!("Bearer {}", v["token"].s()), "127.0.0.1");
    let key = auth(&saved)?;
    let read = auth(&d.write(1, |u| u.create_key("read", &["subscriptions:read"], 5))?)?;
    let pay_only = auth(&d.write(1, |u| u.create_key("payments", &["payments:write"], 5))?)?;
    let other = auth(&d.write(2, |u| u.create_key("other", &SCOPES, 5))?)?;
    assert!(
        read.available().iter().all(
            |t| t["annotations"]["readOnlyHint"] == true && !t["name"].s().contains("payments")
        )
    );
    let covered = std::cell::RefCell::new(BTreeSet::new());
    let call = |name: &str, a: J| {
        let res = request(&d, &key, name, a).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        covered.borrow_mut().insert(format!("wallos_{name}"));
        assert!(res.is_object());
        res
    };
    let reject = |k: &Key, name: &str, a: J, code: &str| {
        let err = request(&d, k, name, a).expect_err(name);
        assert_eq!(err.code, code, "{name}: {err:?}");
    };
    let get = |id: i64| call("subscriptions_get", json!({"id": id})).take_key("subscription");
    let target = |id: i64| json!({"id": id, "expected_version": get(id)["version"]});
    assert_eq!(call("context", json!({}))["tools_available"], CATALOG.len());
    let preview = json!({"data": sample(), "dry_run": true, "request_id": "same-test-preview"});
    reject(&read, "subscriptions_create", preview.clone(), "forbidden");
    for name in [
        "subscriptions_overview",
        "subscriptions_list",
        "subscriptions_upcoming",
    ] {
        reject(&read, name, json!({"payment_status": "paid"}), "forbidden")
    }
    assert_eq!(
        call("subscriptions_create", preview.clone())["dry_run"],
        true
    );
    assert!(
        call("subscriptions_list", json!({}))["subscriptions"]
            .items()
            .is_empty()
    );
    let a = preview.merge(json!({"dry_run": false}));
    let s = call("subscriptions_create", a.clone()).take_key("subscription");
    let id = s["id"].id()?;
    for k in ["name", "url", "notes"] {
        assert_eq!(s[k], sample()[k])
    }
    assert_eq!(call("subscriptions_create", a.clone())["replayed"], true);
    reject(
        &key,
        "subscriptions_create",
        a.merge(json!({"data": sample().merge(json!({"price":4}))})),
        "idempotency_conflict",
    );
    reject(&other, "subscriptions_get", json!({"id": id}), "not_found");
    for changes in [
        json!({"user_id": 2}),
        json!({"name": ""}),
        json!({"url": "javascript:alert(1)"}),
        json!({"inactive": "false"}),
        json!({"next_payment": "2025-02-29"}),
        json!({"category_ids": []}),
        json!({"payer_ids": [100, 100], "payer_user_id": 200}),
    ] {
        reject(
            &key,
            "subscriptions_update",
            target(id).merge(json!({"changes": changes})),
            "invalid_arguments",
        )
    }
    reject(
        &key,
        "subscriptions_update",
        target(id).merge(json!({"changes": {"payer_ids": [100, 200]}})),
        "not_found",
    );
    reject(
        &key,
        "subscriptions_update",
        json!({
            "id": id,
            "expected_version": "a".repeat(64),
            "changes": {"notes": "new"}
        }),
        "conflict",
    );
    let cat = call(
        "references_save",
        json!({"kind": "categories", "data": {"name": "Food & Tea"}}),
    )
    .take_key("reference");
    let cid = cat["id"].id()?;
    call(
        "subscriptions_update",
        target(id).merge(json!({"changes": {"category_ids": [100, cid]}})),
    );
    assert_eq!(get(id)["category_ids"], json!([100, cid]));
    assert_eq!(
        call("references_usage", json!({"kind":"categories","id":cid}))["in_use"],
        true
    );
    let remove = json!({
        "id": cid,
        "confirm_id": cid,
        "expected_version": cat["version"],
        "kind": "categories"
    });
    reject(
        &key,
        "references_delete",
        remove.clone(),
        "reference_in_use",
    );
    call(
        "subscriptions_update",
        target(id).merge(json!({"changes": {"category_ids": [100]}})),
    );
    call("references_delete", remove);
    call(
        "price_rules_set",
        target(id).merge(json!({
            "rules": [
                {
                    "rule_type": "first_n_cycles",
                    "price": 8,
                    "currency_id": 100,
                    "max_cycles": 1
                }
            ]
        })),
    );
    assert_eq!(
        call("price_preview", json!({"id":id,"date":"2024-01-31"}))["amount_original"].f(),
        8.
    );
    call(
        "subscriptions_usage_set",
        target(id).merge(json!({"used_value": 3})),
    );
    call("subscriptions_usage_get", json!({"id": id}));
    call("subscriptions_upcoming", json!({}));
    assert_eq!(
        call(
            "payments_quote",
            json!({"subscription_id":id,"action":"mark"})
        )["quote"]["amount"]
            .f(),
        8.
    );
    let paid = || {
        let s = get(id);
        json!({
            "subscription_id": id,
            "expected_version": s["version"],
            "expected_due_date": s["next_payment"]
        })
    };
    let marked = call("payments_mark_paid", paid());
    assert_eq!(marked["next_payment"], "2024-02-29");
    let undo = paid().merge(json!({
        "id": marked["payment_id"],
        "confirm_id": marked["payment_id"]
    }));
    reject(
        &key,
        "payments_undo_paid",
        undo.clone().merge(json!({"confirm_id": 999})),
        "confirmation_mismatch",
    );
    assert_eq!(
        call("payments_undo_paid", undo)["next_payment"],
        "2024-01-31"
    );
    let pay = json!({
        "due_date": "2024-01-31",
        "paid_at": "2024-01-31",
        "amount_original": 16,
        "currency_id": 101,
        "payment_method_id": 100
    });
    let payreq = || {
        json!({
            "subscription_id": id,
            "expected_version": get(id)["version"],
            "data": pay,
            "advance_next_payment": true
        })
    };
    reject(
        &key,
        "payments_create",
        payreq().merge(json!({"data": pay.clone().merge(json!({"due_date":"9999-12-31"}))})),
        "schedule_range_exceeded",
    );
    let p = call("payments_create", payreq()).take_key("payment");
    reject(&key, "payments_create", payreq(), "duplicate_payment");
    call("payments_search", json!({}));
    call(
        "payments_summary",
        json!({"from": "2024-01-01", "to": "2024-01-31"}),
    );
    let cal = call("calendar_month", json!({"month": "2024-01"}));
    assert_eq!(cal["events"].items().len(), 1);
    assert_eq!(cal["events"][0]["paid"], true);
    let updated = call(
        "payments_update",
        json!({
            "subscription_id": id,
            "id": p["id"],
            "expected_version": p["version"],
            "data": pay.merge(json!({"amount_original":20}))
        }),
    )
    .take_key("payment");
    call(
        "payments_delete",
        json!({
            "subscription_id": id,
            "id": updated["id"],
            "confirm_id": updated["id"],
            "expected_version": updated["version"]
        }),
    );
    let b = call("budgets_get", json!({})).take_key("budgets");
    call(
        "budgets_update",
        json!({
            "expected_version": b["version"],
            "changes": {
                "period_budget": 200,
                "budget_period_type": "fortnightly"
            }
        }),
    );
    call("budgets_progress", json!({}));
    call("statistics_forecast", json!({}));
    assert!(call("statistics_summary", json!({}))["active_recurring"].i() > 0);
    reject(&read, "statistics_summary", json!({}), "forbidden");
    for g in ["category", "payer", "subscription_page", "payment_method"] {
        call("statistics_breakdown", json!({"group_by": g}));
    }
    let id2 = call(
        "subscriptions_clone",
        target(id).merge(json!({"name": sample()["name"]})),
    )["subscription"]["id"]
        .id()?;
    assert_eq!(
        call("subscriptions_find_duplicates", json!({}))["groups"]
            .items()
            .len(),
        1
    );
    let targets = || json!({"targets": [target(id2), target(id)]});
    call("subscriptions_reorder", targets());
    reject(
        &key,
        "subscriptions_bulk_update",
        json!({
            "targets": [
                target(id),
                target(id2).merge(json!({"expected_version":"0".repeat(64)}))
            ],
            "changes": {"inactive": true}
        }),
        "conflict",
    );
    assert_eq!(get(id)["inactive"], 0);
    call(
        "subscriptions_bulk_update",
        targets().merge(json!({"changes": {"inactive": true}})),
    );
    call(
        "subscriptions_bulk_trash",
        targets().merge(json!({"confirm_ids": [id, id2]})),
    );
    call("subscriptions_bulk_restore", targets());
    call(
        "subscriptions_trash",
        target(id).merge(json!({"confirm_id": id})),
    );
    call("subscriptions_restore", target(id));
    call("audit_list", json!({}));

    let make = |name: &str| sample().merge(json!({"name": name, "auto_renew": false}));
    let first = make("A010").merge(json!({"cancellation_date": "2024-02-01"}));
    let second = make("A011");
    let batch = json!({"items": [first, second], "request_id": "collections-test-1"});
    reject(
        &key,
        "subscriptions_bulk_create",
        json!({
            "items": [first, second.merge(json!({"currency_id":200}))]
        }),
        "not_found",
    );
    call(
        "subscriptions_bulk_create",
        batch.clone().merge(json!({"dry_run": true})),
    );
    assert_eq!(
        call("subscriptions_overview", json!({"query":"A01"}))["subscriptions"],
        json!([])
    );
    let list = call("subscriptions_bulk_create", batch.clone()).take_key("subscriptions");
    assert_eq!(list.items().len(), 2);
    assert_eq!(call("subscriptions_bulk_create", batch)["replayed"], true);
    let (x, y) = (list[0]["id"].id()?, list[1]["id"].id()?);
    assert_eq!(
        call(
            "subscriptions_cancellations",
            json!({"from":"2024-02-01","to":"2024-02-29"})
        )["reminders"][0]["id"],
        x
    );
    assert!(
        call(
            "subscriptions_overview",
            json!({"query_field":"url","query":"example.invalid"})
        )["subscriptions"]
            .items()
            .len()
            >= 2
    );
    assert!(
        call(
            "subscriptions_list",
            json!({"query_field":"notes","query":"<meta>"})
        )["subscriptions"]
            .items()
            .len()
            >= 2
    );
    let links = target(x).merge(json!({"urls": ["https://example.invalid/a.png"]}));
    reject(
        &other,
        "subscriptions_set_image_links",
        links.clone(),
        "not_found",
    );
    reject(
        &key,
        "subscriptions_set_image_links",
        links
            .clone()
            .merge(json!({"urls": ["https://127.0.0.1/a"]})),
        "invalid_arguments",
    );
    call(
        "subscriptions_set_image_links",
        links.clone().merge(json!({"dry_run": true})),
    );
    assert_eq!(get(x)["version"], links["expected_version"]);
    call("subscriptions_set_image_links", links.clone());
    assert!(get(x)["detail_image_urls"].s().contains("example.invalid"));
    reject(&key, "subscriptions_set_image_links", links, "conflict");
    let many = json!({"ids": [y, x]});
    assert_eq!(
        call("subscriptions_get_many", many.clone())["subscriptions"][0]["name"],
        "A011"
    );
    reject(&other, "subscriptions_get_many", many, "not_found");
    reject(
        &key,
        "subscriptions_get_many",
        json!({"ids": [x, x]}),
        "invalid_arguments",
    );
    let a = target(x).merge(json!({"changes": {"price": 10}}));
    let b = target(y).merge(json!({"changes": {"price": 13}}));
    reject(
        &key,
        "subscriptions_bulk_patch",
        json!({
            "items": [
                a,
                b.clone().merge(json!({"expected_version":"a".repeat(64)}))
            ]
        }),
        "conflict",
    );
    assert_eq!(get(x)["price"].f(), 25.);
    call("subscriptions_bulk_patch", json!({"items": [a, b]}));
    let lite = call("subscriptions_overview", json!({"query": "A01"})).take_key("subscriptions");
    assert_eq!(lite.items().len(), 2);
    assert!(!lite[0].has("notes"));
    assert_eq!(lite[0]["amount_original"].f(), 10.);
    assert_eq!(lite[1]["amount_original"].f(), 13.);
    let forecast = call("subscriptions_schedule", json!({"id": x, "count": 3}));
    assert_eq!(forecast["cancellation_reminder"], "2024-02-01");
    assert_eq!(forecast["cycles"][1]["due_date"], "2024-02-29");
    assert_eq!(forecast["cycles"][2]["due_date"], "2024-03-31");
    let mut window = json!({"from": "2024-01-30", "to": "2024-03-31", "limit": 1});
    let mut seen = HashSet::new();
    for _ in 0..100 {
        let page = call("calendar_agenda", window.clone());
        for e in page["events"].items() {
            assert!(seen.insert((e["id"].i(), e["date"].text())))
        }
        if page["next_after_id"].is_null() {
            break;
        }
        window["after_id"] = page["next_after_id"].clone();
        window["after_date"] = page["next_after_date"].clone();
    }
    for id in [x, y] {
        for c in forecast["cycles"].items() {
            assert!(seen.contains(&(id, c["due_date"].text())))
        }
    }
    let payment = |day: &str| {
        json!({
            "subscription_id": x,
            "expected_version": get(x)["version"],
            "data": {
                "due_date": day,
                "paid_at": day,
                "amount_original": 19.99,
                "currency_id": 100,
                "payment_method_id": 100
            }
        })
    };
    let (one, two) = (payment("2024-01-31"), payment("2024-02-29"));
    reject(
        &pay_only,
        "payments_create",
        one.clone().merge(json!({"advance_next_payment": true})),
        "forbidden",
    );
    reject(
        &key,
        "payments_bulk_create",
        json!({"items": [one, one]}),
        "duplicate_payment",
    );
    assert_eq!(get(x)["version"], one["expected_version"]);
    let payments = call("payments_bulk_create", json!({"items": [one, two]})).take_key("payments");
    assert_eq!(payments.items().len(), 2);
    assert_eq!(get(x)["next_payment"], "2024-01-31");
    let info = payments[0].pick("subscription_id id");
    assert_eq!(
        call("payments_get", info.clone())["payment"]["version"],
        payments[0]["version"]
    );
    reject(&other, "payments_get", info, "not_found");
    assert_eq!(
        call(
            "payments_compare",
            json!({"baseline":"2024-01","month":"2024-02"})
        )["amounts"][0]["current"]
            .f(),
        19.99
    );
    assert!(
        call("subscriptions_review", json!({}))["checks"]
            .items()
            .iter()
            .any(|r| r["id"] == x
                && r["reasons"]
                    .items()
                    .contains(&json!("paid_without_renewal")))
    );
    call(
        "subscriptions_renew",
        target(x).merge(json!({"expected_due_date": "2024-01-31"})),
    );
    let count = || {
        call("payments_list", json!({"subscription_id": x}))["payments"]
            .items()
            .len()
    };
    assert_eq!(count(), 2);
    assert_ne!(get(x)["next_payment"], "2024-01-31");
    let edits = payments
        .items()
        .iter()
        .zip([one, two])
        .map(|(r, p)| {
            json!({
                "subscription_id": x,
                "id": r["id"],
                "expected_version": r["version"],
                "data": p["data"].clone().merge(json!({"amount_original":9.99}))
            })
        })
        .collect::<Vec<_>>();
    let before = get(x)["version"].clone();
    reject(
        &key,
        "payments_bulk_update",
        json!({"items": [edits[0], edits[1].clone().merge(edits[0].pick("data"))]}),
        "duplicate_payment",
    );
    assert_eq!(get(x)["version"], before);
    reject(
        &other,
        "payments_bulk_update",
        json!({"items": edits}),
        "not_found",
    );
    let changed = call("payments_bulk_update", json!({"items": edits})).take_key("payments");
    let remove = changed
        .items()
        .iter()
        .map(|r| {
            json!({
                "subscription_id": x,
                "id": r["id"],
                "expected_version": r["version"],
                "confirm_id": r["id"]
            })
        })
        .collect::<Vec<_>>();
    reject(
        &key,
        "payments_bulk_update",
        json!({"items": edits}),
        "conflict",
    );
    reject(
        &pay_only,
        "payments_bulk_delete",
        json!({"items": remove}),
        "forbidden",
    );
    reject(
        &key,
        "payments_bulk_delete",
        json!({
            "items": [
                remove[0],
                remove[1].clone().merge(json!({"confirm_id":remove[0]["id"]}))
            ]
        }),
        "confirmation_mismatch",
    );
    call(
        "payments_bulk_delete",
        json!({"items": remove, "dry_run": true}),
    );
    assert_eq!(count(), 2);
    call("payments_bulk_delete", json!({"items": remove}));
    assert_eq!(count(), 0);
    call(
        "references_save",
        json!({"kind": "categories", "data": {"name": "Last"}}),
    );
    let frequencies = call("references_list", json!({"kind": "frequencies"}));
    assert_eq!(frequencies["references"].items().len(), 31);
    for (offset, row) in frequencies["references"].items().iter().enumerate() {
        let n = offset + 1;
        assert_eq!(row["name"], n.to_string());
        assert_eq!(row["version"], version(&json!({"id":n, "name":n})));
    }
    let refs = call("references_list", json!({"kind": "categories"}));
    let targets = refs["references"]
        .items()
        .iter()
        .rev()
        .map(|r| json!({"id": r["id"], "expected_version": r["version"]}))
        .collect::<Vec<_>>();
    reject(
        &key,
        "references_reorder",
        json!({"kind": "categories", "targets": &targets[1..]}),
        "conflict",
    );
    assert_eq!(
        call(
            "references_reorder",
            json!({"kind":"categories","targets":targets})
        )["references"][0]["order"],
        1
    );
    assert_eq!(
        call(
            "currencies_convert",
            json!({"from_currency_id":100,"to_currency_id":102,"amount":5})
        )["converted"]
            .f(),
        40.
    );
    call("statistics_cost_history", json!({}));
    d.write(1, |u| u.revoke_key(read.id))?;
    reject(
        &read,
        "subscriptions_get",
        json!({"id": id}),
        "unauthorized",
    );
    assert_eq!(
        *covered.borrow(),
        CATALOG.iter().map(|t| t["name"].text()).collect()
    );
    Ok(())
}

#[test]
fn concurrent_retry_inserts_once() -> Result<()> {
    let (_dir, d) = fresh();
    let (_, saved) = seed_accounts(&d)?;
    let key = d.authenticate_agent(&format!("Bearer {}", saved["token"].s()), "127.0.0.1")?;
    let args = json!({"data": sample(), "request_id": "concurrent-retry"});
    let results = std::thread::scope(|s| {
        let calls = (0..12)
            .map(|_| s.spawn(|| request(&d, &key, "subscriptions_create", args.clone()).unwrap()))
            .collect::<Vec<_>>();
        calls
            .into_iter()
            .map(|c| c.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results.iter().filter(|r| r["replayed"] == true).count(), 11);
    assert_eq!(
        d.read(1, |u| u.val(
            "SELECT count(*) FROM subscriptions WHERE user_id=1",
            vec![]
        ))?
        .i(),
        1
    );
    Ok(())
}
