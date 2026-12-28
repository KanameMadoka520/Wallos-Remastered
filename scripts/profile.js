function profileRequestJson(url, options = {}) {
    return window.WallosApi.requestJson(url, {
        fallbackErrorMessage: options.fallbackErrorMessage || translate("unknown_error"),
        ...options,
    });
}

function profilePostJson(url, payload = {}, options = {}) {
    return window.WallosApi.postJson(url, payload, {
        fallbackErrorMessage: options.fallbackErrorMessage || translate("unknown_error"),
        ...options,
    });
}

function profileNormalizeError(error, fallbackMessage = null) {
    return window.WallosApi?.normalizeError?.(error, fallbackMessage || translate("unknown_error"))
        || fallbackMessage
        || translate("unknown_error");
}

document.addEventListener('DOMContentLoaded', function () {

    document.getElementById("userForm").addEventListener("submit", function (event) {
        event.preventDefault();
        const submitButton = document.getElementById("userSubmit");
        submitButton.disabled = true;

        const formData = new FormData(event.target);
        formData.append("action", "save");

        wallosFetch("endpoints/user/save_user.php", {
            method: "POST",
            headers: {
                "X-CSRF-Token": window.csrfToken,
            },
            body: formData,
        })
            .then(async (response) => {
                const rawResponse = await response.text();
                let data = null;

                try {
                    data = JSON.parse(rawResponse);
                } catch (error) {
                    throw new Error(rawResponse || translate("unknown_error"));
                }

                if (!response.ok) {
                    throw new Error(data.message || translate("unknown_error"));
                }

                return data;
            })
            .then(data => {
                if (data.success) {
                    document.getElementById("avatar").src = document.getElementById("avatarImg").src;
                    const newUsername = document.getElementById("username").value;
                    document.getElementById("user").textContent = newUsername;
                    document.getElementById("profile_pic").value = "";
                    document.getElementById("current-password").value = "";
                    showSuccessMessage(data.message);

                    if (data.reload) {
                        location.reload();
                    }
                } else {
                    showErrorMessage(data.message || translate("failed_save_user"));
                }
            })
            .catch(error => {
                console.error(error);
                showErrorMessage(error.message || translate("unknown_error"));
            })
            .finally(() => {
                submitButton.disabled = false;
            });
    });

});

function toggleAvatarSelect() {
    var avatarSelect = document.getElementById("avatarSelect");
    if (avatarSelect.classList.contains("is-open")) {
        avatarSelect.classList.remove("is-open");
    } else {
        avatarSelect.classList.add("is-open");
    }
}

function closeAvatarSelect() {
    var avatarSelect = document.getElementById("avatarSelect");
    avatarSelect.classList.remove("is-open");
}

document.querySelectorAll('.avatar-option').forEach((avatar) => {
    avatar.addEventListener("click", () => {
        changeAvatar(avatar.src);
        document.getElementById('avatarUser').value = avatar.getAttribute('data-src');
        closeAvatarSelect();
    })
});

function changeAvatar(src) {
    document.getElementById("avatarImg").src = src;
}

function successfulUpload(field, msg) {
    var reader = new FileReader();

    if (field.files.length === 0) {
        return;
    }

    if (!['image/jpeg', 'image/png', 'image/gif', 'image/jtif', 'image/webp'].includes(field.files[0]['type'])) {
        showErrorMessage(msg);
        return;
    }

    reader.onload = function () {
        changeAvatar(reader.result);
    };

    reader.readAsDataURL(field.files[0]);
    closeAvatarSelect();
}

function deleteAvatar(path) {
    profilePostJson('endpoints/user/delete_avatar.php', { avatar: path })
        .then(data => {
            if (data.success) {
                var avatarContainer = document.querySelector(`.avatar-container[data-src="${path}"]`);
                if (avatarContainer) {
                    avatarContainer.remove();
                }
                showSuccessMessage(data.message || translate("success"));
            } else {
                showErrorMessage(data.message || translate("error"));
            }
        })
        .catch((error) => {
            console.error('Error:', error);
            showErrorMessage(profileNormalizeError(error));
        });
}

function enableTotp() {
  const totpSecret = document.querySelector("#totp-secret");
  const totpSecretCode = document.querySelector("#totp-secret-code");
  const qrCode = document.getElementById("totp-qr-code");
  totpSecret.value = "";
  totpSecretCode.textContent = "";
  qrCode.innerHTML = "";

  profilePostJson("endpoints/user/enable_totp.php", { action: "generate" })
    .then(data => {
      if (data.success) {
        totpSecret.value = data.secret;
        totpSecretCode.textContent = data.secret;
        new QRCode(qrCode, data.qrCodeUrl);
        openTotpPopup();
      } else {
        showErrorMessage(data.message);
      }
    })
    .catch(error => {
      console.error(error);
      showErrorMessage(profileNormalizeError(error));
    });
}

function openTotpPopup() {
    const enableTotpButton = document.getElementById('enableTotp');
    enableTotpButton.disabled = true;

    const totpPopup = document.getElementById('totp-popup');
    totpPopup.classList.add('is-open');
}

function closeTotpPopup() {
    const enableTotpButton = document.getElementById('enableTotp');
    enableTotpButton.disabled = false;
    const totpPopup = document.getElementById('totp-popup');
    totpPopup.classList.remove('is-open');

    const totpBackupCodes = document.getElementById('totp-backup-codes');
    if (!totpBackupCodes.classList.contains('hide')) {
        location.reload();
    }
}

function submitTotp() {
    const totpCode = document.getElementById('totp').value;
    const totpSecret = document.getElementById('totp-secret').value;

    profilePostJson('endpoints/user/enable_totp.php', {
        totpCode: totpCode,
        totpSecret: totpSecret,
        action: 'verify',
    })
        .then(data => {
            if (data.success) {
                showSuccessMessage(data.message);
                const backupCodes = data.backupCodes;
                const backupCodesList = document.getElementById('backup-codes');
                backupCodesList.innerHTML = '';
                backupCodes.forEach(code => {
                    const li = document.createElement('li');
                    li.textContent = code;
                    backupCodesList.appendChild(li);
                });

                const totpSetup = document.getElementById('totp-setup');
                const totpBackupCodes = document.getElementById('totp-backup-codes');

                totpSetup.classList.add('hide');
                totpBackupCodes.classList.remove('hide');
            } else {
                showErrorMessage(data.message);
            }
        })
        .catch(error => {
            showErrorMessage(profileNormalizeError(error));
            console.log(error);
        });
}

function copyBackupCodes() {
    const backupCodes = document.querySelectorAll('#backup-codes li');
    const codes = Array.from(backupCodes).map(code => code.textContent).join('\n');

    navigator.clipboard.writeText(codes)
        .then(() => {
            showSuccessMessage(translate('copied_to_clipboard'));
        })
        .catch(() => {
            showErrorMessage(translate('unknown_error'));
        });
}

function downloadBackupCodes() {
    const backupCodes = document.querySelectorAll('#backup-codes li');
    const codes = Array.from(backupCodes).map(code => code.textContent).join('\n');
    const element = document.createElement('a');

    element.setAttribute('href', 'data:text/plain;charset=utf-8,' + encodeURIComponent(codes));
    element.setAttribute('download', 'wallos-backup-codes.txt');
    element.style.display = 'none';
    document.body.appendChild(element);

    element.click();

    document.body.removeChild(element);
}

function closeTotpDisablePopup() {
    const totpPopup = document.getElementById('totp-disable-popup');
    totpPopup.classList.remove('is-open');
}

function disableTotp() {
    const totpPopup = document.getElementById('totp-disable-popup');
    totpPopup.classList.add('is-open');
}

function submitDisableTotp() {
    const totpCode = document.getElementById('totp-disable').value;

    profilePostJson('endpoints/user/disable_totp.php', { totpCode: totpCode })
        .then(data => {
            if (data.success) {
                showSuccessMessage(data.message);
                if (data.reload) {
                    location.reload();
                }
            } else {
                showErrorMessage(data.message);
            }
        })
        .catch(error => {
            showErrorMessage(profileNormalizeError(error));
        });
}

function confirmAccountIdentity() {
    const dialog = document.getElementById("account-confirm");
    if (!dialog || dialog.open) return Promise.resolve(null);
    const form = dialog.querySelector("form");
    const field = dialog.querySelector("#confirm-credential");
    form.reset();
    return new Promise(resolve => {
        let password = null;
        form.onsubmit = () => { password = field?.value || ""; };
        dialog.addEventListener("close", () => {
            form.reset();
            form.onsubmit = null;
            resolve(password);
        }, {once: true});
        dialog.showModal();
    });
}

async function regenerateApiKey(disable = false) {
  const credential = await confirmAccountIdentity();
  if (credential === null) return;
  const regenerateButton = document.getElementById("regenerateApiKey");
  regenerateButton.disabled = true;

  profilePostJson("endpoints/user/regenerateapikey.php", {current_password: credential, disable})
    .then(data => {
      regenerateButton.disabled = false;
      if (data.success) {
        const newApiKey = data.apiKey;
        document.getElementById("apikey").value = newApiKey;
        document.getElementById("disable-api-key").hidden = !newApiKey;
        document.getElementById("legacy-key-info")?.remove();
        document.querySelectorAll('#profile-devices .app-device').forEach(item => item.remove());
        document.querySelector('[data-empty-devices]')?.removeAttribute('hidden');
        showSuccessMessage(data.message);
      } else {
        showErrorMessage(data.message || translate("failed_regenerate_api_key"));
      }
    })
    .catch(error => {
      console.error(error);
      regenerateButton.disabled = false;
      showErrorMessage(profileNormalizeError(error));
    });
}


function exportAsJson() {
    profileRequestJson("endpoints/subscriptions/export.php", {
        includeCsrf: false,
    })
        .then(data => {
            if (data.success) {
                const subscriptions = JSON.stringify(data.subscriptions);
                const element = document.createElement('a');
                element.setAttribute('href', 'data:text/plain;charset=utf-8,' + encodeURIComponent(subscriptions));
                element.setAttribute('download', 'subscriptions.json');
                element.style.display = 'none';
                document.body.appendChild(element);
                element.click();
                document.body.removeChild(element);
            } else {
                showErrorMessage(data.message);
            }
        })
        .catch(error => {
            console.log(error);
            showErrorMessage(profileNormalizeError(error));
        });
}

function csvField(value) {
    let stringValue = String(value ?? '');
    // Preserve literal text when the exported file is opened in a spreadsheet.
    if (/^[\s\uFEFF]*[=+@\-]/u.test(stringValue)) stringValue = "'" + stringValue;
    // Notes can now be multi-paragraph Markdown, so a field with an embedded
    // newline is common, not an edge case - quote (RFC 4180) whenever a
    // comma, quote, or newline would otherwise corrupt the row structure.
    if (/[",\r\n]/.test(stringValue)) {
        return '"' + stringValue.replace(/"/g, '""') + '"';
    }
    return stringValue;
}

function exportAsCsv() {
    profileRequestJson("endpoints/subscriptions/export.php", {
        includeCsrf: false,
    })
        .then(data => {
            if (data.success) {
                const subscriptions = data.subscriptions;
                const header = Object.keys(subscriptions[0] || {}).map(csvField).join(',');
                const csv = subscriptions.map(subscription => Object.values(subscription).map(csvField).join(',')).join('\n');
                const csvWithHeader = header + '\n' + csv;
                const element = document.createElement('a');
                const file = URL.createObjectURL(new Blob(['\uFEFF', csvWithHeader], { type: 'text/csv;charset=utf-8' }));
                element.setAttribute('href', file);
                setTimeout(() => URL.revokeObjectURL(file), 60000);
                element.setAttribute('download', 'subscriptions.csv');
                element.style.display = 'none';
                document.body.appendChild(element);
                element.click();
                document.body.removeChild(element);
            } else {
                showErrorMessage(data.message);
            }
        })
        .catch(error => {
            showErrorMessage(profileNormalizeError(error));
        });
}

function exportUploadedImages() {
    const button = document.getElementById('export-uploaded-images');
    if (!button) {
        return;
    }

    button.disabled = true;

    wallosFetch('endpoints/user/export_uploaded_images.php', {
        method: 'POST',
        headers: {
            'X-CSRF-Token': window.csrfToken,
        },
    })
        .then(async (response) => {
            if (!response.ok) {
                const rawBody = await response.text();
                let payload = null;

                try {
                    payload = JSON.parse(rawBody);
                } catch (error) {
                    payload = null;
                }

                throw new Error(payload?.message || translate('unknown_error'));
            }

            const contentType = response.headers.get('content-type') || '';
            const contentDisposition = response.headers.get('content-disposition') || '';
            if (contentType.includes('application/json')) {
                const data = await response.json();
                throw new Error(data.message || translate('unknown_error'));
            }

            if (!contentType.includes('application/zip') && !/attachment/i.test(contentDisposition)) {
                throw new Error(translate('unknown_error'));
            }

            const blob = await response.blob();
            const downloadUrl = window.URL.createObjectURL(blob);
            const link = document.createElement('a');
            link.href = downloadUrl;
            link.download = 'subscription-images.zip';
            document.body.appendChild(link);
            link.click();
            document.body.removeChild(link);
            window.URL.revokeObjectURL(downloadUrl);
        })
        .catch((error) => {
            showErrorMessage(error.message || translate('unknown_error'));
        })
        .finally(() => {
            button.disabled = false;
        });
}

async function deleteAccount(userId) {
    if (!confirm(translate('delete_account_confirmation'))) {
        return;
    }

    if (!confirm(translate('this_will_delete_all_data'))) {
        return;
    }

    const credential = await confirmAccountIdentity();
    if (credential === null) return;
    profilePostJson('endpoints/settings/deleteaccount.php', { userId, current_password: credential }, {
        fallbackErrorMessage: translate('unknown_error'),
    })
        .then(data => {
            if (data.success) {
                window.location.href = 'logout.php';
            } else {
                showErrorMessage(data.message);
            }
        })
        .catch((error) => {
            showErrorMessage(profileNormalizeError(error));
        });
}


document.getElementById('export-data')?.addEventListener('click', async event => {
    const button = event.currentTarget;
    button.disabled = true;
    try {
        const response = await wallosFetch('endpoints/user/export_data.php', {
            method: 'POST',
            headers: { 'X-CSRF-Token': window.csrfToken, 'Content-Type': 'application/json' },
            body: JSON.stringify({ download: true }),
        });
        if (!response.ok || !response.headers.get('Content-Disposition')?.includes('attachment')) {
            throw new Error((await response.json()).message || translate('error'));
        }
        const file = URL.createObjectURL(await response.blob());
        const link = document.createElement('a');
        link.download = 'wallos-' + new Date().toISOString().slice(0, 10) + '.json';
        link.href = file;
        document.body.append(link);
        link.click();
        link.remove();
        setTimeout(() => URL.revokeObjectURL(file), 60000);
    } catch (error) {
        showErrorMessage(profileNormalizeError(error));
    } finally {
        button.disabled = false;
    }
});

const accountImport = document.getElementById('import-data');
const accountFile = document.getElementById('import-data-file');
accountImport?.addEventListener('click', () => accountFile.click());
accountFile?.addEventListener('change', async () => {
    const file = accountFile.files?.[0];
    accountFile.value = '';
    if (!file || accountImport.disabled) return;
    if (file.size > 112 * 1024 * 1024) {
        showErrorMessage(translate('import_data_too_large').replace('{limit}', '112 MiB'));
        return;
    }
    if (!window.confirm(accountFile.dataset.confirm)) return;
    const password = await confirmAccountIdentity();
    if (password === null) return;
    const form = new FormData();
    form.set('file', file);
    form.set('current_password', password);
    accountImport.disabled = true;
    try {
        const result = await window.WallosApi.postForm('endpoints/user/import_data.php', form);
        if (!result.success) throw new Error(result.message || translate('import_data_failed'));
        showSuccessMessage(result.message);
        setTimeout(() => location.reload(), 1200);
    } catch (error) {
        showErrorMessage(profileNormalizeError(error));
        accountImport.disabled = false;
    }
});

document.addEventListener('DOMContentLoaded', () => {
    document.getElementById('disable-api-key')?.addEventListener('click', () => regenerateApiKey(true));
    document.querySelectorAll('button[data-revoke-device]').forEach(button => {
        button.addEventListener('click', async () => {
            button.disabled = true;
            try {
                const result = await profilePostJson('endpoints/user/revoke_device.php', {id: Number(button.dataset.revokeDevice)});
                button.closest('.app-device').remove();
                if (!document.querySelector('[data-revoke-device]')) {
                    document.querySelector('[data-empty-devices]').hidden = false;
                }
                showSuccessMessage(result.message);
            } catch (error) {
                button.disabled = false;
                showErrorMessage(profileNormalizeError(error));
            }
        });
    });
});
