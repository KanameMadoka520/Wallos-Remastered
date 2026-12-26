<?php
error_reporting(E_ERROR | E_PARSE);
require_once '../../includes/connect_endpoint.php';
require_once '../../includes/inputvalidation.php';
require_once '../../includes/getsettings.php';
require_once '../../includes/ssrf_helper.php';
require_once '../../includes/validate_endpoint.php';

if (!file_exists('../../images/uploads/logos')) {
    mkdir('../../images/uploads/logos', 0777, true);
    mkdir('../../images/uploads/logos/avatars', 0777, true);
}

function emitPaymentAddJsonError($i18n, $message, $statusCode = 400)
{
    http_response_code((int) $statusCode);
    header('Content-Type: application/json; charset=UTF-8');
    echo json_encode([
        'success' => false,
        'message' => (string) $message,
    ], JSON_UNESCAPED_UNICODE | JSON_UNESCAPED_SLASHES);
    exit;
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
    $allowedExtensions = ['png', 'jpg', 'jpeg', 'gif', 'jtif', 'webp'];
    return in_array($fileExtension, $allowedExtensions);
}

function normalizePaymentLogoRedirectUrl($currentUrl, $locationHeader)
{
    $locationHeader = trim((string) $locationHeader);
    if ($locationHeader === '') {
        return '';
    }

    if (preg_match('/^https?:\/\//i', $locationHeader)) {
        return $locationHeader;
    }

    $currentUrlParts = parse_url($currentUrl);
    if (!is_array($currentUrlParts) || empty($currentUrlParts['scheme']) || empty($currentUrlParts['host'])) {
        return '';
    }

    $scheme = $currentUrlParts['scheme'];
    $host = $currentUrlParts['host'];
    $port = isset($currentUrlParts['port']) ? ':' . $currentUrlParts['port'] : '';

    if (strpos($locationHeader, '//') === 0) {
        return $scheme . ':' . $locationHeader;
    }

    if (strpos($locationHeader, '/') === 0) {
        return $scheme . '://' . $host . $port . $locationHeader;
    }

    $basePath = $currentUrlParts['path'] ?? '/';
    $directory = rtrim(str_replace('\\', '/', dirname($basePath)), '/');
    if ($directory === '.') {
        $directory = '';
    }

    return $scheme . '://' . $host . $port . $directory . '/' . ltrim($locationHeader, '/');
}

function getLogoFromUrl($url, $uploadDir, $name, $i18n, $settings)
{
    $maxRedirects = 3;
    $currentUrl = $url;

    for ($redirectIndex = 0; $redirectIndex <= $maxRedirects; $redirectIndex++) {
        if (!filter_var($currentUrl, FILTER_VALIDATE_URL) || !preg_match('/^https?:\/\//i', $currentUrl)) {
            emitPaymentAddJsonError($i18n, 'Invalid URL format.');
        }

        $urlParts = parse_url($currentUrl);
        if (!is_array($urlParts) || empty($urlParts['host']) || empty($urlParts['scheme'])) {
            emitPaymentAddJsonError($i18n, 'Invalid URL format.');
        }

        $host = (string) $urlParts['host'];
        $port = isset($urlParts['port']) ? (int) $urlParts['port'] : ($urlParts['scheme'] === 'https' ? 443 : 80);
        $ip = gethostbyname($host);
        if (filter_var($ip, FILTER_VALIDATE_IP, FILTER_FLAG_NO_PRIV_RANGE | FILTER_FLAG_NO_RES_RANGE) === false || is_cgnat_ip($ip)) {
            emitPaymentAddJsonError($i18n, 'Invalid IP Address.');
        }

        $ch = curl_init($currentUrl);
        curl_setopt($ch, CURLOPT_RETURNTRANSFER, true);
        curl_setopt($ch, CURLOPT_TIMEOUT, 5);
        curl_setopt($ch, CURLOPT_FOLLOWLOCATION, false);
        curl_setopt($ch, CURLOPT_MAXREDIRS, 0);
        curl_setopt($ch, CURLOPT_HEADER, true);
        if (defined('CURLOPT_PROTOCOLS') && defined('CURLPROTO_HTTP') && defined('CURLPROTO_HTTPS')) {
            curl_setopt($ch, CURLOPT_PROTOCOLS, CURLPROTO_HTTP | CURLPROTO_HTTPS);
        }
        if (defined('CURLOPT_REDIR_PROTOCOLS') && defined('CURLPROTO_HTTP') && defined('CURLPROTO_HTTPS')) {
            curl_setopt($ch, CURLOPT_REDIR_PROTOCOLS, CURLPROTO_HTTP | CURLPROTO_HTTPS);
        }
        curl_setopt($ch, CURLOPT_RESOLVE, ["{$host}:{$port}:{$ip}"]);

        $response = wallos_http_exec($ch);
        $httpCode = (int) curl_getinfo($ch, CURLINFO_HTTP_CODE);
        $headerSize = (int) curl_getinfo($ch, CURLINFO_HEADER_SIZE);
        $curlError = curl_error($ch);

        if ($response === false) {
            curl_close($ch);
            emitPaymentAddJsonError($i18n, translate('error_fetching_image', $i18n) . ': ' . $curlError);
        }

        $responseHeaders = substr($response, 0, $headerSize);
        $responseBody = substr($response, $headerSize);
        curl_close($ch);

        if ($httpCode >= 300 && $httpCode < 400) {
            if (!preg_match('/^Location:\s*(.+)$/im', $responseHeaders, $matches)) {
                break;
            }

            $redirectTarget = normalizePaymentLogoRedirectUrl($currentUrl, $matches[1] ?? '');
            if ($redirectTarget === '') {
                break;
            }

            $currentUrl = $redirectTarget;
            continue;
        }

        if ($httpCode === 200 && $responseBody !== false && $responseBody !== '') {
            $timestamp = time();
            $fileName = $timestamp . '-payments-' . sanitizeFilename($name) . '.png';
            $uploadDir = '../../images/uploads/logos/';
            $uploadFile = $uploadDir . $fileName;

            if (saveLogo($responseBody, $uploadFile, $name, $settings)) {
                return ["success" => true, "filename" => $fileName];
            }
        }

        emitPaymentAddJsonError($i18n, translate('error_fetching_image', $i18n));
    }

    emitPaymentAddJsonError($i18n, translate('error_fetching_image', $i18n));
}


function saveLogo($imageData, $uploadFile, $name, $settings)
{
    $image = imagecreatefromstring($imageData);
    $removeBackground = isset($settings['removeBackground']) && $settings['removeBackground'] === 'true';
    if ($image !== false) {
        $tempFile = tempnam(sys_get_temp_dir(), 'logo');
        imagepng($image, $tempFile);
        imagedestroy($image);

        if (extension_loaded('imagick')) {
            $imagick = new Imagick($tempFile);
            if ($removeBackground) {
                $fuzz = Imagick::getQuantum() * 0.1; // 10%
                $imagick->transparentPaintImage("rgb(247, 247, 247)", 0, $fuzz, false);
            }
            $imagick->setImageFormat('png');
            $imagick->writeImage($uploadFile);

            $imagick->clear();
            $imagick->destroy();
        } else {
            // Alternative method if Imagick is not available
            $newImage = imagecreatefrompng($tempFile);
            if ($removeBackground) {
                imagealphablending($newImage, false);
                imagesavealpha($newImage, true);
                $transparent = imagecolorallocatealpha($newImage, 0, 0, 0, 127);
                imagefill($newImage, 0, 0, $transparent);  // Fill the entire image with transparency
                imagepng($newImage, $uploadFile);
                imagedestroy($newImage);
            }
            imagepng($newImage, $uploadFile);
            imagedestroy($newImage);
        }
        unlink($tempFile);

        return true;
    } else {
        return false;
    }
}

function resizeAndUploadLogo($uploadedFile, $uploadDir, $name)
{
    $targetWidth = 70;
    $targetHeight = 48;

    $timestamp = time();
    $originalFileName = $uploadedFile['name'];
    $fileExtension = pathinfo($originalFileName, PATHINFO_EXTENSION);
    $fileExtension = validateFileExtension($fileExtension) ? $fileExtension : 'png';
    $fileName = $timestamp . '-payments-' . sanitizeFilename($name) . '.' . $fileExtension;
    $uploadFile = $uploadDir . $fileName;

    if (move_uploaded_file($uploadedFile['tmp_name'], $uploadFile)) {
        $fileInfo = getimagesize($uploadFile);

        if ($fileInfo !== false) {
            $width = $fileInfo[0];
            $height = $fileInfo[1];

            // Load the image based on its format
            if ($fileExtension === 'png') {
                $image = imagecreatefrompng($uploadFile);
            } elseif ($fileExtension === 'jpg' || $fileExtension === 'jpeg') {
                $image = imagecreatefromjpeg($uploadFile);
            } elseif ($fileExtension === 'gif') {
                $image = imagecreatefromgif($uploadFile);
            } elseif ($fileExtension === 'webp') {
                $image = imagecreatefromwebp($uploadFile);
            } else {
                // Handle other image formats as needed
                return "";
            }

            // Enable alpha channel (transparency) for PNG images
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
                imagepng($resizedImage, $uploadFile);
            } elseif ($fileExtension === 'jpg' || $fileExtension === 'jpeg') {
                imagejpeg($resizedImage, $uploadFile);
            } elseif ($fileExtension === 'gif') {
                imagegif($resizedImage, $uploadFile);
            } elseif ($fileExtension === 'webp') {
                imagewebp($resizedImage, $uploadFile);
            } else {
                return "";
            }

            imagedestroy($image);
            imagedestroy($resizedImage);
            return $fileName;
        }
    }

    return "";
}

$enabled = 1;
$name = validate($_POST["paymentname"]);
$iconUrl = validate($_POST['icon-url']);

if ($name === "" || ($iconUrl === "" && empty($_FILES['paymenticon']['name']))) {
    $response = [
        "success" => false,
        "message" => translate('fill_all_fields', $i18n)
    ];
    echo json_encode($response);
    exit();
}


$icon = "";

if ($iconUrl !== "") {
    // getLogoFromUrl() reported failure as an array and success as a bare
    // string, and neither the caller nor the bind below looked. The array went
    // into the icon column, the insert failed, and this endpoint answered with
    // a plain-text error the page cannot read, so the user saw "Unknown
    // error, please try again" while the reason the helper had already worked
    // out was thrown away, and error_reporting above kept the warning out of
    // the log (closes #1185).
    //
    // Both subscription copies of this helper already answer
    // ['success' => bool, 'filename'|'message'] and are checked at the call
    // site; this is that shape.
    $result = getLogoFromUrl($iconUrl, '../../images/uploads/logos/', $name, $i18n, $settings);

    if (empty($result['success'])) {
        echo json_encode([
            "success" => false,
            "message" => $result['message'] ?? translate('error', $i18n)
        ]);
        exit();
    }

    $icon = $result['filename'];
} else {
    if (!empty($_FILES['paymenticon']['name'])) {
        $fileType = mime_content_type($_FILES['paymenticon']['tmp_name']);
        if (strpos($fileType, 'image') === false) {
            $response = [
                "success" => false,
                "message" => translate('fill_all_fields', $i18n)
            ];
            echo json_encode($response);
            exit();
        }
        $icon = resizeAndUploadLogo($_FILES['paymenticon'], '../../images/uploads/logos/', $name);
    }
}

if ($icon === "") {
    emitPaymentAddJsonError($i18n, translate('error', $i18n), 500);
}

// Get the maximum existing ID
$stmt = $db->prepare("SELECT MAX(id) as maxID FROM payment_methods");
$result = $stmt->execute();
$row = $result->fetchArray(SQLITE3_ASSOC);
$maxID = $row['maxID'];

// Ensure the new ID is greater than 31
$newID = max($maxID + 1, 32);

// Insert the new record with the new ID
$sql = "INSERT INTO payment_methods (id, name, icon, enabled, user_id) VALUES (:id, :name, :icon, :enabled, :userId)";
$stmt = $db->prepare($sql);

$stmt->bindParam(':id', $newID, SQLITE3_INTEGER);
$stmt->bindParam(':name', $name, SQLITE3_TEXT);
$stmt->bindParam(':icon', $icon, SQLITE3_TEXT);
$stmt->bindParam(':enabled', $enabled, SQLITE3_INTEGER);
$stmt->bindParam(':userId', $userId, SQLITE3_INTEGER);

if ($stmt->execute()) {
    $success['success'] = true;
    $success['message'] = translate('payment_method_added_successfuly', $i18n);
    $json = json_encode($success);
    header('Content-Type: application/json');
    echo $json;
    exit();
} else {
    emitPaymentAddJsonError($i18n, translate('error', $i18n) . ": " . $db->lastErrorMsg(), 500);
}

$db->close();

?>
