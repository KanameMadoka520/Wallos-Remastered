package main

import (
	"context"
	"database/sql"
	_ "embed"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"

	_ "modernc.org/sqlite"
)

//go:embed schema/baseline.sql
var baselineSQL string

//go:embed schema/from86.sql
var bridgeSQL string

//go:embed schema/native.sql
var nativeSQL string

// SQLite serializes commits. Keep one immediate writer to avoid upgrading a
// stale snapshot, and a bounded pool of query-only readers in WAL mode.
type database struct {
	path        string
	file        os.FileInfo
	read, write *sql.DB
	gate        sync.RWMutex
	unavailable atomic.Bool
}

type querier interface {
	QueryContext(context.Context, string, ...any) (*sql.Rows, error)
	QueryRowContext(context.Context, string, ...any) *sql.Row
}
type executor interface {
	querier
	ExecContext(context.Context, string, ...any) (sql.Result, error)
}

func sqlitePool(path, mode string, writer bool) (*sql.DB, error) {
	q := url.Values{"mode": {mode}, "_pragma": {"busy_timeout(5000)", "foreign_keys(1)", "trusted_schema(0)", "synchronous(NORMAL)", "temp_store(2)"}}
	if writer {
		q.Set("_txlock", "immediate")
	} else {
		q.Add("_pragma", "query_only(1)")
	}
	u := url.URL{Scheme: "file", Path: path, RawQuery: q.Encode()}
	db, e := sql.Open("sqlite", u.String())
	if e != nil {
		return nil, e
	}
	if writer {
		db.SetMaxOpenConns(1)
	} else {
		db.SetMaxOpenConns(8)
		db.SetMaxIdleConns(4)
	}
	return db, nil
}

func (d *database) close() error {
	return errors.Join(d.read.Close(), d.write.Close())
}
func transaction(ctx context.Context, db *sql.DB, fn func(*sql.Tx) error) error {
	tx, e := db.BeginTx(ctx, nil)
	if e != nil {
		return e
	}
	defer tx.Rollback()
	if e = fn(tx); e != nil {
		return e
	}
	return tx.Commit()
}
func (d *database) update(ctx context.Context, fn func(*sql.Tx) error) error {
	return transaction(ctx, d.write, fn)
}

func integrity(ctx context.Context, q querier) error {
	var check string
	if err := q.QueryRowContext(ctx, "PRAGMA integrity_check").Scan(&check); err != nil {
		return err
	}
	if check != "ok" {
		return errors.New("database integrity check failed")
	}
	var n int
	if err := q.QueryRowContext(ctx, "SELECT count(*) FROM pragma_foreign_key_check").Scan(&n); err != nil {
		return err
	}
	if n != 0 {
		return fmt.Errorf("database has %d foreign key violations", n)
	}
	return nil
}

func migrationVersion(ctx context.Context, q querier) (int, error) {
	var n int
	if e := q.QueryRowContext(ctx, `SELECT count(DISTINCT migration) FROM migrations
 WHERE migration GLOB 'migrations/[0-9][0-9][0-9][0-9][0-9][0-9].php'`).Scan(&n); e != nil {
		return 0, e
	}
	if n != 86 && n != 87 {
		return 0, fmt.Errorf("unknown remastered schema (%d markers)", n)
	}
	var missing int
	err := q.QueryRowContext(ctx, `WITH RECURSIVE seq(n) AS (SELECT 1 UNION ALL SELECT n+1 FROM seq WHERE n<?)
 SELECT count(*) FROM seq WHERE NOT EXISTS(SELECT 1 FROM migrations WHERE migration=printf('migrations/%06d.php',n))`, n).Scan(&missing)
	if err != nil {
		return 0, err
	}
	if missing != 0 {
		return 0, errors.New("incomplete legacy migrations")
	}
	return n, nil
}

func verifyStructure(ctx context.Context, q querier, native bool) error {
	required := map[string]string{
		"user":                         "id,username,email,password,main_currency,account_status,api_key,budget_period_anchor_date",
		"settings":                     "user_id,user_timezone,subscription_value_visibility,subscription_display_columns,screenshot_privacy_mode",
		"admin":                        "id,registrations_open,allow_standard_users_local_webhooks,backup_retention_days",
		"subscriptions":                "id,user_id,name,next_payment,cycle,frequency,auto_renew,detail_image_urls,lifecycle_status,manual_cycle_used_value_main",
		"subscription_categories":      "subscription_id,category_id,position",
		"subscription_payers":          "subscription_id,payer_id,position",
		"subscription_pages":           "id,user_id,name,sort_order",
		"subscription_price_rules":     "id,user_id,subscription_id,rule_type",
		"subscription_uploaded_images": "id,user_id,subscription_id,path",
		"subscription_payment_records": "id,user_id,subscription_id,due_date,paid_at,amount_main_snapshot",
		"subscription_bulk_requests":   "user_id,request_id,request_hash,result_json",
		"agent_rate_limits":            "bucket,window_start,count",
		"notification_settings":        "user_id,days,period_summary_at_period_start",
		"push_notifications":           "user_id,enabled,show_details",
		"cycles":                       "id,days,name",
		"agent_keys":                   "id,user_id,token_hash,scopes,rate_limit,revoked_at,expires_at", "agent_requests": "request_id,request_hash,result_json",
		"agent_audit": "user_id,key_id,tool,status", "login_tokens": "user_id,token,timestamp",
		"currencies": "id,user_id,code,rate", "categories": "id,user_id,name", "household": "id,user_id,name",
		"payment_methods": "id,user_id,name", "push_delivery_claims": "device_id,event_key,attempts",
		"push_subscriptions": "device_hash,user_id", "push_vapid": "public_key,private_key",
		"ai_settings": "id,user_id,api_key,model,run_schedule", "request_logs": "user_id,path,status_code",
	}
	if native {
		required["user"] += ",session_version"
		required["ai_settings"] += ",profile_name,is_active"
		required["subscription_pages"] += ",color"
		required["calendar_tokens"] = "user_id,digest,created_at"
		required["subscription_paid_actions"] = "payment_id,user_id,subscription_id,previous_state,after_hash"
		required["user"] += ",budget_period_second_day,use_custom_period"
		required["subscriptions"] += ",anchor_date"
		required["web_sessions"] = "digest,user_id,session_version,csrf,expires_at"
		required["auth_challenges"] = "digest,purpose,payload,expires_at"
		required["job_runs"] = "job,scheduled_for,outcome"
		required["instance_notifications"] = "telegram_bot_token,ntfy_server,gotify_server,pushover_token"
		required["federated_accounts"] = "source,user_id"
		required["app_access"] = "user_id,digest,session_version,expires_at"
		required["account_counters"] = "high_water_mark"
		required["app_calendars"] = "user_id,owner,digest,salt"
		required["app_paid_marks"] = "payment_id,after_hash"
		required["google_search"] = "user_id,api_key"
		required["exchange_usage"] = "user_id,used,total"
	}
	for table, cols := range required {
		result, e := q.QueryContext(ctx, "SELECT "+cols+" FROM "+table+" LIMIT 0")
		if e != nil {
			return fmt.Errorf("incompatible schema for %s: %w", table, e)
		}
		result.Close()
	}
	var n int
	if e := q.QueryRowContext(ctx, "SELECT count(*) FROM cycles WHERE id=5 AND days=0 AND name='One-time' COLLATE NOCASE").Scan(&n); e != nil || n != 1 {
		return errors.New("invalid one-time billing cycle")
	}
	for key, expected := range map[string]string{
		"idx_subscriptions_user_inactive_next_payment": "user_id,inactive,next_payment",
		"idx_subscriptions_user_notify_inactive":       "user_id,notify,inactive",
	} {
		var actual string
		if e := q.QueryRowContext(ctx, `SELECT group_concat(name,',' ORDER BY seqno) FROM pragma_index_info(?1)
           WHERE EXISTS(SELECT 1 FROM sqlite_schema WHERE name=?1 AND type='index' AND tbl_name='subscriptions')`, key).Scan(&actual); e != nil || actual != expected {
			return fmt.Errorf("invalid subscription index %s", key)
		}
	}
	if e := q.QueryRowContext(ctx, "SELECT count(*) FROM admin").Scan(&n); e != nil || n != 1 {
		return errors.New("expected one instance configuration")
	}
	if native {
		if e := q.QueryRowContext(ctx, "SELECT coalesce(max(revision),0) FROM native_migrations").Scan(&n); e != nil || n != 1 {
			return errors.New("unknown native schema")
		}
		if e := verifyTriggers(ctx, q, false); e != nil {
			return e
		}
	}
	return nil
}

func migrateDatabase(ctx context.Context, db *sql.DB, fresh bool) error {
	return transaction(ctx, db, func(tx *sql.Tx) error {
		if fresh {
			if _, err := tx.ExecContext(ctx, baselineSQL); err != nil {
				return fmt.Errorf("bootstrap: %w", err)
			}
		}
		n, e := migrationVersion(ctx, tx)
		if e != nil {
			return e
		}
		if e = verifyStructure(ctx, tx, false); e != nil {
			return e
		}
		if n == 86 {
			if _, e = tx.ExecContext(ctx, bridgeSQL); e != nil {
				return fmt.Errorf("legacy migration 87: %w", e)
			}
		}
		var exists int
		if e = tx.QueryRowContext(ctx, "SELECT count(*) FROM sqlite_master WHERE name='native_migrations' AND type='table'").Scan(&exists); e != nil {
			return e
		}
		if exists == 0 {
			if _, e = tx.ExecContext(ctx, nativeSQL); e != nil {
				return fmt.Errorf("native migration: %w", e)
			}
		}
		if e = verifyStructure(ctx, tx, true); e != nil {
			return e
		}
		return integrity(ctx, tx)
	})
}

func bootstrap(ctx context.Context, path string) error {
	f, e := os.CreateTemp(filepath.Dir(path), ".new-wallos-*")
	if e != nil {
		return e
	}
	tmp := f.Name()
	f.Close()
	defer os.Remove(tmp)
	db, e := sqlitePool(tmp, "rw", true)
	if e != nil {
		return e
	}
	defer db.Close()
	if e = migrateDatabase(ctx, db, true); e != nil {
		return e
	}
	if e = db.Close(); e != nil {
		return e
	}
	// A concurrent install can win the race. Never replace its database.
	return os.Link(tmp, path)
}

func openDatabase(ctx context.Context, path string, mustExist bool) (*database, error) {
	path, e := filepath.Abs(path)
	if e != nil {
		return nil, e
	}
	dir := filepath.Dir(path)
	if e = os.MkdirAll(dir, 0770); e != nil {
		return nil, e
	}
	if _, err := os.Lstat(filepath.Join(dir, ".wallos-restore-transaction")); !errors.Is(err, os.ErrNotExist) {
		return nil, errors.New("an unfinished restore requires recovery")
	}
	fi, e := os.Lstat(path)
	if errors.Is(e, os.ErrNotExist) && !mustExist {
		if e = bootstrap(ctx, path); e != nil {
			return nil, e
		}
		fi, e = os.Lstat(path)
	}
	if e != nil {
		return nil, fmt.Errorf("required database unavailable: %w", e)
	}
	if !fi.Mode().IsRegular() || fi.Size() == 0 {
		return nil, errors.New("refusing an empty or non-regular database")
	}
	db, e := sqlitePool(path, "rw", true)
	if e != nil {
		return nil, e
	}
	ok := false
	defer func() {
		if !ok {
			db.Close()
		}
	}()
	if e = integrity(ctx, db); e != nil {
		return nil, e
	}
	if e = migrateDatabase(ctx, db, false); e != nil {
		return nil, e
	}
	var mode string
	if e = db.QueryRowContext(ctx, "PRAGMA journal_mode=WAL").Scan(&mode); e != nil || mode != "wal" {
		return nil, errors.New("cannot establish WAL")
	}
	reader, e := sqlitePool(path, "ro", false)
	if e != nil {
		return nil, e
	}
	if e = reader.PingContext(ctx); e != nil {
		reader.Close()
		return nil, e
	}
	ok = true
	return &database{path: path, file: fi, write: db, read: reader}, nil
}

func rowsOf(ctx context.Context, db querier, query string, args ...any) ([]row, error) {
	values := []row{}
	err := scanRows(ctx, db, query, args, func(r row) { values = append(values, r) })
	return values, err
}
func first(ctx context.Context, db querier, query string, args ...any) (row, error) {
	rows, err := rowsOf(ctx, db, query, args...)
	if err != nil {
		return nil, err
	}
	if len(rows) == 0 {
		return nil, sql.ErrNoRows
	}
	return rows[0], nil
}
func placeholders(n int) string {
	return strings.TrimSuffix(strings.Repeat("?,", n), ",")
}
