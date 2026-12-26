<?php
require_once __DIR__ . '/../../includes/webhook_headers.php';
use PHPMailer\PHPMailer\PHPMailer;
use PHPMailer\PHPMailer\SMTP;
use PHPMailer\PHPMailer\Exception;

require_once 'validate.php';
require_once __DIR__ . '/../../includes/connect_endpoint_crontabs.php';
require_once __DIR__ . '/../../includes/subscription_trash.php';
require_once __DIR__ . '/../../includes/ssrf_helper.php';
require_once __DIR__ . '/../../includes/webpush.php';
require_once __DIR__ . '/../../includes/subscription_relations.php';
require_once __DIR__ . '/../../includes/webhook_helper.php';
require_once __DIR__ . '/../../includes/notification_output.php';

require __DIR__ . '/../../libs/PHPMailer/PHPMailer.php';
require __DIR__ . '/../../libs/PHPMailer/SMTP.php';
require __DIR__ . '/../../libs/PHPMailer/Exception.php';

require __DIR__ . '/../../includes/currency_formatter.php';
require __DIR__ . '/../../includes/period_summary_notifications.php';

require 'settimezone.php';

if (php_sapi_name() == 'cli') {
    $date = new DateTime('now');
    echo "\n" . wallos_notification_output_text($date->format('Y-m-d') . " " . $date->format('H:i:s')) . "<br />\n";
} else {
    echo "On Timezone: " . wallos_notification_output_text(date_default_timezone_get()) . "<br /><br />";
}

// Get all user ids
$query = "SELECT id, username FROM user";
$stmt = $db->prepare($query);
$usersToNotify = $stmt->execute();

function getDaysText($days)
{
    if ($days == 0) {
        return "Today";
    } elseif ($days == 1) {
        return "Tomorrow";
    } else {
        return "In " . $days . " days";
    }
}

function formatPrice($price, $currencyCode, $currencySymbol)
{
    $formattedPrice = CurrencyFormatter::format($price, $currencyCode);

    if (strpos($formattedPrice, $currencyCode) !== false) {
        $formattedPrice = str_replace($currencyCode, $currencySymbol . ' ', $formattedPrice);
        $formattedPrice = preg_replace('/\s+/', ' ', $formattedPrice);
    }

    return $formattedPrice;
}

while ($userToNotify = $usersToNotify->fetchArray(SQLITE3_ASSOC)) {
    $userId = $userToNotify['id'];
    if (php_sapi_name() !== 'cli') {
        echo "For user: " . wallos_notification_output_text($userToNotify['username']) . "<br /><br />";
    }

    $days = 1;
    $periodSummaryAtPeriodStart = 0;
    $emailNotificationsEnabled = false;
    $gotifyNotificationsEnabled = false;
    $telegramNotificationsEnabled = false;
    $webhookNotificationsEnabled = false;
    $pushoverNotificationsEnabled = false;
    $pushplusNotificationsEnabled = false;
    $mattermostNotificationsEnabled = false;
    $discordNotificationsEnabled = false;
    $ntfyNotificationsEnabled = false;
    $serverchanNotificationsEnabled = false;

    // Get notification settings (how many days before the subscription ends should the notification be sent)
    $query = "SELECT days, period_summary_at_period_start
              FROM notification_settings WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $days = $row['days'];
        $periodSummaryAtPeriodStart = (int) ($row['period_summary_at_period_start'] ?? 0);
    }

    // Check if email notifications are enabled and get the settings
    $query = "SELECT * FROM email_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $emailNotificationsEnabled = $row['enabled'];
        $email['smtpAddress'] = $row["smtp_address"];
        $email['smtpPort'] = $row["smtp_port"];
        $email['encryption'] = $row["encryption"];
        $email['smtpUsername'] = $row["smtp_username"];
        $email['smtpPassword'] = $row["smtp_password"];
        $email['fromEmail'] = $row["from_email"] ? $row["from_email"] : "wallos@wallosapp.com";
        $email['otherEmails'] = $row["other_emails"];
    }

    // Check if Discord notifications are enabled and get the settings
    $query = "SELECT * FROM discord_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $discordNotificationsEnabled = $row['enabled'];
        $discord['webhook_url'] = $row["webhook_url"];
        $discord['bot_username'] = $row["bot_username"];
        $discord['bot_avatar_url'] = $row["bot_avatar_url"];
    }

    // Check if Gotify notifications are enabled and get the settings
    $query = "SELECT * FROM gotify_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $gotify = [];

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $gotifyNotificationsEnabled = $row['enabled'];
        $gotify['serverUrl'] = $row["url"];
        $gotify['appToken'] = $row["token"];
        $gotify['ignore_ssl'] = $row["ignore_ssl"];
    }

    // Check if Telegram notifications are enabled and get the settings
    $query = "SELECT * FROM telegram_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $telegramNotificationsEnabled = $row['enabled'];
        $telegram['botToken'] = $row["bot_token"];
        $telegram['chatId'] = $row["chat_id"];
    }
    // Check if PushPlus notifications are enabled and get the settings
    $query = "SELECT * FROM pushplus_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $pushplusNotificationsEnabled = $row['enabled'];
        $pushplus['token'] = $row["token"];
    }
    // Check if Mattermost notifications are enabled and get the settings
    $query = "SELECT * FROM mattermost_notifications WHERE user_id = :userID";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userID', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $mattermostNotificationsEnabled = $row['enabled'];
        $mattermost['webhook_url'] = $row['webhook_url'];
        $mattermost['bot_username'] = $row['bot_username'];
        $mattermost['bot_icon_emoji'] = $row['bot_icon_emoji'];
    }

    // Check if Pushover notifications are enabled and get the settings
    $query = "SELECT * FROM pushover_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $pushoverNotificationsEnabled = $row['enabled'];
        $pushover['user_key'] = $row["user_key"];
        $pushover['token'] = $row["token"];
    }

    // Check if Ntfy notifications are enabled and get the settings
    $query = "SELECT * FROM ntfy_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $ntfyNotificationsEnabled = $row['enabled'];
        $ntfy['host'] = $row["host"];
        $ntfy['topic'] = $row["topic"];
        $ntfy['headers'] = $row["headers"];
        $ntfy['ignore_ssl'] = $row["ignore_ssl"];
    }

    // Check if Webhook notifications are enabled and get the settings
    $query = "SELECT * FROM webhook_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $webhookNotificationsEnabled = $row['enabled'];
        $webhook['url'] = $row["url"];
        $webhook['request_method'] = $row["request_method"];
        $webhook['headers'] = $row["headers"];
        $webhook['payload'] = $row["payload"];
        $webhook['ignore_ssl'] = $row["ignore_ssl"];
    }

    // Check if Serverchan notifications are enabled and get the settings
    $query = "SELECT * FROM serverchan_notifications WHERE user_id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $serverchanNotificationsEnabled = $row['enabled'];
        $serverchan['sendkey'] = $row['sendkey'];
    }

    $pushNotificationsEnabled = (int)wallos_webpush_settings($db, $userId)['enabled'] === 1;
    $notificationsEnabled = $pushNotificationsEnabled || $emailNotificationsEnabled || $gotifyNotificationsEnabled || $telegramNotificationsEnabled ||
        $webhookNotificationsEnabled || $pushoverNotificationsEnabled || $discordNotificationsEnabled || $pushplusNotificationsEnabled ||
        $mattermostNotificationsEnabled || $ntfyNotificationsEnabled || $serverchanNotificationsEnabled;

    // If no notifications are enabled, no need to run
    if (!$notificationsEnabled) {
        if (php_sapi_name() !== 'cli') {
            echo "Notifications are disabled. No need to run.<br />";
        }
        continue;
    } else {
        // Get all currencies
        $currencies = array();
        $query = "SELECT * FROM currencies WHERE user_id = :userId";
        $stmt = $db->prepare($query);
        $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
        $result = $stmt->execute();

        while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
            $currencies[$row['id']] = $row;
        }

        // Get all household members
        $query = "SELECT * FROM household WHERE user_id = :userId";
        $stmt = $db->prepare($query);
        $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
        $resultHousehold = $stmt->execute();

        $household = [];
        while ($rowHousehold = $resultHousehold->fetchArray(SQLITE3_ASSOC)) {
            $household[$rowHousehold['id']] = $rowHousehold;
        }

        // Get all categories
        $query = "SELECT * FROM categories WHERE user_id = :userId";
        $stmt = $db->prepare($query);
        $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
        $resultCategories = $stmt->execute();

        $categories = [];
        while ($rowCategory = $resultCategories->fetchArray(SQLITE3_ASSOC)) {
            $categories[$rowCategory['id']] = $rowCategory;
        }

        $currentDate = new DateTime('now');
        $periodSummary = wallos_get_period_summary_snapshot($db, $userId, $currentDate, $i18n);
        $sendPeriodStartSummary = $periodSummaryAtPeriodStart === 1
            && is_array($periodSummary)
            && !empty($periodSummary['is_period_start']);
        $periodSummaryLine = $sendPeriodStartSummary ? (string) ($periodSummary['line'] ?? '') : '';
        $periodSummaryPayerId = array_key_first($household);

        $query = "SELECT * FROM subscriptions WHERE user_id = :user_id AND notify = :notify AND inactive = :inactive AND lifecycle_status = :lifecycle_status ORDER BY payer_user_id ASC";
        $stmt = $db->prepare($query);
        $stmt->bindValue(':user_id', $userId, SQLITE3_INTEGER);
        $stmt->bindValue(':notify', 1, SQLITE3_INTEGER);
        $stmt->bindValue(':inactive', 0, SQLITE3_INTEGER);
        $stmt->bindValue(':lifecycle_status', WALLOS_SUBSCRIPTION_STATUS_ACTIVE, SQLITE3_TEXT);
        $resultSubscriptions = $stmt->execute();

        $notify = [];
        $notifyOtherPayers = [];
        $i = 0;
        while ($rowSubscription = $resultSubscriptions->fetchArray(SQLITE3_ASSOC)) {
            if ($rowSubscription['notify_days_before'] !== -1) {
                $daysToCompare = $rowSubscription['notify_days_before'];
            } else {
                $daysToCompare = $days;
            }
            $nextPaymentDate = new DateTime($rowSubscription['next_payment']);

            $difference = $currentDate->diff($nextPaymentDate)->days;
            if ($nextPaymentDate > $currentDate) {
                $difference += 1;
            }

            if ($difference === $daysToCompare && $nextPaymentDate->format('Y-m-d') >= $currentDate->format('Y-m-d')) {
                echo "Subscription: " . wallos_notification_output_text($rowSubscription['name']) . "<br />";
                echo "Next payment date: " . wallos_notification_output_text($nextPaymentDate->format('Y-m-d')) . "<br />";
                echo "Current date: " . wallos_notification_output_text($currentDate->format('Y-m-d')) . "<br />";
                echo "Difference: " . wallos_notification_output_text($difference) . "<br /><br />";
                if ($pushNotificationsEnabled) {
                    wallos_webpush_deliver($db, $userId, 'renewal', $rowSubscription, $i18n);
                }
                $notify[$rowSubscription['payer_user_id']][$i]['name'] = html_entity_decode($rowSubscription['name'], ENT_QUOTES, 'UTF-8');
                $notify[$rowSubscription['payer_user_id']][$i]['price'] = $rowSubscription['price'] . $currencies[$rowSubscription['currency_id']]['symbol'];
                $notify[$rowSubscription['payer_user_id']][$i]['currency'] = $currencies[$rowSubscription['currency_id']]['name'];
                $notify[$rowSubscription['payer_user_id']][$i]['currency_symbol'] = $currencies[$rowSubscription['currency_id']]['symbol'];
                $notify[$rowSubscription['payer_user_id']][$i]['formatted_price'] = formatPrice($rowSubscription['price'], $currencies[$rowSubscription['currency_id']]['code'], $currencies[$rowSubscription['currency_id']]['symbol']);
                $notify[$rowSubscription['payer_user_id']][$i]['category'] = wallos_subscription_relation_names($db, $rowSubscription, 'category', $categories);
                $notify[$rowSubscription['payer_user_id']][$i]['payer'] = wallos_subscription_relation_names($db, $rowSubscription, 'payer', $household);
                $notify[$rowSubscription['payer_user_id']][$i]['date'] = $rowSubscription['next_payment'];
                $notify[$rowSubscription['payer_user_id']][$i]['days'] = $daysToCompare;
                $notify[$rowSubscription['payer_user_id']][$i]['url'] = $rowSubscription['url'];
                $notify[$rowSubscription['payer_user_id']][$i]['notes'] = $rowSubscription['notes'];
                foreach (wallos_subscription_relation_ids($db, $rowSubscription, 'payer') as $extraPayerId) {
                    if ($extraPayerId !== (int) $rowSubscription['payer_user_id']) {
                        $notifyOtherPayers[$extraPayerId][$i] = $notify[$rowSubscription['payer_user_id']][$i];
                    }
                }
                $i++;
            }
        }

        // Route the account-wide summary through exactly one household entry,
        // avoiding duplicate summaries when several members have renewals.
        if ($sendPeriodStartSummary && $periodSummaryPayerId !== null
            && !array_key_exists($periodSummaryPayerId, $notify)) {
            $notify[$periodSummaryPayerId] = [];
        }

        // Each non-email channel receives one entry. Email reaches each assigned payer.
        $notifyEmail = $notify;
        foreach ($notifyOtherPayers as $payerId => $entries) {
            foreach ($entries as $index => $entry) $notifyEmail[$payerId][$index] = $entry;
        }
        if (!empty($notify)) {

            // Email notifications if enabled
            if ($emailNotificationsEnabled) {
                // Re-validate immediately before connecting. A save-time check
                // alone can be bypassed if DNS changes before cron runs.
                $smtpPort = filter_var($email['smtpPort'] ?? null, FILTER_VALIDATE_INT);
                $smtpTarget = $smtpPort === false
                    ? false
                    : wallos_resolve_smtp_target($email['smtpAddress'] ?? '', $smtpPort, $db, $userId);
                if ($smtpTarget === false) {
                    echo "SSRF attempt detected or invalid SMTP settings. Email notifications not sent.<br />";
                } else {
                    $stmt = $db->prepare('SELECT * FROM user WHERE id = :user_id');
                    $stmt->bindValue(':user_id', $userId, SQLITE3_INTEGER);
                    $result = $stmt->execute();
                    $defaultUser = $result->fetchArray(SQLITE3_ASSOC);
                    $defaultEmail = $defaultUser['email'];
                    $defaultName = $defaultUser['username'];

                    foreach ($notifyEmail as $payerUserId => $perUser) {
                        $smtpAuth = (isset($email["smtpUsername"]) && $email["smtpUsername"] != "") || (isset($email["smtpPassword"]) && $email["smtpPassword"] != "");

                        $mail = new PHPMailer(true);
                        $mail->CharSet = "UTF-8";
                        $mail->isSMTP();

                        wallos_configure_smtp_target($mail, $smtpTarget);
                        $mail->SMTPAuth = $smtpAuth;

                        if ($smtpAuth) {
                            $mail->Username = $email['smtpUsername'];
                            $mail->Password = $email['smtpPassword'];
                        }

                        if ($email['encryption'] != "none") {
                            $mail->SMTPSecure = $email['encryption'];
                        } else {
                            $mail->SMTPSecure = false;
                            $mail->SMTPAutoTLS = false;
                        }

                        $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $user = $result->fetchArray(SQLITE3_ASSOC);

                        if (empty($user['email']) && isset($notifyOtherPayers[$payerUserId]) && !isset($notify[$payerUserId])) {
                            continue; // A secondary payer without an address must not duplicate owner email.
                        }
                        $emailaddress = !empty($user['email']) ? $user['email'] : $defaultEmail;
                        $name = !empty($user['name']) ? $user['name'] : $defaultName;
                        $message = wallos_build_notification_message(
                            '',
                            $perUser,
                            $periodSummaryLine,
                            $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                        );
                        if ($message === '') {
                            continue;
                        }

                        $mail->setFrom($email['fromEmail'], 'Wallos App');
                        $mail->addAddress($emailaddress, $name);

                        if (!empty($email['otherEmails'])) {
                            $list = explode(';', $email['otherEmails']);

                            // Avoid duplicate emails
                            $list = array_unique($list);
                            $list = array_filter($list, function ($value) use ($emailaddress) {
                                return $value !== $emailaddress;
                            });

                            foreach ($list as $value) {
                                $mail->addCC(trim($value));
                            }
                        }

                        $mail->Subject = 'Wallos Notification';
                        $mail->Body = $message;

                        if ($mail->send()) {
                            echo "Email Notifications sent<br />";
                        } else {
                            echo "Error sending notifications: " . wallos_notification_output_text($mail->ErrorInfo) . "<br />";
                        }
                    }
                }
            }

            // Discord notifications if enabled
            if ($discordNotificationsEnabled) {
                $ssrf = is_url_safe_for_ssrf($discord['webhook_url'], $db, $userId);
                if (!$ssrf) {
                    echo "SSRF attempt detected for Discord webhook URL. Notifications not sent.<br />";
                } else {
                    foreach ($notify as $payerUserId => $perUser) {
                        // Get name of user from household table
                        $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $user = $result->fetchArray(SQLITE3_ASSOC);

                        $title = translate('wallos_notification', $i18n);

                        $message = wallos_build_notification_message(
                            $user['name'] ?? '',
                            $perUser,
                            $periodSummaryLine,
                            $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                        );
                        if ($message === '') {
                            continue;
                        }

                        $postfields = [
                            'content' => $message
                        ];

                        if (!empty($discord['bot_username'])) {
                            $postfields['username'] = $discord['bot_username'];
                        }

                        if (!empty($discord['bot_avatar_url'])) {
                            $postfields['avatar_url'] = $discord['bot_avatar_url'];
                        }

                        $ch = curl_init();

                        curl_setopt($ch, CURLOPT_URL, $discord['webhook_url']);
                        curl_setopt($ch, CURLOPT_POST, 1);
                        curl_setopt($ch, CURLOPT_POSTFIELDS, json_encode($postfields));
                        curl_setopt($ch, CURLOPT_HTTPHEADER, [
                            'Content-Type: application/json'
                        ]);
                        curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                        curl_setopt($ch, CURLOPT_CONNECTTIMEOUT, 5);
                        curl_setopt($ch, CURLOPT_TIMEOUT, 15);
                        curl_setopt($ch, CURLOPT_RESOLVE, ["{$ssrf['host']}:{$ssrf['port']}:{$ssrf['ip']}"]);

                        $response = wallos_http_exec($ch);

                        if ($response === false) {
                            echo "Error sending notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                        } else {
                            echo "Discord Notifications sent<br />";
                        }

                        unset($ch);
                    }
                }
            }

            // Gotify notifications if enabled
            if ($gotifyNotificationsEnabled) {
                $ssrf = is_url_safe_for_ssrf($gotify['serverUrl'], $db, $userId);
                if (!$ssrf) {
                    echo "SSRF attempt detected for Gotify server URL. Notifications not sent.<br />";
                } else {
                    foreach ($notify as $payerUserId => $perUser) {
                        // Get name of user from household table
                        $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $user = $result->fetchArray(SQLITE3_ASSOC);

                        $message = wallos_build_notification_message(
                            $user['name'] ?? '',
                            $perUser,
                            $periodSummaryLine,
                            $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                        );
                        if ($message === '') {
                            continue;
                        }

                        $data = array(
                            'message' => $message,
                            'priority' => 5
                        );

                        $data_string = json_encode($data);

                        $ch = curl_init($gotify['serverUrl'] . '/message?token=' . $gotify['appToken']);
                        curl_setopt($ch, CURLOPT_CUSTOMREQUEST, "POST");
                        curl_setopt($ch, CURLOPT_POSTFIELDS, $data_string);
                        curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                        curl_setopt($ch, CURLOPT_CONNECTTIMEOUT, 5);
                        curl_setopt($ch, CURLOPT_TIMEOUT, 15);
                        curl_setopt(
                            $ch,
                            CURLOPT_HTTPHEADER,
                            array(
                                'Content-Type: application/json',
                                'Content-Length: ' . strlen($data_string)
                            )
                        );

                        if ($gotify['ignore_ssl']) {
                            curl_setopt($ch, CURLOPT_SSL_VERIFYPEER, false);
                            curl_setopt($ch, CURLOPT_SSL_VERIFYHOST, false);
                        }
                        curl_setopt($ch, CURLOPT_RESOLVE, ["{$ssrf['host']}:{$ssrf['port']}:{$ssrf['ip']}"]);

                        $result = wallos_http_exec($ch);
                        if ($result === false) {
                            echo "Error sending notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                        } else {
                            echo "Gotify Notifications sent<br />";
                        }
                    }
                }
            }

            // Telegram notifications if enabled
            if ($telegramNotificationsEnabled) {
                foreach ($notify as $payerUserId => $perUser) {
                    // Get name of user from household table
                    $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                    $result = $stmt->execute();
                    $user = $result->fetchArray(SQLITE3_ASSOC);

                    $message = wallos_build_notification_message(
                        $user['name'] ?? '',
                        $perUser,
                        $periodSummaryLine,
                        $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                    );
                    if ($message === '') {
                        continue;
                    }

                    $data = array(
                        'chat_id' => $telegram['chatId'],
                        'text' => mb_convert_encoding($message, 'UTF-8', 'auto')
                    );

                    $data_string = json_encode($data);

                    $ch = curl_init('https://api.telegram.org/bot' . $telegram['botToken'] . '/sendMessage');
                    curl_setopt($ch, CURLOPT_CUSTOMREQUEST, "POST");
                    curl_setopt($ch, CURLOPT_POSTFIELDS, $data_string);
                    curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                    curl_setopt(
                        $ch,
                        CURLOPT_HTTPHEADER,
                        array(
                            'Content-Type: application/json',
                            'Content-Length: ' . strlen($data_string)
                        )
                    );

                    $result = wallos_http_exec($ch);
                    if ($result === false) {
                        echo "Error sending notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                    } else {
                        echo "Telegram Notifications sent<br />";
                    }
                }
            }


            // PushPlus notifications if enabled
            if ($pushplusNotificationsEnabled) {
                foreach ($notify as $payerUserId => $perUser) {
                    // Get name of user from household table
                    $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                    $result = $stmt->execute();
                    $user = $result->fetchArray(SQLITE3_ASSOC);

                    // Build Message Content
                    $messageContent = wallos_build_notification_message(
                        $user['name'] ?? '',
                        $perUser,
                        $periodSummaryLine,
                        $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                    );
                    if ($messageContent === '') {
                        continue;
                    }

                    // Prepare PushPlus Data
                    $data = array(
                        'token' => $pushplus['token'],
                        'title' => '订阅续期提醒 - Wallos',
                        'content' => mb_convert_encoding($messageContent, 'UTF-8', 'auto'),
                        'template' => 'json'
                    );

                    $data_string = json_encode($data);

                    $ch = curl_init('https://www.pushplus.plus/send');
                    curl_setopt($ch, CURLOPT_CUSTOMREQUEST, "POST");
                    curl_setopt($ch, CURLOPT_POSTFIELDS, $data_string);
                    curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                    curl_setopt(
                        $ch,
                        CURLOPT_HTTPHEADER,
                        array(
                            'Content-Type: application/json'
                        ),
                    );

                    $result = wallos_http_exec($ch);
                    $httpCode = curl_getinfo($ch, CURLINFO_HTTP_CODE);

                    if ($result === false) {
                        echo "Error sending PushPlus notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                    } else {
                        $resultData = json_decode($result, true);
                        if (isset($resultData['code']) && $resultData['code'] == 200) {
                            echo "PushPlus Notifications sent successfully<br />";
                        } else {
                            $errorMsg = isset($resultData['msg']) ? $resultData['msg'] : 'Unknown error';
                            echo "PushPlus API error: " . wallos_notification_output_text($errorMsg) . "<br />";
                        }
                    }
                    unset($ch);
                }
            }

            // Mattermost notifications if enabled
            if ($mattermostNotificationsEnabled) {
                $ssrf = is_url_safe_for_ssrf($mattermost['webhook_url'], $db, $userId);
                if (!$ssrf) {
                    echo "SSRF attempt detected for Mattermost webhook URL. Notifications not sent.<br />";
                } else {
                    foreach ($notify as $payerUserId => $perUser) {
                        // Get name of user from household table
                        $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $user = $result->fetchArray(SQLITE3_ASSOC);

                        // Build Message Content
                        $messageContent = wallos_build_notification_message(
                            $user['name'] ?? '',
                            $perUser,
                            $periodSummaryLine,
                            $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                        );
                        if ($messageContent === '') {
                            continue;
                        }

                        // Prepare Mattermost Data
                        $webhook_url = $mattermost['webhook_url'];
                        $data = array(
                            'username' => $mattermost['bot_username'],
                            'icon_emoji' => $mattermost['bot_icon_emoji'],
                            'text' => mb_convert_encoding($messageContent, 'UTF-8', 'auto'),
                        );

                        $data_string = json_encode($data);

                        $ch = curl_init();
                        curl_setopt($ch, CURLOPT_URL, $webhook_url);
                        curl_setopt($ch, CURLOPT_CUSTOMREQUEST, "POST");
                        curl_setopt($ch, CURLOPT_POSTFIELDS, $data_string);
                        curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                        curl_setopt($ch, CURLOPT_CONNECTTIMEOUT, 5);
                        curl_setopt($ch, CURLOPT_TIMEOUT, 15);
                        curl_setopt(
                            $ch,
                            CURLOPT_HTTPHEADER,
                            array(
                                'Content-Type: application/json'
                            ),
                        );
                        curl_setopt($ch, CURLOPT_RESOLVE, ["{$ssrf['host']}:{$ssrf['port']}:{$ssrf['ip']}"]);

                        $result = wallos_http_exec($ch);
                        $httpCode = curl_getinfo($ch, CURLINFO_HTTP_CODE);

                        if ($result === false) {
                            echo "Error sending Mattermost notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                        } else {
                            $resultData = json_decode($result, true);
                            if (isset($resultData['code']) && $resultData['code'] == 200) {
                                echo "Mattermost Notifications sent successfully<br />";
                            } else {
                                $errorMsg = isset($resultData['msg']) ? $resultData['msg'] : 'Unknown error';
                                echo "Mattermost API error: " . wallos_notification_output_text($errorMsg) . "<br />";
                            }
                        }
                        unset($ch);
                    }
                }
            }

            // Pushover notifications if enabled
            if ($pushoverNotificationsEnabled) {
                foreach ($notify as $payerUserId => $perUser) {
                    // Get name of user from household table
                    $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                    $result = $stmt->execute();
                    $user = $result->fetchArray(SQLITE3_ASSOC);

                    $message = wallos_build_notification_message(
                        $user['name'] ?? '',
                        $perUser,
                        $periodSummaryLine,
                        $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                    );
                    if ($message === '') {
                        continue;
                    }

                    $ch = curl_init();
                    curl_setopt($ch, CURLOPT_URL, "https://api.pushover.net/1/messages.json");
                    curl_setopt($ch, CURLOPT_POST, 1);
                    curl_setopt($ch, CURLOPT_POSTFIELDS, http_build_query([
                        'token' => $pushover['token'],
                        'user' => $pushover['user_key'],
                        'message' => $message,
                    ]));
                    curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);

                    $result = wallos_http_exec($ch);

                    if ($result === false) {
                        echo "Error sending notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                    } else {
                        echo "Pushover Notifications sent<br />";
                    }

                    unset($ch);
                }
            }

            // Ntfy notifications if enabled
            if ($ntfyNotificationsEnabled) {
                $ssrf = is_url_safe_for_ssrf($ntfy['host'], $db, $userId);
                if (!$ssrf) {
                    echo "SSRF attempt detected for Ntfy host URL. Notifications not sent.<br />";
                } else {
                    foreach ($notify as $payerUserId => $perUser) {
                        // Get name of user from household table
                        $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $user = $result->fetchArray(SQLITE3_ASSOC);

                        $message = wallos_build_notification_message(
                            $user['name'] ?? '',
                            $perUser,
                            $periodSummaryLine,
                            $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                        );
                        if ($message === '') {
                            continue;
                        }

                        $customheaders = webhook_custom_headers($ntfy['headers']);

                        $ch = curl_init();

                        $ntfyHost = rtrim($ntfy["host"], '/');
                        $ntfyTopic = $ntfy['topic'];

                        curl_setopt($ch, CURLOPT_URL, $ntfyHost . '/' . $ntfyTopic);
                        curl_setopt($ch, CURLOPT_POST, 1);
                        curl_setopt($ch, CURLOPT_POSTFIELDS, $message);
                        curl_setopt($ch, CURLOPT_HTTPHEADER, $customheaders);
                        curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                        curl_setopt($ch, CURLOPT_CONNECTTIMEOUT, 5);
                        curl_setopt($ch, CURLOPT_TIMEOUT, 15);

                        if ($ntfy['ignore_ssl']) {
                            curl_setopt($ch, CURLOPT_SSL_VERIFYPEER, false);
                            curl_setopt($ch, CURLOPT_SSL_VERIFYHOST, false);
                        }
                        curl_setopt($ch, CURLOPT_RESOLVE, ["{$ssrf['host']}:{$ssrf['port']}:{$ssrf['ip']}"]);

                        $response = wallos_http_exec($ch);

                        if ($response === false) {
                            echo "Error sending notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                        } else {
                            echo "Ntfy Notifications sent<br />";
                        }

                        unset($ch);
                    }
                }
            }

            // Webhook notifications if enabled
            if ($webhookNotificationsEnabled) {
                $ssrf = is_url_safe_for_ssrf($webhook['url'], $db, $userId);
                if (!$ssrf) {
                    echo "SSRF attempt detected for webhook URL. Notifications not sent.<br />";;
                } else {
                    foreach ($notify as $payerUserId => $perUser) {
                        // Get name of user from household table
                        $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $user = $result->fetchArray(SQLITE3_ASSOC);
                
                        $payer = $user['name'] ?? '';
                        $includePeriodSummary = $sendPeriodStartSummary
                            && (int) $payerUserId === (int) $periodSummaryPayerId;

                        // Webhook payloads are subscription-oriented. A
                        // summary-only request is opt-in via {{period_summary}},
                        // and the summary placeholder is filled only once.
                        if (!$perUser && $includePeriodSummary
                            && strpos((string) $webhook['payload'], '{{period_summary}}') !== false) {
                            $perUser[] = [
                                'name' => '',
                                'formatted_price' => '',
                                'currency' => '',
                                'category' => '',
                                'date' => '',
                                'days' => 0,
                                'url' => '',
                                'notes' => '',
                            ];
                        }
                        $periodSummaryPending = $includePeriodSummary;

                        foreach ($perUser as $subscription) {
                            // Ensure the payload is reset for each subscription
                            $payload = $webhook['payload'];
                            $payload = str_replace("{{days_until}}", $days, $payload);
                            $payload = str_replace("{{subscription_name}}", $subscription['name'], $payload);
                            $payload = str_replace("{{subscription_price}}", $subscription['formatted_price'], $payload);
                            $payload = str_replace("{{subscription_currency}}", $subscription['currency'], $payload);
                            $payload = str_replace("{{subscription_category}}", $subscription['category'], $payload);
                            $payload = str_replace("{{subscription_payer}}", $payer, $payload); // Use $payer instead of $subscription['payer']
                            $payload = str_replace("{{subscription_date}}", $subscription['date'], $payload);
                            $payload = str_replace("{{subscription_days_until_payment}}", $subscription['days'], $payload);
                            $payload = str_replace("{{subscription_url}}", $subscription['url'], $payload);
                            $payload = str_replace("{{subscription_notes}}", webhookJsonEscape($subscription['notes']), $payload);
                            $payload = str_replace("{{period_summary}}", $periodSummaryPending ? $periodSummaryLine : '', $payload);
                            $periodSummaryPending = false;

                            // Initialize cURL for each subscription
                            $ch = curl_init();
                            curl_setopt($ch, CURLOPT_URL, $webhook['url']);
                            curl_setopt($ch, CURLOPT_CUSTOMREQUEST, $webhook['request_method']);
                            curl_setopt($ch, CURLOPT_POSTFIELDS, $payload);
                
                            // Add headers if they exist
                            curl_setopt($ch, CURLOPT_HTTPHEADER, webhook_headers_with_content_type(
                                webhook_custom_headers($webhook['headers']), $payload));

                            curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
                            curl_setopt($ch, CURLOPT_CONNECTTIMEOUT, 5);
                            curl_setopt($ch, CURLOPT_TIMEOUT, 15);
                            curl_setopt($ch, CURLOPT_RESOLVE, ["{$ssrf['host']}:{$ssrf['port']}:{$ssrf['ip']}"]);

                            // Handle SSL settings
                            if ($webhook['ignore_ssl']) {
                                curl_setopt($ch, CURLOPT_SSL_VERIFYPEER, false);
                                curl_setopt($ch, CURLOPT_SSL_VERIFYHOST, false);
                            }

                            // Execute the cURL request
                            $response = wallos_http_exec($ch);
                            $httpCode = curl_getinfo($ch, CURLINFO_HTTP_CODE);
                
                            if ($response === false || $httpCode >= 400) {
                                echo "Error sending notifications: " . wallos_notification_output_text(curl_error($ch)) . "<br />";
                            } else {
                                echo "Webhook Notification sent for subscription: " . wallos_notification_output_text($subscription['name']) . "<br />";
                            }

                            unset($ch);
                
                            usleep(1000000); // 1s delay between requests
                        }
                    }
                }
            }

            // Serverchan notifications if enabled
            if ($serverchanNotificationsEnabled) {
                foreach ($notify as $payerUserId => $perUser) {
                    // Get name of user from household table
                    $stmt = $db->prepare('SELECT * FROM household WHERE id = :userId AND user_id = :ownerId');
                        $stmt->bindValue(':userId', $payerUserId, SQLITE3_INTEGER);
                        $stmt->bindValue(':ownerId', $userId, SQLITE3_INTEGER);
                    $result = $stmt->execute();
                    $user = $result->fetchArray(SQLITE3_ASSOC);

                    $title = 'Wallos Notification';
                    $message = wallos_build_notification_message(
                        $user['name'] ?? '',
                        $perUser,
                        $periodSummaryLine,
                        $sendPeriodStartSummary && (int) $payerUserId === (int) $periodSummaryPayerId
                    );
                    if ($message === '') {
                        continue;
                    }

                    // Build Serverchan request
                    $postdata = http_build_query(array('text' => $title, 'desp' => $message));

                    $sendkey = $serverchan['sendkey'];
                    if (strpos($sendkey, 'sctp') === 0) {
                        preg_match('/^sctp(\d+)t/', $sendkey, $matches);
                        $num = $matches[1] ?? '';
                        $url = "https://{$num}.push.ft07.com/send/{$sendkey}.send";
                    } else {
                        $url = "https://sctapi.ftqq.com/{$sendkey}.send";
                    }

                    $ch = curl_init();
                    curl_setopt($ch, CURLOPT_URL, $url);
                    curl_setopt($ch, CURLOPT_POST, 1);
                    curl_setopt($ch, CURLOPT_POSTFIELDS, $postdata);
                    curl_setopt($ch, CURLOPT_HTTPHEADER, [
                        'Content-Type: application/x-www-form-urlencoded'
                    ]);
                    curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);

                    $response = wallos_http_exec($ch);
                    $httpCode = curl_getinfo($ch, CURLINFO_HTTP_CODE);

                    if ($response === false || $httpCode >= 400) {
                        $errorMessage = $response === false ? curl_error($ch) : $httpCode;
                        unset($ch);
                        echo "Error sending Serverchan notifications: " . wallos_notification_output_text($errorMessage) . "<br />";
                    } else {
                        unset($ch);
                        echo "Serverchan Notifications sent<br />";
                    }
                }
            }

        } else {
            if (php_sapi_name() !== 'cli') {
                echo "Nothing to notify.<br />";
            }
        }

    }

}

?>
