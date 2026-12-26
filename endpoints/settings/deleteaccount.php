<?php

require_once '../../includes/connect_endpoint.php';
require_once '../../includes/validate_endpoint.php';
require_once '../../includes/user_data_cleanup.php';

$postData = file_get_contents("php://input");
$data = json_decode($postData, true);
require_once '../../includes/account_confirmation.php';
wallos_require_account_confirmation($db, (int) $userId, $data['current_password'] ?? '', $i18n);

$userIdToDelete = (int) ($data['userId'] ?? 0);

if ($userIdToDelete == 1 || $userIdToDelete != $userId) {
    die(json_encode([
        "success" => false,
        "message" => translate('error', $i18n)
    ]));
} else {
    try {
        wallos_delete_user_data($db, $userIdToDelete, __DIR__ . '/../../');
    } catch (Throwable $throwable) {
    wallos_database_emit_busy_response_if_needed($i18n, $throwable, $db ?? null);
        die(json_encode([
            "success" => false,
            "message" => translate('error', $i18n)
        ]));
    }

    die(json_encode([
        "success" => true,
        "message" => translate('success', $i18n)
    ]));

}
