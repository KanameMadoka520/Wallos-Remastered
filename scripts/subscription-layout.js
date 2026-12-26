(function () {
  let subscriptionMasonryLayoutFrame = null;
  const observedCards = new Set();
  const pendingSpans = new Map();
  let spanFrame = null;
  let gridTracks = null;
  let observedContainer = null;

  function setSpan(card, span) {
    const row = `span ${span}`;
    if (card.style.gridRowEnd !== row) card.style.gridRowEnd = row;
  }

  function discardPendingSpans() {
    if (spanFrame !== null) window.cancelAnimationFrame(spanFrame);
    pendingSpans.clear();
    spanFrame = null;
  }

  function flushSpans() {
    spanFrame = null;
    if (gridTracks && !isSubscriptionSortDragging && subscriptionMasonryLayoutFrame === null) {
      for (const [card, span] of pendingSpans) {
        if (observedCards.has(card) && card.isConnected) setSpan(card, span);
      }
    }
    pendingSpans.clear();
  }

  // At steady state a logo load, expanded note, or font change can update
  // just the affected tracks. Never synchronously ask for layout in this callback.
  const sizeObserver = typeof ResizeObserver === "function"
    ? new ResizeObserver(entries => {
      if (!gridTracks || isSubscriptionSortDragging || subscriptionMasonryLayoutFrame !== null) return;
      const { gap, step } = gridTracks;
      for (const { target, borderBoxSize } of entries) {
        if (!observedCards.has(target) || !target.isConnected) continue;
        const height = (borderBoxSize?.[0] || borderBoxSize)?.blockSize;
        if (!Number.isFinite(height)) {
          scheduleSubscriptionMasonryLayout();
          return;
        }
        const span = Math.max(1, Math.ceil((Math.round(height) + gap) / step));
        if (target.style.gridRowEnd === "span " + span) pendingSpans.delete(target);
        else pendingSpans.set(target, span);
      }
      // A grid write during ResizeObserver delivery can resize sibling tracks,
      // triggering a WebKit observer loop. Coalesce only changed tracks.
      if (pendingSpans.size && spanFrame === null) {
        spanFrame = window.requestAnimationFrame(flushSpans);
      }
    }) : null;

  // Engines choose different thresholds for content-visibility. Materialize
  // nearby rows before they enter the visible grid so the next row is
  // positioned using measured heights, even on a fast scroll.
  const approach = sizeObserver && typeof IntersectionObserver === "function" &&
    window.CSS?.supports("content-visibility", "auto")
    ? new IntersectionObserver(entries => {
      for (const { target, isIntersecting } of entries) {
        if (!isIntersecting || !observedCards.has(target)) continue;
        target.classList.add("subscription-measured");
        approach.unobserve(target);
      }
    }, { rootMargin: "1600px 0px" }) : null;

  function trackMedia(container) {
    if (sizeObserver || observedContainer === container) return;
    // Image events don't bubble. Capture also covers future AJAX replacements.
    for (const type of ["load", "error"]) {
      observedContainer?.removeEventListener(type, scheduleSubscriptionMasonryLayout, true);
      container.addEventListener(type, scheduleSubscriptionMasonryLayout, true);
    }
    observedContainer = container;
  }
  let subscriptionCardSortable = null;
  let isSubscriptionSortDragging = false;
  let canReorderHandler = null;
  let persistOrderHandler = null;
  let persistManualPreferenceHandler = null;

  function applySubscriptionMasonryLayout() {
    discardPendingSpans();
    const container = document.querySelector("#subscriptions");
    if (!container || !container.classList.contains("subscription-columns") || isSubscriptionSortDragging) {
      return;
    }

    trackMedia(container);
    const multi = container.classList.contains("subscription-columns-multi") &&
      window.matchMedia("(min-width: 901px)").matches;
    const items = Array.from(container.children).filter(item => item instanceof HTMLElement);
    for (const card of observedCards) {
      if (!multi || card.parentElement !== container) {
        sizeObserver?.unobserve(card);
        approach?.unobserve(card);
        observedCards.delete(card);
      }
    }

    // Before measurement and in the single-column view, CSS auto rows keep
    // every card readable even if scripts, fonts or images arrive late.
    if (!multi) {
      gridTracks = null;
      container.classList.remove("subscription-masonry-ready");
      for (const card of items) setSpan(card, 1);
      return;
    }
    const styles = getComputedStyle(container);
    const rowHeight = parseFloat(styles.getPropertyValue("--subscription-row-height"));
    const gap = parseFloat(styles.rowGap);
    const useGrid = rowHeight > 0 && Number.isFinite(gap);
    gridTracks = useGrid ? { gap, step: rowHeight + gap } : null;
    // Cards align at the start of their track. Their intrinsic height doesn't
    // depend on the previous span. Read every height before the first write.
    const sizes = items.map(card => {
      if (!useGrid) return 1;
      if (sizeObserver && !observedCards.has(card)) {
        sizeObserver.observe(card, { box: "border-box" });
        if (card.classList.contains("subscription-container") && !card.classList.contains("subscription-measured")) {
          approach?.observe(card);
        }
        observedCards.add(card);
      }
      return Math.max(1, Math.ceil((card.offsetHeight + gap) / (rowHeight + gap)));
    });
    items.forEach((card, index) => setSpan(card, sizes[index]));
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

    const title = translate(enabled ? "subscription_reorder_handle_title" : "subscription_reorder_unavailable");
    container?.querySelectorAll(".subscription-drag-handle").forEach(handle => {
      if (handle.disabled === enabled) handle.disabled = !enabled;
      if (handle.title !== title) handle.title = title;
      if (handle.getAttribute("aria-label") !== title) handle.setAttribute("aria-label", title);
    });

    if (subscriptionCardSortable) {
      subscriptionCardSortable.option("disabled", !enabled);
    }
  }

  function destroySubscriptionCardSortable(options = {}) {
    const container = document.querySelector("#subscriptions");
    container?.classList.remove("is-sorting");

    if (options.cancelPendingLayout) {
      discardPendingSpans();
      gridTracks = null;
      sizeObserver?.disconnect();
      approach?.disconnect();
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
        discardPendingSpans();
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
