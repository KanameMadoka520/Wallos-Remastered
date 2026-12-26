<?php

use PHPMailer\PHPMailer\PHPMailer;
use PHPMailer\PHPMailer\SMTP;
use PHPMailer\PHPMailer\Exception;

require_once '../../includes/connect_endpoint.php';
require_once '../../includes/validate_endpoint.php';
require_once '../../includes/ssrf_helper.php';
require_once '../../includes/instance_config.php';

$postData = file_get_contents("php://input");
$data = json_decode($postData, true);
if (!is_array($data)) {
    http_response_code(400);
    die(json_encode(['success' => false, 'message' => translate('error', $i18n)]));
}
// Instance credentials are never a fallback for ordinary notification tests.
if (!empty($data['instance_smtp'])) {
    if ((int) $userId !== 1) {
        http_response_code(403);
        die(json_encode(['success' => false, 'message' => translate('error', $i18n)]));
    }
    $configuration = wallos_get_effective_admin_configuration($db);
    foreach ([
        'smtpaddress' => 'smtp_address', 'smtpport' => 'smtp_port',
        'encryption' => 'encryption', 'smtpusername' => 'smtp_username',
        'smtppassword' => 'smtp_password', 'fromemail' => 'from_email',
    ] as $field => $column) {
        if (isset($configuration['managed_fields'][$column])) {
            $data[$field] = $configuration['settings'][$column];
        }
    }
}


if (
    !isset($data["smtpaddress"]) || $data["smtpaddress"] == "" ||
    !isset($data["smtpport"]) || $data["smtpport"] == ""
) {
    $response = [
        "success" => false,
        "message" => translate('fill_all_fields', $i18n)
    ];
    die(json_encode($response));
} else {
    $encryption = "none";
    if (isset($data["encryption"])) {
        $encryption = $data["encryption"];
    }

    $smtpAuth = (isset($data["smtpusername"]) && $data["smtpusername"] != "") || (isset($data["smtppassword"]) && $data["smtppassword"] != "");

    require '../../libs/PHPMailer/PHPMailer.php';
    require '../../libs/PHPMailer/SMTP.php';
    require '../../libs/PHPMailer/Exception.php';

    $smtpAddress = $data["smtpaddress"];
    $smtpPort = filter_var($data["smtpport"], FILTER_VALIDATE_INT);

    if ($smtpPort === false || $smtpPort < 1 || $smtpPort > 65535) {
        die(json_encode([
            "success" => false,
            "message" => translate('fill_all_fields', $i18n)
        ]));
    }

    $smtpTarget = wallos_resolve_smtp_target($smtpAddress, $smtpPort, $db, $userId);
    if ($smtpTarget === false) {
        die(json_encode([
            "success" => false,
            "message" => "Security Error: SMTP host must not target link-local or loopback addresses."
        ]));
    }
    $smtpUsername = $data["smtpusername"];
    $smtpPassword = $data["smtppassword"];
    $fromEmail = $data["fromemail"] ? $data['fromemail'] : "wallos@wallosapp.com";

    $mail = new PHPMailer(true);
    $mail->CharSet = "UTF-8";
    $mail->isSMTP();

    wallos_configure_smtp_target($mail, $smtpTarget);
    $mail->SMTPAuth = $smtpAuth;
    if ($smtpAuth) {
        $mail->Username = $smtpUsername;
        $mail->Password = $smtpPassword;
    }

    if ($encryption != "none") {
        $mail->SMTPSecure = $encryption;
    } else {
        $mail->SMTPSecure = false;
        $mail->SMTPAutoTLS = false;
    }

    $getUser = "SELECT * FROM user WHERE id = $userId";
    $user = $db->querySingle($getUser, true);
    $email = $user['email'];
    $name = $user['username'];

    $mail->setFrom($fromEmail, 'Wallos App');
    $mail->addAddress($email, $name);

    $mail->Subject = translate('wallos_notification', $i18n);
    $mail->Body = translate('test_notification', $i18n);

    try {
        if ($mail->send()) {
            $response = [
                "success" => true,
                "message" => translate('notification_sent_successfuly', $i18n)
            ];
        } else {
            $response = [
                "success" => false,
                "message" => translate('email_error', $i18n) . $mail->ErrorInfo
            ];
        }
    } catch (Exception $e) {
        $response = [
            "success" => false,
            "message" => translate('email_error', $i18n) . $e->getMessage()
        ];
    }

    die(json_encode($response));

}
