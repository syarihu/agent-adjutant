/* ── Bottom sheets on phone-width windows (≤ 720px, browsers only) ────────────────────────────────────────────────────────────────
   What a sheet does under a finger, for 「その他」 (rail-more.js) and for the dialogs that open as one (sheet.css). `sheetAttachDrag`
   is the gesture alone: when a touch becomes a drag and whether letting go closes. `sheetAttachDialog` puts it on a native <dialog>,
   with the tap outside and the focused field kept in view. Closing stays the dialog's own `close()`, at once: sheet.css draws the way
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
