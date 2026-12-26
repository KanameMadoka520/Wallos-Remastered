(function () {
  let subscriptionMasonryLayoutFrame = null;
  const observedCards = new Set();
  const sizeObserver = typeof ResizeObserver === "function"
    ? new ResizeObserver(scheduleSubscriptionMasonryLayout) : null;
  let subscriptionCardSortable = null;
  let isSubscriptionSortDragging = false;
  let canReorderHandler = null;
  let persistOrderHandler = null;
  let persistManualPreferenceHandler = null;

  function applySubscriptionMasonryLayout() {
    const container = document.querySelector("#subscriptions");
    if (!container || !container.classList.contains("subscription-columns") || isSubscriptionSortDragging) {
      return;
    }

    const multi = container.classList.contains("subscription-columns-multi") &&
      window.matchMedia("(min-width: 901px)").matches;
    const items = Array.from(container.children).filter(item => item instanceof HTMLElement);
    for (const card of observedCards) {
      if (!multi || card.parentElement !== container) {
        sizeObserver?.unobserve(card);
        observedCards.delete(card);
      }
    }

    // Before measurement and in the single-column view, CSS auto rows keep
    // every card readable even if scripts, fonts or images arrive late.
    const styles = getComputedStyle(container);
    const rowHeight = parseFloat(styles.getPropertyValue("--subscription-row-height"));
    const gap = parseFloat(styles.rowGap);
    const useGrid = multi && rowHeight > 0 && Number.isFinite(gap);
    // Cards align at the start of their track. Their intrinsic height doesn't
    // depend on the previous span. Read every height before the first write.
    const sizes = items.map(card => {
      if (!useGrid) return 1;
      if (sizeObserver && !observedCards.has(card)) {
        sizeObserver.observe(card, { box: "border-box" });
        observedCards.add(card);
      }
      return Math.max(1, Math.ceil((card.offsetHeight + gap) / (rowHeight + gap)));
    });
    items.forEach((card, index) => {
      const row = `span ${sizes[index]}`;
      if (card.style.gridRowEnd !== row) card.style.gridRowEnd = row;
    });
    container.classList.toggle("subscription-masonry-ready", useGrid);
  }

  function scheduleSubscriptionMasonryLayout() {
    // An image-heavy list may fire hundreds of events during one frame.
    if (isSubscriptionSortDragging || subscriptionMasonryLayoutFrame !== null) return;
    subscriptionMasonryLayoutFrame = window.requestAnimationFrame(() => {
      subscriptionMasonryLayoutFrame = null;
      applySubscriptionMasonryLayout();
    });
  }

  function handleSubscriptionMasonryResize() {
    scheduleSubscriptionMasonryLayout();
  }

  function updateSubscriptionReorderState() {
    const container = document.querySelector("#subscriptions");
    const enabled = !!container && (typeof canReorderHandler === "function" ? canReorderHandler() : false);

    if (container) {
      container.classList.toggle("subscription-reorder-enabled", enabled);
    }

    document.querySelectorAll(".subscription-drag-handle").forEach((handle) => {
      handle.disabled = !enabled;
      handle.setAttribute("title", translate(enabled ? "subscription_reorder_handle_title" : "subscription_reorder_unavailable"));
      handle.setAttribute("aria-label", translate(enabled ? "subscription_reorder_handle_title" : "subscription_reorder_unavailable"));
    });

    if (subscriptionCardSortable) {
      subscriptionCardSortable.option("disabled", !enabled);
    }
  }

  function destroySubscriptionCardSortable(options = {}) {
    const container = document.querySelector("#subscriptions");
    container?.classList.remove("is-sorting");

    if (options.cancelPendingLayout) {
      sizeObserver?.disconnect();
      observedCards.clear();
      container?.classList.remove("subscription-masonry-ready");
    }
    if (options.cancelPendingLayout === true && subscriptionMasonryLayoutFrame !== null) {
      window.cancelAnimationFrame(subscriptionMasonryLayoutFrame);
      subscriptionMasonryLayoutFrame = null;
    }

    if (!subscriptionCardSortable) {
      isSubscriptionSortDragging = false;
      return;
    }

    subscriptionCardSortable.destroy();
    subscriptionCardSortable = null;
    isSubscriptionSortDragging = false;
  }

  function initializeSubscriptionCardSortable() {
    const container = document.querySelector("#subscriptions");

    destroySubscriptionCardSortable();

    if (!container || typeof Sortable === "undefined") {
      updateSubscriptionReorderState();
      return;
    }

    subscriptionCardSortable = new Sortable(container, {
      animation: 160,
      draggable: ".subscription-container[data-id]",
      handle: ".subscription-drag-handle",
      disabled: !(typeof canReorderHandler === "function" ? canReorderHandler() : false),
      onStart: () => {
        isSubscriptionSortDragging = true;
        container.classList.add("is-sorting");
      },
      onEnd: () => {
        isSubscriptionSortDragging = false;
        container.classList.remove("is-sorting");
        if (typeof persistOrderHandler === "function") {
          persistOrderHandler();
        }
        scheduleSubscriptionMasonryLayout();
      },
    });

    updateSubscriptionReorderState();
  }

  function initialize(options = {}) {
    canReorderHandler = typeof options.canReorder === "function" ? options.canReorder : null;
    persistOrderHandler = typeof options.persistOrder === "function" ? options.persistOrder : null;
    persistManualPreferenceHandler = typeof options.persistManualPreference === "function" ? options.persistManualPreference : null;
  }

  window.WallosSubscriptionLayout = {
    initialize,
    applySubscriptionMasonryLayout,
    scheduleSubscriptionMasonryLayout,
    handleSubscriptionMasonryResize,
    updateSubscriptionReorderState,
    destroySubscriptionCardSortable,
    initializeSubscriptionCardSortable,
  };
})();
