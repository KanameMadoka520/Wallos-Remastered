package main

import (
	"archive/zip"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func backupFixture(t *testing.T) *application {
	t.Helper()
	d := freshDB(t)
	seedAccounts(t, d)
	a := &application{db: d, root: t.TempDir()}
	if e := os.MkdirAll(a.mediaDir(), 0700); e != nil {
		t.Fatal(e)
	}
	d.gate.RLock()
	t.Cleanup(d.gate.RUnlock)
	return a
}
func TestGoBackup(t *testing.T) {
	a := backupFixture(t)
	ctx := t.Context()
	file := filepath.Join(a.mediaDir(), "old.png")
	if e := os.WriteFile(file, []byte("original"), 0600); e != nil {
		t.Fatal(e)
	}
	if e := capture(func() {
		backup := a.createBackup(ctx, false, time.UTC, nil, nil)
		path := a.backupPath(str(backup["name"]))
		if n, ok := checkBackup(ctx, path, "", ""); !ok || n != 2 {
			t.Fatal(n, ok)
		}
		fail(os.Remove(file))
		fail(os.WriteFile(filepath.Join(a.mediaDir(), "unrelated.png"), []byte("new"), 0600))
		_, e := a.db.write.Exec("UPDATE user SET username='changed' WHERE id=1")
		fail(e)
		a.restoreBackup(ctx, path, nil)
		data, e := os.ReadFile(file)
		fail(e)
		if string(data) != "original" || len(rootNames(a.mediaDir())) != 1 {
			t.Error("wrong media")
		}
		fail(a.db.with(ctx, 1, false, func(u *unit) {
			if u.val("SELECT username FROM user WHERE id=1") == "changed" || integer(u.val("SELECT count(*) FROM web_sessions")) != 0 {
				t.Error("restore failed or a session survived")
			}
		}))
	}); e != nil {
		t.Fatal(e)
	}
}
func TestRestoreInterrupted(t *testing.T) {
	a := backupFixture(t)
	ctx := t.Context()
	if e := capture(func() {
		dir := tempWork(filepath.Dir(a.db.path))
		id := filepath.Base(dir)
		_, media := a.restoreFiles(id)
		old := filepath.Join(media, "old")
		fail(os.MkdirAll(old, 0700))
		fail(snapshotDB(ctx, a.db.write, filepath.Join(dir, "before.db"), false))
		file := filepath.Join(a.mediaDir(), "old.png")
		fail(os.WriteFile(file, []byte("old"), 0600))
		a.saveJournal(restoreRecord{ID: id, Before: []string{"old.png"}, After: []string{"old.png", "added.png"}})
		fail(os.Rename(file, filepath.Join(old, "old.png")))
		fail(os.WriteFile(file, []byte("partial"), 0600))
		fail(os.WriteFile(filepath.Join(a.mediaDir(), "added.png"), []byte("partial"), 0600))
		_, e := a.db.write.Exec("UPDATE user SET username='interrupted' WHERE id=1")
		fail(e)
		fail(a.recoverRestore(ctx))
		fail(a.recoverRestore(ctx))
		b, e := os.ReadFile(file)
		fail(e)
		if string(b) != "old" || len(rootNames(a.mediaDir())) != 1 {
			t.Errorf("media rollback failed")
		}
		fail(a.db.with(ctx, 1, false, func(u *unit) {
			if u.val("SELECT username FROM user WHERE id=1") == "interrupted" {
				t.Errorf("database rollback failed")
			}
		}))
	}); e != nil {
		t.Fatal(e)
	}
}
func TestInvalidBackups(t *testing.T) {
	a := backupFixture(t)
	for _, names := range [][]string{{"logos/../file"}, {"logos/.wallos-native-7/file"}, {"logos/a", "logos/a"}, {"manifest.json"}, {"unexpected"}, {"logos/a"}} {
		path := filepath.Join(t.TempDir(), "unsafe.zip")
		f, e := os.Create(path)
		if e != nil {
			t.Fatal(e)
		}
		z := zip.NewWriter(f)
		for _, name := range append(names, "wallos.db") {
			w, e := z.Create(name)
			if e != nil {
				t.Fatal(e)
			}
			if _, e = w.Write(make([]byte, 2048)); e != nil {
				t.Fatal(e)
			}
		}
		if e = z.Close(); e != nil {
			t.Fatal(e)
		}
		f.Close()
		if e := capture(func() { a.restoreBackup(t.Context(), path, nil) }); e == nil {
			t.Errorf("unexpectedly accepted %v", names)
		}
	}
	if e := integrity(t.Context(), a.db.write); e != nil {
		t.Fatal(e)
	}
}
func TestLegacyArchive(t *testing.T) {
	path := os.Getenv("WALLOS_TEST_OFFLINE_ARCHIVE")
	if path == "" {
		t.Skip("no legacy archive")
	}
	a := backupFixture(t)
	if e := capture(func() {
		a.restoreBackup(t.Context(), path, nil)
		fail(a.db.with(t.Context(), 1, false, func(u *unit) {
			t.Logf("Restored users=%d subscriptions=%d payments=%d attachments=%d", integer(u.val("SELECT COUNT(*) FROM user")), integer(u.val("SELECT COUNT(*) FROM subscriptions")), integer(u.val("SELECT COUNT(*) FROM subscription_payment_records")), integer(u.val("SELECT COUNT(*) FROM subscription_uploaded_images")))
		}))
	}); e != nil {
		t.Fatal(e)
	}
}
