let calendarModalTrigger = null;
function nextMonth(currentMonth, currentYear) {
  let nextMonth = currentMonth + 1;
  let nextYear = currentYear;
  if (nextMonth > 12) {
    nextMonth = 1;
    nextYear += 1;
  }
  window.location.href = `calendar.php?month=${nextMonth}&year=${nextYear}`;
}

function prevMonth(currentMonth, currentYear) {
  let prevMonth = currentMonth - 1;
  let prevYear = currentYear;
  if (prevMonth < 1) {
    prevMonth = 12;
    prevYear -= 1;
  }
  window.location.href = `calendar.php?month=${prevMonth}&year=${prevYear}`;
}

function currentMoth() {
    window.location.href = `calendar.php`;
}

function syncCalendarJumpControls(shouldNavigate = false) {
  if (shouldNavigate) goToCalendarDate();
}

function goToCalendarDate() {
  const yearSelect = document.getElementById('calendarYearSelect');
  const monthSelect = document.getElementById('calendarMonthSelect');

  if (!yearSelect || !monthSelect) {
    return;
  }

  const selectedYear = Number(yearSelect.value || new Date().getFullYear());
  const selectedMonth = Number(monthSelect.value || new Date().getMonth() + 1);
  window.location.href = `calendar.php?month=${selectedMonth}&year=${selectedYear}`;
}

function closeSubscriptionModal() {
    const modal = document.getElementById('subscriptionModal');
    modal.classList.remove('is-open');
    if (calendarModalTrigger?.isConnected) calendarModalTrigger.focus({ preventScroll: true });
}

let calendarRequest = 0;
function calendarText(value) {
  const decoded = decodeHtmlEntities(String(value ?? ''));
  const span = document.createElement('span');
  span.textContent = decoded;
  return span.innerHTML.replaceAll('"', '&quot;').replaceAll("'", '&#39;');
}

function openSubscriptionModal(subscriptionId, selectedDay) {
    const request = ++calendarRequest;
    calendarModalTrigger = document.activeElement;
    const modal = document.getElementById('subscriptionModal');
    const modalContent = document.getElementById('subscriptionModalContent');

    modalContent.innerHTML = '';

    window.WallosApi.postJson('endpoints/subscription/getcalendar.php', { id: subscriptionId }, {
        fallbackErrorMessage: translate('error')
      })
      .then(data => {
        if (request !== calendarRequest) return;
        if (data.success && data.data) {
          const subscription = window.WallosScreenshotPrivacy?.sanitizeSubscription?.(data.data, "calendar") || data.data;
          const view = { ...subscription };
          for (const key of ['name', 'category', 'payer_user', 'payment_method', 'currency', 'price']) {
            view[key] = calendarText(subscription[key]);
          }
          const subscriptionLogo = window.WallosScreenshotPrivacy?.isEnabled?.()
            ? window.WallosScreenshotPrivacy.fakeIcon(`subscription:${subscription.id}`)
            : (subscription.logo ? `images/uploads/logos/${encodeURIComponent(subscription.logo)}` : "");
          const html = `
            <div class="modal-header">
                <h3>${view.name}</h3>
                <button type="button" class="close-modal" aria-label="${translate('close')}" onclick="closeSubscriptionModal()"><i class="fa-solid fa-xmark" aria-hidden="true"></i></button>
            </div>
            <div class="modal-body">
                ${subscriptionLogo ? `<div class="subscription-logo">
                <img src="${subscriptionLogo}" alt="${view.name}">
                </div>` : ''}
                <div class="subscription-info">
                ${subscription.price ? `<p><strong>${translate('price')}:</strong> ${view.currency}${view.price}</p>` : ''}
                ${subscription.category ? `<p><strong>${translate('category')}:</strong> ${view.category}</p>` : ''}
                ${subscription.payer_user ? `<p><strong>${translate('paid_by')}:</strong> ${view.payer_user}</p>` : ''}
                ${subscription.payment_method ? `<p><strong>${translate('payment_method')}:</strong> ${view.payment_method}</p>` : ''}
                ${subscription.notes_html ? `<div class="calendar-subscription-notes"><strong>${translate('notes')}:</strong><div class="subscription-markdown">${subscription.notes_html}</div></div>` : ''}
                </div>
            </div>
            <div class="paid-actions" id="calendar-paid-actions"></div>
            <div class="modal-footer">
                <button class="button tiny" data-subscription-action="export-subscription-calendar"
                  onclick="exportCalendar(${subscription.id})">${translate('export')}</button>
            </div>`;
          modalContent.innerHTML = html;
          window.WallosPaid?.mount(modalContent.querySelector('#calendar-paid-actions'), subscription, selectedDay);
          modal.classList.add('is-open');
          modalContent.querySelector('.close-modal')?.focus({ preventScroll: true });
        } else {
          console.error(data.message);
        }
      })
      .catch(error => {
        if (window.WallosApi?.isSessionFailureError?.(error)) {
          window.dispatchEvent(new CustomEvent("wallos:session-expired"));
          return;
        }

        console.error('Error:', error);
      });
}

function decodeHtmlEntities(str) {
  const txt = document.createElement('textarea');
  txt.innerHTML = str;
  return txt.value;
}

function exportCalendar(subscriptionId) {
  window.WallosApi.postJson('endpoints/subscription/exportcalendar.php', { id: subscriptionId }, {
    fallbackErrorMessage: translate("error"),
  })
  .then(data => {
    if (data.success && data.ics) {
      const blob = new Blob([data.ics], {type: 'text/calendar'});
      const url = window.URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      // Use the subscription name for the file name, replacing any characters that are invalid in file names
      a.download = `${decodeHtmlEntities(data.name).replace(/[\/\\:*?"<>|]/g, '_').toLowerCase()}.ics`;
      document.body.appendChild(a);
      a.click();
      window.URL.revokeObjectURL(url);
    } else {
      showErrorMessage(data.message);
    }
  })
  .catch(error => {
    if (window.WallosApi?.isSessionFailureError?.(error)) {
      window.dispatchEvent(new CustomEvent("wallos:session-expired"));
      return;
    }

    console.error('Error:', error);
  });
}

function showExportPopup() {
  const panel = document.getElementById('subscriptions_calendar');
  if (!panel) return;
  panel.classList.add('is-open');
  panel.querySelector('[data-action="rotate"]').focus();
}

function closePopup() {
  const panel = document.getElementById('subscriptions_calendar');
  if (!panel) return;
  panel.classList.remove('is-open');
  panel.querySelector('.calendar-link-output').hidden = true;
  panel.querySelector('#iCalendarUrl').value = '';
  document.querySelector('.export-ical')?.focus();
}

document.querySelector('#subscriptions_calendar .calendar-link-actions')?.addEventListener('click', async event => {
  const button = event.target.closest('button[data-action]');
  if (!button || button.disabled) return;
  const panel = event.currentTarget.closest('#subscriptions_calendar');
  const revoke = panel.querySelector('[data-action="revoke"]');
  if (!revoke.hidden && !window.confirm(panel.dataset.confirm)) return;
  const buttons = panel.querySelectorAll('button[data-action]');
  buttons.forEach(item => { item.disabled = true; });
  try {
    const data = await wallosPostForm('endpoints/user/calendar_token.php', {action: button.dataset.action});
    if (!data.success) throw new Error(data.message || translate('unknown_error'));
    const active = Boolean(data.token);
    panel.querySelector('[data-create]').hidden = active;
    panel.querySelector('[data-replace]').hidden = !active;
    revoke.hidden = !active;
    const field = panel.querySelector('#iCalendarUrl');
    field.value = '';
    if (active && panel.classList.contains('is-open')) {
      const feed = new URL('api/subscriptions/get_ical_feed.php', window.location.href);
      feed.searchParams.set('token', data.token);
      field.value = feed.href;
    }
    panel.querySelector('.calendar-link-output').hidden = !field.value;
    if (field.value) field.select();
    else if (!active) showSuccessMessage(translate('success'));
  } catch (error) {
    showErrorMessage(error.message || translate('unknown_error'));
  } finally {
    buttons.forEach(item => { item.disabled = false; });
  }
});

function copyToClipboard() {
  const urlField = document.getElementById('iCalendarUrl');
  urlField.select();
  urlField.setSelectionRange(0, 99999); // For mobile devices
  navigator.clipboard.writeText(urlField.value)
      .then(() => {
          showSuccessMessage(translate('copied_to_clipboard'));
      })
      .catch(() => {
          showErrorMessage(translate('unknown_error'));
      });
}

document.addEventListener('DOMContentLoaded', function () {
  syncCalendarJumpControls(false);
});

// Calendar tiles retain full details and keyboard access when names are clamped.
document.querySelector('.calendar-body')?.addEventListener('keydown', (event) => {
  const tile = event.target.closest('.calendar-subscription-title[data-subscription-id]');
  if (!tile || !['Enter', ' '].includes(event.key)) return;
  event.preventDefault();
  openSubscriptionModal(Number(tile.dataset.subscriptionId), tile.dataset.occurrence);
});

document.addEventListener('keydown', (event) => {
  if (event.key === 'Escape' && document.getElementById('subscriptions_calendar')?.classList.contains('is-open')) closePopup();
  if (event.key === 'Escape' && document.getElementById('subscriptionModal')?.classList.contains('is-open')) closeSubscriptionModal();
});
