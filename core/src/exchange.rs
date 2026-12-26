//! Fetch quotes outside the transaction. Apply only if the account, base
//! currency and rate provider still match the original snapshot.
use crate::*;
struct Quote {
    values: HashMap<String, f64>,
    usage: J,
}

fn exchange_error() -> Fault {
    fault(
        502,
        "exchange_failed",
        "No usable exchange rates. Previous rates have been preserved.",
    )
}

fn fiat(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_uppercase())
}

fn read_rates(
    provider: i64,
    base: &str,
    bytes: &[u8],
    headers: &axum::http::HeaderMap,
) -> Result<Quote> {
    let data = strict(bytes).map_err(|_| exchange_error())?;
    let mut values = HashMap::new();
    let mut usage = J::Null;
    let mut put = |code: &str, v: &J| {
        let code = code.to_ascii_uppercase();
        let rate = v.f();
        if fiat(&code) && positive_rate(rate) {
            values.insert(code, rate);
        }
    };
    if provider == 2 {
        for r in data.items() {
            if r["base"].or_text(base) == base {
                put(r["quote"].s(), &r["rate"])
            }
        }
    } else {
        let expected = if provider == 3 {
            if data["result"] != "success" || data["base_code"].or_text(base) != base {
                return Err(exchange_error());
            }
            base
        } else {
            if !data["success"].yes() || data["base"].or_text("EUR") != "EUR" {
                return Err(exchange_error());
            }
            "EUR"
        };
        for (k, v) in data["rates"].fields() {
            put(k, v)
        }
        if values.is_empty() {
            return Err(exchange_error());
        }
        values.insert(expected.to_owned(), 1.);
        if provider == 1 {
            let number = |k: &str| headers.get(k)?.to_str().ok()?.parse::<i64>().ok();
            if let (Some(limit), Some(remaining)) = (
                number("x-ratelimit-limit-month"),
                number("x-ratelimit-remaining-month"),
            ) && limit > 0
                && (0..=limit).contains(&remaining)
            {
                usage = json!({"used": limit-remaining, "total": limit})
            }
        }
        if expected != base {
            let rate = *values.get(base).ok_or_else(exchange_error)?;
            for v in values.values_mut() {
                *v /= rate;
                if !positive_rate(*v) {
                    return Err(exchange_error());
                }
            }
        }
    }
    if values.is_empty() {
        return Err(exchange_error());
    }
    values.insert(base.into(), 1.);
    Ok(Quote { values, usage })
}

fn load_rates(cfg: &J, base: &str) -> Result<Quote> {
    let provider = cfg["provider"].i();
    let key = cfg["api_key"].s();
    if !fiat(base)
        || !(0..=3).contains(&provider)
        || provider < 2 && (key.is_empty() || !simple_value(&cfg["api_key"], 1024))
    {
        return Err(invalid("Check the provider, base currency and API key."));
    }
    let mut headers = vec![];
    let endpoint = match provider {
        0 => format!(
            "https://data.fixer.io/api/latest?base=EUR&access_key={}",
            encoded(key)
        ),
        1 => {
            headers.push(("apikey".into(), key.into()));
            "https://api.apilayer.com/fixer/latest?base=EUR".into()
        }
        2 => format!("https://api.frankfurter.dev/v2/rates?base={base}"),
        _ => format!("https://allratestoday.com/api/open/latest/{base}"),
    };
    let remote = Destinations::default()
        .request("GET", &endpoint, &headers, vec![], 2 << 20, 15)
        .map_err(|_| exchange_error())?;
    if remote.status != 200 {
        return Err(exchange_error());
    }
    read_rates(provider, base, &remote.data, &remote.headers)
}

impl Unit<'_> {
    fn exchange_state(&self) -> Result<J> {
        let rows = self.rows(
            "SELECT id,code,rate FROM currencies WHERE user_id=? ORDER BY id",
            bind![self.uid],
        )?;
        let base = self.val(
            "SELECT c.code FROM user a JOIN currencies c ON c.user_id=a.id AND \
             c.id=a.main_currency WHERE a.id=?",
            bind![self.uid],
        )?;
        Ok(json!({"base": base, "currencies": rows, "provider": self.owned_setting("fixer")?}))
    }

    fn apply_rates(&self, snapshot: &J, quote: &Quote) -> Result<J> {
        if snapshot != &self.exchange_state()? {
            return Err(conflict());
        }
        let rows = snapshot["currencies"].items();
        let mut changed = 0;
        let mut skipped = vec![];
        for c in rows {
            let code = c["code"].s().to_ascii_uppercase();
            let Some(rate) = quote.values.get(&code).filter(|r| positive_rate(**r)) else {
                skipped.push(code);
                continue;
            };
            self.exec(
                "UPDATE currencies SET rate=? WHERE id=? AND user_id=?",
                bind![rate.to_string(), c["id"], self.uid],
            )?;
            if code != snapshot["base"].s() {
                changed += 1
            }
        }
        if changed == 0 && rows.len() > 1 {
            return Err(exchange_error());
        }
        let day = self.today().to_string();
        self.update_setting("last_exchange_update", &json!({"date": day}))?;
        if !quote.usage.is_null() {
            self.update_setting("exchange_usage", &quote.usage)?
        }
        Ok(json!({"updated": changed, "skipped": skipped, "date": day}))
    }
}

impl Page<'_> {
    pub fn exchange(&self) -> Web {
        self.private_guard()?;
        match self.path {
            "endpoints/settings/fixer_usage" => {
                let usage =
                    self.read(|u| Ok(u.owned_setting("exchange_usage")?.pick("used total")))?;
                if usage.fields().is_empty() {
                    return self.json(json!({"success": false}));
                }
                self.success(usage)
            }
            "endpoints/currency/fixer_api_key" => {
                let a = &self.input;
                let provider = if a["provider"].is_null() {
                    0
                } else {
                    int_range(&a["provider"].text(), 0, 3)?
                };
                let mut key = a["api_key"].s().trim();
                let snapshot = self.read(|u| u.exchange_state())?;
                let old = &snapshot["provider"];
                if provider >= 2 || a["clear"].yes() {
                    key = ""
                } else if matches!(key, "" | "********") {
                    key = if old["provider"].i() == provider {
                        old["api_key"].s()
                    } else {
                        ""
                    }
                }
                let cfg = json!({"provider": provider, "api_key": key});
                let quote = if provider < 2
                    && !key.is_empty()
                    && (key != old["api_key"].s() || provider != old["provider"].i())
                {
                    Some(load_rates(&cfg, snapshot["base"].s())?)
                } else {
                    None
                };
                if provider < 2 && key.is_empty() && !a["clear"].yes() {
                    return Err(invalid("Enter the API key for this provider."));
                }
                let configured = provider >= 2 || !key.is_empty();
                let mut result = json!({
                    "message": self.tf("currency_provider_saved","Exchange rate provider saved."),
                    "configured": configured
                });
                self.write(|u| {
                    if snapshot != u.exchange_state()? {
                        return Err(conflict());
                    }
                    u.exec("DELETE FROM exchange_usage WHERE user_id=?", bind![u.uid])?;
                    u.exec(
                        "DELETE FROM last_exchange_update WHERE user_id=?",
                        bind![u.uid],
                    )?;
                    if let Some(q) = quote {
                        result.extend_from(u.apply_rates(&snapshot, &q)?)
                    }
                    u.exec("DELETE FROM fixer WHERE user_id=?", bind![u.uid])?;
                    if configured {
                        u.update_setting("fixer", &cfg)
                    } else {
                        u.update_setting("settings", &json!({"convert_currency": 0}))
                    }
                })?;
                self.success(result)
            }
            _ => self.success(
                self.refresh_rates(self.input["force"].yes())?
                    .merge(json!({"message": self.t("success")})),
            ),
        }
    }

    pub fn refresh_rates(&self, force: bool) -> Result<J> {
        let snapshot = self.read(|u| {
            if !force && u.owned_setting("last_exchange_update")?["date"] == u.today().to_string() {
                return Ok(None);
            }
            Ok(Some(u.exchange_state()?))
        })?;
        let Some(snapshot) = snapshot else {
            return Ok(json!({"current": true, "date": self.today().to_string()}));
        };
        let quote = load_rates(&snapshot["provider"], snapshot["base"].s())?;
        self.write(|u| u.apply_rates(&snapshot, &quote))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn currency_bases_and_usage() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-ratelimit-limit-month", "100".parse().unwrap());
        headers.insert("x-ratelimit-remaining-month", "80".parse().unwrap());
        for (provider, raw, rate) in [
            (
                0,
                r#"{"success":true,"base":"EUR","rates":{"CNY":8,"USD":2}}"#,
                4.,
            ),
            (1, r#"{"success":true,"rates":{"USD":2,"CNY":4.5}}"#, 2.25),
            (
                2,
                r#"[{"base":"EUR","quote":"CNY","rate":42},{"base":"USD","quote":"CNY","rate":7.5},{"quote":"BTC","rate":0}]"#,
                7.5,
            ),
            (
                3,
                r#"{"result":"success","base_code":"USD","rates":{"CNY":7.7,"ILS":-1}}"#,
                7.7,
            ),
            (
                2,
                r#"[{"base":"EUR","quote":"CNY","rate":123},{"rate":0}]"#,
                0.,
            ),
            (3, r#"{"result":"error","rates":{"CNY":1}}"#, 0.),
            (3, "{}", 0.),
            (0, r#"{"success":true,"rates":{"GBP":1}}"#, 0.),
        ] {
            let q = read_rates(provider, "USD", raw.as_bytes(), &headers);
            if rate == 0. {
                assert!(q.is_err());
                continue;
            }
            let q = q.unwrap();
            assert_eq!(q.values["CNY"], rate);
            assert_eq!(q.values["USD"], 1.);
            if provider == 1 {
                assert_eq!(q.usage["used"], 20)
            }
        }
    }

    #[test]
    fn currency_rolls_back_and_rejects_stale_quotes() -> Result<()> {
        let (_dir, db) = fixture::fresh();
        fixture::seed_accounts(&db)?;
        let initial = db.read(1, |u| u.exchange_state())?;
        let q = read_rates(
            0,
            "EUR",
            br#"{"success":true,"rates":{"USD":2,"CNY":10,"GBP":2}}"#,
            &Default::default(),
        )?;
        db.write(1, |u| {
            u.exec(
                "CREATE TRIGGER reject_rate BEFORE UPDATE ON currencies WHEN NEW.id=102 BEGIN \
                 SELECT RAISE(ABORT,'reject'); END",
                vec![],
            )
        })?;
        assert!(db.write(1, |u| u.apply_rates(&initial, &q)).is_err());
        db.write(1, |u| {
            u.exec("DROP TRIGGER reject_rate", vec![])?;
            assert_eq!(u.owned("currencies", 101)?["rate"].f(), 1.1);
            assert!(u.owned_setting("last_exchange_update")?.is_null());
            u.apply_rates(&initial, &q)?;
            u.rebase_currency(101)?;
            for (id, rate) in [(100, 0.5), (101, 1.), (102, 5.), (200, 1.)] {
                assert_eq!(
                    u.val("SELECT rate FROM currencies WHERE id=?", bind![id])?
                        .f(),
                    rate
                )
            }
            Ok(())
        })?;
        assert_eq!(
            db.write(1, |u| u.apply_rates(&initial, &q))
                .unwrap_err()
                .status,
            409
        );
        Ok(())
    }
}
