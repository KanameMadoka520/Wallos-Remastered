// The UI language is independent from the browser default. Legacy Wallos
// identifiers must be mapped to valid locales before passing them to Intl.
const wallosLocale = (() => {
    const language = globalThis.lang || globalThis.document?.documentElement?.lang || "en";
    if (language === "jp") return "ja";
    if (language === "sr_lat") return "sr-Latn";
    return language.replace(/_/g, "-");
})();

const wallosMissingTranslations = new Set();

function translate(key, fallback) {
    for (const catalog of [globalThis.i18n, globalThis.wallosI18nEnglish]) {
        if (catalog && Object.prototype.hasOwnProperty.call(catalog, key)) {
            const value = catalog[key];
            if (typeof value === "string" && value.trim()) return value;
        }
    }

    // Some callers insert labels into HTML. Never echo arbitrary data there.
    const safeKey = typeof key === "string" && /^[a-zA-Z0-9 _.-]{1,120}$/.test(key);
    if (safeKey && !wallosMissingTranslations.has(key)) {
        wallosMissingTranslations.add(key);
        console.warn("Wallos i18n: unknown key", key);
    }
    if (typeof fallback === "string") return fallback;
    return safeKey ? key.replace(/[_.-]+/g, " ").trim().replace(/^./, c => c.toUpperCase()) : "…";
}
