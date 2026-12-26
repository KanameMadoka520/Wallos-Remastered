package main

import (
	"bufio"
	"io"
	"net"
	"net/http"
	"net/http/httptest"
	"net/url"
	"sync/atomic"
	"testing"
	"time"
)

func TestProxyPolicy(t *testing.T) {
	for _, name := range []string{"http_proxy", "https_proxy", "all_proxy", "no_proxy"} {
		t.Setenv(name, "")
	}
	t.Setenv("HTTP_PROXY", "http://unused")
	test := func(raw, expected string) {
		t.Helper()
		u, _ := url.Parse(raw)
		got, err := proxyFor(u)
		if expected == "denied" && err != nil {
			return
		}
		v := ""
		if got != nil {
			v = got.String()
		}
		if err != nil || v != expected {
			t.Fatalf("proxy routing for %s got %q / %v", raw, v, err)
		}
	}
	test("http://example.test", "")
	t.Setenv("all_proxy", "socks5h://proxy.test")
	test("https://example.test", "socks5h://proxy.test:1080")
	t.Setenv("http_proxy", "http://local:8080")
	test("https://example.test", "http://local:8080")
	t.Setenv("https_proxy", "https://secure:3128")
	test("https://example.test", "https://secure:3128")
	test("http://example.test", "http://local:8080")
	t.Setenv("no_proxy", "example.test")
	test("https://sub.example.test", "")
	t.Setenv("https_proxy", "file:///tmp")
	test("https://example.test", "denied")
	if !serviceDNS("raw.githubusercontent.com", "443", "socks5h") || serviceDNS("unlisted.test", "443", "socks5h") {
		t.Fatal("remote DNS policy")
	}
}

func TestProxyChecksBeforeConnect(t *testing.T) {
	var hits atomic.Int32
	server := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		hits.Add(1)
		if r.Method != "CONNECT" || r.Host != "10.24.20.2:8081" || r.Header.Get("Proxy-Authorization") == "" {
			t.Error("wrong tunnel target")
		}
		c, b, e := w.(http.Hijacker).Hijack()
		if e != nil {
			t.Error(e)
			return
		}
		defer c.Close()
		c.SetDeadline(time.Now().Add(time.Second * 3))
		io.WriteString(c, "HTTP/1.1 200 Connection established\r\n\r\n")
		get, e := http.ReadRequest(b.Reader)
		if e != nil || get.Host != "10.24.20.2:8081" || get.Header.Get("Proxy-Authorization") != "" {
			t.Error("request credentials or hostname changed")
		}
		io.WriteString(c, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
	}))
	defer server.Close()
	t.Setenv("no_proxy", "")
	t.Setenv("http_proxy", "http://test:fixture@"+server.Listener.Addr().String())
	target := "http://10.24.20.2:8081/test"
	if _, e := (destinations{}).fetch(t.Context(), target, 100); e == nil || hits.Load() != 0 {
		t.Fatal("private connection permitted")
	}
	allowed := destinations{allowed: map[string]bool{"10.24.20.2:8081": true}}
	b, e := allowed.fetch(t.Context(), target, 100)
	if e != nil || hits.Load() != 1 || string(b) != "ok" {
		t.Fatalf("approved target failed %v", e)
	}
}

func TestProxySOCKS4(t *testing.T) {
	via, _ := url.Parse("socks4a://proxy.test")
	one, two := net.Pipe()
	defer one.Close()
	defer two.Close()
	one.SetDeadline(time.Now().Add(time.Second * 2))
	done := make(chan bool, 1)
	go func() { done <- socks4Connect(one, via, "raw.githubusercontent.com:443") }()
	b := bufio.NewReader(two)
	buf := make([]byte, 9)
	if _, e := io.ReadFull(b, buf); e != nil {
		t.Fatal(e)
	}
	target, _ := b.ReadString(0)
	if target != "raw.githubusercontent.com\x00" || buf[0] != 4 || buf[7] != 1 {
		t.Fatal("wrong SOCKS request")
	}
	two.Write([]byte{0, 90, 0, 0, 0, 0, 0, 0})
	if !<-done {
		t.Fatal("SOCKS4 failed")
	}
}
