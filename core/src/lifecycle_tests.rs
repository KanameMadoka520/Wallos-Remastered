//! Regression cases spanning admin, browser, device and MCP authorization.
use crate::*;
use fixture::{isolated, service};

#[test]
fn trash_and_restore_do_not_reactivate_credentials() -> Result<()> {
    let (_dir, app, owner) = service()?;
    let db = &app.db;
    let token = db.write(2, |u| {
        let issued = u.create_key("independent client", &["subscriptions:read"], 1)?;
        u.exec("UPDATE user SET api_key=? WHERE id=2", bind![random(24)])?;
        u.exec(
            "INSERT INTO calendar_tokens VALUES(2,?,unixepoch())",
            bind![sha(random(32))],
        )?;
        u.exec(
            "INSERT INTO \
             push_subscriptions(user_id,endpoint,p256dh,auth,device_hash,created_at)
             VALUES(2,?,'test','test',?,unixepoch())",
            bind![
                "https://fcm.googleapis.com/fcm/send/fixture",
                sha(random(32))
            ],
        )?;
        u.exec(
            "INSERT INTO push_delivery_claims(device_id,event_key,claimed_at)
             SELECT id,'test',unixepoch() FROM push_subscriptions WHERE \
             user_id=2",
            vec![],
        )?;
        u.exec(
            "INSERT INTO \
             app_access(digest,user_id,session_version,device,created_at,expires_at)
             SELECT ?,id,session_version,?,unixepoch(),unixepoch()+600 FROM user \
             WHERE id=2",
            bind![sha(random(32)), "test device"],
        )?;
        u.exec(
            "INSERT INTO app_calendars SELECT user_id,digest,?,? FROM app_access WHERE \
             user_id=2",
            bind![sha(random(32)), random(12)],
        )?;
        Ok(issued)
    })?;
    let valid = |k: &J| {
        db.authenticate_agent(&format!("Bearer {}", k["token"].s()), "127.0.0.1")
            .is_ok()
    };
    assert!(valid(&token));
    let req = Req::internal();
    let mut admin = isolated(&app, &req, 1)?;
    let previous = isolated(&app, &req, 2)?;
    admin.input = json!({"userId": 2, "reason": "account cycle"});
    for action in ["deleteuser", "restoreuser"] {
        admin.admin_accounts(action)?;
        assert!(!valid(&token) && valid(&owner));
        assert!(previous.read(|_| Ok(())).is_err());
        db.read(1, |u| {
            for table in [
                "calendar_tokens",
                "push_subscriptions",
                "web_sessions",
                "app_access",
                "app_calendars",
            ] {
                assert!(
                    u.val(&format!("SELECT 1 FROM {table} WHERE user_id=2"), vec![])?
                        .is_null(),
                    "{table}"
                );
            }
            assert!(
                u.val("SELECT 1 FROM push_delivery_claims", vec![])?
                    .is_null()
            );
            assert!(
                u.val(
                    "SELECT 1 FROM agent_keys WHERE user_id=2 AND revoked_at IS NOT NULL",
                    vec![]
                )?
                .yes()
            );
            assert!(
                u.val("SELECT api_key FROM user WHERE id=2", vec![])?
                    .is_null()
            );
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn missing_or_replaced_safeguards_are_not_ready() -> Result<()> {
    for sql in [
        "DROP TRIGGER native_account_trash",
        "DROP TRIGGER native_account_trash; CREATE TRIGGER native_account_trash AFTER UPDATE ON user BEGIN SELECT 1; END",
        "DROP INDEX idx_subscriptions_user_notify_inactive",
        "UPDATE cycles SET days=1 WHERE id=5",
    ] {
        let (_dir, db) = fixture::fresh();
        assert!(db.probe());
        db.writer.lock().execute_batch(sql)?;
        if sql.starts_with("UPDATE") {
            assert!(!db.probe());
        }
        assert!(schema::structure(&db.writer.lock(), true).is_err());
        assert!(schema::verify_file(&db.path).is_err());
    }
    Ok(())
}

#[test]
fn admin_recent_window_excludes_old_requests_even_when_sparse() -> Result<()> {
    let (_dir, app, _) = service()?;
    let req = Req::internal();
    let p = isolated(&app, &req, 1)?;
    p.write(|u| {
        for n in 1..=12 {
            u.exec(
                "INSERT INTO request_logs(method,path,duration_ms,status_code,created_at)
                 VALUES('GET',?, ?, ?, datetime('now',?))",
                bind![
                    format!("/item/{}", n % 2),
                    if n == 2 { 10 } else { 2000 },
                    if n == 5 { 400 } else { 200 },
                    if n >= 11 { "-2 days" } else { "-1 hour" }
                ],
            )?;
        }
        let info = p.runtime_data(u)?;
        let counts = &info["counts"];
        assert_eq!(counts["request_total"], 12);
        assert_eq!(counts["request_recent"], 10);
        assert_eq!(counts["slow_request_24h"], 9);
        let ids = info["recent_slow_requests"]
            .items()
            .iter()
            .map(|r| r["id"].i())
            .collect::<Vec<_>>();
        assert_eq!(ids, [10, 9, 8, 7, 6, 5]);
        assert_eq!(info["top_slow_request_groups"][0]["total"], 5);
        assert_eq!(info["top_slow_request_groups"][0]["failure_count"], 1);
        Ok(())
    })
}

#[test]
fn web_and_agent_share_price_dates_and_filtered_statistics() -> Result<()> {
    let (_dir, app, _key) = service()?;
    let req = Req::internal();
    let mut p = isolated(&app, &req, 1)?;
    p.path = "stats";
    p.now = "2026-01-03T02:00:00Z"
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned_datetime(Tz::UTC);
    p.write(|u| {
        u.exec("UPDATE user SET budget=9 WHERE id=1", vec![])?;
        for data in [
            json!({"name": "Oldest & Lowest", "start_date": "2020-02-01", "price": 10}),
            json!({
                "name": "Annual",
                "cycle": 4,
                "currency_id": 101,
                "price": 264,
                "auto_renew": false
            }),
            json!({"name": "Disabled", "price": 500, "inactive": true}),
            json!({"name": "One-off", "cycle": 5, "auto_renew": false, "price": 900}),
            json!({
                "name": "Excluded",
                "exclude_from_stats": true,
                "price": 9900,
                "start_date": "2013-01-01"
            }),
        ] {
            let item = agent_tests::sample()
                .merge(json!({
                    "auto_renew": true,
                    "next_payment": "2026-02-01",
                    "start_date": "2025-02-01"
                }))
                .merge(data);
            u.save_sub(&J::Null, &item)?;
        }
        let r = p.rollup(u, &Filter::default())?;
        let doc = u.report_tool("statistics_summary", &json!({}))?;
        assert_eq!(doc, r.insights);
        assert_eq!((doc["monthly"].f(), rounded(r.monthly, 2)), (30., 30.));
        assert_eq!(doc["manual_renewals"], 1);
        assert_eq!(doc["months_over_budget"], 12);
        assert_eq!(doc["peak_month"]["month"], "2026-02");
        for group in [
            "new_by_start_year",
            "monthly_by_cycle_id",
            "monthly_by_currency",
        ] {
            assert_eq!(doc[group].items().len(), 2, "{group}");
        }
        assert_eq!(doc["oldest"]["name"], "Oldest & Lowest");
        assert_eq!(doc["cheapest"]["monthly"].f(), 10.);
        assert!(doc["lifetime_estimate"].f() > 0.);
        Ok(())
    })?;
    p.settings["screenshot_privacy_mode"] = true.into();
    p.read(|u| {
        assert!(p.rollup(u, &Filter::default())?.insights.is_null());
        Ok(())
    })
}

#[test]
fn price_sort_uses_common_currency_even_if_displaying_originals() -> Result<()> {
    let (_dir, app, _) = service()?;
    let mut req = Req::internal();
    req.method = Method::GET;
    req.headers
        .insert(header::COOKIE, HeaderValue::from_static("sortOrder=price"));
    let mut page = isolated(&app, &req, 1)?;
    page.api = false;
    page.session = sha("wallos-upstream-owner");
    assert_eq!(page.filter_query()?.sort, "price");
    page.write(|u| {
        for data in [
            json!({"name": "EUR", "price": 55}),
            json!({"name": "CNY", "currency_id": 102, "price": 72}),
            json!({
                "name": "Annual",
                "currency_id": 101,
                "price": 110,
                "cycle": 4
            }),
        ] {
            u.save_sub(&J::Null, &agent_tests::sample().merge(data))?;
        }
        Ok(())
    })?;
    for convert in [false, true] {
        for monthly in [false, true] {
            page.settings["convert_currency"] = convert.into();
            page.settings["monthly_price"] = monthly.into();
            let mut view = page.base_view();
            page.subscription_page(&mut view, false)?;
            let cards = view["cards"].items();
            let names = cards.iter().map(|r| r["name"].s()).collect::<Vec<_>>();
            assert_eq!(
                names,
                if monthly {
                    ["EUR", "CNY", "Annual"]
                } else {
                    ["Annual", "EUR", "CNY"]
                }
            );
            let price =
                |name| cards.iter().find(|r| r["name"].s() == name).unwrap()["displayPrice"].s();
            assert_eq!(price("EUR"), "€55.00");
            assert_eq!(price("CNY"), if convert { "€9.00" } else { "¥72.00" });
            assert_eq!(
                price("Annual"),
                match (convert, monthly) {
                    (true, true) => "€8.33",
                    (true, false) => "€100.00",
                    (false, true) => "$9.17",
                    (false, false) => "$110.00",
                }
            );
        }
    }
    Ok(())
}

#[test]
fn report_windows_cross_new_year_without_counting_a_charge_twice() -> Result<()> {
    let (_dir, app, _key) = service()?;
    let request = Req::internal();
    let mut p = isolated(&app, &request, 1)?;
    p.path = "index";
    p.now = "2026-12-20T08:00:00Z"
        .parse::<Timestamp>()
        .unwrap()
        .to_zoned_datetime(Tz::UTC);
    p.user["use_custom_period"] = true.into();
    p.write(|u| {
        u.exec("UPDATE user SET use_custom_period=1, budget_period_type='monthly',
                budget_period_anchor_date='2026-12-15' WHERE id=1", vec![])?;
        let item = agent_tests::sample().merge(json!({
            "cycle":2, "auto_renew":true,
            "start_date":"2026-12-07", "next_payment":"2026-12-28"
        }));
        let id = u.save_sub(&J::Null, &item)?;
        let sub = u.owned("subscriptions",id)?;
        u.set_rules(&sub, &[json!({"rule_type":"one_time","price":8.8,"currency_id":101,"start_date":"2027-01-04"})])?;
        // Past expenses retain their saved currency even when the account
        // changes its main currency. 11 USD at the fixture rate equals 10 EUR.
        u.exec("INSERT INTO subscription_payment_records (user_id,subscription_id,
                due_date,paid_at,amount_original,currency_id,currency_code_snapshot,
                main_currency_code_snapshot,fx_rate_to_main_snapshot,amount_main_snapshot,status)
                VALUES(1,?,'2026-12-14','2026-12-18',11,101,'USD','USD',1,11,'paid')", bind![id])?;
        let f = Filter::default();
        let dashboard = p.rollup(u, &f)?;
        let stats = u.analytics(&f, Analysis::Statistics)?;
        let report = u.budget_report(&stats);
        assert_eq!(report["period"]["to"],"2027-01-14");
        assert_eq!(report["period"]["actual"].f(),10.);
        assert_eq!(report["period"]["forecast"].f(),58.);
        assert_eq!(report["year"]["forecast"].f(),25.);
        assert_eq!(report, dashboard.budget);
        assert_eq!(dashboard.current_forecast.len(),3);
        assert_eq!(dashboard.current_forecast[1]["total_amount"].f(), 8.);
        assert_eq!(dashboard.projected.len(),1);
        assert_eq!(dashboard.actual.len(),1);
        assert!(dashboard.projection.is_empty());
        assert_eq!(u.analytics(&f, Analysis::PeriodNotice)?.period_amount,58.);
        assert_eq!(u.analytics(&f, Analysis::Projection)?.forecast("2027-01"),83.);
        assert_eq!(stats.forecast("2027-01"),83.);
        // After the New Year the prior month's payment is still in this
        // custom period but cannot appear in the new year's actuals.
        u.now = "2027-01-01T04:00:00Z".parse::<Timestamp>().unwrap().to_zoned_datetime(Tz::UTC);
        let jan = u.budget_report(&u.analytics(&f, Analysis::Budget)?);
        assert_eq!(jan["period"]["actual"].f(),10.);
        assert_eq!(jan["period"]["forecast"].f(),33.);
        assert_eq!(jan["year"]["actual"].f(),0.);
        Ok(())
    })
}
