<?php
require_once __DIR__ . '/../../includes/connect_endpoint.php';
require_once __DIR__ . '/../../includes/validate_endpoint.php';
require_once __DIR__ . '/../../includes/ai_profiles.php';
header('Content-Type: application/json; charset=UTF-8');
$data = json_decode(file_get_contents('php://input'), true);
echo json_encode(is_array($data)
    ? wallos_ai_profile_change($db, $userId, $data, $i18n)
    : ai_failure($i18n, 'invalid_settings'));
