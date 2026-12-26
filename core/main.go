// wallos-core serves the authenticated PHP gateway over a private Unix socket.
// It has no public TCP listener, write routes or background jobs.
package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"path/filepath"
	"runtime/debug"
	"syscall"
	"time"

	_ "modernc.org/sqlite"
)

type server struct {
	path  string
	slots chan struct{}
}

type request struct {
	PeriodEnd string  `json:"period_end"`
	Account   int64   `json:"account"`
	Version   string  `json:"version"`
	Today     string  `json:"today"`
	Filter    filters `json:"filter"`
	Month     string  `json:"month"`
	Years     int     `json:"years"`
}

var errInvalid = errors.New("invalid request")
var errSession = errors.New("session invalid")

// A restore can atomically exchange the database file. By scoping connections
// to one request we never read from a previous inode after the restore lock is
// released. The gateway holds the shared Wallos runtime lock during each call.
func (s server) open(ctx context.Context) (*sql.DB, error) {
	uri := url.URL{Scheme: "file", Path: s.path, RawQuery: "mode=ro&_pragma=query_only(1)&_pragma=busy_timeout(500)&_pragma=trusted_schema(0)"}
	db, err := sql.Open("sqlite", uri.String())
	if err != nil {
		return nil, err
	}
	db.SetMaxOpenConns(1)
	if err = db.PingContext(ctx); err != nil {
		db.Close()
		return nil, err
	}
	return db, nil
}

func (s server) read(ctx context.Context, route string, q request) (any, error) {
	if q.Account <= 0 || len(q.Version) != 32 || !validDate(q.Today) || !q.Filter.valid() {
		return nil, errInvalid
	}
	db, err := s.open(ctx)
	if err != nil {
		return nil, err
	}
	defer db.Close()
	tx, err := db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()
	var mainID int64
	err = tx.QueryRowContext(ctx, `SELECT main_currency FROM user
 WHERE id=? AND session_version=? AND coalesce(account_status,'active')='active'`, q.Account, q.Version).Scan(&mainID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, errSession
	}
	if err != nil {
		return nil, err
	}
	snap := snapshot{ctx, tx, q, mainID}
	switch route {
	case "/v1/analytics":
		return snap.analytics()
	case "/v1/list":
		return snap.list()
	case "/v1/calendar":
		return snap.calendar()
	default:
		return nil, errInvalid
	}
}

func (s server) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Cache-Control", "no-store")
	w.Header().Set("Content-Type", "application/json")
	if r.Method == http.MethodGet && r.URL.Path == "/health" {
		w.Write([]byte(`{"ok":true,"schema":87}`))
		return
	}
	if r.Method != http.MethodPost || r.Header.Get("Content-Type") != "application/json" {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	select {
	case s.slots <- struct{}{}:
		defer func() { <-s.slots }()
	default:
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	var q request
	dec := json.NewDecoder(http.MaxBytesReader(w, r.Body, 32<<10))
	dec.DisallowUnknownFields()
	if dec.Decode(&q) != nil || dec.Decode(new(any)) != io.EOF {
		w.WriteHeader(http.StatusBadRequest)
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
	defer cancel()
	result, err := s.read(ctx, r.URL.Path, q)
	switch {
	case errors.Is(err, errSession):
		w.WriteHeader(http.StatusForbidden)
		return
	case errors.Is(err, errInvalid):
		w.WriteHeader(http.StatusBadRequest)
		return
	case err != nil:
		// Never log a query, subscription data, account or credential.
		log.Printf("read failed (%T)", err)
		w.WriteHeader(http.StatusServiceUnavailable)
		return
	}
	enc := json.NewEncoder(w)
	enc.SetEscapeHTML(false)
	if err = enc.Encode(result); err != nil {
		log.Print("response interrupted")
	}
}

func run() error {
	path := flag.String("db", "/var/www/html/db/wallos.db", "existing Wallos database")
	sock := flag.String("socket", "/run/wallos/core/service.sock", "private Unix socket")
	flag.Parse()
	if os.Geteuid() == 0 || !filepath.IsAbs(*path) || !filepath.IsAbs(*sock) {
		return fmt.Errorf("run as the application user with absolute paths")
	}
	debug.SetMemoryLimit(192 << 20)
	svc := server{*path, make(chan struct{}, 8)}
	db, err := svc.open(context.Background())
	if err != nil {
		return err
	}
	var ok int
	err = db.QueryRow("SELECT 1 FROM pragma_table_info('user') WHERE name='session_version'").Scan(&ok)
	db.Close()
	if err != nil {
		return fmt.Errorf("database migration required")
	}
	if info, err := os.Lstat(*sock); err == nil {
		if info.Mode()&os.ModeSocket == 0 {
			return fmt.Errorf("socket path in use")
		}
		if err = os.Remove(*sock); err != nil {
			return err
		}
	}
	syscall.Umask(0077)
	l, err := net.Listen("unix", *sock)
	if err != nil {
		return err
	}
	defer l.Close()
	if err = os.Chmod(*sock, 0600); err != nil {
		return err
	}
	h := &http.Server{Handler: svc, ReadTimeout: 3 * time.Second, WriteTimeout: 4 * time.Second, IdleTimeout: 5 * time.Second, MaxHeaderBytes: 4096}
	ctx, stop := signal.NotifyContext(context.Background(), syscall.SIGTERM, syscall.SIGINT, syscall.SIGQUIT)
	defer stop()
	done := make(chan error, 1)
	go func() { done <- h.Serve(l) }()
	select {
	case <-ctx.Done():
		shutdown, cancel := context.WithTimeout(context.Background(), 3*time.Second)
		defer cancel()
		return h.Shutdown(shutdown)
	case err := <-done:
		return err
	}
}
func main() {
	if err := run(); err != nil {
		log.Fatal(err)
	}
}
