package main

import (
	"cmp"
	"slices"
	"strconv"
	"strings"
)

// Small lists keep the instant local search and drag interaction. At larger
// sizes each page fits inside the 50-item atomic bulk action limit.
const cardPageSize = 48
const cardPageThreshold = 2 * cardPageSize

type cardWindow struct {
	Enabled           bool `json:"enabled"`
	Paged             bool `json:"paged"`
	Current           int  `json:"current"`
	Pages             int  `json:"pages"`
	First             int  `json:"first"`
	Last              int  `json:"last"`
	Total             int  `json:"total"`
	requested, search string
}

func (p *page) newCardWindow(full bool) *cardWindow {
	query := p.r.URL.Query()
	requested := query.Get("card_page")
	// Old standalone fragment consumers expect all cards, even in large accounts.
	if requested == "" && !full {
		requested = "all"
	}
	w := &cardWindow{requested: requested}
	if !p.get() {
		w.search = strings.ToLower(strings.TrimSpace(str(p.rowIn["card_search"])))
		if len(w.search) > 1024 {
			fail(invalid("Search text too long."))
		}
	}
	return w
}

// Filter by the already displayable name so screenshot privacy cannot be
// bypassed by observing the number of matches. The search term stays out of URLs.
func (w *cardWindow) selectPage(list []row, displayName func(row) string) []row {
	w.Enabled = len(list) > cardPageThreshold
	w.Paged = w.Enabled && w.requested != "all"
	if w.Paged && w.search != "" {
		matches := make([]row, 0)
		for _, r := range list {
			if strings.Contains(strings.ToLower(displayName(r)), w.search) {
				matches = append(matches, r)
			}
		}
		list = matches
	}
	w.Total = len(list)
	w.First, w.Last, w.Pages, w.Current = 1, w.Total, 1, 1
	if w.Total == 0 {
		w.First = 0
	}
	if w.Paged {
		n, err := strconv.Atoi(w.requested)
		if err != nil {
			n = 1
		}
		w.Pages = max(1, (w.Total+cardPageSize-1)/cardPageSize)
		w.Current = min(max(n, 1), w.Pages)
		start := (w.Current - 1) * cardPageSize
		w.Last = min(start+cardPageSize, w.Total)
		if w.Total > 0 {
			w.First = start + 1
		}
		return list[start:w.Last]
	}
	return list
}

// The common sorts already come from the database, with one-time purchases
// grouped last by the UI. Limit pricing, ledger and media to the current page.
// Ledger-based sorts need the full payment history before selecting a page.
func (p *page) selectCards(w *cardWindow, refs row, full, privacy bool, subs []row) []row {
	if len(subs) > cardPageThreshold {
		if full {
			// Menus apply to the entire selection, even if a member is
			// represented only on the last page.
			members, categories, methods := listIndex(refs["members"]), listIndex(refs["categories"]), listIndex(refs["paymentMethods"])
			mark := func(ref row) {
				if ref != nil {
					ref["count"] = 1
				}
			}
			for _, r := range subs {
				for _, id := range ints(r["payer_ids"]) {
					mark(members[id])
				}
				for _, id := range ints(r["category_ids"]) {
					mark(categories[id])
				}
				if !privacy {
					mark(methods[integer(r["payment_method_id"])])
				}
			}
		}
		if !privacy {
			slices.SortStableFunc(subs, func(a, b row) int {
				first, second := integer(a["cycle"]) == 5, integer(b["cycle"]) == 5
				if first == second {
					return 0
				}
				if first {
					return 1
				}
				return -1
			})
		}
	}
	return w.selectPage(subs, func(r row) string {
		if privacy {
			return str(p.masked(r)["name"])
		}
		return decoded(r["name"])
	})
}

// Rates are units of foreign currency per unit of the main currency.
// Older databases can lack a rate. Keep those amounts in their native units,
// matching the price fallback in the card renderer.
func priceInMain(sub row, fx map[int]row, mainID int) float64 {
	value, cid := number(sub["price"]), integer(sub["currency_id"])
	if rate := number(fx[cid]["rate"]); cid != mainID && positiveRate(rate) {
		return value / rate
	}
	return value
}

// Display preferences control only formatting. Compare in the same currency
// before pagination, including when a user prefers to see the original price.
func sortByPrice(subs []row, fx map[int]row, mainID int, bottom, monthly bool) {
	amounts := make(map[int]float64, len(subs))
	for _, sub := range subs {
		amount := priceInMain(sub, fx, mainID)
		if monthly && integer(sub["cycle"]) != 5 {
			amount = monthValue(sub, amount)
		}
		amounts[integer(sub["id"])] = amount
	}
	slices.SortStableFunc(subs, func(a, b row) int {
		if bottom {
			if c := cmp.Compare(integer(a["inactive"]), integer(b["inactive"])); c != 0 {
				return c
			}
		}
		return cmp.Compare(amounts[integer(b["id"])], amounts[integer(a["id"])])
	})
}
