(() => {
  const hidden = () => window.WallosScreenshotPrivacy?.isEnabled?.();
  let pending = false;
  function mount(container, sub, selectedDay) {
    if (!container) return;
    container.replaceChildren();
    if (hidden() || Number(sub.inactive) || !sub.next_payment) return;
    const canUndo = sub.undo_payment_id && (!selectedDay || selectedDay === sub.undo_due_date);
    const canMark = !sub.due_paid && (!selectedDay || selectedDay === sub.next_payment);
    for (const [action, available, label] of [
      ['mark', canMark, 'paid_mark'], ['undo', canUndo, 'paid_undo'],
    ]) {
      if (!available) continue;
      const button = document.createElement('button');
      button.type = 'button';
      button.className = 'button secondary-button tiny';
      button.textContent = translate(label);
      Object.assign(button.dataset, {
        paidAction: action, subscriptionId: sub.id, expectedDueDate: sub.next_payment,
        paymentId: action === 'undo' ? sub.undo_payment_id : 0,
      });
      container.appendChild(button);
    }
  }

  function confirmQuote(quote) {
    return new Promise(resolve => {
      const undo = quote.action === 'undo';
      const dialog = document.createElement('dialog');
      dialog.className = 'paid-confirm';
      dialog.setAttribute('aria-labelledby', 'paid-title');
      const heading = document.createElement('h3');
      heading.id = 'paid-title';
      heading.textContent = translate(undo ? 'paid_undo' : 'paid_mark');
      const name = document.createElement('strong');
      name.textContent = quote.name;
      const details = document.createElement('p');
      details.textContent = [undo ? quote.next_payment : quote.due_date, quote.currency, quote.amount.toFixed(2)].join('  ·  ');
      const note = document.createElement('p');
      note.textContent = translate(undo ? 'paid_undo_hint' : 'paid_mark_hint');
      if (quote.due_date !== quote.next_payment) {
        const next = document.createElement('span');
        next.className = 'paid-next-payment';
        const date = document.createElement('time');
        date.dateTime = quote.next_payment;
        date.textContent = quote.next_payment;
        next.append(translate('next_payment') + ' ', date);
        note.append(next);
      }
      const actions = document.createElement('form');
      actions.method = 'dialog';
      for (const [value, text] of [['cancel', 'cancel'], ['confirm', undo ? 'paid_undo' : 'paid_mark']]) {
        const button = document.createElement('button');
        button.type = 'submit';
        button.value = value;
        button.textContent = translate(text);
        button.className = 'button thin' + (value === 'cancel' ? ' secondary-button' : '');
        actions.appendChild(button);
      }
      dialog.append(heading, name, details, note, actions);
      document.body.appendChild(dialog);
      dialog.addEventListener('close', () => {
        dialog.remove();
        resolve(dialog.returnValue === 'confirm');
      }, {once: true});
      dialog.showModal();
    });
  }

  document.addEventListener('click', async event => {
    const button = event.target.closest('[data-paid-action]');
    if (!button) return;
    event.preventDefault();
    event.stopPropagation();
    if (pending || hidden()) return;
    const body = {
      id: Number(button.dataset.subscriptionId),
      action: button.dataset.paidAction,
      expected_due_date: button.dataset.expectedDueDate,
      payment_id: Number(button.dataset.paymentId || 0),
    };
    const endpoint = 'endpoints/subscription/paid.php';
    pending = true;
    button.disabled = true;
    try {
      const preview = await wallosPostJson(endpoint, {...body, preview: true});
      if (!preview.success) return showErrorMessage(preview.message);
      if (!await confirmQuote(preview.quote) || hidden()) return;
      const result = await wallosPostJson(endpoint, {...body, version: preview.quote.version});
      if (!result.success) return showErrorMessage(result.message);
      if (button.closest('.subscription-container') && typeof fetchSubscriptions === 'function') {
        await fetchSubscriptions(result.id, event, 'renew');
        showSuccessMessage(result.message);
      } else {
        // Recompute dashboard totals and calendar forecasts after an explicit edit.
        window.location.reload();
      }
    } catch (error) {
      showErrorMessage(error.data?.message || error.message || translate('unknown_error'));
    } finally {
      pending = false;
      button.disabled = false;
    }
  }, true);
  window.WallosPaid = { mount };
})();
