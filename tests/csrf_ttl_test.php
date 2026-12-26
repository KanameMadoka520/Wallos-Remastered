<?php
require_once __DIR__ . '/../libs/csrf.php';

function wallos_csrf_assert(bool $ok, string $message): void
{
    if (!$ok) throw new RuntimeException($message);
}

$_SESSION = [];
$anonymous = generate_csrf_token();
wallos_csrf_assert(strlen($anonymous) === 64, 'Expected a fresh token.');
$db = new SQLite3(':memory:');
$db->enableExceptions(true);
$db->exec("CREATE TABLE user(id INTEGER PRIMARY KEY, username TEXT, password TEXT, oidc_sub TEXT, account_status TEXT, main_currency INTEGER);
    CREATE TABLE settings(user_id INTEGER);
    CREATE TABLE subscription_pages(id INTEGER PRIMARY KEY, user_id INTEGER);
    CREATE TABLE subscriptions(id INTEGER PRIMARY KEY, user_id INTEGER);
    CREATE TABLE subscription_payment_records(id INTEGER PRIMARY KEY);
    CREATE TABLE ai_settings(id INTEGER PRIMARY KEY,user_id INTEGER);
    CREATE TABLE login_tokens(user_id INTEGER,token TEXT,timestamp TEXT DEFAULT CURRENT_TIMESTAMP);
    INSERT INTO user VALUES (1,'test','old',NULL,'active',1);
    INSERT INTO ai_settings VALUES(1,1),(2,1),(3,2);");
require __DIR__ . '/../migrations/000087.php';
require __DIR__ . '/../migrations/000087.php';
wallos_csrf_assert($db->querySingle("SELECT group_concat(id) FROM (SELECT id FROM ai_settings WHERE is_active=1 ORDER BY id)") === '2,3', 'Keep the newest profile for each user.');
$user = wallos_auth_fetch_user_by_id($db, 1);
wallos_auth_sign_in($db, $user, true);
wallos_csrf_assert(!verify_csrf_token($anonymous), 'Login must separate guest and user sessions.');
$token = generate_csrf_token();
$_SESSION['csrf_token_created_at'] = time() - 86400;
wallos_csrf_assert(verify_csrf_token($token) && generate_csrf_token() === $token, 'A form remains valid past 30 minutes and through other tab loads.');
foreach ([null, '', [], substr($token, 1), $anonymous] as $wrong) {
    wallos_csrf_assert(!verify_csrf_token($wrong), 'Malformed or unrelated token was accepted.');
}
$remember = $_SESSION['token'];
wallos_csrf_assert($db->querySingle('SELECT token FROM login_tokens') !== $remember, 'Remember tokens must not be stored in plaintext.');
wallos_csrf_assert(wallos_auth_is_token_valid_for_user($db, 1, $remember), 'New cookie rejected.');
$db->exec("UPDATE login_tokens SET timestamp = datetime('now','-31 days')");
wallos_csrf_assert(!wallos_auth_is_token_valid_for_user($db, 1, $remember), 'Expired cookie worked.');
$db->exec("INSERT INTO login_tokens(user_id,token) VALUES(1,'$remember')");
wallos_csrf_assert(wallos_auth_is_token_valid_for_user($db, 1, $remember), 'Existing unexpired cookie rejected.');
$db->exec("UPDATE user SET password='new' WHERE id=1");
wallos_csrf_assert(!wallos_auth_is_token_valid_for_user($db, 1, $remember), 'Password change retained a login cookie.');
wallos_csrf_assert(!wallos_auth_resolve_authenticated_user($db)['authenticated'] && !verify_csrf_token($token), 'Old tab survived password reset.');
wallos_auth_start_session();
wallos_auth_apply_user_session(wallos_auth_fetch_user_by_id($db,1));
$db->exec("DELETE FROM user WHERE id=1; INSERT INTO user(id,username,account_status) VALUES(1,'test','active')");
wallos_csrf_assert(!wallos_auth_resolve_authenticated_user($db)['authenticated'], 'A reused account id inherited an old session.');
echo "Session, CSRF, account identity and remember-me regression checks passed.\n";
