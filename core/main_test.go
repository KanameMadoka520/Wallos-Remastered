package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"errors"
	"net/http/httptest"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"
	"time"
)

func date(s string) time.Time {
	d, ok := parseDate(s)
	if !ok {
		panic("bad test date")
	}
	return d
}

func TestCivilCalendar(t *testing.T) {
	for _, c := range []struct {
		name, start, due, month string
		cycle, freq             int
		want                    []string
	}{
		{"short month", "2026-01-31", "2026-02-28", "2026-03", 3, 1, []string{"2026-03-31"}},
		{"off schedule", "2026-01-30", "2026-02-19", "2026-03", 3, 1, []string{"2026-03-19"}},
		{"end after leap day", "2024-02-29", "2027-02-28", "2028-02", 4, 1, []string{"2028-02-29"}},
		{"historical", "2026-05-11", "2027-01-11", "2026-11", 3, 1, []string{"2026-11-11"}},
		{"no before start", "", "2026-05-01", "2026-04", 3, 1, nil},
		{"one time", "2026-02-11", "2026-03-01", "2026-03", 5, 0, []string{"2026-03-01"}},
		{"one time expired", "2026-02-11", "2026-03-01", "2026-04", 5, 1, nil},
		{"bad interval", "2026-02-11", "2026-03-01", "2026-03", 2, 0, nil},
		{"weekly", "2026-01-01", "2026-02-26", "2026-02", 2, 1, []string{"2026-02-05", "2026-02-12", "2026-02-19", "2026-02-26"}},
		{"spaced", "2026-01-31", "2026-03-31", "2026-02", 3, 2, nil},
	} {
		t.Run(c.name, func(t *testing.T) {
			s := recurrence(row{"start_date": c.start, "next_payment": c.due, "cycle": c.cycle, "frequency": c.freq})
			begin := date(c.month + "-01")
			if got := s.dates(begin, begin.AddDate(0, 1, 0), 3); !slices.Equal(got, c.want) {
				t.Fatalf("dates %v want %v", got, c.want)
			}
		})
	}
	daily := recurrence(row{"cycle": 1, "frequency": 1, "start_date": "1911-01-01", "next_payment": "2077-01-01"})
	if len(daily.dates(date("2024-02-01"), date("2024-03-01"), 1)) != 29 {
		t.Fatal("distant daily sequence lost dates")
	}
	sub := row{"cycle": 3, "frequency": 1, "start_date": "2026-01-31", "next_payment": "2026-02-28"}
	s := recurrence(sub)
	w := s.window(date("2026-02-14"))
	if w.Progress != 50 || w.Total != 28 || w.Remaining != 14 || w.Start != "2026-01-31" {
		t.Fatal(w)
	}
	for _, auto := range []bool{true, false} {
		got := s.forecast(date("2026-01-01"), date("2026-05-01"), auto)
		want := []string{"2026-02-28", "2026-03-31", "2026-04-30"}
		if !auto {
			want = want[:1]
		}
		if !slices.Equal(got, want) {
			t.Fatalf("forecast %v want %v", got, want)
		}
	}
}

func TestLedger(t *testing.T) {
	l := newLedger()
	for i := 1; i <= 11; i++ {
		record := row{"subscription_id": 7, "id": i, "due_date": "2026-01-10", "status": "paid", "amount_main_snapshot": 1.25, "currency_code_snapshot": "eur", "amount_original": 1.25}
		if i == 1 {
			record["due_date"] = "2026-01-01"
		}
		if i == 2 {
			record["currency_code_snapshot"] = "usd"
			record["main_currency_code_snapshot"] = "EUR"
			record["fx_rate_to_main_snapshot"] = 1
		}
		if i == 11 {
			record["status"] = "refund"
		}
		l.add(record, window{Available: true, Start: "2026-01-01"})
	}
	l.finish()
	if l.Totals[7] != 12.5 || l.Counts[7] != 11 || l.Summary[7].Convertible || !l.Summary[7].Original.Mixed ||
		len(l.Recent[7]) != 6 || l.Recent[7][0]["id"] != 11 || l.Current[7]["id"] != 1 {
		t.Fatalf("ledger %+v", l)
	}
}

const testVersion = "aabbccddaabbccddaabbccddaabbccdd"

func fixture(t *testing.T, path string) {
	t.Helper()
	schema, err := os.ReadFile("../tests/fixtures/agent_schema.sql")
	if err != nil {
		t.Fatal(err)
	}
	db, err := sql.Open("sqlite", path)
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	_, err = db.Exec(string(schema) + `
 ALTER TABLE user ADD COLUMN session_version TEXT;
 CREATE TABLE subscription_categories(subscription_id INTEGER,category_id INTEGER,position INTEGER);
 CREATE TABLE subscription_payers(subscription_id INTEGER,payer_id INTEGER,position INTEGER);
 CREATE TABLE subscription_uploaded_images(id INTEGER PRIMARY KEY,user_id INTEGER,subscription_id INTEGER,sort_order INTEGER);
 CREATE TABLE subscription_paid_actions(payment_id INTEGER PRIMARY KEY,user_id INTEGER,subscription_id INTEGER);
 INSERT INTO user(id,username,email,password,main_currency,session_version) VALUES(1,'sample','a','test',1,'` + testVersion + `'),(2,'other','b','test',2,'` + testVersion + `');
 INSERT INTO currencies(id,name,code,symbol,rate,user_id) VALUES(1,'Unit','USD','$','1',1),(2,'Other','EUR','€','2',2);
 INSERT INTO categories(id,name,user_id) VALUES (10,'1',1),(11,'2',1),(12,'3',2);
 INSERT INTO household(id,name,user_id) VALUES (20,'A',1),(21,'B',1),(22,'C',2);
 INSERT INTO subscriptions(id,name,price,currency_id,next_payment,start_date,cycle,frequency,user_id,payer_user_id,category_id,auto_renew,lifecycle_status) VALUES
 (1,'Month end',100,1,'2026-02-28','2026-01-31',3,1,1,20,10,1,'active'),
 (2,'Not visible',1,2,'2026-02-28','2026-01-31',3,1,2,22,12,1,'active'),
 (3,'Trashed',1,1,'2026-02-28','2026-01-31',3,1,1,20,10,1,'trashed');
 INSERT INTO subscription_categories VALUES (1,10,1),(1,11,2),(1,12,3);
 INSERT INTO subscription_payers VALUES (1,21,0),(1,20,1),(1,22,2);
 INSERT INTO subscription_price_rules(subscription_id,user_id,rule_type,price,currency_id,max_cycles,priority)
 VALUES(1,1,'first_n_cycles',60,1,3,1),(1,2,'first_n_cycles',40,2,3,0);
 INSERT INTO subscription_uploaded_images VALUES(1,1,1,1),(2,2,1,1);
 INSERT INTO subscription_payment_records(id,user_id,subscription_id,due_date,paid_at,amount_original,currency_id,currency_code_snapshot,main_currency_code_snapshot,amount_main_snapshot)
 VALUES(1,1,1,'2026-02-28','2026-02-14',60,1,'USD','USD',60),(2,2,1,'2026-03-31','2026-02-15',5,2,'EUR','EUR',5);`)
	if err != nil {
		t.Fatal(err)
	}
}

func TestSnapshots(t *testing.T) {
	path := filepath.Join(t.TempDir(), "example.db")
	fixture(t, path)
	svc := server{path, make(chan struct{}, 2)}
	ctx := context.Background()
	q := request{Account: 1, Version: testVersion, Today: "2026-02-14", Month: "2026-02", Years: 1, PeriodEnd: "2026-02-28", Filter: filters{Members: []int{21}, Categories: []int{11}}}
	value, err := svc.read(ctx, "/v1/list", q)
	if err != nil {
		t.Fatal(err)
	}
	got := value.(*listResult)
	if len(got.Subscriptions) != 1 || len(got.Images[1]) != 1 || len(got.Rules[1]) != 1 || got.Totals[1] != 60 || got.Effective[1]["amount_main"] != 60.0 {
		t.Fatal("ownership, rules or ledger mismatch")
	}
	first := got.Subscriptions[0]
	if first["next_payment"] != "2026-02-28" || !slices.Equal(first["payer_ids"].([]int), []int{20, 21}) || !slices.Equal(first["category_ids"].([]int), []int{10, 11}) {
		t.Fatal(first)
	}
	value, err = svc.read(ctx, "/v1/calendar", q)
	if err != nil {
		t.Fatal(err)
	}
	cal := value.(row)
	if !cal["paid"].(map[int]map[string]bool)[1]["2026-02-28"] || len(cal["dates"].(map[int][]string)[1]) != 1 {
		t.Fatal("paid date/calendar missing")
	}
	value, err = svc.read(ctx, "/v1/analytics", q)
	if err != nil {
		t.Fatal(err)
	}
	stats := value.(row)
	if stats["period_amount"] != 0.0 || len(stats["actual"].([]row)) != 1 || stats["shares"].(map[int]float64)[1] != 0.25 || stats["projection"].(map[string]float64)["2026-03"] != 15 {
		t.Fatal(stats)
	}
	q.Filter.Members = []int{22}
	value, err = svc.read(ctx, "/v1/list", q)
	if err != nil || len(value.(*listResult).Subscriptions) != 0 {
		t.Fatal("foreign relationship matched")
	}
	q.Version = strings.Repeat("x", 32)
	if _, err = svc.read(ctx, "/v1/list", q); !errors.Is(err, errSession) {
		t.Fatalf("invalid session accepted: %v", err)
	}
	db, err := svc.open(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := db.Exec("UPDATE subscriptions SET name='changed'"); err == nil {
		t.Fatal("database must be read only")
	}
	db.Close()
	// A restored file must supersede every connection to the previous inode.
	replacement := path + ".restored"
	fixture(t, replacement)
	db, _ = sql.Open("sqlite", replacement)
	if _, err = db.Exec("UPDATE user SET account_status='trashed'"); err != nil {
		t.Fatal(err)
	}
	db.Close()
	if err = os.Rename(replacement, path); err != nil {
		t.Fatal(err)
	}
	q.Version = testVersion
	if _, err = svc.read(ctx, "/v1/list", q); !errors.Is(err, errSession) {
		t.Fatalf("restore reopened stale file: %v", err)
	}
}

func TestHTTPContract(t *testing.T) {
	path := filepath.Join(t.TempDir(), "example.db")
	fixture(t, path)
	svc := server{path, make(chan struct{}, 2)}
	data, _ := json.Marshal(request{Account: 1, Version: testVersion, Today: "2026-02-14"})
	for _, tc := range []struct {
		path, method, body string
		status             int
	}{
		{"/health", "GET", "", 200}, {"/v1/list", "POST", string(data), 200},
		{"/v1/list", "GET", "", 400}, {"/v1/list", "POST", "{}", 400}, {"/v1/list", "POST", string(data) + "{}", 400},
		{"/v1/list", "POST", strings.Repeat(" ", 33000) + string(data), 400},
		{"/v1/list", "POST", strings.Replace(string(data), testVersion, strings.Repeat("a", 32), 1), 403},
	} {
		r := httptest.NewRequest(tc.method, tc.path, strings.NewReader(tc.body))
		r.Header.Set("Content-Type", "application/json")
		w := httptest.NewRecorder()
		svc.ServeHTTP(w, r)
		if w.Code != tc.status || strings.Contains(w.Body.String(), testVersion) || strings.Contains(w.Body.String(), "Not visible") {
			t.Fatalf("%s %d expected %d", tc.path, w.Code, tc.status)
		}
	}
}
