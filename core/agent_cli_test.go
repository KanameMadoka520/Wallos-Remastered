package main

import (
	"bytes"
	"strings"
	"testing"
)

func TestOperatorKeys(t *testing.T) {
	d := freshDB(t)
	seedAccounts(t, d)
	ctx := t.Context()
	command := func(ok bool, args ...string) row {
		t.Helper()
		var b bytes.Buffer
		e := d.agentKeyCLI(ctx, args, &b)
		if (e == nil) != ok {
			t.Fatalf("agent-key success: got %t, expected %t", e == nil, ok)
		}
		if !ok {
			if b.Len() != 0 {
				t.Fatal("unexpected output on rejected command")
			}
			return nil
		}
		v, e := readJSON(b.Bytes())
		if e != nil {
			t.Fatal("invalid agent-key output")
		}
		return obj(v)
	}
	command(false, "--name", "bad", "--user", "30")
	command(false, "--name", "bad", "--user", "1", "--scopes", "unknown")
	out := command(true, "--user=2", "--name", "example")
	for _, s := range out["scopes"].([]any) {
		if !strings.HasSuffix(str(s), ":read") {
			t.Fatal("key was overprivileged")
		}
	}
	if strings.Contains(compact(command(true, "--user=2", "--list")), str(out["token"])) {
		t.Fatal("listed secret")
	}
	id := str(out["id"])
	token := "Bearer " + str(out["token"])
	command(false, "--user=1", "--revoke", id)
	if k, e := d.authenticateAgent(ctx, token, "127.0.0.1"); e != nil || k.uid != 2 {
		t.Fatal("account error")
	}
	command(true, "--user=2", "--revoke", id)
	if _, e := d.authenticateAgent(ctx, token, "127.0.0.1"); e == nil {
		t.Fatal("still usable after revocation")
	}
}
