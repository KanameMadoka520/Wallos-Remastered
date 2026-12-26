package main

import (
	"context"
	"database/sql"
	"os"
	"path/filepath"
	"testing"
)

func freshDB(t *testing.T) *database {
	t.Helper()
	d, e := openDatabase(t.Context(), filepath.Join(t.TempDir(), "wallos.db"), false)
	if e != nil {
		t.Fatal(e)
	}
	t.Cleanup(func() { d.close() })
	return d
}
func TestOpenNative(t *testing.T) {
	ctx := t.Context()
	d := freshDB(t)
	if e := integrity(ctx, d.read); e != nil {
		t.Fatal(e)
	}
	if _, e := d.read.Exec("UPDATE admin SET id=2"); e == nil {
		t.Fatal("reader has write access")
	}
	if n, e := migrationVersion(ctx, d.read); e != nil || n != 87 {
		t.Fatal(n, e)
	}
	if _, e := d.write.Exec("INSERT INTO user(id,username,password,email,main_currency) VALUES(1,'alice','abc','test@example.org',1)"); e != nil {
		t.Fatal(e)
	}
	var ver string
	if e := d.read.QueryRow("SELECT session_version FROM user").Scan(&ver); e != nil || len(ver) != 32 {
		t.Fatal(ver, e)
	}
	if _, e := d.write.Exec("INSERT INTO web_sessions VALUES('a',1,?,'a',1,2)", ver); e != nil {
		t.Fatal(e)
	}
	if _, e := d.write.Exec("UPDATE user SET password='def'"); e != nil {
		t.Fatal(e)
	}
	var count int
	if e := d.read.QueryRow("SELECT count(*) FROM web_sessions").Scan(&count); e != nil || count != 0 {
		t.Fatal(count, e)
	}
	d.close()
	d2, e := openDatabase(ctx, d.path, true)
	if e != nil {
		t.Fatal(e)
	}
	defer d2.close()
	var ver2 string
	if e = d2.read.QueryRow("SELECT session_version FROM user").Scan(&ver2); e != nil || len(ver2) != 32 || ver2 == ver {
		t.Fatal(ver2, e)
	}
	if _, e = d2.write.Exec("INSERT INTO native_migrations VALUES(2,0)"); e != nil {
		t.Fatal(e)
	}
	if _, e = openDatabase(ctx, d.path, true); e == nil {
		t.Fatal("accepted future revision")
	}
}
func TestFailClosed(t *testing.T) {
	ctx := t.Context()
	p := filepath.Join(t.TempDir(), "s ?#.db")
	if _, e := openDatabase(ctx, p, true); e == nil {
		t.Fatal("expected missing file error")
	}
	if _, e := os.Stat(p); !os.IsNotExist(e) {
		t.Fatal("created database")
	}
	for _, v := range []string{"", "wrong"} {
		if e := os.WriteFile(p, []byte(v), 0600); e != nil {
			t.Fatal(e)
		}
		if _, e := openDatabase(ctx, p, false); e == nil {
			t.Fatal("accepted invalid file")
		}
		data, _ := os.ReadFile(p)
		if string(data) != v {
			t.Fatal("changed invalid database")
		}
	}
	if e := os.Remove(p); e != nil {
		t.Fatal(e)
	}
	db, e := sqlitePool(p, "rwc", true)
	if e != nil {
		t.Fatal(e)
	}
	defer db.Close()
	if _, e = db.Exec("CREATE TABLE migrations(migration TEXT); INSERT INTO migrations VALUES('migrations/000087.php')"); e != nil {
		t.Fatal(e)
	}
	if _, e = openDatabase(ctx, p, false); e == nil {
		t.Fatal("accepted partial installation")
	}
}
func TestLegacyMigration(t *testing.T) {
	p := os.Getenv("WALLOS_TEST_COPY")
	if p == "" {
		t.Skip("requires disposable migration fixture")
	}
	ctx := context.Background()
	d, e := openDatabase(ctx, p, true)
	if e != nil {
		t.Fatal(e)
	}
	defer d.close()
	if e = transaction(ctx, d.read, func(tx *sql.Tx) error { return verifyStructure(ctx, tx, true) }); e != nil {
		t.Fatal(e)
	}
}
