package main

import (
	"context"
	"encoding/json"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"time"
)

// Capture basic timing for dynamic web requests only. No raw query strings,
// cookies, authorization headers, request bodies or server error traces.
type statusWriter struct {
	http.ResponseWriter
	code int
}

func (s *statusWriter) WriteHeader(n int) {
	if s.code == 0 {
		s.code = n
		s.ResponseWriter.WriteHeader(n)
	}
}
func (s *statusWriter) Write(data []byte) (int, error) {
	if s.code == 0 {
		s.WriteHeader(200)
	}
	return s.ResponseWriter.Write(data)
}
func (s *statusWriter) Unwrap() http.ResponseWriter { return s.ResponseWriter }
func truncated(v any, n int) string {
	text := str(v)
	if len(text) > n {
		text = strings.ToValidUTF8(text[:n], "")
	}
	return strings.Map(func(r rune) rune {
		if r < 32 || r == 127 {
			return ' '
		}
		return r
	}, text)
}
func (p *page) requestInfo() row {
	r := p.r
	headers := row{}
	for _, name := range []string{"Accept-Language", "Sec-Fetch-Site", "Sec-Fetch-Mode"} {
		if s := r.Header.Get(name); s != "" {
			headers[name] = truncated(s, 160)
		}
	}
	return row{"user_id": p.uid, "username": str(p.user["username"]), "path": truncated(r.URL.Path, 240), "method": r.Method, "ip_address": p.app.client(r), "user_agent": truncated(r.UserAgent(), 240), "headers_json": compact(headers)}
}
func (p *page) logActivity(started time.Time, code int, err error) {
	if code == 404 || !browserRoute(p.path) || p.path == "manifest" || p.path == "manifest.json" || p.path == "custom.css" || !enabled("WALLOS_ACCESS_LOGS", true) || p.app.db.unavailable.Load() {
		return
	}
	if code == 0 {
		code = 200
	}
	ctx, cancel := context.WithTimeout(context.WithoutCancel(p.ctx), 1500*time.Millisecond)
	defer cancel()
	r := p.requestInfo()
	dt := time.Since(started).Milliseconds()
	_ = p.app.db.with(ctx, 0, true, func(u *unit) {
		u.insert("request_logs", merge(r, row{"duration_ms": dt, "status_code": code, "completed_at": time.Now().UTC().Format(time.DateTime)}))
		if code == 403 || code == 429 || code >= 500 || code == 401 && p.uid != 0 {
			label := "http_" + str(code)
			if err != nil {
				label = explain(err).Code
			}
			kind := "request_failure"
			if code == 429 {
				kind = "rate_limit"
			} else if code == 403 {
				kind = "access_denied"
			}
			u.insert("security_anomalies", merge(r, row{"anomaly_type": kind, "anomaly_code": label, "message": http.StatusText(code), "details_json": compact(row{"duration_ms": dt, "status": code})}))
		}
	})
}

// Count and charge in the same IMMEDIATE transaction. A concurrent upload
// cannot check against an identical stale total and slip past a byte limit.
func (p *page) charge(kind string, count int, size int64) {
	if p.uid <= 1 || count <= 0 || !truth(p.admin["advanced_rate_limit_enabled"]) {
		return
	}
	category := kind
	if kind != "backend_request" {
		category = "subscription_" + kind
	}
	p.write(func(u *unit) {
		for _, period := range []string{"minute", "hour"} {
			usage := u.one("SELECT coalesce(sum(unit_count),0) AS items,coalesce(sum(byte_count),0) AS bytes FROM rate_limit_usage WHERE user_id=? AND category=? AND created_at>=datetime('now',?)", u.uid, category, "-1 "+period)
			maxCount, maxBytes := integer(p.admin[kind+"_limit_per_"+period]), integer(p.admin[kind+"_mb_per_"+period])<<20
			if maxCount > 0 && integer(usage["items"])+count > maxCount || maxBytes > 0 && int64(integer(usage["bytes"]))+size > int64(maxBytes) {
				fail(fault(429, "rate_limited", p.t("rate_limit_generic_label", "Rate limit exceeded.")))
			}
		}
		u.insert("rate_limit_usage", row{"user_id": u.uid, "username": str(p.user["username"]), "category": category, "unit_count": count, "byte_count": size, "path": truncated(p.r.URL.Path, 240)})
	})
}

var anomalyLabel = regexp.MustCompile(`^[A-Za-z0-9._-]{1,80}$`)

func (p *page) clientAnomaly() {
	code := trimmed(p.rowIn["anomaly_code"])
	if !anomalyLabel.MatchString(code) {
		code = "client_error"
	}
	details := row{}
	var payload row
	if json.Unmarshal([]byte(str(p.rowIn["details_json"])), &payload) == nil {
		for _, key := range []string{"status", "status_code", "line", "column", "duration_ms", "online"} {
			if payload[key] != nil {
				details[key] = integer(payload[key])
			}
		}
	}
	p.write(func(u *unit) {
		if integer(u.val("SELECT count(*) FROM security_anomalies WHERE user_id=? AND anomaly_type='client_runtime' AND created_at>=datetime('now','-1 minute')", u.uid)) < 15 {
			u.insert("security_anomalies", merge(p.requestInfo(), row{"anomaly_type": "client_runtime", "anomaly_code": code, "message": code, "details_json": compact(details)}))
		}
	})
	p.success(row{})
}
func localStamp(v any, loc *time.Location) string {
	for _, layout := range []string{time.DateTime, time.RFC3339} {
		if d, e := time.Parse(layout, str(v)); e == nil {
			return d.In(loc).Format(time.DateTime)
		}
	}
	return "-"
}
func (p *page) logs(security bool) {
	table, filter := "request_logs", "path||' '||coalesce(username,'')||' '||ip_address||' '||user_agent"
	if security {
		table = "security_anomalies"
		filter += "||' '||anomaly_code||' '||message"
	}
	a := p.rowIn
	where := " WHERE 1=1"
	bind := []any{}
	add := func(rule string, v any) { where += " AND " + rule; bind = append(bind, v) }
	if q := trimmed(a["keyword"]); q != "" {
		add("instr(lower("+filter+"),lower(?))>0", truncated(q, 200))
	}
	for _, key := range []string{"start_at", "end_at"} {
		if raw := trimmed(a[key]); raw != "" {
			raw = strings.Replace(raw, "T", " ", 1)
			if len(raw) == 16 {
				raw += ":00"
			}
			t, e := time.ParseInLocation(time.DateTime, raw, p.now.Location())
			if e != nil {
				fail(invalid("Invalid log interval."))
			}
			op := ">="
			if key == "end_at" {
				op = "<="
			}
			add("created_at"+op+"?", t.UTC().Format(time.DateTime))
		}
	}
	if security {
		if v := trimmed(a["anomaly_type"]); v != "" && v != "all" {
			add("anomaly_type=?", v)
		}
	} else {
		if v := trimmed(a["method"]); v != "" && v != "all" {
			add("method=?", strings.ToUpper(v))
		}
		for k, query := range map[string]string{"status_code": "status_code=?", "request_id": "id=?", "min_duration_ms": "duration_ms>=?"} {
			if raw := trimmed(a[k]); raw != "" && raw != "0" {
				add(query, strictInt(raw, 0, 1<<53-1))
			}
		}
	}
	limit := integer(a["limit"])
	if limit < 1 {
		limit = 100
	}
	res := row{"filters": a}
	key := "logs"
	if security {
		key = "items"
	}
	p.read(func(u *unit) {
		res["total"] = u.val("SELECT count(*) FROM "+table+where, bind...)
		logs := u.rows("SELECT * FROM "+table+where+" ORDER BY id DESC LIMIT ?", append(bind, min(limit, 1000))...)
		for _, r := range logs {
			r["created_at_display"] = localStamp(r["created_at"], p.now.Location())
			r["path"], _, _ = strings.Cut(str(r["path"]), "?")
			var headers row
			_ = json.Unmarshal([]byte(str(r["headers_json"])), &headers)
			safe := pick(headers, "Accept-Language", "Sec-Fetch-Site", "Sec-Fetch-Mode")
			r["headers"] = safe
			r["headers_json"] = compact(safe)
			if security {
				var details row
				_ = json.Unmarshal([]byte(str(r["details_json"])), &details)
				r["details"] = pick(details, "status", "status_code", "duration_ms", "line", "column", "online")
				r["details_json"] = compact(r["details"])
			}
		}
		res[key] = logs
	})
	p.success(res)
}
func (p *page) refreshMarker() {
	r := row{"token": randomHex(16), "requested_at": time.Now().UTC().Format(time.RFC3339)}
	path := filepath.Join(filepath.Dir(p.app.db.path), "client-cache-refresh.json")
	f, e := os.CreateTemp(filepath.Dir(path), ".refresh-*")
	fail(e)
	defer os.Remove(f.Name())
	defer f.Close()
	fail(json.NewEncoder(f).Encode(r))
	fail(f.Sync())
	fail(f.Close())
	fail(os.Rename(f.Name(), path))
	p.success(merge(r, row{"message": p.t("service_worker_cache_refresh_requested")}))
}
func (p *page) runtimeData(u *unit) row {
	now := p.now
	recent := ` WHERE created_at>=datetime('now','-1 day')`
	slow := recent + " AND duration_ms>=1500"
	counts := u.one(`SELECT count(*) AS security_total,coalesce(sum(created_at>=datetime('now','-1 day')),0) AS security_recent_24h,
  coalesce(sum(created_at>=datetime('now','-1 day') AND anomaly_type='client_runtime'),0) AS client_runtime_24h,
  coalesce(sum(created_at>=datetime('now','-1 day') AND anomaly_type='request_failure'),0) AS request_failure_24h FROM security_anomalies`)
	counts["slow_request_24h"] = u.val("SELECT count(*) FROM request_logs" + slow)
	counts["request_recent"] = u.val("SELECT count(*) FROM request_logs" + recent)
	counts["request_total"] = u.val("SELECT count(*) FROM request_logs")
	types := []string{}
	for _, r := range u.rows("SELECT anomaly_type AS kind,count(*) AS n FROM security_anomalies" + recent + " GROUP BY anomaly_type ORDER BY n DESC LIMIT 4") {
		types = append(types, str(r["kind"])+" × "+str(r["n"]))
	}
	marker := row{}
	if b, e := os.ReadFile(filepath.Join(filepath.Dir(p.app.db.path), "client-cache-refresh.json")); e == nil {
		_ = json.Unmarshal(b, &marker)
	}
	token := str(marker["token"])
	refreshDate := localStamp(marker["requested_at"], now.Location())
	result := row{"counts": counts, "generated_at": now.UTC().Format(time.DateTime), "generated_at_display": now.Format(time.DateTime), "type_summary": filled(strings.Join(types, " · "), "-"),
		"cache_refresh": row{"token_short": token[:min(8, len(token))], "requested_at_display": refreshDate}}
	for key, query := range map[string]string{
		"recent_anomalies":     "SELECT id,username,anomaly_type,anomaly_code,message,path,ip_address,created_at FROM security_anomalies" + recent + " ORDER BY id DESC LIMIT 6",
		"recent_slow_requests": "SELECT id,method,path,username,status_code,duration_ms,ip_address,created_at FROM request_logs" + slow + " ORDER BY id DESC LIMIT 6",
		"top_slow_request_groups": `SELECT method,path,count(*) total,round(avg(duration_ms)) avg_duration_ms,max(duration_ms) max_duration_ms,sum(duration_ms) total_duration_ms,
 sum(status_code>=400) failure_count,round(100.0*sum(status_code>=400)/count(*),1) failure_rate_percent,max(created_at) last_seen_at FROM request_logs` + slow + " GROUP BY method,path ORDER BY total_duration_ms DESC LIMIT 6",
	} {
		records := u.rows(query)
		for _, r := range records {
			r["path"], _, _ = strings.Cut(str(r["path"]), "?")
			r["time_label"] = localStamp(coalesce(r["created_at"], r["last_seen_at"]), now.Location())
			r["created_at_display"] = r["time_label"]
			r["last_seen_at_display"] = r["time_label"]
		}
		result[key] = records
	}
	return result
}
func (p *page) logCommand(action string) {
	if slices.Contains([]string{"clearaccesslogs", "clearsecurityanomalies"}, action) {
		p.write(func(u *unit) {
			if action == "clearaccesslogs" {
				u.exec("DELETE FROM request_logs")
			} else {
				u.exec("DELETE FROM security_anomalies")
			}
		})
		p.success(row{"message": p.t("success")})
		return
	}
	if action == "runtimeobservability" {
		var result row
		p.read(func(u *unit) { result = p.runtimeData(u) })
		p.success(result)
		return
	}
	p.logs(action == "securityanomalies")
}
