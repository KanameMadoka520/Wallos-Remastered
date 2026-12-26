package main

import (
	"context"
	"os"
	"path/filepath"
	"testing"
	"time"

	"golang.org/x/crypto/bcrypt"
)

// The runnable application contains no fixture or test-account endpoints.
func seedAccounts(t *testing.T, d *database) (credentials, agent row) {
	t.Helper()
	secret := randomHex(16)
	hash, e := bcrypt.GenerateFromPassword([]byte(secret), bcrypt.MinCost)
	if e != nil {
		t.Fatal(e)
	}
	sessions := row{}
	credentials = row{"username": "agent-ui-test", "password": secret, "sessions": sessions}
	e = d.with(t.Context(), 1, true, func(u *unit) {
		if integer(u.val("SELECT count(*) FROM user")) != 0 {
			t.Fatal("requires a fresh database")
		}
		u.exec(`INSERT INTO currencies(id,name,symbol,code,rate,user_id) VALUES(100,'Euro','€','EUR','1',1),(101,'US Dollar','$','USD','1.1',1),(102,'Yuan','¥','CNY','8',1),(200,'Foreign pound','£','GBP','1',2)`)
		u.exec(`INSERT INTO user(id,username,email,password,main_currency,firstname,avatar) VALUES(1,'agent-ui-test','fixture@example.invalid',?,100,'Fixture','images/avatars/0.svg'),(2,'upstream-test-2','other@example.invalid',?,200,'Other','images/avatars/1.svg')`, string(hash), string(hash))
		u.exec("UPDATE settings SET dark_theme=2 WHERE user_id=1")
		for i, sid := range []string{"wallos-upstream-owner", "wallos-upstream-other"} {
			id := i + 1
			if u.val("SELECT 1 FROM settings WHERE user_id=? LIMIT 1", id) == nil {
				u.exec("INSERT INTO settings (user_id,dark_theme) VALUES(?,2)", id)
			}
			prefix := []string{"Fixture ", "Foreign "}[i]
			u.exec("INSERT INTO categories(id,name,user_id) VALUES(?,?,?)", id*100, prefix+"category", id)
			u.exec("INSERT INTO household(id,name,user_id) VALUES(?,?,?)", id*100, prefix+"member", id)
			u.exec("INSERT INTO payment_methods(id,name,icon,user_id) VALUES(?,?,'images/uploads/icons/banktransfer.png',?)", id*100, prefix+"cash", id)
			csrf := randomHex(32)
			sessions[str(id)] = row{"id": sid, "csrf": csrf}
			for _, token := range []string{sid, "wallos-agent-ui-fixture"} {
				if token != sid && id > 1 {
					continue
				}
				u.exec("INSERT INTO web_sessions SELECT ?,id,session_version,?,?,? FROM user WHERE id=?", hashText(token), csrf, time.Now().Add(24*time.Hour).Unix(), time.Now().Unix(), id)
			}
		}
		agent = u.createKey("protocol-test", agentScopes, 1)
		u.exec("UPDATE agent_keys SET rate_limit=5000")
	})
	if e != nil {
		t.Fatal(e)
	}
	return
}

// WALLOS_TEST_NEW_DIR must not exist. Explicit opt-in for browser integration.
func TestCreateFixture(t *testing.T) {
	dir := os.Getenv("WALLOS_TEST_NEW_DIR")
	if dir == "" {
		t.Skip("no fixture requested")
	}
	if !filepath.IsAbs(dir) {
		t.Fatal("requires an absolute new directory")
	}
	if e := os.Mkdir(dir, 0700); e != nil {
		t.Fatal(e)
	}
	dbdir := filepath.Join(dir, "db")
	d, e := openDatabase(context.Background(), filepath.Join(dbdir, "wallos.db"), false)
	if e != nil {
		t.Fatal(e)
	}
	defer d.close()
	creds, key := seedAccounts(t, d)
	var other row
	if e = d.with(t.Context(), 2, true, func(u *unit) {
		other = u.createKey("isolation-test", agentScopes, 1)
	}); e != nil {
		t.Fatal(e)
	}
	for name, v := range map[string]row{"test-key.json": key, "test-other-key.json": other, "upstream-fixture.json": creds} {
		if e = os.WriteFile(filepath.Join(dbdir, name), []byte(compact(v)), 0600); e != nil {
			t.Fatal(e)
		}
	}
}
func TestFixture(t *testing.T) {
	d := freshDB(t)
	_, k := seedAccounts(t, d)
	key, e := d.authenticateAgent(t.Context(), "Bearer "+str(k["token"]), "127.0.0.1")
	if e != nil {
		t.Fatal(e)
	}
	if len(key.available()) != len(catalog) {
		t.Fatal("incomplete discovery")
	}
}
