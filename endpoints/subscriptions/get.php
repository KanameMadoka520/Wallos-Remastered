<?php
require_once '../../includes/connect_endpoint.php';
require_once '../../includes/subscription_relations.php';

require_once '../../includes/currency_formatter.php';
require_once '../../includes/getdbkeys.php';
require_once '../../includes/subscription_media.php';
require_once '../../includes/subscription_trash.php';
require_once '../../includes/subscription_payment_records.php';
require_once '../../includes/subscription_payment_history.php';
require_once '../../includes/subscription_price_rules.php';
require_once '../../includes/subscription_pages.php';
require_once '../../includes/payment_icons.php';

include_once '../../includes/list_subscriptions.php';

require_once '../../includes/getsettings.php';
require_once '../../includes/screenshot_privacy.php';

$theme = "light";
if (isset($settings['theme'])) {
  $theme = $settings['theme'];
}

$colorTheme = "purple";
if (isset($settings['color_theme'])) {
  $colorTheme = $settings['color_theme'];
}

wallos_endpoint_require_authenticated($i18n);

if (isset($_SESSION['loggedin']) && $_SESSION['loggedin'] === true) {
  $jsonResponseRequested = strtolower(trim((string) ($_GET['format'] ?? ''))) === 'json';
  $hideDisabledSubscriptions = isset($settings['hideDisabledSubscriptions'])
    && $settings['hideDisabledSubscriptions'] === 'true';
  $mainCurrencyId = (int) $currentAuthenticatedUser['main_currency'];
  $currentSubscriptionPageFilter = wallos_resolve_subscription_page_filter(
    $db, $userId, $_GET['subscription_page'] ?? WALLOS_SUBSCRIPTION_PAGE_FILTER_ALL
  );
  require_once __DIR__ . '/../../includes/subscription_list_data.php';
  $listFilter = wallos_list_filter($_GET, $currentSubscriptionPageFilter, $settings, $_COOKIE['sortOrder'] ?? null);
  $sortOrder = $listFilter['sort'];
  $sort = $sortOrder;
  $listData = wallos_load_subscription_list($db, (int) $userId, $listFilter);
  $subscriptions = $listData['subscriptions'];

  $print = wallos_subscription_cards($db, (int) $userId, $mainCurrencyId, $listData, $sortOrder,
        $settings, $currencies, $payment_methods, $categories, $i18n);

  if (wallos_screenshot_privacy_enabled($settings)) {
    $print = wallos_screenshot_privacy_mask_subscriptions(
      $print,
      wallos_screenshot_privacy_seed(),
      $lang,
      'subscriptions-fragment'
    );
  }

  $displayCategories = $categories;
  $displayMembers = $members;
  if (wallos_screenshot_privacy_enabled($settings)) {
    $displayPrivacySeed = wallos_screenshot_privacy_seed();
    foreach ($displayCategories as $displayCategoryId => $displayCategory) {
      $displayCategories[$displayCategoryId]['name'] = wallos_screenshot_privacy_fake_group_label(
        'category',
        'category:' . (string) ($displayCategory['id'] ?? $displayCategoryId),
        $lang,
        $userId,
        $displayPrivacySeed
      );
    }
    foreach ($displayMembers as $displayMemberId => $displayMember) {
      $displayMembers[$displayMemberId]['name'] = wallos_screenshot_privacy_fake_group_label(
        'member',
        'member:' . (string) ($displayMember['id'] ?? $displayMemberId),
        $lang,
        $userId,
        $displayPrivacySeed
      );
    }
  }

  $visibleSubscriptionCount = count($print ?? []);
  $fragmentBufferLevel = ob_get_level();
  if ($jsonResponseRequested) {
    ob_start();
  }

  try {
    if ($visibleSubscriptionCount > 0) {
      printSubscriptions($print, $sort, $displayCategories, $displayMembers, $i18n, $colorTheme, "../../", $settings['disabledToBottom'], $settings['mobileNavigation'], $settings['showSubscriptionProgress'], $currencies, $lang);
    }

    if ($visibleSubscriptionCount === 0) {
      ?>
      <div class="no-matching-subscriptions">
        <p>
          <?= translate('no_matching_subscriptions', $i18n) ?>
        </p>
        <?php if (wallos_get_subscription_page_filter_value($currentSubscriptionPageFilter) !== WALLOS_SUBSCRIPTION_PAGE_FILTER_ALL): ?>
          <button class="button" data-subscription-action="select-page-filter" data-filter="all">
            <span class="fa-solid fa-table-list"></span>
            <?= wallos_translate_with_fallback('subscription_page_all', 'All', $i18n) ?>
          </button>
        <?php else: ?>
          <button class="button" data-subscription-action="clear-filters">
            <span class="fa-solid fa-minus-circle"></span>
            <?= translate('clear_filters', $i18n) ?>
          </button>
        <?php endif; ?>
        <img src="images/siteimages/empty.png" alt="<?= translate('empty_page', $i18n) ?>" />
      </div>
      <?php
    }
  } catch (Throwable $throwable) {
    if ($jsonResponseRequested) {
      while (ob_get_level() > $fragmentBufferLevel) {
        ob_end_clean();
      }
    }
    throw $throwable;
  }

  if ($jsonResponseRequested) {
    $subscriptionsHtml = (string) ob_get_clean();
    $pagePayload = wallos_get_subscription_pages_payload($db, $userId, $hideDisabledSubscriptions);
    if (wallos_screenshot_privacy_enabled($settings)) {
      $pagePrivacySeed = wallos_screenshot_privacy_seed();
      foreach ($pagePayload['pages'] as $pageIndex => $page) {
        $pagePayload['pages'][$pageIndex]['name'] = wallos_screenshot_privacy_fake_name(
          'subscription-page:' . (string) ($page['id'] ?? $pageIndex),
          $pagePrivacySeed,
          $lang
        );
      }
    }

    header('Content-Type: application/json; charset=UTF-8');
    header('Cache-Control: private, no-store, max-age=0');
    $encodedResponse = json_encode([
      'success' => true,
      'html' => $subscriptionsHtml,
      'current_filter' => wallos_get_subscription_page_filter_value($currentSubscriptionPageFilter),
      'visible_count' => $visibleSubscriptionCount,
      'pages' => $pagePayload['pages'],
      'counts' => $pagePayload['counts'],
    ], JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES | JSON_INVALID_UTF8_SUBSTITUTE);
    if ($encodedResponse === false) {
      throw new RuntimeException(translate('error', $i18n));
    }

    $db->close();
    echo $encodedResponse;
    exit;
  }
}

$db->close();
?>
