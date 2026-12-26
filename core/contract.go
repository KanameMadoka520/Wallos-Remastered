package main

import (
	"bytes"
	_ "embed"
	"encoding/json"
	"fmt"
	"io"
	"maps"
	"math"
	"regexp"
	"slices"
	"strconv"
	"strings"
	"unicode/utf16"
	"unicode/utf8"
)

//go:embed catalog.json
var catalogBytes []byte
var catalog []row
var toolByName = map[string]row{}
var schemaPatterns = map[string]*regexp.Regexp{}

func init() {
	if e := json.Unmarshal(catalogBytes, &catalog); e != nil {
		panic(e)
	}
	var prepare func(any)
	prepare = func(v any) {
		if p, ok := v.(row); ok {
			if s, ok := p["pattern"].(string); ok {
				schemaPatterns[s] = regexp.MustCompile(s)
			}
			for _, w := range p {
				prepare(w)
			}
		}
		for _, w := range array(v) {
			prepare(w)
		}
	}
	for _, tool := range catalog {
		name := str(tool["name"])
		if toolByName[name] != nil || !strings.HasPrefix(name, "wallos_") {
			panic("invalid agent catalog")
		}
		toolByName[name] = tool
		prepare(tool["inputSchema"])
	}
}

// Strict single JSON value, retaining integer vs decimal representation for
// optimistic concurrency and idempotency across the legacy upgrade.
func readJSON(b []byte) (v any, err error) {
	if !utf8.Valid(b) {
		return nil, invalid("Expected UTF-8.")
	}
	dec := json.NewDecoder(bytes.NewReader(b))
	dec.UseNumber()
	var parse func(int) any
	parse = func(depth int) any {
		if depth > 64 {
			fail(invalid("Too many nested values."))
		}
		token, e := dec.Token()
		fail(e)
		switch x := token.(type) {
		case json.Delim:
			switch x {
			case '{':
				o := row{}
				for dec.More() {
					key, e := dec.Token()
					fail(e)
					k, ok := key.(string)
					if !ok {
						fail(invalid("Invalid JSON object."))
					}
					if _, ok = o[k]; ok {
						fail(invalid("Repeated field."))
					}
					o[k] = parse(depth + 1)
				}
				_, e = dec.Token()
				fail(e)
				return o
			case '[':
				a := []any{}
				for dec.More() {
					a = append(a, parse(depth+1))
				}
				_, e = dec.Token()
				fail(e)
				return a
			}
			fail(invalid("Invalid delimiter."))
		case json.Number:
			if i, e := x.Int64(); e == nil {
				return int(i)
			}
			f, e := x.Float64()
			fail(e)
			return f
		}
		return token
	}
	err = capture(func() {
		v = parse(1)
		if _, e := dec.Token(); e != io.EOF {
			fail(invalid("Trailing JSON."))
		}
	})
	return
}

func typeOf(v any) string {
	switch v.(type) {
	case nil:
		return "null"
	case bool:
		return "boolean"
	case int, int64:
		return "integer"
	case float64:
		return "number"
	case string:
		return "string"
	case row:
		return "object"
	case []any, []int, []row:
		return "array"
	}
	return "unsupported"
}
func validate(v any, schema row, path string) {
	bad := func(reason string) { fail(invalid(path + ": " + reason + ".")) }
	typ := typeOf(v)
	allowed := func(k string) bool { return str(schema["type"]) == k || slices.Contains(array(schema["type"]), any(k)) }
	if !allowed(typ) && !(typ == "integer" && allowed("number")) {
		bad("unexpected type")
	}
	if v == nil {
		return
	}
	if enum := array(schema["enum"]); len(enum) > 0 && !slices.ContainsFunc(enum, func(a any) bool { return str(a) == str(v) }) {
		bad("unsupported value")
	}
	switch typ {
	case "object":
		r := obj(v)
		props := obj(schema["properties"])
		for _, k := range array(schema["required"]) {
			if _, ok := r[str(k)]; !ok {
				bad("missing " + str(k))
			}
		}
		for k, w := range r {
			child := obj(props[k])
			if child == nil {
				bad("unknown field")
			}
			validate(w, child, path+"."+k)
		}
	case "array":
		a := array(v)
		if len(a) < integer(schema["minItems"]) || len(a) > integer(coalesce(schema["maxItems"], 1000)) {
			bad("invalid array length")
		}
		for _, w := range a {
			validate(w, obj(schema["items"]), path+"[]")
		}
	case "string":
		s := str(v)
		if !utf8.ValidString(s) || strings.ContainsRune(s, 0) || len(s) < integer(schema["minLength"]) || len(s) > integer(coalesce(schema["maxLength"], 100000)) {
			bad("invalid UTF-8 or length in bytes")
		}
		if p := schemaPatterns[str(schema["pattern"])]; p != nil && !p.MatchString(s) {
			bad("invalid format")
		}
		if schema["format"] == "date" && !validDate(s) {
			bad("expected a real YYYY-MM-DD date")
		}
	case "integer", "number":
		x := number(v)
		if math.IsNaN(x) || math.IsInf(x, 0) || schema["minimum"] != nil && x < number(schema["minimum"]) || schema["maximum"] != nil && x > number(schema["maximum"]) || schema["exclusiveMinimum"] != nil && x <= number(schema["exclusiveMinimum"]) {
			bad("out of range")
		}
	}
}

// Mirror the original sorted JSON hash, including escaped Unicode, slashes
// and zero fractions. Old clients can finish in-flight operations after upgrade.
func canonical(v any) string {
	var b strings.Builder
	var emit func(any)
	emit = func(x any) {
		switch n := x.(type) {
		case row:
			b.WriteByte('{')
			for i, k := range slices.Sorted(maps.Keys(n)) {
				if i > 0 {
					b.WriteByte(',')
				}
				emit(k)
				b.WriteByte(':')
				emit(n[k])
			}
			b.WriteByte('}')
		case []int, []any, []row:
			b.WriteByte('[')
			for i, item := range array(n) {
				if i > 0 {
					b.WriteByte(',')
				}
				emit(item)
			}
			b.WriteByte(']')
		case string:
			b.WriteByte('"')
			for _, ch := range n {
				switch ch {
				case '"', '/', '\\':
					b.WriteByte('\\')
					b.WriteRune(ch)
				case '\n':
					b.WriteString("\\n")
				case '\r':
					b.WriteString("\\r")
				case '\t':
					b.WriteString("\\t")
				case '\b':
					b.WriteString("\\b")
				case '\f':
					b.WriteString("\\f")
				default:
					if ch >= 32 && ch < 128 {
						b.WriteRune(ch)
					} else if ch <= 0xffff {
						fmt.Fprintf(&b, "\\u%04x", ch)
					} else {
						a, c := utf16.EncodeRune(ch)
						fmt.Fprintf(&b, "\\u%04x\\u%04x", a, c)
					}
				}
			}
			b.WriteByte('"')
		case float64:
			f := math.Abs(n)
			if f >= 1e17 || f > 0 && f < 1e-4 {
				parts := strings.Split(strconv.FormatFloat(n, 'e', -1, 64), "e")
				b.WriteString(parts[0])
				if !strings.Contains(parts[0], ".") {
					b.WriteString(".0")
				}
				fmt.Fprintf(&b, "e%+d", integer(parts[1]))
			} else {
				b.WriteString(strconv.FormatFloat(n, 'f', -1, 64))
				if math.Trunc(n) == n {
					b.WriteString(".0")
				}
			}
		case int, int64:
			b.WriteString(str(n))
		case nil:
			b.WriteString("null")
		case bool:
			b.WriteString(strconv.FormatBool(n))
		default:
			panic(fmt.Sprintf("invalid contract type %T", n))
		}
	}
	emit(v)
	return b.String()
}
func version(v any) string { return hashText(canonical(v)) }
func checkVersion(v any, expected any) {
	if !same(version(v), str(expected)) {
		fail(conflict())
	}
}
func versioned(v row) row { return merge(v, row{"version": version(v)}) }
