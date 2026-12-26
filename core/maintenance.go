package main

import (
	"database/sql"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"time"
)

func directoryUsage(root string) row {
	dirs, files, errors := 0, 0, 0
	var size int64
	if _, e := os.Lstat(root); !os.IsNotExist(e) {
		_ = filepath.WalkDir(root, func(name string, d fs.DirEntry, e error) error {
			if e != nil {
				errors++
				return nil
			}
			if name != root && strings.HasPrefix(d.Name(), workPrefix) && d.IsDir() {
				return filepath.SkipDir
			}
			if d.IsDir() {
				if name != root {
					dirs++
				}
				return nil
			}
			if !d.Type().IsRegular() {
				return nil
			}
			info, e := d.Info()
			if e != nil {
				errors++
				return nil
			}
			files++
			size += info.Size()
			return nil
		})
	}
	return row{"file_count": files, "directory_count": dirs, "scan_errors": errors, "size_bytes": size, "size_label": byteSize(size)}
}
func (u *unit) sqliteUsage() row {
	pages := integer(u.val("PRAGMA page_count"))
	size := integer(u.val("PRAGMA page_size"))
	free := integer(u.val("PRAGMA freelist_count"))
	return row{"page_count": pages, "page_size": size, "freelist_count": free, "size_bytes": pages * size, "free_size_bytes": free * size, "size_label": byteSize(int64(pages) * int64(size)), "free_size_label": byteSize(int64(free) * int64(size))}
}

var logDays = map[string]int{"request_logs": 30, "security_anomalies": 30, "rate_limit_usage": 2, "maintenance_action_logs": 90}

func (p *page) storage() row {
	directories := row{"backups": directoryUsage(p.app.backupDir()), "logos": directoryUsage(p.app.mediaDir()), "subscription_media": directoryUsage(filepath.Join(p.app.root, privateMedia))}
	result := row{"generated_at": p.now.Format(time.DateTime), "directories": directories}
	p.read(func(u *unit) {
		result["database"] = u.sqliteUsage()
		logs := row{}
		for table, days := range logDays {
			rec := u.one("SELECT count(*) AS rows, min(created_at) AS oldest_at, max(created_at) AS latest_at FROM " + ident(table))
			rec["last_24h_rows"] = u.val("SELECT count(*) FROM " + ident(table) + " WHERE created_at>=datetime('now','-24 hours')")
			rec["daily_average_rows"] = integer(rec["rows"]) / days
			rec["retention_days"] = days
			rec["risk"] = "ok"
			if integer(rec["last_24h_rows"]) > 100000 {
				rec["risk"] = "watch"
			}
			logs[table] = rec
		}
		result["logs"] = logs
	})
	return result
}
func (p *page) overview(storage row) row {
	data := obj(storage["database"])
	var metrics row
	p.read(func(u *unit) {
		metrics = u.one(`SELECT (SELECT count(*) FROM user WHERE account_status='active') AS users,
  (SELECT count(*) FROM subscriptions WHERE lifecycle_status='active') AS entries,
  (SELECT count(*) FROM subscription_payment_records) AS payments,
  (SELECT count(*) FROM request_logs WHERE created_at>=datetime('now','-1 day') AND duration_ms>=1500) AS slow,
  (SELECT count(*) FROM job_runs WHERE started_at>=unixepoch()-86400 AND outcome NOT IN ('ok','running')) AS failures`)
	})
	cards := []row{}
	status := "ok"
	card := func(key, icon string, value any, detail string, warn bool) {
		tone := "ok"
		if warn {
			tone = "watch"
			status = tone
		}
		cards = append(cards, row{"tone": tone, "icon": "fa-solid fa-" + icon, "label": p.t(key), "value": str(value), "detail": detail})
	}
	card("user_management", "user", metrics["users"], p.t("active"), false)
	card("subscriptions", "calendar", metrics["entries"], p.t("subscriptions"), false)
	card("payment_history", "wallet", metrics["payments"], "", false)
	card("database_file_size", "database", data["size_label"], "SQLite · WAL", false)
	card("slow_request", "clock", metrics["slow"], "24 h · 1,500 ms", integer(metrics["slow"]) > 0)
	card("maintenance_tasks", "list", metrics["failures"], "24 h · "+p.t("failed", "Failed"), integer(metrics["failures"]) > 0)
	b := p.app.backups(p.now.Location())
	last := "-"
	if len(b) > 0 {
		last = str(b[0]["created_at_label"])
	}
	card("recent_backups", "box-archive", len(b), last, len(b) == 0)
	card("version", "code", release, "Go", false)
	return row{"status": status, "status_label": p.t("maintenance_recommendation_status_"+status, status), "cards": cards}
}
func (p *page) recommendations(storage row) row {
	db := obj(storage["database"])
	list := []row{}
	add := func(key, summary, action string, warn bool) {
		level := "ok"
		if warn {
			level = "watch"
		}
		list = append(list, row{"title": p.t(key), "summary": summary, "severity": level, "action": action, "action_label": p.t(action, ""), "details": []string{}})
	}
	backups := p.app.backups(p.now.Location())
	add("recent_backups", p.t("backup_auto_schedule_info"), "", len(backups) == 0)
	free, pages := integer(db["freelist_count"]), integer(db["page_count"])
	add("sqlite_free_size", str(db["free_size_label"])+" / "+str(db["size_label"]), "run_sqlite_maintenance", free > 1000 && free*5 > pages)
	add("subscription_media_storage_size", str(obj(obj(storage["directories"])["subscription_media"])["size_label"]), "scan_subscription_images", false)
	return row{"recommendations": list, "generated_at": p.now.Format(time.DateTime), "slow_request_threshold_ms": 1500}
}
func (p *page) actionHistory() ([]row, row) {
	var items []row
	var info row
	p.read(func(u *unit) {
		items = u.rows("SELECT * FROM maintenance_action_logs ORDER BY id DESC LIMIT 20")
		info = u.one(`SELECT count(*) AS recent_rows,coalesce(sum(success=1),0) AS recent_success_rows,coalesce(sum(success=0),0) AS recent_failed_rows,coalesce(sum(duration_ms>=1500),0) AS recent_slow_rows FROM maintenance_action_logs WHERE created_at>=datetime('now','-1 day')`)
		info["total_rows"] = u.val("SELECT count(*) FROM maintenance_action_logs")
		slow := u.one("SELECT action,created_at,duration_ms FROM maintenance_action_logs WHERE created_at>=datetime('now','-1 day') ORDER BY duration_ms DESC LIMIT 1")
		info["slowest_action"] = slow["action"]
		info["slowest_at"] = slow["created_at"]
		info["slowest_duration_label"] = str(integer(slow["duration_ms"])) + " ms"
	})
	for _, r := range items {
		r["created_at_display"] = localStamp(r["created_at"], p.now.Location())
		r["success"] = truth(r["success"])
	}
	return items, merge(info, row{"generated_at": p.now.Format(time.DateTime), "window_hours": 24, "slow_threshold_ms": 1500})
}
func (p *page) indexes() row {
	ref, e := sql.Open("sqlite", ":memory:")
	fail(e)
	defer ref.Close()
	ref.SetMaxOpenConns(1)
	_, e = ref.ExecContext(p.ctx, baselineSQL+nativeSQL)
	fail(e)
	query := `SELECT m.tbl_name AS tbl,m.name AS idx,i.name AS col FROM sqlite_master m JOIN pragma_index_info(m.name) i
 WHERE m.type='index' AND m.sql IS NOT NULL ORDER BY m.name,i.seqno`
	read := func(db *sql.DB) map[string]string {
		rr, e := rowsOf(p.ctx, db, query)
		fail(e)
		set := map[string]string{}
		for _, r := range rr {
			k := str(r["tbl"]) + ":" + str(r["idx"])
			set[k] = strings.TrimPrefix(set[k]+","+str(r["col"]), ",")
		}
		return set
	}
	refSet, current := read(ref), read(p.app.db.read)
	missing, bad := []row{}, []row{}
	for k, columns := range refSet {
		table, index, _ := strings.Cut(k, ":")
		detail := row{"index": index, "table": table, "expected_columns": strings.Split(columns, ","), "actual_columns": strings.Split(current[k], ",")}
		if found, ok := current[k]; !ok {
			missing = append(missing, detail)
		} else if found != columns {
			bad = append(bad, detail)
		}
	}
	return row{"success": len(bad)+len(missing) == 0, "checked_at": p.now.Format(time.DateTime), "total_indexes": len(refSet), "existing_indexes": len(refSet) - len(missing),
		"missing_indexes": len(missing), "invalid_indexes": len(bad), "invalid_samples": bad, "missing_samples": missing}
}
func (p *page) runMaintenance(action string) row {
	start := time.Now()
	switch action {
	case "get_storage_usage":
		return row{"storage": p.storage()}
	case "get_system_overview":
		return row{"system_overview": p.overview(p.storage())}
	case "get_maintenance_recommendations":
		return row{"recommendations": p.recommendations(p.storage())}
	case "get_maintenance_action_logs":
		return row{}
	case "scan_subscription_images":
		return p.mediaMaintenance(action)
	case "cleanup_subscription_image_orphans", "reuse_oversized_subscription_image_variants":
		var res row
		p.app.db.exclusively(func() {
			p.authorizeBackup()
			res = p.mediaMaintenance(action)
			res["audit"] = p.mediaMaintenance("scan_subscription_images")["audit"]
		})
		return res
	case "check_sqlite_indexes":
		return row{"index_health": p.indexes()}
	case "run_sqlite_maintenance":
		res := row{}
		p.app.db.exclusively(func() {
			p.read(func(u *unit) { res["before"] = u.sqliteUsage() })
			d := p.app.db.write
			fail(integrity(p.ctx, d))
			for _, sql := range []string{"PRAGMA wal_checkpoint(TRUNCATE)", "VACUUM", "PRAGMA optimize", "PRAGMA wal_checkpoint(TRUNCATE)"} {
				_, e := d.ExecContext(p.ctx, sql)
				fail(e)
			}
			fail(integrity(p.ctx, d))
			p.read(func(u *unit) { res["after"] = u.sqliteUsage() })
		})
		res["duration_ms"] = time.Since(start).Milliseconds()
		res["success"] = true
		return row{"result": res}
	default:
		fail(invalid("Invalid maintenance action."))
	}
	return nil
}
func (p *page) maintain() {
	action := trimmed(p.rowIn["action"])
	start := time.Now()
	var data row
	e := capture(func() { data = p.runMaintenance(action) })
	if !anomalyLabel.MatchString(action) {
		action = "unknown"
	}
	message := p.t("success")
	if e != nil {
		message = p.t("error")
	}
	p.write(func(u *unit) {
		u.insert("maintenance_action_logs", row{"action": action, "success": integer(e == nil), "duration_ms": time.Since(start).Milliseconds(), "admin_user_id": p.uid, "summary": message, "created_at": time.Now().UTC().Format(time.DateTime)})
	})
	fail(e)
	data["maintenance_action_logs"], data["maintenance_action_summary"] = p.actionHistory()
	data["message"] = message
	p.success(data)
}
