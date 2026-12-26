package main

import (
	"context"
	"log"
	"net/http"
	"os"
	"time"
)

func (app *application) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("X-Content-Type-Options", "nosniff")
	w.Header().Set("X-Frame-Options", "SAMEORIGIN")
	w.Header().Set("Content-Security-Policy", "object-src 'none'; base-uri 'self'; frame-ancestors 'self'")
	w.Header().Set("Referrer-Policy", "same-origin")
	w.Header().Set("Cache-Control", "private, no-store")
	defer func() {
		if e := recover(); e != nil {
			log.Printf("request failed (%T)", e)
			respond(w, 500, row{"success": false, "error": "Internal error."})
		}
	}()
	app.db.gate.RLock()
	defer app.db.gate.RUnlock()
	if r.URL.Path == "/health" || r.URL.Path == "/health.php" {
		app.health(w, r)
		return
	}
	if app.db.unavailable.Load() {
		respond(w, 503, row{"ok": false})
		return
	}
	switch r.URL.Path {
	case "/api/agent/mcp.php", "/api/agent/mcp":
		app.agentHTTP(w, r, true)
	case "/api/agent/v1/index.php", "/api/agent/v1/", "/api/agent/v1":
		app.agentHTTP(w, r, false)
	default:
		app.web(w, r)
	}
}

// Retain the plain-text liveness contract used by existing reverse proxies.
// Startup and verify run the full SQLite checks. Frequent probes should not
// scan a multi-gigabyte ledger or compete with online writes.
func (a *application) health(w http.ResponseWriter, r *http.Request) {
	if r.Method != "GET" && r.Method != "HEAD" {
		w.Header().Set("Allow", "GET, HEAD")
		http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
	defer cancel()
	status, word := 503, "NOT_READY"
	fi, err := os.Lstat(a.db.path)
	if !a.db.unavailable.Load() && err == nil && fi.Size() > 0 && os.SameFile(a.db.file, fi) {
		var n int
		if e := a.db.read.QueryRowContext(ctx, `SELECT max(revision)=1
            AND EXISTS(SELECT 1 FROM cycles WHERE id=5 AND days=0 AND name='One-time' COLLATE NOCASE)
            AND EXISTS(SELECT 1 FROM migrations WHERE migration='migrations/000087.php')
            AND (SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN
            ('admin','settings','subscriptions','user','web_sessions','agent_keys'))=6
           FROM native_migrations`).Scan(&n); e == nil && n == 1 {
			status, word = 200, "OK"
		}
	}
	if r.URL.Path == "/health.php" {
		w.Header().Set("Content-Type", "text/plain; charset=utf-8")
		w.WriteHeader(status)
		if r.Method != "HEAD" {
			_, _ = w.Write([]byte(word))
		}
		return
	}
	respond(w, status, row{"ok": status == 200, "status": map[bool]string{true: "ok", false: "not_ready"}[status == 200], "version": release})
}
