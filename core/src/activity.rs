//! Minimal request metadata. Never store authorization, raw query strings,
//! cookies, form contents or credentials in access and anomaly logs.
use crate::*;
use std::io::Write;
use std::time::Instant;
pub fn truncated(s: &str, n: usize) -> String {
    s[..s.floor_char_boundary(n)]
        .chars()
        .map(|c| if c.is_ascii_control() { ' ' } else { c })
        .collect()
}

pub fn local_stamp(v: &J, loc: Tz) -> String {
    let d = DateTime::strptime("%F %T", v.s())
        .and_then(|d| Tz::UTC.to_timestamp(d))
        .or_else(|_| v.s().parse::<Timestamp>());
    d.map(|d| d.to_zoned_datetime(loc).strftime("%F %T").to_string())
        .unwrap_or_else(|_| "-".into())
}

pub fn utc_stamp() -> String {
    Timestamp::now().strftime("%F %T").to_string()
}

impl Page<'_> {
    pub fn request_info(&self) -> J {
        let mut h = json!({});
        for k in ["Accept-Language", "Sec-Fetch-Site", "Sec-Fetch-Mode"] {
            let s = self.req.h(k);
            if !s.is_empty() {
                h[k] = truncated(s, 160).into()
            }
        }
        json!({
            "user_id": self.uid,
            "username": self.user["username"].s(),
            "path": truncated(&self.req.path,240),
            "method": self.req.method.as_str(),
            "ip_address": self.req.client,
            "user_agent": truncated(self.req.h("user-agent"),240),
            "headers_json": compact(&h)
        })
    }

    pub fn log_activity(&self, start: Instant, status: StatusCode, err: Option<&'static str>) {
        let code = status.as_u16();
        if code == 404
            || !browser_route(self.path)
            || matches!(self.path, "manifest" | "manifest.json" | "custom.css")
            || !enabled("WALLOS_ACCESS_LOGS", true)
        {
            return;
        }
        let info = self.request_info();
        let ms = start.elapsed().as_millis() as i64;
        let _ = self.app.db.write(0, |u| {
            u.insert(
                "request_logs",
                &info.clone().merge(json!({
                    "duration_ms": ms,
                    "status_code": code,
                    "completed_at": utc_stamp()
                })),
            )?;
            if matches!(code, 403 | 429) || code >= 500 || code == 401 && self.uid != 0 {
                let label = err
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("http_{code}"));
                let kind = match code {
                    429 => "rate_limit",
                    403 => "access_denied",
                    _ => "request_failure",
                };
                u.insert(
                    "security_anomalies",
                    &info.merge(json!({
                        "anomaly_type": kind,
                        "anomaly_code": label,
                        "message": status.canonical_reason().unwrap_or_default(),
                        "details_json": compact(&json!({"duration_ms":ms,"status":code}))
                    })),
                )?;
            }
            Ok(())
        });
    }

    pub fn charge(&self, kind: &str, count: i64, size: i64) -> Result<()> {
        if self.uid <= 1 || count <= 0 || !self.admin["advanced_rate_limit_enabled"].yes() {
            return Ok(());
        }
        let category = if kind == "backend_request" {
            kind.into()
        } else {
            format!("subscription_{kind}")
        };
        self.write(|u| {
            for period in ["minute", "hour"] {
                let usage = u.one(
                    "SELECT coalesce(sum(unit_count),0) AS items,coalesce(sum(byte_count),0) AS \
                     bytes FROM rate_limit_usage WHERE user_id=? AND category=? AND \
                     created_at>=datetime('now',?)",
                    bind![u.uid, category, format!("-1 {period}")],
                )?;
                let max_count = self.admin[format!("{kind}_limit_per_{period}")].i();
                let max_bytes = self.admin[format!("{kind}_mb_per_{period}")]
                    .i()
                    .saturating_mul(1 << 20);
                if max_count > 0 && usage["items"].i().saturating_add(count) > max_count
                    || max_bytes > 0 && usage["bytes"].i().saturating_add(size) > max_bytes
                {
                    return Err(fault(
                        429,
                        "rate_limited",
                        self.tf("rate_limit_generic_label", "Rate limit exceeded."),
                    ));
                }
            }
            u.insert(
                "rate_limit_usage",
                &json!({
                    "user_id": u.uid,
                    "username": self.user["username"].s(),
                    "category": category,
                    "unit_count": count,
                    "byte_count": size,
                    "path": truncated(&self.req.path,240)
                }),
            )?;
            Ok(())
        })
    }

    pub fn client_anomaly(&self) -> Web {
        let mut code = self.input["anomaly_code"].s().trim();
        if !(1..=80).contains(&code.len())
            || !code
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        {
            code = "client_error"
        }
        let mut details = json!({});
        let payload = self.input["details_json"].parse_or(J::Null);
        for k in [
            "status",
            "status_code",
            "line",
            "column",
            "duration_ms",
            "online",
        ] {
            if !payload[k].is_null() {
                details[k] = payload[k].i().into()
            }
        }
        self.write(|u| {
            if u.val(
                "SELECT count(*) FROM security_anomalies WHERE user_id=? AND \
                 anomaly_type='client_runtime' AND created_at>=datetime('now','-1 minute')",
                bind![u.uid],
            )?
            .i() < 15
            {
                u.insert(
                    "security_anomalies",
                    &self.request_info().merge(json!({
                        "anomaly_type": "client_runtime",
                        "anomaly_code": code,
                        "message": code,
                        "details_json": compact(&details)
                    })),
                )?;
            }
            Ok(())
        })?;
        self.success(json!({}))
    }

    pub fn logs(&self, security: bool) -> Web {
        let (table, extra) = if security {
            ("security_anomalies", "||' '||anomaly_code||' '||message")
        } else {
            ("request_logs", "")
        };
        let filter =
            format!("path||' '||coalesce(username,'')||' '||ip_address||' '||user_agent{extra}");
        let a = &self.input;
        let mut cond = " WHERE 1=1".to_string();
        let mut args = vec![];
        let mut add = |rule: &str, v: J| {
            cond.push_str(" AND ");
            cond.push_str(rule);
            args.push(param(&v))
        };
        let q = a["keyword"].s().trim();
        if !q.is_empty() {
            add(
                &format!("instr(lower({filter}),lower(?))>0"),
                truncated(q, 200).into(),
            )
        }
        for k in ["start_at", "end_at"] {
            let mut s = a[k].s().trim().replacen('T', " ", 1);
            if !s.is_empty() {
                if s.len() == 16 {
                    s.push_str(":00")
                }
                let d = DateTime::strptime("%F %T", &s)
                    .ok()
                    .and_then(|d| {
                        let local = self.now.time_zone().to_ambiguous_timestamp(d);
                        // Reject nonexistent local times. A repeated hour starts
                        // at the earlier of the two instants for log filters.
                        if matches!(local.offset(), jiff::tz::AmbiguousOffset::Gap { .. }) {
                            return None;
                        }
                        local.earlier().ok()
                    })
                    .ok_or_else(|| invalid("Invalid log interval."))?;
                add(
                    if k == "start_at" {
                        "created_at>=?"
                    } else {
                        "created_at<=?"
                    },
                    d.strftime("%F %T").to_string().into(),
                );
            }
        }
        if security {
            let s = a["anomaly_type"].s().trim();
            if !matches!(s, "" | "all") {
                add("anomaly_type=?", s.into())
            }
        } else {
            let s = a["method"].s().trim();
            if !matches!(s, "" | "all") {
                add("method=?", s.to_uppercase().into())
            }
            for (k, sql) in [
                ("status_code", "status_code=?"),
                ("request_id", "id=?"),
                ("min_duration_ms", "duration_ms>=?"),
            ] {
                let s = a[k].text();
                if !matches!(s.trim(), "" | "0") {
                    add(sql, int_range(&s, 0, MAX_ID)?.into())
                }
            }
        }
        let limit = match a["limit"].i() {
            x if x > 0 => x.min(1000),
            _ => 100,
        };
        let mut out = json!({"filters": a});
        let mut rows = self.read(|u| {
            out["total"] = u.val(&format!("SELECT count(*) FROM {table}{cond}"), args.clone())?;
            args.push(limit.into());
            u.rows(
                &format!("SELECT * FROM {table}{cond} ORDER BY id DESC LIMIT ?"),
                args,
            )
        })?;
        for r in &mut rows {
            r["created_at_display"] =
                local_stamp(&r["created_at"], self.now.time_zone().clone()).into();
            r["path"] = r["path"].s().split('?').next().unwrap_or_default().into();
            let h = r["headers_json"]
                .parse_or(J::Null)
                .pick("Accept-Language Sec-Fetch-Site Sec-Fetch-Mode");
            r["headers_json"] = compact(&h).into();
            r["headers"] = h;
            if security {
                let d = r["details_json"]
                    .parse_or(J::Null)
                    .pick("status status_code duration_ms line column online");
                r["details_json"] = compact(&d).into();
                r["details"] = d;
            }
        }
        out[if security { "items" } else { "logs" }] = rows.into();
        self.success(out)
    }

    pub fn refresh_marker(&self) -> Web {
        let data = json!({
            "token": random(16),
            "requested_at": format!("{:.0}",Timestamp::now())
        });
        let path = self.app.marker_path();
        let mut f = tempfile::Builder::new()
            .prefix(".refresh-")
            .tempfile_in(path.parent().unwrap())?;
        f.write_all(compact(&data).as_bytes())?;
        f.as_file().sync_all()?;
        f.persist(path).map_err(|e| e.error)?;
        self.success(data.merge(json!({
            "message": self.t("service_worker_cache_refresh_requested")
        })))
    }

    pub fn runtime_data(&self, u: &Unit) -> Result<J> {
        let recent = " WHERE created_at>=datetime('now','-1 day')";
        let slow = format!("{recent} AND duration_ms>=1500");
        let mut counts = u.one(
            &format!(
                "SELECT (SELECT count(*) FROM security_anomalies) AS security_total,
              count(*) AS security_recent_24h,
              count(*) FILTER(WHERE anomaly_type='client_runtime') AS \
                 client_runtime_24h,
              count(*) FILTER(WHERE anomaly_type='request_failure') AS \
                 request_failure_24h
                 FROM security_anomalies{recent}"
            ),
            vec![],
        )?;
        for (k, expr) in [
            ("slow_request_24h", slow.as_str()),
            ("request_recent", recent),
            ("request_total", ""),
        ] {
            counts[k] = u.val(&format!("SELECT count(*) FROM request_logs{expr}"), vec![])?;
        }
        let types = u
            .rows(
                &format!(
                    "SELECT anomaly_type AS kind,count(*) AS n FROM security_anomalies{recent}
                     GROUP BY anomaly_type ORDER BY n DESC, kind LIMIT 4"
                ),
                vec![],
            )?
            .into_iter()
            .map(|r| format!("{} × {}", r["kind"].s(), r["n"].i()))
            .collect::<Vec<_>>()
            .join(" · ");
        let marker = self.app.marker();
        let token = marker["token"].s();
        let mut result = json!({
            "counts": counts,
            "generated_at": self.now.timestamp().strftime("%F %T").to_string(),
            "generated_at_display": self.now.strftime("%F %T").to_string(),
            "type_summary": if types.is_empty() { "-" } else { &types },
            "cache_refresh": {
                "token_short": &token[..token.floor_char_boundary(8)],
                "requested_at_display": local_stamp(&marker["requested_at"], self.now.time_zone().clone())
            }
        });

        // ORDER BY id LIMIT alone can make SQLite walk the entire log table
        // backwards looking for six rare events. Select matching IDs from
        // the time/duration indexes first, keeping the original ID order.
        for (key, counter, query) in [
            (
                "recent_anomalies",
                "security_recent_24h",
                format!(
                    "WITH candidates AS MATERIALIZED (SELECT id FROM security_anomalies{recent})
                     SELECT \
                     id,username,anomaly_type,anomaly_code,message,path,ip_address,created_at
                     FROM security_anomalies WHERE id IN (SELECT id FROM candidates \
                     ORDER BY id DESC LIMIT 6)
                     ORDER BY id DESC"
                ),
            ),
            (
                "recent_slow_requests",
                "slow_request_24h",
                format!(
                    "WITH candidates AS MATERIALIZED (SELECT id FROM request_logs{slow})
                     SELECT \
                     id,method,path,username,status_code,duration_ms,ip_address,created_at
                     FROM request_logs WHERE id IN (SELECT id FROM candidates ORDER \
                     BY id DESC LIMIT 6)
                     ORDER BY id DESC"
                ),
            ),
            (
                "top_slow_request_groups",
                "slow_request_24h",
                format!(
                    "SELECT method,path,count(*) total,round(avg(duration_ms)) avg_duration_ms,
                  max(duration_ms) max_duration_ms,sum(duration_ms) \
                     total_duration_ms,
                  sum(status_code>=400) failure_count,
                  round(100.0*sum(status_code>=400)/count(*),1) \
                     failure_rate_percent,
                  max(created_at) last_seen_at FROM request_logs{slow}
                     GROUP BY method,path ORDER BY total_duration_ms DESC, method, \
                     path LIMIT 6"
                ),
            ),
        ] {
            let mut records = if counts[counter].i() == 0 {
                Vec::new()
            } else {
                u.rows(&query, vec![])?
            };
            for r in &mut records {
                r["path"] = r["path"].s().split('?').next().unwrap_or_default().into();
                let stamp = local_stamp(
                    r.get("created_at").unwrap_or(&r["last_seen_at"]),
                    self.now.time_zone().clone(),
                );
                r.extend_from(json!({
                    "time_label": stamp,
                    "created_at_display": stamp,
                    "last_seen_at_display": stamp
                }));
            }
            result[key] = records.into();
        }
        Ok(result)
    }

    pub fn log_command(&self, action: &str) -> Web {
        if matches!(action, "clearaccesslogs" | "clearsecurityanomalies") {
            self.write(|u| {
                u.exec(
                    if action == "clearaccesslogs" {
                        "DELETE FROM request_logs"
                    } else {
                        "DELETE FROM security_anomalies"
                    },
                    vec![],
                )
            })?;
            return self.success(json!({"message": self.t("success")}));
        }
        if action == "runtimeobservability" {
            return self.success(self.read(|u| self.runtime_data(u))?);
        }
        self.logs(action == "securityanomalies")
    }
}

impl App {
    pub fn marker_path(&self) -> PathBuf {
        self.db.path.with_file_name("client-cache-refresh.json")
    }

    pub fn marker(&self) -> J {
        fs::read(self.marker_path())
            .ok()
            .and_then(|s| strict(s).ok())
            .unwrap_or_default()
    }
}
