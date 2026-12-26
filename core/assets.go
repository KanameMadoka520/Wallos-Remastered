package main

import (
	"bytes"
	"compress/gzip"
	"embed"
	"encoding/json"
	"io/fs"
	"mime"
	"net/http"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"time"
)

//go:embed i18n/*.json
var translations embed.FS
var languages map[string]map[string]string
var languageCache sync.Map

func init() {
	data, e := translations.ReadFile("i18n/languages.json")
	if e != nil {
		panic(e)
	}
	if e = json.Unmarshal(data, &languages); e != nil {
		panic(e)
	}
}
func dictionary(lang string) map[string]string {
	if languages[lang] == nil {
		lang = "en"
	}
	if words, ok := languageCache.Load(lang); ok {
		return words.(map[string]string)
	}
	raw, e := translations.ReadFile("i18n/" + lang + ".json")
	if e != nil {
		panic(e)
	}
	words := map[string]string{}
	if e = json.Unmarshal(raw, &words); e != nil {
		panic(e)
	}
	languageCache.Store(lang, words)
	return words
}
func tr(lang, key string, fallback ...string) string {
	if v, ok := dictionary(lang)[key]; ok && v != "" {
		return v
	}
	if len(fallback) > 0 && fallback[0] != "" {
		return fallback[0]
	}
	if v, ok := dictionary("en")[key]; ok {
		return v
	}
	return strings.ReplaceAll(key, "_", " ")
}
func (p *page) t(key string, fallback ...string) string { return tr(p.lang, key, fallback...) }
func normalizeLang(v string) string {
	v = strings.ToLower(strings.ReplaceAll(v, "-", "_"))
	if v == "ja" {
		return "jp"
	}
	if languages[v] == nil {
		return ""
	}
	return v
}
func (p *page) language() {
	p.lang = "zh_cn"
	if id := normalizeLang(p.cookie("language")); id != "" {
		p.lang = id
	}
	if id := normalizeLang(str(p.user["language"])); id != "" {
		p.lang = id
	}
	if id := normalizeLang(p.r.URL.Query().Get("set_language")); id != "" {
		p.lang = id
		p.setCookie("language", id, 365*86400, false)
	}
}

type assetFile struct {
	data, zipped []byte
	tag, mime    string
	mtime        time.Time
}

var publicPath = regexp.MustCompile(`^(?:(?:styles|scripts|webfonts)/[a-zA-Z0-9_./-]+\.(?:css|js|mjs|woff2?|ttf|otf)|images/wallossolid(?:white)?\.png|images/(?:icon|siteicons|siteimages|avatars|screenshots|uploads/icons)/[^\\]+\.(?:avif|gif|ico|jpe?g|png|svg|webp)|service-worker\.js|robots\.txt)$`)
var logoPath = regexp.MustCompile(`^images/uploads/logos/(?:[A-Za-z0-9_-]+/)?[^/\\]+\.(?i:gif|ico|jpe?g|png|svg|webp|avif)$`)

func (app *application) prepareAssets() error {
	app.files = map[string]assetFile{}
	for _, dir := range []string{"scripts", "styles", "webfonts", "images", "service-worker.js", "robots.txt"} {
		e := filepath.WalkDir(filepath.Join(app.root, dir), func(filename string, entry fs.DirEntry, err error) error {
			if os.IsNotExist(err) {
				return nil
			}
			if err != nil {
				return err
			}
			rel, _ := filepath.Rel(app.root, filename)
			rel = filepath.ToSlash(rel)
			if rel == "images/uploads/logos" {
				return filepath.SkipDir
			}
			if !entry.Type().IsRegular() || !publicPath.MatchString(rel) {
				return nil
			}
			info, e := entry.Info()
			if e != nil {
				return e
			}
			if info.Size() > 16<<20 {
				return nil
			}
			b, e := os.ReadFile(filename)
			if e != nil {
				return e
			}
			ext := path.Ext(rel)
			v := assetFile{data: b, tag: `W/"` + hashText(string(b))[:24] + `"`, mime: mime.TypeByExtension(ext), mtime: info.ModTime()}
			if ext == ".js" || ext == ".css" || ext == ".mjs" || ext == ".svg" {
				var buf bytes.Buffer
				gw, _ := gzip.NewWriterLevel(&buf, gzip.BestSpeed)
				_, _ = gw.Write(b)
				_ = gw.Close()
				if buf.Len() < len(b) {
					v.zipped = buf.Bytes()
				}
			}
			app.files["/"+rel] = v
			return nil
		})
		if e != nil {
			return e
		}
	}
	return nil
}
func wantsGzip(r *http.Request) bool {
	wildcard := false
	for _, line := range r.Header.Values("Accept-Encoding") {
		for part := range strings.SplitSeq(line, ",") {
			name, params, hasParams := strings.Cut(part, ";")
			enabled := true
			if hasParams {
				k, v, ok := strings.Cut(strings.TrimSpace(params), "=")
				q, e := strconv.ParseFloat(strings.TrimSpace(v), 64)
				enabled = ok && strings.EqualFold(strings.TrimSpace(k), "q") && e == nil && q > 0 && q <= 1
			}
			switch strings.ToLower(strings.TrimSpace(name)) {
			case "gzip":
				return enabled
			case "*":
				wildcard = enabled
			}
		}
	}
	return wildcard
}
func (app *application) asset(w http.ResponseWriter, r *http.Request) bool {
	file, ok := app.files[r.URL.Path]
	if ok {
		if r.Method != "GET" && r.Method != "HEAD" {
			http.Error(w, "Method not allowed", 405)
			return true
		}
		cache := "public, max-age=3600"
		if r.URL.Query().Get("v") != "" {
			cache = "public, max-age=31536000, immutable"
		}
		if r.URL.Path == "/service-worker.js" {
			cache = "no-cache, max-age=0, must-revalidate"
		}
		w.Header().Set("Cache-Control", cache)
		w.Header().Set("ETag", file.tag)
		w.Header().Set("Content-Type", file.mime)
		data := file.data
		if len(file.zipped) > 0 {
			w.Header().Set("Vary", "Accept-Encoding")
			if wantsGzip(r) {
				w.Header().Set("Content-Encoding", "gzip")
				data = file.zipped
			}
		}
		http.ServeContent(w, r, path.Base(r.URL.Path), file.mtime, bytes.NewReader(data))
		return true
	}
	rel := strings.TrimPrefix(r.URL.Path, "/")
	if strings.HasPrefix(rel, "images/uploads/logos/") {
		if r.Method != "GET" && r.Method != "HEAD" {
			w.Header().Set("Allow", "GET, HEAD")
			http.Error(w, "Method not allowed", http.StatusMethodNotAllowed)
			return true
		}
		if !logoPath.MatchString(rel) || strings.Contains(rel, "/subscription-media/") || strings.Contains(rel, "/.") || !fs.ValidPath(rel) {
			http.NotFound(w, r)
			return true
		}
		f, e := os.OpenInRoot(filepath.Join(app.root, "images/uploads/logos"), strings.TrimPrefix(rel, "images/uploads/logos/"))
		if e != nil {
			http.NotFound(w, r)
			return true
		}
		defer f.Close()
		fi, e := f.Stat()
		if e != nil || !fi.Mode().IsRegular() {
			http.NotFound(w, r)
			return true
		}
		w.Header().Set("Content-Security-Policy", "default-src 'none'; style-src 'unsafe-inline'; sandbox")
		w.Header().Set("Cache-Control", "private, max-age=3600")
		http.ServeContent(w, r, fi.Name(), fi.ModTime(), f)
		return true
	}
	return false
}
