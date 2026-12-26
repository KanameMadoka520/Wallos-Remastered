package main

import (
	"archive/zip"
	"bytes"
	"errors"
	"fmt"
	"image"
	"image/jpeg"
	"image/png"
	"io"
	"io/fs"
	"mime"
	"mime/multipart"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"time"

	"github.com/disintegration/imaging"
	_ "golang.org/x/image/webp"
)

const logoFolder = "images/uploads/logos/"
const privateMedia = logoFolder + "subscription-media/"

var mediaPaths = []string{"path", "preview_path", "thumbnail_path"}

// Decoding a large source requires several times its compressed size. Bound
// concurrency independently of the size and number of request bodies.
var imageDecoder = make(chan struct{}, 1)

type mediaChanges struct {
	root        *os.Root
	created     []string
	remove, add []row
	sub         row
}

func (p *page) fileList(key string) []*multipart.FileHeader {
	if p.r.MultipartForm == nil {
		return nil
	}
	files := p.r.MultipartForm.File
	return append(slices.Clone(files[key]), files[key+"[]"]...)
}
func readUpload(f *multipart.FileHeader, limit int) []byte {
	if f.Size < 1 || f.Size > int64(limit) {
		fail(invalid("Invalid upload size."))
	}
	in, e := f.Open()
	fail(e)
	defer in.Close()
	b, e := readLimit(in, int64(limit))
	fail(e)
	return b
}
func (p *page) uploadRoot() *os.Root {
	root, e := os.OpenRoot(filepath.Join(p.app.root, logoFolder))
	fail(e)
	return root
}
func validMedia(rel string) bool {
	if !strings.HasPrefix(rel, privateMedia) || !fs.ValidPath(rel) || strings.ContainsAny(rel, "\\\x00") || strings.Contains(rel, "/.") || len(rel) > 1024 {
		return false
	}
	parts := strings.Split(strings.TrimPrefix(rel, privateMedia), "/")
	if len(parts) > 3 {
		return false
	}
	return slices.Contains([]string{".png", ".jpg", ".jpeg", ".webp", ".gif"}, strings.ToLower(path.Ext(rel)))
}
func (a *application) openMedia(rel string) (*os.File, error) {
	if !validMedia(rel) {
		return nil, fs.ErrInvalid
	}
	return os.OpenInRoot(filepath.Join(a.root, privateMedia), strings.TrimPrefix(rel, privateMedia))
}
func (m *mediaChanges) put(dir, ext string, r io.Reader) string {
	if dir != "" {
		fail(m.root.MkdirAll(dir, 0750))
	}
	name := path.Join(dir, randomHex(24)+ext)
	f, e := m.root.OpenFile(name, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0640)
	fail(e)
	m.created = append(m.created, name)
	_, e = io.Copy(f, r)
	if e == nil {
		e = f.Sync()
	}
	e = errors.Join(e, f.Close())
	fail(e)
	return name
}
func (m *mediaChanges) close() {
	if m.root == nil {
		return
	}
	for _, f := range m.created {
		_ = m.root.Remove(f)
	}
	_ = m.root.Close()
}
func (m *mediaChanges) commit(p *page) {
	m.created = nil
	if m.root == nil || len(m.remove) == 0 {
		return
	}
	// Some older installations reuse the same files for a clone.
	files := map[string]bool{}
	for _, image := range m.remove {
		for _, k := range mediaPaths {
			if file := str(image[k]); validMedia(file) {
				files[file] = true
			}
		}
	}
	for file := range files {
		var used int
		if e := p.app.db.read.QueryRowContext(p.ctx, "SELECT EXISTS(SELECT 1 FROM subscription_uploaded_images WHERE path=? OR preview_path=? OR thumbnail_path=?)", file, file, file).Scan(&used); e == nil && used == 0 {
			_ = m.root.Remove(strings.TrimPrefix(file, logoFolder))
		}
	}
}
func (p *page) processImage(fn func()) {
	select {
	case imageDecoder <- struct{}{}:
		defer func() { <-imageDecoder }()
	case <-p.ctx.Done():
		fail(p.ctx.Err())
	}
	fn()
}
func readPicture(data []byte, logo bool) (image.Image, string) {
	config, kind, e := image.DecodeConfig(bytes.NewReader(data))
	if e != nil || config.Width <= 0 || config.Height <= 0 || config.Width > 8000 || config.Height > 8000 || config.Width*config.Height > 40000000 {
		fail(invalid("Unsupported image format or dimensions."))
	}
	if kind != "jpeg" && kind != "png" && kind != "webp" && !(logo && kind == "gif") {
		fail(invalid("Expected a PNG, JPEG or WebP image."))
	}
	img, err := imaging.Decode(bytes.NewReader(data), imaging.AutoOrientation(true))
	if err != nil {
		fail(invalid("Invalid image."))
	}
	return img, kind
}
func encodePicture(img image.Image, limit int) ([]byte, string, image.Image) {
	if img.Bounds().Dx() > limit || img.Bounds().Dy() > limit {
		img = imaging.Fit(img, limit, limit, imaging.Linear)
	}
	var buf bytes.Buffer
	kind := "jpeg"
	if op, ok := img.(interface{ Opaque() bool }); ok && !op.Opaque() {
		kind = "png"
		fail(png.Encode(&buf, img))
	} else {
		fail(jpeg.Encode(&buf, img, &jpeg.Options{Quality: 88}))
	}
	return buf.Bytes(), kind, img
}
func (m *mediaChanges) storeImage(f *multipart.FileHeader, maxSize int, compress bool) row {
	return m.storePicture(readUpload(f, maxSize), f.Filename, compress, true)
}
func (m *mediaChanges) storePicture(data []byte, filename string, compress, checkExt bool) row {
	src, kind := readPicture(data, false)
	ext := strings.ToLower(path.Ext(filename))
	if checkExt && ext != "."+kind && !(kind == "jpeg" && ext == ".jpg") {
		fail(invalid("Image contents do not match filename."))
	}
	actual := false
	if compress {
		if b, k, small := encodePicture(src, 2200); len(b) < len(data) {
			data, kind, src = b, k, small
			actual = true
		}
	}
	save := func(b []byte, typ string) string {
		return logoFolder + m.put("subscription-media", "."+typ, bytes.NewReader(b))
	}
	file := save(data, kind)
	original := safeFilename(filename, "image."+kind)
	imageRow := row{"path": file, "file_name": path.Base(file), "original_name": original, "mime_type": "image/" + kind, "width": src.Bounds().Dx(), "height": src.Bounds().Dy(), "file_size": len(data), "compressed": integer(actual)}
	best := len(data)
	for i, size := range []int{1600, 420} {
		if src.Bounds().Dx() > size || src.Bounds().Dy() > size {
			if b, typ, small := encodePicture(src, size); len(b) < best {
				file = save(b, typ)
				best = len(b)
				src = small
			}
		}
		imageRow[mediaPaths[i+1]] = file
	}
	return imageRow
}
func safeFilename(s, fallback string) string {
	s = strings.TrimSpace(path.Base(strings.ReplaceAll(s, "\\", "/")))
	s = strings.Map(func(r rune) rune {
		if r < 32 || r == 127 || strings.ContainsRune(":*?<>|\"", r) {
			return '_'
		}
		return r
	}, s)
	if s == "" || strings.HasPrefix(s, ".") || len(s) > 220 || s == "/" {
		return fallback
	}
	return s
}
func splitField(v any) []string {
	if items := array(v); items != nil {
		out := []string{}
		for _, it := range items {
			out = append(out, trimmed(it))
		}
		return out
	}
	value := trimmed(v)
	if value == "" {
		return nil
	}
	if strings.HasPrefix(value, "[") {
		arr := array(jsonField(value))
		if arr == nil {
			fail(invalid("Invalid array."))
		}
		return splitField(arr)
	}
	return strings.FieldsFunc(value, func(r rune) bool { return r == ',' || r == '\n' || r == '\r' || r == ' ' })
}
func detailURLs(v any, limit int) []string {
	out := []string{}
	for _, s := range strings.Split(strings.ReplaceAll(str(v), "\r", "\n"), "\n") {
		s = strings.TrimSpace(s)
		if s == "" || slices.Contains(out, s) {
			continue
		}
		if len(s) > 2048 || !webURL(s) || len(out) >= limit {
			fail(invalid("Invalid detail image URL or limit exceeded."))
		}
		out = append(out, s)
	}
	return out
}
func (p *page) mediaPlan(op string) (m *mediaChanges) {
	m = &mediaChanges{sub: row{}}
	if op != "add" && op != "clone" && op != "permanentdelete" {
		return
	}
	m.root = p.uploadRoot()
	complete := false
	defer func() {
		if !complete {
			m.close()
		}
	}()
	if op == "add" {
		input := p.rowIn
		policy := p.mediaPolicy()
		if raw, ok := input["detail_image_urls"]; ok {
			m.sub["detail_image_urls"] = compact(detailURLs(raw, integer(policy["external"])))
		}
		newImages := p.fileList("detail_images")
		if len(newImages) > 0 && p.group() == "free" {
			fail(fault(403, "forbidden", p.t("subscription_image_no_upload_permission")))
		}
		if len(newImages) > 100 || p.group() == "trusted" && len(newImages) > integer(policy["limit"]) {
			fail(invalid(str(policy["tooMany"])))
		}
		for _, f := range newImages {
			if f.Size > int64(integer(policy["bytes"])) {
				fail(invalid(str(policy["tooLarge"])))
			}
			p.processImage(func() {
				m.add = append(m.add, m.storeImage(f, integer(policy["bytes"]), truth(input["compress_subscription_image"])))
			})
		}
		var logo []byte
		if raw := trimmed(input["logo-url"]); raw != "" {
			logo = p.logoBytes(raw)
		} else if files := p.fileList("logo"); len(files) > 0 {
			logo = readUpload(files[0], 8<<20)
		}
		if len(logo) > 0 {
			p.processImage(func() {
				for k, v := range m.storeLogo(logo, truth(p.settings["remove_background"])) {
					m.sub[k] = v
				}
			})
		}
	}
	complete = true
	return
}
func (m *mediaChanges) cloneImage(p *page, src row) row {
	target := omit(src, "id", "created_at")
	copies := map[string]string{}
	for _, k := range mediaPaths {
		name := filled(src[k], str(src["path"]))
		if copies[name] == "" {
			f, e := p.app.openMedia(name)
			fail(e)
			defer f.Close()
			copies[name] = logoFolder + m.put("subscription-media", path.Ext(name), f)
		}
		target[k] = copies[name]
	}
	target["file_name"] = path.Base(str(target["path"]))
	return target
}
func (m *mediaChanges) apply(p *page, u *unit, id, src int) {
	if len(m.sub) > 0 {
		u.save("subscriptions", id, m.sub)
	}
	if src != 0 {
		for _, image := range u.rows("SELECT * FROM subscription_uploaded_images WHERE subscription_id=? AND user_id=? ORDER BY sort_order,id", src, u.uid) {
			m.add = append(m.add, m.cloneImage(p, image))
		}
	}
	remove := splitField(p.rowIn["remove_uploaded_image_ids"])
	order := splitField(p.rowIn["detail_image_order"])
	if len(remove)+len(m.add)+len(order) == 0 {
		return
	}
	for _, raw := range remove {
		old := u.must("image", "SELECT * FROM subscription_uploaded_images WHERE id=? AND user_id=? AND subscription_id=?", asID(raw), u.uid, id)
		m.remove = append(m.remove, old)
		u.exec("DELETE FROM subscription_uploaded_images WHERE id=? AND user_id=? AND subscription_id=?", old["id"], u.uid, id)
	}
	existing := u.rows("SELECT id,upload_sequence FROM subscription_uploaded_images WHERE subscription_id=? AND user_id=? ORDER BY sort_order,id", id, u.uid)
	if len(m.add) > 0 && p.group() != "admin" && (p.group() == "free" || len(existing)+len(m.add) > integer(p.mediaPolicy()["limit"])) {
		fail(invalid(str(p.mediaPolicy()["tooMany"])))
	}
	maxSeq := 0
	prior := []int{}
	fresh := []int{}
	for _, r := range existing {
		prior = append(prior, integer(r["id"]))
		maxSeq = max(maxSeq, integer(r["upload_sequence"]))
	}
	for i, photo := range m.add {
		photo["user_id"] = u.uid
		photo["subscription_id"] = id
		photo["upload_sequence"] = maxSeq + i + 1
		photo["sort_order"] = len(existing) + i + 1
		fresh = append(fresh, u.insert("subscription_uploaded_images", photo))
	}
	ids := []int{}
	for _, token := range order {
		prefix, key, ok := strings.Cut(token, ":")
		if !ok {
			fail(invalid("Invalid image order."))
		}
		if prefix == "new" && len(fresh) > 0 {
			ids = append(ids, fresh[0])
			fresh = fresh[1:]
		} else if prefix == "existing" {
			found := slices.Index(prior, asID(key))
			if found < 0 {
				fail(conflict())
			}
			ids = append(ids, prior[found])
			prior = slices.Delete(prior, found, found+1)
		} else {
			fail(invalid("Unknown image."))
		}
	}
	u.reorderImages(id, append(append(ids, prior...), fresh...))
}
func (u *unit) reorderImages(id int, ids []int) {
	if len(ids) == 0 {
		return
	}
	if len(ids) > 5000 || integer(u.val("SELECT count(*) FROM subscription_uploaded_images WHERE user_id=? AND subscription_id=? AND id IN(SELECT value FROM json_each(?))", u.uid, id, jsonIDs(ids))) != len(ids) {
		fail(conflict())
	}
	u.exec("UPDATE subscription_uploaded_images AS img SET sort_order=seq.key+1 FROM json_each(?) AS seq WHERE img.user_id=? AND img.subscription_id=? AND img.id=seq.value", jsonIDs(ids), u.uid, id)
}
func (p *page) sortMedia() {
	p.privateGuard()
	p.write(func(u *unit) {
		id := asID(p.rowIn["subscriptionId"])
		ids := asIDs(p.rowIn["imageIds"])
		if integer(u.val("SELECT COUNT(*) FROM subscription_uploaded_images WHERE user_id=? AND subscription_id=?", u.uid, id)) != len(ids) {
			fail(conflict())
		}
		u.reorderImages(id, ids)
	})
	p.success(nil)
}
func bytesLabel(n int64) string {
	if n < 1 {
		return ""
	}
	if n < 1024 {
		return strconv.FormatInt(n, 10) + " B"
	}
	value := float64(n)
	for _, unit := range []string{"KB", "MB", "GB"} {
		value /= 1024
		if value < 1024 {
			return fmt.Sprintf("%.1f %s", value, unit)
		}
	}
	return ""
}
func (p *page) imageData(image row) row {
	r := imageData(image)
	variants := row{}
	for i, key := range []string{"original", "preview", "thumbnail"} {
		name := filled(image[mediaPaths[i]], str(image["path"]))
		n := int64(integer(image["file_size"]))
		if name != image["path"] || n <= 0 {
			if f, e := p.app.openMedia(name); e == nil {
				if st, e := f.Stat(); e == nil {
					n = st.Size()
				}
				f.Close()
			}
		}
		r[key+"_size_bytes"] = n
		r[key+"_size_label"] = bytesLabel(n)
		r[key+"_reused_original"] = name == image["path"]
		variants[key] = row{"bytes": n, "label": bytesLabel(n)}
	}
	r["variant_sizes"] = variants
	return r
}
func (p *page) serveImage() {
	p.privateGuard()
	var img row
	p.read(func(u *unit) {
		img = u.must("image", "SELECT i.* FROM subscription_uploaded_images i JOIN subscriptions s ON i.subscription_id=s.id AND s.user_id=i.user_id WHERE i.id=? AND i.user_id=?", asID(p.rowIn["id"]), u.uid)
	})
	rel := str(img["path"])
	switch p.rowIn["variant"] {
	case "thumbnail", "thumb":
		rel = filled(img["thumbnail_path"], rel)
	case "preview":
		rel = filled(img["preview_path"], rel)
	}
	f, e := p.app.openMedia(rel)
	if e != nil && rel != img["path"] {
		f, e = p.app.openMedia(str(img["path"]))
	}
	if e != nil {
		fail(missing("image"))
	}
	defer f.Close()
	info, e := f.Stat()
	fail(e)
	var head [512]byte
	n, _ := f.Read(head[:])
	content := http.DetectContentType(head[:n])
	if !info.Mode().IsRegular() || !slices.Contains([]string{"image/png", "image/jpeg", "image/webp", "image/gif"}, content) {
		fail(missing("image"))
	}
	_, e = f.Seek(0, 0)
	fail(e)
	name := safeFilename(str(img["original_name"]), path.Base(rel))
	dispo := "inline"
	if truth(p.rowIn["download"]) {
		dispo = "attachment"
	}
	p.w.Header().Set("Content-Type", content)
	p.w.Header().Set("Content-Disposition", mime.FormatMediaType(dispo, map[string]string{"filename": name}))
	p.w.Header().Set("Cross-Origin-Resource-Policy", "same-origin")
	p.w.Header().Set("Content-Security-Policy", "default-src 'none'; sandbox")
	p.charge("image_download", 1, info.Size())
	http.ServeContent(p.w, p.r, name, info.ModTime(), f)
}
func (p *page) exportImages() {
	p.exportGuard()
	if p.group() == "free" {
		fail(fault(403, "forbidden", "Image exports require trusted access."))
	}
	var images []row
	p.read(func(u *unit) {
		images = u.rows("SELECT i.* FROM subscription_uploaded_images i JOIN subscriptions s ON i.subscription_id=s.id AND s.user_id=i.user_id WHERE i.user_id=? ORDER BY i.subscription_id,i.sort_order,i.id", u.uid)
	})
	if len(images) == 0 {
		fail(missing("image"))
	}
	p.w.Header().Set("Content-Type", "application/zip")
	p.w.Header().Set("Content-Disposition", `attachment; filename="wallos-images-`+time.Now().Format("20060102")+`.zip"`)
	archive := zip.NewWriter(p.w)
	defer archive.Close()
	for _, img := range images {
		f, e := p.app.openMedia(str(img["path"]))
		if e != nil {
			continue
		}
		item := str(img["subscription_id"]) + "/" + str(img["id"]) + "-" + safeFilename(str(img["original_name"]), path.Base(str(img["path"])))
		dst, e := archive.CreateHeader(&zip.FileHeader{Name: item, Method: zip.Store})
		if e == nil {
			_, e = io.Copy(dst, f)
		}
		f.Close()
		if e != nil {
			return
		}
	}
}
