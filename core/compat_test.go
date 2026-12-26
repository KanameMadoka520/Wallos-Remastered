package main

import (
	"encoding/json"
	"os"
	"testing"
)

// Optional comparison with an offline reference manifest. Only the test prints
// a mismatch count and table/field names. It never outputs account content.
func TestLegacyVersions(t *testing.T) {
	path := os.Getenv("WALLOS_TEST_MANIFEST")
	if path == "" {
		t.Skip("no reference manifest")
	}
	raw, e := os.ReadFile(path)
	if e != nil {
		t.Fatal(e)
	}
	var hashes map[string]map[string]string
	if e = json.Unmarshal(raw, &hashes); e != nil {
		t.Fatal(e)
	}
	reader, e := sqlitePool(os.Getenv("WALLOS_TEST_COPY"), "ro", false)
	if e != nil {
		t.Fatal(e)
	}
	defer reader.Close()
	d := database{read: reader}
	n, wrong := 0, 0
	fields := map[string]int{}
	e = d.with(t.Context(), 0, false, func(u *unit) {
		for _, user := range u.rows("SELECT id FROM user ORDER BY id") {
			u.uid = integer(user["id"])
			for _, state := range u.states(u.rows("SELECT * FROM subscriptions WHERE user_id=?", u.uid)) {
				s := obj(state["subscription"])
				id := str(s["id"])
				h := hashes[id]
				n++
				if h["state"] != version(state) {
					wrong++
					for k, v := range s {
						if h[k] != version(v) {
							fields[k]++
						}
					}
					for _, k := range []string{"price_rules", "payments"} {
						if h[k] != version(state[k]) {
							fields[k]++
						}
					}
				}
				for _, payment := range state["payments"].([]row) {
					p := omit(payment, "user_id")
					_, p["main_currency_conversion_available"] = paymentInfo(p)
					if h["payment"+str(p["id"])] != version(p) {
						fields["payment"]++
					}
					n++
				}
			}
		}
	})
	if e != nil {
		t.Fatal(e)
	}
	if n == 0 || wrong > 0 || len(fields) > 0 {
		t.Fatal("mismatches", wrong, fields)
	}
	t.Log("matching versions", n)
}
