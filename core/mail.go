package main

import (
	"context"
	"crypto/tls"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"mime"
	"net"
	"net/smtp"
	"slices"
	"strings"
	"time"
)

var smtpFields = []string{"smtp_address", "smtp_port", "smtp_username", "smtp_password", "encryption", "from_email"}

func splitEmails(raw string) []string {
	return strings.FieldsFunc(raw, func(r rune) bool { return r == ',' || r == ';' || r == ' ' || r == '\n' || r == '\t' || r == '\r' })
}
func smtpAddress(cfg row) (string, string, bool) {
	host := strings.Trim(trimmed(cfg["smtp_address"]), "[]")
	port := integer(cfg["smtp_port"])
	if port < 1 || port > 65535 || host == "" || len(host) > 253 || strings.ContainsAny(host, " \t\r\n\\/@%?#") || !simpleValue(host, 253) {
		return "", "", false
	}
	if strings.Contains(host, ":") && net.ParseIP(host) == nil {
		return "", "", false
	}
	return host, net.JoinHostPort(host, str(port)), true
}
func validSMTP(cfg row, d destinations) bool {
	_, addr, ok := smtpAddress(cfg)
	if !ok || !d.permits("https://"+addr) || !validEmail(str(cfg["from_email"])) || !slices.Contains([]string{"ssl", "tls", "none"}, str(cfg["encryption"])) {
		return false
	}
	if !simpleValue(str(cfg["smtp_username"]), 512) || !simpleValue(str(cfg["smtp_password"]), 8192) {
		return false
	}
	extra := splitEmails(str(cfg["other_emails"]))
	if len(extra) > 20 {
		return false
	}
	for _, email := range extra {
		if !validEmail(email) {
			return false
		}
	}
	return true
}

type loginAuth struct{ user, password string }

func (a loginAuth) Start(s *smtp.ServerInfo) (string, []byte, error) {
	if !s.TLS {
		return "", nil, errors.New("STARTTLS required for SMTP credentials")
	}
	return "LOGIN", nil, nil
}
func (a loginAuth) Next(prompt []byte, more bool) ([]byte, error) {
	if !more {
		return nil, nil
	}
	switch strings.ToLower(strings.TrimSpace(string(prompt))) {
	case "username:", "user name:", "username":
		return []byte(a.user), nil
	case "password:", "password":
		return []byte(a.password), nil
	}
	return nil, errors.New("SMTP challenge not recognized")
}

// Use the validated connection for the entire SMTP dialogue. The SMTP library
// is given the original hostname only for the certificate and authentication.
func sendMail(ctx context.Context, d destinations, cfg row, to []string, subject, message string) error {
	if !validSMTP(cfg, d) || len(to) == 0 || len(to) > 30 {
		return denied
	}
	for _, address := range to {
		if !validEmail(address) {
			return denied
		}
	}
	if !simpleValue(subject, 512) {
		return denied
	}
	host, address, _ := smtpAddress(cfg)
	ctx, cancel := context.WithTimeout(ctx, 20*time.Second)
	defer cancel()
	conn, e := d.dial(ctx, "tcp", address)
	if e != nil {
		return e
	}
	defer conn.Close()
	stop := context.AfterFunc(ctx, func() { _ = conn.Close() })
	defer stop()
	deadline, _ := ctx.Deadline()
	if e = conn.SetDeadline(deadline); e != nil {
		return e
	}
	secure := &tls.Config{ServerName: host, MinVersion: tls.VersionTLS12}
	var stream net.Conn = conn
	if cfg["encryption"] == "ssl" {
		stream = tls.Client(conn, secure)
	}
	c, e := smtp.NewClient(stream, host)
	if e != nil {
		return e
	}
	defer c.Close()
	if cfg["encryption"] == "tls" {
		if e = c.StartTLS(secure); e != nil {
			return e
		}
	}
	if user := str(cfg["smtp_username"]); user != "" {
		password := str(cfg["smtp_password"])
		if cfg["encryption"] == "none" {
			return errors.New("SMTP credentials require TLS")
		}
		supported, methods := c.Extension("AUTH")
		if !supported {
			return errors.New("SMTP authentication unavailable")
		}
		auth := smtp.PlainAuth("", user, password, host)
		if strings.Contains(methods, "LOGIN") && !strings.Contains(methods, "PLAIN") {
			auth = loginAuth{user, password}
		}
		if e = c.Auth(auth); e != nil {
			return e
		}
	}
	from := str(cfg["from_email"])
	if e = c.Mail(from); e != nil {
		return e
	}
	for _, address := range to {
		if e = c.Rcpt(address); e != nil {
			return e
		}
	}
	out, e := c.Data()
	if e != nil {
		return e
	}
	// Only the account owner is visible to co-recipients.
	_, e = fmt.Fprintf(out, "From: Wallos <%s>\r\nTo: <%s>\r\nSubject: %s\r\nDate: %s\r\nMessage-ID: <%s@wallos.local>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n", from, to[0], mime.QEncoding.Encode("UTF-8", subject), time.Now().Format(time.RFC1123Z), randomHex(16))
	data := base64.StdEncoding.EncodeToString([]byte(message))
	for e == nil && data != "" {
		n := min(76, len(data))
		_, e = io.WriteString(out, data[:n]+"\r\n")
		data = data[n:]
	}
	if e != nil {
		return e
	}
	if e = out.Close(); e != nil {
		return e
	}
	_ = c.Quit()
	return nil
}
