/* ── The overflow menu behind 「その他」 on phone-width windows (≤ 720px) ─────────────────────────────
   Desktop keeps every rail button directly in #nav-rail. Below 720px, レビュー, 工程, 見張り and 設定 move behind #nav-more
   so the bottom rail stays roomy. On browsers it opens as a draggable bottom sheet; the macOS app and reduced motion keep
   an instant popup/sheet. Hidden desktop entries stay hidden here too, and #rail-more hides if none remain. */

const RAIL_MORE_VIEW_IDS = ['nav-review', 'nav-boards', 'nav-watch'];
const RAIL_MORE_UP_RESIST = 0.25;
const RAIL_MORE_UP_MAX_PX = 44;
const railMoreEl = id => document.getElementById(id);
const railMoreState = { closing: false, timer: 0, onEnd: null, drag: null, suppressClickUntil: 0, pendingPop: false, reopenPush: false };
const railMoreSheetEnabled = () => typeof isNarrowViewport === 'function' && isNarrowViewport()
  && (typeof document === 'undefined' || document.documentElement?.dataset?.shell !== 'app');
const railMoreSheetAnimated = () => railMoreSheetEnabled()
  && (typeof narrowSlideCalm === 'function' ? !narrowSlideCalm() : true);
const railMoreOpen = () => {
  const menu = railMoreEl('nav-more-menu');
  return !!menu && !menu.hidden && !railMoreState.closing;
};
const railMoreItems = () => [...(railMoreEl('nav-more-menu')?.querySelectorAll('[role="menuitem"]') || [])].filter(b => !b.hidden);

function railMoreClearInline(menu, backdrop) {
  if (menu?.style) menu.style.transform = '';
  if (backdrop?.style) backdrop.style.opacity = '';
}

function railMoreCancelTransition(menu) {
  if (railMoreState.timer) {
    clearTimeout(railMoreState.timer);
    railMoreState.timer = 0;
  }
  if (railMoreState.onEnd && menu) {
    menu.removeEventListener?.('transitionend', railMoreState.onEnd);
  }
  railMoreState.onEnd = null;
}

function railMoreWaitTransition(menu, done) {
  railMoreCancelTransition(menu);
  const finish = () => {
    railMoreCancelTransition(menu);
    done();
  };
  const onEnd = e => {
    if (e.target === menu && e.propertyName === 'transform') finish();
  };
  railMoreState.onEnd = onEnd;
  menu.addEventListener?.('transitionend', onEnd);
  railMoreState.timer = setTimeout(finish, NARROW_SLIDE_MS + 60);
}

function railMoreFinishClose(menu, backdrop) {
  railMoreCancelTransition(menu);
  railMoreState.closing = false;
  railMoreState.drag = null;
  railMoreClearInline(menu, backdrop);
  menu?.classList?.remove('is-open', 'is-animating', 'is-dragging', 'is-closing');
  backdrop?.classList?.remove('is-open', 'is-animating', 'is-dragging');
  if (menu) menu.hidden = true;
  if (backdrop) backdrop.hidden = true;
}

function railMoreSpringOpen(menu, backdrop) {
  railMoreClearInline(menu, backdrop);
  menu?.classList?.remove('is-dragging', 'is-closing');
  backdrop?.classList?.remove('is-dragging');
  if (!railMoreSheetAnimated() || !menu) {
    menu?.classList?.remove('is-animating');
    backdrop?.classList?.remove('is-animating');
    menu?.classList?.add('is-open');
    backdrop?.classList?.add('is-open');
    return;
  }
  menu.classList?.add('is-animating');
  backdrop?.classList?.add('is-animating');
  menu.classList?.add('is-open');
  backdrop?.classList?.add('is-open');
  railMoreWaitTransition(menu, () => {
    menu.classList?.remove('is-animating');
    backdrop?.classList?.remove('is-animating');
  });
}

function railMoreRevealItem(target) {
  const itemsEl = railMoreEl('nav-more-items');
  if (!target || !itemsEl || itemsEl.scrollHeight <= itemsEl.clientHeight) return;
  if (typeof target.getBoundingClientRect !== 'function' || typeof itemsEl.getBoundingClientRect !== 'function') return;
  const itemRect = target.getBoundingClientRect();
  const boxRect = itemsEl.getBoundingClientRect();
  if (itemRect.top < boxRect.top) itemsEl.scrollTop -= boxRect.top - itemRect.top;
  else if (itemRect.bottom > boxRect.bottom) itemsEl.scrollTop += itemRect.bottom - boxRect.bottom;
}

function railMoreFocusItem(fromEnd) {
  const items = railMoreItems();
  const target = fromEnd
    ? items[items.length - 1]
    : (items.find(b => b.getAttribute('aria-current') === 'page') || items[0]);
  target?.focus?.({ preventScroll: true });
  railMoreRevealItem(target);
}

/* Whether a desktop rail entry is hidden now (by its `hidden` attribute or single-board CSS). */
function railMoreEntryHidden(id) {
  const el = railMoreEl(id);
  if (!el || el.hidden) return true;
  if (document.body.classList.contains('single-board') && (id === 'nav-review' || id === 'nav-watch')) return true;
  return false;
}

function mirrorRailBadge(src, dst, hide) {
  if (!dst) return;
  if (hide || !src) {
    dst.textContent = '0';
    dst.classList.add('zero');
    return;
  }
  dst.textContent = src.textContent;
  dst.classList.toggle('zero', src.classList.contains('zero'));
}

function mirrorRailDot(src, dst, hide) {
  if (!dst) return;
  dst.hidden = hide || !src || src.hidden;
}

/* Keep the 「その他」 button, its badge/dot, and its menu items in step with the rail entries. */
function syncRailMore() {
  const wrap = railMoreEl('rail-more');
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  if (!wrap || !btn || !menu) return;

  let visibleCount = 0;
  let active = false;
  for (const item of menu.querySelectorAll('[data-more-for]')) {
    const id = item.dataset.moreFor;
    const hide = railMoreEntryHidden(id);
    item.hidden = hide;
    if (!hide) visibleCount++;
    const current = !hide && RAIL_MORE_VIEW_IDS.includes(id) && railMoreEl(id)?.getAttribute('aria-current') === 'page';
    if (current) {
      item.setAttribute('aria-current', 'page');
      active = true;
    } else {
      item.removeAttribute('aria-current');
    }
  }

  const reviewHidden = railMoreEntryHidden('nav-review');
  const reviewBadge = railMoreEl('review-count');
  const reviewDot = railMoreEl('ov-stale-dot');
  mirrorRailBadge(reviewBadge, railMoreEl('nav-more-count'), reviewHidden);
  mirrorRailBadge(reviewBadge, railMoreEl('nav-more-review-count'), reviewHidden);
  mirrorRailDot(reviewDot, railMoreEl('nav-more-stale-dot'), reviewHidden);
  mirrorRailDot(reviewDot, railMoreEl('nav-more-review-stale-dot'), reviewHidden);

  if (active) btn.setAttribute('aria-current', 'page');
  else btn.removeAttribute('aria-current');

  const parts = [];
  const n = reviewHidden ? 0 : (Number(reviewBadge?.textContent) || 0);
  if (n > 0) parts.push(`レビュー待ち ${n} 件`);
  if (!reviewHidden && reviewDot && !reviewDot.hidden) parts.push('同期が古くなっています');
  const label = parts.length ? `その他（${parts.join('・')}）` : 'その他';
  btn.title = label;
  btn.setAttribute('aria-label', label);

  wrap.hidden = visibleCount === 0;
  if (wrap.hidden && railMoreOpen()) closeRailMore({ refocus: false, pop: true });
}

function openRailMore({ focus = true, fromEnd = false, pushHistory = true } = {}) {
  syncRailMore();
  const wrap = railMoreEl('rail-more');
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  const backdrop = railMoreEl('nav-more-backdrop');
  if (!wrap || wrap.hidden || !btn || !menu) return;
  if (railMoreOpen()) return;
  const wasClosing = railMoreState.closing;
  railMoreCancelTransition(menu);
  railMoreState.closing = false;
  railMoreState.drag = null;
  railMoreClearInline(menu, backdrop);
  menu.classList?.remove('is-dragging', 'is-closing');
  backdrop?.classList?.remove('is-dragging');
  menu.hidden = false;
  if (backdrop) backdrop.hidden = !railMoreSheetEnabled();
  btn.setAttribute('aria-expanded', 'true');
  if (pushHistory && typeof isNarrowViewport === 'function' && isNarrowViewport()) {
    if (railMoreState.pendingPop) {
      // A previous closeRailMore() already called history.back(); wait for that stale popstate and re-push there.
      railMoreState.reopenPush = true;
    } else if (!history.state?.adjRailMore) {
      history.pushState({ ...(history.state || {}), adjRailMore: true }, '', location.href);
    }
  }
  if (railMoreSheetAnimated()) {
    if (!wasClosing) {
      menu.classList?.remove('is-open');
      backdrop?.classList?.remove('is-open');
    }
    menu.classList?.add('is-animating');
    backdrop?.classList?.add('is-animating');
    void menu.offsetWidth;
    menu.classList?.add('is-open');
    backdrop?.classList?.add('is-open');
    railMoreWaitTransition(menu, () => {
      menu.classList?.remove('is-animating');
      backdrop?.classList?.remove('is-animating');
    });
  } else {
    menu.classList?.remove('is-animating');
    backdrop?.classList?.remove('is-animating');
    menu.classList?.add('is-open');
    backdrop?.classList?.add('is-open');
  }
  if (focus) railMoreFocusItem(fromEnd);
}

function closeRailMore({ refocus = false, pop = true, immediate = false } = {}) {
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  const backdrop = railMoreEl('nav-more-backdrop');
  if (!btn || !menu) return;
  if (menu.hidden && !railMoreState.closing) {
    railMoreFinishClose(menu, backdrop);
    return;
  }
  if (railMoreState.closing) {
    railMoreState.reopenPush = false;
    if (immediate) railMoreFinishClose(menu, backdrop);
    if (refocus) btn.focus?.({ preventScroll: true });
    return;
  }
  railMoreState.drag = null;
  railMoreState.reopenPush = false;
  btn.setAttribute('aria-expanded', 'false');
  if (refocus) btn.focus?.({ preventScroll: true });
  if (pop && history.state?.adjRailMore && !railMoreState.pendingPop) {
    railMoreState.pendingPop = true;
    history.back();
  }
  if (immediate || !railMoreSheetAnimated()) {
    railMoreFinishClose(menu, backdrop);
    return;
  }
  railMoreState.closing = true;
  railMoreClearInline(menu, backdrop);
  menu.classList?.remove('is-dragging');
  backdrop?.classList?.remove('is-dragging');
  menu.classList?.add('is-animating', 'is-closing');
  backdrop?.classList?.add('is-animating');
  void menu.offsetWidth;
  // Removing .is-open immediately sets pointer-events: none so an invisible or closing backdrop never takes presses.
  menu.classList?.remove('is-open');
  backdrop?.classList?.remove('is-open');
  railMoreWaitTransition(menu, () => railMoreFinishClose(menu, backdrop));
}

function railMoreConsumePopstate(state, isSameNav = true) {
  if (!railMoreState.pendingPop) return false;
  railMoreState.pendingPop = false;
  const reopen = railMoreState.reopenPush;
  railMoreState.reopenPush = false;
  if (reopen && isSameNav && railMoreOpen()) {
    if (typeof isNarrowViewport === 'function' && isNarrowViewport() && !state?.adjRailMore) {
      history.pushState({ ...(state || {}), adjRailMore: true }, '', location.href);
    }
    return true;
  }
  return false;
}

function railMoreIsSameView(action) {
  if (typeof view === 'undefined' || typeof nav === 'undefined') return false;
  if (action === 'work') return view === 'work' && nav.list === 'task';
  if (action === 'todo') return view === 'todo';
  if (action === 'review') return view === 'work' && nav.list === 'review';
  if (action === 'boards') return view === 'board' && nav.view !== 'watch';
  if (action === 'watch') {
    if (typeof multiBoard !== 'undefined' && !multiBoard) return true;
    const chosen = typeof watchChosen === 'function' ? !!watchChosen() : !!nav.watch;
    return view === 'board' && nav.view === 'watch' && !chosen;
  }
  return false;
}

const RAIL_MORE_NAV_ACTIONS = new Set(['work', 'todo', 'review', 'boards', 'watch']);

function railMoreAttachDrag(menu, backdrop) {
  const cancelAndSpring = () => {
    const d = railMoreState.drag;
    railMoreState.drag = null;
    if (d?.locked && railMoreOpen()) railMoreSpringOpen(menu, backdrop);
  };

  menu.addEventListener('touchstart', e => {
    railMoreState.suppressClickUntil = 0;
    e.stopPropagation?.();
    if (!e.touches || e.touches.length !== 1) {
      cancelAndSpring();
      return;
    }
    if (!railMoreSheetAnimated() || !railMoreOpen()) return;
    const t = e.touches[0];
    railMoreCancelTransition(menu);
    railMoreState.drag = {
      startX: t.clientX,
      startY: t.clientY,
      locked: false,
      inItems: !!e.target?.closest?.('#nav-more-items'),
      height: menu.offsetHeight || 240,
      samples: [{ x: 0, t: narrowSwipeNow() }],
    };
  }, { passive: true });

  menu.addEventListener('touchmove', e => {
    const drag = railMoreState.drag;
    if (!drag) return;
    e.stopPropagation?.();
    if (!e.touches || e.touches.length !== 1) {
      cancelAndSpring();
      return;
    }
    if (!railMoreOpen()) {
      railMoreState.drag = null;
      return;
    }
    const t = e.touches[0];
    const dx = t.clientX - drag.startX;
    const dy = t.clientY - drag.startY;
    if (!drag.locked) {
      if (Math.hypot(dx, dy) < NARROW_SWIPE_LOCK_PX) return;
      if (Math.abs(dx) > Math.abs(dy) * NARROW_SWIPE_AXIS_RATIO) {
        railMoreState.drag = null;
        return;
      }
      const itemsEl = railMoreEl('nav-more-items');
      const scrollable = itemsEl && itemsEl.scrollHeight > itemsEl.clientHeight + 1;
      if (drag.inItems && scrollable && (dy < 0 || itemsEl.scrollTop > 0)) {
        railMoreState.drag = null;
        return;
      }
      drag.locked = true;
    }
    e.preventDefault?.();
    menu.classList?.remove('is-animating');
    backdrop?.classList?.remove('is-animating');
    menu.classList?.add('is-dragging');
    backdrop?.classList?.add('is-dragging');
    const offset = dy >= 0 ? dy : Math.max(-RAIL_MORE_UP_MAX_PX, dy * RAIL_MORE_UP_RESIST);
    const opacity = dy >= 0 ? Math.max(0, Math.min(1, 1 - dy / Math.max(1, drag.height))) : 1;
    if (menu.style) menu.style.transform = `translate3d(0, ${offset.toFixed(1)}px, 0)`;
    if (backdrop?.style) backdrop.style.opacity = opacity.toFixed(3);
    narrowSwipePushSample(drag.samples, Math.max(0, dy));
  }, { passive: false });

  menu.addEventListener('touchend', e => {
    const drag = railMoreState.drag;
    if (!drag) return;
    e.stopPropagation?.();
    railMoreState.drag = null;
    if (!drag.locked || !railMoreOpen()) return;
    railMoreState.suppressClickUntil = narrowSwipeNow() + 400;
    if (narrowSwipeShouldDismiss(drag.samples, drag.height)) {
      closeRailMore({ refocus: true, pop: true });
    } else {
      railMoreSpringOpen(menu, backdrop);
    }
  }, { passive: true });

  menu.addEventListener('touchcancel', e => {
    e.stopPropagation?.();
    cancelAndSpring();
  }, { passive: true });
}

{
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  const backdrop = railMoreEl('nav-more-backdrop');
  if (btn && menu) {
    railMoreAttachDrag(menu, backdrop);
    if (backdrop) {
      backdrop.addEventListener('click', e => {
        if (!railMoreOpen()) return;
        e.preventDefault?.();
        closeRailMore({ refocus: true, pop: true });
      });
      backdrop.addEventListener('touchstart', e => {
        e.stopPropagation?.();
      }, { passive: true });
    }
    btn.addEventListener('click', () => {
      if (railMoreOpen()) closeRailMore({ refocus: true, pop: true });
      else openRailMore({ focus: true });
    });
    btn.addEventListener('keydown', e => {
      // Option+↑/↓ belong to the board's session shortcuts (shortcuts.js) where active.
      if (e.altKey && typeof boardMoveKeysOn === 'function' && boardMoveKeysOn()) return;
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        openRailMore({ focus: true, fromEnd: false });
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        openRailMore({ focus: true, fromEnd: true });
      }
    });
    // Capture so settings opens with focus already back on #nav-more, and navigation replaces the menu history entry cleanly.
    menu.addEventListener('click', e => {
      if (railMoreState.suppressClickUntil) {
        const active = narrowSwipeNow() <= railMoreState.suppressClickUntil;
        railMoreState.suppressClickUntil = 0;
        if (active) {
          e.preventDefault?.();
          e.stopPropagation?.();
          return;
        }
      }
      const item = e.target.closest?.('[role="menuitem"]');
      if (!item || item.hidden) return;
      const action = item.dataset.action;
      if (action === 'settings') {
        closeRailMore({ refocus: true, pop: true });
      } else {
        const same = railMoreIsSameView(action);
        closeRailMore({ refocus: same, pop: same });
      }
    }, true);
    menu.addEventListener('keydown', e => {
      if (e.altKey && typeof boardMoveKeysOn === 'function' && boardMoveKeysOn()) return;
      const items = railMoreItems();
      if (!items.length) return;
      const idx = items.indexOf(document.activeElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        items[(idx + 1 + items.length) % items.length].focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        items[(idx - 1 + items.length) % items.length].focus();
      } else if (e.key === 'Home') {
        e.preventDefault();
        items[0].focus();
      } else if (e.key === 'End') {
        e.preventDefault();
        items[items.length - 1].focus();
      } else if (e.key === 'Tab') {
        closeRailMore({ refocus: false, pop: true });
      }
    });
    document.addEventListener('pointerdown', e => {
      if (!railMoreOpen() || e.target.closest?.('#rail-more')) return;
      const action = e.target.closest?.('[data-action]')?.dataset?.action;
      // Avoid racing an async history.back() against a sibling rail button's go(), which replaces { adjRailMore: true }.
      // Do not guess with a pointerup timer: on touch, setTimeout(0) can run before click and pop the new view.
      const backWithoutPop = action === 'work' && typeof isNarrowViewport === 'function' && isNarrowViewport()
        && typeof nav !== 'undefined' && !!nav.task && !history.state?.adjFromList;
      const willNavigate = !!action && RAIL_MORE_NAV_ACTIONS.has(action) && (!railMoreIsSameView(action) || backWithoutPop);
      closeRailMore({ refocus: false, pop: !willNavigate });
    });
    document.addEventListener('keydown', e => {
      if (!railMoreOpen() || e.key !== 'Escape') return;
      if (e.isComposing || e.keyCode === 229) return;
      if (document.activeElement?.closest?.('.adj-terminal')) return;
      if (document.querySelector('dialog[open]')) return;
      e.preventDefault();
      e.stopPropagation();
      closeRailMore({ refocus: true, pop: true });
    });
  }
}
