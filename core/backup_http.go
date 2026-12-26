package main

import (
	"context"
	"encoding/json"
	"io"
	"net/http"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"time"
)

func (a *application) backupConfig(ctx context.Context) (*time.Location, int, bool) {
	cfg, e := first(ctx, a.db.read, "SELECT backup_timezone,backup_retention_days,update_notification FROM admin LIMIT 1")
	fail(e)
	days := integer(cfg["backup_retention_days"])
	if days < 1 || days > 365 {
		days = 14
	}
	return zone(filled(cfg["backup_timezone"], env("TZ", "Asia/Shanghai"))), days, truth(cfg["update_notification"])
}
func (a *application) maintenanceJobs(ctx context.Context, now time.Time) {
	loc, _, notifications := a.backupConfig(ctx)
	local := now.In(loc)
	if local.Hour() == 3 && local.Minute() >= 40 {
		a.scheduled(ctx, "backup", iso(local), func() { a.maintenanceJob(ctx, "backup") })
	}
	if notifications && now.Hour()%6 == 0 {
		a.scheduled(ctx, "updates", now.Format("2006-01-02T15"), func() { a.maintenanceJob(ctx, "updates") })
	}
}

var releaseID = regexp.MustCompile(`^v\d+\.\d+\.\d+(?:-remastered\.\d+)?$`)

func (a *application) maintenanceJob(ctx context.Context, name string) {
	switch name {
	case "backup":
		loc, days, _ := a.backupConfig(ctx)
		a.createBackup(ctx, true, loc, nil, nil)
		if a.backup.operation.TryLock() {
			defer a.backup.operation.Unlock()
			a.expireBackups(days, true)
		}
	case "updates":
		b, e := destinations{}.fetch(ctx, "https://api.github.com/repos/KanameMadoka520/Wallos-Remastered/releases/latest", 1<<20)
		fail(e)
		var r struct {
			Tag string `json:"tag_name"`
		}
		fail(json.Unmarshal(b, &r))
		if !releaseID.MatchString(r.Tag) {
			fail(invalid("Invalid release tag."))
		}
		fail(a.db.with(ctx, 1, true, func(u *unit) { u.exec("UPDATE admin SET latest_version=?", r.Tag) }))
	default:
		fail(invalid("Unknown maintenance task."))
	}
}

func (p *page) authorizeBackup() {
	p.requireAdmin()
	p.privateGuard()
	p.read(func(u *unit) {
		if truth(u.val("SELECT screenshot_privacy_mode FROM settings WHERE user_id=1 ORDER BY rowid LIMIT 1")) {
			fail(fault(403, "screenshot_privacy_mode_blocked", p.t("screenshot_privacy_mode_blocked")))
		}
	})
}
func (p *page) backupEndpoint(action string) {
	p.authorizeBackup()
	a := p.app
	in := p.rowIn
	loc, days, _ := a.backupConfig(p.ctx)
	name := str(in["name"])
	opID := str(in["operationId"])
	if len(opID) > 96 {
		fail(invalid("Invalid operation identifier."))
	}
	switch action {
	case "savebackupsettings":
		days = strictInt(in["backup_retention_days"], 1, 365)
		name := trimmed(in["backup_timezone"])
		if _, e := time.LoadLocation(name); e != nil || name == "" || name == "Local" {
			fail(invalid("Invalid timezone."))
		}
		p.write(func(u *unit) { u.exec("UPDATE admin SET backup_retention_days=?,backup_timezone=?", days, name) })
		p.success(row{"message": p.t("backup_settings_saved")})
	case "cleanupbackups":
		if !a.backup.operation.TryLock() {
			fail(fault(409, "busy", "A backup operation is running."))
		}
		defer a.backup.operation.Unlock()
		count := a.expireBackups(days, false)
		key := "backup_cleanup_no_old_backups"
		if count > 0 {
			key = "backup_cleanup_success"
		}
		p.success(row{"deletedCount": count, "message": p.msg(key, days, count)})
	case "backupstatus":
		status, ok := a.backup.progress.Load(opID)
		if !ok {
			status = row{"state": "running", "progress": 0, "message": p.t("backup")}
		}
		p.success(row{"status": status})
	case "backup", "createbackup":
		if opID == "" {
			opID = randomHex(12)
		}
		progress := func(n int) {
			state, key := "running", "backup"
			if n >= 100 {
				state, key = "completed", "backup_created_successfully"
			}
			if n < 0 {
				state, key = "failed", "backup_failed"
				n = 100
			}
			a.backup.progress.Store(opID, row{"state": state, "message": p.t(key), "progress": n})
		}
		defer time.AfterFunc(5*time.Minute, func() { a.backup.progress.Delete(opID) })
		var backup row
		if e := capture(func() { backup = a.createBackup(p.ctx, false, loc, p.authorizeBackup, progress) }); e != nil {
			progress(-1)
			fail(e)
		}
		if action == "createbackup" {
			p.success(row{"backup": backup, "operationId": opID, "downloadUrl": backup["download_url"], "message": p.t("backup_created_successfully")})
			return
		}
		name = str(backup["name"])
		fallthrough
	case "downloadbackup":
		f, e := os.Open(a.backupPath(name))
		fail(e)
		defer f.Close()
		info, e := f.Stat()
		fail(e)
		p.w.Header().Set("Content-Type", "application/zip")
		p.w.Header().Set("Content-Disposition", `attachment; filename="`+name+`"`)
		http.ServeContent(p.w, p.r, name, info.ModTime(), f)
	case "verifybackup":
		var n int
		var full bool
		err := capture(func() { n, full = checkBackup(p.ctx, a.backupPath(name), "", "") })
		tone, level, message := "success", "full", p.msg("backup_verification_full_success", n)
		if !full {
			tone, level, message = "warning", "basic", p.t("backup_verification_basic_success")
		}
		if err != nil {
			tone, level, message = "error", "failed", p.t("backup_verification_failed")
		}
		p.json(row{"success": err == nil, "message": message, "verification": row{"level": level, "filesChecked": n, "expectedFiles": n, "statusLabel": p.t("backup_verification_status_" + level), "statusTone": tone}})
	case "restorebackup", "restore":
		path := ""
		if action == "restore" {
			files := p.fileList("file")
			if len(files) != 1 || !strings.HasSuffix(strings.ToLower(files[0].Filename), ".zip") {
				fail(invalid("Expected one ZIP file."))
			}
			f, e := files[0].Open()
			fail(e)
			defer f.Close()
			dir := tempWork(a.backupDir())
			defer os.RemoveAll(dir)
			path = filepath.Join(dir, "input.zip")
			out, e := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_EXCL, 0600)
			fail(e)
			_, e = io.Copy(out, f)
			closeErr := out.Close()
			fail(e)
			fail(closeErr)
		} else {
			path = a.backupPath(name)
		}
		if e := capture(func() { a.restoreBackup(p.ctx, path, p.authorizeBackup) }); e != nil {
			if a.db.unavailable.Load() {
				fail(fault(503, "recovery_required", "Restore paused for recovery."))
			}
			fail(invalid(p.t("backup_restore_verification_failed")))
		}
		p.setCookie("PHPSESSID", "", -1, true)
		p.setCookie("wallos_login", "", -1, true)
		p.success(row{"message": p.t("backup_restored_successfully")})
	default:
		http.NotFound(p.w, p.r)
	}
}

// First-install recovery is deliberately limited to a directly connected
// private peer. Check emptiness again under the exclusive database lease.
func (p *page) bootstrapRestore() {
	p.requirePost()
	p.checkOrigin()
	authorize := func() {
		if !p.localLogin() || p.uid != 0 {
			fail(fault(403, "forbidden", "Local installation only."))
		}
		p.read(func(u *unit) {
			if u.val("SELECT 1 FROM user LIMIT 1") != nil || integer(u.val("SELECT high_water_mark FROM account_counters")) != 0 {
				fail(fault(403, "forbidden", "Installation is not empty."))
			}
		})
	}
	authorize()
	p.parse(1 << 30)
	if token := p.cookie("wallos_setup"); len(token) != 48 || !same(token, str(p.rowIn["setup_token"])) {
		fail(fault(403, "forbidden", "Invalid setup confirmation."))
	}
	files := p.fileList("file")
	if len(files) != 1 {
		fail(invalid("Expected a single backup."))
	}
	dir := tempWork(p.app.backupDir())
	defer os.RemoveAll(dir)
	path := filepath.Join(dir, "input.zip")
	f, e := files[0].Open()
	fail(e)
	defer f.Close()
	dst, e := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_EXCL, 0600)
	fail(e)
	_, e = io.Copy(dst, f)
	closeErr := dst.Close()
	fail(e)
	fail(closeErr)
	p.app.restoreBackup(p.ctx, path, authorize)
	p.setCookie("wallos_setup", "", -1, true)
	p.success(row{"message": p.t("success")})
}
