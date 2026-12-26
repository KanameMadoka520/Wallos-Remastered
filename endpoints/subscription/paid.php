<?php
require_once __DIR__ . '/../../includes/connect_endpoint.php';
require_once __DIR__ . '/../../includes/validate_endpoint.php';
require_once __DIR__ . '/../../includes/paid_actions.php';
require_once __DIR__ . '/../../includes/getsettings.php';
require_once __DIR__ . '/../../includes/screenshot_privacy.php';

header('Content-Type: application/json; charset=utf-8');
if (wallos_screenshot_privacy_enabled($settings)) {
    wallos_auth_emit_async_error($i18n, 'screenshot_privacy_mode_blocked', 403);
}
$data = json_decode(file_get_contents('php://input'), true);
if (!is_int($data['id'] ?? null) || $data['id'] < 1
    || !is_string($data['expected_due_date'] ?? null)
    || !in_array($data['action'] ?? '', ['mark', 'undo'], true)
    || !is_int($data['payment_id'] ?? 0)) {
    wallos_auth_emit_async_error($i18n, 'invalid_arguments', 400);
}
try {
    $result = wallos_payment_write_transaction($db, function () use ($db, $userId, $data) {
        $quote = wallos_paid_quote($db, $userId, $data['id'], $data['action'],
            $data['expected_due_date'], $data['payment_id'] ?? 0);
        if (($data['preview'] ?? false) === true) return ['quote'=>$quote];
        if (!is_string($data['version'] ?? null) || !hash_equals($quote['version'], $data['version'])) {
            throw new DomainException('schedule_changed');
        }
        return wallos_apply_paid_quote($db, $userId, $quote);
    });
    echo json_encode(['success'=>true, 'message'=>translate('success', $i18n)] + $result);
} catch (DomainException $error) {
    $key = match ($error->getMessage()) {
        'already_paid' => 'paid_already_recorded',
        'no_amount' => 'paid_amount_missing',
        default => 'subscription_renewal_schedule_changed',
    };
    wallos_auth_emit_async_error($i18n, $error->getMessage(), 409, [], $key);
} catch (Throwable $error) {
    wallos_database_emit_busy_response_if_needed($i18n, $error, $db);
    wallos_auth_emit_async_error($i18n, 'payment_failed', 500);
}
