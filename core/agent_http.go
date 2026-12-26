package main

import (
	"context"
	"encoding/json"
	"errors"
	"io"
	"log"
	"mime"
	"net"
	"net/http"
	"slices"
	"strings"
	"time"
)

func respond(w http.ResponseWriter, status int, v any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.WriteHeader(status)
	if v != nil {
		_ = json.NewEncoder(w).Encode(v)
	}
}
func explain(e error) *problem {
	var p *problem
	if errors.As(e, &p) {
		return p
	}
	var sq interface{ Code() int }
	if errors.Is(e, context.DeadlineExceeded) || errors.As(e, &sq) && (sq.Code()&255 == 5 || sq.Code()&255 == 6) {
		return fault(503, "database_busy", "Database busy. Retry the identical write with the same request_id.")
	}
	// Restrict logs to error class and SQLite result code, never SQL or user data.
	if sq != nil {
		log.Printf("database operation failed, code %d", sq.Code())
	} else {
		log.Printf("operation failed (%T)", e)
	}
	return fault(500, "internal_error", "Operation failed. Check server logs.")
}
func retryHeader(w http.ResponseWriter, status int) {
	switch status {
	case 429:
		w.Header().Set("Retry-After", "60")
	case 503:
		w.Header().Set("Retry-After", "5")
	}
}
func mediaType(r *http.Request) string {
	mt, _, _ := mime.ParseMediaType(r.Header.Get("Content-Type"))
	return mt
}
func bodyBytes(r *http.Request, max int64) ([]byte, error) {
	tooBig := fault(413, "payload_too_large", "Request body exceeds the allowed size.")
	if r.ContentLength > max {
		return nil, tooBig
	}
	b, e := io.ReadAll(io.LimitReader(r.Body, max+1))
	if e != nil {
		return nil, invalid("Cannot read request body.")
	}
	if int64(len(b)) > max {
		return nil, tooBig
	}
	return b, nil
}
func (app *application) trusted(ip string) bool {
	addr := net.ParseIP(ip)
	if addr == nil {
		return false
	}
	for _, rangeIP := range app.trustedProxies {
		rangeIP = strings.TrimSpace(rangeIP)
		if net.ParseIP(rangeIP).Equal(addr) {
			return true
		}
		if _, network, e := net.ParseCIDR(rangeIP); e == nil && network.Contains(addr) {
			return true
		}
	}
	return false
}
func remote(r *http.Request) string {
	ip, _, e := net.SplitHostPort(r.RemoteAddr)
	if e != nil {
		return r.RemoteAddr
	}
	return ip
}
func (app *application) client(r *http.Request) string {
	ip := remote(r)
	values := strings.Split(r.Header.Get("X-Forwarded-For"), ",")
	for i := len(values) - 1; i >= 0 && app.trusted(ip); i-- {
		addr := net.ParseIP(strings.TrimSpace(values[i]))
		if addr == nil {
			break
		}
		ip = addr.String()
	}
	return ip
}
func (app *application) agentHTTP(w http.ResponseWriter, r *http.Request, mcp bool) {
	w.Header().Set("Cache-Control", "private, no-store")
	var requestID any
	reject := func(e error) {
		p := explain(e)
		retryHeader(w, p.Status)
		if p.Status == 401 {
			w.Header().Set("WWW-Authenticate", `Bearer realm="Wallos agent"`)
		}
		if mcp {
			respond(w, p.Status, row{"jsonrpc": "2.0", "id": requestID, "error": row{"code": -32000, "message": p.Message, "data": row{"code": p.Code}}})
		} else {
			respond(w, p.Status, row{"success": false, "error": p})
		}
	}
	rpcError := func(code int, msg string, status int) {
		respond(w, status, row{"jsonrpc": "2.0", "id": requestID, "error": row{"code": code, "message": msg}})
	}
	if enabled("DEMO_MODE", false) {
		reject(fault(403, "demo", "Unavailable in demo mode."))
		return
	}
	if r.URL.RawQuery != "" {
		for key := range r.URL.Query() {
			switch strings.ToLower(key) {
			case "api_key", "key", "token", "access_token":
				reject(fault(400, "credentials_in_url", "Send credentials only in the Authorization header."))
				return
			}
		}
	}
	if origins, ok := r.Header["Origin"]; ok {
		allowed := strings.Split(env("WALLOS_AGENT_ALLOWED_ORIGINS", ""), ",")
		if len(origins) != 1 || origins[0] == "" || !slices.ContainsFunc(allowed, func(s string) bool { return strings.TrimSpace(s) == origins[0] }) {
			reject(fault(403, "origin_forbidden", "Browser origin is not allowed."))
			return
		}
	}
	ctx, stop := context.WithTimeout(r.Context(), 30*time.Second)
	defer stop()
	auth := ""
	if len(r.Header.Values("Authorization")) == 1 {
		auth = r.Header.Get("Authorization")
	}
	key, e := app.db.authenticateAgent(ctx, auth, app.client(r))
	if e != nil {
		reject(e)
		return
	}
	if !mcp && r.Method == "GET" {
		respond(w, 200, row{"api_version": "1", "tools": key.available()})
		return
	}
	if r.Method != "POST" {
		allow := "POST"
		if !mcp {
			allow = "GET, POST"
		}
		w.Header().Set("Allow", allow)
		reject(fault(405, "method_not_allowed", "Use POST. This stateless service does not provide an SSE stream."))
		return
	}
	if mediaType(r) != "application/json" {
		reject(fault(415, "unsupported_media_type", "Content-Type must be application/json."))
		return
	}
	raw, e := bodyBytes(r, 256<<10)
	if e != nil {
		reject(e)
		return
	}
	parsed, e := readJSON(raw)
	if e != nil {
		if mcp {
			rpcError(-32700, "Parse error", 400)
		} else {
			reject(fault(400, "invalid_json", "Malformed JSON."))
		}
		return
	}
	input := obj(parsed)
	if input == nil {
		reject(fault(400, "invalid_request", "Expected one JSON object. Batches are not supported."))
		return
	}
	if !mcp {
		if len(omit(input, "tool", "arguments")) != 0 {
			reject(invalid("Expected only tool and arguments."))
			return
		}
		result, e := app.db.callTool(ctx, key, str(input["tool"]), coalesce(input["arguments"], row{}))
		if e != nil {
			reject(e)
			return
		}
		respond(w, 200, row{"success": true, "result": result})
		return
	}
	id, hasID := input["id"]
	method, valid := input["method"].(string)
	if input["jsonrpc"] != "2.0" || !valid || hasID && typeOf(id) != "integer" && typeOf(id) != "string" {
		rpcError(-32600, "Invalid Request", 400)
		return
	}
	requestID = id
	params := obj(coalesce(input["params"], row{}))
	if params == nil {
		rpcError(-32602, "params must be an object", 400)
		return
	}
	modern, envelopeErr := mcpEnvelope(r, method, params)
	if envelopeErr != nil {
		respond(w, http.StatusBadRequest, row{"jsonrpc": "2.0", "id": id, "error": envelopeErr})
		return
	}
	if !hasID {
		if strings.HasPrefix(method, "notifications/") {
			w.WriteHeader(202)
		} else {
			reject(fault(400, "invalid_notification", "Only notification methods may omit id."))
		}
		return
	}
	result := row{}
	if modern && (method == "initialize" || method == "ping") {
		rpcError(-32601, "Method not found", http.StatusNotFound)
		return
	}
	switch method {
	case "server/discover":
		if !modern {
			rpcError(-32601, "Method not found", http.StatusNotFound)
			return
		}
		result = row{"supportedVersions": protocols, "capabilities": row{"tools": row{}}, "instructions": agentInstructions}
	case "initialize":
		ver := str(params["protocolVersion"])
		if !slices.Contains(protocols[1:], ver) {
			ver = protocols[1]
		}
		result = row{"protocolVersion": ver, "capabilities": row{"tools": row{}}, "serverInfo": serverInfo(), "instructions": agentInstructions}
	case "ping":
	case "tools/list":
		if params["cursor"] != nil {
			rpcError(-32602, "This catalog does not issue cursors.", http.StatusBadRequest)
			return
		}
		result["tools"] = key.available()
	case "tools/call":
		if modern && (toolByName[str(params["name"])] == nil || params["arguments"] != nil && obj(params["arguments"]) == nil) {
			rpcError(-32602, "Unknown tool or invalid call parameters.", http.StatusBadRequest)
			return
		}
		data, e := app.db.callTool(ctx, key, str(params["name"]), coalesce(params["arguments"], row{}))
		if e != nil {
			p := explain(e)
			if p.Status >= 500 || p.Status == 401 {
				reject(p)
				return
			}
			data = row{"error": p}
		}
		result = row{"content": []row{{"type": "text", "text": compact(data)}}, "structuredContent": data, "isError": e != nil}
	default:
		status := http.StatusOK
		if modern {
			status = http.StatusNotFound
		}
		rpcError(-32601, "Method not found", status)
		return
	}
	if modern {
		completeResult(method, result)
	}
	respond(w, 200, row{"jsonrpc": "2.0", "id": id, "result": result})
}
