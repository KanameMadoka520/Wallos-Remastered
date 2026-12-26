package main

import (
	"encoding/base64"
	"net/http"
	"slices"
	"strings"
	"unicode/utf8"
)

// Legacy clients use initialize. The July 2026 HTTP transport has no
// handshake. Metadata, authority and protocol version belong to this POST.
const currentProtocol = "2026-07-28"
const protocolNS = "io.modelcontextprotocol/"

var protocols = []string{currentProtocol, "2025-11-25", "2025-06-18", "2025-03-26"}

func serverInfo() row { return row{"name": "wallos-remastered", "version": release} }

func nameHeader(value string) (string, bool) {
	for _, v := range value {
		if v < 32 || v > 126 {
			return "", false
		}
	}
	const prefix = "=?base64?"
	if strings.HasPrefix(value, prefix) && strings.HasSuffix(value, "?=") {
		b, e := base64.StdEncoding.Strict().DecodeString(strings.TrimSuffix(strings.TrimPrefix(value, prefix), "?="))
		return string(b), e == nil && utf8.Valid(b)
	}
	return value, true
}

// Return a protocol error before tool dispatch. Neither proxy routing fields
// nor clientInfo are credentials. Tool permissions come from the key only.
func mcpEnvelope(r *http.Request, method string, params row) (bool, row) {
	header := r.Header.Get("MCP-Protocol-Version")
	meta := obj(params["_meta"])
	body, ok := meta[protocolNS+"protocolVersion"].(string)
	mismatch := row{"code": -32020, "message": "Required MCP headers are missing or do not match the request."}
	malformed := row{"code": -32602, "message": "Provide protocolVersion and clientCapabilities in params._meta."}
	if len(r.Header.Values("MCP-Protocol-Version")) > 1 {
		return false, mismatch
	}
	if header != "" && !slices.Contains(protocols, header) {
		return false, row{"code": -32022, "message": "Unsupported protocol version", "data": row{"supported": protocols, "requested": header}}
	}
	modern := header == currentProtocol || body == currentProtocol
	if modern && (!ok || body == "") {
		return false, malformed
	}
	if modern && header == "" || body != "" && header != body {
		return false, mismatch
	}
	if modern && obj(meta[protocolNS+"clientCapabilities"]) == nil {
		return false, malformed
	}
	if supplied := r.Header.Values("Mcp-Method"); modern || len(supplied) != 0 {
		if len(supplied) != 1 || method == "" || supplied[0] != method {
			return false, mismatch
		}
	}
	named := method == "tools/call" || method == "resources/read" || method == "prompts/get"
	if supplied := r.Header.Values("Mcp-Name"); modern && named || len(supplied) != 0 {
		if !named || len(supplied) != 1 {
			return false, mismatch
		}
		expected := params["name"]
		if method == "resources/read" {
			expected = params["uri"]
		}
		value, valid := nameHeader(supplied[0])
		if !valid || value == "" || value != expected {
			return false, mismatch
		}
	}
	return modern, nil
}
func completeResult(method string, result row) {
	result["resultType"] = "complete"
	result["_meta"] = row{protocolNS + "serverInfo": serverInfo()}
	if method == "server/discover" || method == "tools/list" {
		// Capabilities can change when a client switches API keys.
		result["cacheScope"] = "private"
		result["ttlMs"] = 0
	}
}
