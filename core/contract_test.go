package main

import (
	"strings"
	"testing"
)

func TestContract(t *testing.T) {
	v, e := readJSON([]byte(`{"z":[1.0,1e-8,0.0,1234.56],"a":{},"b":"<您好/🌐>&"}`))
	if e != nil {
		t.Fatal(e)
	}
	if s := canonical(v); s != `{"a":{},"b":"<\u60a8\u597d\/\ud83c\udf10>&","z":[1.0,1.0e-8,0.0,1234.56]}` {
		t.Fatal(s)
	}
	for _, s := range []string{"{", "[]{}", `{"a":1,"a":2}`, "1e9999", strings.Repeat("[", 65) + strings.Repeat("]", 65)} {
		if _, e := readJSON([]byte(s)); e == nil {
			t.Fatal(s)
		}
	}
	for _, tool := range catalog {
		if obj(tool["annotations"])["readOnlyHint"] == false {
			for _, k := range []string{"request_id", "dry_run"} {
				if obj(obj(tool["inputSchema"])["properties"])[k] == nil {
					t.Fatal(tool["name"], k)
				}
			}
		}
	}
}
