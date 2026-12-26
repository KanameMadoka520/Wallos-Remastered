package main

import (
	"context"
	"fmt"
	"log"
	"net/url"
	"slices"
	"strings"
	"time"
)

// A slot is claimed durably before any external delivery. Two processes or a
// repeated hour after a DST transition must not both send the same reminder.
func (a *application) scheduled(ctx context.Context, key, slot string, fn func()) {
	// Skip completed slots on subsequent ticks without competing for the writer.
	seen, err := rowsOf(ctx, a.db.read, "SELECT 1 FROM job_runs WHERE job=? AND scheduled_for=?", key, slot)
	fail(err)
	if len(seen) != 0 {
		return
	}
	claimed := false
	fail(a.db.with(ctx, 0, true, func(u *unit) {
		u.exec("INSERT OR IGNORE INTO job_runs(job,scheduled_for,started_at,outcome) VALUES(?,?,unixepoch(),'running')", key, slot)
		claimed = integer(u.val("SELECT changes()")) == 1
	}))
	if !claimed {
		return
	}
	status := "ok"
	if e := capture(fn); e != nil {
		status = explain(e).Code
		log.Printf("scheduled task %s failed (%s)", strings.Split(key, "/")[0], status)
	}
	fail(a.db.with(ctx, 0, true, func(u *unit) {
		u.exec("UPDATE job_runs SET outcome=?,finished_at=unixepoch() WHERE job=? AND scheduled_for=?", status, key, slot)
	}))
}
func (a *application) schedule(ctx context.Context) {
	ticker := time.NewTicker(time.Minute)
	defer ticker.Stop()
	for {
		a.safeTick(ctx, time.Now())
		select {
		case <-ctx.Done():
			return
		case <-ticker.C:
		}
	}
}
func (a *application) safeTick(parent context.Context, now time.Time) {
	defer func() {
		if v := recover(); v != nil {
			log.Printf("scheduling error (%T)", v)
		}
	}()
	ctx, cancel := context.WithTimeout(parent, 30*time.Minute)
	defer cancel()
	a.db.gate.RLock()
	defer a.db.gate.RUnlock()
	if a.db.unavailable.Load() {
		return
	}
	if e := capture(func() { a.tick(ctx, now) }); e != nil && parent.Err() == nil {
		log.Printf("scheduler: %s", explain(e).Code)
	}
}

var userJobs = []string{"renew", "exchange", "cost-history", "reminders", "cancellations", "ai-weekly", "ai-monthly"}

func userJobDue(task string, now time.Time) bool {
	hour, minute := now.Hour(), now.Minute()
	switch task {
	case "renew":
		return hour >= 1 && hour < 3
	case "exchange":
		return hour == 2
	case "reminders":
		return hour == 9
	case "cancellations":
		return hour == 8
	case "cost-history":
		return now.Weekday() == time.Monday && (hour == 1 && minute >= 30 || hour == 2)
	case "ai-weekly":
		return now.Weekday() == time.Monday && hour == 3 && minute >= 30
	case "ai-monthly":
		return now.Day() == 1 && hour == 4
	}
	return false
}
func (a *application) jobAccounts(ctx context.Context) []row {
	users, e := rowsOf(ctx, a.db.read, `SELECT a.id,a.email,a.language,a.main_currency,a.user_group,a.session_version,
  (SELECT user_timezone FROM settings s WHERE s.user_id=a.id ORDER BY s.rowid LIMIT 1) AS zone,
  (SELECT run_schedule FROM ai_settings ai WHERE ai.user_id=a.id AND ai.is_active=1 AND ai.enabled=1 LIMIT 1) AS ai,
  EXISTS(SELECT 1 FROM fixer f WHERE f.user_id=a.id AND (f.provider IN (2,3) OR length(f.api_key)>0)) AS has_provider
  FROM user a WHERE a.account_status='active' ORDER BY a.id`)
	fail(e)
	return users
}
func (a *application) jobPage(ctx context.Context, account row, now time.Time) *page {
	uid := integer(account["id"])
	return &page{app: a, uid: uid, user: account, api: true, ctx: ctx, lang: filled(account["language"], "en"), now: now.In(zone(filled(account["zone"], env("TZ", "Asia/Shanghai"))))}
}
func (a *application) tick(ctx context.Context, now time.Time) {
	now = now.In(zone(env("TZ", "Asia/Shanghai")))
	if now.Minute()%2 == 0 {
		var mail bool
		fail(a.db.with(ctx, 0, false, func(u *unit) {
			mail = u.val("SELECT 1 FROM password_resets WHERE email_sent=0 UNION ALL SELECT 1 FROM email_verification WHERE email_sent=0 LIMIT 1") != nil
		}))
		if mail {
			a.scheduled(ctx, "account-mail", now.UTC().Format("2006-01-02T15:04"), func() { a.accountMail(ctx) })
		}
	}
	if now.Hour() == 3 {
		a.scheduled(ctx, "cleanup", iso(now), func() { a.cleanup(ctx) })
		if now.Minute() >= 20 {
			a.scheduled(ctx, "expire", iso(now), func() { a.expire(ctx) })
		}
	}
	a.maintenanceJobs(ctx, now)
	accounts := a.jobAccounts(ctx)
	for _, account := range accounts {
		p := a.jobPage(ctx, account, now)
		for _, task := range userJobs {
			if !userJobDue(task, p.now) || !p.jobEnabled(task) {
				continue
			}
			a.scheduled(ctx, task+"/"+str(p.uid), iso(p.now), func() { p.userJob(task) })
		}
	}
}
func (p *page) jobEnabled(task string) bool {
	if strings.HasPrefix(task, "ai-") {
		return p.user["ai"] == task[3:]
	}
	return task != "exchange" || truth(p.user["has_provider"])
}
func (p *page) userJob(task string) {
	switch task {
	case "renew":
		p.write(func(u *unit) { u.advanceDue() })
	case "exchange":
		p.refreshRates(false)
	case "cost-history":
		p.write(func(u *unit) { u.saveCost() })
	case "reminders", "cancellations":
		p.reminders(task == "cancellations")
	case "ai-weekly", "ai-monthly":
		p.generateFor(task[3:])
	default:
		fail(invalid("Unknown task."))
	}
}
func (a *application) runJob(ctx context.Context, name string) error {
	a.db.gate.RLock()
	defer a.db.gate.RUnlock()
	return a.performJob(ctx, name)
}

// Both callers hold the request lease. Reacquiring it here would deadlock
// with an exclusive restore waiting behind the current request.
func (a *application) performJob(ctx context.Context, name string) error {
	return capture(func() {
		switch name {
		case "ai-monthly", "ai-weekly":
			fmt.Println(compact(a.scheduledAI(ctx, name[3:])))
			return
		case "account-mail":
			a.accountMail(ctx)
		case "cleanup":
			a.cleanup(ctx)
		case "expire":
			a.expire(ctx)
		case "tick":
			a.tick(ctx, time.Now())
		default:
			if !slices.Contains(userJobs, name) {
				a.maintenanceJob(ctx, name)
				return
			}
			for _, account := range a.jobAccounts(ctx) {
				p := a.jobPage(ctx, account, time.Now())
				if !p.jobEnabled(name) {
					continue
				}
				if name == "reminders" || name == "cancellations" {
					a.scheduled(ctx, name+"/"+str(p.uid), iso(p.now), func() { p.userJob(name) })
				} else {
					p.userJob(name)
				}
			}
		}
		fmt.Println("Completed", name)
	})
}

// Advance only overdue recurring subscriptions. A calendar projection is never
// a payment or a new subscription. Calculate the first eligible date directly,
// including day 31 across an arbitrarily long sequence of shorter months.
func (u *unit) advanceDue() {
	today := u.today()
	for _, r := range u.rows(`SELECT id,start_date,next_payment,anchor_date,cycle,frequency FROM subscriptions WHERE user_id=? AND next_payment<? AND auto_renew=1 AND inactive=0 AND cycle<>5 AND lifecycle_status='active'`, u.uid, iso(today)) {
		s := recurrence(r)
		if !s.valid {
			continue
		}
		n := max(1, s.distance(s.due, today))
		d := s.at(s.due, s.anchor, n)
		if d.Before(today) {
			d = s.at(s.due, s.anchor, n+1)
		}
		if d.Before(today) || !validDate(iso(d)) {
			continue
		}
		changes := row{"next_payment": iso(d)}
		if (s.cycle == 3 || s.cycle == 4) && r["anchor_date"] == nil && s.anchor.Day() > 28 {
			changes["anchor_date"] = iso(s.anchor)
		}
		u.save("subscriptions", integer(r["id"]), changes)
	}
}
func (u *unit) saveCost() {
	if u.val("SELECT 1 FROM total_yearly_cost WHERE user_id=? AND date=?", u.uid, iso(u.now)) != nil {
		return
	}
	cost := 0.
	for _, sub := range u.rows(`SELECT s.price,s.cycle,s.frequency,c.rate FROM subscriptions s JOIN currencies c ON c.id=s.currency_id AND s.user_id=c.user_id
  WHERE s.user_id=? AND s.inactive=0 AND s.lifecycle_status='active' AND s.exclude_from_stats=0`, u.uid) {
		price := number(sub["price"])
		if n := number(sub["rate"]); positiveRate(n) {
			price /= n
		}
		cost += monthValue(sub, price) * 12
	}
	u.save("total_yearly_cost", 0, row{"cost": rounded(cost, 2), "date": iso(u.now), "currency": str(u.budget()["main_currency"])})
}
func (a *application) cleanup(ctx context.Context) {
	fail(a.db.with(ctx, 0, true, func(u *unit) {
		u.exec(`DELETE FROM password_resets WHERE created_at<=datetime('now','-1 hour');
   DELETE FROM login_tokens WHERE timestamp<datetime('now','-30 days');
   DELETE FROM app_access WHERE expires_at<=unixepoch();
   DELETE FROM web_sessions WHERE expires_at<=unixepoch();
   DELETE FROM auth_challenges WHERE expires_at<=unixepoch();
   DELETE FROM job_runs WHERE started_at<=unixepoch()-7776000;
   DELETE FROM push_delivery_claims WHERE claimed_at<=unixepoch()-7776000;
   DELETE FROM agent_rate_limits WHERE window_start<=unixepoch()-86400;
   DELETE FROM login_attempts WHERE attempted_at<datetime('now','-7 days');
   DELETE FROM request_logs WHERE created_at<=datetime('now','-30 days');
   DELETE FROM rate_limit_usage WHERE created_at<=datetime('now','-2 days');
   DELETE FROM maintenance_action_logs WHERE created_at<=datetime('now','-90 days');
   DELETE FROM security_anomalies WHERE created_at<=datetime('now','-30 days');`)
	}))
}
func (a *application) expire(ctx context.Context) {
	p := &page{ctx: ctx, app: a}
	m := &mediaChanges{root: p.uploadRoot()}
	defer m.close()
	logos := map[string]bool{}
	avatars := []row{}
	fail(a.db.with(ctx, 0, true, func(u *unit) {
		collect := func(r row) {
			for _, key := range []string{"logo", "logo_variant", "icon"} {
				if name := trimmed(r[key]); name != "" {
					logos[strings.TrimPrefix(name, logoFolder)] = true
				}
			}
		}
		for _, sub := range u.rows("SELECT * FROM subscriptions WHERE lifecycle_status='trashed' AND trim(scheduled_delete_at)<>'' AND datetime(scheduled_delete_at)<=datetime('now')") {
			u.uid = integer(sub["user_id"])
			m.remove = append(m.remove, u.purgeSub(sub)...)
			collect(sub)
		}
		for _, user := range u.rows("SELECT id FROM user WHERE id>1 AND account_status='trashed' AND trim(scheduled_delete_at)<>'' AND datetime(scheduled_delete_at)<=datetime('now')") {
			uid := integer(user["id"])
			avatars = append(avatars, u.rows("SELECT path FROM uploaded_avatars WHERE user_id=?", uid)...)
			m.remove = append(m.remove, u.rows("SELECT path,preview_path,thumbnail_path FROM subscription_uploaded_images WHERE user_id=?", uid)...)
			for _, s := range u.rows("SELECT logo,logo_variant,NULL AS icon FROM subscriptions WHERE user_id=?1 UNION ALL SELECT NULL,NULL,icon FROM payment_methods WHERE user_id=?1", uid) {
				collect(s)
			}
			u.eraseAccount(uid)
		}
	}))
	m.commit(p)
	p.removeUnlinkedLogos(m.root, logos)
	for _, r := range avatars {
		p.unlinkAvatar(str(r["path"]))
	}
}
func (a *application) accountMail(ctx context.Context) {
	var cfg row
	var d destinations
	fail(a.db.with(ctx, 1, false, func(u *unit) { cfg = a.instance(u); d = u.outbound() }))
	base := strings.TrimRight(trimmed(cfg["server_url"]), "/")
	if !webURL(base) || !validSMTP(cfg, d) {
		return
	}
	for _, table := range []string{"email_verification", "password_resets"} {
		extra := ""
		route := "verifyemail"
		if table == "password_resets" {
			extra = " AND r.created_at>datetime('now','-1 hour')"
			route = "passwordreset"
		}
		records, e := rowsOf(ctx, a.db.read, `SELECT r.id,r.email,r.token,a.language FROM `+ident(table)+` r JOIN user a ON a.id=r.user_id AND a.email=r.email
    WHERE a.account_status='active' AND r.email_sent=0`+extra+" ORDER BY r.id LIMIT 50")
		fail(e)
		for _, record := range records {
			email := str(record["email"])
			link := base + "/" + route + ".php?" + url.Values{"email": {email}, "token": {str(record["token"])}}.Encode()
			subject := "Verify your Wallos email"
			if route == "passwordreset" {
				subject = "Reset your Wallos password"
			}
			if strings.HasPrefix(str(record["language"]), "zh") {
				subject = "验证 Wallos 邮箱"
				if route == "passwordreset" {
					subject = "重置 Wallos 密码"
				}
			}
			if sendMail(ctx, d, cfg, []string{email}, subject, subject+"\r\n\r\n"+link) == nil {
				fail(a.db.with(ctx, 1, true, func(u *unit) {
					u.exec("UPDATE "+ident(table)+" SET email_sent=1,token=? WHERE id=? AND token=?", "sha256:"+hashText(str(record["token"])), record["id"], record["token"])
				}))
			}
		}
	}
}
