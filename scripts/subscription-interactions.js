(function () {
  let currentActions = null;
  let interactionsInitialized = false;

  function hasActiveFilters(activeFilters) {
    return activeFilters['categories'].length > 0
      || activeFilters['members'].length > 0
      || activeFilters['payments'].length > 0
      || activeFilters['state'] !== ""
      || activeFilters['renewalType'] !== ""
      || Boolean(activeFilters.paidStatus);
  }

  function searchSubscriptions(activeFilters, updateSubscriptionReorderState, scheduleSubscriptionMasonryLayout) {
    const searchInput = document.querySelector("#search");
    const searchContainer = searchInput.parentElement;
    const searchTerm = searchInput.value.trim().toLowerCase();

    if (searchTerm.length > 0) {
      searchContainer.classList.add("has-text");
    } else {
      searchContainer.classList.remove("has-text");
    }

    const subscriptions = document.querySelectorAll(".subscription");
    subscriptions.forEach(subscription => {
      const name = subscription.getAttribute('data-name').toLowerCase();
      if (!name.includes(searchTerm)) {
        subscription.parentElement.classList.add("hide");
      } else {
        subscription.parentElement.classList.remove("hide");
      }
    });

    updateSubscriptionReorderState?.();
    scheduleSubscriptionMasonryLayout?.();
  }

  function clearSearch(activeFilters, updateSubscriptionReorderState, scheduleSubscriptionMasonryLayout) {
    const searchInput = document.querySelector("#search");
    searchInput.value = "";
    searchSubscriptions(activeFilters, updateSubscriptionReorderState, scheduleSubscriptionMasonryLayout);
  }

  function closeSubMenus() {
    const subMenus = document.querySelectorAll('.filtermenu-submenu-content');
    subMenus.forEach(subMenu => {
      subMenu.classList.remove('is-open');
    });
  }

  function toggleSubMenu(subMenu) {
    const target = document.getElementById("filter-" + subMenu);
    if (!target) {
      return;
    }

    if (target.classList.contains("is-open")) {
      closeSubMenus();
    } else {
      closeSubMenus();
      target.classList.add("is-open");
    }
  }

  function clearFilters(activeFilters, fetchSubscriptions) {
    const searchInput = document.querySelector("#search");
    searchInput.value = "";
    activeFilters['categories'] = [];
    activeFilters['members'] = [];
    activeFilters['payments'] = [];
    activeFilters['state'] = "";
    activeFilters['renewalType'] = "";
    activeFilters.paidStatus = "";

    document.querySelectorAll('.filter-item').forEach(function (item) {
      item.classList.remove('selected');
    });
    document.querySelector('#clear-filters').classList.add('hide');
    fetchSubscriptions(null, null, "clearfilters");
  }

  function closeActions(restoreFocus = false) {
    const trigger = currentActions?.closest('.subscription-container')
      ?.querySelector('[data-subscription-action="expand-subscription-actions"]');
    document.querySelectorAll('.actions.is-open').forEach((actions) => {
      actions.classList.remove('is-open');
      const container = actions.closest('.subscription-container');
      container?.classList.remove('actions-menu-open');
      container?.querySelector('[data-subscription-action="expand-subscription-actions"]')
        ?.setAttribute('aria-expanded', 'false');
    });
    currentActions = null;
    if (restoreFocus && trigger?.isConnected) trigger.focus();
  }

  function expandActions(event, subscriptionId) {
    event.stopPropagation();
    event.preventDefault();
    const subscriptionDiv = document.querySelector(`.subscription[data-id="${subscriptionId}"]`);
    const actions = subscriptionDiv?.querySelector('.actions');
    const subscriptionContainer = subscriptionDiv?.closest('.subscription-container');

    if (!actions) {
      return;
    }

    const shouldOpen = !actions.classList.contains('is-open');
    closeActions();
    actions.classList.toggle('is-open', shouldOpen);
    if (subscriptionContainer) {
      subscriptionContainer.classList.toggle('actions-menu-open', shouldOpen);
      subscriptionContainer.querySelector('[data-subscription-action="expand-subscription-actions"]')
        ?.setAttribute('aria-expanded', String(shouldOpen));
    }

    currentActions = shouldOpen ? actions : null;
  }

  function bindFilterItems(activeFilters, fetchSubscriptions) {
    document.querySelectorAll('.filter-item').forEach(function (item) {
      if (item.dataset.filterBound === "1") {
        return;
      }

      item.dataset.filterBound = "1";
      item.addEventListener('click', function () {
        const searchInput = document.querySelector("#search");
        searchInput.value = "";

        if (this.hasAttribute('data-categoryid')) {
          const categoryId = this.getAttribute('data-categoryid');
          if (activeFilters['categories'].includes(categoryId)) {
            const categoryIndex = activeFilters['categories'].indexOf(categoryId);
            activeFilters['categories'].splice(categoryIndex, 1);
            this.classList.remove('selected');
          } else {
            activeFilters['categories'].push(categoryId);
            this.classList.add('selected');
          }
        } else if (this.hasAttribute('data-memberid')) {
          const memberId = this.getAttribute('data-memberid');
          if (activeFilters['members'].includes(memberId)) {
            const memberIndex = activeFilters['members'].indexOf(memberId);
            activeFilters['members'].splice(memberIndex, 1);
            this.classList.remove('selected');
          } else {
            activeFilters['members'].push(memberId);
            this.classList.add('selected');
          }
        } else if (this.hasAttribute('data-paymentid')) {
          const paymentId = this.getAttribute('data-paymentid');
          if (activeFilters['payments'].includes(paymentId)) {
            const paymentIndex = activeFilters['payments'].indexOf(paymentId);
            activeFilters['payments'].splice(paymentIndex, 1);
            this.classList.remove('selected');
          } else {
            activeFilters['payments'].push(paymentId);
            this.classList.add('selected');
          }
        } else if (this.hasAttribute('data-state')) {
          const state = this.getAttribute('data-state');
          if (activeFilters['state'] === state) {
            activeFilters['state'] = "";
            this.classList.remove('selected');
          } else {
            activeFilters['state'] = state;
            Array.from(this.parentNode.children).forEach(sibling => sibling.classList.remove('selected'));
            this.classList.add('selected');
          }
        } else if (this.hasAttribute('data-paidstatus')) {
          const value = this.dataset.paidstatus;
          activeFilters.paidStatus = activeFilters.paidStatus === value ? "" : value;
          for (const option of this.parentElement.querySelectorAll('[data-paidstatus]')) {
            option.classList.toggle('selected', activeFilters.paidStatus === option.dataset.paidstatus);
          }
        } else if (this.hasAttribute('data-renewaltype')) {
          const renewalType = this.getAttribute('data-renewaltype');
          if (activeFilters['renewalType'] === renewalType) {
            activeFilters['renewalType'] = "";
            this.classList.remove('selected');
          } else {
            activeFilters['renewalType'] = renewalType;
            Array.from(this.parentNode.children).forEach(sibling => sibling.classList.remove('selected'));
            this.classList.add('selected');
          }
        }

        if (hasActiveFilters(activeFilters)) {
          document.querySelector('#clear-filters').classList.remove('hide');
        } else {
          document.querySelector('#clear-filters').classList.add('hide');
        }

        fetchSubscriptions(null, null, "filter");
      });
    });
  }

  const swipeLists = new WeakSet();
  function setSwipeElements() {
    const list = document.getElementById('subscriptions');
    if (!list || swipeLists.has(list)) return;
    swipeLists.add(list);

    let drag = null;
    list.addEventListener('wallos:cards-replaced', () => {
      drag = null;
      currentActions = null;
    });
    if (!window.mobileNavigation) return;

    const shifted = new WeakSet();
    function finish(cancel) {
      if (!drag) return;
      if (drag.x === drag.start) { drag = null; return; }
      const { card, limit, x } = drag;
      const open = cancel ? shifted.has(card) : x < limit / 2;
      if (open) shifted.add(card); else shifted.delete(card);
      card.style.transition = 'transform 0.2s ease';
      card.style.transform = 'translateX(' + (open ? limit : 0) + 'px)';
      card.style.zIndex = '1';
      drag = null;
    }
    list.addEventListener('touchstart', event => {
      finish(true);
      const card = event.target.closest('.subscription[data-subscription-id]');
      if (!card || event.touches.length !== 1 || event.target.closest('.subscription-drag-handle')) return;
      const { clientX, clientY } = event.touches[0];
      const limit = card.parentElement.querySelector('.mobile-action-renew') ? -240 : -180;
      const start = shifted.has(card) ? limit : 0;
      drag = { card, clientX, clientY, limit, start, x: start };
    }, { passive: true });

    list.addEventListener('touchmove', event => {
      if (!drag || event.touches.length !== 1) return;
      const dx = event.touches[0].clientX - drag.clientX;
      const dy = event.touches[0].clientY - drag.clientY;
      if (Math.abs(dx) <= Math.abs(dy)) return;
      if (event.cancelable) event.preventDefault();
      drag.x = Math.min(0, Math.max(drag.limit, drag.start + dx));
      drag.card.style.transition = '';
      drag.card.style.transform = 'translateX(' + drag.x + 'px)';
    }, { passive: false });
    list.addEventListener('touchend', () => finish(false), { passive: true });
    list.addEventListener('touchcancel', () => finish(true), { passive: true });
  }

  function swipeHintAnimation() {
    if (window.mobileNavigation && window.matchMedia('(max-width: 768px)').matches) {
      const maxAnimations = 3;
      const cookieName = 'swipeHintCount';

      let count = parseInt(getCookie(cookieName)) || 0;
      if (count < maxAnimations) {
        const firstElement = document.querySelector('.subscription');
        if (firstElement) {
          firstElement.style.transition = 'transform 0.3s ease';
          firstElement.style.transform = 'translateX(-80px)';

          setTimeout(() => {
            firstElement.style.transform = 'translateX(0px)';
            firstElement.style.zIndex = '1';
          }, 600);
        }

        count++;
        document.cookie = `${cookieName}=${count}; expires=Fri, 31 Dec 9999 23:59:59 GMT; path=/; SameSite=Lax`;
      }
    }
  }

  function initialize(activeFilters, fetchSubscriptions, updateSubscriptionReorderState, scheduleSubscriptionMasonryLayout) {
    const filtermenu = document.querySelector('#filtermenu-button');
    if (filtermenu && filtermenu.dataset.subscriptionInteractionsBound !== "1") {
      filtermenu.dataset.subscriptionInteractionsBound = "1";
      filtermenu.addEventListener('click', function () {
        this.parentElement.querySelector('.filtermenu-content').classList.toggle('is-open');
        closeSubMenus();
      });
    }

    bindFilterItems(activeFilters, fetchSubscriptions);
    document.querySelector("#clear-filters")?.classList.toggle("hide", !hasActiveFilters(activeFilters));


    if (!interactionsInitialized) {
      document.addEventListener('click', function (e) {
        const filtermenuButton = document.querySelector('#filtermenu-button');
        const filtermenuContent = document.querySelector('.filtermenu-content');
        if (filtermenuButton && filtermenuContent && filtermenuContent.classList.contains('is-open')) {
          const subMenus = document.querySelectorAll('.filtermenu-submenu');
          const clickedInsideSubmenu = Array.from(subMenus).some(subMenu => subMenu.contains(e.target) || subMenu === e.target);

          if (!filtermenuButton.contains(e.target) && !clickedInsideSubmenu) {
            closeSubMenus();
            filtermenuContent.classList.remove('is-open');
          }
        }
      });

      document.addEventListener('click', function (event) {
        const expandTrigger = event.target.closest('[data-subscription-action="expand-subscription-actions"]');
        if (expandTrigger) {
          return;
        }

        // Dismiss before delegated actions open a dialog or stop propagation.
        // A chosen menu item is complete, so it must not remain above the card
        // after the dialog closes.
        if (currentActions && (!currentActions.contains(event.target)
          || event.target.closest('[data-subscription-action]'))) closeActions();
      }, true);

      document.addEventListener('keydown', function (event) {
        if (event.key === 'Escape' && currentActions) {
          event.preventDefault();
          event.stopPropagation();
          closeActions(true);
        }
      }, true);

      interactionsInitialized = true;
    }

    setSwipeElements();
  }

  window.WallosSubscriptionInteractions = {
    initialize,
    hasActiveFilters,
    searchSubscriptions,
    clearSearch,
    closeSubMenus,
    toggleSubMenu,
    clearFilters,
    closeActions,
    expandActions,
    setSwipeElements,
    swipeHintAnimation,
  };
})();
