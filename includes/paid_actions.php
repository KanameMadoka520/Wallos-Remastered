<?php
require_once __DIR__ . '/subscription_payment_records.php';
require_once __DIR__ . '/subscription_price_rules.php';

// This is a local bookkeeping action. It never contacts a payment provider.
// The HTTP controller and the agent's dry-run/idempotency wrapper own the transaction.
function wallos_paid_row(SQLite3 $db, int $uid, int $sid, string $sql, array $params = []): ?array
{
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':uid', $uid, SQLITE3_INTEGER);
    $stmt->bindValue(':sid', $sid, SQLITE3_INTEGER);
    foreach ($params as $key => $value) {
        $stmt->bindValue(':' . $key, $value, is_int($value) ? SQLITE3_INTEGER : SQLITE3_TEXT);
    }
    return $stmt->execute()->fetchArray(SQLITE3_ASSOC) ?: null;
}

function wallos_paid_latest(SQLite3 $db, int $uid, int $sid): ?array
{
    return wallos_paid_row($db, $uid, $sid, 'SELECT a.*, p.due_date, p.amount_original, p.currency_code_snapshot
        FROM subscription_paid_actions a JOIN subscription_payment_records p ON p.id=a.payment_id
        WHERE a.user_id=:uid AND a.subscription_id=:sid AND p.user_id=a.user_id AND p.subscription_id=a.subscription_id
        ORDER BY a.payment_id DESC LIMIT 1');
}

function wallos_paid_display(SQLite3 $db, int $uid, array $row): array
{
    $sid = (int) $row['id'];
    $undo = wallos_paid_latest($db, $uid, $sid);
    return [
        'due_paid'=>(bool) wallos_get_subscription_payment_record_by_due_date($db, $sid, $uid, $row['next_payment']),
        'undo_payment_id'=>(int) ($undo['payment_id'] ?? 0),
        'undo_due_date'=>$undo['due_date'] ?? null,
    ];
}

function wallos_paid_state_hash(SQLite3 $db, int $uid, int $sid, int $paymentId): string
{
    $current = wallos_paid_row($db, $uid, $sid, 'SELECT s.next_payment, s.start_date, s.cycle, s.frequency,
        s.price, s.currency_id AS sub_currency, s.payment_method_id AS sub_method, s.lifecycle_status, s.inactive, p.*
        FROM subscriptions s JOIN subscription_payment_records p ON s.id=p.subscription_id AND s.user_id=p.user_id
        WHERE s.user_id=:uid AND s.id=:sid AND p.id=:pid', ['pid'=>$paymentId]);
    return hash('sha256', serialize($current));
}

function wallos_paid_quote(SQLite3 $db, int $uid, int $sid, string $action, string $due, int $paymentId = 0): array
{
    $sub = wallos_paid_row($db, $uid, $sid, "SELECT * FROM subscriptions WHERE user_id=:uid AND id=:sid
        AND lifecycle_status='active' AND inactive=0");
    if (!$sub || !wallos_payment_record_is_valid_date($due) || $sub['next_payment'] !== $due) {
        throw new DomainException('schedule_changed');
    }
    $quote = [
        'id'=>$sid, 'action'=>$action, 'due_date'=>$due,
        'name'=>html_entity_decode((string) $sub['name'], ENT_QUOTES, 'UTF-8'),
        'payment_method_id'=>(int) $sub['payment_method_id'],
    ];
    if ($action === 'mark') {
        if (wallos_get_subscription_payment_record_by_due_date($db, $sid, $uid, $due)) {
            throw new DomainException('already_paid');
        }
        $rules = wallos_get_subscription_price_rules($db, $sid, $uid, true);
        $price = wallos_get_effective_subscription_price_for_due_date($sub, $rules, $due, $db, $uid);
        if ($price['amount_original'] <= 0 || empty($price['currency_code'])) {
            throw new DomainException('no_amount');
        }
        $next = $due;
        if ((int) $sub['cycle'] !== 5) {
            // Advance one anchored period. Never silently skip an overdue month.
            // If manually paid future dates exist, move past just those entries.
            do {
                $sub['next_payment'] = $next;
                $next = wallos_calendar_advance_subscription_next_payment($sub, $next, 1);
                if (!$next || $next <= $sub['next_payment'] || !wallos_payment_record_is_valid_date($next)) {
                    throw new DomainException('schedule_changed');
                }
            } while (wallos_get_subscription_payment_record_by_due_date($db, $sid, $uid, $next));
        }
        $quote += [
            'amount'=>$price['amount_original'], 'currency'=>$price['currency_code'],
            'currency_id'=>(int) $price['currency_id'], 'next_payment'=>$next, 'paid_at'=>date('Y-m-d'),
        ];
    } elseif ($action === 'undo') {
        $entry = wallos_paid_latest($db, $uid, $sid);
        if (!$entry || $paymentId < 1 || (int) $entry['payment_id'] !== $paymentId
            || !hash_equals($entry['after_hash'], wallos_paid_state_hash($db, $uid, $sid, $paymentId))) {
            throw new DomainException('schedule_changed');
        }
        $previous = json_decode($entry['previous_state'], true, 4, JSON_THROW_ON_ERROR);
        if (($previous['next_payment'] ?? '') !== $entry['due_date']) throw new DomainException('schedule_changed');
        $quote += [
            'payment_id'=>$paymentId, 'amount'=>(float) $entry['amount_original'],
            'currency'=>$entry['currency_code_snapshot'], 'next_payment'=>$previous['next_payment'],
        ];
    } else {
        throw new DomainException('invalid_action');
    }
    $quote['version'] = hash('sha256', serialize($quote));
    return $quote;
}

// Only accept a server-computed quote re-read inside the current write transaction.
function wallos_apply_paid_quote(SQLite3 $db, int $uid, array $quote): array
{
    $sid = $quote['id'];
    $undo = $quote['action'] === 'undo';
    if ($undo) {
        $paymentId = $quote['payment_id'];
        wallos_delete_subscription_payment_record($db, $paymentId, $sid, $uid);
        if ($db->changes() !== 1) throw new DomainException('schedule_changed');
    } else {
        $paymentId = wallos_record_subscription_payment($db, $uid, $sid, $quote['due_date'], $quote['paid_at'],
            $quote['amount'], $quote['currency_id'], $quote['payment_method_id']);
    }
    if ($quote['due_date'] !== $quote['next_payment']) {
        $stmt = $db->prepare('UPDATE subscriptions SET next_payment=:next WHERE id=:sid AND user_id=:uid AND next_payment=:due');
        $stmt->bindValue(':uid', $uid, SQLITE3_INTEGER);
        $stmt->bindValue(':sid', $sid, SQLITE3_INTEGER);
        $stmt->bindValue(':due', $quote['due_date'], SQLITE3_TEXT);
        $stmt->bindValue(':next', $quote['next_payment'], SQLITE3_TEXT);
        $stmt->execute();
        if ($db->changes() !== 1) throw new DomainException('schedule_changed');
    }
    if (!$undo) {
        $stmt = $db->prepare('INSERT INTO subscription_paid_actions
            (user_id,subscription_id,payment_id,previous_state,after_hash,created_at)
            VALUES(:uid,:sid,:pid,:previous,:hash,unixepoch())');
        $stmt->bindValue(':uid', $uid, SQLITE3_INTEGER);
        $stmt->bindValue(':sid', $sid, SQLITE3_INTEGER);
        $stmt->bindValue(':pid', $paymentId, SQLITE3_INTEGER);
        $stmt->bindValue(':previous', json_encode(['next_payment'=>$quote['due_date']]), SQLITE3_TEXT);
        $stmt->bindValue(':hash', wallos_paid_state_hash($db, $uid, $sid, $paymentId), SQLITE3_TEXT);
        $stmt->execute();
    }
    return ['id'=>$sid, 'payment_id'=>$paymentId, 'next_payment'=>$quote['next_payment'],
        'amount'=>$quote['amount'], 'currency'=>$quote['currency'], 'undone'=>$undo];
}
