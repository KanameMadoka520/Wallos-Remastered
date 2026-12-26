package main

import (
	"encoding/base64"
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/mail"
	"net/smtp"
	"net/textproto"
	"net/url"
	"strings"
	"testing"
	"time"
)

// SMTP on an ephemeral loopback port only. No account data or credentials.
func smtpFixture(t *testing.T) (string, <-chan string) {
	t.Helper()
	l, e := net.Listen("tcp", "127.0.0.1:0")
	if e != nil {
		t.Fatal(e)
	}
	t.Cleanup(func() { l.Close() })
	result := make(chan string, 1)
	go func() {
		defer close(result)
		raw, e := l.Accept()
		if e != nil {
			return
		}
		defer raw.Close()
		raw.SetDeadline(time.Now().Add(5 * time.Second))
		c := textproto.NewConn(raw)
		c.PrintfLine("220 localhost ESMTP")
		for {
			line, e := c.ReadLine()
			if e != nil {
				return
			}
			verb, _, _ := strings.Cut(line, " ")
			switch verb {
			case "EHLO", "HELO", "MAIL", "RCPT":
				c.PrintfLine("250 OK")
			case "DATA":
				c.PrintfLine("354 send message")
				b, e := c.ReadDotBytes()
				if e != nil {
					return
				}
				result <- string(b)
				c.PrintfLine("250 received")
			case "QUIT":
				c.PrintfLine("221 Goodbye")
				return
			default:
				c.PrintfLine("500 unexpected command")
				return
			}
		}
	}()
	return l.Addr().String(), result
}

func TestAccountMailAndPasswordRecovery(t *testing.T) {
	c := apiFixture(t)
	app := c.app
	addr, mailbox := smtpFixture(t)
	t.Setenv("SSRF_ALLOWLIST", addr)
	host, port, _ := net.SplitHostPort(addr)
	app.managed = row{"server_url": "https://wallos.test", "smtp_address": host, "smtp_port": port, "from_email": "wallos@example.invalid", "encryption": "none"}
	email := "fixture@example.invalid"
	submit := func(data url.Values, want string) {
		t.Helper()
		r := httptest.NewRequest("POST", "https://wallos.test/passwordreset.php", strings.NewReader(data.Encode()))
		r.Header.Set("Content-Type", "application/x-www-form-urlencoded")
		r.Header.Set("Origin", "https://wallos.test")
		w := httptest.NewRecorder()
		app.ServeHTTP(w, r)
		if w.Header().Get("Location") != want || want != "" && w.Code/100 != 3 || want == "" && w.Code != 200 {
			t.Fatalf("unexpected recovery response %d location %q", w.Code, w.Header().Get("Location"))
		}
	}
	for _, to := range []string{"unknown@example.invalid", email, email} {
		submit(url.Values{"email": {to}}, "/passwordreset.php?sent=true")
	}
	app.accountMail(t.Context())
	var raw string
	select {
	case raw = <-mailbox:
	case <-time.After(2 * time.Second):
		t.Fatal("no reset message")
	}
	msg, e := mail.ReadMessage(strings.NewReader(raw))
	if e != nil || msg.Header.Get("To") != "<"+email+">" {
		t.Fatal("invalid recovery message")
	}
	b, _ := io.ReadAll(msg.Body)
	body, e := base64.StdEncoding.DecodeString(string(b))
	if e != nil {
		t.Fatal(e)
	}
	_, link, ok := strings.Cut(string(body), "\r\n\r\n")
	u, e := url.Parse(link)
	if !ok || e != nil || u.Host != "wallos.test" || u.Path != "/passwordreset.php" || u.Query().Get("email") != email {
		t.Fatal("invalid reset URL")
	}
	token := u.Query().Get("token")
	var stored string
	var n int
	if e = app.db.read.QueryRow("SELECT count(*),token FROM password_resets WHERE email_sent=1").Scan(&n, &stored); e != nil || n != 1 || stored != "sha256:"+hashText(token) {
		t.Fatal("invalid post-delivery token storage", e)
	}
	app.accountMail(t.Context())
	pass := randomHex(10)
	for i, k := range []string{stored, token, token} {
		want := ""
		if i == 1 {
			want = "/login.php?reset=true"
		}
		submit(url.Values{"email": {email}, "token": {k}, "password": {pass}, "confirm_password": {pass}}, want)
	}
	if e = app.db.read.QueryRow("SELECT (SELECT count(*) FROM web_sessions WHERE user_id=1)+(SELECT count(*) FROM app_access WHERE user_id=1)+(SELECT count(*) FROM password_resets WHERE user_id=1)").Scan(&n); e != nil || n != 0 {
		t.Fatal("old session or reset link still active")
	}
	c.request("GET", "users/get_user", nil, c.key, 401)
	c.request("POST", "users/login", row{"username": c.creds["username"], "password": pass}, "", 200)
}

func TestNotificationDelivery(t *testing.T) {
	t.Setenv("http_proxy", "")
	t.Setenv("https_proxy", "")
	t.Setenv("all_proxy", "")
	t.Setenv("no_proxy", "*")
	ch := make(chan string, 10)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		b, _ := io.ReadAll(r.Body)
		if r.URL.Path == "/redirect" {
			http.Redirect(w, r, "/other", 307)
			return
		}
		if r.URL.Path == "/message" && (r.Header.Get("X-Gotify-Key") != "sample" || strings.Contains(r.URL.RawQuery, "sample")) {
			w.WriteHeader(400)
			return
		}
		ch <- r.URL.Path + " " + string(b)
		w.WriteHeader(http.StatusAccepted)
	}))
	defer srv.Close()
	d := destinations{allowed: map[string]bool{srv.Listener.Addr().String(): true}}
	msg := noticeMessage{text: "a \"test\" &\n text 你好", title: "Wallos", vars: row{"name": "Sample \"A\""}, cancellation: true}
	for kind, cfg := range map[string]row{
		"ntfy":       {"host": srv.URL, "topic": "news", "headers": "X-Other: example"},
		"gotify":     {"url": srv.URL, "token": "sample"},
		"discord":    {"webhook_url": srv.URL},
		"mattermost": {"webhook_url": srv.URL},
		"webhook":    {"url": srv.URL, "payload": "ignored", "cancelation_payload": `{"cancel":"{{name}}"}`},
	} {
		if deliverNotice(t.Context(), destinations{}, kind, cfg, msg) {
			t.Fatalf("unapproved %s delivery", kind)
		}
		if !deliverNotice(t.Context(), d, kind, cfg, msg) {
			t.Fatalf("missing %s delivery", kind)
		}
		raw := <-ch
		path, data, _ := strings.Cut(raw, " ")
		if kind == "ntfy" {
			if path != "/news" || data != msg.text {
				t.Fatal("ntfy text")
			}
		} else {
			var v row
			if json.Unmarshal([]byte(data), &v) != nil {
				t.Fatal("bad notification json")
			}
			if kind == "webhook" && v["cancel"] != msg.vars["name"] {
				t.Fatal("notification placeholder escaped incorrectly")
			}
			if kind == "gotify" && path != "/message" {
				t.Fatal("gotify path")
			}
			if kind == "discord" && v["allowed_mentions"] == nil {
				t.Fatal("missing mention controls")
			}
		}
	}
	if deliverNotice(t.Context(), d, "webhook", row{"url": srv.URL + "/redirect"}, msg) || len(ch) != 0 {
		t.Fatal("redirect followed")
	}
	for _, header := range []string{"Host", "Transfer-Encoding", "Content-Length", "Proxy-Authorization"} {
		if _, ok := customHeaders(fmt.Sprintf("%s: fake", header)); ok {
			t.Fatal("reserved header accepted")
		}
	}
	auth := loginAuth{"sample", "test"}
	if _, _, e := auth.Start(&smtp.ServerInfo{}); e == nil {
		t.Fatal("plain credentials allowed")
	}
	if name, _, e := auth.Start(&smtp.ServerInfo{TLS: true}); e != nil || name != "LOGIN" {
		t.Fatal("TLS LOGIN rejected")
	}
	for prompt, want := range map[string]string{"User Name:": "sample", "Password:": "test"} {
		if got, e := auth.Next([]byte(prompt), true); e != nil || string(got) != want {
			t.Fatal(prompt)
		}
	}
	if _, e := auth.Next([]byte("other"), true); e == nil {
		t.Fatal("unknown challenge accepted")
	}
}
