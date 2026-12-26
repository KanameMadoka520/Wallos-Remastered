<?php
require_once __DIR__ . '/subscription_list_data.php';

// The native and portable paths produce the same account-scoped display copy.
// Dates in the ledger use paid_at for actual spending and due_date to remove
// paid occurrences from forecasts, including early payments and one-offs.
function wallos_stats_snapshot(SQLite3 $db, int $userId, array $params, DateTime $today, DateTime $periodEnd): array
{
    $filter = wallos_list_filter($params, ['mode'=>'all', 'page_id'=>0], [], 'manual_order');
    $data = wallos_core_read('analytics', $userId, [
        'filter' => $filter, 'period_end' => $periodEnd->format('Y-m-d'),
    ]);
    if ($data !== null) return $data;

    $rows = array_values(array_filter(wallos_list_fallback_rows($db, $userId, $filter),
        static fn($sub) => empty($sub['exclude_from_stats'])));
    $ids = array_column($rows, 'id');
    $end = (clone $today)->modify('first day of next month')->modify('+12 months')->modify('-1 day');
    $actual = wallos_get_subscription_payment_records_for_period($db, $userId,
        $today->format('Y-01-01'), $today->format('Y-12-31'), true, $params ? $ids : null);
    $paid = wallos_get_paid_due_dates_map($db, $userId,
        $today->format('Y-m-d'), $end->format('Y-m-d'), true, $ids);
    $rulesMap = wallos_get_subscription_price_rules_map($db, $userId, true);
    $shares = $projection = $yearItems = [];
    $periodAmount = 0.0;
    $yearEnd = $today->format('Y-12-31');
    $monthEnd = $today->format('Y-m-t');
    $lastPeriodDate = $periodEnd->format('Y-m-d');
    foreach ($rows as $item) {
        $id = (int) $item['id'];
        $share = $shares[$id] = wallos_subscription_relation_filter_share($db, $item, $params);
        if (!empty($item['inactive'])) continue;
        $rules = $rulesMap[$id] ?? [];
        $base = wallos_convert_price($item['price'], $item['currency_id'], $db, $userId);
        foreach (wallos_budget_subscription_occurrences($item, $today, $end) as $due) {
            $date = $due->format('Y-m-d');
            if (isset($paid[$id][$date])) continue;
            $price = $rules || $date <= $yearEnd
                ? wallos_get_effective_subscription_price_for_due_date($item, $rules, $date, $db, $userId) : null;
            $amount = ($rules ? $price['amount_main'] : $base) * $share;
            if ($date <= $lastPeriodDate) $periodAmount += $amount;
            if ($date > $monthEnd) {
                $key = $due->format('Y-m');
                $projection[$key] = ($projection[$key] ?? 0) + $amount;
            }
            if ($date <= $yearEnd) {
                $yearItems[$id][] = ['date' => $date, 'amount_main' => $price['amount_main'], 'matched_rule' => $price['matched_rule']];
            }
        }
    }
    return ['subscriptions' => $rows, 'actual' => $actual, 'shares' => $shares, 'projection' => $projection,
        'year_items' => $yearItems, 'period_amount' => round($periodAmount, 2)];
}
