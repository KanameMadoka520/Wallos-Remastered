package main

import (
	"context"
	"crypto/tls"
	"errors"
	"io"
	"net"
	"net/http"
	"net/netip"
	"net/url"
	"strings"
	"time"
)

// Use one policy for user-supplied destinations. Check the addresses that the
// dialer actually uses. A second DNS lookup would undo the validation.
type destinations struct {
	allowed         map[string]bool // administrator-approved private host:port pairs
	media           bool
	allowSelfSigned bool
}

var restrictedNetworks = []netip.Prefix{
	netip.MustParsePrefix("0.0.0.0/8"), netip.MustParsePrefix("100.64.0.0/10"), netip.MustParsePrefix("192.0.0.0/24"),
	netip.MustParsePrefix("192.0.2.0/24"), netip.MustParsePrefix("192.88.99.0/24"), netip.MustParsePrefix("198.18.0.0/15"),
	netip.MustParsePrefix("198.51.100.0/24"), netip.MustParsePrefix("203.0.113.0/24"), netip.MustParsePrefix("240.0.0.0/4"),
	netip.MustParsePrefix("64:ff9b::/96"), netip.MustParsePrefix("64:ff9b:1::/48"), netip.MustParsePrefix("100::/64"),
	netip.MustParsePrefix("2001::/23"), netip.MustParsePrefix("2001:db8::/32"), netip.MustParsePrefix("2002::/16"), netip.MustParsePrefix("3fff::/20"),
}
var denied = errors.New("destination is not permitted")

func publicAddress(ip netip.Addr) bool {
	ip = ip.Unmap()
	if !ip.IsValid() || ip.Zone() != "" || !ip.IsGlobalUnicast() || ip.IsPrivate() || ip.IsLoopback() || ip.IsLinkLocalUnicast() || ip.IsMulticast() {
		return false
	}
	for _, network := range restrictedNetworks {
		if network.Contains(ip) {
			return false
		}
	}
	return true
}
func (d destinations) dial(ctx context.Context, network, addr string) (net.Conn, error) {
	return d.dialPinned(ctx, network, addr, nil)
}
func (d destinations) dialPinned(ctx context.Context, network, addr string, via *url.URL) (net.Conn, error) {
	host, port, e := net.SplitHostPort(addr)
	if e != nil || host == "" || strings.Contains(host, "%") || (d.media && port != "443" && port != "80") {
		return nil, denied
	}
	ctx, cancel := context.WithTimeout(ctx, 10*time.Second)
	defer cancel()
	if via != nil && serviceDNS(host, port, via.Scheme) {
		return tunnel(ctx, via, addr)
	}
	addresses, e := net.DefaultResolver.LookupNetIP(ctx, "ip", host)
	if e != nil {
		return nil, e
	}
	allowPrivate := d.allowed[strings.ToLower(net.JoinHostPort(host, port))]
	for _, ip := range addresses {
		if !(publicAddress(ip) || allowPrivate && (ip.Unmap().IsPrivate() || ip.Unmap().IsLoopback())) {
			return nil, denied
		}
	}
	if len(addresses) == 0 {
		return nil, denied
	}
	dialer := net.Dialer{Timeout: 5 * time.Second}
	for _, ip := range addresses {
		var conn net.Conn
		target := net.JoinHostPort(ip.Unmap().String(), port)
		if via != nil {
			conn, e = tunnel(ctx, via, target)
		} else {
			conn, e = dialer.DialContext(ctx, network, target)
		}
		if e == nil {
			return conn, nil
		}
	}
	return nil, e
}
func (d destinations) client(timeout time.Duration) *http.Client {
	t := &http.Transport{DialContext: d.dial, TLSClientConfig: &tls.Config{MinVersion: tls.VersionTLS12, InsecureSkipVerify: d.allowSelfSigned}, TLSHandshakeTimeout: 8 * time.Second, MaxResponseHeaderBytes: 64 << 10, DisableKeepAlives: true, ForceAttemptHTTP2: true}
	return &http.Client{Transport: routedTransport{d, t}, Timeout: timeout, CheckRedirect: func(r *http.Request, via []*http.Request) error {
		if !d.media || len(via) >= 4 || !webURL(r.URL.String()) || via[0].Method != "GET" || via[0].URL.Scheme == "https" && r.URL.Scheme != "https" {
			return denied
		}
		r.Header.Del("Referer")
		return nil
	}}
}
func readLimit(src io.Reader, maxBytes int64) ([]byte, error) {
	b, e := io.ReadAll(io.LimitReader(src, maxBytes+1))
	if e == nil && int64(len(b)) > maxBytes {
		return nil, errors.New("size limit exceeded")
	}
	return b, e
}
func (d destinations) fetch(ctx context.Context, raw string, maxBytes int64) ([]byte, error) {
	u, e := url.Parse(raw)
	if e != nil || !webURL(raw) || len(raw) > 4096 || u.Fragment != "" {
		return nil, denied
	}
	req, e := http.NewRequestWithContext(ctx, "GET", raw, nil)
	if e != nil {
		return nil, e
	}
	req.Header.Set("User-Agent", "Wallos/"+release)
	resp, e := d.client(15 * time.Second).Do(req)
	if e != nil {
		return nil, e
	}
	defer resp.Body.Close()
	if resp.StatusCode < 200 || resp.StatusCode >= 300 {
		return nil, errors.New("unexpected response status")
	}
	return readLimit(resp.Body, maxBytes)
}
