package main

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"html"
	"maps"
	"net/url"
	"regexp"
	"slices"
	"strings"
	"time"
)

func randomHex(bytes int) string {
	b := make([]byte, bytes)
	rand.Read(b)
	return hex.EncodeToString(b)
}
func hashText(s string) string { sum := sha256.Sum256([]byte(s)); return hex.EncodeToString(sum[:]) }
func same(a, b string) bool    { return subtle.ConstantTimeCompare([]byte(a), []byte(b)) == 1 }
func compact(v any) string {
	b, e := json.Marshal(v)
	if e != nil {
		panic(e)
	}
	return string(b)
}
func trimmed(v any) string { return strings.TrimSpace(str(v)) }
func stored(v any) string {
	return strings.NewReplacer("&", "&amp;", "<", "&lt;", ">", "&gt;", "\"", "&quot;", "'", "&#039;").Replace(trimmed(v))
}
func decoded(v any) string { return html.UnescapeString(str(v)) }
func filled(v any, def string) string {
	if trimmed(v) == "" {
		return def
	}
	return str(v)
}
func coalesce(a ...any) any {
	for _, v := range a {
		if v != nil {
			return v
		}
	}
	return nil
}
func idValue(v any) any {
	if i := integer(v); i > 0 {
		return i
	}
	return nil
}
func pick(r row, keys ...string) row {
	res := row{}
	for _, k := range keys {
		if v, ok := r[k]; ok {
			res[k] = v
		}
	}
	return res
}
func omit(r row, keys ...string) row {
	res := maps.Clone(r)
	for _, k := range keys {
		delete(res, k)
	}
	return res
}
func merge(rows ...row) row {
	res := row{}
	for _, r := range rows {
		maps.Copy(res, r)
	}
	return res
}
func obj(v any) row { r, _ := v.(row); return r }
func array(v any) []any {
	switch a := v.(type) {
	case []any:
		return a
	case []int:
		res := make([]any, len(a))
		for i, n := range a {
			res[i] = n
		}
		return res
	case []row:
		res := make([]any, len(a))
		for i, n := range a {
			res[i] = n
		}
		return res
	}
	return nil
}
func ints(v any) []int {
	r := []int{}
	for _, x := range array(v) {
		r = append(r, integer(x))
	}
	return r
}
func zone(name string) *time.Location {
	if name != "" {
		if loc, e := time.LoadLocation(name); e == nil {
			return loc
		}
	}
	return time.UTC
}
func webURL(raw string) bool {
	u, e := url.Parse(raw)
	return e == nil && (u.Scheme == "http" || u.Scheme == "https") && u.Hostname() != "" && u.User == nil && !strings.ContainsAny(raw, " \t\r\n\\")
}

type problem struct {
	Code    string `json:"code"`
	Message string `json:"message"`
	Status  int    `json:"-"`
}

func (p *problem) Error() string                      { return p.Message }
func fault(status int, code, message string) *problem { return &problem{code, message, status} }
func invalid(message string) *problem                 { return fault(400, "invalid_arguments", message) }
func missing(what string) *problem {
	return fault(404, "not_found", what+" not found in this account.")
}
func conflict() *problem {
	return fault(409, "conflict", "The object changed. Read it again and reconsider the requested edit.")
}
func confirm(id int, check any) {
	if id < 1 || id != integer(check) {
		fail(fault(400, "confirmation_mismatch", "Confirm the exact target id."))
	}
}

// A unit owns a single transaction. Only the private rollback signal is caught
// at its boundary. SQL errors and unmet preconditions both abort the whole unit,
// including any dependent changes, before a response can be written.
type rollback struct{ cause error }

func fail(e error) {
	if e != nil {
		panic(rollback{e})
	}
}
func capture(fn func()) (err error) {
	defer func() {
		if v := recover(); v != nil {
			if b, ok := v.(rollback); ok {
				err = b.cause
			} else {
				panic(v)
			}
		}
	}()
	fn()
	return nil
}

type unit struct {
	ctx context.Context
	tx  *sql.Tx
	uid int
	now time.Time
}

func (d *database) with(ctx context.Context, uid int, write bool, fn func(*unit)) error {
	conn := d.read
	if write {
		conn = d.write
	}
	return transaction(ctx, conn, func(tx *sql.Tx) error {
		u := &unit{ctx: ctx, tx: tx, uid: uid, now: time.Now().UTC()}
		return capture(func() { fn(u) })
	})
}
func (u *unit) localize() {
	r := u.one("SELECT user_timezone FROM settings WHERE user_id=? ORDER BY rowid LIMIT 1", u.uid)
	u.now = u.now.In(zone(str(r["user_timezone"])))
}
func (u *unit) rows(q string, args ...any) []row {
	v, e := rowsOf(u.ctx, u.tx, q, args...)
	fail(e)
	return v
}
func (u *unit) one(q string, args ...any) row {
	v, e := first(u.ctx, u.tx, q, args...)
	if errors.Is(e, sql.ErrNoRows) {
		return nil
	}
	fail(e)
	return v
}
func (u *unit) must(label, q string, args ...any) row {
	r := u.one(q, args...)
	if r == nil {
		fail(missing(label))
	}
	return r
}
func (u *unit) val(q string, args ...any) any {
	var v any
	e := u.tx.QueryRowContext(u.ctx, q, args...).Scan(&v)
	if errors.Is(e, sql.ErrNoRows) {
		return nil
	}
	fail(e)
	return v
}
func (u *unit) exec(q string, args ...any) sql.Result {
	res, e := u.tx.ExecContext(u.ctx, q, args...)
	fail(e)
	return res
}

var identPattern = regexp.MustCompile("^[a-zA-Z_][a-zA-Z0-9_]*$")

func ident(name string) string {
	if !identPattern.MatchString(name) {
		panic("invalid internal identifier")
	}
	return "\"" + name + "\""
}

// All column and table identifiers must come from the server's schema or an
// explicit allowlist at the call site. Values are always bound separately.
func (u *unit) insert(table string, r row) int {
	fields := slices.Sorted(maps.Keys(r))
	args := []any{}
	for i, k := range fields {
		args = append(args, r[k])
		fields[i] = ident(k)
	}
	id, e := u.exec("INSERT INTO "+ident(table)+" ("+strings.Join(fields, ",")+") VALUES ("+placeholders(len(fields))+")", args...).LastInsertId()
	fail(e)
	return int(id)
}
func (u *unit) edit(table string, r row, where string, bind ...any) int {
	if len(r) == 0 {
		fail(invalid("At least one field is required."))
	}
	cols := slices.Sorted(maps.Keys(r))
	args := []any{}
	for i, k := range cols {
		args = append(args, r[k])
		cols[i] = ident(k) + "=?"
	}
	n, e := u.exec("UPDATE "+ident(table)+" SET "+strings.Join(cols, ",")+" WHERE "+where, append(args, bind...)...).RowsAffected()
	fail(e)
	return int(n)
}
func (u *unit) save(table string, id int, r row) int {
	if len(r) == 0 {
		fail(invalid("At least one field is required."))
	}
	if id == 0 {
		return u.insert(table, merge(r, row{"user_id": u.uid}))
	}
	if u.edit(table, r, "id=? AND user_id=?", id, u.uid) != 1 {
		fail(missing("Record"))
	}
	return id
}
func (u *unit) owned(table string, id int) row {
	return u.must("Record", fmt.Sprintf("SELECT * FROM %s WHERE id=? AND user_id=?", ident(table)), id, u.uid)
}
