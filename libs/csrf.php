<?php
require_once __DIR__ . '/../includes/auth_session.php';

wallos_auth_start_session();

// Synchronizer token lives in the server session. Login, logout and account
// changes replace the session state. Opening another tab cannot expire a form.
function wallos_rotate_csrf_token(): string
{
    return $_SESSION['csrf_token'] = bin2hex(random_bytes(32));
}

function generate_csrf_token(): string
{
    return !empty($_SESSION['csrf_token']) ? $_SESSION['csrf_token'] : wallos_rotate_csrf_token();
}

function verify_csrf_token($token): bool
{
    return is_string($token) && $token !== '' && !empty($_SESSION['csrf_token'])
        && hash_equals($_SESSION['csrf_token'], $token);
}
