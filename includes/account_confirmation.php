<?php
require_once __DIR__ . '/login_rate_limit.php';
require_once __DIR__ . '/auth_session.php';

function wallos_is_recent_oidc_login(): bool
{
    return !empty($_SESSION['from_oidc']) && ($_SESSION['reauthenticated_at'] ?? 0) > time() - 300;
}

// Reconfirm destructive operations even for a browser restored from a cookie.
// A fresh interactive OIDC sign-in can stand in for a local password.
function wallos_require_account_confirmation(SQLite3 $db, int $userId, $password, array $i18n): void
{
    if (getenv('DEMO_MODE')) {
        wallos_auth_emit_async_error($i18n, 'demo', 403, [], 'not_available_in_demo_mode');
    }
    $user = wallos_auth_fetch_user_by_id($db, $userId);
    if (!$user || empty($_SESSION['session_version']) ||
        !hash_equals($user['session_version'], $_SESSION['session_version'])) {
        wallos_auth_emit_async_error($i18n, 'session_expired', 401);
    }
    if (wallos_is_recent_oidc_login() && !empty($user['oidc_sub'])) {
        return;
    }
    $ip = wallos_get_login_rate_limit_ip();
    $username = wallos_normalize_login_rate_limit_username($user['username']);
    $blocked = wallos_get_login_rate_limit_block($db, $ip, $username);
    if ($blocked !== '') {
        wallos_auth_emit_async_error($i18n, 'rate_limit', 429, [], null, wallos_build_login_rate_limit_message($i18n, $blocked));
    }
    if (!is_string($password) || $password === '' || !password_verify($password, $user['password'])) {
        if (is_string($password) && $password !== '') {
            wallos_record_failed_login_attempt($db, $ip, $username);
        }
        wallos_auth_emit_async_error($i18n, 'password_required', 403, [], 'account_confirm_required');
    }
    wallos_clear_login_attempts($db, $ip, $username);
}
