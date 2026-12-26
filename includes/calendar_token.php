<?php
// The full random value leaves the server only on creation. A digest cannot be
// used in the feed URL, as a session, or as an application/agent API key.
function wallos_calendar_token_active(SQLite3 $db, int $userId): bool
{
    $stmt = $db->prepare('SELECT 1 FROM calendar_tokens WHERE user_id = :uid');
    $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
    return (bool) $stmt->execute()->fetchArray(SQLITE3_NUM);
}

function wallos_calendar_token_change(SQLite3 $db, int $userId, string $action): ?string
{
    if ($action === 'revoke') {
        $stmt = $db->prepare('DELETE FROM calendar_tokens WHERE user_id = :uid');
        $token = null;
    } elseif ($action === 'rotate') {
        $token = 'wcal_' . bin2hex(random_bytes(32));
        $stmt = $db->prepare("INSERT INTO calendar_tokens (user_id, digest, created_at)
            SELECT id, :digest, unixepoch() FROM user WHERE id = :uid AND account_status = 'active'
            ON CONFLICT(user_id) DO UPDATE SET digest = excluded.digest, created_at = excluded.created_at");
        $stmt->bindValue(':digest', hash('sha256', $token), SQLITE3_TEXT);
    } else {
        throw new InvalidArgumentException('Invalid calendar action');
    }
    $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
    if (!$stmt->execute() || ($token !== null && $db->changes() !== 1)) {
        throw new RuntimeException('Calendar token could not be updated');
    }
    return $token;
}

function wallos_calendar_feed_account(SQLite3 $db, $token, $apiKey): ?array
{
    if ($token !== null) {
        if (!is_string($token) || !preg_match('/^wcal_[a-f0-9]{64}$/D', $token)) return null;
        $stmt = $db->prepare("SELECT u.id, u.main_currency FROM calendar_tokens t JOIN user u ON u.id = t.user_id
            WHERE t.digest = :digest AND u.account_status = 'active'");
        $stmt->bindValue(':digest', hash('sha256', $token), SQLITE3_TEXT);
    } else {
        // Legacy API clients may still use the key in an authenticated header or POST.
        if (!is_string($apiKey) || trim($apiKey) === '') return null;
        $stmt = $db->prepare("SELECT id, main_currency FROM user WHERE api_key = :api_key AND account_status = 'active'");
        $stmt->bindValue(':api_key', $apiKey, SQLITE3_TEXT);
    }
    return $stmt->execute()->fetchArray(SQLITE3_ASSOC) ?: null;
}
