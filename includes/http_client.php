<?php

// Only deployment-controlled lowercase variables are accepted. HTTP_PROXY may
// come from a caller's Proxy header under CGI (httpoxy).
function wallos_proxy_for_url($url)
{
    $scheme = strtolower((string) parse_url($url, PHP_URL_SCHEME));
    $host = strtolower((string) parse_url($url, PHP_URL_HOST));
    $port = parse_url($url, PHP_URL_PORT) ?: ($scheme === 'https' ? 443 : 80);
    foreach (explode(',', (string) getenv('no_proxy', true)) as $entry) {
        $entry = strtolower(trim($entry));
        if ($entry === '*' || $entry === $host || $entry === "$host:$port"
            || (str_starts_with($entry, '.') && str_ends_with($host, $entry))) return '';
    }
    $names = $scheme === 'https' ? ['https_proxy', 'http_proxy', 'all_proxy'] : ['http_proxy', 'all_proxy'];
    foreach ($names as $name) {
        $value = getenv($name, true);
        if ($value !== false && trim($value) !== '') {
            return trim($value);
        }
    }
    return '';
}

function wallos_http_literal_url($url): bool
{
    if (!is_string($url) || $url === '' || preg_match('/[\x00-\x20\x7f]/', $url) || str_contains($url, '\\')) return false;
    $parts = parse_url($url);
    return $parts && in_array(strtolower($parts['scheme'] ?? ''), ['https', 'http'], true)
        && preg_match('/^(?:[a-z0-9._-]+|\[[a-f0-9:.]+\])$/iD', $parts['host'] ?? '')
        && !isset($parts['user']) && !isset($parts['pass'])
        && (!isset($parts['port']) || $parts['port'] > 0);
}

function wallos_proxy_allows_target(string $url, string $proxy): bool
{
    if (!wallos_http_literal_url($url)) return false;
    if ($proxy === '') return true;
    $type = strtolower((string) parse_url($proxy, PHP_URL_SCHEME));
    // SOCKS4 / SOCKS5 use local DNS and preserve our validated destination.
    if (in_array($type, ['socks4', 'socks5'], true)) return true;
    if (!in_array($type, ['http', 'https', 'socks4a', 'socks5h'], true)) return false;
    // A proxy that resolves the host remotely cannot honor a local IP pin.
    // Limit those connections to exact, application-selected HTTPS origins.
    if (strtolower(parse_url($url, PHP_URL_SCHEME)) !== 'https' || (parse_url($url, PHP_URL_PORT) ?: 443) !== 443) return false;
    return in_array(strtolower(parse_url($url, PHP_URL_HOST)), [
        'api.telegram.org', 'api.pushover.net', 'www.pushplus.plus', 'sctapi.ftqq.com',
        'discord.com', 'discordapp.com', 'api.openai.com', 'openrouter.ai', 'generativelanguage.googleapis.com',
        'data.fixer.io', 'api.frankfurter.dev', 'api.frankfurter.app', 'api.allratestoday.com',
        'allratestoday.com', 'raw.githubusercontent.com', 'api.github.com', 'www.google.com',
        'icons.duckduckgo.com', 'www.googleapis.com', 'cdn.jsdelivr.net', 'cdn.simpleicons.org',
    ], true);
}

function wallos_http_exec($ch)
{
    $url = (string) curl_getinfo($ch, CURLINFO_EFFECTIVE_URL);
    $proxy = wallos_proxy_for_url($url);
    if (!wallos_proxy_allows_target($url, $proxy)) return false;
    curl_setopt_array($ch, [
        CURLOPT_PROXY => $proxy,
        CURLOPT_NOPROXY => $proxy === '' ? '*' : '',
        CURLOPT_PROTOCOLS => CURLPROTO_HTTP | CURLPROTO_HTTPS,
        CURLOPT_FOLLOWLOCATION => false,
    ]);
    return curl_exec($ch);
}
