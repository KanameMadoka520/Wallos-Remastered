package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"slices"
	"strconv"
	"strings"
	"time"
)

// Rows are returned only to the local renderer. Fields on the public Agent
// and mobile APIs are selected separately by their respective presenters.
type row = map[string]any
type snapshot struct {
	ctx         context.Context
	tx          *sql.Tx
	q           request
	mainID      int64
	periodStart string
}
type filters struct {
	Page       int64  `json:"page"` // 0 all, -1 unassigned
	Members    []int  `json:"members"`
	Categories []int  `json:"categories"`
	Methods    []int  `json:"payments"`
	State      string `json:"state"`
	Renewal    string `json:"renewal"`
	Paid       string `json:"paid"`
	Sort       string `json:"sort"`
	Bottom     bool   `json:"bottom"`
}

func (f filters) valid() bool {
	if f.Page < -1 || len(f.Members)+len(f.Categories)+len(f.Methods) > 1000 {
		return false
	}
	return slices.Contains([]string{"", "1", "0"}, f.State) && slices.Contains([]string{"", "1", "0", "onetime"}, f.Renewal) && slices.Contains([]string{"", "paid", "unpaid"}, f.Paid)
}

func str(v any) string {
	switch x := v.(type) {
	case string:
		return x
	case nil:
		return ""
	case time.Time:
		return x.Format("2006-01-02 15:04:05")
	case []byte:
		return string(x)
	}
	return fmt.Sprint(v)
}
func number(v any) float64 {
	switch x := v.(type) {
	case float64:
		return x
	case int64:
		return float64(x)
	case int:
		return float64(x)
	case nil:
		return 0
	}
	n, _ := strconv.ParseFloat(str(v), 64)
	return n
}
func integer(v any) int {
	switch x := v.(type) {
	case bool:
		if x {
			return 1
		}
		return 0
	case int64:
		return int(x)
	case int:
		return x
	default:
		n, _ := strconv.Atoi(str(x))
		return n
	}
}
func jsonIDs(ids []int) string { b, _ := json.Marshal(ids); return string(b) }

func (s snapshot) scan(query string, args []any, visit func(row)) error {
	return scanRows(s.ctx, s.tx, query, args, visit)
}

func scanRows(ctx context.Context, q querier, query string, args []any, visit func(row)) error {
	rs, err := q.QueryContext(ctx, query, args...)
	if err != nil {
		return err
	}
	defer rs.Close()
	cols, err := rs.Columns()
	if err != nil {
		return err
	}
	data := make([]any, len(cols))
	dest := make([]any, len(cols))
	for i := range cols {
		dest[i] = &data[i]
	}
	for rs.Next() {
		if err := rs.Scan(dest...); err != nil {
			return err
		}
		v := make(row, len(cols))
		for i, key := range cols {
			switch x := data[i].(type) {
			case bool:
				if x {
					v[key] = 1
				} else {
					v[key] = 0
				}
			case time.Time:
				if key == "next_payment" || key == "start_date" || key == "cancellation_date" || key == "date" {
					v[key] = iso(x)
				} else {
					v[key] = str(x)
				}
			case []byte:
				v[key] = str(x)
			default:
				v[key] = x
			}
		}
		visit(v)
	}
	return rs.Err()
}

var sortColumns = map[string]string{
	"name": "name", "alphanumeric": "name", "id": "id DESC", "price": "price DESC",
	"next_payment": "next_payment", "category_id": "category_id", "payer_user_id": "payer_user_id",
	"payment_method_id": "payment_method_id", "inactive": "inactive", "renewal_type": "auto_renew",
}

// Every expression interpolated in SQL is a constant selected by this process.
// Even a large multi-select uses at most two parameters per relationship.
func (s snapshot) subscriptions(calendar bool) ([]row, []int, error) {
	return s.readSubscriptions(calendar, false)
}

// The ledger is keyed by the contractual due date. A payment made today for
// last month cannot pay this month's bill, even if it is the most recent row.
func paidForDue(table string) string {
	name := ident(table)
	return "EXISTS (SELECT 1 FROM subscription_payment_records pr WHERE pr.user_id=" + name + ".user_id AND pr.subscription_id=" + name + ".id AND pr.due_date=" + name + ".next_payment AND pr.status='paid')"
}
func (s snapshot) readSubscriptions(calendar, showPaid bool) ([]row, []int, error) {
	f := s.q.Filter
	// SQLite DATE affinity is text in Wallos. Preserve the exact civil date,
	// including historical empty values, without driver timestamp coercion.
	query := `SELECT s.id,s.name,s.logo,s.price,s.currency_id,
 CAST(s.next_payment AS TEXT) AS next_payment,s.cycle,s.frequency,s.notes,
 s.payment_method_id,s.payer_user_id,s.category_id,s.notify,s.url,s.inactive,
 s.notify_days_before,s.user_id,CAST(s.cancellation_date AS TEXT) AS cancellation_date,
 s.replacement_subscription_id,s.start_date,s.auto_renew,s.detail_image,
 s.detail_image_urls,s.sort_order,s.lifecycle_status,s.trashed_at,s.scheduled_delete_at,
 s.exclude_from_stats,s.manual_cycle_used_value_main,s.manual_cycle_used_value_cycle_start,
 s.subscription_page_id,s.logo_text_color,s.logo_variant,s.anchor_date`
	if showPaid {
		query += "," + paidForDue("s") + " AS due_paid"
	}
	query += " FROM subscriptions s WHERE user_id=? AND lifecycle_status='active'"
	args := []any{s.q.Account}
	if calendar {
		f.State = "0"
	}
	switch f.Page {
	case 0:
	case -1:
		query += " AND coalesce(s.subscription_page_id,0)=0"
	default:
		query += " AND s.subscription_page_id=?"
		args = append(args, f.Page)
	}
	for _, a := range []struct {
		ids                       []int
		scalar, link, column, ref string
	}{{f.Members, "payer_user_id", "subscription_payers", "payer_id", "household"},
		{f.Categories, "category_id", "subscription_categories", "category_id", "categories"},
		{f.Methods, "payment_method_id", "", "", ""}} {
		if len(a.ids) == 0 {
			continue
		}
		query += " AND (s." + a.scalar + " IN (SELECT value FROM json_each(?))"
		args = append(args, jsonIDs(a.ids))
		if a.link != "" {
			query += " OR EXISTS (SELECT 1 FROM " + a.link + " r JOIN " + a.ref + " ref ON ref.id=r." + a.column + " AND ref.user_id=s.user_id WHERE r.subscription_id=s.id AND r." + a.column + " IN (SELECT value FROM json_each(?)))"
			args = append(args, jsonIDs(a.ids))
		}
		query += ")"
	}
	if f.State != "" {
		query += " AND s.inactive=?"
		args = append(args, integer(f.State))
	}
	if f.Paid != "" {
		query += " AND " + paidForDue("s") + "=?"
		args = append(args, f.Paid == "paid")
	}
	switch f.Renewal {
	case "onetime":
		query += " AND s.cycle=5"
	case "0", "1":
		query += " AND s.auto_renew=? AND s.cycle!=5"
		args = append(args, integer(f.Renewal))
	}
	col := sortColumns[f.Sort]
	if col == "" {
		col = "sort_order"
	}
	order := []string{col}
	if col != "inactive" {
		if f.Bottom && !slices.Contains([]string{"category_id", "payer_user_id", "payment_method_id"}, col) {
			order = []string{"inactive", col}
		} else {
			order = append(order, "inactive")
		}
	}
	if col != "next_payment" && col != "sort_order" {
		order = append(order, "next_payment")
	}
	if calendar {
		order = []string{"sort_order"}
	}
	query += " ORDER BY " + strings.Join(append(order, "id"), ",")
	out, ids := []row{}, []int{}
	err := s.scan(query, args, func(v row) { out = append(out, v); ids = append(ids, integer(v["id"])) })
	return out, ids, err
}

func (s snapshot) relations(subs []row, ids string) error {
	for _, rel := range []struct{ list, scalar, link, column, ref string }{
		{"payer_ids", "payer_user_id", "subscription_payers", "payer_id", "household"},
		{"category_ids", "category_id", "subscription_categories", "category_id", "categories"},
	} {
		per := make(map[int][]int, len(subs))
		for _, sub := range subs {
			id := integer(sub["id"])
			per[id] = []int{}
			if primary := integer(sub[rel.scalar]); primary > 0 {
				per[id] = append(per[id], primary)
			}
		}
		query := "SELECT r.subscription_id,r." + rel.column + " AS ref_id FROM " + rel.link + " r " +
			"JOIN " + rel.ref + " ref ON ref.id=r." + rel.column + " AND ref.user_id=? " +
			"WHERE r.subscription_id IN (SELECT value FROM json_each(?)) ORDER BY r.subscription_id,r.position,ref_id"
		if err := s.scan(query, []any{s.q.Account, ids}, func(r row) {
			id, ref := integer(r["subscription_id"]), integer(r["ref_id"])
			if !slices.Contains(per[id], ref) {
				per[id] = append(per[id], ref)
			}
		}); err != nil {
			return err
		}
		for _, sub := range subs {
			sub[rel.list] = per[integer(sub["id"])]
		}
	}
	return nil
}

func (s snapshot) pricing(ids string) (map[int][]row, map[int]row, error) {
	rules, rates := map[int][]row{}, map[int]row{}
	err := s.scan("SELECT id,code,coalesce(rate,1) AS rate FROM currencies WHERE user_id=?", []any{s.q.Account}, func(r row) {
		rates[integer(r["id"])] = r
	})
	if err != nil {
		return nil, nil, err
	}
	err = s.scan(`SELECT * FROM subscription_price_rules WHERE user_id=? AND enabled=1
 AND subscription_id IN (SELECT value FROM json_each(?)) ORDER BY subscription_id,priority,id`, []any{s.q.Account, ids}, func(r row) {
		id := integer(r["subscription_id"])
		rules[id] = append(rules[id], r)
	})
	return rules, rates, err
}

type originalTotal struct {
	Available bool    `json:"available"`
	Amount    float64 `json:"amount"`
	Code      string  `json:"currency_code"`
	Mixed     bool    `json:"mixed_currency"`
}
type summary struct {
	Main        float64       `json:"main_amount"`
	Convertible bool          `json:"main_currency_conversion_available"`
	Original    originalTotal `json:"original_total"`
}

func paymentInfo(record row) (string, bool) {
	code := strings.ToUpper(strings.TrimSpace(str(record["currency_code_snapshot"])))
	main := strings.ToUpper(strings.TrimSpace(str(record["main_currency_code_snapshot"])))
	rate := number(record["fx_rate_to_main_snapshot"])
	return code, code == "" || main == "" || main == code || (rate > 0 && math.Abs(rate-1) > 0.000001)
}

type ledger struct {
	Recent  map[int][]row    `json:"payments"`
	Counts  map[int]int      `json:"counts"`
	Totals  map[int]float64  `json:"totals"`
	Summary map[int]*summary `json:"summaries"`
	Current map[int]row      `json:"current"`
}

func newLedger() ledger {
	return ledger{map[int][]row{}, map[int]int{}, map[int]float64{}, map[int]*summary{}, map[int]row{}}
}

// Fold the ledger in paid-at order. Retain at most six previews per card and
// the current cycle payment, which may be older than those six.
func (l ledger) add(r row, w window) {
	id := integer(r["subscription_id"])
	l.Counts[id]++
	code, convertible := paymentInfo(r)
	r["main_currency_conversion_available"] = convertible
	recent := l.Recent[id]
	if len(recent) == 6 {
		recent = recent[1:]
	}
	l.Recent[id] = append(recent, r)
	if str(r["status"]) != "paid" {
		return
	}
	if w.Available && str(r["due_date"]) == w.Start {
		l.Current[id] = r
	}
	if l.Summary[id] == nil {
		l.Summary[id] = &summary{Convertible: true}
	}
	total := l.Summary[id]
	total.Main += number(r["amount_main_snapshot"])
	total.Convertible = total.Convertible && convertible
	if code != "" {
		o := &total.Original
		if o.Code == "" {
			o.Code = code
		}
		o.Mixed = o.Mixed || o.Code != code
		o.Amount += number(r["amount_original"])
		o.Available = !o.Mixed
	}
}
func (l ledger) finish() {
	for _, records := range l.Recent {
		slices.Reverse(records)
	}
	for id, total := range l.Summary {
		total.Main = rounded(total.Main, 2)
		total.Original.Amount = rounded(total.Original.Amount, 2)
		l.Totals[id] = total.Main
	}
}

type listResult struct {
	Subscriptions []row          `json:"subscriptions"`
	Images        map[int][]row  `json:"images"`
	Rules         map[int][]row  `json:"rules"`
	Windows       map[int]window `json:"windows"`
	Effective     map[int]row    `json:"effective"`
	MainCode      string         `json:"main_code"`
	Undo          map[int]int    `json:"undo"`
	DuePaid       map[int]bool   `json:"due_paid"`
	ledger
}

func (s snapshot) list() (*listResult, error) {
	return s.listCards(nil)
}
func (s snapshot) listCards(selectWindow func([]row) []row) (*listResult, error) {
	subs, subIDs, err := s.subscriptions(false)
	if err != nil {
		return nil, err
	}
	ids := jsonIDs(subIDs)
	if err = s.relations(subs, ids); err != nil {
		return nil, err
	}
	if selectWindow != nil {
		subs = selectWindow(subs)
		if len(subs) != len(subIDs) {
			current := make([]int, len(subs))
			for i, r := range subs {
				current[i] = integer(r["id"])
			}
			ids = jsonIDs(current)
		}
	}
	rules, rates, err := s.pricing(ids)
	if err != nil {
		return nil, err
	}
	res := &listResult{Subscriptions: subs, Rules: rules, Images: map[int][]row{}, Windows: map[int]window{},
		MainCode: str(rates[int(s.mainID)]["code"]), Effective: map[int]row{}, Undo: map[int]int{}, DuePaid: map[int]bool{}, ledger: newLedger()}
	args := []any{s.q.Account, ids}
	today, _ := parseDate(s.q.Today)
	dues := make(map[int]string, len(subs))
	// Filtering, sorting or paging can change the position of every row.
	// Use the retained ID for the cycle window and ledger, never its old index.
	for _, r := range subs {
		id := integer(r["id"])
		dues[id] = str(r["next_payment"])
		sch := recurrence(r)
		w := sch.window(today)
		res.Windows[id] = w
		if w.Available {
			res.Effective[id] = priceAt(r, sch, rules[id], w.Start, rates)
		}
	}
	err = s.scan(`SELECT id, subscription_id, due_date, paid_at, amount_original, currency_code_snapshot,
 main_currency_code_snapshot, fx_rate_to_main_snapshot, amount_main_snapshot, payment_method_id, status, note, created_at
 FROM subscription_payment_records WHERE user_id=? AND subscription_id IN (SELECT value FROM json_each(?))
 ORDER BY subscription_id,paid_at,id`, args, func(r row) {
		id := integer(r["subscription_id"])
		res.add(r, res.Windows[id])
		if str(r["status"]) == "paid" && str(r["due_date"]) == dues[id] {
			res.DuePaid[id] = true
		}
	})
	if err != nil {
		return nil, err
	}
	res.finish()
	err = s.scan(`SELECT * FROM subscription_uploaded_images WHERE user_id=? AND subscription_id IN (SELECT value FROM json_each(?))
 ORDER BY subscription_id,sort_order,id`, args, func(r row) {
		id := integer(r["subscription_id"])
		res.Images[id] = append(res.Images[id], r)
	})
	if err != nil {
		return nil, err
	}
	err = s.scan(`SELECT subscription_id,max(payment_id) AS payment_id FROM subscription_paid_actions
 WHERE user_id=? AND subscription_id IN (SELECT value FROM json_each(?)) GROUP BY subscription_id`, args, func(r row) {
		res.Undo[integer(r["subscription_id"])] = integer(r["payment_id"])
	})
	return res, err
}

func (s snapshot) calendar() (row, error) {
	begin, ok := parseDate(s.q.Month + "-01")
	if !ok || s.q.Years < 1 || s.q.Years > 101 {
		return nil, errInvalid
	}
	return s.calendarRange(begin, begin.AddDate(0, 1, 0))
}
func (s snapshot) calendarRange(begin, end time.Time) (row, error) {
	subs, subIDs, err := s.subscriptions(true)
	if err != nil {
		return nil, err
	}
	ids := jsonIDs(subIDs)
	rules, rates, err := s.pricing(ids)
	if err != nil {
		return nil, err
	}
	paid := map[int]map[string]bool{}
	err = s.scan(`SELECT subscription_id,due_date FROM subscription_payment_records
 WHERE user_id=? AND status='paid' AND subscription_id IN (SELECT value FROM json_each(?)) AND due_date>=? AND due_date<?`,
		[]any{s.q.Account, ids, iso(begin), iso(end)}, func(r row) {
			id := integer(r["subscription_id"])
			if paid[id] == nil {
				paid[id] = map[string]bool{}
			}
			paid[id][str(r["due_date"])] = true
		})
	if err != nil {
		return nil, err
	}
	dates := map[int][]string{}
	prices := map[int]map[string]row{}
	for i, sub := range subs {
		id := subIDs[i]
		sch := recurrence(sub)
		dates[id] = sch.dates(begin, end, s.q.Years)
		prices[id] = map[string]row{}
		for _, date := range dates[id] {
			prices[id][date] = priceAt(sub, sch, rules[id], date, rates)
		}
	}
	return row{"subscriptions": subs, "paid": paid, "dates": dates, "prices": prices}, nil
}

type request struct {
	PeriodEnd string  `json:"period_end"`
	Account   int64   `json:"account"`
	Version   string  `json:"version"`
	Today     string  `json:"today"`
	Filter    filters `json:"filter"`
	Month     string  `json:"month"`
	Years     int     `json:"years"`
}

var errInvalid = errors.New("invalid request")
var errSession = errors.New("session invalid")

func (d *database) snapshot(ctx context.Context, route string, q request) (any, error) {
	if q.Account <= 0 || len(q.Version) != 32 || !validDate(q.Today) || !q.Filter.valid() {
		return nil, errInvalid
	}
	db := d.read
	tx, err := db.BeginTx(ctx, &sql.TxOptions{ReadOnly: true})
	if err != nil {
		return nil, err
	}
	defer tx.Rollback()
	var mainID int64
	err = tx.QueryRowContext(ctx, `SELECT main_currency FROM user
 WHERE id=? AND session_version=? AND coalesce(account_status,'active')='active'`, q.Account, q.Version).Scan(&mainID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil, errSession
	}
	if err != nil {
		return nil, err
	}
	snap := snapshot{ctx: ctx, tx: tx, q: q, mainID: mainID}
	switch route {
	case "/v1/analytics":
		return snap.analytics()
	case "/v1/list":
		return snap.list()
	case "/v1/calendar":
		return snap.calendar()
	default:
		return nil, errInvalid
	}
}
