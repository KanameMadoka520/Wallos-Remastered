<?php
require_once 'includes/header.php';
require_once 'includes/subscription_trash.php';
require_once 'includes/inputvalidation.php';
require_once 'includes/calendar_calculations.php';
require_once 'includes/calendar_token.php';
require_once 'includes/currency_rates.php';
require_once 'includes/subscription_price_rules.php';
require_once 'includes/subscription_payment_records.php';

$calendarJsVersion = $version . '.' . @filemtime(__DIR__ . '/scripts/calendar.js');

function getPriceConverted($price, $currency, $database, $userId)
{
  return wallos_convert_price($price, $currency, $database, $userId);
}

require_once __DIR__ . '/includes/core_client.php';
$budget = $userData['budget'] ?? 0;
$currentMonth = date('m');
$currentYear = date('Y');
$selectedMonth = is_string($_GET['month'] ?? null) && preg_match('/^(0?[1-9]|1[0-2])$/D', $_GET['month'])
  ? (int) $_GET['month'] : (int) $currentMonth;
$selectedYear = filter_var($_GET['year'] ?? 0, FILTER_VALIDATE_INT);
$calendarYear = $selectedYear >= (int) $currentYear - 100 && $selectedYear <= (int) $currentYear + 100
  ? $selectedYear : (int) $currentYear;
$calendarMonth = sprintf('%02d', $selectedMonth);
$sameAsCurrent = $calendarMonth === $currentMonth && $calendarYear === (int) $currentYear;
$yearsToLoad = max(1, $calendarYear - (int) $currentYear + 1);
$calendarSelectableYears = range(
  min((int) $currentYear - 10, $calendarYear),
  max((int) $currentYear + 15, $calendarYear)
);
$calendarData = wallos_core_read('calendar', (int) $userId, [
  'month' => sprintf('%04d-%02d', $calendarYear, $selectedMonth), 'years' => $yearsToLoad,
]);

$currenciesInUse = [];
$numberOfSubscriptionsToPayThisMonth = 0;
$totalCostThisMonth = 0;
$amountDueThisMonth = 0;

if ($calendarData !== null) {
  $subscriptions = $calendarData['subscriptions'];
} else {
  $stmt = $db->prepare("SELECT * FROM subscriptions WHERE user_id = :user_id AND lifecycle_status='active'
    AND inactive = 0 ORDER BY sort_order,id");
  $stmt->bindValue(':user_id', $userId, SQLITE3_INTEGER);
  $result = $stmt->execute();
  $subscriptions = [];
  while ($row = $result->fetchArray(SQLITE3_ASSOC)) $subscriptions[] = $row;
}
$currenciesInUse = array_column($subscriptions, 'currency_id');

$currenciesInUse = array_unique($currenciesInUse);
$usesMultipleCurrencies = count($currenciesInUse) > 1;

$showCantConverErrorMessage = false;
if ($usesMultipleCurrencies) {
  $query = "SELECT api_key FROM fixer WHERE user_id = :userId";
  $stmt = $db->prepare($query);
  $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
  $result = $stmt->execute();
  if ($result->fetchArray(SQLITE3_ASSOC) === false) {
    $showCantConverErrorMessage = true;
  }
}

// Get code of main currency to display on statistics
$query = "SELECT c.code
          FROM currencies c
          INNER JOIN user u ON c.id = u.main_currency
          WHERE u.id = :userId";
$stmt = $db->prepare($query);
$stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
$result = $stmt->execute();
$row = $result->fetchArray(SQLITE3_ASSOC);
$code = $row['code'];

$weekStartsSunday = !empty($settings['week_starts_sunday']);
$calendarWeekDays = wallos_calendar_get_week_days($weekStartsSunday);
?>

<section class="contain">
  <?php
  if ($showCantConverErrorMessage) {
    ?>
    <div class="error-box">
      <div class="error-message">
        <i class="fa-solid fa-exclamation-circle"></i>
        <?= translate('cant_convert_currency', $i18n) ?>
      </div>
    </div>
    <?php
  }
  ?>
  <div class="split-header">
    <h2>
    <?= translate('calendar', $i18n) ?>
      <?php if (!$screenshotPrivacyEnabled) { ?>
      <button type="button" class="button export-ical" onClick="showExportPopup()" title="<?= translate('export_icalendar', $i18n) ?>">
        <?php require_once 'images/siteicons/svg/export_ical.php'; ?>
      </button>
      <?php } ?>
    </h2>
    <?php if (!$screenshotPrivacyEnabled) {
        $hasCalendarLink = wallos_calendar_token_active($db, $userId);
    ?>
    <div id="subscriptions_calendar" class="subscription-modal" role="dialog" aria-labelledby="icalTitle"
         data-confirm="<?= htmlspecialchars(translate('calendar_link_confirm', $i18n), ENT_QUOTES, 'UTF-8') ?>">
        <div class="modal-header">
            <h3 id="icalTitle"><?= translate('export_icalendar', $i18n) ?></h3>
            <button type="button" class="fa-solid fa-xmark close-modal" aria-label="<?= translate('close', $i18n) ?>" onclick="closePopup()"></button>
        </div>
        <p><?= translate('calendar_link_note', $i18n) ?></p>
        <div class="form-group-inline calendar-link-output" hidden>
            <input id="iCalendarUrl" type="text" autocomplete="off" readonly aria-label="iCalendar URL">
            <button type="button" onclick="copyToClipboard()" class="button tiny"><?= translate('copy_to_clipboard', $i18n) ?></button>
        </div>
        <div class="calendar-link-actions">
            <button type="button" data-action="rotate" class="button tiny">
              <span data-create <?= $hasCalendarLink ? 'hidden' : '' ?>><?= translate('calendar_link_create', $i18n) ?></span>
              <span data-replace <?= !$hasCalendarLink ? 'hidden' : '' ?>><?= translate('calendar_link_rotate', $i18n) ?></span>
            </button>
            <button type="button" data-action="revoke" class="button secondary-button tiny" <?= !$hasCalendarLink ? 'hidden' : '' ?>>
              <?= translate('calendar_link_revoke', $i18n) ?>
            </button>
        </div>
    </div>
    <?php } ?>

    <div class="calendar-nav">
      <?php
      if (!$sameAsCurrent) {
        ?>
        <button class="button secondary-button tiny" onClick="currentMoth()" title="<?= translate('reset', $i18n) ?>"><i
            class="fa-solid fa-calendar-day"></i></button>
        <?php
      }
      ?>
      <button class="button tiny" id="prev" onclick="prevMonth(<?= (int) $calendarMonth ?>, <?= (int) $calendarYear ?>)"
        aria-label="<?= translate('month-' . date('m', strtotime('-1 month', strtotime("$calendarYear-$calendarMonth-01"))), $i18n) ?>"><i
          class="fa-solid fa-chevron-left"></i></button>
      <div class="calendar-nav-current" id="calendar-nav-jump" data-current-year="<?= (int) $currentYear ?>"
        data-current-month="<?= (int) $currentMonth ?>">
        <select id="calendarMonthSelect" class="calendar-nav-inline-select" onchange="goToCalendarDate()">
          <?php for ($monthOption = 1; $monthOption <= 12; $monthOption++): ?>
            <?php
            $monthValue = str_pad((string) $monthOption, 2, '0', STR_PAD_LEFT);
            ?>
            <option value="<?= $monthOption ?>" <?= (int) $calendarMonth === $monthOption ? 'selected' : '' ?>>
              <?= translate('month-' . $monthValue, $i18n) ?>
            </option>
          <?php endfor; ?>
        </select>
        <select id="calendarYearSelect" class="calendar-nav-inline-select" onchange="syncCalendarJumpControls(true)">
          <?php foreach ($calendarSelectableYears as $yearOption): ?>
            <option value="<?= (int) $yearOption ?>" <?= (int) $calendarYear === (int) $yearOption ? 'selected' : '' ?>>
              <?= (int) $yearOption ?>
            </option>
          <?php endforeach; ?>
        </select>
      </div>
      <button class="button tiny" id="next" onclick="nextMonth(<?= (int) $calendarMonth ?>, <?= (int) $calendarYear ?>)"><i
          class="fa-solid fa-chevron-right"></i></button>
    </div>
  </div>
  <div>
    <?php
    $daysInMonth = cal_days_in_month(CAL_GREGORIAN, $calendarMonth, $calendarYear);
    $firstDay = mktime(0, 0, 0, $calendarMonth, 1, $calendarYear);
    $firstDayOfWeek = wallos_calendar_get_first_day_offset($firstDay, $weekStartsSunday);
    $today = strtotime(date('Y-m-d'));
    $todayDay = (int) date('j');
    $todayMonth = date('m');
    $todayYear = date('Y');

    // Project each subscription once, then render the existing custom grid.
    // This keeps totals and displayed events on the same date calculation.
    $paymentsByDay = [];
    $calendarPrivacyEnabled = function_exists('wallos_screenshot_privacy_enabled')
      && wallos_screenshot_privacy_enabled($settings);
    $calendarPrivacySeed = $calendarPrivacyEnabled ? wallos_screenshot_privacy_seed() : '';
    $calendarPriceRules = $calendarData !== null ? [] : wallos_get_subscription_price_rules_map($db, $userId, true);
    $paidDueDates = $calendarData['paid'] ?? wallos_get_paid_due_dates_map(
      $db, $userId,
      sprintf('%04d-%02d-01', $calendarYear, $calendarMonth),
      sprintf('%04d-%02d-%02d', $calendarYear, $calendarMonth, $daysInMonth),
      false
    );

    foreach ($subscriptions as $subscription) {
      $nextPaymentTimestamp = wallos_calendar_parse_date($subscription['next_payment'] ?? '');
      $subscriptionId = (int) $subscription['id'];
      $paymentDates = $calendarData !== null
        ? array_map('wallos_calendar_parse_date', $calendarData['dates'][$subscriptionId] ?? [])
        : wallos_calendar_get_payment_dates(
        $subscription,
        $calendarYear,
        $calendarMonth,
        $yearsToLoad
      );

      foreach ($paymentDates as $paymentDate) {
        $dayNumber = (int) date('j', $paymentDate);
        $dueDate = date('Y-m-d', $paymentDate);
        $paid = isset($paidDueDates[(int) $subscription['id']][$dueDate]);
        $effectiveCalendarPrice = $calendarData['prices'][$subscriptionId][$dueDate] ?? wallos_get_effective_subscription_price_for_due_date(
          $subscription, $calendarPriceRules[(int) $subscription['id']] ?? [],
          $dueDate, $db, $userId);
        $pricedSubscription = array_replace($subscription, [
          'price' => $effectiveCalendarPrice['amount_original'],
          'currency_id' => $effectiveCalendarPrice['currency_id'],
        ]);
        $displaySubscription = $calendarPrivacyEnabled
          ? wallos_screenshot_privacy_mask_subscription(
              $pricedSubscription,
              $calendarPrivacySeed,
              $lang,
              'calendar'
            )
          : $pricedSubscription;
        $isCurrentNextPayment = $nextPaymentTimestamp !== false
          && $dueDate === date('Y-m-d', $nextPaymentTimestamp);
        $countdown = wallos_calendar_get_payment_state($paymentDate, $nextPaymentTimestamp, $today, $paid);
        $isDueThisMonth = $sameAsCurrent && !$paid
          && $isCurrentNextPayment
          && date('Y-m', $nextPaymentTimestamp) === sprintf('%04d-%02d', $calendarYear, $calendarMonth);
        $paymentsByDay[$dayNumber][] = [
          'subscription' => $displaySubscription,
          'display_price' => CurrencyFormatter::format($displaySubscription['price'],
            $effectiveCalendarPrice['currency_code'] ?: $code),
          'countdown' => $countdown,
          'due_date' => $dueDate,
          'is_forecast' => $nextPaymentTimestamp !== false && $dueDate > date('Y-m-d', $nextPaymentTimestamp),
          'is_due_this_month' => $isDueThisMonth,
        ];

        $convertedPrice = $effectiveCalendarPrice['amount_main'];
        $totalCostThisMonth += $convertedPrice;
        $numberOfSubscriptionsToPayThisMonth++;
        if (!$paid && wallos_calendar_is_due($paymentDate, $today)) {
          $amountDueThisMonth += $convertedPrice;
        }
      }
    }
    ?>

    <div class="calendar">
      <div class="calendar-header">
        <?php foreach ($calendarWeekDays as $calendarWeekDay): ?>
          <div class="calendar-cell"><?= translate($calendarWeekDay['key'], $i18n) ?></div>
        <?php endforeach; ?>
      </div>
      <div class="calendar-body">
        <div class="week calendar-row">
          <?php
          $dayOfWeek = 0;
          for ($i = 0; $i < $firstDayOfWeek; $i++) {
            ?>
            <div class="calendar-cell empty">
              <div class="calendar-cell-header">
                <span class="day">&nbsp;</span>
              </div>
              <div class="calendar-cell-content"></div>
            </div>
            <?php
            $dayOfWeek++;
          }
          for ($day = 1; $day <= $daysInMonth; $day++) {
            if ($dayOfWeek > 0 && $dayOfWeek % 7 == 0) {
              ?>
            </div>
            <div class="week calendar-row">
              <?php
            }
            $dayClass = ($day == $todayDay && $calendarMonth == $todayMonth && $calendarYear == $todayYear) ? 'today' : '';
            ?>
            <?php
            $dayPayments = $paymentsByDay[$day] ?? [];
            $hasDueThisMonth = false;
            foreach ($dayPayments as $dayPayment) {
              if (!empty($dayPayment['is_due_this_month'])) {
                $hasDueThisMonth = true;
                break;
              }
            }
            $dayClass .= $hasDueThisMonth ? ' calendar-cell--has-current-due' : '';
            ?>
            <div class="calendar-cell <?= $dayClass ?>">
              <div class="calendar-cell-header">
                <span class="day"><?= $day ?></span>
              </div>
              <div class="calendar-cell-content">
                <?php foreach ($dayPayments as $payment): ?>
                  <?php
                  $subscription = $payment['subscription'];
                  $countdown = $payment['countdown'];
                  $countdownState = is_array($countdown) ? (string) ($countdown['state'] ?? 'upcoming') : 'upcoming';
                  $countdownDays = is_array($countdown) ? (int) ($countdown['days'] ?? 0) : 0;
                  $countdownLabel = match ($countdownState) {
                    'completed' => translate('calendar_renewal_completed', $i18n),
                    'past-schedule' => translate('calendar_renewal_past_schedule', $i18n),
                    'blocked' => translate('calendar_renewal_handle_previous_first', $i18n),
                    'overdue' => sprintf(translate('calendar_renewal_overdue_days', $i18n), $countdownDays),
                    'today' => translate('calendar_renewal_due_today', $i18n),
                    default => sprintf(translate($payment['is_forecast']
                      ? 'calendar_renewal_forecast_days'
                      : 'calendar_renewal_days_until', $i18n), $countdownDays),
                  };
                  $titleClasses = 'calendar-subscription-title calendar-subscription-title--' . $countdownState;
                  if (!empty($payment['is_due_this_month'])) {
                    $titleClasses .= ' calendar-subscription-title--current-due';
                  }
                  ?>
                  <div class="<?= $titleClasses ?>" data-subscription-id="<?= (int) $subscription['id'] ?>"
                    data-occurrence="<?= htmlspecialchars($payment['due_date'], ENT_QUOTES, 'UTF-8') ?>"
                    role="button" tabindex="0"
                    title="<?= htmlspecialchars(wallos_decode_stored_text($subscription['name']) . ' · ' . $payment['display_price'] . ' · ' . $countdownLabel, ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8') ?>"
                    aria-label="<?= htmlspecialchars(wallos_decode_stored_text($subscription['name']) . ' · ' . $payment['display_price'] . ' · ' . $countdownLabel, ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8') ?>"
                    onClick="openSubscriptionModal(<?= (int) $subscription['id'] ?>, this.dataset.occurrence)">
                    <span class="calendar-subscription-name"><?= htmlspecialchars(wallos_decode_stored_text($subscription['name']), ENT_QUOTES, 'UTF-8') ?></span>
                    <span class="calendar-subscription-meta"><span class="calendar-subscription-price"><?= htmlspecialchars($payment['display_price'], ENT_QUOTES | ENT_SUBSTITUTE, 'UTF-8') ?></span>
                    <?php if ((int) $subscription['cycle'] !== 5): ?>
                      <span class="calendar-subscription-renewal-type"><?= translate(!empty($subscription['auto_renew']) ? 'automatically_renews' : 'manual_renewal', $i18n) ?></span>
                    <?php endif; ?></span>
                    <span class="calendar-subscription-countdown"><?= htmlspecialchars($countdownLabel, ENT_QUOTES, 'UTF-8') ?></span>
                    <?php if (!empty($payment['is_due_this_month'])): ?>
                      <span class="calendar-subscription-renewal-flag"><?= translate('calendar_renewal_due_this_month', $i18n) ?></span>
                    <?php endif; ?>
                  </div>
                <?php endforeach; ?>
              </div>
            </div>
            <?php
            $dayOfWeek++;
          }
          while ($dayOfWeek % 7 != 0) {
            ?>
            <div class="calendar-cell empty">
              <div class="calendar-cell-header">
                <span class="day">&nbsp;</span>
              </div>
              <div class="calendar-cell-content"></div>
            </div>
            <?php
            $dayOfWeek++;
          }
          ?>
        </div>
      </div>
    </div>

    <?php
      if ($budget > 0 && $totalCostThisMonth > $budget) {
        $overBudgetAmount = $totalCostThisMonth - $budget;
        $overBudgetAmount = CurrencyFormatter::format($overBudgetAmount, $code);
        ?>
          <div class="over-budget">
            <i class="fa-solid fa-exclamation-triangle"></i>
            <?= translate('over_budget_warning', $i18n) ?>  (<?= $overBudgetAmount ?>)
          </div>
        <?php
      }
    ?>    

    <div class="calendar-monthly-stats">
      <div class="calendar-monthly-stats-header">
        <h3><?= translate("stats", $i18n) ?></h3>
      </div>
      <div class="statistics">
        <div class="statistic">
          <span>
            <?= $numberOfSubscriptionsToPayThisMonth ?></span>
          <div class="title"><?= translate("calendar_scheduled_payments", $i18n) ?></div>
        </div>
        <div class="statistic">
          <span><?= CurrencyFormatter::format($totalCostThisMonth, $code) ?></span>
          <div class="title"><?= translate("calendar_scheduled_total", $i18n) ?></div>
        </div>
        <div class="statistic">
          <span><?= CurrencyFormatter::format($amountDueThisMonth, $code) ?></span>
          <div class="title"><?= translate("amount_due", $i18n) ?></div>
        </div>
      </div>
    </div>

</section>

<div id="subscriptionModal" class="subscription-modal">
  <div class="modal-content">
    <div id="subscriptionModalContent"></div>
  </div>
</div>

<script defer src="scripts/calendar.js?v=<?= $calendarJsVersion ?>"></script>
<?php
require_once 'includes/footer.php';
?>
