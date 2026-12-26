package main

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestUpgradeRehearsal(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	ctx := t.Context()
	backups := t.TempDir()
	var output bytes.Buffer
	if e := preflight(ctx, d.path, backups, false, &output); e != nil {
		t.Fatal(e)
	}
	if entries, e := os.ReadDir(backups); e != nil || len(entries) != 0 {
		t.Fatal("temporary preflight data not removed")
	}
	if e := preflight(ctx, d.path, backups, true, &output); e != nil {
		t.Fatal(e)
	}
	if !strings.Contains(output.String(), "original rows") {
		t.Fatal("missing verification details")
	}
	copies, e := filepath.Glob(filepath.Join(backups, "*.db"))
	if e != nil || len(copies) != 1 {
		t.Fatal("snapshot not kept")
	}
	saved := copies[0]
	if info, e := os.Stat(saved); e != nil || info.Mode().Perm() != 0600 || os.SameFile(info, d.file) {
		t.Fatal("unsafe retained backup")
	}
	if _, e := d.write.Exec("UPDATE user SET firstname='changed after snapshot' WHERE id=2"); e != nil {
		t.Fatal(e)
	}
	if _, _, e := compareArchive(ctx, d.read, saved, 87); e == nil || !strings.Contains(e.Error(), "in user") {
		t.Fatalf("missed altered row: %v", e)
	}
	if _, _, e := compareArchive(ctx, d.read, saved, 87); e == nil || !strings.Contains(e.Error(), "in user") {
		t.Fatal("comparison leaked attachment")
	}
	if e := preflight(ctx, filepath.Join(backups, "missing.db"), backups, true, &output); e == nil {
		t.Fatal("missing source created")
	}
}
