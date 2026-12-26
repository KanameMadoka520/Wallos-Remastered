<?php
error_reporting(E_ERROR | E_PARSE);
require_once '../../includes/connect_endpoint.php';
require_once '../../includes/subscription_relations.php';
require_once '../../includes/validate_endpoint.php';
// BEGIN/COMMIT failures must throw, preventing accidental autocommit after lock errors.
$db->enableExceptions(true);
require_once '../../includes/inputvalidation.php';
require_once '../../includes/getsettings.php';
require_once '../../includes/ssrf_helper.php';
require_once '../../includes/subscription_media.php';
require_once '../../includes/subscription_sort.php';
require_once '../../includes/subscription_trash.php';
require_once '../../includes/subscription_payment_records.php';
require_once '../../includes/subscription_payment_history.php';
require_once '../../includes/subscription_price_rules.php';
require_once '../../includes/subscription_pages.php';
require_once '../../includes/logo_theme_variant.php';
require_once '../../includes/user_groups.php';
require_once '../../includes/security_rate_limits.php';
require_once '../../includes/subscription_reference_validation.php';
if (!file_exists('../../images/uploads/logos')) {
    mkdir('../../images/uploads/logos', 0777, true);
    mkdir('../../images/uploads/logos/avatars', 0777, true);
}

wallos_ensure_subscription_media_directory(__DIR__ . '/../../');

function subscription_error_response($message)
{
    header('Content-Type: application/json');
    echo json_encode([
        'status' => 'Error',
        'message' => $message,
    ]);
    exit();
}

function sanitizeFilename($filename)
{
    $filename = preg_replace("/[^a-zA-Z0-9\s]/", "", $filename);
    $filename = str_replace(" ", "-", $filename);
    $filename = str_replace(".", "", $filename);
    return $filename;
}

function validateFileExtension($fileExtension)
{
    $allowedExtensions = ['png', 'jpg', 'jpeg', 'gif', 'webp'];
    return in_array($fileExtension, $allowedExtensions);
}

function getLogoFromUrl($url, $uploadDir, $name, $settings, $i18n)
{
    $maxRedirects = 3;
    $currentUrl = $url;

    for ($i = 0; $i <= $maxRedirects; $i++) {
        if (!filter_var($currentUrl, FILTER_VALIDATE_URL) || !preg_match('/^https?:\/\//i', $currentUrl)) {
            return ['success' => false, 'message' => 'Invalid URL format.'];
        }

        $parts = parse_url($currentUrl);
        $host = $parts['host'];
        $port = $parts['port'] ?? ($parts['scheme'] === 'https' ? 443 : 80);
        $ip = gethostbyname($host);

        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE) === false || is_cgnat_ip($ip)) {
            return ['success' => false, 'message' => 'Invalid IP Address.'];
        }

        $ch = curl_init($currentUrl);
        curl_setopt($ch, CURLOPT_RETURNTRANSFER, 1);
        curl_setopt($ch, CURLOPT_TIMEOUT, 5);
        curl_setopt($ch, CURLOPT_FOLLOWLOCATION, false);
        curl_setopt($ch, CURLOPT_RESOLVE, ["$host:$port:$ip"]);

        $imageData = wallos_http_exec($ch);
        $httpCode = curl_getinfo($ch, CURLINFO_HTTP_CODE);

        if ($httpCode >= 300 && $httpCode < 400) {
            $redirectUrl = curl_getinfo($ch, CURLINFO_REDIRECT_URL);
            unset($ch);

            if (!$redirectUrl) {
                break;
            }

            $currentUrl = $redirectUrl;
            continue;
        }

        if ($imageData !== false && $httpCode === 200) {
            $timestamp = time();
            $fileName = $timestamp . '-' . sanitizeFilename($name) . '.png';
            $uploadFile = '../../images/uploads/logos/' . $fileName;

            if (saveLogo($imageData, $uploadFile, $name, $settings)) {
                unset($ch);
                return ['success' => true, 'filename' => $fileName];
            }
            unset($ch);
            return ['success' => false, 'message' => translate('error_saving_logo', $i18n)];
        }

        $error = curl_error($ch);
        unset($ch);
        return ['success' => false, 'message' => translate('error_fetching_image', $i18n) . ': ' . $error];
    }

    return ['success' => false, 'message' => translate('error_fetching_image', $i18n)];
}

function saveLogo($imageData, $uploadFile, $name, $settings)
{
    $image = imagecreatefromstring($imageData);
    $removeBackground = isset($settings['removeBackground']) && $settings['removeBackground'] === 'true';

    if ($image !== false) {
        $tempFile = tempnam(sys_get_temp_dir(), 'logo');
        if ($tempFile === false) {
            imagedestroy($image);
            return false;
        }

        imagealphablending($image, false);
        imagesavealpha($image, true);
        if (!imagepng($image, $tempFile)) {
            imagedestroy($image);
            @unlink($tempFile);
            return false;
        }
        imagedestroy($image);

        $written = false;

        if (extension_loaded('imagick')) {
            try {
                $imagick = new Imagick($tempFile);

                if ($removeBackground) {
                    $imagick->setImageAlphaChannel(Imagick::ALPHACHANNEL_ACTIVATE);

                    $pixel = $imagick->getImagePixelColor(0, 0);
                    $color = $pixel->getColor();
                    if ($color['a'] > 0) {
                        $bgColor = "rgb({$color['r']},{$color['g']},{$color['b']})";
                        $fuzz = Imagick::getQuantum() * 0.1;
                        $imagick->transparentPaintImage($bgColor, 0, $fuzz, false);
                    }
                }

                $imagick->setImageFormat('png');
                $written = (bool) $imagick->writeImage($uploadFile);
                $imagick->clear();
                $imagick->destroy();
            } catch (Throwable $throwable) {
                $written = false;
            }

        } else {
            $newImage = imagecreatefrompng($tempFile);
            if ($newImage !== false) {
                imagealphablending($newImage, false);
                imagesavealpha($newImage, true);

                if ($removeBackground) {
                    $transparent = imagecolorallocatealpha($newImage, 0, 0, 0, 127);
                    imagefill($newImage, 0, 0, $transparent);
                }

                $written = imagepng($newImage, $uploadFile);
                imagedestroy($newImage);
            } else {
                unlink($tempFile);
                return false;
            }
        }

        unlink($tempFile);
        if (!$written) {
            @unlink($uploadFile);
        }
        return $written;
    }

    return false;
}

function resizeAndUploadLogo($uploadedFile, $uploadDir, $name, $settings)
{
    $targetWidth = 135;
    $targetHeight = 42;

    $timestamp = time();
    $originalFileName = $uploadedFile['name'];
    $fileExtension = strtolower(pathinfo($originalFileName, PATHINFO_EXTENSION));
    $fileExtension = validateFileExtension($fileExtension) ? $fileExtension : 'png';
    $fileName = $timestamp . '-' . sanitizeFilename($name) . '.' . $fileExtension;
    $uploadFile = $uploadDir . $fileName;

    if (move_uploaded_file($uploadedFile['tmp_name'], $uploadFile)) {
        $fileInfo = getimagesize($uploadFile);

        if ($fileInfo !== false) {
            $width = $fileInfo[0];
            $height = $fileInfo[1];

            if ($fileExtension === 'png') {
                $image = imagecreatefrompng($uploadFile);
            } elseif ($fileExtension === 'jpg' || $fileExtension === 'jpeg') {
                $image = imagecreatefromjpeg($uploadFile);
            } elseif ($fileExtension === 'gif') {
                $image = imagecreatefromgif($uploadFile);
            } elseif ($fileExtension === 'webp') {
                $image = imagecreatefromwebp($uploadFile);
            } else {
                @unlink($uploadFile);
                return "";
            }

            if ($image === false) {
                @unlink($uploadFile);
                return "";
            }

            if ($fileExtension === 'png') {
                imagesavealpha($image, true);
            }

            $newWidth = $width;
            $newHeight = $height;

            if ($width > $targetWidth) {
                $newWidth = (int) $targetWidth;
                $newHeight = (int) (($targetWidth / $width) * $height);
            }

            if ($newHeight > $targetHeight) {
                $newWidth = (int) (($targetHeight / $newHeight) * $newWidth);
                $newHeight = (int) $targetHeight;
            }

            $resizedImage = imagecreatetruecolor($newWidth, $newHeight);
            imagesavealpha($resizedImage, true);
            $transparency = imagecolorallocatealpha($resizedImage, 0, 0, 0, 127);
            imagefill($resizedImage, 0, 0, $transparency);
            imagecopyresampled($resizedImage, $image, 0, 0, 0, 0, $newWidth, $newHeight, $width, $height);

            if ($fileExtension === 'png') {
                $written = imagepng($resizedImage, $uploadFile);
            } elseif ($fileExtension === 'jpg' || $fileExtension === 'jpeg') {
                $written = imagejpeg($resizedImage, $uploadFile);
            } elseif ($fileExtension === 'gif') {
                $written = imagegif($resizedImage, $uploadFile);
            } elseif ($fileExtension === 'webp') {
                $written = imagewebp($resizedImage, $uploadFile);
            } else {
                imagedestroy($image);
                imagedestroy($resizedImage);
                @unlink($uploadFile);
                return "";
            }

            imagedestroy($image);
            imagedestroy($resizedImage);

            if (!$written) {
                @unlink($uploadFile);
                return "";
            }

            return $fileName;
        }

        @unlink($uploadFile);
    }

    return "";
}

$isEdit = isset($_POST['id']) && $_POST['id'] != "";
$nameInput = $_POST['name'] ?? null;
if (!is_string($nameInput) || trim($nameInput) === '') {
    http_response_code(400);
    subscription_error_response(translate('fill_all_fields', $i18n));
}
$name = validate($nameInput);
$priceInput = $_POST['price'] ?? null;
if (!is_string($priceInput) || !is_numeric($priceInput) || !is_finite((float) $priceInput) || (float) $priceInput < 0) {
    http_response_code(400);
    subscription_error_response(translate('subscription_invalid_price', $i18n));
}
$price = (float) $priceInput;
$currencyId = $_POST['currency_id'];
$frequency = filter_var($_POST['frequency'] ?? null, FILTER_VALIDATE_INT, ['options' => ['min_range' => 1, 'max_range' => 366]]);
$cycle = filter_var($_POST['cycle'] ?? null, FILTER_VALIDATE_INT, ['options' => ['min_range' => 1, 'max_range' => 5]]);
$nextPayment = $_POST['next_payment'] ?? null;
$startDate = $_POST['start_date'] ?? '';
if (!$cycle || !$frequency || !is_string($nextPayment) || !is_string($startDate)) {
    http_response_code(400);
    subscription_error_response(translate('subscription_invalid_schedule', $i18n));
}
$nextPayment = trim($nextPayment);
$startDate = trim($startDate);
if (!wallos_payment_record_is_valid_date($nextPayment)
    || ($startDate !== '' && (!wallos_payment_record_is_valid_date($startDate) || $startDate > $nextPayment))) {
    http_response_code(400);
    subscription_error_response(translate('subscription_invalid_schedule', $i18n));
}
$autoRenew = $cycle !== 5 && isset($_POST['auto_renew']);
$recordInitialPayment = !$isEdit && ($_POST['record_initial_payment'] ?? null) === '1';
if ($recordInitialPayment && ($startDate === '' || $startDate > date('Y-m-d'))) {
    http_response_code(400);
    subscription_error_response(translate('subscription_initial_payment_date_error', $i18n));
}
$paymentMethodId = $_POST["payment_method_id"];
$existingRelationSubscription = null;
if ($isEdit) {
    $relationStmt = $db->prepare('SELECT * FROM subscriptions WHERE id=:id AND user_id=:user');
    $relationStmt->bindValue(':id', (int) $_POST['id'], SQLITE3_INTEGER);
    $relationStmt->bindValue(':user', (int) $userId, SQLITE3_INTEGER);
    $existingRelationSubscription = $relationStmt->execute()->fetchArray(SQLITE3_ASSOC);
    if (!$existingRelationSubscription) subscription_error_response(translate('error', $i18n));
}
try {
    $payerIds = wallos_subscription_relation_input($db, $userId, 'payer', $_POST, $existingRelationSubscription);
    $categoryIds = wallos_subscription_relation_input($db, $userId, 'category', $_POST, $existingRelationSubscription);
} catch (InvalidArgumentException $exception) {
    http_response_code(400);
    subscription_error_response(translate('error', $i18n));
}
$payerUserId = $payerIds[0];
$categoryId = $categoryIds[0];
$notes = validate($_POST["notes"]);
$url = validate($_POST['url']);
$logoUrl = validate($_POST['logo-url']);
$logo = "";
$logoError = "";
$logoTextColor = null;
$logoVariant = null;
$createdLogoFiles = [];
$notify = isset($_POST['notifications']) ? true : false;
$notifyDaysBefore = $_POST['notify_days_before'];
$inactive = isset($_POST['inactive']) ? true : false;
$excludeFromStats = isset($_POST['exclude_from_stats']) ? true : false;
$cancellationDate = $_POST['cancellation_date'] ?? null;
$replacementSubscriptionId = $_POST['replacement_subscription_id'];
$subscriptionPageId = wallos_resolve_subscription_page_assignment(
    $db,
    $userId,
    $_POST['subscription_page_id'] ?? null,
    $i18n
);
$manualCycleUsedValueMain = isset($_POST['manual_cycle_used_value_main']) && is_numeric($_POST['manual_cycle_used_value_main'])
    ? max(0, round((float) $_POST['manual_cycle_used_value_main'], 2))
    : 0;
$detailImageUrlsRaw = $_POST['detail_image_urls'] ?? '';
$subscriptionPriceRulesJson = $_POST['subscription_price_rules_json'] ?? '[]';
$removeUploadedImageIds = wallos_parse_uploaded_image_ids($_POST['remove_uploaded_image_ids'] ?? []);
$detailImageOrderTokens = wallos_parse_subscription_image_order_tokens($_POST['detail_image_order'] ?? []);
$subscriptionPriceRules = wallos_decode_subscription_price_rules_input($subscriptionPriceRulesJson, $currencyId);

if ($replacementSubscriptionId == 0 || $inactive == 0) {
    $replacementSubscriptionId = null;
}

$subscriptionReferences = [
    'id' => $isEdit ? (int) $_POST['id'] : 0,
    'currency_id' => $currencyId,
    'category_id' => $categoryId,
    'payer_user_id' => $payerUserId,
    'payment_method_id' => $paymentMethodId,
    'replacement_subscription_id' => $replacementSubscriptionId,
];
if (wallos_subscription_invalid_reference($db, $userId, $subscriptionReferences, $subscriptionPriceRules) !== null) {
    http_response_code(400);
    subscription_error_response(translate('error', $i18n));
}

$manualCycleUsedValueCycleStart = $manualCycleUsedValueMain > 0
    ? wallos_get_subscription_current_cycle_start_value([
        'start_date' => $startDate,
        'next_payment' => $nextPayment,
        'cycle' => $cycle,
        'frequency' => $frequency,
    ])
    : '';

$userStmt = $db->prepare('SELECT username, user_group FROM user WHERE id = :userId');
$userStmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
$userResult = $userStmt->execute();
$currentUser = $userResult ? $userResult->fetchArray(SQLITE3_ASSOC) : false;

$isAdminUser = $userId === 1;
$currentUserGroup = wallos_normalize_user_group($currentUser['user_group'] ?? WALLOS_USER_GROUP_FREE);
$canUploadDetailImages = wallos_can_upload_subscription_images($isAdminUser, $currentUserGroup);
$compressDetailImages = $canUploadDetailImages
    ? (isset($_POST['compress_subscription_image']) && $_POST['compress_subscription_image'] === '1')
    : false;
$mediaPolicy = wallos_get_subscription_media_policy($db);
$uploadLimit = wallos_get_subscription_upload_limit_for_user($isAdminUser, $currentUserGroup, $mediaPolicy);

try {
    $detailImageUrls = wallos_parse_subscription_image_urls(
        $detailImageUrlsRaw,
        $i18n,
        $mediaPolicy['external_url_limit']
    );
} catch (RuntimeException $exception) {
    subscription_error_response($exception->getMessage());
}

$detailImageUrlsJson = wallos_encode_subscription_image_urls($detailImageUrls);
$uploadedFileCount = wallos_count_effective_uploaded_files($_FILES['detail_images'] ?? null);
$uploadedFileBytes = 0;
foreach (wallos_restructure_uploaded_files_array($_FILES['detail_images'] ?? null) as $uploadedFile) {
    if (($uploadedFile['error'] ?? UPLOAD_ERR_NO_FILE) !== UPLOAD_ERR_NO_FILE) {
        $uploadedFileBytes += (int) ($uploadedFile['size'] ?? 0);
    }
}

if (!$canUploadDetailImages && $uploadedFileCount > 0) {
    subscription_error_response(translate('subscription_image_no_upload_permission', $i18n));
}

$uploadRateLimitViolation = wallos_enforce_subscription_image_upload_rate_limit(
    $db,
    $userId,
    (string) ($currentUser['username'] ?? ''),
    $i18n,
    $uploadedFileCount,
    $uploadedFileBytes
);
if ($uploadRateLimitViolation !== null) {
    subscription_error_response($uploadRateLimitViolation['message']);
}

$subscriptionId = $isEdit ? (int) $_POST['id'] : 0;
$existingUploadedImages = [];
$imagesPendingFileDeletion = [];
$storedUploadedImages = [];

if ($isEdit) {
    $existingStmt = $db->prepare('SELECT id FROM subscriptions WHERE id = :id AND user_id = :userId AND lifecycle_status = :lifecycle_status');
    $existingStmt->bindValue(':id', $subscriptionId, SQLITE3_INTEGER);
    $existingStmt->bindValue(':userId', $userId, SQLITE3_INTEGER);
    $existingStmt->bindValue(':lifecycle_status', WALLOS_SUBSCRIPTION_STATUS_ACTIVE, SQLITE3_TEXT);
    $existingResult = $existingStmt->execute();
    $existingSubscription = $existingResult ? $existingResult->fetchArray(SQLITE3_ASSOC) : false;

    if ($existingSubscription === false) {
        subscription_error_response(translate('error', $i18n));
    }

    $existingUploadedImages = wallos_get_subscription_uploaded_images($db, $subscriptionId, $userId);
}

$remainingUploadedImageCount = count($existingUploadedImages);
if (!empty($removeUploadedImageIds)) {
    $existingImageIds = array_map(function ($image) {
        return (int) $image['id'];
    }, $existingUploadedImages);
    $remainingUploadedImageCount -= count(array_intersect($existingImageIds, $removeUploadedImageIds));
    if ($remainingUploadedImageCount < 0) {
        $remainingUploadedImageCount = 0;
    }
}

if ($uploadLimit !== null && ($remainingUploadedImageCount + $uploadedFileCount) > $uploadLimit) {
    subscription_error_response(sprintf(translate('subscription_image_upload_limit_dynamic', $i18n), $uploadLimit));
}

$retainedUploadedImages = array_values(array_filter($existingUploadedImages, function ($image) use ($removeUploadedImageIds) {
    return !in_array((int) ($image['id'] ?? 0), $removeUploadedImageIds, true);
}));

$imageSortPlan = wallos_build_subscription_image_sort_plan(
    $detailImageOrderTokens,
    $retainedUploadedImages,
    $uploadedFileCount
);

if ($logoUrl !== "") {
    $result = getLogoFromUrl($logoUrl, '../../images/uploads/logos/', $name, $settings, $i18n);
    if ($result['success']) {
        $logo = $result['filename'];
        $createdLogoFiles[] = '../../images/uploads/logos/' . $logo;
    } else {
        $logoError = $result['message'];
    }
} else {
    if (!empty($_FILES['logo']['name'])) {
        $fileType = mime_content_type($_FILES['logo']['tmp_name']);
        if (strpos($fileType, 'image') === false) {
            subscription_error_response(translate("fill_all_fields", $i18n));
        }
        $logo = resizeAndUploadLogo($_FILES['logo'], '../../images/uploads/logos/', $name, $settings);
        if ($logo === '') {
            $logoError = translate('error_saving_logo', $i18n);
        } else {
            $createdLogoFiles[] = '../../images/uploads/logos/' . $logo;
        }
    }
}

$removeBackgroundEnabled = isset($settings['removeBackground']) && $settings['removeBackground'] === 'true';
if ($logo !== '' && $removeBackgroundEnabled) {
    $variantResult = wallos_create_logo_theme_variant(
        '../../images/uploads/logos/' . $logo,
        $logo
    );
    $logoTextColor = $variantResult['text_color'];
    $logoVariant = $variantResult['variant'];
    if ($logoVariant !== null) {
        $createdLogoFiles[] = '../../images/uploads/logos/' . $logoVariant;
    }
}

$subscriptionTransactionStarted = false;
try {
    $db->exec('BEGIN IMMEDIATE');
    $subscriptionTransactionStarted = true;
    // Recheck while holding the write lock, after any remote image fetch.
    if (wallos_subscription_invalid_reference($db, $userId, $subscriptionReferences, $subscriptionPriceRules) !== null) {
        http_response_code(400);
        throw new RuntimeException(translate('error', $i18n));
    }
    $payerIds = wallos_subscription_relation_input($db, $userId, 'payer', $_POST, $existingRelationSubscription);
    $categoryIds = wallos_subscription_relation_input($db, $userId, 'category', $_POST, $existingRelationSubscription);
    $nextSortOrder = !$isEdit ? wallos_get_next_subscription_sort_order($db, $userId) : 0;

    if (!$isEdit) {
        $sql = "INSERT INTO subscriptions (
                            name, logo, price, currency_id, next_payment, cycle, frequency, notes,
                            payment_method_id, payer_user_id, category_id, notify, inactive, url,
                            notify_days_before, user_id, cancellation_date, replacement_subscription_id,
                            auto_renew, start_date, detail_image, detail_image_urls, sort_order, subscription_page_id,
                            lifecycle_status, exclude_from_stats, manual_cycle_used_value_main, manual_cycle_used_value_cycle_start,
                            logo_text_color, logo_variant
                        ) VALUES (
                            :name, :logo, :price, :currencyId, :nextPayment, :cycle, :frequency, :notes,
                            :paymentMethodId, :payerUserId, :categoryId, :notify, :inactive, :url,
                            :notifyDaysBefore, :userId, :cancellationDate, :replacement_subscription_id,
                            :autoRenew, :startDate, '', :detailImageUrls, :sortOrder, :subscriptionPageId,
                            :lifecycleStatus, :excludeFromStats, :manualCycleUsedValueMain, :manualCycleUsedValueCycleStart,
                            :logoTextColor, :logoVariant
                        )";
    } else {
        $sql = "UPDATE subscriptions SET
                            name = :name,
                            price = :price,
                            currency_id = :currencyId,
                            next_payment = :nextPayment,
                            auto_renew = :autoRenew,
                            start_date = :startDate,
                            cycle = :cycle,
                            frequency = :frequency,
                            notes = :notes,
                            payment_method_id = :paymentMethodId,
                            payer_user_id = :payerUserId,
                            category_id = :categoryId,
                            notify = :notify,
                            inactive = :inactive,
                            url = :url,
                            notify_days_before = :notifyDaysBefore,
                            cancellation_date = :cancellationDate,
                            replacement_subscription_id = :replacement_subscription_id,
                            detail_image = '',
                            detail_image_urls = :detailImageUrls,
                            subscription_page_id = :subscriptionPageId,
                            exclude_from_stats = :excludeFromStats,
                            manual_cycle_used_value_main = :manualCycleUsedValueMain,
                            manual_cycle_used_value_cycle_start = :manualCycleUsedValueCycleStart";

        if ($logo != "") {
            $sql .= ", logo = :logo, logo_text_color = :logoTextColor, logo_variant = :logoVariant";
        }

        $sql .= " WHERE id = :id AND user_id = :userId";
    }

    $stmt = $db->prepare($sql);
    $stmt->bindParam(':name', $name, SQLITE3_TEXT);
    if ($logo != "") {
        $stmt->bindParam(':logo', $logo, SQLITE3_TEXT);
    }
    if (!$isEdit || $logo !== '') {
        $stmt->bindValue(':logoTextColor', $logoTextColor, $logoTextColor === null ? SQLITE3_NULL : SQLITE3_TEXT);
        $stmt->bindValue(':logoVariant', $logoVariant, $logoVariant === null ? SQLITE3_NULL : SQLITE3_TEXT);
    }
    $stmt->bindParam(':price', $price, SQLITE3_FLOAT);
    $stmt->bindParam(':currencyId', $currencyId, SQLITE3_INTEGER);
    $stmt->bindParam(':nextPayment', $nextPayment, SQLITE3_TEXT);
    $stmt->bindParam(':autoRenew', $autoRenew, SQLITE3_INTEGER);
    $stmt->bindParam(':startDate', $startDate, SQLITE3_TEXT);
    $stmt->bindParam(':cycle', $cycle, SQLITE3_INTEGER);
    $stmt->bindParam(':frequency', $frequency, SQLITE3_INTEGER);
    $stmt->bindParam(':notes', $notes, SQLITE3_TEXT);
    $stmt->bindParam(':paymentMethodId', $paymentMethodId, SQLITE3_INTEGER);
    $stmt->bindParam(':payerUserId', $payerUserId, SQLITE3_INTEGER);
    $stmt->bindParam(':categoryId', $categoryId, SQLITE3_INTEGER);
    $stmt->bindParam(':notify', $notify, SQLITE3_INTEGER);
    $stmt->bindParam(':inactive', $inactive, SQLITE3_INTEGER);
    $stmt->bindParam(':url', $url, SQLITE3_TEXT);
    $stmt->bindParam(':notifyDaysBefore', $notifyDaysBefore, SQLITE3_INTEGER);
    $stmt->bindParam(':cancellationDate', $cancellationDate, SQLITE3_TEXT);
    if ($isEdit) {
        $stmt->bindParam(':id', $subscriptionId, SQLITE3_INTEGER);
    }
    $stmt->bindParam(':userId', $userId, SQLITE3_INTEGER);
    $stmt->bindParam(':replacement_subscription_id', $replacementSubscriptionId, SQLITE3_INTEGER);
    $stmt->bindValue(':subscriptionPageId', $subscriptionPageId, $subscriptionPageId === null ? SQLITE3_NULL : SQLITE3_INTEGER);
    $stmt->bindParam(':detailImageUrls', $detailImageUrlsJson, SQLITE3_TEXT);
    $stmt->bindParam(':excludeFromStats', $excludeFromStats, SQLITE3_INTEGER);
    $stmt->bindParam(':manualCycleUsedValueMain', $manualCycleUsedValueMain, SQLITE3_FLOAT);
    $stmt->bindParam(':manualCycleUsedValueCycleStart', $manualCycleUsedValueCycleStart, SQLITE3_TEXT);
    if (!$isEdit) {
        $stmt->bindParam(':sortOrder', $nextSortOrder, SQLITE3_INTEGER);
        $lifecycleStatus = WALLOS_SUBSCRIPTION_STATUS_ACTIVE;
        $stmt->bindParam(':lifecycleStatus', $lifecycleStatus, SQLITE3_TEXT);
    }

    if (!$stmt->execute()) {
        throw new RuntimeException(translate('error', $i18n) . ": " . $db->lastErrorMsg());
    }

    if (!$isEdit) {
        $subscriptionId = $db->lastInsertRowID();

        if ($recordInitialPayment) {
            $initialPrice = wallos_get_effective_subscription_price_for_due_date(
                ['price' => $price, 'currency_id' => $currencyId, 'start_date' => $startDate,
                    'next_payment' => $nextPayment, 'cycle' => $cycle, 'frequency' => $frequency],
                $subscriptionPriceRules, $startDate, $db, $userId
            );
            if ($initialPrice['amount_original'] > 0) {
                wallos_record_subscription_payment(
                    $db, $userId, (int) $subscriptionId, $startDate, $startDate,
                    $initialPrice['amount_original'], $initialPrice['currency_id'], (int) $paymentMethodId
                );
            }
        }
    }

    wallos_save_subscription_relations($db, $subscriptionId, $payerIds, $categoryIds);

    if (!empty($removeUploadedImageIds)) {
        $imagesPendingFileDeletion = wallos_get_uploaded_images_by_ids($db, $removeUploadedImageIds, $userId, $subscriptionId);
        if (!empty($imagesPendingFileDeletion)) {
            $deleteStmt = $db->prepare('DELETE FROM subscription_uploaded_images WHERE id = :id AND user_id = :user_id AND subscription_id = :subscription_id');
            foreach ($imagesPendingFileDeletion as $imageRow) {
                $deleteStmt->bindValue(':id', (int) $imageRow['id'], SQLITE3_INTEGER);
                $deleteStmt->bindValue(':user_id', $userId, SQLITE3_INTEGER);
                $deleteStmt->bindValue(':subscription_id', $subscriptionId, SQLITE3_INTEGER);
                $deleteStmt->execute();
            }
        }
    }

    if (!empty($imageSortPlan['existing'])) {
        $existingSortUpdateStmt = $db->prepare('UPDATE subscription_uploaded_images SET sort_order = :sort_order WHERE id = :id AND user_id = :user_id AND subscription_id = :subscription_id');
        foreach ($imageSortPlan['existing'] as $imageId => $sortOrder) {
            $existingSortUpdateStmt->bindValue(':sort_order', (int) $sortOrder, SQLITE3_INTEGER);
            $existingSortUpdateStmt->bindValue(':id', (int) $imageId, SQLITE3_INTEGER);
            $existingSortUpdateStmt->bindValue(':user_id', $userId, SQLITE3_INTEGER);
            $existingSortUpdateStmt->bindValue(':subscription_id', $subscriptionId, SQLITE3_INTEGER);
            $existingSortUpdateStmt->execute();
        }
    }

    if ($uploadedFileCount > 0) {
        $storedUploadedImages = wallos_store_subscription_uploaded_images(
            $db,
            $_FILES['detail_images'],
            $name,
            $currentUser['username'] ?? ('user-' . $userId),
            $userId,
            $subscriptionId,
            $compressDetailImages,
            __DIR__ . '/../../',
            $mediaPolicy,
            $i18n,
            $imageSortPlan['new']
        );
    }

    wallos_replace_subscription_price_rules($db, $subscriptionId, $userId, $subscriptionPriceRules);

    $db->exec('COMMIT');
    $subscriptionTransactionStarted = false;

    foreach ($imagesPendingFileDeletion as $imageRow) {
        wallos_delete_subscription_image_related_files(__DIR__ . '/../../', $imageRow);
    }

    $success['status'] = "Success";
    $text = $isEdit ? "updated" : "added";
    $success['message'] = translate('subscription_' . $text . '_successfuly', $i18n);
    if ($logoError !== "") {
        $success['logo_warning'] = $logoError;
    }
    header('Content-Type: application/json');
    echo json_encode($success);
    exit();
} catch (Throwable $throwable) {
    if ($subscriptionTransactionStarted) $db->exec('ROLLBACK');

    foreach ($storedUploadedImages as $storedImage) {
        wallos_delete_subscription_image_related_files(__DIR__ . '/../../', $storedImage);
    }

    foreach ($createdLogoFiles as $createdLogoFile) {
        if (is_file($createdLogoFile)) {
            @unlink($createdLogoFile);
        }
    }

    wallos_database_emit_busy_response_if_needed($i18n, $throwable, $db ?? null);
    subscription_error_response($throwable->getMessage());
}
$db->close();
?>
