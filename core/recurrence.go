package main

import (
	"math"
	"time"
)

// All values are account-local dates. UTC is used only as a civil calendar,
// so a daylight saving transition cannot change a cycle length.
func parseDate(s string) (time.Time, bool) {
	d, e := time.Parse(time.DateOnly, s)
	return d, e == nil && d.Year() > 0
}
func validDate(s string) bool     { _, ok := parseDate(s); return ok }
func iso(d time.Time) string      { return d.Format(time.DateOnly) }
func days(from, to time.Time) int { return int((to.Unix() - from.Unix()) / 86400) }

type schedule struct {
	cycle, frequency   int
	start, due, anchor time.Time
	hasStart, valid    bool
}

func recurrence(r row) schedule {
	s := schedule{cycle: integer(r["cycle"]), frequency: integer(r["frequency"])}
	s.due, s.valid = parseDate(str(r["next_payment"]))
	s.start, s.hasStart = parseDate(str(r["start_date"]))
	if !s.hasStart {
		s.start = s.due
	}
	s.anchor = s.due
	if !s.valid || s.cycle < 1 || s.cycle > 5 || s.cycle != 5 && (s.frequency < 1 || s.frequency > 1000000) {
		s.valid = false
		return s
	}
	if s.hasStart && s.occurrence(s.due) > 0 {
		s.anchor = s.start
	}
	if anchor, ok := parseDate(str(r["anchor_date"])); ok && (s.cycle == 3 || s.cycle == 4) && s.at(s.due, anchor, 0).Equal(s.due) {
		s.anchor = anchor
	}
	return s
}

// Move k complete periods using the original day, even after a short month.
// Construct day 1 before clamping. time.AddDate on Jan 31 would skip February.
func (s schedule) at(base, anchor time.Time, k int) time.Time {
	n := k * s.frequency
	switch s.cycle {
	case 1:
		return base.AddDate(0, 0, n)
	case 2:
		return base.AddDate(0, 0, n*7)
	case 3, 4:
		year, month, _ := base.Date()
		if s.cycle == 3 {
			month += time.Month(n)
		} else {
			year += n
			month = anchor.Month()
		}
		last := time.Date(year, month+1, 0, 0, 0, 0, 0, time.UTC)
		return time.Date(year, month, min(anchor.Day(), last.Day()), 0, 0, 0, 0, time.UTC)
	}
	return base
}

// Number of whole calendar periods, rounded down even for earlier dates.
func (s schedule) distance(from, to time.Time) int {
	var n, step int
	step = s.frequency
	switch s.cycle {
	case 1:
		n = days(from, to)
	case 2:
		n = days(from, to)
		step *= 7
	case 3:
		n = 12*(to.Year()-from.Year()) + int(to.Month()-from.Month())
	case 4:
		n = to.Year() - from.Year()
	default:
		return 0
	}
	if n < 0 {
		return -((-n + step - 1) / step)
	}
	return n / step
}
func (s schedule) occurrence(d time.Time) int {
	if !s.valid || d.Before(s.start) {
		return 0
	}
	if d.Equal(s.start) {
		return 1
	}
	if !s.hasStart || s.cycle == 5 {
		return 0
	}
	k := s.distance(s.start, d)
	if s.at(s.start, s.start, k).Equal(d) {
		return k + 1
	}
	return 0
}

type window struct {
	Available bool   `json:"available"`
	Start     string `json:"cycle_start"`
	End       string `json:"cycle_end"`
	Total     int    `json:"total_days"`
	Remaining int    `json:"remaining_days"`
	Progress  int    `json:"progress"`
}

func (s schedule) window(today time.Time) window {
	if !s.valid || s.cycle == 5 {
		return window{}
	}
	start := s.at(s.due, s.anchor, -1)
	if s.hasStart && start.Before(s.start) {
		start = s.start
	}
	if start.Year() < 1 || start.Year() > 9999 {
		return window{}
	}
	total := max(1, days(start, s.due))
	remaining := max(0, min(total, days(today, s.due)))
	return window{true, iso(start), iso(s.due), total, remaining, 100 * (total - remaining) / total}
}

func (s schedule) dates(begin, end time.Time, years int) []string {
	dates := []string{}
	if !s.valid || !s.start.Before(end) || !begin.Before(end) {
		return dates
	}
	if s.cycle == 5 {
		if !s.due.Before(s.start) && !s.due.Before(begin) && s.due.Before(end) {
			dates = append(dates, iso(s.due))
		}
		return dates
	}
	last := s.due.AddDate(years, 0, 0)
	if begin.After(last) {
		return dates
	}
	// Jump to the requested month. Work scales with the output, not the age
	// of the account or the distance to a manually deferred payment.
	for k := s.distance(s.due, begin); ; k++ {
		d := s.at(s.due, s.anchor, k)
		if !d.Before(end) || d.After(last) {
			break
		}
		if !d.Before(begin) && !d.Before(s.start) {
			dates = append(dates, iso(d))
		}
	}
	return dates
}

// Match PHP's decimal half-up behavior for values represented as floats.
func rounded(n float64, places int) float64 {
	scale := math.Pow10(places)
	x := n * scale
	if math.Abs(x) < 1e14 {
		x = math.Nextafter(x, math.Copysign(math.Inf(1), x))
	}
	return math.Round(x) / scale
}
func priceAt(sub row, s schedule, rules []row, due string, rates map[int]row) row {
	amount, currency := number(sub["price"]), integer(sub["currency_id"])
	var matched row
	for _, rule := range rules {
		start, end := str(rule["start_date"]), str(rule["end_date"])
		ok := false
		switch str(rule["rule_type"]) {
		case "one_time":
			ok = due == start
		case "date_range":
			ok = (start == "" || due >= start) && (end == "" || due <= end)
		case "first_n_cycles":
			if d, valid := parseDate(due); valid {
				n := s.occurrence(d)
				ok = n > 0 && n <= integer(rule["max_cycles"])
			}
		}
		if ok {
			matched = rule
			amount, currency = number(rule["price"]), integer(rule["currency_id"])
			break
		}
	}
	fx := rates[currency]
	rate := number(fx["rate"])
	main := amount
	if rate > 0 {
		main /= rate
	}
	return row{"amount_original": rounded(amount, 2), "amount_main": rounded(main, 2), "currency_id": currency,
		"currency_code": str(fx["code"]), "fx_rate_to_main": rate, "matched_rule": matched}
}
