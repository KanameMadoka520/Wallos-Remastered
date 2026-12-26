package main

import (
	"archive/zip"
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/url"
	"os"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"modernc.org/sqlite"
)

type backupState struct {
	operation sync.Mutex
	progress  sync.Map
}

const maxArchiveBytes = 50 << 30
const maxArchiveFiles = 100000
const workPrefix = ".wallos-native-"

var backupPattern = regexp.MustCompile(`^[a-zA-Z0-9][a-zA-Z0-9._-]{0,180}\.zip$`)
var managedArchive = regexp.MustCompile(`^wallos-backup-(manual|auto)-[0-9]{8}-[0-9]{6}-[a-f0-9]+\.zip$`)

type manifestFile struct {
	Path   string `json:"path"`
	Size   int64  `json:"size_bytes"`
	Digest string `json:"sha256"`
}
type backupManifest struct {
	Version int                     `json:"version"`
	Created string                  `json:"created_at"`
	Count   int                     `json:"file_count"`
	Files   map[string]manifestFile `json:"files"`
}

func (a *application) backupDir() string { return filepath.Join(a.root, "backups") }
func (a *application) mediaDir() string  { return filepath.Join(a.root, logoFolder) }
func (a *application) backupPath(name string) string {
	if !backupPattern.MatchString(name) {
		fail(invalid("Invalid backup file."))
	}
	path := filepath.Join(a.backupDir(), name)
	s, e := os.Lstat(path)
	if e != nil || !s.Mode().IsRegular() {
		fail(fault(404, "not_found", "Backup not found."))
	}
	return path
}
func byteSize(n int64) string {
	bytes := float64(n)
	for _, unit := range []string{"B", "KB", "MB", "GB", "TB"} {
		if bytes < 1024 || unit == "TB" {
			if unit == "B" {
				return fmt.Sprintf("%d B", n)
			}
			return fmt.Sprintf("%.1f %s", bytes, unit)
		}
		bytes /= 1024
	}
	return ""
}
func describeBackup(s fs.FileInfo, loc *time.Location) row {
	typ := "manual"
	if strings.HasPrefix(s.Name(), "wallos-backup-auto-") {
		typ = "auto"
	}
	return row{"name": s.Name(), "type": typ, "mode": typ, "size_bytes": s.Size(), "size_label": byteSize(s.Size()), "created_at": s.ModTime().UnixNano(), "created_at_label": s.ModTime().In(loc).Format(time.DateTime), "download_url": "endpoints/admin/downloadbackup.php?name=" + url.QueryEscape(s.Name())}
}
func (a *application) backups(loc *time.Location) []row {
	entries, e := os.ReadDir(a.backupDir())
	if errors.Is(e, fs.ErrNotExist) {
		return nil
	}
	fail(e)
	items := []row{}
	for _, ent := range entries {
		if !backupPattern.MatchString(ent.Name()) {
			continue
		}
		info, e := ent.Info()
		if e == nil && info.Mode().IsRegular() {
			items = append(items, describeBackup(info, loc))
		}
	}
	slices.SortStableFunc(items, func(r, s row) int { return int(s["created_at"].(int64) - r["created_at"].(int64)) })
	return items
}
func (a *application) expireBackups(days int, automatic bool) int {
	if days < 1 || days > 365 {
		fail(invalid("Invalid backup retention."))
	}
	cut := time.Now().AddDate(0, 0, -days).UnixNano()
	n := 0
	for i, r := range a.backups(time.UTC) {
		name := str(r["name"])
		if i == 0 || !managedArchive.MatchString(name) || r["created_at"].(int64) >= cut || automatic && r["mode"] != "auto" {
			continue
		}
		fail(os.Remove(a.backupPath(name)))
		n++
	}
	return n
}

// All callers hold a read lease during HTTP or scheduled work. Drop it before
// acquiring the exclusive lease, and re-check credentials inside the lease.
func (d *database) exclusively(fn func()) {
	d.gate.RUnlock()
	defer d.gate.RLock()
	d.gate.Lock()
	defer d.gate.Unlock()
	fn()
}

type snapshotDriver interface {
	NewBackup(string) (*sqlite.Backup, error)
	NewRestore(string) (*sqlite.Backup, error)
}

func snapshotDB(ctx context.Context, conn *sql.DB, path string, restore bool) error {
	c, err := conn.Conn(ctx)
	if err != nil {
		return err
	}
	defer c.Close()
	return c.Raw(func(raw any) error {
		op := raw.(snapshotDriver).NewBackup
		if restore {
			info, e := os.Lstat(path)
			if e != nil || !info.Mode().IsRegular() || info.Size() < 512 {
				return errors.New("invalid database snapshot")
			}
			op = raw.(snapshotDriver).NewRestore
		}
		backup, e := op(path)
		if e != nil {
			return e
		}
		for more := true; more && e == nil; {
			if e = ctx.Err(); e != nil {
				break
			}
			more, e = backup.Step(512)
		}
		return errors.Join(e, backup.Finish())
	})
}
func syncPath(name string) error {
	f, e := os.Open(name)
	if e != nil {
		return e
	}
	return errors.Join(f.Sync(), f.Close())
}
func tempWork(dir string) string {
	fail(os.MkdirAll(dir, 0700))
	name, e := os.MkdirTemp(dir, workPrefix)
	fail(e)
	return name
}
func validFileName(name string) bool {
	return name != "." && fs.ValidPath(name) && !strings.ContainsAny(name, "\\\x00\r\n:") && len(name) < 2048 && !strings.HasPrefix(name, workPrefix) && !strings.HasPrefix(name, ".wallos-restore")
}
func linkOrCopy(src, dst string) error {
	if err := os.Link(src, dst); err == nil {
		return nil
	}
	f, e := os.Open(src)
	if e != nil {
		return e
	}
	defer f.Close()
	out, e := os.OpenFile(dst, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if e != nil {
		return e
	}
	_, e = io.Copy(out, f)
	return errors.Join(e, out.Close())
}

// Uploaded files use immutable random names. Pin their inodes while the DB
// snapshot is made, then release the app before reading and compressing them.
func mirrorMedia(src, dst string) error {
	return filepath.WalkDir(src, func(path string, d fs.DirEntry, err error) error {
		if err != nil || src == path {
			return err
		}
		rel, err := filepath.Rel(src, path)
		if err != nil {
			return err
		}
		if d.IsDir() && strings.HasPrefix(rel, workPrefix) {
			return filepath.SkipDir
		}
		if !validFileName(rel) {
			return errors.New("unrecognized media path")
		}
		out := filepath.Join(dst, rel)
		if d.IsDir() {
			return os.Mkdir(out, 0700)
		}
		if !d.Type().IsRegular() {
			return errors.New("unexpected media type")
		}
		return linkOrCopy(path, out)
	})
}
func zipEntry(z *zip.Writer, name, path string) manifestFile {
	f, e := os.Open(path)
	fail(e)
	defer f.Close()
	w, e := z.Create(name)
	fail(e)
	hash := sha256.New()
	size, e := io.Copy(io.MultiWriter(w, hash), f)
	fail(e)
	return manifestFile{Path: name, Size: size, Digest: hex.EncodeToString(hash.Sum(nil))}
}
func (a *application) createBackup(ctx context.Context, auto bool, loc *time.Location, authorize func(), progress func(int)) row {
	if !a.backup.operation.TryLock() {
		fail(fault(409, "busy", "A backup operation is running."))
	}
	defer a.backup.operation.Unlock()
	if progress == nil {
		progress = func(int) {}
	}
	kind := "manual"
	if auto {
		kind = "auto"
	}
	now := time.Now().In(loc)
	name := "wallos-backup-" + kind + "-" + now.Format("20060102-150405") + "-" + randomHex(4) + ".zip"
	work := tempWork(a.backupDir())
	defer os.RemoveAll(work)
	media := tempWork(a.mediaDir())
	defer os.RemoveAll(media)
	dbFile := filepath.Join(work, "wallos.db")
	progress(5)
	a.db.exclusively(func() {
		if authorize != nil {
			authorize()
		}
		fail(snapshotDB(ctx, a.db.write, dbFile, false))
		fail(mirrorMedia(a.mediaDir(), media))
	})
	progress(30)
	checked, e := sqlitePool(dbFile, "rw", true)
	fail(e)
	e = integrity(ctx, checked)
	fail(errors.Join(e, checked.Close()))
	archive := filepath.Join(work, name)
	file, e := os.OpenFile(archive, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
	fail(e)
	defer file.Close()
	writer := zip.NewWriter(file)
	manifest := backupManifest{Version: 1, Created: now.Format(time.RFC3339), Files: map[string]manifestFile{}}
	manifest.Files["wallos.db"] = zipEntry(writer, "wallos.db", dbFile)
	progress(55)
	fail(filepath.WalkDir(media, func(path string, d fs.DirEntry, e error) error {
		if e != nil || d.IsDir() {
			return e
		}
		if ctx.Err() != nil {
			return ctx.Err()
		}
		rel, e := filepath.Rel(media, path)
		if e != nil {
			return e
		}
		entry := "logos/" + filepath.ToSlash(rel)
		manifest.Files[entry] = zipEntry(writer, entry, path)
		return nil
	}))
	manifest.Count = len(manifest.Files)
	out, e := writer.Create("manifest.json")
	fail(e)
	fail(json.NewEncoder(out).Encode(manifest))
	fail(writer.Close())
	fail(file.Sync())
	fail(file.Close())
	progress(90)
	checkBackup(ctx, archive, "", "")
	dest := filepath.Join(a.backupDir(), name)
	fail(os.Link(archive, dest))
	fail(syncPath(a.backupDir()))
	info, e := os.Stat(dest)
	fail(e)
	progress(100)
	return describeBackup(info, loc)
}

func verifyEntry(f *zip.File, outDir, rel string) manifestFile {
	in, e := f.Open()
	fail(e)
	defer in.Close()
	hash := sha256.New()
	var writer io.Writer = hash
	var out *os.File
	if outDir != "" {
		path := filepath.Join(outDir, rel)
		fail(os.MkdirAll(filepath.Dir(path), 0700))
		out, e = os.OpenFile(path, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0600)
		fail(e)
		defer out.Close()
		writer = io.MultiWriter(hash, out)
	}
	n, e := io.Copy(writer, io.LimitReader(in, int64(f.UncompressedSize64)+1))
	fail(e)
	if uint64(n) != f.UncompressedSize64 {
		fail(invalid("Invalid ZIP size."))
	}
	if out != nil {
		fail(out.Sync())
		fail(out.Close())
	}
	return manifestFile{Path: f.Name, Size: n, Digest: hex.EncodeToString(hash.Sum(nil))}
}

// Verification and extraction share exactly the same path allowlist and size
// limits. The caller only supplies new empty work directories for extraction.
func checkBackup(ctx context.Context, path, dbDir, mediaDir string) (n int, full bool) {
	zr, e := zip.OpenReader(path)
	fail(e)
	defer zr.Close()
	if len(zr.File) > maxArchiveFiles {
		fail(invalid("Too many files."))
	}
	seen := map[string]bool{}
	files := map[string]manifestFile{}
	var total uint64
	manifest := backupManifest{}
	for _, f := range zr.File {
		fail(ctx.Err())
		name := strings.TrimSuffix(f.Name, "/")
		if !validFileName(name) || seen[name] || f.UncompressedSize64 > maxArchiveBytes-total {
			fail(invalid("Invalid ZIP path or size."))
		}
		seen[name] = true
		total += f.UncompressedSize64
		media := strings.HasPrefix(name, "logos/") && validFileName(name[6:])
		if f.FileInfo().IsDir() && (media || name == "logos") && f.UncompressedSize64 == 0 {
			continue
		}
		if !f.Mode().IsRegular() {
			fail(invalid("Only regular files are supported."))
		}
		switch {
		case name == "manifest.json":
			data, e := f.Open()
			fail(e)
			b, e := readLimit(data, 32<<20)
			data.Close()
			fail(e)
			fail(json.Unmarshal(b, &manifest))
			full = true
		case name == "metadata.json":
			verifyEntry(f, "", "")
		case name == "wallos.db":
			files[name] = verifyEntry(f, dbDir, name)
		case media:
			files[name] = verifyEntry(f, mediaDir, name[6:])
		default:
			fail(invalid("Unexpected archive entry."))
		}
	}
	if files["wallos.db"].Size < 512 {
		fail(invalid("Missing database."))
	}
	if full {
		if manifest.Version != 1 || manifest.Count != len(files) || len(manifest.Files) != len(files) {
			fail(invalid("Backup file count mismatch."))
		}
		for k, v := range files {
			if manifest.Files[k] != v {
				fail(invalid("Backup file checksum mismatch."))
			}
		}
	}
	return len(files), full
}
