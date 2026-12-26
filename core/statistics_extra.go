package main

import (
	"cmp"
	"maps"
	"math"
	"slices"
	"strconv"
	"strings"
	"time"
)

// Equal-width bins with Sturges' rule adapt to both low-value and
// high-denomination currencies. The last interval includes its upper edge.
func priceHistogram(prices []float64) []row {
	clean := make([]float64, 0, len(prices))
	for _, v := range prices {
		if v >= 0 && !math.IsNaN(v) && !math.IsInf(v, 0) {
			clean = append(clean, v)
		}
	}
	if len(clean) == 0 {
		return []row{}
	}
	low, high := slices.Min(clean), slices.Max(clean)
	if low == high {
		return []row{{"label": strconv.FormatFloat(low, 'f', -1, 64), "y": len(clean)}}
	}
	count := min(20, int(math.Ceil(math.Log2(float64(len(clean)))+1)))
	width := (high - low) / float64(count)
	bins := make([]int, count)
	for _, v := range clean {
		index := (v - low) / (high - low) * float64(count)
		// Keep exact edges stable after multiplying every price by a rate.
		if nearest := math.Round(index); math.Abs(index-nearest) < 1e-12 {
			index = nearest
		}
		bins[min(count-1, max(0, int(index)))]++
	}
	precision := max(0, min(10, int(math.Ceil(-math.Log10(width)))+2))
	label := func(n float64) string {
		s := strconv.FormatFloat(n, 'f', precision, 64)
		if precision > 0 {
			s = strings.TrimRight(strings.TrimRight(s, "0"), ".")
		}
		return s
	}
	points := make([]row, 0, count)
	for i, n := range bins {
		a, b := low+float64(i)*width, low+float64(i+1)*width
		if i == count-1 {
			b = high
		}
		points = append(points, row{"label": label(a) + "–" + label(b), "y": n})
	}
	return points
}

func rankPoints(points []row) {
	slices.SortStableFunc(points, func(a, b row) int {
		return cmp.Or(cmp.Compare(number(b["y"]), number(a["y"])), strings.Compare(str(a["label"]), str(b["label"])), cmp.Compare(integer(a["id"]), integer(b["id"])))
	})
}

func costSplit(parts map[string]float64) []row {
	points := []row{}
	for key, v := range parts {
		if v > 0 {
			points = append(points, row{"label": key, "y": rounded(v, 2)})
		}
	}
	rankPoints(points)
	return points
}

// The all-time estimate deliberately uses today's base price, not historical
// payments. Keep the two concepts separate in the API and in chart captions.
func costInsights(today time.Time, stats row, rates map[int]row, main int, budget float64) row {
	shares := stats["shares"].(map[int]float64)
	cycles, currencies := map[string]float64{}, map[string]float64{}
	years := map[string]int{}
	prices := []float64{}
	lifetime := []row{}
	totalAge, totalLifetime, monthly := 0., 0., 0.
	manual, missingRate, recurring := 0, 0, 0
	var cheapest, oldest row
	for _, sub := range stats["subscriptions"].([]row) {
		start, started := parseDate(str(sub["start_date"]))
		started = started && !start.After(today)
		if started {
			years[start.Format("2006")]++
		}
		if truth(sub["inactive"]) || integer(sub["cycle"]) == 5 {
			continue
		}
		recurring++
		if !truth(sub["auto_renew"]) {
			manual++
		}
		id, cid := integer(sub["id"]), integer(sub["currency_id"])
		rate := number(rates[cid]["rate"])
		if cid == main {
			rate = 1
		}
		if !positiveRate(rate) {
			missingRate++
			continue
		}
		value := monthValue(sub, number(sub["price"])/rate) * shares[id]
		prices = append(prices, value)
		monthly += value
		cycles[str(sub["cycle"])] += value
		currencies[str(rates[cid]["code"])] += value
		name := decoded(sub["name"])
		if cheapest == nil || value < number(cheapest["monthly"]) {
			cheapest = row{"name": name, "id": id, "monthly": value}
		}
		if !started {
			continue
		}
		length := float64(days(start, today))
		age := length / 365.25
		amount := value * length / 30.44
		totalAge += age
		totalLifetime += amount
		lifetime = append(lifetime, row{"label": name, "id": id, "y": rounded(amount, 2)})
		if oldest == nil || age > number(oldest["years"]) {
			oldest = row{"name": name, "id": id, "years": age, "start_date": iso(start)}
		}
	}
	rankPoints(lifetime)
	newPerYear := []row{}
	for _, year := range slices.Sorted(maps.Keys(years)) {
		newPerYear = append(newPerYear, row{"label": year, "y": years[year]})
	}
	out := row{
		"currency": rates[main]["code"], "reference_date": iso(today), "missing_rate_count": missingRate, "active_recurring": recurring,
		"monthly": rounded(monthly, 2), "cost_per_day": rounded(monthly*12/365.25, 2), "manual_renewals": manual,
		"monthly_by_cycle_id": costSplit(cycles), "monthly_by_currency": costSplit(currencies), "monthly_price_histogram": priceHistogram(prices),
		"new_by_start_year": newPerYear, "lifetime_estimate": rounded(totalLifetime, 2), "lifetime_estimate_top": lifetime[:min(10, len(lifetime))],
	}
	if cheapest != nil {
		cheapest["monthly"] = rounded(number(cheapest["monthly"]), 2)
		out["cheapest"] = cheapest
	}
	if oldest != nil {
		oldest["years"] = rounded(number(oldest["years"]), 1)
		out["oldest"] = oldest
		out["average_age_years"] = rounded(totalAge/float64(len(lifetime)), 1)
	}
	projection := stats["projection"].(map[string]float64)
	peak := 0.
	over := 0
	for i := 1; i <= 12; i++ {
		key := monthStart(today).AddDate(0, i, 0).Format("2006-01")
		value := rounded(projection[key], 2)
		if value > peak {
			peak = value
			out["peak_month"] = row{"month": key, "forecast": peak}
		}
		if budget > 0 && value > budget {
			over++
		}
	}
	if budget > 0 && peak > 0 {
		out["months_over_budget"] = over
	}
	return out
}

func (u *unit) agentStatisticsSummary() row {
	snap := u.snap(filters{})
	source := &analysisSource{}
	stats, err := snap.analyze(source)
	fail(err)
	return costInsights(u.today(), stats, source.rates, int(snap.mainID), number(u.budget()["budget"]))
}
