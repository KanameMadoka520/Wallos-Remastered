function setCookie(name, value, days) {
  var expires = "";
  if (days) {
    var date = new Date();
    date.setTime(date.getTime() + (days * 24 * 60 * 60 * 1000));
    expires = "; expires=" + date.toUTCString();
  }
  document.cookie = name + "=" + value + expires + "; path=/; SameSite=Lax";
}

function rgbStringToHex(rgbString) {
  const matches = String(rgbString || "").match(/\d+/g);
  if (!matches || matches.length < 3) {
    return "";
  }

  const parts = matches.slice(0, 3).map((value) => {
    const normalized = Math.max(0, Math.min(255, parseInt(value, 10) || 0));
    return normalized.toString(16).padStart(2, "0");
  });

  return `#${parts[0]}${parts[1]}${parts[2]}`.toUpperCase();
}

function updatePublicThemeColorMetaTag() {
  const themeColorMetaTag = document.querySelector('meta[name="theme-color"]');
  if (!themeColorMetaTag || !document.documentElement || !document.body) {
    return;
  }

  const computed = window.getComputedStyle(document.documentElement);
  const isDark = document.body.classList.contains('dark');
  const rgbSource = isDark
    ? computed.getPropertyValue('--header-background-color-rgb') || computed.getPropertyValue('--box-background-color-rgb')
    : computed.getPropertyValue('--main-color-rgb') || computed.getPropertyValue('--header-background-color-rgb');
  const resolvedColor = rgbStringToHex(rgbSource);

  if (resolvedColor) {
    themeColorMetaTag.setAttribute('content', resolvedColor);
  }
}

// A language change reloads this form. Keep a single-use draft in this tab
// only. Credentials and invitation tokens are deliberately outside the list.
const registrationDraft = "wallos.registration.language";
const registrationFields = ["username", "firstname", "lastname", "email", "currency"];

function storeFormFields(language) {
  const values = {};
  for (const id of registrationFields) {
    const field = document.getElementById(id);
    if (field) values[id] = field.value;
  }
  try {
    sessionStorage.setItem(registrationDraft, JSON.stringify({language, saved: Date.now(), values}));
  } catch {
    // Switching language still works when browser storage is disabled.
  }
}

function restoreFormFields() {
  let draft;
  try {
    const raw = sessionStorage.getItem(registrationDraft);
    if (!raw) return;
    sessionStorage.removeItem(registrationDraft);
    draft = JSON.parse(raw);
  } catch {
    return;
  }
  const target = new URL(window.location.href).searchParams.get("set_language");
  if (!target || draft?.language !== target ||
      document.getElementById("public-page-language")?.value !== target ||
      !Number.isFinite(draft.saved) || draft.saved > Date.now() || Date.now() - draft.saved > 60000) return;

  for (const id of registrationFields) {
    const field = document.getElementById(id);
    const value = draft.values?.[id];
    if (!field || typeof value !== "string") continue;
    if (id === "currency" && !Array.from(field.options).some(option => option.value === value)) continue;
    field.value = value;
  }
}

function changeLanguage(selectedLanguage) {
  storeFormFields(selectedLanguage);
  const url = new URL(window.location.href);
  url.searchParams.set("set_language", selectedLanguage);
  window.location.href = url.toString();
}

window.changeLanguage = changeLanguage;

function syncRegistrationLanguageInput() {
  var languageInput = document.getElementById('registration-language');
  var pageLanguageSelect = document.getElementById('public-page-language');

  if (languageInput && pageLanguageSelect) {
    languageInput.value = pageLanguageSelect.value;
  }
}

function cleanupLanguageQueryParam() {
  const url = new URL(window.location.href);
  if (!url.searchParams.has('set_language')) {
    return;
  }

  url.searchParams.delete('set_language');
  window.history.replaceState({}, document.title, url.toString());
}

function registrationTranslate(key, fallback) {
  if (typeof window.translate === "function") {
    const translated = window.translate(key);
    if (translated && translated !== "[Translation Missing]") {
      return translated;
    }
  }

  return fallback || key;
}

function showErrorMessage(message) {
  const toast = document.querySelector(".toast#errorToast");
  const closeIcon = document.querySelector(".close-error");
  const errorMessage = document.querySelector(".errorMessage");
  const progress = document.querySelector(".progress.error");
  if (!toast || !closeIcon || !errorMessage || !progress) {
    return;
  }

  if (toast._hideTimer) {
    clearTimeout(toast._hideTimer);
  }
  if (toast._progressTimer) {
    clearTimeout(toast._progressTimer);
  }

  errorMessage.textContent = message;
  toast.classList.add("active");
  progress.classList.add("active");
  toast._hideTimer = setTimeout(() => {
    toast.classList.remove("active");
  }, 5000);

  toast._progressTimer = setTimeout(() => {
    progress.classList.remove("active");
  }, 5300);

  closeIcon.onclick = () => {
    toast.classList.remove("active");

    setTimeout(() => {
      progress.classList.remove("active");
    }, 300);

    clearTimeout(toast._hideTimer);
    clearTimeout(toast._progressTimer);
    toast._hideTimer = null;
    toast._progressTimer = null;
  };
}

function showSuccessMessage(message) {
  const toast = document.querySelector(".toast#successToast");
  const closeIcon = document.querySelector(".close-success");
  const successMessage = document.querySelector(".successMessage");
  const progress = document.querySelector(".progress.success");
  if (!toast || !closeIcon || !successMessage || !progress) {
    return;
  }

  if (toast._hideTimer) {
    clearTimeout(toast._hideTimer);
  }
  if (toast._progressTimer) {
    clearTimeout(toast._progressTimer);
  }

  successMessage.textContent = message;
  toast.classList.add("active");
  progress.classList.add("active");
  toast._hideTimer = setTimeout(() => {
    toast.classList.remove("active");
  }, 5000);

  toast._progressTimer = setTimeout(() => {
    progress.classList.remove("active");
  }, 5300);

  closeIcon.onclick = () => {
    toast.classList.remove("active");

    setTimeout(() => {
      progress.classList.remove("active");
    }, 300);

    clearTimeout(toast._hideTimer);
    clearTimeout(toast._progressTimer);
    toast._hideTimer = null;
    toast._progressTimer = null;
  };
}


function openRestoreDBFileSelect() {
  document.getElementById('restoreDBFile').click();
};

function restoreDB() {
  const input = document.getElementById('restoreDBFile');
  const file = input.files[0];

  if (!file) {
    console.error('No file selected');
    return;
  }

  const formData = new FormData();
  formData.append('file', file);
  formData.append('setup_token', document.getElementById('setupToken')?.value || '');

  if (!window.WallosApi || typeof window.WallosApi.postForm !== 'function') {
    showErrorMessage(registrationTranslate('unknown_error', 'Unknown error, please try again.'));
    return;
  }

  window.WallosApi.postForm('endpoints/db/import.php', formData, {
    includeCsrf: false,
    fallbackErrorMessage: registrationTranslate('unknown_error', 'Unknown error, please try again.'),
  })
    .then(data => {
      if (data.success) {
        showSuccessMessage(data.message);
        // The import endpoint migrates the restored database before returning.
        // Give the success toast a moment to render before leaving the page.
        setTimeout(() => {
          window.location.href = 'logout.php';
        }, 1500);
      } else {
        showErrorMessage(data.message || registrationTranslate('unknown_error', 'Unknown error, please try again.'));
      }
    })
    .catch(error => showErrorMessage(error?.message || registrationTranslate('unknown_error', 'Unknown error, please try again.')));
}

function checkThemeNeedsUpdate() {
  if (window.update_theme_settings) {
    const prefersDarkMode = window.matchMedia('(prefers-color-scheme: dark)').matches;
    const themePreference = prefersDarkMode ? 'dark' : 'light';
    const darkThemeCss = document.querySelector("#dark-theme");
    darkThemeCss.disabled = themePreference === 'light';
    const existingClasses = document.body.className.split(' ').filter(cls => cls && cls !== 'dark' && cls !== 'light');
    document.body.className = [...existingClasses, themePreference].join(' ');
    document.cookie = `inUseTheme=${themePreference}; expires=Fri, 31 Dec 9999 23:59:59 GMT; path=/; SameSite=Lax`;
  }

  updatePublicThemeColorMetaTag();
}

function enableGoToLoginButton() {
  const goToLoginButton = document.getElementById('goToLoginButton');
  if (goToLoginButton) {
    goToLoginButton.addEventListener('click', function () {
      window.location.href = 'login.php';
    });
  }
}

window.onload = function () {
  restoreFormFields();
  cleanupLanguageQueryParam();
  checkThemeNeedsUpdate();
  enableGoToLoginButton();
  syncRegistrationLanguageInput();

  var pageLanguageSelect = document.getElementById('public-page-language');
  if (pageLanguageSelect) {
    pageLanguageSelect.addEventListener('change', function () {
      changeLanguage(this.value);
    });
  }
};
