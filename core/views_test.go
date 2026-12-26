package main

import "testing"

func TestPageTemplates(t *testing.T) {
	if e := parseViews(); e != nil {
		t.Fatal(e)
	}
}
