package main

import (
	"bufio"
	"context"
	"crypto/tls"
	"encoding/base64"
	"encoding/binary"
	"io"
	"net"
	"net/http"
	"net/url"
	"strconv"
	"strings"
	"time"

	"golang.org/x/net/http/httpproxy"
	"golang.org/x/net/proxy"
)

// Only use deployment-owned, lower-case variables. ProxyFromEnvironment also
// reads HTTP_PROXY, which is not an allowed source of configuration here.
func proxyFor(to *url.URL) (*url.URL, error) {
	raw := env("http_proxy", env("all_proxy", ""))
	if to.Scheme == "https" {
		raw = env("https_proxy", raw)
	}
	if raw == "" {
		return nil, nil
	}
	if !strings.Contains(raw, "://") {
		raw = "http://" + raw
	}
	via, e := url.Parse(raw)
	if e != nil || via.Hostname() == "" || via.RawQuery != "" || via.Fragment != "" || via.Path != "" && via.Path != "/" {
		return nil, denied
	}
	port := via.Port()
	switch via.Scheme {
	case "http":
		if port == "" {
			port = "80"
		}
	case "https":
		if port == "" {
			port = "443"
		}
	case "socks5", "socks5h", "socks4", "socks4a":
		if port == "" {
			port = "1080"
		}
	default:
		return nil, denied
	}
	if n, e := strconv.ParseUint(port, 10, 16); e != nil || n == 0 {
		return nil, denied
	}
	config := httpproxy.Config{HTTPProxy: "http://proxy.invalid", HTTPSProxy: "http://proxy.invalid", NoProxy: env("no_proxy", "")}
	selected, e := config.ProxyFunc()(to)
	if e != nil {
		return nil, denied
	}
	if selected == nil {
		return nil, nil
	}
	via.Host = net.JoinHostPort(via.Hostname(), port)
	return via, nil
}

// Only known services over authenticated HTTPS may use proxy-side DNS.
// Every user-supplied host is resolved and checked before CONNECT or SOCKS,
// with TLS SNI and Host left on the original origin.
func serviceDNS(host, port, kind string) bool {
	if port != "443" || kind == "socks4" || kind == "socks5" {
		return false
	}
	switch strings.ToLower(host) {
	case "raw.githubusercontent.com", "api.github.com", "cdn.jsdelivr.net",
		"api.telegram.org", "api.pushover.net", "www.pushplus.plus", "sctapi.ftqq.com",
		"discord.com", "ptb.discord.com", "discordapp.com", "canary.discord.com",
		"api.openai.com", "generativelanguage.googleapis.com", "openrouter.ai",
		"api.apilayer.com", "data.fixer.io", "api.frankfurter.dev", "allratestoday.com",
		"serpapi.com", "duckduckgo.com", "search.brave.com":
		return true
	}
	return false
}

type routedTransport struct {
	network destinations
	direct  *http.Transport
}

func (r routedTransport) RoundTrip(req *http.Request) (*http.Response, error) {
	via, e := proxyFor(req.URL)
	if e != nil {
		return nil, e
	}
	if via == nil {
		return r.direct.RoundTrip(req)
	}
	next := r.direct.Clone()
	next.DialContext = func(ctx context.Context, network, addr string) (net.Conn, error) {
		return r.network.dialPinned(ctx, network, addr, via)
	}
	return next.RoundTrip(req)
}

func tunnel(ctx context.Context, via *url.URL, target string) (net.Conn, error) {
	dialer := &net.Dialer{Timeout: 5 * time.Second}
	if via.Scheme == "socks5" || via.Scheme == "socks5h" {
		var auth *proxy.Auth
		if via.User != nil {
			pass, _ := via.User.Password()
			auth = &proxy.Auth{User: via.User.Username(), Password: pass}
		}
		s, e := proxy.SOCKS5("tcp", via.Host, auth, dialer)
		if e != nil {
			return nil, denied
		}
		return s.(proxy.ContextDialer).DialContext(ctx, "tcp", target)
	}
	raw, e := dialer.DialContext(ctx, "tcp", via.Host)
	if e != nil {
		return nil, denied
	}
	ok := false
	defer func() {
		if !ok {
			raw.Close()
		}
	}()
	if limit, has := ctx.Deadline(); has {
		if e = raw.SetDeadline(limit); e != nil {
			return nil, denied
		}
	}
	conn := raw
	if via.Scheme == "https" {
		toProxy := tls.Client(raw, &tls.Config{ServerName: via.Hostname(), MinVersion: tls.VersionTLS12})
		if toProxy.HandshakeContext(ctx) != nil {
			return nil, denied
		}
		conn = toProxy
	}
	switch via.Scheme {
	case "socks4", "socks4a":
		if !socks4Connect(conn, via, target) {
			return nil, denied
		}
	case "http", "https":
		req := &http.Request{Method: http.MethodConnect, URL: &url.URL{Opaque: target}, Host: target, Header: make(http.Header)}
		if via.User != nil {
			pass, _ := via.User.Password()
			req.Header.Set("Proxy-Authorization", "Basic "+base64.StdEncoding.EncodeToString([]byte(via.User.Username()+":"+pass)))
		}
		if req.Write(conn) != nil {
			return nil, denied
		}
		b := bufio.NewReader(io.LimitReader(conn, 32<<10))
		resp, err := http.ReadResponse(b, req)
		if err != nil || resp.StatusCode != http.StatusOK || b.Buffered() != 0 {
			return nil, denied
		}
	default:
		return nil, denied
	}
	if conn.SetDeadline(time.Time{}) != nil {
		return nil, denied
	}
	ok = true
	return conn, nil
}

func socks4Connect(conn net.Conn, via *url.URL, target string) bool {
	host, port, e := net.SplitHostPort(target)
	if e != nil {
		return false
	}
	n, e := strconv.ParseUint(port, 10, 16)
	if e != nil {
		return false
	}
	buf := binary.BigEndian.AppendUint16([]byte{4, 1}, uint16(n))
	addr := net.ParseIP(host).To4()
	remote := addr == nil
	if remote {
		if via.Scheme != "socks4a" || len(host) > 253 || strings.ContainsAny(host, ":\x00") {
			return false
		}
		addr = net.IP{0, 0, 0, 1}
	}
	buf = append(buf, addr...)
	user := via.User.Username()
	if len(user) > 255 || strings.ContainsRune(user, 0) {
		return false
	}
	buf = append(append(buf, user...), 0)
	if remote {
		buf = append(append(buf, host...), 0)
	}
	if _, e = conn.Write(buf); e != nil {
		return false
	}
	reply := make([]byte, 8)
	_, e = io.ReadFull(conn, reply)
	return e == nil && reply[0] == 0 && reply[1] == 90
}
