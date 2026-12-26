<?php
require_once '../../includes/connect_endpoint.php';
require_once '../../includes/subscription_relations.php';
require_once '../../includes/getdbkeys.php';
require_once '../../includes/markdown.php';
require_once '../../includes/inputvalidation.php';
require_once '../../includes/subscription_trash.php';
require_once '../../includes/getsettings.php';
require_once '../../includes/screenshot_privacy.php';

wallos_endpoint_require_authenticated($i18n);

if ($_SERVER["REQUEST_METHOD"] === "POST") {
    $postData = file_get_contents("php://input");
    $data = json_decode($postData, true);

    $id = filter_var($data['id'] ?? null, FILTER_VALIDATE_INT, ['options'=>['min_range'=>1]]) ?: 0;

    $stmt = $db->prepare('SELECT * FROM subscriptions WHERE id = :id AND user_id = :userId AND lifecycle_status = :lifecycle_status');
    $stmt->bindParam(':id', $id, SQLITE3_INTEGER);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $stmt->bindValue(':lifecycle_status', WALLOS_SUBSCRIPTION_STATUS_ACTIVE, SQLITE3_TEXT);
    $result = $stmt->execute();

    if ($result === false) {
        die(json_encode([
            'success' => false,
            'message' => "Subscription not found"
        ]));
    }

    $subscription = $result->fetchArray(SQLITE3_ASSOC); // Fetch the subscription details as an associative array

    if ($subscription) {
        // get payer name from household object
        $subscription['payer_user'] = wallos_subscription_relation_names($db, $subscription, 'payer', $members);
        $subscription['category'] = wallos_subscription_relation_names($db, $subscription, 'category', $categories);
        $subscription['payment_method'] = $payment_methods[$subscription['payment_method_id']]['name'] ?? '';
        $subscription['currency'] = $currencies[$subscription['currency_id']]['symbol'] ?? '';
        $subscription['price'] = number_format($subscription['price'], 2);
        $subscription['notes_html'] = wallos_render_markdown(wallos_decode_stored_text($subscription['notes'] ?? ''));

        if (!wallos_screenshot_privacy_enabled($settings)) {
            require_once __DIR__ . '/../../includes/paid_actions.php';
            $subscription += wallos_paid_display($db, $userId, $subscription);
        } else {
            $subscription = wallos_screenshot_privacy_mask_subscription(
                $subscription,
                wallos_screenshot_privacy_seed(),
                $lang,
                'calendar-modal'
            );
        }

        echo json_encode([
            'success' => true,
            'data' => $subscription
        ]);
    } else {
        echo json_encode([
            'success' => false,
            'message' => "Subscription not found"
        ]);
    }
}
?>
