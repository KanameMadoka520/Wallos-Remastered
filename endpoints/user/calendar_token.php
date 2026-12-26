<?php
require_once __DIR__ . '/../../includes/connect_endpoint.php';
require_once __DIR__ . '/../../includes/getsettings.php';
require_once __DIR__ . '/../../includes/screenshot_privacy.php';
require_once __DIR__ . '/../../includes/calendar_token.php';
require_once __DIR__ . '/../../libs/csrf.php';

header('Content-Type: application/json; charset=utf-8');
header('Cache-Control: private, no-store');
wallos_endpoint_require_authenticated($i18n);
if ($_SERVER['REQUEST_METHOD'] !== 'POST') {
    header('Allow: POST');
    wallos_auth_emit_async_error($i18n, 'invalid_request_method', 405);
}
if (!verify_csrf_token($_SERVER['HTTP_X_CSRF_TOKEN'] ?? '')) {
    wallos_auth_emit_async_error($i18n, 'invalid_csrf', 403);
}
if (wallos_screenshot_privacy_enabled($settings)) {
    wallos_auth_emit_async_error($i18n, 'screenshot_privacy_mode_blocked', 403);
}
$action = $_POST['action'] ?? '';
if (!in_array($action, ['rotate', 'revoke'], true)) {
    wallos_auth_emit_async_error($i18n, 'invalid_action', 400);
}
$token = wallos_calendar_token_change($db, $userId, $action);
echo json_encode(['success' => true, 'token' => $token]);
