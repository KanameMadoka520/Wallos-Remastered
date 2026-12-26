// Large lists keep their custom folder, filter and sort order while paging.
// Unpaged lists can keep searching locally without a round trip.
(function () {
  const bars = [...document.querySelectorAll('.card-pager')];
  const search = document.getElementById('search');
  const source = document.getElementById('subscription-card-range');
  const list = document.getElementById('subscriptions');
  let state = source ? JSON.parse(source.textContent) : {};
  let pending;
  let generation = 0;

  function update(pager) {
    if (!pager) return;
    state = pager;
    for (const bar of bars) {
      bar.hidden = !state.enabled;
      if (bar.hidden) continue;
      bar.querySelector('[data-card-range]').textContent = `${state.first}–${state.last} / ${state.total}`;
      bar.querySelector('[data-card-position]').textContent = `${state.current} / ${state.pages}`;
      bar.querySelector('.card-pager-controls').hidden = !state.paged;
      bar.querySelector('[data-card-nav="prev"]').disabled = state.current <= 1;
      bar.querySelector('[data-card-nav="next"]').disabled = state.current >= state.pages;
      const button = bar.querySelector('[data-card-nav="mode"]');
      button.textContent = state.paged ? button.dataset.expand : button.dataset.collapse;
    }
  }

  function cancel() {
    generation++;
    window.clearTimeout(pending);
    list?.removeAttribute('aria-busy');
  }

  async function navigate(cardPage, scroll) {
    const attempt = ++generation;
    list?.setAttribute('aria-busy', 'true');
    try {
      const result = await fetchSubscriptions(null, null, 'card-page', {cardPage});
      if (result?.applied && attempt === generation && scroll) {
        const first = bars[0];
        first.scrollIntoView({block: 'start'});
        first.querySelector('button:not(:disabled)')?.focus({preventScroll:true});
      }
    } catch (error) {
      if (attempt === generation) {
        showErrorMessage(normalizeSubscriptionRequestError(error, translate('error_reloading_subscription')));
      }
    } finally {
      if (attempt === generation) list?.removeAttribute('aria-busy');
    }
  }

  for (const bar of bars) {
    bar.addEventListener('click', event => {
      const action = event.target.closest('[data-card-nav]')?.dataset.cardNav;
      if (!action) return;
      window.clearTimeout(pending);
      if (action === 'mode') navigate(state.paged ? 'all' : 1, true);
      else navigate(state.current + (action === 'prev' ? -1 : 1), true);
    });
  }

  window.WallosCardPages = {
    paged: () => Boolean(state.paged),
    page(initiator, options) {
      if (initiator !== 'card-page') cancel();
      if (options.cardPage) return options.cardPage;
      if (state.enabled && !state.paged) return 'all';
      if (options.subscriptionPageFilter != null || ['filter','clearfilters','sort','add'].includes(initiator)) return 1;
      return state.current || 1;
    },
    update,
    search() {
      if (!state.paged || !search) return false;
      cancel();
      search.parentElement.classList.toggle('has-text', Boolean(search.value.trim()));
      list?.setAttribute('aria-busy','true');
      pending = window.setTimeout(() => navigate(1, false), 140);
      return true;
    },
  };
})();
