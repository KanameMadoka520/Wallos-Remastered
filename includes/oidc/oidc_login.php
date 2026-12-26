<?php

require_once __DIR__ . '/../theme_cookie_sync.php';
require_once __DIR__ . '/../request_security.php';
require_once __DIR__ . '/../auth_session.php';
require_once __DIR__ . '/../user_status.php';

if (!isset($userData)) {
    die("User data missing for OIDC login.");
}

if (wallos_is_user_trashed($userData['account_status'] ?? WALLOS_USER_STATUS_ACTIVE)) {
    $redirectQuery = wallos_prepare_trashed_login_redirect_query($userData);
    wallos_auth_reset_login_state();
    $db->close();
    header('Location: login.php?' . $redirectQuery);
    exit();
}

$userData = wallos_auth_fetch_user_by_id($db, $userData['id']);
if (!$userData) {
    wallos_auth_reset_login_state();
    header('Location: login.php');
    exit();
}
wallos_auth_sign_in($db, $userData, true);

$userId = $userData['id'];
$username = $userData['username'];
$language = $userData['language'];
$main_currency = $userData['main_currency'];

$_SESSION['from_oidc'] = true; // Indicate this session is from OIDC login
if (isset($tokenData['id_token']) && is_string($tokenData['id_token'])) {
    $_SESSION['oidc_id_token'] = $tokenData['id_token'];
}

$cookieExpire = time() + (86400 * 30); // 30 days

// Set language cookie
setcookie('language', $language, wallos_build_cookie_options($cookieExpire));

// Set sort order default
if (!isset($_COOKIE['sortOrder'])) {
    setcookie('sortOrder', 'manual_order', wallos_build_cookie_options($cookieExpire));
}

wallos_sync_theme_cookies_for_user($db, $userId, $cookieExpire);

// Done
$db->close();
header("Location: .");
exit();
