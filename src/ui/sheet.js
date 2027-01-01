/* ── Bottom sheets on phone-width windows (≤ 720px, browsers only) ────────────────────────────────────────────────────────────────
   What a sheet does under a finger, for 「その他」 (rail-more.js), the organisation switch
   (org-switch.js) and the dialogs that open as one (sheet.css). `sheetAttachDrag`
   is the gesture alone: when a touch becomes a drag and whether letting go closes. `sheetAttachMenu` is a menu of the bottom rail as a
   sheet, with its history entry. `sheetAttachDialog` puts the gesture on a native <dialog>, with the tap outside and the focused field kept in view. Closing stays the dialog's own `close()`, at once: sheet.css draws the way
   out after it, so nothing waits for an animation. Loaded after motion.js; nothing touches the DOM when the script is read. */

const SHEET_UP_RESIST = 0.25;
const SHEET_UP_MAX_PX = 44;
const sheetEnabled = () => typeof isNarrowViewport === 'function' && isNarrowViewport()
  && (typeof document === 'undefined' || document.documentElement?.dataset?.shell !== 'app');
const sheetAnimated = () => sheetEnabled() && !narrowSlideCalm();

/* `isOpen()`: whether the sheet takes a drag now. `scrollers(target)`: the scrolling boxes a touch there is in; the sheet moves only
   downwards and from their top. `blocked(e)`: a touch that never drags. `held(target)`: asked as the drag is about to start, whether it
   must not. `onStart()` is the touch, `onMove(offset, opacity)` the sheet's place and how much of the backdrop is left, and one of these
   ends it: `onDismiss()`, `onSpring()` (back up) or `onDrop()` (the sheet went, or stopped being one, under the finger).
   `side`, for a sheet whose content is swiped sideways: `takes(e)` is asked at the touch, whatever `blocked` says, `onMove(dx)` is the
   finger, and one of these ends it: `onEnd(step)` (1 the next one, -1 the previous one, 0 back) or `onDrop()`. A touch is one of the
   two, or the browser's scroll, from where it starts to move until it is let go. */
function sheetAttachDrag(el, { isOpen, scrollers, blocked, held, onStart, onMove, onSpring, onDismiss, onDrop, side }) {
  let drag = null;
  let suppressClickUntil = 0;

  const end = () => {
    const d = drag;
    drag = null;
    d?.unbind?.();
    return d;
  };
  const drop = () => {
    const d = end();
    if (d?.locked) (d.sideways ? side.onDrop : onDrop)?.();
  };
  const cancelAndSpring = () => {
    if (!drag?.locked || !isOpen()) return drop();
    if (end().sideways) side.onEnd(0);
    else onSpring();
  };

  el.addEventListener('touchstart', e => {
    suppressClickUntil = 0;
    e.stopPropagation?.();
    if (!e.touches || e.touches.length !== 1) return cancelAndSpring();
    drop();
    if (!sheetAnimated() || !isOpen()) return;
    const still = !!blocked?.(e), swipes = !!side?.takes(e);
    if (still && !swipes) return;
    const t = e.touches[0];
    onStart?.();
    // A redraw may take away what the finger is on, and the rest of the touch is then told to that element alone.
    const gone = fn => ev => { if (!el.contains(ev.target)) fn(ev); };
    drag = {
      startX: t.clientX,
      startY: t.clientY,
      locked: false,
      target: e.target,
      boxes: scrollers(e.target),
      still,
      swipes,
      sideways: false,
      width: el.offsetWidth || 360,
      height: el.offsetHeight || 240,
      samples: [{ x: 0, t: narrowSwipeNow() }],
      unbind: e.target === el ? null : narrowSwipeBindTarget(e.target, gone(move), gone(finish), gone(cancel)),
    };
  }, { passive: true });

  const move = e => {
    if (!drag) return;
    e.stopPropagation?.();
    if (!e.touches || e.touches.length !== 1) return cancelAndSpring();
    if (!isOpen()) return drop();
    const t = e.touches[0];
    const dx = t.clientX - drag.startX;
    const dy = t.clientY - drag.startY;
    if (!drag.locked) {
      if (Math.hypot(dx, dy) < NARROW_SWIPE_LOCK_PX) return;
      const sideways = Math.abs(dx) > Math.abs(dy) * NARROW_SWIPE_AXIS_RATIO;
      const scrolls = drag.boxes.some(box => box.scrollHeight > box.clientHeight + 1 && (dy < 0 || box.scrollTop > 0));
      // Not cancelable: the browser is scrolling with this touch already.
      if ((sideways ? !drag.swipes : drag.still || scrolls) || e.cancelable === false || held?.(drag.target)) {
        end();
        return;
      }
      drag.locked = true;
      drag.sideways = sideways;
    }
    e.preventDefault?.();
    if (drag.sideways) {
      side.onMove(dx);
      narrowSwipePushSample(drag.samples, dx);
      return;
    }
    const offset = dy >= 0 ? dy : Math.max(-SHEET_UP_MAX_PX, dy * SHEET_UP_RESIST);
    const opacity = dy >= 0 ? Math.max(0, Math.min(1, 1 - dy / Math.max(1, drag.height))) : 1;
    onMove(offset, opacity);
    narrowSwipePushSample(drag.samples, Math.max(0, dy));
  };
  const finish = e => {
    if (!drag) return;
    e.stopPropagation?.();
    if (!drag.locked || !isOpen()) return drop();
    const d = end();
    suppressClickUntil = narrowSwipeNow() + 400;
    if (d.sideways) {
      const step = d.samples[d.samples.length - 1].x < 0 ? 1 : -1;
      const way = d.samples.map(s => ({ x: -s.x * step, t: s.t }));
      side.onEnd(narrowSwipeShouldDismiss(way, d.width) ? step : 0);
    } else if (narrowSwipeShouldDismiss(d.samples, d.height)) onDismiss();
    else onSpring();
  };
  const cancel = e => {
    e.stopPropagation?.();
    cancelAndSpring();
  };
  narrowSwipeBindTarget(el, move, finish, cancel);

  return {
    drop,
    /* Whether this click is the one a drag leaves behind. Asked once: the next click counts. */
    takeClick() {
      const mine = !!suppressClickUntil && narrowSwipeNow() <= suppressClickUntil;
      suppressClickUntil = 0;
      return mine;
    },
  };
}

/* ── A menu of the bottom rail as a sheet ── */

/* The menus that open as one (「その他」, the organisation switch), and the `history.back()` a closed one has asked for and not been told
   of yet: shared, as one may be opened while the other's is on its way. `reopen` is the menu that waits for it to have its entry. */
const sheetMenus = [];
const sheetPop = { pending: false, reopen: null };

/* The part of a history state that says a menu is open over the page: kept when the rest of the state is rewritten under it. */
function sheetMarks(state) {
  const marks = {};
  for (const m of sheetMenus) if (state?.[m.mark]) marks[m.mark] = true;
  return Object.keys(marks).length ? marks : null;
}

/* Opens and closes `menu` with its `backdrop` for the button `btn`: the classes the CSS moves them by, the drag, the tap on the backdrop,
   Escape, and a history entry with `{ [mark]: true }` on phone-width windows, so that back closes it. Opening one closes the others.
   `scroller` is the selector of the box of the rows; `reopen()` opens it for an entry the person went forward to, and says whether it did. */
function sheetAttachMenu({ menu, backdrop, btn, mark, scroller, reopen }) {
  const both = [menu, backdrop].filter(Boolean);
  const addClass = (...names) => both.forEach(el => el.classList.add(...names));
  const dropClass = (...names) => both.forEach(el => el.classList.remove(...names));
  let up = false, closing = false, timer = 0, onEnd = null;
  const isOpen = () => up && !closing;

  const clearInline = () => {
    menu.style.transform = '';
    if (backdrop) backdrop.style.opacity = '';
  };
  const cancelTransition = () => {
    clearTimeout(timer);
    timer = 0;
    if (onEnd) menu.removeEventListener('transitionend', onEnd);
    onEnd = null;
  };
  const afterTransition = done => {
    cancelTransition();
    const finish = () => { cancelTransition(); done(); };
    onEnd = e => { if (e.target === menu && e.propertyName === 'transform') finish(); };
    menu.addEventListener('transitionend', onEnd);
    timer = setTimeout(finish, NARROW_SLIDE_MS + 60);
  };
  const finishClose = () => {
    cancelTransition();
    up = closing = false;
    drag.drop();
    clearInline();
    dropClass('is-open', 'is-animating', 'is-dragging', 'is-closing');
    both.forEach(el => { el.hidden = true; });
  };
  const springOpen = () => {
    clearInline();
    dropClass('is-dragging', 'is-closing');
    if (!sheetAnimated()) {
      dropClass('is-animating');
      addClass('is-open');
      return;
    }
    addClass('is-animating', 'is-open');
    afterTransition(() => dropClass('is-animating'));
  };

  const open = ({ pushHistory = true } = {}) => {
    if (isOpen()) return;
    for (const m of sheetMenus) if (m !== self && m.isOpen()) m.close({ pop: true });
    const wasClosing = closing;
    cancelTransition();
    up = true;
    closing = false;
    drag.drop();
    clearInline();
    dropClass('is-dragging', 'is-closing');
    menu.hidden = false;
    if (backdrop) backdrop.hidden = !sheetEnabled();
    btn.setAttribute('aria-expanded', 'true');
    if (pushHistory && typeof isNarrowViewport === 'function' && isNarrowViewport()) {
      // A menu closed just before has called history.back() already: the entry is pushed when that popstate has come.
      if (sheetPop.pending) sheetPop.reopen = self;
      else if (!history.state?.[mark]) history.pushState({ ...(history.state || {}), [mark]: true }, '', location.href);
    }
    if (sheetAnimated() && !wasClosing) {
      dropClass('is-open');
      addClass('is-animating');
      void menu.offsetWidth;
    }
    springOpen();
  };

  /* `pop` takes the history entry away with it; not when back did already, or when a move is about to replace it. `steps` is how many
     entries go, for a caller that knows the one under it is of no use any more. */
  const close = ({ refocus = false, pop = true, immediate = false, steps = 1 } = {}) => {
    if (sheetPop.reopen === self) sheetPop.reopen = null;
    if (!isOpen()) {
      if (refocus && closing) btn.focus({ preventScroll: true });
      if (immediate || !closing) finishClose();
      return;
    }
    drag.drop();
    btn.setAttribute('aria-expanded', 'false');
    if (refocus) btn.focus({ preventScroll: true });
    if (pop && history.state?.[mark] && !sheetPop.pending) {
      sheetPop.pending = true;
      if (steps > 1) history.go(-steps);
      else history.back();
    }
    if (immediate || !sheetAnimated()) return finishClose();
    closing = true;
    clearInline();
    dropClass('is-dragging');
    addClass('is-animating', 'is-closing');
    void menu.offsetWidth;
    // Without .is-open neither takes presses any more: what is under a closing sheet is pressed, not the sheet.
    dropClass('is-open');
    afterTransition(finishClose);
  };

  const drag = sheetAttachDrag(menu, {
    isOpen,
    scrollers: target => [target?.closest?.(scroller)].filter(Boolean),
    onStart: cancelTransition,
    onMove: (offset, opacity) => {
      dropClass('is-animating');
      addClass('is-dragging');
      menu.style.transform = `translate3d(0, ${offset.toFixed(1)}px, 0)`;
      if (backdrop) backdrop.style.opacity = opacity.toFixed(3);
    },
    onSpring: springOpen,
    onDismiss: () => close({ refocus: true }),
  });

  backdrop?.addEventListener('click', e => {
    if (!isOpen()) return;
    e.preventDefault?.();
    close({ refocus: true });
  });
  backdrop?.addEventListener('touchstart', e => e.stopPropagation?.(), { passive: true });
  document.addEventListener('keydown', e => {
    if (!isOpen() || e.key !== 'Escape') return;
    if (e.isComposing || e.keyCode === 229) return;
    if (document.activeElement?.closest?.('.adj-terminal')) return;
    if (document.querySelector('dialog[open]')) return;
    e.preventDefault();
    e.stopPropagation();
    close({ refocus: true });
  });

  const self = {
    mark, menu, reopen, open, close, isOpen,
    isUp: () => up,
    /* Whether this click is the one a drag leaves behind (`sheetAttachDrag`). */
    takeClick: () => drag.takeClick(),
  };
  sheetMenus.push(self);
  return self;
}

/* Scrolls `box`, the rows of a menu, so that `row` is seen: the focus is given without scrolling, as the browser would scroll the page too. */
function sheetRevealRow(box, row) {
  if (!row || !box || box.scrollHeight <= box.clientHeight) return;
  if (typeof row.getBoundingClientRect !== 'function' || typeof box.getBoundingClientRect !== 'function') return;
  const r = row.getBoundingClientRect(), b = box.getBoundingClientRect();
  if (r.top < b.top) box.scrollTop -= b.top - r.top;
  else if (r.bottom > b.bottom) box.scrollTop += r.bottom - b.bottom;
}

/* The popstate of a closed menu's own `history.back()`. True when a menu opened meanwhile has taken it and has its entry now. */
function sheetConsumePopstate(state, same = true) {
  if (!sheetPop.pending) return false;
  sheetPop.pending = false;
  const m = sheetPop.reopen;
  sheetPop.reopen = null;
  if (!m || !same || !m.isOpen()) return false;
  if (typeof isNarrowViewport === 'function' && isNarrowViewport() && !state?.[m.mark]) {
    history.pushState({ ...(state || {}), [m.mark]: true }, '', location.href);
  }
  return true;
}

/* What a popstate is to the menus: back closes the one that is open, forward to its entry opens it. True when that was all of it;
   `same` is whether the address is still the one shown. */
function sheetPopstate(state, same) {
  if (sheetConsumePopstate(state, same)) return true;
  for (const m of sheetMenus) {
    const marked = !!state?.[m.mark];
    if (m.isOpen() && !marked) {
      m.close({ refocus: same && m.menu.contains(document.activeElement), pop: false });
      if (same) return true;
    } else if (same && marked && !m.isOpen() && m.reopen()) return true;
  }
  return false;
}

/* ── A native dialog as a sheet ── */

/* What always drags: the handle and the heading. */
const SHEET_GRIP_SEL = '.sheet-handle, .head, .qd-head';

/* Whether the dialog is drawn as a sheet now (sheet.css draws it under the same conditions). */
const sheetOn = dlg => sheetEnabled() && dlg.classList.contains('sheet-dialog');

/* Whether the sheet is still seen going down after `close()`, so that what it holds has to stay a little longer. */
const sheetLeaves = dlg => sheetOn(dlg) && sheetAnimated() && typeof CSS !== 'undefined' && CSS.supports('transition-behavior', 'allow-discrete');

/* The boxes between `target` and the dialog that scroll up and down. */
function sheetScrollers(target, dlg) {
  const boxes = [];
  for (let el = target; el && el !== dlg; el = el.parentElement) {
    if (el.scrollHeight > el.clientHeight + 1 && /^(auto|scroll)$/.test(getComputedStyle(el).overflowY)) boxes.push(el);
  }
  return boxes;
}

/* Binds the sheet's behavior to `dlg`, once. It does nothing while the dialog is not a sheet. `close()` is the dialog's own way out, for
   a drag down and a tap outside; `side` is `sheetAttachDrag`'s. */
function sheetAttachDialog(dlg, close, side) {
  const isOpen = () => dlg.open && sheetOn(dlg);
  const reset = () => {
    dlg.classList.remove('is-dragging');
    dlg.style.transform = '';
    dlg.style.removeProperty('--sheet-dim');
  };
  const drag = sheetAttachDrag(dlg, {
    isOpen,
    scrollers: target => sheetScrollers(target, dlg),
    // A field keeps its own gestures (the caret, a selection, a slider), and a page that is zoomed in is being looked around in.
    blocked: e => e.target === dlg || narrowSwipeFormTarget(e.target) || (window.visualViewport?.scale || 1) > 1.01,
    held: target => !target.closest?.(SHEET_GRIP_SEL) && narrowSwipeHasSelection(),
    onMove: (offset, opacity) => {
      dlg.classList.add('is-dragging');
      dlg.style.transform = `translate3d(0, ${offset.toFixed(1)}px, 0)`;
      dlg.style.setProperty('--sheet-dim', opacity.toFixed(3));
    },
    onSpring: reset,
    onDrop: reset,
    // Without its class and inline place first: the way out starts from where the finger left the sheet.
    onDismiss: () => { reset(); close(); },
    side,
  });
  dlg.addEventListener('close', () => {
    if (dlg.open) return;
    drag.drop();
    reset();
  });

  // A tap outside is pressed and let go there. The dialog is the target of both, as it is of a press inside that ends outside, so the
  // place decides. Not while the sheet comes up: the second tap of a double tap on what opened it is not meant for it.
  const outside = e => {
    if (e.target !== dlg) return false;
    const r = dlg.getBoundingClientRect();
    return e.clientY < r.top || e.clientY > r.bottom || e.clientX < r.left || e.clientX > r.right;
  };
  const moving = () => !!dlg.getAnimations?.().some(a => a.transitionProperty === 'transform');
  let pressed = false;
  dlg.addEventListener('pointerdown', e => { pressed = isOpen() && outside(e) && !moving(); });
  dlg.addEventListener('click', e => {
    const was = pressed;
    pressed = false;
    if (drag.takeClick()) {
      e.preventDefault();
      e.stopPropagation();
    } else if (was && isOpen() && outside(e)) close();
  }, true);

  // The software keyboard takes its room from the sheet, and the request's text grows as it is focused.
  const showField = () => {
    const field = document.activeElement;
    if (isOpen() && dlg.contains(field) && narrowSwipeFormTarget(field)) field.scrollIntoView({ block: 'nearest' });
  };
  window.addEventListener('resize', () => {
    if (!isOpen()) drag.drop();
    showField();
  });
  dlg.addEventListener('transitionend', e => { if (e.target !== dlg && e.propertyName === 'height') showField(); });
}
