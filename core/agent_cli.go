package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"strings"
)

// Only local operators with direct access to the database can use this CLI.
// Tokens are returned once to stdout and never put into logs, flags or URLs.
func (d *database) agentKeyCLI(ctx context.Context, args []string, out io.Writer) error {
	flags := flag.NewFlagSet("agent-key", flag.ContinueOnError)
	flags.SetOutput(io.Discard)
	account := flags.Int("user", 0, "existing account ID")
	name := flags.String("name", "", "unique client label")
	scopes := flags.String("scopes", "subscriptions:read,payments:read,references:read,budgets:read", "comma-separated scopes")
	days := flags.Int("days", 30, "expires after 1–365 days")
	revoke := flags.Int("revoke", 0, "revoke key by ID")
	list := flags.Bool("list", false, "list account keys without secrets")
	if e := flags.Parse(args); e != nil {
		return errors.New("invalid agent-key option")
	}
	if *account <= 0 || flags.NArg() != 0 || *revoke < 0 || (*list && *revoke > 0) || ((*list || *revoke > 0) && *name != "") {
		return errors.New("usage: agent-key --user ID (--list | --revoke KEY_ID | --name LABEL [--days N] [--scopes LIST])")
	}
	var result row
	e := d.with(ctx, *account, !*list, func(u *unit) {
		u.must("Active account", "SELECT id FROM user WHERE id=? AND account_status='active'", u.uid)
		switch {
		case *list:
			result = row{"keys": u.listKeys()}
		case *revoke > 0:
			u.revokeKey(*revoke)
			result = row{"revoked_id": *revoke}
		default:
			grants := strings.Split(*scopes, ",")
			for i, s := range grants {
				grants[i] = strings.TrimSpace(s)
			}
			result = u.createKey(*name, grants, *days)
		}
	})
	if e != nil {
		return fmt.Errorf("agent-key: %s", explain(e).Message)
	}
	return json.NewEncoder(out).Encode(result)
}

func (u *unit) listKeys() []row {
	return u.rows("SELECT id,name,token_prefix,scopes,expires_at,revoked_at,created_at,last_used_at FROM agent_keys WHERE user_id=? ORDER BY id DESC", u.uid)
}
func (u *unit) revokeKey(id int) {
	u.must("Key", "SELECT id FROM agent_keys WHERE id=? AND user_id=?", id, u.uid)
	u.exec("UPDATE agent_keys SET revoked_at=unixepoch() WHERE id=? AND user_id=? AND revoked_at IS NULL", id, u.uid)
}
