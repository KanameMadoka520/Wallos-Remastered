package main

import (
	"encoding/json"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func transferFixture(t *testing.T, root string, d *database, uid int) *page {
	t.Helper()
	p := &page{app: &application{root: root, db: d}, ctx: t.Context(), now: time.Now(), uid: uid, api: true, lang: "en", r: httptest.NewRequest("POST", "/", nil), w: httptest.NewRecorder()}
	if e := d.with(p.ctx, uid, false, func(u *unit) {
		p.user = u.one("SELECT * FROM user WHERE id=?", uid)
		p.admin = u.one("SELECT * FROM admin LIMIT 1")
		p.settings = u.ownedSetting("settings")
	}); e != nil {
		t.Fatal(e)
	}
	return p
}
func portableCopy(t *testing.T, p *page) row {
	t.Helper()
	var doc row
	if e := capture(func() { p.read(func(u *unit) { doc = p.accountDocument(u, true) }) }); e != nil {
		t.Fatal(explain(e).Code, explain(e).Message)
	}
	b, e := json.Marshal(doc)
	if e != nil {
		t.Fatal(e)
	}
	if len(b) > accountDocumentLimit {
		t.Fatal("oversized account document")
	}
	parsed, e := readJSON(b)
	if e != nil {
		t.Fatal("invalid generated document")
	}
	return obj(parsed)
}
func TestTransfer(t *testing.T) {
	d := freshDB(t)
	_, agent := seedAccounts(t, d)
	root := t.TempDir()
	if e := os.MkdirAll(filepath.Join(root, logoFolder), 0700); e != nil {
		t.Fatal(e)
	}
	p := transferFixture(t, root, d, 1)
	p.write(func(u *unit) {
		id := u.saveSub(nil, omit(sampleSubscription(), "payment_method_id"))
		u.setRules(u.owned("subscriptions", id), []any{row{"rule_type": "first_n_cycles", "price": 3, "max_cycles": 1, "currency_id": 101}})
		u.savePayment(id, 0, row{"due_date": "2024-01-31", "paid_at": "2024-01-30", "amount_original": 3, "currency_id": 101}, false)
		u.save("total_yearly_cost", 0, row{"date": "2024-02-01", "cost": 314, "currency": "100"})
	})
	doc := portableCopy(t, p)
	if strings.Contains(compact(doc), str(agent["token"])) || strings.Contains(compact(doc), str(p.user["password"])) {
		t.Fatal("credential included")
	}
	var foreign, own string
	p.read(func(u *unit) { own = u.transferRevision(); u.uid = 2; foreign = u.transferRevision() })
	for _, key := range []string{"currency_id", "payment_method_id", "replacement_subscription_id", "category_ids", "payer_ids"} {
		sub := obj(array(doc["subscriptions"])[0])
		old := sub[key]
		sub[key] = 200
		if strings.HasSuffix(key, "_ids") {
			sub[key] = []int{200}
		}
		if e := capture(func() { p.replaceData(doc) }); e == nil {
			t.Fatal("accepted foreign " + key)
		}
		sub[key] = old
		p.read(func(u *unit) {
			if u.transferRevision() != own {
				t.Fatal("partial replacement")
			}
		})
	}
	if e := capture(func() { p.replaceData(doc) }); e != nil {
		t.Fatal(e)
	}
	p.read(func(u *unit) {
		for _, table := range []string{"subscriptions", "subscription_payment_records", "subscription_price_rules", "total_yearly_cost"} {
			if integer(u.val("SELECT count(*) FROM "+ident(table)+" WHERE user_id=1")) != 1 {
				t.Error("wrong row count", table)
			}
		}
		if decoded(u.val("SELECT name FROM subscriptions WHERE user_id=1")) != sampleSubscription()["name"] {
			t.Error("text lost")
		}
		if u.val("SELECT payment_method_id FROM subscriptions WHERE user_id=1") != nil {
			t.Error("empty payment method lost")
		}
		u.uid = 2
		if u.transferRevision() != foreign {
			t.Error("touched another account")
		}
	})
	if e := integrity(t.Context(), d.read); e != nil {
		t.Fatal(e)
	}
}

// An optional, offline verification for an operator-supplied snapshot. All
// migrations and replacements are performed inside a newly allocated test dir.
func TestOfflineRoundTrip(t *testing.T) {
	from := os.Getenv("WALLOS_TEST_OFFLINE_BACKUP")
	if from == "" {
		t.Skip("no snapshot")
	}
	root := t.TempDir()
	data, e := os.ReadFile(filepath.Join(from, "before.db"))
	if e != nil {
		t.Fatal("no snapshot DB")
	}
	path := filepath.Join(root, "test.db")
	if e = os.WriteFile(path, data, 0600); e != nil {
		t.Fatal(e)
	}
	if e = os.CopyFS(filepath.Join(root, logoFolder), os.DirFS(filepath.Join(from, "logos"))); e != nil {
		t.Fatal("copy media")
	}
	d, e := openDatabase(t.Context(), path, true)
	if e != nil {
		t.Fatal(e)
	}
	defer d.close()
	var accounts []row
	if e = d.with(t.Context(), 0, false, func(u *unit) { accounts = u.rows("SELECT id FROM user WHERE account_status='active' ORDER BY id") }); e != nil {
		t.Fatal(e)
	}
	for i, account := range accounts {
		t.Run("account-"+str(i+1), func(t *testing.T) {
			var e error
			p := transferFixture(t, root, d, integer(account["id"]))
			doc := portableCopy(t, p)
			var result row
			if e = capture(func() { result = p.replaceData(doc) }); e != nil {
				t.Fatal(explain(e).Code, explain(e).Message)
			}
			if e = integrity(t.Context(), d.read); e != nil {
				t.Fatal(e)
			}
			t.Log("verified counts", compact(result["added"]))
			after := portableCopy(t, p)
			for _, table := range append(transferTables, "cost_history") {
				if len(array(doc[table])) != len(array(after[table])) {
					t.Error("count changed", table)
				}
			}
			if len(obj(doc["images"])) != len(obj(after["images"])) {
				t.Error("missing images")
			}
			imageHashes := func(v row) map[string]int {
				result := map[string]int{}
				for _, data := range obj(v["images"]) {
					result[hashText(str(data))]++
				}
				return result
			}
			if compact(imageHashes(doc)) != compact(imageHashes(after)) {
				t.Error("media bytes changed")
			}
			for i, v := range array(doc["subscriptions"]) {
				first, second := obj(v), obj(array(after["subscriptions"])[i])
				for _, key := range []string{"name", "notes", "next_payment", "start_date", "price", "cycle", "frequency", "auto_renew", "notify", "inactive"} {
					if str(first[key]) != str(second[key]) {
						t.Errorf("changed subscription field %s", key)
					}
				}
				a, b := obj(first["remastered"]), obj(second["remastered"])
				for _, key := range []string{"price_rules", "payments", "attachments"} {
					if len(array(a[key])) != len(array(b[key])) {
						t.Error("extension count changed", key)
						continue
					}
					for j, item := range array(a[key]) {
						norm := func(input any) string { return compact(omit(obj(input), "currency_id", "payment_method_id", "image")) }
						if norm(item) != norm(array(b[key])[j]) {
							t.Errorf("changed %s", key)
						}
					}
				}
			}
		})
	}
}

// Generated by Wallos v6.2.1's user_data_transfer_test fixture and its v1 exporter.
// Only synthetic accounts and a 4x4 test image are used.
func TestUpstreamTransfer(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	root := t.TempDir()
	if err := os.MkdirAll(filepath.Join(root, logoFolder), 0700); err != nil {
		t.Fatal(err)
	}
	p := transferFixture(t, root, d, 1)
	raw, err := os.ReadFile("../tests/fixtures/upstream-v1.json")
	if err != nil {
		t.Fatal(err)
	}
	original, err := readJSON(raw)
	if err != nil {
		t.Fatal(err)
	}
	if e := capture(func() { p.replaceData(obj(original)) }); e != nil {
		t.Fatal(explain(e).Code, explain(e).Message)
	}
	out := portableCopy(t, p)
	for _, key := range []string{"currencies", "categories", "household", "payment_methods", "subscriptions", "folders"} {
		if len(array(out[key])) != len(array(obj(original)[key])) {
			t.Fatalf("missing %s", key)
		}
	}
	byName := map[string]row{}
	for _, sub := range array(out["subscriptions"]) {
		r := obj(sub)
		byName[str(r["name"])] = r
	}
	current := byName[`Netflix "HD"`]
	old := byName["Old"]
	if current == nil || old == nil || integer(old["replacement_subscription_id"]) != integer(current["id"]) || len(obj(out["images"])) != 1 || str(current["anchor_date"]) != "2027-01-31" || str(current["notes"]) != "**bold** <x>" || len(array(current["category_ids"])) != 1 || len(array(current["payer_ids"])) != 1 || str(current["url"]) != "https://example.com/?a=1&b=2" {
		t.Fatal("upstream relationship or display field lost")
	}
	if dest := os.Getenv("WALLOS_TEST_INTEROP_OUTPUT"); dest != "" {
		file, err := os.OpenFile(dest, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
		if err != nil {
			t.Fatal(err)
		}
		defer file.Close()
		if err = json.NewEncoder(file).Encode(out); err != nil {
			t.Fatal(err)
		}
	}
}
