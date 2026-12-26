#!/usr/bin/env python3
"""Real HTTP regression tests. Run only on a fresh two-account integration fixture."""
import concurrent.futures
import json
import os
import sqlite3
import urllib.error
import urllib.request
from datetime import datetime
from pathlib import Path
from zoneinfo import ZoneInfo

base = os.environ['WALLOS_UPSTREAM_TEST_URL'].rstrip('/')
fixture = json.loads(Path(os.environ['WALLOS_UPSTREAM_FIXTURE_FILE']).read_text())
db = sqlite3.connect(os.environ['WALLOS_FEATURE_TEST_DB'], timeout=10)
assert fixture['username'] == 'agent-ui-test'
assert list(db.execute('SELECT id, username FROM user ORDER BY id')) == [(1, 'agent-ui-test'), (2, 'upstream-test-2')]
checks = 0


def check(ok, label):
    global checks
    assert ok, label
    checks += 1
    print('[OK]', label)


def post(body, user=1, csrf=True):
    session = fixture['sessions'][str(user)]
    headers = {'Content-Type': 'application/json', 'Cookie': 'PHPSESSID=' + session['id']}
    if csrf:
        headers['X-CSRF-Token'] = session['csrf']
    req = urllib.request.Request(base + '/endpoints/subscription/paid.php', data=json.dumps(body).encode(), headers=headers)
    try:
        res = urllib.request.urlopen(req, timeout=15)
    except urllib.error.HTTPError as error:
        res = error
    return res.status, json.loads(res.read())


def insert(due, cycle=3, amount=23.5):
    with db:
        return db.execute("""INSERT INTO subscriptions (name,price,currency_id,user_id,category_id,payer_user_id,
            payment_method_id,start_date,next_payment,cycle,frequency,auto_renew,lifecycle_status,inactive)
            VALUES('Mark and undo',?,100,1,100,100,100,?,?,?,1,0,'active',0)""", (amount, due, due, cycle)).lastrowid


def summary(sid):
    return db.execute("""SELECT next_payment,
        (SELECT COUNT(*) FROM subscription_payment_records WHERE subscription_id=s.id),
        (SELECT COUNT(*) FROM subscription_paid_actions WHERE subscription_id=s.id)
        FROM subscriptions s WHERE id=?""", (sid,)).fetchone()


def preview(body):
    status, data = post(dict(body, preview=True))
    assert status == 200 and data.get('success'), (status, data.get('code'))
    return dict(body, version=data['quote']['version'])


due = '2024-01-31'
sid = insert(due)
mark = dict(id=sid, expected_due_date=due, action='mark')
assert post(mark, csrf=False)[0] == 400
check(post(dict(mark, preview=True), user=2)[0] == 409, 'foreign account and missing CSRF cannot mark a payment')
approved = preview(mark)
check(summary(sid) == (due, 0, 0), 'preview never creates a payment')
check(post(mark)[0] == 409, 'direct writes without a preview fail closed')
with db:
    db.execute('UPDATE subscriptions SET price=15 WHERE id=?', (sid,))
check(post(approved)[0] == 409 and summary(sid) == (due, 0, 0), 'a changed price requires a fresh confirmation')
approved = preview(mark)
with concurrent.futures.ThreadPoolExecutor(2) as pool:
    results = list(pool.map(post, [approved, approved]))
check(sorted(status for status, _ in results) == [200, 409] and summary(sid) == ('2024-02-29', 1, 1),
      'concurrent submissions produce one month-end payment without skipping overdue periods')
pid = next(data['payment_id'] for status, data in results if status == 200)
undo = dict(id=sid, payment_id=pid, action='undo', expected_due_date='2024-02-29')
check(post(dict(undo, preview=True, payment_id=pid + 1))[0] == 409, 'cannot undo a different payment')
undo_approved = preview(undo)
check(post(undo_approved)[0] == 200 and summary(sid) == (due, 0, 0), 'undo restores the exact former due date')
check(post(undo_approved)[0] == 409, 'stale undo is rejected')
pid = post(preview(mark))[1]['payment_id']
undo_approved = preview(dict(undo, payment_id=pid))
with db:
    db.execute("UPDATE subscription_payment_records SET note='manual correction' WHERE id=?", (pid,))
check(post(undo_approved)[0] == 409 and summary(sid) == ('2024-02-29', 1, 0),
      'a manually edited record loses the shortcut and is preserved')
result = post(preview(dict(mark, expected_due_date='2024-02-29')))
check(result[0] == 200 and summary(sid) == ('2024-03-31', 2, 1), 'March returns to the January anchor after leap day')
with db:
    db.execute('UPDATE subscriptions SET next_payment=? WHERE id=?', ('2024-04-04', sid))
check(summary(sid) == ('2024-04-04', 2, 0), 'changing the schedule leaves the ledger but invalidates undo')

once = insert(due, 5)
single = dict(mark, id=once)
assert post(preview(single))[0] == 200
check(summary(once) == (due, 1, 1) and post(dict(single, preview=True))[0] == 409, 'one-off purchase has one payment and no recurrence')
free = insert(due, amount=0)
check(post(dict(mark, id=free, preview=True))[1]['code'] == 'no_amount', 'a free period never generates a bill')
with db:
    db.execute("CREATE TRIGGER reject_ledger_move BEFORE UPDATE OF next_payment ON subscriptions BEGIN SELECT RAISE(ABORT,'test'); END")
    today = datetime.now(ZoneInfo('Asia/Shanghai')).date().isoformat()
    failure = insert(today)
try:
    check(post(preview(dict(mark, id=failure, expected_due_date=today)))[0] == 500 and summary(failure) == (today, 0, 0),
          'schedule failure rolls back the ledger and the undo action')
finally:
    with db:
        db.execute('DROP TRIGGER reject_ledger_move')
        for item in (sid, once, free, failure):
            db.execute('DELETE FROM subscription_payment_records WHERE user_id=1 AND subscription_id=?', (item,))
            db.execute('DELETE FROM subscriptions WHERE user_id=1 AND id=?', (item,))
print('PASS:', checks, 'paid action HTTP checks.')
