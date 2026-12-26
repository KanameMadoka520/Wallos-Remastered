package main

import (
	"context"
	"net/http"
	"net/url"
	"regexp"
	"strconv"
	"strings"
	"time"
)

var fiatCode = regexp.MustCompile("^[A-Z]{3}$")

type rateQuote struct {
	values map[string]float64
	usage  row
}

func exchangeError() error {
	return fault(502, "exchange_failed", "No usable exchange rates. Previous rates have been preserved.")
}
func readRates(provider int, base string, b []byte, headers http.Header) (rateQuote, error) {
	out := rateQuote{values: map[string]float64{}}
	value, e := readJSON(b)
	if e != nil {
		return out, exchangeError()
	}
	put := func(code string, v any) {
		code = strings.ToUpper(code)
		if fiatCode.MatchString(code) && positiveRate(v) {
			out.values[code] = number(v)
		}
	}
	if provider == 2 {
		for _, item := range array(value) {
			rate := obj(item)
			if filled(rate["base"], base) == base {
				put(str(rate["quote"]), rate["rate"])
			}
		}
	} else {
		data := obj(value)
		expected := "EUR"
		if provider == 3 {
			if data["result"] != "success" || filled(data["base_code"], base) != base {
				return out, exchangeError()
			}
			expected = base
		} else if !truth(data["success"]) || filled(data["base"], expected) != expected {
			return out, exchangeError()
		}
		for code, v := range obj(data["rates"]) {
			put(code, v)
		}
		if len(out.values) == 0 {
			return out, exchangeError()
		}
		out.values[expected] = 1
		if provider == 1 {
			limit, e1 := strconv.Atoi(headers.Get("x-ratelimit-limit-month"))
			remaining, e2 := strconv.Atoi(headers.Get("x-ratelimit-remaining-month"))
			if e1 == nil && e2 == nil && limit > 0 && remaining >= 0 && remaining <= limit {
				out.usage = row{"used": limit - remaining, "total": limit}
			}
		}
		if expected != base {
			rate := out.values[base]
			if !positiveRate(rate) {
				return out, exchangeError()
			}
			for code, n := range out.values {
				if !positiveRate(n / rate) {
					return out, exchangeError()
				}
				out.values[code] = n / rate
			}
		}
	}
	if len(out.values) == 0 {
		return out, exchangeError()
	}
	out.values[base] = 1
	return out, nil
}
func loadRates(ctx context.Context, cfg row, base string) (rateQuote, error) {
	provider, key := integer(cfg["provider"]), str(cfg["api_key"])
	if !fiatCode.MatchString(base) || provider < 0 || provider > 3 || provider < 2 && (key == "" || !simpleValue(key, 1024)) {
		return rateQuote{}, invalid("Check the provider, base currency and API key.")
	}
	endpoint := []string{"https://data.fixer.io/api/latest?base=EUR&access_key=" + url.QueryEscape(key),
		"https://api.apilayer.com/fixer/latest?base=EUR",
		"https://api.frankfurter.dev/v2/rates?base=" + base,
		"https://allratestoday.com/api/open/latest/" + base}[provider]
	req, e := http.NewRequestWithContext(ctx, "GET", endpoint, nil)
	if e != nil {
		return rateQuote{}, exchangeError()
	}
	if provider == 1 {
		req.Header.Set("apikey", key)
	}
	req.Header.Set("User-Agent", "Wallos/"+release)
	resp, e := destinations{}.client(15 * time.Second).Do(req)
	if e != nil {
		return rateQuote{}, exchangeError()
	}
	defer resp.Body.Close()
	if resp.StatusCode != 200 {
		return rateQuote{}, exchangeError()
	}
	b, e := readLimit(resp.Body, 2<<20)
	if e != nil {
		return rateQuote{}, exchangeError()
	}
	return readRates(provider, base, b, resp.Header)
}
func (u *unit) exchangeState() row {
	rows := u.rows("SELECT id,code,rate FROM currencies WHERE user_id=? ORDER BY id", u.uid)
	base := u.val("SELECT c.code FROM user a JOIN currencies c ON c.user_id=a.id AND c.id=a.main_currency WHERE a.id=?", u.uid)
	return row{"base": base, "currencies": rows, "provider": u.ownedSetting("fixer")}
}
func (u *unit) applyRates(snapshot row, quote rateQuote) row {
	if version(snapshot) != version(u.exchangeState()) {
		fail(conflict())
	}
	rows := snapshot["currencies"].([]row)
	base := str(snapshot["base"])
	changed := 0
	skipped := []string{}
	for _, c := range rows {
		code := strings.ToUpper(str(c["code"]))
		rate, ok := quote.values[code]
		if !ok || !positiveRate(rate) {
			skipped = append(skipped, code)
			continue
		}
		u.exec("UPDATE currencies SET rate=? WHERE id=? AND user_id=?", strconv.FormatFloat(rate, 'f', -1, 64), c["id"], u.uid)
		if code != base {
			changed++
		}
	}
	if changed == 0 && len(rows) > 1 {
		fail(exchangeError())
	}
	u.updateSetting("last_exchange_update", row{"date": iso(u.now)})
	if quote.usage != nil {
		u.updateSetting("exchange_usage", quote.usage)
	}
	return row{"updated": changed, "skipped": skipped, "date": iso(u.now)}
}
func (p *page) exchange() {
	p.privateGuard()
	switch p.path {
	case "endpoints/settings/fixer_usage":
		var usage row
		p.read(func(u *unit) { usage = pick(u.ownedSetting("exchange_usage"), "used", "total") })
		if len(usage) == 0 {
			p.json(row{"success": false})
			return
		}
		p.success(usage)
	case "endpoints/currency/fixer_api_key":
		provider := strictInt(coalesce(p.rowIn["provider"], 0), 0, 3)
		key := trimmed(p.rowIn["api_key"])
		var snapshot row
		p.read(func(u *unit) { snapshot = u.exchangeState() })
		old := obj(snapshot["provider"])
		if provider >= 2 {
			key = ""
		} else if (key == "" || key == "********") && integer(old["provider"]) == provider && !truth(p.rowIn["clear"]) {
			key = str(old["api_key"])
		}
		cfg := row{"provider": provider, "api_key": key}
		var quote rateQuote
		validate := provider < 2 && key != "" && (key != old["api_key"] || provider != integer(old["provider"]))
		if validate {
			var e error
			quote, e = loadRates(p.ctx, cfg, str(snapshot["base"]))
			fail(e)
		}
		if provider < 2 && key == "" && !truth(p.rowIn["clear"]) {
			fail(invalid("Enter the API key for this provider."))
		}
		result := row{"message": p.t("currency_provider_saved", "Exchange rate provider saved."), "configured": provider >= 2 || key != ""}
		p.write(func(u *unit) {
			if version(snapshot) != version(u.exchangeState()) {
				fail(conflict())
			}
			u.exec("DELETE FROM exchange_usage WHERE user_id=?", u.uid)
			u.exec("DELETE FROM last_exchange_update WHERE user_id=?", u.uid)
			if validate {
				result = merge(result, u.applyRates(snapshot, quote))
			}
			u.exec("DELETE FROM fixer WHERE user_id=?", u.uid)
			if provider >= 2 || key != "" {
				u.updateSetting("fixer", cfg)
			} else {
				u.updateSetting("settings", row{"convert_currency": 0})
			}
		})
		p.success(result)
	default:
		result := p.refreshRates(truth(p.rowIn["force"]))
		p.success(merge(result, row{"message": p.t("success")}))
	}
}
func (p *page) refreshRates(force bool) row {
	var snapshot row
	var today bool
	p.read(func(u *unit) {
		today = iso(u.now) == str(u.ownedSetting("last_exchange_update")["date"])
		if !today || force {
			snapshot = u.exchangeState()
		}
	})
	if today && !force {
		return row{"current": true, "date": iso(p.now)}
	}
	quote, e := loadRates(p.ctx, obj(snapshot["provider"]), str(snapshot["base"]))
	fail(e)
	var result row
	p.write(func(u *unit) { result = u.applyRates(snapshot, quote) })
	return result
}
