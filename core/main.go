// Wallos serves the UI, scoped automation API and scheduled jobs in one process.
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"github.com/coreos/go-oidc/v3/oidc"
	"log"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"strings"
	"syscall"
	"time"
	_ "time/tzdata"
)

const release = "6.2.1-remastered.1"

type application struct {
	issuer         *oidc.Provider
	oidcManaged    row
	backup         backupState
	searchCache    imageQueryCache
	managed        row
	files          map[string]assetFile
	db             *database
	root           string
	publicURL      string
	trustedProxies []string
}

func env(name, def string) string {
	if v := strings.TrimSpace(os.Getenv(name)); v != "" {
		return v
	}
	return def
}
func enabled(name string, def bool) bool {
	switch strings.ToLower(env(name, "")) {
	case "1", "true", "on", "yes":
		return true
	case "0", "false", "off", "no":
		return false
	}
	return def
}

func run() error {
	root := flag.String("root", env("WALLOS_ROOT", "/var/www/html"), "application root")
	dbPath := flag.String("db", env("WALLOS_DB_PATH", ""), "SQLite path (default <root>/db/wallos.db)")
	bind := flag.String("listen", env("WALLOS_LISTEN", ":8282"), "HTTP address")
	requireDB := flag.Bool("existing", enabled("WALLOS_REQUIRE_EXISTING_DB", false), "fail if the database is missing")
	cron := flag.Bool("cron", enabled("WALLOS_CRON_ENABLED", true), "run scheduled jobs")
	flag.Parse()
	command := flag.Arg(0)
	switch command {
	case "version":
		fmt.Println(release)
		return nil
	case "health":
		c := http.Client{Timeout: 4 * time.Second}
		addr := *bind
		if strings.HasPrefix(addr, ":") {
			addr = "127.0.0.1" + addr
		}
		res, e := c.Get("http://" + addr + "/health.php")
		if e != nil {
			return e
		}
		defer res.Body.Close()
		if res.StatusCode != 200 {
			return errors.New("unhealthy")
		}
		return nil
	case "preflight", "migrate", "verify", "job", "serve", "agent-key", "":
	default:
		return errors.New("commands: serve, preflight [--keep], migrate, verify, job <name>, agent-key, version, health")
	}
	syscall.Umask(0077)
	if *dbPath == "" {
		*dbPath = filepath.Join(*root, "db", "wallos.db")
	}
	ctx, cancel := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT, syscall.SIGQUIT)
	defer cancel()
	if command == "preflight" {
		if flag.NArg() > 2 || flag.NArg() == 2 && flag.Arg(1) != "--keep" {
			return errors.New("usage: preflight [--keep]")
		}
		return preflight(ctx, *dbPath, filepath.Join(*root, "backups"), flag.Arg(1) == "--keep", os.Stdout)
	}
	if (command == "migrate" || command == "verify") && flag.NArg() != 1 {
		return errors.New("pass global flags before the database command")
	}
	if command == "verify" {
		p, e := filepath.Abs(*dbPath)
		if e != nil {
			return e
		}
		conn, e := sqlitePool(p, "ro", false)
		if e != nil {
			return e
		}
		defer conn.Close()
		if e = integrity(ctx, conn); e != nil {
			return e
		}
		n, e := migrationVersion(ctx, conn)
		if e != nil {
			return e
		}
		if e = verifyStructure(ctx, conn, false); e != nil {
			return e
		}
		var count int
		if e = conn.QueryRow("SELECT count(*) FROM sqlite_master WHERE name='native_migrations'").Scan(&count); e != nil {
			return e
		}
		if count > 0 {
			if e = verifyStructure(ctx, conn, true); e != nil {
				return e
			}
		}
		fmt.Printf("Verified schema %d, native %t, integrity and foreign keys OK\n", n, count > 0)
		return nil
	}
	db, e := openDatabase(ctx, *dbPath, *requireDB || command == "migrate" || command == "job" || command == "agent-key")
	if e != nil {
		return e
	}
	defer db.close()
	app := &application{db: db, root: *root, publicURL: strings.TrimSuffix(env("WALLOS_BASE_URL", ""), "/"), trustedProxies: strings.Split(env("WALLOS_TRUSTED_PROXIES", ""), ",")}
	if e = app.recoverRestore(ctx); e != nil {
		return fmt.Errorf("restore recovery failed: %w", e)
	}
	if command == "migrate" {
		fmt.Println("Schema 87, native 1, integrity and foreign keys OK")
		return nil
	}
	if command == "agent-key" {
		if enabled("DEMO_MODE", false) {
			return errors.New("agent-key is unavailable in demo mode")
		}
		return db.agentKeyCLI(ctx, flag.Args()[1:], os.Stdout)
	}
	// A bare executable or empty volume may start without either directory.
	// Do this before accepting traffic or dispatching a scheduled backup.
	if e = app.prepareStorage(); e != nil {
		return e
	}
	if e = app.loadInstance(); e != nil {
		return e
	}
	if e = app.loadProvider(ctx); e != nil {
		return e
	}
	if command == "job" {
		return app.runJob(ctx, flag.Arg(1))
	}
	if e = app.prepare(); e != nil {
		return e
	}
	srv := &http.Server{Addr: *bind, Handler: app, ReadHeaderTimeout: 8 * time.Second, ReadTimeout: 120 * time.Second, WriteTimeout: 240 * time.Second, IdleTimeout: 60 * time.Second, MaxHeaderBytes: 32 << 10}
	done := make(chan error, 1)
	go func() { done <- srv.ListenAndServe() }()
	if *cron {
		schedulerDone := make(chan struct{})
		go func() { defer close(schedulerDone); app.schedule(ctx) }()
		defer func() { cancel(); <-schedulerDone }()
	}
	log.Printf("Wallos %s running on %s (scheduled jobs %t)", release, *bind, *cron)
	select {
	case <-ctx.Done():
		c, stop := context.WithTimeout(context.Background(), 25*time.Second)
		defer stop()
		return srv.Shutdown(c)
	case e = <-done:
		return e
	}
}
func main() {
	if e := run(); e != nil {
		log.Fatal(e)
	}
}
func (a *application) prepareStorage() error {
	for _, dir := range []string{a.mediaDir(), a.backupDir()} {
		if e := os.MkdirAll(dir, 0700); e != nil {
			return e
		}
		info, e := os.Lstat(dir)
		if e != nil {
			return e
		}
		if !info.IsDir() {
			return fmt.Errorf("expected directory at %s", dir)
		}
	}
	return nil
}
func (a *application) prepare() error {
	if e := parseViews(); e != nil {
		return e
	}
	return a.prepareAssets()
}
