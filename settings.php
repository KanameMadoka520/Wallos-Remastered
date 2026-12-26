<?php
require_once 'includes/header.php';
require_once 'includes/agent_i18n.php';
$agentSettingsLabels = wallos_agent_labels($lang);
require_once 'includes/inputvalidation.php';
require_once 'includes/payment_icons.php';
require_once 'includes/budget_period_calculations.php';
require_once 'includes/upcoming_payments.php';

$currencies = array();
$query = "SELECT * FROM currencies WHERE user_id = :userId";
$query = $db->prepare($query);
$query->bindValue(':userId', $userId, SQLITE3_INTEGER);
$result = $query->execute();
while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
    $currencyId = $row['id'];
    $currencies[$currencyId] = $row;
}
$userData['currency_symbol'] = $currencies[$main_currency]['symbol'];
$periodBudgetValue = max(0, (float) ($userData['period_budget'] ?? 0));
$upcomingPaymentsLimit = normalize_upcoming_payments_limit($settings['upcoming_payments_limit'] ?? 3);
$periodBudgetType = wallos_budget_period_type($userData['budget_period_type'] ?? 'monthly');
$periodBudgetAnchorDate = wallos_budget_anchor_date($userData['budget_period_anchor_date'] ?? '');
require_once 'includes/page_navigation.php';

$settingsJsVersion = $version . '.' . @filemtime(__DIR__ . '/scripts/settings.js');
$themeJsVersion = $version . '.' . @filemtime(__DIR__ . '/scripts/theme.js');
$notificationsJsVersion = $version . '.' . @filemtime(__DIR__ . '/scripts/notifications.js');
$sortableJsVersion = $version . '.' . @filemtime(__DIR__ . '/scripts/libs/sortable.min.js');

$pageSections = [
    ['id' => 'settings-budget', 'label' => translate('budget', $i18n)],
    ['id' => 'settings-household', 'label' => translate('household', $i18n)],
    ['id' => 'settings-notifications', 'label' => translate('notifications', $i18n)],
    ['id' => 'settings-categories', 'label' => translate('categories', $i18n)],
    ['id' => 'settings-currencies', 'label' => translate('currencies', $i18n)],
    ['id' => 'settings-fixer', 'label' => translate('fixer_api_key', $i18n)],
    ['id' => 'settings-ai', 'label' => translate('ai_recommendations', $i18n)],
    ['id' => 'settings-payments', 'label' => translate('payment_methods', $i18n)],
    ['id' => 'settings-theme', 'label' => translate('theme_settings', $i18n)],
    ['id' => 'settings-display', 'label' => translate('display_settings', $i18n)],
    ['id' => 'settings-experimental', 'label' => translate('experimental_settings', $i18n)],
];

?>

<link rel="stylesheet" href="styles/ai-category-translation.css?v=<?= filemtime(__DIR__ . '/styles/ai-category-translation.css') ?>">
<link rel="stylesheet" href="styles/webpush-settings.css?v=<?= filemtime(__DIR__ . '/styles/webpush-settings.css') ?>">
<link rel="stylesheet" href="styles/logo-catalog-search.css?v=<?= filemtime(__DIR__ . '/styles/logo-catalog-search.css') ?>">
<script defer src="scripts/libs/sortable.min.js?v=<?= $sortableJsVersion ?>"></script>
<style>
    .logo-preview:after {
        content: '<?= translate('upload_logo', $i18n) ?>';
    }
</style>
<section class="contain settings has-page-nav">
    <div class="page-layout">
        <?php render_page_navigation(translate('settings', $i18n), $pageSections); ?>
        <div class="page-content">
    <section class="account-section">
        <h2><a href="agent.php"><?= htmlspecialchars($agentSettingsLabels['title'], ENT_QUOTES, 'UTF-8') ?></a></h2>
        <p><?= htmlspecialchars($agentSettingsLabels['intro'], ENT_QUOTES, 'UTF-8') ?></p>
    </section>

    <section class="account-section" id="settings-budget" data-page-section>
        <header>
            <h2><?= translate('budget', $i18n) ?></h2>
        </header>
        <div class="account-budget">
            <div class="account-budget-grid">
                <div class="account-budget-field">
                    <label for="budget"><?= translate('monthly_budget', $i18n) ?></label>
                    <div class="form-group-inline">
                        <label for="budget"><?= $userData['currency_symbol'] ?></label>
                        <input type="number" id="budget" name="budget" autocomplete="off"
                            value="<?= $userData['budget'] ?>" placeholder="<?= translate('monthly_budget', $i18n) ?>"
                            min="0" step="0.01">
                    </div>
                </div>
                <div class="account-budget-field">
                    <label for="yearly_budget"><?= translate('yearly_budget', $i18n) ?></label>
                    <div class="form-group-inline">
                        <label for="yearly_budget"><?= $userData['currency_symbol'] ?></label>
                        <input type="number" id="yearly_budget" name="yearly_budget" autocomplete="off"
                            value="<?= $userData['yearly_budget'] ?? 0 ?>"
                            placeholder="<?= translate('yearly_budget', $i18n) ?>" min="0" step="0.01">
                    </div>
                </div>
                <div class="account-budget-field">
                    <label for="period_budget"><?= translate('period_budget', $i18n) ?></label>
                    <div class="form-group-inline">
                        <label for="period_budget"><?= $userData['currency_symbol'] ?></label>
                        <input type="number" id="period_budget" name="period_budget" autocomplete="off"
                            value="<?= $periodBudgetValue ?>" placeholder="<?= translate('period_budget', $i18n) ?>"
                            min="0" step="0.01">
                    </div>
                </div>
            </div>
            <div class="account-budget-grid period-budget-options">
                <div class="account-budget-field">
                    <label for="budget_period_type"><?= translate('budget_period', $i18n) ?></label>
                    <select id="budget_period_type" name="budget_period_type">
                        <option value="weekly" <?= $periodBudgetType === 'weekly' ? 'selected' : '' ?>><?= translate('budget_period_weekly', $i18n) ?></option>
                        <option value="fortnightly" <?= $periodBudgetType === 'fortnightly' ? 'selected' : '' ?>><?= translate('fortnightly', $i18n) ?></option>
                        <option value="monthly" <?= $periodBudgetType === 'monthly' ? 'selected' : '' ?>><?= translate('monthly', $i18n) ?></option>
                    </select>
                </div>
                <div class="account-budget-field">
                    <label for="budget_period_anchor_date"><?= translate('budget_anchor_date', $i18n) ?></label>
                    <input type="date" id="budget_period_anchor_date" name="budget_period_anchor_date"
                        value="<?= htmlspecialchars($periodBudgetAnchorDate, ENT_QUOTES, 'UTF-8') ?>">
                </div>
            </div>
            <div class="buttons">
                <input type="submit" value="<?= translate('save', $i18n) ?>" id="saveBudget" onClick="saveBudget()" />
            </div>
            <div class="settings-notes">
                <p>
                    <i class="fa-solid fa-circle-info"></i> <?= translate('budget_info', $i18n) ?>
                </p>
                <p>
                    <i class="fa-solid fa-circle-info"></i> <?= translate('yearly_budget_info', $i18n) ?>
                </p>
                <p>
                    <i class="fa-solid fa-circle-info"></i> <?= translate('period_budget_info', $i18n) ?>
                </p>
            </div>
        </div>
    </section>

    <?php
    $sql = "SELECT * FROM household WHERE user_id = :userId";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($result) {
        $household = array();
        while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
            $household[] = $row;
        }
    }
    ?>

    <section class="account-section" id="settings-household" data-page-section>
        <header>
            <h2><?= translate('household', $i18n) ?></h2>
        </header>
        <div class="account-members">
            <div id="householdMembers">
                <?php
                foreach ($household as $index => $member) {
                    ?>
                    <div class="form-group-inline" data-memberid="<?= $member['id'] ?>">
                        <input type="text" name="member" autocomplete="off" value="<?= htmlspecialchars(wallos_decode_stored_text($member['name']), ENT_QUOTES, 'UTF-8') ?>"
                            placeholder="<?= translate('member', $i18n) ?>">
                        <?php
                        if ($index !== 0) {
                            ?>
                            <input type="text" name="email" autocomplete="off" value="<?= htmlspecialchars(wallos_decode_stored_text($member['email'] ?? ""), ENT_QUOTES, 'UTF-8') ?>"
                                placeholder="<?= translate("email", $i18n) ?>">
                            <?php
                        }
                        ?>
                        <button class="image-button medium" onClick="editMember(<?= $member['id'] ?>)" name="save"
                            title="<?= translate('save_member', $i18n) ?>">
                            <?php wallos_icon('save'); ?>
                        </button>
                        <?php
                        if ($index !== 0) {
                            ?>
                            <button class="image-button medium" onClick="removeMember(<?= $member['id'] ?>)"
                                title="<?= translate('delete_member', $i18n) ?>">
                                <?php wallos_icon('delete'); ?>
                            </button>
                            <?php
                        } else {
                            ?>
                            <button class="image-button medium disabled" title="<?= translate('cant_delete_member', $i18n) ?>">
                                <?php wallos_icon('delete'); ?>
                            </button>
                            <?php
                        }
                        ?>
                    </div>
                    <?php
                }
                ?>
            </div>
            <div class="buttons">
                <input type="submit" value="<?= translate('add', $i18n) ?>" id="addMember" onClick="addMemberButton()"
                    class="thin mobile-grow" />
            </div>
            <div class="settings-notes">
                <p>
                    <i class="fa-solid fa-circle-info"></i> <?= translate('household_info', $i18n) ?>
                </p>
                <p>
            </div>
        </div>
    </section>

    <?php
    // Notification settings
    $sql = "SELECT * FROM notification_settings WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notifications = $row;
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notifications['days'] = 1;
        $notifications['period_summary_at_period_start'] = 0;
    } elseif (!isset($notifications['period_summary_at_period_start'])) {
        $notifications['period_summary_at_period_start'] = 0;
    }

    // Email notifications
    $sql = "SELECT * FROM email_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsEmail['enabled'] = $row['enabled'];
        $notificationsEmail['smtp_address'] = $row['smtp_address'];
        $notificationsEmail['smtp_port'] = $row['smtp_port'];
        $notificationsEmail['encryption'] = $row['encryption'];
        $notificationsEmail['smtp_username'] = $row['smtp_username'];
        $notificationsEmail['smtp_password'] = $row['smtp_password'];
        $notificationsEmail['from_email'] = $row['from_email'];
        $notificationsEmail['other_emails'] = $row['other_emails'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsEmail['enabled'] = 0;
        $notificationsEmail['smtp_address'] = "";
        $notificationsEmail['smtp_port'] = 587;
        $notificationsEmail['encryption'] = "tls";
        $notificationsEmail['smtp_username'] = "";
        $notificationsEmail['smtp_password'] = "";
        $notificationsEmail['from_email'] = "";
        $notificationsEmail['other_emails'] = "";
    }

    // Discord notifications
    $sql = "SELECT * FROM discord_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsDiscord['enabled'] = $row['enabled'];
        $notificationsDiscord['webhook_url'] = $row['webhook_url'];
        $notificationsDiscord['bot_username'] = $row['bot_username'];
        $notificationsDiscord['bot_avatar'] = $row['bot_avatar_url'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsDiscord['enabled'] = 0;
        $notificationsDiscord['webhook_url'] = "";
        $notificationsDiscord['bot_username'] = "";
        $notificationsDiscord['bot_avatar'] = "";
    }

    // Pushover notifications
    $sql = "SELECT * FROM pushover_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsPushover['enabled'] = $row['enabled'];
        $notificationsPushover['token'] = $row['token'];
        $notificationsPushover['user_key'] = $row['user_key'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsPushover['enabled'] = 0;
        $notificationsPushover['token'] = "";
        $notificationsPushover['user_key'] = "";
    }

    // Telegram notifications
    $sql = "SELECT * FROM telegram_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsTelegram['enabled'] = $row['enabled'];
        $notificationsTelegram['bot_token'] = $row['bot_token'];
        $notificationsTelegram['chat_id'] = $row['chat_id'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsTelegram['enabled'] = 0;
        $notificationsTelegram['bot_token'] = "";
        $notificationsTelegram['chat_id'] = "";
    }


    // PushPlus notifications
    $sql = "SELECT * FROM pushplus_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsPushPlus['enabled'] = $row['enabled'];
        $notificationsPushPlus['token'] = $row['token'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsPushPlus['enabled'] = 0;
        $notificationsPushPlus['token'] = "";
    }

    // Mattermost notifications
    $sql = "SELECT * FROM mattermost_notifications WHERE user_id = :userID LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userID', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsMattermost['enabled'] = $row['enabled'];
        $notificationsMattermost['webhook_url'] = $row['webhook_url'];
        $notificationsMattermost['bot_username'] = $row['bot_username'];
        $notificationsMattermost['bot_icon_emoji'] = $row['bot_icon_emoji'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsMattermost['enabled'] = 0;
        $notificationsMattermost['webhook_url'] = "";
        $notificationsMattermost['bot_username'] = "";
        $notificationsMattermost['bot_icon_emoji'] = "";
    }

    // Serverchan notifications
    $sql = "SELECT * FROM serverchan_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsServerchan['enabled'] = $row['enabled'];
        $notificationsServerchan['sendkey'] = $row['sendkey'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsServerchan['enabled'] = 0;
        $notificationsServerchan['sendkey'] = "";
    }

    // Ntfy notifications
    $sql = "SELECT * FROM ntfy_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsNtfy['enabled'] = $row['enabled'];
        $notificationsNtfy['host'] = $row['host'];
        $notificationsNtfy['topic'] = $row['topic'];
        $notificationsNtfy['headers'] = $row['headers'];
        $notificationsNtfy['ignore_ssl'] = $row['ignore_ssl'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsNtfy['enabled'] = 0;
        $notificationsNtfy['host'] = "";
        $notificationsNtfy['topic'] = "";
        $notificationsNtfy['headers'] = "";
        $notificationsNtfy['ignore_ssl'] = 0;
    }

    // Webhook notifications
    $sql = "SELECT * FROM webhook_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();
    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsWebhook['enabled'] = $row['enabled'];
        $notificationsWebhook['url'] = $row['url'];
        $notificationsWebhook['request_method'] = $row['request_method'];
        $notificationsWebhook['headers'] = $row['headers'];
        $notificationsWebhook['payload'] = $row['payload'];
        $notificationsWebhook['cancelation_payload'] = $row['cancelation_payload'];
        $notificationsWebhook['ignore_ssl'] = $row['ignore_ssl'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsWebhook['enabled'] = 0;
        $notificationsWebhook['url'] = "";
        $notificationsWebhook['request_method'] = "POST";
        $notificationsWebhook['headers'] = "";
        $notificationsWebhook['payload'] = '
{
    "name": "{{subscription_name}}",
    "price": "{{subscription_price}}",
    "currency": "{{subscription_currency}}",
    "category": "{{subscription_category}}",
    "date": "{{subscription_date}}",
    "payer": "{{subscription_payer}}",
    "days": "{{subscription_days_until_payment}}",
    "notes": "{{subscription_notes}}",
    "url": "{{subscription_url}}"
}';
        $notificationsWebhook['cancelation_payload'] = "";
        $notificationsWebhook['ignore_ssl'] = 0;
    }

    // Gotify notifications
    $sql = "SELECT * FROM gotify_notifications WHERE user_id = :userId LIMIT 1";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    $rowCount = 0;
    while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
        $notificationsGotify['enabled'] = $row['enabled'];
        $notificationsGotify['url'] = $row['url'];
        $notificationsGotify['token'] = $row['token'];
        $notificationsGotify['ignore_ssl'] = $row['ignore_ssl'];
        $rowCount++;
    }

    if ($rowCount == 0) {
        $notificationsGotify['enabled'] = 0;
        $notificationsGotify['url'] = "";
        $notificationsGotify['token'] = "";
        $notificationsGotify['ignore_ssl'] = 0;
    }

    ?>

    <section class="account-section" id="settings-notifications" data-page-section>
        <header>
            <h2><?= translate('notifications', $i18n) ?></h2>
        </header>
        <div class="account-notifications">
            <section>
                <label for="days"><?= translate('notify_me', $i18n) ?>:</label>
                <div class="form-group-inline">
                    <select name="days" id="days">
                        <option value="0" <?= $notifications['days'] == 0 ? "selected" : "" ?>>
                            <?= translate('on_due_date', $i18n) ?>
                        </option>
                        <option value="1" <?= $notifications['days'] == 1 ? "selected" : "" ?>>
                            1 <?= translate('day_before', $i18n) ?>
                        </option>
                        <?php
                        for ($i = 2; $i <= 7; $i++) {
                            $selected = $i == $notifications['days'] ? "selected" : "";
                            ?>
                            <option value="<?= $i ?>" <?= $selected ?>>
                                <?= $i ?>     <?= translate('days_before', $i18n) ?>
                            </option>
                            <?php
                        }
                        ?>
                    </select>
                    <input type="submit" class="thin" value="<?= translate('save', $i18n) ?>" id="saveNotifications"
                        onClick="saveNotifications()" />
                </div>
                <div class="form-group-inline">
                    <input type="checkbox" id="period_summary_at_period_start" name="period_summary_at_period_start"
                        <?= !empty($notifications['period_summary_at_period_start']) ? 'checked' : '' ?>>
                    <label for="period_summary_at_period_start">
                        <?= translate('send_period_summary_at_period_start', $i18n) ?>
                    </label>
                </div>
            </section>
            <?php require __DIR__ . '/includes/webpush_settings.php'; ?>
            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('email')">
                    <h3>
                        <i class="fa-solid fa-envelope"></i>
                        <?= translate('email', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="email">
                    <div class="form-group-inline">
                        <input type="checkbox" id="emailenabled" name="emailenabled" <?= $notificationsEmail['enabled'] ? "checked" : "" ?>>
                        <label for="emailenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="smtpaddress" id="smtpaddress" autocomplete="off"
                            placeholder="<?= translate('smtp_address', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsEmail['smtp_address'], ENT_QUOTES, 'UTF-8') ?>" />
                        <input type="text" name="smtpport" id="smtpport" autocomplete="off"
                            placeholder="<?= translate('port', $i18n) ?>" class="one-third"
                            value="<?= htmlspecialchars($notificationsEmail['smtp_port'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <div>
                            <input type="radio" name="encryption" id="encryptionnone" value="none"
                                <?= $notificationsEmail['encryption'] == "none" ? "checked" : "" ?> />
                            <label for="encryptionnone"><?= translate('none', $i18n) ?></label>
                        </div>
                        <div>
                            <input type="radio" name="encryption" id="encryptiontls" value="tls"
                                <?= $notificationsEmail['encryption'] == "tls" ? "checked" : "" ?> />
                            <label for="encryptiontls"><?= translate('tls', $i18n) ?></label>
                        </div>
                        <div>
                            <input type="radio" name="encryption" id="encryptionssl" value="ssl"
                                <?= $notificationsEmail['encryption'] == "ssl" ? "checked" : "" ?> />
                            <label for="encryptionssl"><?= translate('ssl', $i18n) ?></label>
                        </div>


                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="smtpusername" id="smtpusername" autocomplete="off"
                            placeholder="<?= translate('smtp_username', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsEmail['smtp_username'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="password" name="smtppassword" id="smtppassword" autocomplete="off"
                            placeholder="<?= translate('smtp_password', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsEmail['smtp_password'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="fromemail" id="fromemail" autocomplete="off"
                            placeholder="<?= translate('from_email', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsEmail['from_email'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <label for="otheremails"><?= translate('send_to_other_emails', $i18n) ?></label>
                    <div class="form-group-inline">
                        <input type="text" name="otheremails" id="otheremails" autocomplete="off"
                            placeholder="<?= translate('other_emails_placeholder', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsEmail['other_emails'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsEmail"
                            onClick="testNotificationEmailButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsEmail" onClick="saveNotificationsEmailButton()" />
                    </div>
                    <div class="settings-notes">
                        <p>
                            <i class="fa-solid fa-circle-info"></i> <?= translate('smtp_info', $i18n) ?>
                        </p>
                        <p>
                    </div>
                </div>
            </section>
            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('discord');">
                    <h3>
                        <i class="fa-brands fa-discord"></i>
                        <?= translate('discord', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="discord">
                    <div class="form-group-inline">
                        <input type="checkbox" id="discordenabled" name="discordenabled"
                            <?= $notificationsDiscord['enabled'] ? "checked" : "" ?>>
                        <label for="discordenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="discordurl" id="discordurl" autocomplete="off"
                            placeholder="<?= translate('webhook_url', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsDiscord['webhook_url'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="discordbotusername" id="discordbotusername" autocomplete="off"
                            placeholder="<?= translate('discord_bot_username', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsDiscord['bot_username'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="discordbotavatar" id="discordbotavatar" autocomplete="off"
                            placeholder="<?= translate('discord_bot_avatar_url', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsDiscord['bot_avatar'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsDiscord"
                            onClick="testNotificationsDiscordButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsDiscord" onClick="saveNotificationsDiscordButton()" />
                    </div>
                </div>
            </section>
            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('gotify');">
                    <h3>
                        <i class="fa-solid fa-envelopes-bulk"></i>
                        <?= translate('gotify', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="gotify">
                    <div class="form-group-inline">
                        <input type="checkbox" id="gotifyenabled" name="gotifyenabled"
                            <?= $notificationsGotify['enabled'] ? "checked" : "" ?>>
                        <label for="gotifyenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="gotifyurl" id="gotifyurl" autocomplete="off"
                            placeholder="<?= translate('url', $i18n) ?>" value="<?= htmlspecialchars($notificationsGotify['url'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="gotifytoken" id="gotifytoken" autocomplete="off"
                            placeholder="<?= translate('token', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsGotify['token'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="checkbox" id="gotifyignoressl" name="gotifyignoressl"
                            <?= $notificationsGotify['ignore_ssl'] ? "checked" : "" ?>>
                        <label for="gotifyignoressl"><?= translate('ignore_ssl_errors', $i18n) ?></label>
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsGotify"
                            onClick="testNotificationsGotifyButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsGotify" onClick="saveNotificationsGotifyButton()" />
                    </div>
                </div>
            </section>
            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('pushover');">
                    <h3>
                        <i class="fa-brands fa-pinterest-p"></i>
                        <?= translate('pushover', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="pushover">
                    <div class="form-group-inline">
                        <input type="checkbox" id="pushoverenabled" name="pushoverenabled"
                            <?= $notificationsPushover['enabled'] ? "checked" : "" ?>>
                        <label for="pushoverenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="pushoveruserkey" id="pushoveruserkey" autocomplete="off"
                            placeholder="<?= translate('pushover_user_key', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsPushover['user_key'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="pushovertoken" id="pushovertoken" autocomplete="off"
                            placeholder="<?= translate('token', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsPushover['token'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>

                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsPushover"
                            onClick="testNotificationsPushoverButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsPushover" onClick="saveNotificationsPushoverButton()" />
                    </div>
                </div>
            </section>
            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('telegram');">
                    <h3>
                        <i class="fa-solid fa-paper-plane"></i>
                        <?= translate('telegram', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="telegram">
                    <div class="form-group-inline">
                        <input type="checkbox" id="telegramenabled" name="telegramenabled"
                            <?= $notificationsTelegram['enabled'] ? "checked" : "" ?>>
                        <label for="telegramenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="telegrambottoken" id="telegrambottoken" autocomplete="off"
                            placeholder="<?= translate('telegram_bot_token', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsTelegram['bot_token'] ? $notificationsTelegram['bot_token'] : "", ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="telegramchatid" id="telegramchatid" autocomplete="off"
                            placeholder="<?= translate('telegram_chat_id', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsTelegram['chat_id'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsTelegram"
                            onClick="testNotificationsTelegramButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsTelegram" onClick="saveNotificationsTelegramButton()" />
                    </div>
                </div>
            </section>

            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('pushplus');">
                    <h3>
                        <i class="fa-solid fa-bell"></i>
                        <?= translate('pushplus', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="pushplus">
                    <div class="form-group-inline">
                        <input type="checkbox" id="pushplusenabled" name="pushplusenabled"
                            <?= $notificationsPushPlus['enabled'] ? "checked" : "" ?>>
                        <label for="pushplusenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="pushplustoken" id="pushplustoken" autocomplete="off"
                            placeholder="<?= translate('pushplus_token', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsPushPlus['token'] ? $notificationsPushPlus['token'] : '', ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsPushPlus"
                            onClick="testNotificationsPushPlusButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsPushPlus" onClick="saveNotificationsPushPlusButton()" />
                    </div>
                </div>
            </section>

            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('mattermost');">
                    <h3>
                        <i class="fa-solid fa-gauge-simple-high"></i>
                        <?= translate('mattermost', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="mattermost">
                    <div class="form-group-inline">
                        <input type="checkbox" id="mattermostenabled" name="mattermostenabled"
                            <?= $notificationsMattermost['enabled'] ? "checked" : "" ?>>
                        <label for="mattermostenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="mattermostwebhookurl" id="mattermostwebhookurl"
                            placeholder="<?= translate('mattermost_webhook_url', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsMattermost['webhook_url'] ? $notificationsMattermost['webhook_url'] : '', ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="mattermostbotusername" id="mattermostbotusername"
                            placeholder="<?= translate('mattermost_bot_username', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsMattermost['bot_username'] ? $notificationsMattermost['bot_username'] : '', ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="mattermostboticonemoji" id="mattermostboticonemoji"
                            placeholder="<?= translate('mattermost_bot_icon_emoji', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsMattermost['bot_icon_emoji'] ? $notificationsMattermost['bot_icon_emoji'] : '', ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsMattermost"
                            onClick="testNotificationsMattermostButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsMattermost" onClick="saveNotificationsMattermostButton()" />
                    </div>
                </div>
            </section>

            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('ntfy');">
                    <h3>
                        <i class="fa-solid fa-terminal"></i> Ntfy
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="ntfy">
                    <div class="form-group-inline">
                        <input type="checkbox" id="ntfyenabled" name="ntfyenabled" <?= $notificationsNtfy['enabled'] ? "checked" : "" ?>>
                        <label for="ntfyenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="ntfyhost" id="ntfyhost" autocomplete="off"
                            placeholder="<?= translate('host', $i18n) ?>" value="<?= htmlspecialchars($notificationsNtfy['host'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="ntfytopic" id="ntfytopic" autocomplete="off"
                            placeholder="<?= translate('topic', $i18n) ?>" value="<?= htmlspecialchars($notificationsNtfy['topic'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <textarea class="thin" name="ntfyheaders" id="ntfyheaders"
                            placeholder="<?= translate('custom_headers', $i18n) ?>"><?= htmlspecialchars($notificationsNtfy['headers'], ENT_QUOTES, 'UTF-8') ?></textarea>
                    </div>
                    <div class="form-grpup-inline">
                        <input type="checkbox" id="ntfyignoressl" name="ntfyignoressl"
                            <?= $notificationsNtfy['ignore_ssl'] ? "checked" : "" ?>>
                        <label for="ntfyignoressl"><?= translate('ignore_ssl_errors', $i18n) ?></label>
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsNtfy"
                            onClick="testNotificationsNtfyButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsNtfy" onClick="saveNotificationsNtfyButton()" />
                    </div>
            </section>

            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('serverchan');">
                    <h3>
                        <i class="fa-solid fa-code"></i>
                        <?= translate('serverchan', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="serverchan">
                    <div class="form-group-inline">
                        <input type="checkbox" id="serverchanenabled" name="serverchanenabled"
                            <?= $notificationsServerchan['enabled'] ? "checked" : "" ?>>
                        <label for="serverchanenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="serverchansendkey" id="serverchansendkey" autocomplete="off"
                            placeholder="<?= translate('serverchan_sendkey', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsServerchan['sendkey'] ? $notificationsServerchan['sendkey'] : '', ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsServerchan"
                            onClick="testNotificationsServerchanButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsServerchan" onClick="saveNotificationsServerchanButton()" />
                    </div>
                </div>
            </section>

            <section class="account-notifications-section">
                <header class="account-notification-section-header" onclick="openNotificationsSettings('webhook');">
                    <h3>
                        <i class="fa-solid fa-bolt"></i>
                        <?= translate('webhook', $i18n) ?>
                    </h3>
                </header>
                <div class="account-notification-section-settings" data-type="webhook">
                    <div class="form-group-inline">
                        <input type="checkbox" id="webhookenabled" name="webhookenabled"
                            <?= $notificationsWebhook['enabled'] ? "checked" : "" ?>>
                        <label for="webhookenabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
                    </div>
                    <div>
                        <label for="webhookrequestmethod"
                            class="capitalize"><?= translate('request_method', $i18n) ?>:</label>
                        <div class="form-group-inline">
                            <select name="webhookrequestmethod" id="webhookrequestmethod">
                                <option value="GET" <?= $notificationsWebhook['request_method'] == 'GET' ? 'selected' : '' ?>>GET</option>
                                <option value="POST" <?= $notificationsWebhook['request_method'] == 'POST' ? 'selected' : '' ?>>POST</option>
                                <option value="PUT" <?= $notificationsWebhook['request_method'] == 'PUT' ? 'selected' : '' ?>>PUT</option>
                            </select>
                        </div>
                    </div>
                    <div class="form-group-inline">
                        <input type="text" name="webhookurl" id="webhookurl" autocomplete="off"
                            placeholder="<?= translate('webhook_url', $i18n) ?>"
                            value="<?= htmlspecialchars($notificationsWebhook['url'], ENT_QUOTES, 'UTF-8') ?>" />
                    </div>
                    <div class="form-group-inline">
                        <textarea class="thin" name="webhookcustomheaders" id="webhookcustomheaders"
                            placeholder="<?= translate('custom_headers', $i18n) ?>"><?= htmlspecialchars($notificationsWebhook['headers'], ENT_QUOTES, 'UTF-8') ?></textarea>
                    </div>
                    <div class="form-group-inline">
                        <textarea name="webhookpayload" id="webhookpayload"
                            placeholder="<?= translate('payment_notifications_payload', $i18n) ?>"><?= htmlspecialchars($notificationsWebhook['payload'], ENT_QUOTES, 'UTF-8') ?></textarea>
                    </div>
                    <div class="form-group-inline">
                        <textarea name="webhookcancelationpayload" id="webhookcancelationpayload"
                            placeholder="<?= translate('cancelation_notification_payload', $i18n) ?>"><?= htmlspecialchars($notificationsWebhook['cancelation_payload'], ENT_QUOTES, 'UTF-8') ?></textarea>
                    </div>
                    <div class="form-group-inline">
                        <input type="checkbox" id="webhookignoressl" name="webhookignoressl"
                            <?= $notificationsWebhook['ignore_ssl'] ? "checked" : "" ?>>
                        <label for="webhookignoressl"><?= translate('ignore_ssl_errors', $i18n) ?></label>
                    </div>
                    <div class="buttons">
                        <input type="button" class="secondary-button thin mobile-grow"
                            value="<?= translate('test', $i18n) ?>" id="testNotificationsWebhook"
                            onClick="testNotificationsWebhookButton()" />
                        <input type="submit" class="thin mobile-grow" value="<?= translate('save', $i18n) ?>"
                            id="saveNotificationsWebhook" onClick="saveNotificationsWebhookButton()" />
                    </div>
                    <div class="settings-notes">
                        <p>
                            <i class="fa-solid fa-circle-info"></i> <?= translate('variables_available', $i18n) ?>:
                            {{days_until}}, {{subscription_name}}, {{subscription_price}}, {{subscription_currency}},
                            {{subscription_category}}, {{subscription_date}}, {{subscription_payer}},
                            {{subscription_days_until_payment}}, {{subscription_notes}}, {{subscription_url}}
                        </p>
                        <p>
                    </div>
                </div>
            </section>
        </div>
    </section>

    <?php
    $sql = "SELECT * FROM categories WHERE user_id = :userId ORDER BY `order` ASC";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($result) {
        $categories = array();
        while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
            $categories[] = $row;
        }
    }
    ?>

    <section class="account-section" id="settings-categories" data-page-section>
        <header>
            <h2><?= translate('categories', $i18n) ?></h2>
        </header>
        <div class="account-categories">
            <?php if ($screenshotPrivacyEnabled): ?><p><?= translate('screenshot_privacy_mode_blocked', $i18n) ?></p><?php endif; ?>
            <div id="categories" class="sortable-list">
                <?php
                foreach ($screenshotPrivacyEnabled ? [] : $categories as $category) {
                    if ($category['id'] != 1) {
                        $canDelete = true;

                        $query = "SELECT COUNT(*) as count FROM subscriptions WHERE category_id = :categoryId AND user_id = :userId";
                        $stmt = $db->prepare($query);
                        $stmt->bindParam(':categoryId', $category['id'], SQLITE3_INTEGER);
                        $stmt->bindParam(':userId', $userId, SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $row = $result->fetchArray(SQLITE3_ASSOC);
                        $isUsed = $row['count'];

                        if ($isUsed > 0) {
                            $canDelete = false;
                        }
                        ?>
                        <div class="form-group-inline" data-categoryid="<?= $category['id'] ?>">
                            <div class=" drag-icon"><i class="fa-solid fa-grip-vertical"></i></div>
                            <input type="text" name="category" autocomplete="off" value="<?= htmlspecialchars(wallos_decode_stored_text($category['name']), ENT_QUOTES, 'UTF-8') ?>"
                                placeholder="<?= translate('category', $i18n) ?>">
                            <button class="image-button medium" onClick="editCategory(<?= $category['id'] ?>)" name="save"
                                title="<?= translate('save_category', $i18n) ?>">
                                <?php wallos_icon('save'); ?>
                            </button>
                            <?php
                            if ($canDelete) {
                                ?>
                                <button class="image-button medium" onClick="removeCategory(<?= $category['id'] ?>)"
                                    title="<?= translate('delete_category', $i18n) ?>">
                                    <?php wallos_icon('delete'); ?>
                                </button>
                                <?php
                            } else {
                                ?>
                                <button class="image-button medium disabled"
                                    title="<?= translate('cant_delete_category_in_use', $i18n) ?>">
                                    <?php wallos_icon('delete'); ?>
                                </button>
                                <?php
                            }
                            ?>
                        </div>
                        <?php
                    }
                }
                ?>
            </div>
            <div class="buttons">
                <input type="submit" value="<?= translate('add', $i18n) ?>" id="addCategory"
                    onClick="addCategoryButton()" class="thin mobile-grow" <?= $screenshotPrivacyEnabled ? 'disabled' : '' ?> />
            </div>
            <div class="ai-category-translation" id="ai-category-translation" data-privacy="<?= $screenshotPrivacyEnabled ? '1' : '0' ?>">
                <h3><?= translate('ai_categories_title', $i18n) ?></h3>
                <p><?= translate('ai_categories_info', $i18n) ?></p>
                <p><a href="#settings-ai"><?= translate('ai_categories_settings', $i18n) ?></a></p>
                <div class="buttons">
                    <button type="button" class="button thin mobile-grow" id="ai-category-translate" <?= $screenshotPrivacyEnabled ? 'disabled' : '' ?>><?= translate('ai_categories_translate', $i18n) ?></button>
                </div>
                <p id="ai-category-status" role="status" aria-live="polite"></p>
                <div id="ai-category-preview" hidden>
                    <p><?= translate('ai_categories_confirm_info', $i18n) ?></p>
                    <div class="ai-category-preview-scroll">
                        <table>
                            <thead><tr><th scope="col"><?= translate('ai_categories_before', $i18n) ?></th><th scope="col"><?= translate('ai_categories_after', $i18n) ?></th></tr></thead>
                            <tbody id="ai-category-preview-rows"></tbody>
                        </table>
                    </div>
                    <div class="buttons">
                        <button type="button" class="warning-button thin mobile-grow" id="ai-category-apply" disabled><?= translate('ai_categories_apply', $i18n) ?></button>
                        <button type="button" class="secondary-button thin mobile-grow" id="ai-category-cancel"><?= translate('cancel', $i18n) ?></button>
                    </div>
                </div>
            </div>
            <div class="localized-reset-box">
                <h3><?= translate('localized_defaults_reset_title', $i18n) ?></h3>
                <p><?= translate('localized_defaults_reset_categories_info', $i18n) ?></p>
                <p><?= translate('localized_defaults_reset_matching_info', $i18n) ?></p>
                <p><?= translate('localized_defaults_reset_warning', $i18n) ?></p>
                <div class="form-group-inline localized-reset-confirm">
                    <input type="checkbox" id="reset-categories-confirm" <?= $screenshotPrivacyEnabled ? 'disabled' : '' ?> onchange="toggleLocalizedResetButton('categories')">
                    <label for="reset-categories-confirm"><?= translate('localized_defaults_reset_acknowledge', $i18n) ?></label>
                </div>
                <div class="buttons">
                    <input type="button" class="warning-button thin mobile-grow" id="reset-categories-button"
                        value="<?= translate('reset_categories_to_current_language', $i18n) ?>"
                        onClick="resetLocalizedDefaults('categories')" disabled />
                </div>
            </div>
        </div>
    </section>

    <?php
    $sql = "SELECT * FROM currencies WHERE user_id = :userId";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($result) {
        $currencies = array();
        while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
            $currencies[] = $row;
        }
    }

    $query = "SELECT main_currency FROM user WHERE id = :userId";
    $stmt = $db->prepare($query);
    $stmt->bindParam(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();
    $row = $result->fetchArray(SQLITE3_ASSOC);
    $mainCurrencyId = $row['main_currency'];

    $query = "SELECT date FROM last_exchange_update";
    $exchange_rates_last_updated = $db->querySingle($query);

    ?>

    <section class="account-section" id="settings-currencies" data-page-section>
        <header>
            <h2><?= translate('currencies', $i18n) ?></h2>
        </header>
        <div class="account-currencies">
            <div id="currencies">
                <?php
                foreach ($currencies as $currency) {
                    $canDelete = true;
                    $isMainCurrency = false;
                    if ($currency['id'] === $mainCurrencyId) {
                        $canDelete = false;
                        $isMainCurrency = true;
                    } else {
                        $query = "SELECT COUNT(*) as count FROM subscriptions WHERE currency_id = :currencyId";
                        $stmt = $db->prepare($query);
                        $stmt->bindParam(':currencyId', $currency['id'], SQLITE3_INTEGER);
                        $result = $stmt->execute();
                        $row = $result->fetchArray(SQLITE3_ASSOC);
                        $isUsed = $row['count'];

                        if ($isUsed > 0) {
                            $canDelete = false;
                        }
                    }
                    ?>

                    <div class="form-group-inline" data-currencyid="<?= $currency['id'] ?>">
                        <input type="text" class="short" name="symbol" autocomplete="off" value="<?= htmlspecialchars(wallos_decode_stored_text($currency['symbol']), ENT_QUOTES, 'UTF-8') ?>"
                            placeholder="$">
                        <input type="text" name="currency" autocomplete="off" value="<?= htmlspecialchars(wallos_decode_stored_text($currency['name']), ENT_QUOTES, 'UTF-8') ?>"
                            placeholder="<?= translate('currency_name', $i18n) ?>">
                        <input type="text" name="code" autocomplete="off" value="<?= htmlspecialchars(wallos_decode_stored_text($currency['code']), ENT_QUOTES, 'UTF-8') ?>"
                            placeholder="<?= translate('currency_code', $i18n) ?>" <?= !$canDelete ? 'disabled' : '' ?>>
                        <button class="image-button medium" onClick="editCurrency(<?= $currency['id'] ?>)" name="save"
                            title="<?= translate('save_currency', $i18n) ?>">
                            <?php wallos_icon('save'); ?>
                        </button>
                        <?php
                        if ($canDelete) {
                            ?>
                            <button class="image-button medium" onClick="removeCurrency(<?= $currency['id'] ?>)"
                                title="<?= translate('delete_currency', $i18n) ?>">
                                <?php wallos_icon('delete'); ?>
                            </button>
                            <?php
                        } else {
                            $cantDeleteMessage = $isMainCurrency ? translate('cant_delete_main_currency', $i18n) : translate('cant_delete_currency_in_use', $i18n);
                            ?>
                            <button class="image-button medium disabled" title="<?= $cantDeleteMessage ?>">
                                <?php wallos_icon('delete'); ?>
                            </button>
                            <?php
                        }
                        ?>

                    </div>
                    <?php
                }
                ?>
            </div>
            <div class="buttons">
                <input type="submit" value="<?= translate('add', $i18n) ?>" id="addCurrency"
                    onClick="addCurrencyButton()" class="thin mobile-grow" />
            </div>
            <div class="localized-reset-box">
                <h3><?= translate('localized_defaults_reset_title', $i18n) ?></h3>
                <p><?= translate('localized_defaults_reset_currencies_info', $i18n) ?></p>
                <p><?= translate('localized_defaults_reset_matching_info', $i18n) ?></p>
                <p><?= translate('localized_defaults_reset_warning', $i18n) ?></p>
                <div class="form-group-inline localized-reset-confirm">
                    <input type="checkbox" id="reset-currencies-confirm" onchange="toggleLocalizedResetButton('currencies')">
                    <label for="reset-currencies-confirm"><?= translate('localized_defaults_reset_acknowledge', $i18n) ?></label>
                </div>
                <div class="buttons">
                    <input type="button" class="warning-button thin mobile-grow" id="reset-currencies-button"
                        value="<?= translate('reset_currencies_to_current_language', $i18n) ?>"
                        onClick="resetLocalizedDefaults('currencies')" disabled />
                </div>
            </div>
            <div class="settings-notes">
                <p>
                    <i class="fa-solid fa-circle-info"></i>
                    <?= translate('exchange_update', $i18n) ?>
                    <span>
                        <?= $exchange_rates_last_updated ?>
                    </span>
                </p>
                <p>
                    <i class="fa-solid fa-circle-info"></i>
                    <?= translate('currency_info', $i18n) ?>
                    <span>
                        fixer.io
                        <a href="https://fixer.io/symbols" target="_blank" title="<?= translate('currency_codes', $i18n) ?>">
                            <i class="fa-solid fa-arrow-up-right-from-square"></i>
                        </a>
                    </span>
                </p>
                <p>
                    <?= translate('currency_performance', $i18n) ?>
                </p>
            </div>
        </div>
    </section>

    <?php
    $apiKey = "";
    $provider = 0;
    $sql = "SELECT api_key, provider FROM fixer WHERE user_id = :userId";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();
    if ($result) {
        $row = $result->fetchArray(SQLITE3_ASSOC);
        if ($row) {
            $apiKey = $row['api_key'];
            $provider = $row['provider'];
        } else {
            $provider = 0;
        }
    }
    ?>

    <section class="account-section" id="settings-fixer" data-page-section>
        <header>
            <h2><?= translate('fixer_api_key', $i18n) ?></h2>
        </header>
        <div class="account-fixer">
            <div class="form-group">
                <input type="text" name="fixer-key" id="fixerKey" autocomplete="off" value="<?= htmlspecialchars($apiKey, ENT_QUOTES, 'UTF-8') ?>"
                    placeholder="<?= translate('api_key', $i18n) ?>" <?= $demoMode ? 'disabled title="' . translate('not_available_in_demo_mode', $i18n) . '"' : '' ?>>
            </div>
            <div class="form-group">
                <label for="fixerProvider"><?= translate('provider', $i18n) ?>:</label>
                <select name="fixer-provider" id="fixerProvider">
                    <option value="0" <?= $provider == 0 ? 'selected' : '' ?>>fixer.io</option>
                    <option value="1" <?= $provider == 1 ? 'selected' : '' ?>>apilayer.com</option>
                    <option value="2" <?= $provider == 2 ? 'selected' : '' ?>>frankfurter.dev (<?= translate('no_api_key_required', $i18n) ?>)</option>
                </select>
            </div>
            <div class="buttons">
                <input type="submit" value="<?= translate('save', $i18n) ?>" id="addFixerKey"
                    onClick="addFixerKeyButton()" class="thin mobile-grow" />
            </div>
            <div class="settings-notes">
                <p><i class="fa-solid fa-circle-info"></i><?= translate('fixer_info', $i18n) ?></p>
                <p><?= translate('get_key', $i18n) ?>:
                    <span>
                        https://fixer.io/
                        <a href="https://fixer.io/#pricing_plan"
                            title="<?= translate("get_free_fixer_api_key", $i18n) ?>" target="_blank">
                            <i class="fa-solid fa-arrow-up-right-from-square"></i>
                        </a>
                    </span>
                </p>
                <p>
                    <?= translate("get_key_alternative", $i18n) ?>
                    <span>
                        https://apilayer.com
                        <a href="https://apilayer.com/marketplace/fixer-api" title="Get free fixer api key"
                            target="_blank">
                            <i class="fa-solid fa-arrow-up-right-from-square"></i>
                        </a>
                    </span>
                </p>
            </div>
        </div>
    </section>

    <?php
    require_once __DIR__ . '/includes/ai_profiles.php';
    $aiProfiles = wallos_ai_profiles_public($db, (int) $userId);
    $aiSettings = $aiProfiles[0] ?? [];
    ?>

    <section class="account-section" id="settings-ai" data-page-section>
        <header>
            <h2><?= translate('ai_recommendations', $i18n) ?></h2>
        </header>
        <div class="account-ai-settings">
            <script type="application/json" id="ai-profiles-data"><?= json_encode($aiProfiles,
                JSON_HEX_TAG | JSON_HEX_AMP | JSON_UNESCAPED_UNICODE | JSON_INVALID_UTF8_SUBSTITUTE) ?></script>
            <div class="form-group">
                <label for="ai_profile"><?= translate('ai_profile', $i18n) ?></label>
                <div class="ai-profile-picker">
                    <select id="ai_profile" data-new="<?= translate('ai_profile_new', $i18n) ?>"
                            data-active="<?= translate('ai_profile_active', $i18n) ?>"></select>
                    <button id="activateAiProfile" type="button" class="button secondary-button thin" hidden><?= translate('ai_profile_activate', $i18n) ?></button>
                    <button id="deleteAiProfile" type="button" class="button secondary-button thin" hidden
                            data-confirm="<?= htmlspecialchars(translate('ai_profile_delete', $i18n), ENT_QUOTES, 'UTF-8') ?>"><?= translate('delete', $i18n) ?></button>
                </div>
            </div>
            <div class="form-group">
                <label for="ai_profile_name"><?= translate('ai_profile_name', $i18n) ?></label>
                <input id="ai_profile_name" type="text" maxlength="80" autocomplete="off">
            </div>
            <div class="settings-notes compact"><p><?= translate('ai_profile_tip', $i18n) ?></p></div>
            <div class="form-group-inline">
                <input type="checkbox" id="ai_enabled" name="ai_enabled" <?= isset($aiSettings['enabled']) && $aiSettings['enabled'] ? "checked" : "" ?>>
                <label for="ai_enabled" class="capitalize"><?= translate('enabled', $i18n) ?></label>
            </div>
            <div class="form-group">
                <label for="ai_type"><?= translate('provider', $i18n) ?>:</label>
                <select id="ai_type" name="ai_type" onchange="toggleAiInputs(true)">
                    <option value="chatgpt" <?= (isset($aiSettings['type']) && $aiSettings['type'] == 'chatgpt') ? 'selected' : '' ?>>ChatGPT</option>
                    <option value="gemini" <?= (isset($aiSettings['type']) && $aiSettings['type'] == 'gemini') ? 'selected' : '' ?>>Gemini</option>
                    <option value="openrouter" <?= (isset($aiSettings['type']) && $aiSettings['type'] == 'openrouter') ? 'selected' : '' ?>>OpenRouter</option>
                    <option value="ollama" <?= (isset($aiSettings['type']) && $aiSettings['type'] == 'ollama') ? 'selected' : '' ?>>Local Ollama</option>
                    <option value="openai-compatible" <?= (isset($aiSettings['type']) && $aiSettings['type'] == 'openai-compatible') ? 'selected' : '' ?>>OpenAI Compatible</option>
                </select>
            </div>
            <div class="form-group-inline" id="ai_url_group" 
                <?= (!isset($aiSettings['type']) || !in_array($aiSettings['type'], ['ollama', 'openai-compatible'])) ? 'style="display:none"' : '' ?>>
                <input type="text" id="ai_ollama_host" name="ai_ollama_host" autocomplete="off"
                    placeholder="<?= (isset($aiSettings['type']) && $aiSettings['type'] == 'openai-compatible') ? 'http://localhost:11434/v1' : 'http://localhost:11434' ?>"
                    value="<?= isset($aiSettings['url']) ? htmlspecialchars($aiSettings['url']) : '' ?>" />
                    <button type="button" id="fetchModelsButton2" 
                        class="button thin <?= (!isset($aiSettings['type']) || $aiSettings['type'] != 'ollama') ? 'hidden' : '' ?>" 
                        onclick="fetch_ai_models()">
                        <?= translate('test', $i18n) ?>
                    </button>
            </div>
            <div class="form-group-inline">
                <input type="password" id="ai_api_key" name="ai_api_key" autocomplete="off"
                    class="<?= (isset($aiSettings['type']) && $aiSettings['type'] == 'ollama') ? 'hidden' : '' ?>"
                    data-default="<?= translate('api_key', $i18n) ?>"
                    data-saved="<?= translate('ai_profile_saved_key', $i18n) ?>" value="" />
                <button type="button" id="toggleAiApiKey" class="button secondary-button icon-button <?= (isset($aiSettings['type']) && $aiSettings['type'] == 'ollama') ? 'hidden' : '' ?>" onclick="toggleAiApiKeyVisibility()" aria-label="Toggle API key visibility">
                    <i class="fa-solid fa-eye"></i>
                </button>
                <button type="button" id="fetchModelsButton" class="button thin" onclick="fetch_ai_models()">
                    <?= translate('test', $i18n) ?>
                </button>
            </div>
            <div class="form-group">
                <label for="ai_model"><?= translate('ai_model', $i18n) ?>:</label>
                <input type="text" id="ai_model" name="ai_model" list="ai_models" autocomplete="off"
                       placeholder="<?= translate('ai_profile_model_hint', $i18n) ?>" value="<?= htmlspecialchars($aiSettings['model'] ?? '', ENT_QUOTES, 'UTF-8') ?>">
                <datalist id="ai_models"></datalist>
            </div>
            <div class="form-group">
                <label for="ai_run_schedule" class="flex"><?= translate('run_schedule', $i18n) ?>:</label>
                <select id="ai_run_schedule" name="ai_run_schedule">
                    <option value="manual" <?= (isset($aiSettings['run_schedule']) && $aiSettings['run_schedule'] == 'manual') ? 'selected' : '' ?>><?= translate('manually', $i18n) ?>
                    </option>
                    <option value="weekly" <?= (isset($aiSettings['run_schedule']) && $aiSettings['run_schedule'] == 'weekly') ? 'selected' : '' ?>><?= translate('Weekly', $i18n) ?>
                    </option>
                    <option value="monthly" <?= (isset($aiSettings['run_schedule']) && $aiSettings['run_schedule'] == 'monthly') ? 'selected' : '' ?>><?= translate('Monthly', $i18n) ?>
                    </option>
                </select>
            </div>
            <div class="buttons wrap mobile-reverse">
                <?php
                $canBeExecuted = !empty($aiSettings['model']) && !empty($aiSettings['enabled']) && $aiSettings['enabled'] == 1;
                ?>
                <input type="button" id="runAiRecommendations"
                    class="secondary-button thin mobile-grow-force <?= !$canBeExecuted ? 'hidden' : '' ?>"
                    onclick="runAiRecommendations()" value="<?= translate('generate_recommendations', $i18n) ?>" />
                <div id="aiSpinner" class="spinner ai-spinner hidden"></div>

                <input type="submit" class="thin mobile-grow-force" value="<?= translate('save', $i18n) ?>"
                    id="saveAiSettings" onClick="saveAiSettingsButton()" />
            </div>
            <div class="settings-notes">
                <p><i class="fa-solid fa-circle-info"></i><?= translate('ai_recommendations_info', $i18n) ?></p>
                <p><i class="fa-solid fa-circle-info"></i><?= translate('may_take_time', $i18n) ?></p>
                <p><i
                        class="fa-solid fa-circle-info"></i><?= translate('recommendations_visible_on_dashboard', $i18n) ?>
                </p>
            </div>
        </div>
    </section>

    <?php
    $sql = "SELECT * FROM payment_methods WHERE user_id = :userId ORDER BY `order` ASC";
    $stmt = $db->prepare($sql);
    $stmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $result = $stmt->execute();

    if ($result) {
        $payments = array();
        while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
            $payments[] = $row;
        }
    }
    ?>

    <section class="account-section" id="settings-payments" data-page-section>
        <header>
            <h2><?= translate('payment_methods', $i18n) ?></h2>
        </header>
        <div class="payments-list" id="payments-list">
            <?php
            $paymentsInUseQuery = $db->prepare('SELECT id FROM payment_methods WHERE user_id = :userId AND id IN (SELECT DISTINCT payment_method_id FROM subscriptions WHERE user_id = :userId)');
            $paymentsInUseQuery->bindValue(':userId', $userId, SQLITE3_INTEGER);
            $result = $paymentsInUseQuery->execute();

            $paymentsInUse = [];
            while ($row = $result->fetchArray(SQLITE3_ASSOC)) {
                $paymentsInUse[] = $row['id'];
            }

            foreach ($payments as $payment) {
                $paymentIconPath = wallos_resolve_payment_icon_path($payment['icon'] ?? '');

                $inUse = in_array($payment['id'], $paymentsInUse);
                ?>
                <div class="payments-payment" data-enabled="<?= $payment['enabled']; ?>"
                    data-in-use="<?= $inUse ? 'yes' : 'no' ?>" data-paymentid="<?= $payment['id'] ?>"
                    title="<?= $inUse ? translate('cant_delete_payment_method_in_use', $i18n) : ($payment['enabled'] ? translate('disable', $i18n) : translate('enable', $i18n)) ?>">
                    <div class="drag-icon" title="">
                        <i class="fa-solid fa-grip-vertical"></i>
                    </div>
                    <img src="<?= htmlspecialchars($paymentIconPath, ENT_QUOTES, 'UTF-8') ?>" alt="Logo" />
                    <span class="payment-name" contenteditable="true"
                        title="<?= translate("rename_payment_method", $i18n) ?>"><?= htmlspecialchars(wallos_decode_stored_text($payment['name']), ENT_QUOTES, 'UTF-8') ?></span>
                    <?php
                    if (!$inUse) {
                        ?>
                        <div class="delete-payment-method" title="<?= translate('delete', $i18n) ?>"
                            data-paymentid="<?= $payment['id'] ?>">x</div>
                        <?php
                    }
                    ?>
                </div>
                <?php
            }
            ?>
        </div>
        <div class="settings-notes">
            <p>
                <i class="fa-solid fa-circle-info"></i>
                <?= translate('payment_methods_info', $i18n) ?>
            </p>
            <p>
                <i class="fa-solid fa-circle-info"></i>
                <?= translate('rename_payment_methods_info', $i18n) ?>
            </p>
        </div>
        <div class="localized-reset-box">
            <h3><?= translate('localized_defaults_reset_title', $i18n) ?></h3>
            <p><?= translate('localized_defaults_reset_payment_methods_info', $i18n) ?></p>
            <p><?= translate('localized_defaults_reset_matching_info', $i18n) ?></p>
            <p><?= translate('localized_defaults_reset_warning', $i18n) ?></p>
            <div class="form-group-inline localized-reset-confirm">
                <input type="checkbox" id="reset-payment_methods-confirm" onchange="toggleLocalizedResetButton('payment_methods')">
                <label for="reset-payment_methods-confirm"><?= translate('localized_defaults_reset_acknowledge', $i18n) ?></label>
            </div>
            <div class="buttons">
                <input type="button" class="warning-button thin mobile-grow" id="reset-payment_methods-button"
                    value="<?= translate('reset_payment_methods_to_current_language', $i18n) ?>"
                    onClick="resetLocalizedDefaults('payment_methods')" disabled />
            </div>
        </div>
        <header>
            <h2 class="second-header"><?= translate("add_custom_payment", $i18n) ?></h2>
        </header>
        <div>
            <form id="payments-form">
                <div class="form-group-inline">
                    <input type="text" name="paymentname" id="paymentname" autocomplete="off"
                        placeholder="<?= translate('payment_method_name', $i18n) ?>" onchange="setSearchButtonStatus()"
                        onkeypress="this.onchange();" onpaste="this.onchange();" oninput="this.onchange();" />
                    <label for="paymenticon" class="icon-preview">
                        <img src="" alt="<?= translate('logo_preview', $i18n) ?>" id="form-icon">
                    </label>
                    <div class="form-icon-search">
                        <input type="file" id="paymenticon" name="paymenticon"
                            accept="image/jpeg, image/png, image/gif, image/webp" onchange="handleFileSelect(event)"
                            class="hidden-input">
                        <input type="hidden" id="icon-url" name="icon-url">
                        <div id="icon-search-button" class="image-button medium disabled"
                            title="<?= translate('search_logo', $i18n) ?>" onClick="searchPaymentIcon()">
                            <?php include "images/siteicons/svg/websearch.php"; ?>
                        </div>
                        <div id="icon-search-results" class="icon-search">
                            <header>
                                <span class="fa-solid fa-xmark close-icon-search" onClick="closeIconSearch()"></span>
                            </header>
                            <div id="icon-search-images"></div>
                        </div>
                    </div>

                    <input type="button" class="button thin" id="add-payment-button" value="+"
                        title="<?= translate('add', $i18n) ?>" id="addPayment" onClick="addPaymentMethod()" />
                </div>
            </form>
        </div>
    </section>

    <section class="account-section" id="settings-theme" data-page-section>
        <header>
            <h2><?= translate('theme_settings', $i18n) ?></h2>
        </header>
        <div class="account-settings-theme">
            <?php $pageTransitionLabels = wallos_get_page_transition_setting_labels($lang); ?>
            <div>
                <h3><?= translate('theme', $i18n) ?></h3>
                <div class="form-group-inline wrap">
                    <button type="button"
                        class="dark-theme-button capitalize <?= $settings['dark_theme'] == '0' ? 'selected' : '' ?>"
                        onClick="setDarkTheme('0')" id="theme-light">
                        <i class="fa-solid fa-sun"></i> <?= translate('light_theme', $i18n) ?>
                    </button>
                    <button type="button"
                        class="dark-theme-button capitalize <?= $settings['dark_theme'] == '1' ? 'selected' : '' ?>"
                        onClick="setDarkTheme('1')" id="theme-dark">
                        <i class="fa-solid fa-moon"></i> <?= translate('dark_theme', $i18n) ?>
                    </button>
                    <button type="button"
                        class="dark-theme-button capitalize <?= $settings['dark_theme'] == '2' ? 'selected' : '' ?>"
                        onClick="setDarkTheme('2')" id="theme-automatic">
                        <i class="fa-solid fa-circle-half-stroke"></i> <?= translate('automatic', $i18n) ?>
                    </button>
                </div>
            </div>
            <div>
                <form class="theme-selector">
                    <h3><?= translate('colors', $i18n) ?></h3>
                    <div class="form-group-inline wrap">
                        <div class="theme">
                            <input type="radio" name="theme" id="theme-blue" value="blue" onClick="setTheme('blue')"
                                <?= $settings['color_theme'] == 'blue' ? 'checked' : '' ?>>
                            <label for="theme-blue"
                                class="theme-preview blue <?= $settings['color_theme'] == 'blue' ? 'is-selected' : '' ?>">
                                <span class="main-color"></span>
                                <span class="accent-color"></span>
                                <span class="hover-color"></span>
                            </label>
                        </div>
                        <div class="theme">
                            <input type="radio" name="theme" id="theme-green" value="green" onClick="setTheme('green')"
                                <?= $settings['color_theme'] == 'green' ? 'checked' : '' ?>>
                            <label for="theme-green"
                                class="theme-preview green <?= $settings['color_theme'] == 'green' ? 'is-selected' : '' ?>">
                                <span class="main-color"></span>
                                <span class="accent-color"></span>
                                <span class="hover-color"></span>
                            </label>
                        </div>
                        <div class="theme">
                            <input type="radio" name="theme" id="theme-red" value="red" onClick="setTheme('red')"
                                <?= $settings['color_theme'] == 'red' ? 'checked' : '' ?>>
                            <label for="theme-red"
                                class="theme-preview red <?= $settings['color_theme'] == 'red' ? 'is-selected' : '' ?>">
                                <span class="main-color"></span>
                                <span class="accent-color"></span>
                                <span class="hover-color"></span>
                            </label>
                        </div>
                        <div class="theme">
                            <input type="radio" name="theme" id="theme-yellow" value="yellow"
                                onClick="setTheme('yellow')" <?= $settings['color_theme'] == 'yellow' ? 'checked' : '' ?>>
                            <label for="theme-yellow"
                                class="theme-preview yellow <?= $settings['color_theme'] == 'yellow' ? 'is-selected' : '' ?>">
                                <span class="main-color"></span>
                                <span class="accent-color"></span>
                                <span class="hover-color"></span>
                            </label>
                        </div>
                        <div class="theme">
                            <input type="radio" name="theme" id="theme-purple" value="purple"
                                onClick="setTheme('purple')" <?= $settings['color_theme'] == 'purple' ? 'checked' : '' ?>>
                            <label for="theme-purple"
                                class="theme-preview purple <?= $settings['color_theme'] == 'purple' ? 'is-selected' : '' ?>">
                                <span class="main-color"></span>
                                <span class="accent-color"></span>
                                <span class="hover-color"></span>
                            </label>
                        </div>
                    </div>
                </form>
            </div>
            <div>
                <h3><?= translate('decorative_background', $i18n) ?></h3>
                <div class="form-group-inline">
                    <input type="checkbox" id="decorativebackground" name="decorativebackground"
                        onChange="setDecorativeBackground()" <?= (!isset($settings['decorative_background']) || $settings['decorative_background']) ? 'checked' : '' ?>>
                    <label for="decorativebackground"><?= translate('decorative_background', $i18n) ?></label>
                </div>
                <div class="settings-notes">
                    <p>
                        <i class="fa-solid fa-circle-info"></i>
                        <?= translate('decorative_background_info', $i18n) ?>
                    </p>
                </div>
            </div>
            <div>
                <h3><?= translate('dynamic_wallpaper_theme', $i18n) ?></h3>
                <div class="settings-notes">
                    <p>
                        <i class="fa-solid fa-film"></i>
                        <?= translate('dynamic_wallpaper_current_scheme', $i18n) ?>
                    </p>
                </div>
                <div class="form-group-inline">
                    <input type="checkbox" id="dynamicwallpaper" name="dynamicwallpaper"
                        onChange="setDynamicWallpaper()" <?= !empty($settings['dynamic_wallpaper']) ? 'checked' : '' ?>>
                    <label for="dynamicwallpaper"><?= translate('dynamic_wallpaper_scheme_tietie1', $i18n) ?></label>
                </div>
                <div class="form-group-inline">
                    <input type="checkbox" id="dynamicwallpaperblur" name="dynamicwallpaperblur"
                        onChange="setDynamicWallpaperBlur()" <?= (!isset($settings['dynamic_wallpaper_blur']) || $settings['dynamic_wallpaper_blur']) ? 'checked' : '' ?>>
                    <label for="dynamicwallpaperblur"><?= translate('dynamic_wallpaper_blur_overlay', $i18n) ?></label>
                </div>
                <div class="settings-notes">
                    <p>
                        <i class="fa-solid fa-flask"></i>
                        <?= translate('dynamic_wallpaper_theme_info', $i18n) ?>
                    </p>
                    <p>
                        <i class="fa-solid fa-circle-info"></i>
                        <?= translate('dynamic_wallpaper_blur_overlay_info', $i18n) ?>
                    </p>
                </div>
            </div>
            <div>
                <h3><?= htmlspecialchars($pageTransitionLabels['section_title'], ENT_QUOTES, 'UTF-8') ?></h3>
                <div class="form-group-inline">
                    <input type="checkbox" id="pagetransitionenabled" name="pagetransitionenabled"
                        onChange="setPageTransitionSettings()" <?= !empty($settings['pageTransitionEnabled']) ? 'checked' : '' ?>>
                    <label for="pagetransitionenabled"><?= htmlspecialchars($pageTransitionLabels['enable_label'], ENT_QUOTES, 'UTF-8') ?></label>
                </div>
                <div class="page-transition-style-grid" id="page-transition-style-grid">
                    <?php foreach ($pageTransitionLabels['styles'] as $styleKey => $styleMeta): ?>
                        <label class="page-transition-style-option <?= ($settings['pageTransitionStyle'] ?? 'shutter') === $styleKey ? 'is-selected' : '' ?>"
                            data-page-transition-style-option="<?= htmlspecialchars($styleKey, ENT_QUOTES, 'UTF-8') ?>">
                            <input type="radio" name="page-transition-style" value="<?= htmlspecialchars($styleKey, ENT_QUOTES, 'UTF-8') ?>"
                                onChange="setPageTransitionSettings('<?= htmlspecialchars($styleKey, ENT_QUOTES, 'UTF-8') ?>')"
                                <?= ($settings['pageTransitionStyle'] ?? 'shutter') === $styleKey ? 'checked' : '' ?>
                                <?= empty($settings['pageTransitionEnabled']) ? 'disabled' : '' ?>>
                            <span class="page-transition-style-preview <?= htmlspecialchars($styleKey, ENT_QUOTES, 'UTF-8') ?>">
                                <span class="page-transition-style-preview-core"></span>
                                <span class="page-transition-style-preview-beam"></span>
                                <span class="page-transition-style-preview-ring"></span>
                            </span>
                            <span class="page-transition-style-text">
                                <strong><?= htmlspecialchars($styleMeta['name'], ENT_QUOTES, 'UTF-8') ?></strong>
                                <small><?= htmlspecialchars($styleMeta['description'], ENT_QUOTES, 'UTF-8') ?></small>
                            </span>
                        </label>
                    <?php endforeach; ?>
                </div>
                <div class="settings-notes">
                    <p>
                        <i class="fa-solid fa-circle-info"></i>
                        <?= htmlspecialchars($pageTransitionLabels['enable_info'], ENT_QUOTES, 'UTF-8') ?>
                    </p>
                    <p>
                        <i class="fa-solid fa-wand-magic-sparkles"></i>
                        <?= htmlspecialchars($pageTransitionLabels['style_info'], ENT_QUOTES, 'UTF-8') ?>
                    </p>
                </div>
            </div>
            <div>
                <h3><?= translate('custom_colors', $i18n) ?></h3>
                <div class="custom-colors wrap">
                    <div class="form-group-inline mobile-grow color-picker-button">
                        <input type="color" id="mainColor" name="mainColor"
                            value="<?= isset($settings['customColors']['main_color']) ? $settings['customColors']['main_color'] : '#FFFFFF' ?>"
                            class="color-picker fa-solid fa-eye-dropper">
                        <label for="mainColor"><?= translate('main_color', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline mobile-grow color-picker-button">
                        <input type="color" id="accentColor" name="accentColor"
                            value="<?= isset($settings['customColors']['accent_color']) ? $settings['customColors']['accent_color'] : '#FFFFFF' ?>"
                            class="color-picker fa-solid fa-eye-dropper">
                        <label for="accentColor"><?= translate('accent_color', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline mobile-grow color-picker-button">
                        <input type="color" id="hoverColor" name="hoverColor"
                            value="<?= isset($settings['customColors']['hover_color']) ? $settings['customColors']['hover_color'] : '#FFFFFF' ?>"
                            class="color-picker fa-solid fa-eye-dropper">
                        <label for="hoverColor"><?= translate('hover_color', $i18n) ?></label>
                    </div>
                    <div class="form-group-inline mobile-grow color-picker-button">
                        <input type="color" id="textColor" name="textColor"
                            value="<?= isset($settings['customColors']['text_color']) && !empty($settings['customColors']['text_color']) ? $settings['customColors']['text_color'] : '#202020' ?>"
                            class="color-picker fa-solid fa-eye-dropper">
                        <label for="textColor"><?= translate('text_color', $i18n) ?></label>
                    </div>
                </div>
                <div class="custom-colors wrap">
                    <input type="button" value="<?= translate('reset_custom_colors', $i18n) ?>"
                        onClick="resetCustomColors()" class="secondary-button thin mobile-grow" id="reset-colors">
                    <input type="button" value="<?= translate('save_custom_colors', $i18n) ?>"
                        onClick="saveCustomColors()" class="button thin mobile-grow" id="save-colors">
                </div>
                <div class="settings-notes">
                    <p>
                        <i class="fa-solid fa-circle-info"></i>
                        <?= translate('dynamic_wallpaper_text_color_hint', $i18n) ?>
                    </p>
                </div>
            </div>
            <?php
            if (!$demoMode) {
                ?>
                <div>
                    <h3><?= translate('custom_css', $i18n) ?></h3>
                    <div class="form-group">
                        <div class="form-group-inline">
                            <textarea name="customCss" id="customCss" placeholder="<?= translate('custom_css', $i18n) ?>"
                                class="thin"><?= htmlspecialchars($settings['customCss'] ?? "", ENT_QUOTES, 'UTF-8') ?></textarea>
                        </div>
                        <div class="form-group-inline">
                            <input type="button" value="<?= translate('save_custom_css', $i18n) ?>"
                                onClick="saveCustomCss()" class="button thin mobile-grow" id="save-css">
                        </div>
                    </div>
                </div>
                <?php
            }
            ?>
    </section>

    <section class="account-section" id="settings-display" data-page-section>
        <header>
            <h2><?= translate('display_settings', $i18n) ?></h2>
        </header>
        <div class="account-settings-list">
            <h3><?= translate('price', $i18n) ?></h3>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="monthlyprice" name="monthlyprice" onChange="setShowMonthlyPrice()" <?php if ($settings['monthly_price'])
                        echo 'checked'; ?>>
                    <label for="monthlyprice"><?= translate('calculate_monthly_price', $i18n) ?></label>
                </div>
            </div>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="convertcurrency" name="convertcurrency" onChange="setConvertCurrency()"
                        <?php
                        if ($settings['convert_currency'])
                            echo ' checked';
                        if ($apiKey == "" && (int) $provider !== 2)
                            echo ' disabled';
                        ?>>
                    <label for="convertcurrency"><?= translate('convert_prices', $i18n) ?></label>
                </div>
                <?php if ($apiKey == "" && (int) $provider !== 2): ?>
                    <div class="settings-notes">
                        <p>
                            <i class="fa-solid fa-circle-info"></i>
                            <?= translate('convert_prices_requires_fixer_api', $i18n) ?>
                        </p>
                    </div>
                <?php endif; ?>
            </div>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="showoriginalprice" name="showoriginalprice"
                        onChange="setShowOriginalPrice()" <?= $settings['show_original_price'] ? 'checked' : '' ?>>
                    <label for="showoriginalprice"><?= translate('show_original_price', $i18n) ?></label>
                </div>
            </div>
            <div>
                <div class="form-group">
                    <label for="upcomingpaymentslimit"><?= translate('upcoming_payments_to_show', $i18n) ?></label>
                    <select id="upcomingpaymentslimit" name="upcomingpaymentslimit" onChange="setUpcomingPaymentsLimit()">
                        <option value="3" <?= $upcomingPaymentsLimit === 3 ? 'selected' : '' ?>>3</option>
                        <option value="5" <?= $upcomingPaymentsLimit === 5 ? 'selected' : '' ?>>5</option>
                        <option value="10" <?= $upcomingPaymentsLimit === 10 ? 'selected' : '' ?>>10</option>
                        <option value="20" <?= $upcomingPaymentsLimit === 20 ? 'selected' : '' ?>>20</option>
                    </select>
                </div>
            </div>
            <h3><?= translate('experience', $i18n) ?></h3>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="mobilenavigation" name="mobilenavigation"
                        onChange="setMobileNavigation()" <?= $settings['mobile_nav'] ? 'checked' : '' ?>>
                    <label for="mobilenavigation"><?= translate('use_mobile_navigation_bar', $i18n) ?></label>
                </div>
                <div class="mobile-nav-image">
                </div>
            </div>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="showsubscriptionprogress" name="showsubscriptionprogress"
                        onChange="setShowSubscriptionProgress()" <?= $settings['show_subscription_progress'] ? 'checked' : '' ?>>
                    <label for="showsubscriptionprogress"><?= translate('show_subscription_progress', $i18n) ?></label>
                </div>
            </div>
            <div class="screenshot-privacy-setting">
                <div class="form-group-inline">
                    <input type="checkbox" id="screenshotprivacymode" name="screenshotprivacymode"
                        onChange="setScreenshotPrivacyMode()" <?= !empty($settings['screenshotPrivacyMode']) ? 'checked' : '' ?>>
                    <label for="screenshotprivacymode">
                        <i class="fa-solid fa-user-shield" aria-hidden="true"></i>
                        <?= translate('screenshot_privacy_mode', $i18n) ?>
                    </label>
                </div>
                <div class="settings-notes">
                    <p>
                        <i class="fa-solid fa-camera" aria-hidden="true"></i>
                        <?= translate('screenshot_privacy_mode_info', $i18n) ?>
                    </p>
                    <p>
                        <i class="fa-solid fa-triangle-exclamation" aria-hidden="true"></i>
                        <?= translate('screenshot_privacy_mode_warning', $i18n) ?>
                    </p>
                </div>
            </div>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="weekstartssunday" name="weekstartssunday"
                        onChange="setWeekStartsSunday()" <?= !empty($settings['week_starts_sunday']) ? 'checked' : '' ?>>
                    <label for="weekstartssunday"><?= translate('week_starts_on_sunday', $i18n) ?></label>
                </div>
            </div>
            <h3><?= translate('disabled_subscriptions', $i18n) ?></h3>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="disabledtobottom" name="disabledtobottom"
                        onChange="setDisabledToBottom()" <?= $settings['disabled_to_bottom'] ? 'checked' : '' ?>>
                    <label
                        for="disabledtobottom"><?= translate('show_disabled_subscriptions_at_the_bottom', $i18n) ?></label>
                </div>
            </div>
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="hidedisabled" name="hidedisabled" onChange="setHideDisabled()"
                        <?= $settings['hide_disabled'] ? 'checked' : '' ?>>
                    <label for="hidedisabled"><?= translate('hide_disabled_subscriptions', $i18n) ?></label>
                </div>
            </div>
        </div>
    </section>

    <section class="account-section" id="settings-experimental" data-page-section>
        <header>
            <h2><?= translate('experimental_settings', $i18n) ?></h2>
        </header>
        <div class="account-settings-list">
            <div>
                <div class="form-group-inline">
                    <input type="checkbox" id="removebackground" name="removebackground"
                        onChange="setRemoveBackground()" <?= $settings['remove_background'] ? 'checked' : '' ?>>
                    <label for="removebackground"><?= translate('remove_background', $i18n) ?></label>
                </div>
            </div>
        </div>
        <div class="settings-notes">
            <p>
                <i class="fa-solid fa-circle-info"></i>
                <?= translate('experimental_info', $i18n) ?>
            </p>
        </div>
    </section>

        </div>
    </div>
</section>
<script defer src="scripts/settings.js?v=<?= $settingsJsVersion ?>"></script>
<script defer src="scripts/ai-category-translation.js?v=<?= filemtime(__DIR__ . '/scripts/ai-category-translation.js') ?>"></script>
<script defer src="scripts/logo-catalog-search.js?v=<?= filemtime(__DIR__ . '/scripts/logo-catalog-search.js') ?>"></script>
<script defer src="scripts/theme.js?v=<?= $themeJsVersion ?>"></script>
<script defer src="scripts/notifications.js?v=<?= $notificationsJsVersion ?>"></script>
<script defer src="scripts/webpush.js?v=<?= filemtime(__DIR__ . '/scripts/webpush.js') ?>"></script>

<?php
require_once 'includes/footer.php';
?>
