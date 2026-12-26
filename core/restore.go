package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
	"time"
)

// Install through SQLite's backup API. Never swap a live DB file out from
// under open WAL connections. The two mounted volumes cannot be renamed as
// one, so keep a durable rollback record until both have been checked.
type restoreRecord struct {
	ID            string
	Before, After []string
}

var workID = regexp.MustCompile(`^\.wallos-native-[0-9]+$`)

func (a *application) journal() string { return a.db.path + ".native-restore.json" }
func (a *application) restoreFiles(id string) (string, string) {
	if !workID.MatchString(id) {
		fail(errors.New("invalid restore identifier"))
	}
	return filepath.Join(filepath.Dir(a.db.path), id), filepath.Join(a.mediaDir(), id)
}
func rootNames(root string) []string {
	files, e := os.ReadDir(root)
	fail(e)
	out := []string{}
	for _, f := range files {
		if strings.HasPrefix(f.Name(), workPrefix) && f.IsDir() {
			continue
		}
		if !validFileName(f.Name()) || f.Type()&os.ModeSymlink != 0 || !(f.IsDir() || f.Type().IsRegular()) {
			fail(invalid("Unexpected media path."))
		}
		out = append(out, f.Name())
	}
	return out
}
func syncTree(path string) error {
	return filepath.WalkDir(path, func(p string, f fs.DirEntry, e error) error {
		if e != nil {
			return e
		}
		if f.IsDir() {
			return syncPath(p)
		}
		return nil
	})
}
func (a *application) saveJournal(rec restoreRecord) {
	dir, media := a.restoreFiles(rec.ID)
	fail(syncPath(filepath.Join(dir, "before.db")))
	fail(syncPath(dir))
	fail(syncTree(media))
	fail(syncPath(a.mediaDir()))
	file := filepath.Join(dir, "journal")
	fail(os.WriteFile(file, []byte(compact(rec)), 0600))
	fail(syncPath(file))
	fail(os.Link(file, a.journal()))
	fail(syncPath(filepath.Dir(dir)))
}
func (a *application) clearJournal() {
	fail(os.Remove(a.journal()))
	fail(syncPath(filepath.Dir(a.db.path)))
}
func (a *application) recoverRestore(ctx context.Context) error {
	return capture(func() {
		raw, e := os.ReadFile(a.journal())
		if errors.Is(e, fs.ErrNotExist) {
			return
		}
		fail(e)
		var rec restoreRecord
		fail(json.Unmarshal(raw, &rec))
		dir, media := a.restoreFiles(rec.ID)
		for _, p := range []string{dir, media, filepath.Join(media, "old")} {
			st, e := os.Lstat(p)
			fail(e)
			if !st.IsDir() {
				fail(errors.New("missing recovery files"))
			}
		}
		original := map[string]bool{}
		for _, name := range append(rec.Before, rec.After...) {
			if !validFileName(name) || filepath.Base(name) != name {
				fail(errors.New("invalid recovery path"))
			}
		}
		for _, name := range rec.Before {
			original[name] = true
		}
		// Only discard new entries. If a previous recovery already moved the
		// original back, it must be left in place during this pass.
		for _, name := range rec.After {
			if !original[name] {
				fail(os.RemoveAll(filepath.Join(a.mediaDir(), name)))
			}
		}
		for _, name := range rec.Before {
			old := filepath.Join(media, "old", name)
			live := filepath.Join(a.mediaDir(), name)
			if _, e := os.Lstat(old); errors.Is(e, fs.ErrNotExist) {
				_, e = os.Lstat(live)
				fail(e)
				continue
			} else {
				fail(e)
			}
			fail(os.RemoveAll(live))
			fail(os.Rename(old, live))
		}
		fail(syncPath(a.mediaDir()))
		fail(syncPath(filepath.Join(media, "old")))
		fail(snapshotDB(ctx, a.db.write, filepath.Join(dir, "before.db"), true))
		fail(integrity(ctx, a.db.write))
		fail(verifyStructure(ctx, a.db.write, true))
		a.clearJournal()
		os.RemoveAll(dir)
		os.RemoveAll(media)
	})
}
func (a *application) install(ctx context.Context, rec restoreRecord) {
	dir, media := a.restoreFiles(rec.ID)
	old := filepath.Join(media, "old")
	fail(os.Mkdir(old, 0700))
	fail(snapshotDB(ctx, a.db.write, filepath.Join(dir, "before.db"), false))
	// After publishing the record, any failure must be recoverable independent
	// of client disconnects. Recovery itself is safe to retry after a shutdown.
	defer func() {
		if _, e := os.Lstat(a.journal()); errors.Is(e, fs.ErrNotExist) {
			return
		}
		recovery, cancel := context.WithTimeout(context.Background(), 3*time.Minute)
		defer cancel()
		if err := a.recoverRestore(recovery); err != nil {
			a.db.unavailable.Store(true)
			fail(errors.New("restore paused for recovery"))
		}
	}()
	a.saveJournal(rec)
	for _, name := range rec.Before {
		fail(os.Rename(filepath.Join(a.mediaDir(), name), filepath.Join(old, name)))
	}
	fail(syncPath(old))
	fail(syncPath(a.mediaDir()))
	for _, name := range rec.After {
		fail(os.Rename(filepath.Join(media, "new", name), filepath.Join(a.mediaDir(), name)))
	}
	fail(syncPath(a.mediaDir()))
	fail(snapshotDB(ctx, a.db.write, filepath.Join(dir, "wallos.db"), true))
	fail(integrity(ctx, a.db.write))
	fail(verifyStructure(ctx, a.db.write, true))
	fail(integrity(ctx, a.db.read))
	a.clearJournal()
}

// Restore accepts the same trigger definitions as a fresh application DB.
// There is no reason to execute additional SQL from an uploaded archive.
func triggerCatalog(ctx context.Context, q querier) (map[string]string, error) {
	data, e := rowsOf(ctx, q, `SELECT name,sql FROM sqlite_master WHERE type IN ('trigger','view') OR sql LIKE 'CREATE VIRTUAL%'`)
	out := map[string]string{}
	for _, r := range data {
		out[str(r["name"])] = strings.Join(strings.Fields(str(r["sql"])), " ")
	}
	return out, e
}

var canonicalTriggers = sync.OnceValues(func() (map[string]string, error) {
	clean, e := sql.Open("sqlite", ":memory:")
	if e != nil {
		return nil, e
	}
	defer clean.Close()
	clean.SetMaxOpenConns(1)
	if _, e = clean.Exec(baselineSQL + nativeSQL); e != nil {
		return nil, e
	}
	return triggerCatalog(context.Background(), clean)
})

// A pre-migration archive may lack newer triggers, but it must not contain
// unexpected executable SQL. After migration all safeguards are mandatory.
// Standalone deployments may have additional, operator-owned schema objects.
func verifyTriggers(ctx context.Context, q querier, archive bool) error {
	expected, e := canonicalTriggers()
	if e != nil {
		return e
	}
	got, e := triggerCatalog(ctx, q)
	if e != nil {
		return e
	}
	if archive {
		for name, def := range got {
			if expected[name] == "" || expected[name] != def {
				return errors.New("unrecognized SQL in backup")
			}
		}
	} else {
		for name, def := range expected {
			if def != got[name] {
				return errors.New("missing or changed database safeguard: " + name)
			}
		}
	}
	return nil
}
func stagedRestore(ctx context.Context, path string) error {
	db, e := sqlitePool(path, "rw", true)
	if e != nil {
		return e
	}
	defer db.Close()
	if e = verifyTriggers(ctx, db, true); e != nil {
		return e
	}
	if e = integrity(ctx, db); e != nil {
		return e
	}
	if e = migrateDatabase(ctx, db, false); e != nil {
		return e
	}
	if _, e = db.ExecContext(ctx, `DELETE FROM web_sessions; DELETE FROM login_tokens; DELETE FROM auth_challenges;
 DELETE FROM password_resets; DELETE FROM email_verification;
 UPDATE user SET session_version=lower(hex(randomblob(16)));`); e != nil {
		return e
	}
	if e = integrity(ctx, db); e != nil {
		return e
	}
	if e = db.Close(); e != nil {
		return e
	}
	return syncPath(path)
}
func (a *application) restoreBackup(ctx context.Context, path string, authorize func()) {
	if !a.backup.operation.TryLock() {
		fail(fault(409, "busy", "A backup operation is running."))
	}
	defer a.backup.operation.Unlock()
	dir := tempWork(filepath.Dir(a.db.path))
	id := filepath.Base(dir)
	_, media := a.restoreFiles(id)
	fail(os.MkdirAll(a.mediaDir(), 0700))
	fail(os.Mkdir(media, 0700))
	defer func() {
		if _, e := os.Lstat(a.journal()); errors.Is(e, fs.ErrNotExist) {
			os.RemoveAll(media)
			os.RemoveAll(dir)
		}
	}()
	target := filepath.Join(media, "new")
	fail(os.Mkdir(target, 0700))
	checkBackup(ctx, path, dir, target)
	fail(stagedRestore(ctx, filepath.Join(dir, "wallos.db")))
	rec := restoreRecord{ID: id, After: rootNames(target)}
	a.db.exclusively(func() {
		if authorize != nil {
			authorize()
		}
		rec.Before = rootNames(a.mediaDir())
		a.install(ctx, rec)
	})
}
