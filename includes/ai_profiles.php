<?php
require_once __DIR__ . '/ai_client.php';

function wallos_ai_profile(SQLite3 $db, int $uid, ?int $id): ?array
{
    // Clients predating profiles edit only the active configuration.
    if ($id === null) return ai_load_settings($db, $uid);
    if ($id === 0) return null;
    $stmt = $db->prepare('SELECT * FROM ai_settings WHERE id=:id AND user_id=:uid');
    $stmt->bindValue(':id', $id, SQLITE3_INTEGER);
    $stmt->bindValue(':uid', $uid, SQLITE3_INTEGER);
    return $stmt->execute()->fetchArray(SQLITE3_ASSOC) ?: null;
}

function wallos_ai_profiles_public(SQLite3 $db, int $uid): array
{
    $stmt = $db->prepare("SELECT id, profile_name, type, url, model, enabled, run_schedule, is_active,
        CASE WHEN api_key<>'' THEN 1 ELSE 0 END AS has_key
        FROM ai_settings WHERE user_id=:uid ORDER BY is_active DESC, id DESC");
    $stmt->bindValue(':uid', $uid, SQLITE3_INTEGER);
    $rows = $stmt->execute();
    $profiles = [];
    while ($row = $rows->fetchArray(SQLITE3_ASSOC)) {
        $row['label'] = $row['profile_name'] ?: $row['type'] . ' · ' . $row['model'];
        $profiles[] = $row;
    }
    return $profiles;
}

// Re-use secrets only for the same provider AND base URL. Editing an address
// or changing providers must never send a stored credential to a new host.
function wallos_ai_profile_key(?array $profile, string $type, string $url, string $key): string
{
    if ($type === 'ollama') return '';
    if ($key !== '' || !$profile || $type !== $profile['type']) return $key;
    if ($type === 'openai-compatible' && rtrim($url, '/') !== rtrim((string) $profile['url'], '/')) return '';
    return (string) $profile['api_key'];
}

function wallos_ai_profile_change(SQLite3 $db, int $userId, array $data, array $i18n): array
{
    $invalid = ai_failure($i18n, 'invalid_settings');
    $action = $data['action'] ?? 'save';
    if (!in_array($action, ['save', 'activate', 'delete'], true)) return $invalid;
    $id = $data['profile_id'] ?? null;
    if ($id !== null && (!is_int($id) || $id < 0)) return $invalid;
    if ($action !== 'save' && !$id) return $invalid;
    $profile = wallos_ai_profile($db, $userId, $id);
    if ($id && !$profile) return $invalid;
    $settings = [];
    if ($action === 'save') {
        foreach (['ai_type', 'api_key', 'ollama_host', 'model', 'ai_run_schedule', 'profile_name'] as $field) {
            if (isset($data[$field]) && !is_string($data[$field])) return $invalid;
        }
        if (!in_array($data['ai_enabled'] ?? false, [true, false, 0, 1, '0', '1'], true)) return $invalid;
        $type = trim($data['ai_type'] ?? '');
        $url = in_array($type, ['ollama', 'openai-compatible'], true) ? trim($data['ollama_host'] ?? '') : '';
        $name = trim($data['profile_name'] ?? $profile['profile_name'] ?? '');
        if (mb_strlen($name) > 80 || preg_match('/[\x00-\x1f\x7f]/', $name)) return $invalid;
        $settings = [
            'user_id' => $userId, 'type' => $type, 'profile_name' => $name, 'url' => $url,
            'api_key' => wallos_ai_profile_key($profile, $type, $url, trim($data['api_key'] ?? '')),
            'model' => trim($data['model'] ?? ''), 'enabled' => (int) !empty($data['ai_enabled']),
            'run_schedule' => $data['ai_run_schedule'] ?? 'manual',
        ];
        if (!in_array($settings['run_schedule'], ['manual', 'weekly', 'monthly'], true)) return $invalid;
        // Resolution can be slow. Do it before taking a SQLite write lock.
        $valid = ai_validate_settings($settings, $db, $i18n, $userId);
        if (!$valid['success']) return $valid;
    }
    $db->enableExceptions(true);
    $began = false;
    try {
        $db->exec('BEGIN IMMEDIATE');
        $began = true;
        if ($profile !== wallos_ai_profile($db, $userId, $id)) {
            $db->exec('ROLLBACK');
            return ai_failure($i18n, 'data_changed');
        }
        $target = (int) ($profile['id'] ?? 0);
        if ($action === 'delete') {
            // Deleting an active provider intentionally leaves AI off. Never
            // schedule a different provider without the owner's selection.
            $stmt = $db->prepare('DELETE FROM ai_settings WHERE id=:id AND user_id=:uid');
            $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
            $stmt->bindValue(':id', $target, SQLITE3_INTEGER);
            $stmt->execute();
            $target = 0;
        } else {
            if ($action === 'save') {
                if ($target) {
                    $stmt = $db->prepare('UPDATE ai_settings SET type=:type, profile_name=:profile_name,
                        enabled=:enabled, api_key=:api_key, model=:model, url=:url, run_schedule=:run_schedule
                        WHERE user_id=:user_id AND id=:id');
                    $stmt->bindValue(':id', $target, SQLITE3_INTEGER);
                } else {
                    $stmt = $db->prepare('INSERT INTO ai_settings(user_id,type,enabled,api_key,model,url,run_schedule,profile_name)
                        VALUES(:user_id,:type,:enabled,:api_key,:model,:url,:run_schedule,:profile_name)');
                }
                foreach ($settings as $key => $value) {
                    $stmt->bindValue(':' . $key, $value, is_int($value) ? SQLITE3_INTEGER : SQLITE3_TEXT);
                }
                $stmt->execute();
                if (!$target) $target = $db->lastInsertRowID();
            }
            if ($action === 'activate' || !$profile || !empty($profile['is_active'])) {
                $stmt = $db->prepare('UPDATE ai_settings SET is_active=0 WHERE user_id=:uid AND is_active=1');
                $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
                $stmt->execute();
                $stmt = $db->prepare('UPDATE ai_settings SET is_active=1 WHERE id=:id AND user_id=:uid');
                $stmt->bindValue(':uid', $userId, SQLITE3_INTEGER);
                $stmt->bindValue(':id', $target, SQLITE3_INTEGER);
                $stmt->execute();
                if ($db->changes() !== 1) throw new RuntimeException('Invalid provider');
            }
        }
        $active = ai_load_settings($db, $userId);
        $profiles = wallos_ai_profiles_public($db, $userId);
        $db->exec('COMMIT');
        return ['success'=>true, 'message'=>function_exists('translate') ? translate('success', $i18n) : 'Success',
            'enabled'=>!empty($active['enabled']), 'profiles'=>$profiles, 'selected_id'=>$target ?: ($active['id'] ?? 0)];
    } catch (Throwable $error) {
        if ($began) $db->exec('ROLLBACK');
        ai_log_failure($settings['type'] ?? '', $userId, 'settings_save_failed');
        return $invalid;
    }
}
