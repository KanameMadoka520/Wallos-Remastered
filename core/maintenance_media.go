package main

import (
	"bytes"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strings"
	"time"
)

// A derivative may already refer to the original, or several records can
// share it. Change references first and reclaim a file only after commit.
func (p *page) makeVariants(item row) bool {
	source := str(item["path"])
	need := false
	for _, k := range mediaPaths[1:] {
		f, e := p.app.openMedia(str(item[k]))
		if e != nil {
			need = true
			break
		}
		f.Close()
	}
	if !need {
		return false
	}
	m := &mediaChanges{root: p.uploadRoot(), remove: []row{item}}
	defer m.close()
	changes := row{}
	p.processImage(func() {
		f, e := p.app.openMedia(source)
		fail(e)
		defer f.Close()
		data, e := readLimit(f, 50<<20)
		fail(e)
		src, _ := readPicture(data, false)
		file, best := source, len(data)
		for i, maxSize := range []int{1600, 420} {
			if src.Bounds().Dx() > maxSize || src.Bounds().Dy() > maxSize {
				b, typ, small := encodePicture(src, maxSize)
				if len(b) < best {
					file = logoFolder + m.put("subscription-media", "."+typ, bytes.NewReader(b))
					best = len(b)
					src = small
				}
			}
			changes[mediaPaths[i+1]] = file
		}
	})
	p.write(func(u *unit) {
		if u.edit("subscription_uploaded_images", changes, "id=? AND user_id=? AND path=? AND preview_path IS ? AND thumbnail_path IS ?", item["id"], p.uid, source, item["preview_path"], item["thumbnail_path"]) != 1 {
			fail(invalid("Image changed."))
		}
	})
	m.commit(p)
	return true
}
func (p *page) generateVariants() {
	p.privateGuard()
	var items []row
	p.read(func(u *unit) {
		items = u.rows("SELECT id,path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE user_id=?", p.uid)
	})
	generated, skipped, failed := 0, 0, 0
	for _, item := range items {
		fail(p.ctx.Err())
		if e := capture(func() {
			if p.makeVariants(item) {
				generated++
			} else {
				skipped++
			}
		}); e != nil {
			failed++
		}
	}
	p.success(row{"generatedCount": generated, "skippedCount": skipped, "failedCount": failed, "message": p.msg("subscription_image_generate_variants_success", generated, skipped, failed)})
}
func (a *application) unusedLogos(ctx *page) []string {
	used := map[string]bool{}
	ctx.read(func(u *unit) {
		for _, r := range u.rows("SELECT logo AS name FROM subscriptions UNION SELECT logo_variant FROM subscriptions UNION SELECT icon FROM payment_methods UNION SELECT avatar FROM user UNION SELECT path FROM uploaded_avatars") {
			name := strings.TrimPrefix(str(r["name"]), "/")
			used[path.Base(name)] = true
		}
	})
	entries, e := os.ReadDir(a.mediaDir())
	if os.IsNotExist(e) {
		return nil
	}
	fail(e)
	names := []string{}
	for _, ent := range entries {
		name := ent.Name()
		if ent.Type().IsRegular() && !used[name] && logoPath.MatchString(logoFolder+name) && !strings.HasPrefix(name, ".") {
			names = append(names, name)
		}
	}
	return names
}
func (p *page) cleanupLogos() {
	n := 0
	p.app.db.exclusively(func() {
		root := p.uploadRoot()
		defer root.Close()
		for _, name := range p.app.unusedLogos(p) {
			fail(root.Remove(name))
			n++
		}
	})
	p.success(row{"message": p.t("success"), "deleted": n, "count": n})
}
func (p *page) diskMedia() map[string]int64 {
	files := map[string]int64{}
	src := filepath.Join(p.app.root, privateMedia)
	if _, e := os.Lstat(src); os.IsNotExist(e) {
		return files
	}
	fail(filepath.WalkDir(src, func(name string, d fs.DirEntry, e error) error {
		if e != nil {
			return e
		}
		if d.IsDir() || !d.Type().IsRegular() {
			return nil
		}
		relative, e := filepath.Rel(p.app.root, name)
		if e != nil {
			return e
		}
		if validMedia(relative) {
			info, e := d.Info()
			if e != nil {
				return e
			}
			files[relative] = info.Size()
		}
		return p.ctx.Err()
	}))
	return files
}
func (p *page) mediaMaintenance(action string) row {
	files := p.diskMedia()
	var items []row
	p.read(func(u *unit) {
		items = u.rows("SELECT id,user_id,subscription_id,path,preview_path,thumbnail_path FROM subscription_uploaded_images")
	})
	indexed := map[string]bool{}
	missing, missingVariants, tooBig, orphan := []row{}, []row{}, []row{}, []row{}
	issues := map[int]row{}
	issue := func(uid int, key string) {
		if issues[uid] == nil {
			issues[uid] = row{"user_id": uid}
		}
		issues[uid][key] = integer(issues[uid][key]) + 1
		issues[uid]["total_issues"] = integer(issues[uid]["total_issues"]) + 1
	}
	var unusedSize, excess int64
	edits := map[int]row{}
	missingRows, overRows := 0, 0
	for _, r := range items {
		for _, k := range mediaPaths {
			if name := str(r[k]); name != "" {
				indexed[name] = true
			}
		}
		main := str(r["path"])
		size, ok := files[main]
		uid := integer(r["user_id"])
		sample := row{"user_id": uid, "subscription_id": r["subscription_id"], "image_id": r["id"], "path": main}
		if !ok {
			missing = append(missing, sample)
			issue(uid, "missing_original_rows")
			continue
		}
		hasMissing, hasOversized := false, false
		for _, k := range mediaPaths[1:] {
			v := str(r[k])
			count, exists := files[v]
			record := merge(sample, row{"variant": k, "path": v, "original_size_label": byteSize(size), "variant_size_label": byteSize(count), "variant_size_bytes": count})
			if !exists {
				missingVariants = append(missingVariants, record)
				issue(uid, "missing_variant_files")
				hasMissing = true
			} else if count > size {
				tooBig = append(tooBig, record)
				issue(uid, "oversized_variants")
				hasOversized = true
				excess += count - size
				id := integer(r["id"])
				if edits[id] == nil {
					edits[id] = row{}
				}
				edits[id][k] = main
			}
		}
		if hasMissing {
			missingRows++
		}
		if hasOversized {
			overRows++
		}
	}
	for name, size := range files {
		if indexed[name] {
			continue
		}
		orphan = append(orphan, row{"path": name, "size_bytes": size, "size_label": byteSize(size)})
		unusedSize += size
	}
	slices.SortFunc(orphan, func(a, b row) int { return integer(b["size_bytes"]) - integer(a["size_bytes"]) })
	users := []row{}
	for _, item := range issues {
		users = append(users, item)
	}
	slices.SortFunc(users, func(a, b row) int { return integer(b["total_issues"]) - integer(a["total_issues"]) })
	sample := func(rr []row) []row { return rr[:min(len(rr), 20)] }
	audit := row{"generated_at": p.now.Format(time.DateTime), "disk_files": len(files), "indexed_files": len(indexed), "indexed_rows": len(items),
		"missing_original_rows": len(missing), "missing_original_samples": sample(missing), "missing_variant_file_samples": sample(missingVariants),
		"missing_variant_files": len(missingVariants), "missing_variant_rows": missingRows, "orphan_bytes": unusedSize, "orphan_details": orphan,
		"orphan_files": len(orphan), "orphan_largest_samples": sample(orphan), "orphan_samples": sample(orphan), "orphan_size_label": byteSize(unusedSize),
		"oversized_variant_bytes": excess, "oversized_variant_rows": overRows, "oversized_variant_samples": sample(tooBig), "oversized_variant_size_label": byteSize(excess),
		"oversized_variants": len(tooBig), "reclaimable_bytes_estimate": unusedSize + excess, "reclaimable_size_estimate_label": byteSize(unusedSize + excess), "user_issue_summary": users}
	result := row{"audit": audit}
	switch action {
	case "cleanup_subscription_image_orphans":
		root := p.uploadRoot()
		defer root.Close()
		var recovered int64
		bad := []string{}
		for _, item := range orphan {
			name := str(item["path"])
			if e := root.Remove(strings.TrimPrefix(name, logoFolder)); e != nil {
				bad = append(bad, name)
				continue
			}
			recovered += int64(integer(item["size_bytes"]))
		}
		result["orphan_cleanup_result"] = row{"deleted_files": len(orphan) - len(bad), "deleted_size_label": byteSize(recovered), "failed_files": len(bad), "failed_samples": bad}
	case "reuse_oversized_subscription_image_variants":
		m := &mediaChanges{root: p.uploadRoot()}
		defer m.close()
		p.write(func(u *unit) {
			for _, item := range items {
				id := integer(item["id"])
				changes := edits[id]
				if len(changes) > 0 {
					u.edit("subscription_uploaded_images", changes, "id=? AND user_id=?", id, item["user_id"])
					m.remove = append(m.remove, item)
				}
			}
		})
		m.commit(p)
		result["oversized_variant_result"] = row{"checked_rows": len(items), "updated_rows": len(edits), "reused_variants": len(tooBig), "missing_originals": len(missing)}
	}
	return result
}
