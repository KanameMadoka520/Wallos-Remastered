package main

import (
	"context"
	"database/sql"
	"errors"
	"fmt"
	"io"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"time"
)

// Take a consistent SQLite snapshot, including committed WAL pages. Migrate
// only a second copy, so the rehearsal neither writes to the live database nor
// races changes made by other users when it compares old and new contents.
func preflight(ctx context.Context, source, backups string, keep bool, stdout io.Writer) error {
	source, err := filepath.Abs(source)
	if err != nil {
		return err
	}
	src, err := os.Lstat(source)
	if err != nil {
		return err
	}
	if !src.Mode().IsRegular() || src.Size() == 0 {
		return errors.New("expected an existing Wallos database")
	}
	for _, marker := range []string{source + ".native-restore.json", filepath.Join(filepath.Dir(source), ".wallos-restore-transaction")} {
		if _, e := os.Lstat(marker); !errors.Is(e, os.ErrNotExist) {
			return errors.New("finish restore recovery before running a rehearsal")
		}
	}
	dir, err := filepath.Abs(backups)
	if err != nil {
		return err
	}
	if err = os.MkdirAll(dir, 0700); err != nil {
		return err
	}
	work, err := os.MkdirTemp(dir, workPrefix+"preflight-")
	if err != nil {
		return err
	}
	defer os.RemoveAll(work)
	return capture(func() {
		original, trial := filepath.Join(work, "before.db"), filepath.Join(work, "trial.db")
		live, e := sqlitePool(source, "ro", false)
		fail(e)
		e = snapshotDB(ctx, live, original, false)
		fail(errors.Join(e, live.Close()))
		fail(os.Chmod(original, 0600))
		snapshot, e := sqlitePool(original, "ro", false)
		fail(e)
		defer snapshot.Close()
		fail(integrity(ctx, snapshot))
		start, e := migrationVersion(ctx, snapshot)
		fail(e)
		fail(verifyStructure(ctx, snapshot, false))
		fail(snapshotDB(ctx, snapshot, trial, false))
		fail(snapshot.Close())
		if keep {
			dest := filepath.Join(dir, "preflight-"+time.Now().UTC().Format("20060102T150405Z")+"-"+randomHex(5)+".db")
			fail(syncPath(original))
			fail(os.Link(original, dest))
			fail(syncPath(dir))
			fmt.Fprintf(stdout, "Private SQLite snapshot (database only): %s\n", dest)
		}
		candidate, e := openDatabase(ctx, trial, true)
		fail(e)
		defer candidate.close()
		fail(migrateDatabase(ctx, candidate.write, false))
		n, count, e := compareArchive(ctx, candidate.read, original, start)
		fail(e)
		fmt.Fprintf(stdout, "Rehearsed schema %d -> 87, native 1 twice. Verified %d tables and %d original rows. Integrity and foreign keys OK.\n", start, n, count)
	})
}

// Compare every original column, SQLite storage class and row identity.
// New columns and tables are expected. The only allowed extra row in an
// original table is the new migration marker for an installation at 86.
func compareArchive(ctx context.Context, candidate *sql.DB, original string, start int) (int, int64, error) {
	c, err := candidate.Conn(ctx)
	if err != nil {
		return 0, 0, err
	}
	defer c.Close()
	uri := url.URL{Scheme: "file", Path: original, RawQuery: "mode=ro"}
	if _, err = c.ExecContext(ctx, "ATTACH DATABASE ? AS prior", uri.String()); err != nil {
		return 0, 0, err
	}
	defer c.ExecContext(context.Background(), "DETACH DATABASE prior")
	tables, err := rowsOf(ctx, c, "SELECT name FROM prior.sqlite_schema WHERE type='table' AND name NOT GLOB 'sqlite_*' ORDER BY name")
	if err != nil {
		return 0, 0, err
	}
	var total int64
	for _, table := range tables {
		name := str(table["name"])
		if !identPattern.MatchString(name) {
			return 0, 0, errors.New("unexpected table name")
		}
		tbl := ident(name)
		columns, e := rowsOf(ctx, c, "PRAGMA prior.table_info("+tbl+")")
		if e != nil {
			return 0, 0, e
		}
		mismatch := []string{"b._rowid_ IS NULL"}
		for _, column := range columns {
			key := str(column["name"])
			if !identPattern.MatchString(key) || strings.EqualFold(key, "_rowid_") {
				return 0, 0, errors.New("unexpected column name")
			}
			col := ident(key)
			mismatch = append(mismatch, "typeof(a."+col+") <> typeof(b."+col+") OR a."+col+" COLLATE BINARY IS NOT b."+col)
		}
		var previous, after int64
		var changed bool
		q := "SELECT (SELECT count(*) FROM prior." + tbl + "),(SELECT count(*) FROM main." + tbl + "),EXISTS(SELECT 1 FROM prior." + tbl + " a LEFT JOIN main." + tbl + " b ON a._rowid_=b._rowid_ WHERE " + strings.Join(mismatch, " OR ") + ")"
		if e := c.QueryRowContext(ctx, q).Scan(&previous, &after, &changed); e != nil {
			return 0, 0, e
		}
		total += previous
		if name == "migrations" && start == 86 {
			previous++
		}
		if changed || previous != after {
			return 0, 0, fmt.Errorf("migration changed existing data in %s", name)
		}
	}
	return len(tables), total, nil
}
