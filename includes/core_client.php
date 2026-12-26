<?php
/**
 * Only authenticated page reads use the optional local engine. Never forward
 * a URL, credentials from a request, SQL, or reads inside a write transaction.
 */
function wallos_core_read(string $route, int $userId, array $params = []): ?array
{
    $socket = '/run/wallos/core/service.sock';
    if (!in_array($route, ['list', 'calendar', 'analytics'], true) || !function_exists('curl_init')
        || !defined('CURLOPT_UNIX_SOCKET_PATH') || !file_exists($socket)
        || $userId < 1 || empty($_SESSION['loggedin']) || $userId !== (int) ($_SESSION['userId'] ?? 0)
        || empty($_SESSION['session_version']) || getenv('WALLOS_CORE_ENABLED') === '0') {
        return null;
    }
    $body = json_encode([
        'account' => $userId, 'version' => $_SESSION['session_version'], 'today' => date('Y-m-d'),
    ] + $params, JSON_THROW_ON_ERROR);
    $client = curl_init('http://localhost/v1/' . $route);
    curl_setopt_array($client, [
        CURLOPT_UNIX_SOCKET_PATH => $socket,
        CURLOPT_POST => true,
        CURLOPT_POSTFIELDS => $body,
        CURLOPT_HTTPHEADER => ['Content-Type: application/json', 'Expect:'],
        CURLOPT_PROXY => '',
        CURLOPT_PROTOCOLS => CURLPROTO_HTTP,
        CURLOPT_FOLLOWLOCATION => false,
        CURLOPT_RETURNTRANSFER => true,
        CURLOPT_CONNECTTIMEOUT_MS => 100,
        CURLOPT_TIMEOUT_MS => 2500,
    ]);
    $raw = curl_exec($client);
    $status = curl_getinfo($client, CURLINFO_RESPONSE_CODE);
    if ($status === 403) {
        // Revocation between gateway authentication and the read snapshot.
        http_response_code(401);
        exit;
    }
    $snapshot = $status === 200 && is_string($raw) ? json_decode($raw, true) : null;
    if (!is_array($snapshot) || !isset($snapshot['subscriptions'])) {
        error_log('Wallos core read unavailable, using local renderer for ' . $route . ' (' . $status . ')');
        return null;
    }
    if (!headers_sent()) {
        header('Server-Timing: wallos_core;dur=' . round(curl_getinfo($client, CURLINFO_TOTAL_TIME) * 1000, 2));
    }
    return $snapshot;
}
