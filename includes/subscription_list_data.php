<?php
require_once __DIR__ . '/core_client.php';
require_once __DIR__ . '/subscription_relations.php';
require_once __DIR__ . '/subscription_pages.php';

function wallos_list_filter(array $params, array $page, array $settings, $sort): array
{
    $allowed = ['manual_order', 'name', 'id', 'next_payment', 'price', 'payment_total_main',
        'remaining_value', 'payer_user_id', 'category_id', 'payment_method_id', 'inactive', 'alphanumeric', 'renewal_type'];
    $filter = [
        'sort' => in_array($sort, $allowed, true) ? $sort : 'manual_order',
        'bottom' => ($settings['disabledToBottom'] ?? '') === 'true',
        'page' => $page['mode'] === 'unassigned' ? -1 : (int) $page['page_id'],
        'state' => in_array($params['state'] ?? '', ['0', '1'], true) ? $params['state'] : '',
        'renewal' => in_array($params['renewalType'] ?? '', ['0', '1', 'onetime'], true) ? $params['renewalType'] : '',
    ];
    if (($settings['hideDisabledSubscriptions'] ?? '') === 'true') {
        $filter['state'] = '0';
    }
    foreach (['members' => 'member', 'categories' => 'category', 'payments' => 'payment'] as $name => $alias) {
        $raw = $params[$name] ?? $params[$alias] ?? '';
        $ids = is_int($raw) || is_string($raw) ? array_filter(explode(',', (string) $raw), 'ctype_digit') : [];
        $filter[$name] = array_values(array_unique(array_map('intval', $ids)));
    }
    if (count($filter['members']) + count($filter['categories']) + count($filter['payments']) > 1000) {
        http_response_code(400);
        exit;
    }
    return $filter;
}

// PHP-only installations and a temporarily unavailable socket share the same
// filter contract. Restrict joins by owner, including secondary assignments.
function wallos_list_fallback_rows(SQLite3 $db, int $userId, array $f): array
{
    $sql = "SELECT s.* FROM subscriptions s WHERE user_id = :uid AND lifecycle_status='active'";
    $params = [':uid' => $userId];
    if ($f['page'] === -1) {
        $sql .= ' AND coalesce(s.subscription_page_id,0)=0';
    } elseif ($f['page'] > 0) {
        $sql .= ' AND s.subscription_page_id=:page';
        $params[':page'] = $f['page'];
    }
    foreach ([
        'members' => ['payer_user_id', 'subscription_payers', 'payer_id', 'household'],
        'categories' => ['category_id', 'subscription_categories', 'category_id', 'categories'],
        'payments' => ['payment_method_id', null, null, null],
    ] as $key => [$scalar, $link, $column, $ref]) {
        if (!$f[$key]) continue;
        $slots = [];
        foreach ($f[$key] as $i => $value) {
            $slots[] = $slot = ':' . $key . $i;
            $params[$slot] = $value;
        }
        $list = implode(',', $slots);
        $sql .= " AND (s.$scalar IN ($list)";
        if ($link !== null) {
            $sql .= " OR EXISTS (SELECT 1 FROM $link r JOIN $ref ref ON ref.id=r.$column AND ref.user_id=s.user_id
                 WHERE r.subscription_id=s.id AND r.$column IN ($list))";
        }
        $sql .= ')';
    }
    if ($f['state'] !== '') {
        $sql .= ' AND s.inactive=:inactive';
        $params[':inactive'] = $f['state'];
    }
    if ($f['renewal'] === 'onetime') {
        $sql .= ' AND s.cycle=5';
    } elseif ($f['renewal'] !== '') {
        $sql .= ' AND s.cycle!=5 AND s.auto_renew=:auto';
        $params[':auto'] = $f['renewal'];
    }
    $sort = match ($f['sort']) {
        'name', 'alphanumeric' => 'name',
        'id' => 'id DESC', 'price' => 'price DESC', 'renewal_type' => 'auto_renew',
        'payer_user_id', 'category_id', 'payment_method_id', 'inactive', 'next_payment' => $f['sort'],
        default => 'sort_order',
    };
    $order = [$sort];
    if ($sort !== 'inactive') {
        if ($f['bottom'] && !in_array($sort, ['payer_user_id', 'category_id', 'payment_method_id'], true)) {
            array_unshift($order, 'inactive');
        } else {
            $order[] = 'inactive';
        }
    }
    if (!in_array($sort, ['next_payment', 'sort_order'], true)) $order[] = 'next_payment';
    $stmt = $db->prepare($sql . ' ORDER BY ' . implode(',', $order) . ',id');
    foreach ($params as $key => $value) $stmt->bindValue($key, $value, SQLITE3_INTEGER);
    $result = $stmt->execute();
    $rows = [];
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) $rows[] = $row;
    return wallos_batch_subscription_relations($db, $userId, $rows);
}

function wallos_load_subscription_list(SQLite3 $db, int $userId, array $filter): array
{
    $data = wallos_core_read('list', $userId, ['filter' => $filter]);
    if ($data !== null) {
        foreach ($data['images'] as $id => $items) {
            $data['images'][$id] = array_map('wallos_append_subscription_uploaded_image_urls', $items);
        }
        return $data;
    }
    $duePaid = [];
    $stmt = $db->prepare("SELECT DISTINCT p.subscription_id FROM subscription_payment_records p
        JOIN subscriptions s ON p.user_id=s.user_id AND s.id=p.subscription_id
        WHERE p.user_id=:uid AND p.status='paid' AND s.next_payment=p.due_date");
    $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) $duePaid[(int) $row['subscription_id']] = true;
    $undo = [];
    $stmt = $db->prepare('SELECT subscription_id,max(payment_id) AS payment_id FROM subscription_paid_actions WHERE user_id=:uid GROUP BY subscription_id');
    $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) $undo[(int) $row['subscription_id']] = (int) $row['payment_id'];
    return [
        'subscriptions' => wallos_list_fallback_rows($db, $userId, $filter),
        'images' => wallos_get_subscription_uploaded_images_map($db, $userId),
        'payments' => wallos_get_subscription_payment_records_map($db, $userId, 6),
        'counts' => wallos_get_subscription_payment_record_count_map($db, $userId),
        'totals' => wallos_get_subscription_payment_total_map($db, $userId),
        'summaries' => wallos_get_subscription_payment_total_summary_map($db, $userId),
        'rules' => wallos_get_subscription_price_rules_map($db, $userId, true),
        'undo' => $undo,
        'due_paid' => $duePaid,
    ];
}

/** Identical ordering and presentation on first paint and AJAX refresh. */
function wallos_subscription_cards(SQLite3 $db, int $userId, int $mainCurrencyId, array $data, string $sortOrder,
    array $settings, array $currencies, array $payment_methods, array $categories, array $i18n): array
{
    $formatter = new IntlDateFormatter('en', IntlDateFormatter::SHORT, IntlDateFormatter::NONE, null, null, 'MMM d, yyyy');
    $subscriptions = $data['subscriptions'];
    $print = [];
    foreach ($subscriptions as $subscription) {
      if ($subscription['inactive'] == 1 && isset($settings['hideDisabledSubscriptions']) && $settings['hideDisabledSubscriptions'] === 'true') {
        continue;
      }
      $id = $subscription['id'];
      $print[$id]['id'] = $id;
      $print[$id]['logo'] = $subscription['logo'] != "" ? "images/uploads/logos/" . $subscription['logo'] : "";
      $print[$id]['logo_variant'] = !empty($subscription['logo_variant'])
        ? "images/uploads/logos/" . $subscription['logo_variant']
        : "";
      $print[$id]['logo_text_color'] = $subscription['logo_text_color'] ?? null;
      $print[$id]['name'] = $subscription['name'] ?? "";
      $cycle = $subscription['cycle'];
      $frequency = $subscription['frequency'];
      $print[$id]['billing_cycle'] = getBillingCycle($cycle, $frequency, $i18n);
      $print[$id]['one_time'] = ((int) $cycle === 5);
      $paymentMethodId = $subscription['payment_method_id'];
      $print[$id]['currency_code'] = $currencies[$subscription['currency_id']]['code'] ?? '';
      $currencyId = $subscription['currency_id'];
      $next_payment_timestamp = strtotime($subscription['next_payment']);
      $formatted_date = $formatter->format($next_payment_timestamp);
      $print[$id]['next_payment'] = $formatted_date;
      $print[$id]['auto_renew'] = $subscription['auto_renew'];
      $print[$id]['payment_method_icon'] = wallos_resolve_payment_icon_path($payment_methods[$paymentMethodId]['icon'] ?? '');
      $print[$id]['payment_method_name'] = $payment_methods[$paymentMethodId]['name'] ?? '';
      $print[$id]['payment_method_id'] = $paymentMethodId;
      $print[$id]['category_ids'] = $subscription['category_ids'];
      $print[$id]['payer_ids'] = $subscription['payer_ids'];
      $print[$id]['category_id'] = $subscription['category_id'];
      $print[$id]['payer_user_id'] = $subscription['payer_user_id'];
      $print[$id]['price'] = floatval($subscription['price']);
      $print[$id]['progress'] = $data['windows'][$id]['progress']
        ?? getSubscriptionProgress($subscription);
      $print[$id]['due_date'] = $subscription['next_payment'];
      $print[$id]['due_paid'] = !empty($data['due_paid'][$id]);
      $print[$id]['undo_payment_id'] = (int) ($data['undo'][$id] ?? 0);
      $print[$id]['inactive'] = $subscription['inactive'];
      $print[$id]['exclude_from_stats'] = (int) ($subscription['exclude_from_stats'] ?? 0);
      $print[$id]['url'] = $subscription['url'] ?? "";
      $print[$id]['notes'] = $subscription['notes'] ?? "";
      $print[$id]['replacement_subscription_id'] = $subscription['replacement_subscription_id'];
      $print[$id]['detail_image_urls'] = $subscription['detail_image_urls'] ?? '[]';
      $print[$id]['uploaded_images'] = $data['images'][$id] ?? [];
      $print[$id]['payment_records'] = $data['payments'][$id] ?? [];
      $print[$id]['payment_record_count'] = (int) ($data['counts'][$id] ?? 0);
      $print[$id]['payment_total_main'] = (float) ($data['totals'][$id] ?? 0);
      $paymentTotalSummary = $data['summaries'][$id] ?? null;
      $print[$id]['payment_total_main_currency_available'] = $paymentTotalSummary === null
        ? true
        : !empty($paymentTotalSummary['main_currency_conversion_available']);
      $print[$id]['payment_total_original'] = $paymentTotalSummary['original_total'] ?? [
        'available' => false,
        'amount' => 0,
        'currency_code' => '',
        'mixed_currency' => false,
      ];
      $print[$id]['payment_total_currency_code'] = $currencies[$mainCurrencyId]['code'] ?? $print[$id]['currency_code'];
      $print[$id]['price_rules'] = $data['rules'][$id] ?? [];
      $print[$id]['remaining_value'] = wallos_build_subscription_remaining_value_snapshot(
        $db,
        $subscription,
        $userId,
        $print[$id]['price_rules'],
        $print[$id]['payment_records'],
        $currencies,
        $i18n,
        null,
        $data
      );
      $print[$id]['detail_image'] = !empty($print[$id]['uploaded_images'][0]['access_url'])
        ? $print[$id]['uploaded_images'][0]['access_url']
        : ($subscription['detail_image'] ?? '');

      if (isset($settings['convertCurrency']) && $settings['convertCurrency'] === 'true' && $currencyId != $mainCurrencyId) {
        $print[$id]['price'] = getPriceConverted($print[$id]['price'], $currencyId, $db, $userId);
        $print[$id]['currency_code'] = $currencies[$mainCurrencyId]['code'];
      }
      if (isset($settings['showMonthlyPrice']) && $settings['showMonthlyPrice'] === 'true') {
        $print[$id]['price'] = getPricePerMonth($cycle, $frequency, $print[$id]['price']);
      }
      if (isset($settings['showOriginalPrice']) && $settings['showOriginalPrice'] === 'true') {
        $print[$id]['original_price'] = floatval($subscription['price']);
        $print[$id]['original_currency_code'] = $currencies[$subscription['currency_id']]['code'] ?? '';
      }
    }

    if ($sortOrder == "alphanumeric") {
      usort($print, function ($a, $b) {
        return strnatcmp(strtolower($a['name']), strtolower($b['name']));
      });
      if ($settings['disabledToBottom'] === 'true') {
        usort($print, function ($a, $b) {
          return $a['inactive'] - $b['inactive'];
        });
      }
    }

    if ($sortOrder == "category_id") {
      usort($print, function ($a, $b) use ($categories) {
        return ($categories[$a['category_id']]['order'] ?? PHP_INT_MAX) <=> ($categories[$b['category_id']]['order'] ?? PHP_INT_MAX);
      });
    }

    if ($sortOrder == "payment_method_id") {
      usort($print, function ($a, $b) use ($payment_methods) {
        return ($payment_methods[$a['payment_method_id']]['order'] ?? PHP_INT_MAX) <=> ($payment_methods[$b['payment_method_id']]['order'] ?? PHP_INT_MAX);
      });
    }

    if ($sortOrder == "payment_total_main") {
      usort($print, function ($a, $b) {
        $totalA = (float) ($a['payment_total_main'] ?? 0);
        $totalB = (float) ($b['payment_total_main'] ?? 0);
        if ($totalA === $totalB) {
          return strnatcmp(strtolower((string) ($a['name'] ?? '')), strtolower((string) ($b['name'] ?? '')));
        }

        return $totalA < $totalB ? 1 : -1;
      });
    }

    if ($sortOrder == "remaining_value") {
      usort($print, function ($a, $b) {
        $remainingA = (float) (($a['remaining_value']['remaining_value_main'] ?? 0));
        $remainingB = (float) (($b['remaining_value']['remaining_value_main'] ?? 0));
        if ($remainingA === $remainingB) {
          return strnatcmp(strtolower((string) ($a['name'] ?? '')), strtolower((string) ($b['name'] ?? '')));
        }

        return $remainingA < $remainingB ? 1 : -1;
      });
    }
    return $print;
}
