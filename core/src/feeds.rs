//! Calendar and spreadsheet consumers depend on stable identifiers,
//! UTF-8 aware iCalendar folding and the original export column order.
use crate::*;
fn escape_ical(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace("\r\n", "\n")
        .replace(['\n', '\r'], "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

fn add_line(out: &mut String, line: &str) {
    let mut n = 0;
    for c in line.chars() {
        if matches!(c, '\n' | '\r' | '\0') {
            continue;
        }
        if n + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            n = 1
        }
        out.push(c);
        n += c.len_utf8()
    }
    out.push_str("\r\n")
}

impl Unit<'_> {
    pub fn rotate_calendar(&self, action: &str) -> Result<J> {
        self.exec("DELETE FROM app_calendars WHERE user_id=?", bind![self.uid])?;
        match action {
            "revoke" => {
                self.exec(
                    "DELETE FROM calendar_tokens WHERE user_id=?",
                    bind![self.uid],
                )?;
                Ok(J::Null)
            }
            "rotate" => {
                let token = format!("wcal_{}", random(32));
                self.exec("INSERT INTO calendar_tokens(user_id,digest,created_at) VALUES(?,?,unixepoch()) \
                           ON CONFLICT(user_id) DO UPDATE SET \
                           digest=excluded.digest,created_at=excluded.created_at", bind![self.uid, sha(&token)])?;
                Ok(token.into())
            }
            _ => Err(invalid("Invalid calendar action.")),
        }
    }

    pub fn icalendar(&self, id: i64, convert: bool) -> Result<String> {
        let mut subs = if id == 0 {
            self.read_subs(
                &Filter {
                    sort: "next_payment".into(),
                    ..Default::default()
                },
                true,
                false,
            )?
        } else {
            let sub = self.owned("subscriptions", id)?;
            if sub["lifecycle_status"] != "active" {
                return Err(missing("Subscription"));
            }
            vec![sub]
        };
        let ids = compact(&record_ids(&subs));
        self.relations(&mut subs, &ids)?;
        let members = self.lookup("household")?;
        let cats = self.lookup("categories")?;
        let methods = self.lookup("payment_methods")?;
        let currencies = self.lookup("currencies")?;
        let pricing = self.pricing(&ids)?;
        let main = self
            .val("SELECT main_currency FROM user WHERE id=?", bind![self.uid])?
            .i();
        let days = self
            .val(
                "SELECT days FROM notification_settings WHERE user_id=? ORDER BY rowid LIMIT 1",
                bind![self.uid],
            )?
            .i();
        let mut out = String::new();
        let mut add = |line: &str| add_line(&mut out, line);
        for line in [
            "BEGIN:VCALENDAR",
            "VERSION:2.0",
            "PRODID:-//Wallos//iCalendar//EN",
            "NAME:Wallos",
            "X-WR-CALNAME:Wallos",
        ] {
            add(line)
        }
        let stamp = Timestamp::now().strftime("%Y%m%dT%H%M%SZ").to_string();
        for sub in subs {
            let id = sub["id"].i();
            let Some(due) = date(sub["next_payment"].s()) else {
                continue;
            };
            let Ok(end) = due.tomorrow() else {
                continue;
            };
            let price = pricing.at(&sub, &Schedule::from(&sub), sub["next_payment"].s());
            let (amount, cid) = if convert && positive_rate(price["fx_rate_to_main"].f()) {
                (price["amount_main"].f(), main)
            } else {
                (price["amount_original"].f(), price["currency_id"].i())
            };
            let desc = format!(
                "Price: {}{amount:.2}\nCategory: {}\nPayment Method: {}\nPayer: {}\nNotes: {}",
                lookup(&currencies, cid)["symbol"].s(),
                rel_names(&cats, &sub["category_ids"]),
                lookup(&methods, sub["payment_method_id"].i())["name"].s(),
                rel_names(&members, &sub["payer_ids"]),
                decoded(sub["notes"].s())
            );
            add("BEGIN:VEVENT");
            add(&format!("UID:wallos-subscription-{id}@wallos"));
            add(&format!("DTSTAMP:{stamp}"));
            add(&format!(
                "SUMMARY:{}",
                escape_ical(&decoded(sub["name"].s()))
            ));
            add(&format!("DESCRIPTION:{}", escape_ical(&desc)));
            add(&format!("DTSTART;VALUE=DATE:{}", due.strftime("%Y%m%d")));
            add(&format!("DTEND;VALUE=DATE:{}", end.strftime("%Y%m%d")));
            add(&format!(
                "LOCATION:{}",
                escape_ical(&decoded(sub["url"].s()))
            ));
            let trigger = match sub["notify_days_before"].i() {
                -1 => days,
                0 => 1,
                n => n,
            }
            .max(0);
            add("BEGIN:VALARM");
            add(&format!("TRIGGER:-P{trigger}D"));
            for line in [
                "ACTION:DISPLAY",
                "DESCRIPTION:Reminder",
                "END:VALARM",
                "END:VEVENT",
            ] {
                add(line)
            }
        }
        add("END:VCALENDAR");
        Ok(out)
    }
}

impl Page<'_> {
    pub fn calendar_token(&self) -> Web {
        self.private_guard()?;
        let token = self.write(|u| u.rotate_calendar(self.input["action"].s()))?;
        self.success(json!({"token": token, "active": !token.is_null()}))
    }

    pub fn send_calendar(&self, value: String) -> Web {
        let mut res = reply(200, "text/calendar; charset=utf-8", value);
        set_header(
            &mut res,
            "content-disposition",
            "attachment; filename=\"wallos.ics\"",
        );
        set_header(&mut res, "referrer-policy", "no-referrer");
        Ok(res)
    }

    pub fn api_key(&self) -> &str {
        if let Some(key) = self.req.h("authorization").strip_prefix("Bearer ") {
            return key.trim();
        }
        let key = self.req.h("x-api-key");
        if !key.is_empty() {
            return key.trim();
        }
        if self.req.method == Method::POST {
            return self
                .input
                .get("api_key")
                .unwrap_or(&self.input["apiKey"])
                .s()
                .trim();
        }
        ""
    }

    pub fn calendar_feed(&mut self) -> Web {
        self.parse(64 << 10)?;
        let token = if self.req.query.contains_key("token") {
            Some(self.q("token"))
        } else {
            self.input.get("token").map(Fields::s)
        };
        let data = self.app.db.read(0, |u| {
            if let Some(t) = token {
                if t.strip_prefix("wcal_").is_some_and(token64) {
                    u.uid = u.val("SELECT u.id FROM calendar_tokens t JOIN user u ON u.id=t.user_id WHERE \
                                   t.digest=?1 AND u.account_status='active'
                                   UNION ALL SELECT u.id FROM app_calendars t JOIN user u ON u.id=t.user_id \
                                   WHERE t.digest=?1 AND u.account_status='active' AND (u.api_key='v2:'||t.owner OR \
                                   EXISTS(SELECT 1 FROM app_access s WHERE s.user_id=u.id AND s.digest=t.owner AND \
                                   s.expires_at>unixepoch()))", bind![sha(t)])?.i();
                }
            } else if !self.api_key().is_empty() {
                u.uid = u.mobile_account(self.api_key())?["id"].i()
            }
            if u.uid == 0 {
                return Err(fault(401, "unauthorized", "Invalid calendar link."));
            }
            u.localize()?;
            u.icalendar(0, self.input["convert_currency"].yes())
        })?;
        self.send_calendar(data)
    }

    pub fn export_subscriptions(&self) -> Web {
        self.export_guard()?;
        let records = self.read(|u| {
            let refs = self.reference_view(u)?;
            let [curr, cats, people, methods, pages] = [
                "currencies",
                "categories",
                "members",
                "paymentMethods",
                "pages",
            ]
            .map(|k| index(&refs[k]));
            let mut rows = u.rows(
                "SELECT * FROM subscriptions WHERE user_id=? AND lifecycle_status='active' ORDER \
                 BY id",
                bind![u.uid],
            )?;
            let ids = compact(&record_ids(&rows));
            u.relations(&mut rows, &ids)?;
            Ok(rows
                .iter()
                .map(|s| {
                    let c = lookup(&curr, s["currency_id"].i());
                    let disabled = s["inactive"].yes();
                    let cycle = s["cycle"].i();
                    let f = s["frequency"].i();
                    let period = if !(1..=4).contains(&cycle) {
                        "One-time".to_owned()
                    } else if f <= 1 {
                        CYCLES[cycle as usize - 1].into()
                    } else {
                        format!(
                            "Every {f} {}",
                            ["Days", "Weeks", "Months", "Years"][cycle as usize - 1]
                        )
                    };
                    ExportRow {
                        name: decoded(s["name"].s()),
                        period,
                        due: s["next_payment"].text(),
                        renewal: if s["auto_renew"].yes() {
                            "Automatic"
                        } else {
                            "Manual"
                        },
                        category: rel_names(&cats, &s["category_ids"]),
                        method: lookup(&methods, s["payment_method_id"].i())["name"].text(),
                        payers: rel_names(&people, &s["payer_ids"]),
                        price: format!("{}{}", c["symbol"].s(), s["price"].text()),
                        notes: decoded(s["notes"].s()),
                        url: decoded(s["url"].s()),
                        state: if disabled { "Disabled" } else { "Enabled" },
                        notifications: if s["notify"].yes() {
                            "Enabled"
                        } else {
                            "Disabled"
                        },
                        cancellation: s["cancellation_date"].text(),
                        active: if disabled { "No" } else { "Yes" },
                        start: s["start_date"].text(),
                        currency: c["code"].text(),
                        page: lookup(&pages, s["subscription_page_id"].i())["name"].text(),
                    }
                })
                .collect::<Vec<_>>())
        })?;
        Ok(reply(
            200,
            JSON,
            format!(
                r#"{{"success":true,"status":"Success","subscriptions":{}}}"#,
                compact(&records)
            ),
        ))
    }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "PascalCase")]
struct ExportRow {
    name: String,
    #[serde(rename = "Payment Cycle")]
    period: String,
    #[serde(rename = "Next Payment")]
    due: String,
    renewal: &'static str,
    category: String,
    #[serde(rename = "Payment Method")]
    method: String,
    #[serde(rename = "Paid By")]
    payers: String,
    price: String,
    notes: String,
    #[serde(rename = "URL")]
    url: String,
    state: &'static str,
    notifications: &'static str,
    #[serde(rename = "Cancellation Date")]
    cancellation: String,
    active: &'static str,
    #[serde(rename = "Start Date")]
    start: String,
    currency: String,
    page: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn folds_multibyte_lines() {
        let mut out = String::new();
        let line = "订阅".repeat(65);
        add_line(&mut out, &line);
        assert_eq!(out.replace("\r\n ", "").trim_end(), line);
        assert!(out.lines().all(|l| l.len() <= 75));
        assert_eq!(escape_ical("a\nb,c;"), "a\\nb\\,c\\;")
    }
}
