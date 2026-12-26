package main

import (
	"sync"
	"sync/atomic"
	"testing"
	"time"
)

func TestSingletonJob(t *testing.T) {
	db := freshDB(t)
	apps := []*application{{db: db}, {db: db}}
	var count atomic.Int32
	ctx := t.Context()
	var wg sync.WaitGroup
	for i := range 16 {
		wg.Go(func() {
			if e := capture(func() { apps[i%2].scheduled(ctx, "reminders/10", "2026-10-25", func() { count.Add(1) }) }); e != nil {
				t.Error(e)
			}
		})
	}
	wg.Wait()
	if count.Load() != 1 {
		t.Fatal(count.Load())
	}
	apps[0].scheduled(ctx, "reminders/10", "2026-10-26", func() { count.Add(1) })
	if count.Load() != 2 {
		t.Fatal(count.Load())
	}
}
func TestRenewalIsNotAPayment(t *testing.T) {
	db := freshDB(t)
	seedAccounts(t, db)
	if e := db.with(t.Context(), 1, true, func(u *unit) {
		auto := u.saveSub(nil, merge(sampleSubscription(), row{"auto_renew": true}))
		manual := u.saveSub(nil, merge(sampleSubscription(), row{"auto_renew": false}))
		for _, c := range [][2]string{{"2024-01-31", "2024-01-31"}, {"2024-02-01", "2024-02-29"}, {"2024-02-29", "2024-02-29"}, {"2024-03-01", "2024-03-31"}, {"2026-12-29", "2026-12-31"}} {
			u.now = date(c[0])
			u.advanceDue()
			u.advanceDue()
			if got := str(u.owned("subscriptions", auto)["next_payment"]); got != c[1] {
				t.Errorf("on %s got %s want %s", c[0], got, c[1])
			}
		}
		if str(u.owned("subscriptions", manual)["next_payment"]) != "2024-01-31" || integer(u.val("SELECT count(*) FROM subscriptions WHERE user_id=1")) != 2 || integer(u.val("SELECT count(*) FROM subscription_payment_records WHERE user_id=1")) != 0 {
			t.Error("scheduled renewal changed unrelated data")
		}
	}); e != nil {
		t.Fatal(e)
	}
}
func TestLocalSchedule(t *testing.T) {
	now := time.Date(2026, 6, 1, 1, 30, 0, 0, time.UTC)
	if !userJobDue("renew", now) || !userJobDue("cost-history", now) || userJobDue("reminders", now) || !userJobDue("reminders", now.In(zone("Asia/Shanghai"))) {
		t.Fatal("local job calendar")
	}
}

// Run the same daily windows repeatedly, including a simulated restart.
// The test has no external channels, enabled providers or user data.
func TestScheduledDay(t *testing.T) {
	t.Setenv("TZ", "UTC")
	a := backupFixture(t)
	ctx := t.Context()
	if err := a.db.with(ctx, 1, true, func(u *unit) {
		u.exec("UPDATE settings SET user_timezone='UTC'")
		u.exec("UPDATE admin SET backup_timezone='UTC',update_notification=0")
		u.exec("DELETE FROM fixer")
		u.saveSub(nil, merge(sampleSubscription(), row{"auto_renew": true}))
	}); err != nil {
		t.Fatal(err)
	}
	for _, h := range []int{1, 2, 3, 4, 8, 9, 10} {
		for _, minute := range []int{0, 30, 40, 41} {
			clock := time.Date(2026, 6, 1, h, minute, 0, 0, time.UTC)
			if e := capture(func() { a.tick(ctx, clock) }); e != nil {
				t.Fatalf("tick %v %v", clock, e)
			}
		}
	}
	restarted := &application{db: a.db, root: a.root}
	if e := capture(func() { restarted.tick(ctx, time.Date(2026, 6, 1, 3, 49, 0, 0, time.UTC)) }); e != nil {
		t.Fatal(e)
	}
	if err := a.db.with(ctx, 1, false, func(u *unit) {
		got := map[string]bool{}
		for _, job := range u.rows("SELECT job,outcome FROM job_runs") {
			if job["outcome"] != "ok" {
				t.Errorf("failed %s outcome=%s", job["job"], job["outcome"])
			}
			got[str(job["job"])] = true
		}
		for _, key := range []string{"renew/1", "renew/2", "reminders/1", "reminders/2", "cancellations/1", "cancellations/2", "cleanup", "expire", "cost-history/1", "cost-history/2", "backup"} {
			if !got[key] {
				t.Errorf("missing job %s", key)
			}
		}
		if n := integer(u.val("SELECT count(*) FROM subscription_payment_records")); n != 0 {
			t.Fatal("generated a payment", n)
		}
		if n := integer(u.val("SELECT count(*) FROM total_yearly_cost")); n != 2 {
			t.Fatal("wrong number of history points", n)
		}
		if due := str(u.one("SELECT next_payment FROM subscriptions")["next_payment"]); due != "2026-06-30" {
			t.Error("wrong rollover", due)
		}
	}); err != nil {
		t.Fatal(err)
	}
	if n := len(a.backups(time.UTC)); n != 1 {
		t.Fatalf("got %d backups", n)
	}
}
