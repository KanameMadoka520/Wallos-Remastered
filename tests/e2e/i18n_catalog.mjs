// Check references, not just the entries that made it into the English dictionary.
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { runInNewContext } from 'node:vm';
import { fileURLToPath } from 'node:url';

const root = new URL('../../', import.meta.url);
const read = file => readFileSync(new URL(file, root), 'utf8');
const json = file => JSON.parse(read(file));
const files = (dir, extension) => readdirSync(fileURLToPath(new URL(dir, root)))
  .filter(name => name.endsWith(extension)).map(name => dir + '/' + name);
const keys = value => Object.keys(value).sort();
const marker = /(?:Translation Missing|i18n String Missing)/i;
const slots = s => (s.match(/%(?:\d+\$)?[sdf]|\{[\w]+\}/g) || []).sort();

function compare(base, locale, where) {
  assert.deepEqual(keys(locale), keys(base), where + ' keys differ');
  for (const [k, value] of Object.entries(base)) {
    const label = where + '.' + k;
    const translation = locale[k];
    if (typeof value !== 'string') {
      compare(value, translation, label);
      continue;
    }
    assert.equal(typeof translation, 'string', label);
    if (k === 'title' && where.endsWith('.transition') && !value) continue; // filled from page title
    assert(translation.trim() && !marker.test(translation), label + ' has no translation');
    assert.deepEqual(slots(translation), slots(value), label + ' placeholders differ');
  }
}

function loadClient(lang, context = {}) {
  // Load without English first to ensure fallback cannot conceal a missing local key.
  runInNewContext(read('scripts/i18n/' + lang + '.js'), context);
  return context.i18n;
}

const server = json('core/i18n/en.json');
const client = loadClient('en');
const ui = json('core/ui.json');
const bulk = json('core/bulk.json');
for (const lang of ['en', 'zh_cn', 'zh_tw']) {
  compare(server, json('core/i18n/' + lang + '.json'), lang + '.server');
  compare(client, loadClient(lang), lang + '.client');
  compare(ui.en, ui[lang], lang + '.ui');
  compare(bulk.en, bulk[lang], lang + '.bulk');
}

// Match production ordering and check all supported language identifiers with Intl.
for (const lang of keys(json('core/i18n/languages.json'))) {
  const scope = { lang };
  if (lang !== 'en') loadClient(lang, scope);
  const local = lang === 'en' ? client : scope.i18n;
  const strings = json('core/i18n/' + lang + '.json');
  for (const key of ['cancel', 'import_data_failed']) {
    assert.equal(local[key], strings[key], lang + '.' + key);
  }
  assert.deepEqual(slots(local.import_data_too_large), ['{limit}'], lang + '.import_data_too_large');
  loadClient('en', scope);
  const locale = runInNewContext(read('scripts/i18n/getlang.js') + '\nwallosLocale', scope);
  assert.doesNotThrow(() => new Intl.DateTimeFormat(locale), lang);
  for (const k of keys(client)) assert(scope.translate(k)?.trim(), lang + '.' + k);
}

function checkSource(sources, pattern, required, catalog) {
  const found = new Set(required);
  for (const file of sources) {
    for (const match of read(file).matchAll(pattern)) found.add(match[2]);
  }
  const missing = [...found].filter(k => !Object.hasOwn(catalog, k));
  assert.deepEqual(missing, [], 'Untranslated keys referenced by ' + sources[0].split('/')[0]);
  return found.size;
}

const views = files('core/views', '.html');
const js = files('scripts', '.js');
const browserKeys = checkSource([...js, ...views],
  /\b(?:translate|adminTranslateWithFallback|translateWithFallback|translateFallback|detailsTranslate|registrationTranslate)\s*\(\s*(["'`])([\w .-]+)\1\s*[,)]/g, [
    // The following button and status names are selected at runtime.
    'cancel', 'paid_mark', 'paid_undo', 'paid_mark_hint', 'paid_undo_hint',
    'webpush_test', 'webpush_rename', 'webpush_revoke', 'webpush_test_accepted', 'success',
    'maintenance_action_success', 'maintenance_action_failed', 'subscription_image_audit_health_ok_detail',
    'subscription_image_audit_health_problem_detail', 'subscription_reorder_handle_title',
    'subscription_reorder_unavailable',
  ], client);
checkSource(['scripts/logo-catalog-search.js'], /\btext\(\s*(["'])([\w.-]+)\1/g, [], client);

const metrics = [
  'active_subscriptions', 'inactive_subscriptions', 'monthly_cost', 'yearly_cost', 'monthly_savings',
  'yearly_savings', 'average_monthly', 'most_expensive', 'cheapest_subscription', 'cost_per_day',
  'manual_renewals', 'heaviest_month', 'months_over_budget', 'vs_last_month', 'all_time_spend',
  'oldest_subscription', 'average_subscription_age', 'upcoming_cancellations', 'potential_monthly_savings',
  'potential_yearly_savings', 'amount_due', 'amount_due_this_period', 'actual_paid_this_month',
  'actual_paid_this_year', 'projected_yearly_spend', 'metric_explanation_actual_paid_total',
  'monthly_budget', 'yearly_budget', 'period_amount_needed',
  ...['monthly', 'yearly', 'period'].flatMap(prefix =>
    ['budget_used', 'budget_remaining', 'amount_over_budget'].map(k => prefix + '_' + k)),
];
const serverKeys = checkSource([...files('core/src', '.rs'), ...views],
  /(?:\btr\(\s*[^,()]{1,60},\s*|\.(?:t|tf|msg)\(\s*)(["'])([\w .-]+)\1\s*[,)]/g, [
    ...metrics.flatMap(key => [key, key + '_explanation_formula']),
    ...['days_until', 'overdue_days', 'forecast_days'].flatMap(key =>
      ['calendar_renewal_' + key, 'calendar_renewal_' + key + '_one']),
    'logos', 'payment_history', 'version', 'agent.key',
  ], server);
// Page::t and Page::tf return plain strings. Positional placeholders need Page::msg.
for (const file of files('core/src', '.rs')) {
  for (const [, key] of read(file).matchAll(/\.(?:t|tf)\(\s*"([^"]+)"/g)) {
    assert.doesNotMatch(server[key], /%(?:\d+\$)?[sdf]/, file + ' needs to interpolate ' + key);
  }
}
console.log('Catalogs OK (en, zh_cn, zh_tw) –', keys(server).length, 'server keys,',
  keys(client).length, 'browser keys,', serverKeys + browserKeys, 'checked references.');
