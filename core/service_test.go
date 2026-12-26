package main

import (
	"context"
	"net/http"
	"strings"
	"testing"
)

func TestExchangeParsers(t *testing.T) {
	for _, test := range []struct {
		provider int
		input    string
		rate     float64
	}{
		{0, `{"success":true,"base":"EUR","rates":{"CNY":8,"USD":2}}`, 4},
		{1, `{"success":true,"rates":{"USD":2,"CNY":4.5}}`, 2.25},
		{2, `[{"base":"EUR","quote":"CNY","rate":42},{"base":"USD","quote":"CNY","rate":7.5},{"quote":"BTC","rate":0}]`, 7.5},
		{3, `{"result":"success","base_code":"USD","rates":{"CNY":7.7,"ILS":-1}}`, 7.7},
		{2, `[{"base":"EUR","quote":"CNY","rate":123},{"rate":0}]`, 0},
		{3, `{"result":"error","rates":{"CNY":1}}`, 0}, {3, `{}`, 0}, {0, `{"success":true,"rates":{"GBP":1}}`, 0}, {0, `{"success":false}`, 0},
	} {
		hdr := http.Header{}
		hdr.Set("x-ratelimit-limit-month", "100")
		hdr.Set("x-ratelimit-remaining-month", "80")
		q, e := readRates(test.provider, "USD", []byte(test.input), hdr)
		if test.rate == 0 {
			if e == nil {
				t.Errorf("%d: invalid quote accepted", test.provider)
			}
			continue
		}
		if e != nil || q.values["CNY"] != test.rate || q.values["USD"] != 1 {
			t.Errorf("%d: %v %v", test.provider, q, e)
		}
		if test.provider == 1 && integer(q.usage["used"]) != 20 {
			t.Error("wrong quota")
		}
	}
}
func TestExchangeTransaction(t *testing.T) {
	db := freshDB(t)
	seedAccounts(t, db)
	ctx := t.Context()
	verify := func(write bool, fn func(u *unit)) {
		t.Helper()
		if e := db.with(ctx, 1, write, fn); e != nil {
			t.Fatal(e)
		}
	}
	var initial row
	verify(false, func(u *unit) { initial = u.exchangeState() })
	q := rateQuote{values: map[string]float64{"USD": 2, "CNY": 10, "EUR": 1, "GBP": 2}}
	verify(true, func(u *unit) {
		u.exec("CREATE TRIGGER reject_rate BEFORE UPDATE ON currencies WHEN NEW.id=102 BEGIN SELECT RAISE(ABORT,'reject'); END")
	})
	if e := db.with(ctx, 1, true, func(u *unit) { u.applyRates(initial, q) }); e == nil {
		t.Fatal("expected transaction rollback")
	}
	verify(true, func(u *unit) {
		u.exec("DROP TRIGGER reject_rate")
		if u.ownedSetting("last_exchange_update") != nil || number(u.owned("currencies", 101)["rate"]) != 1.1 {
			t.Error("partial update")
		}
		u.applyRates(initial, q)
		if number(u.owned("currencies", 101)["rate"]) != 2 || u.ownedSetting("last_exchange_update")["date"] != iso(u.now) {
			t.Error("rates not applied")
		}
		u.rebaseCurrency(101)
		if number(u.owned("currencies", 102)["rate"]) != 5 || number(u.owned("currencies", 101)["rate"]) != 1 || number(u.owned("currencies", 100)["rate"]) != 0.5 {
			t.Error("incorrect rebasing")
		}
		if number(u.val("SELECT rate FROM currencies WHERE id=200")) != 1 {
			t.Error("cross-account rate change")
		}
	})
	if e := db.with(ctx, 1, true, func(u *unit) { u.applyRates(initial, q) }); explain(e).Status != 409 {
		t.Fatal("stale quote accepted")
	}
}
func TestChannels(t *testing.T) {
	shared := row{"ntfy_server": "https://instance.invalid", "ntfy_headers": "Authorization: secret"}
	if resolveNotice("ntfy", row{"host": "https://user.invalid"}, shared)["headers"] != nil {
		t.Error("mixed destinations")
	}
	if resolveNotice("ntfy", row{"ignore_ssl": 1}, shared)["ignore_ssl"] != 0 {
		t.Error("inherited credentials require verification")
	}
	for _, in := range []string{"Authorization: Bearer abc\r\nPriority: 3", `["Authorization: Bearer abc","Priority: 3"]`, `{"Authorization":"Bearer abc","Priority":3}`} {
		hdr, ok := customHeaders(in)
		if !ok || hdr.Get("Authorization") != "Bearer abc" || hdr.Get("Priority") != "3" {
			t.Error("legacy header format rejected")
		}
	}
	for _, raw := range []string{"Host: private", "Proxy-Authorization: secret", "Transfer-Encoding: xyz", `{"Authorization":"secret\r\nInjected: test"}`} {
		if _, ok := customHeaders(raw); ok {
			t.Error("invalid header accepted")
		}
	}
	old := row{"url": "https://first.invalid", "token": "secret", "ignore_ssl": 0}
	if e := capture(func() { noticeInput("gotify", row{"gotify_url": "https://second.invalid", "token": ""}, old) }); e == nil {
		t.Fatal("retained token for another destination")
	}
	if noticeInput("gotify", row{"gotify_url": old["url"], "token": ""}, old)["token"] != "secret" {
		t.Fatal("token lost on unchanged destination")
	}
	if noticeInput("gotify", row{"clear_token": true}, old)["token"] != "" {
		t.Error("explicit credential reset failed")
	}
	payload := renderWebhook(`{"name":"{{subscription_name}}","notes":"{{subscription_notes}}"}`, row{"subscription_name": "A \"quoted\" string", "subscription_notes": "a\nb {{subscription_name}}"})
	v, e := readJSON([]byte(payload))
	if e != nil || obj(v)["notes"] != "a\nb {{subscription_name}}" {
		t.Error("placeholder text reinterpreted")
	}
	for _, addr := range []string{"127.0.0.1:2525", "[::1]:2525", "169.254.169.254:2525"} {
		if _, e := (destinations{}).dial(context.Background(), "tcp", addr); e != denied {
			t.Error("local address was not refused")
		}
	}
}
func TestNotificationDB(t *testing.T) {
	db := freshDB(t)
	seedAccounts(t, db)
	e := db.with(t.Context(), 1, true, func(u *unit) {
		for _, kind := range noticeKinds {
			data := row{"enabled": 0}
			if kind != "push" {
				data = noticeInput(kind, data, nil)
			}
			u.updateSetting(kind+"_notifications", data)
		}
		k := u.vapid()
		if len(str(k["public_key"])) != 87 || len(vapidSecret(k)) != 43 || vapidSecret(k) != vapidSecret(u.vapid()) {
			t.Error("VAPID round trip")
		}
		if strings.Contains(compact(u.ownedSetting("ntfy_notifications")), "private_key") {
			t.Error("private key leak")
		}
		u.eraseAccount(2)
		if u.val("SELECT id FROM user WHERE id=2") != nil || u.val("SELECT id FROM user WHERE id=1") == nil {
			t.Error("account deletion scope")
		}
	})
	if e != nil {
		t.Fatal(e)
	}
}

func TestSemimonthly(t *testing.T) {
	for _, c := range []struct {
		today, anchor, start, end string
		day                       int
	}{
		{"2024-02-29", "2024-01-30", "2024-02-29", "2024-03-29", 31},
		{"2026-02-27", "2026-01-31", "2026-01-31", "2026-02-27", 30},
		{"2026-02-28", "2026-01-31", "2026-02-28", "2026-03-14", 15},
		{"2026-01-02", "2026-01-05", "2025-12-20", "2026-01-04", 20},
		{"2026-12-31", "2026-12-01", "2026-12-16", "2026-12-31", 16},
	} {
		first, last := period(date(c.today), row{"budget_period_type": "semimonthly", "budget_period_anchor_date": c.anchor, "budget_period_second_day": c.day})
		if iso(first) != c.start || iso(last) != c.end {
			t.Errorf("%s got %s to %s", c.today, iso(first), iso(last))
		}
	}
}
func TestImportedAnchor(t *testing.T) {
	s := recurrence(row{"anchor_date": "2025-01-31", "next_payment": "2026-02-28", "frequency": 1, "cycle": 3})
	dates := s.dates(date("2026-02-01"), date("2026-04-01"), 1)
	if strings.Join(dates, ",") != "2026-02-28,2026-03-31" {
		t.Fatal(dates)
	}
}
