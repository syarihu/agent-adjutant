/* ── Motion: short, playful, never in the way ────────────────────────────────────────────────────────────────────────────────────
   What the page animates (a view rising, a card arriving, a card changing stage, a badge counting up, a toast, a dialog) shares this
   file's parts. The rules every motion keeps: nothing delays a click or hides content longer than the motion lasts, and with
   `prefers-reduced-motion: reduce` nothing moves at all. Without Element.animate the motion driven from here is skipped (no class,
   no clone, no animate() call: `motionCalm`), while the entrances that are CSS alone (dialogs, menus) still follow the media query.
   The one exception is a class replayed with `calmToo` (the board's jump `flash`): its CSS has its own reduced-motion version, so
   it is put on even then. The keyframes that are classes live in motion.css, inside a no-preference query. A board card's or a list row's entrance
   (from opacity 0) is not played on one holding the keyboard focus (`motionHolds`), and one that takes the focus while it plays is
   cut short: its focus ring would vanish. (The dialogs' CSS entrance is not guarded.)
   Nothing here touches the DOM when the script is read, so the tests can load it. */

/* Whether the page must stay still: reduced motion is asked for, or the engine cannot animate. */
function motionCalm() {
  if (typeof Element === 'undefined' || typeof Element.prototype.animate !== 'function') return true;
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/* The easing of a motion token. An engine that cannot parse the spring's linear() would make animate() throw: it gets a plain ease. */
function motionEasing(kind = 'spatial') {
  const css = getComputedStyle(document.documentElement);
  const token = css.getPropertyValue(`--md-sys-motion-spring-fast-${kind}`).trim();
  return token && CSS.supports('transition-timing-function', token) ? token : 'ease';
}
const springEasing = () => motionEasing('spatial');

/* `el.animate(frames, options)` unless the page must stay still (then null); a failure of the engine is not the page's failure. */
function motionAnimate(el, frames, options) {
  if (!el || motionCalm()) return null;
  try { return el.animate(frames, options); } catch { return null; }
}

/* Whether `el` has the keyboard focus, itself or inside it. */
const motionHolds = el => !!el && !!document.activeElement && el.contains(document.activeElement);

/* What each element's replays are still waiting on: el → (class → how to stop that replay). */
const motionReplays = new WeakMap();

/* Plays the keyframes of class `cls` on `el` once, again if it is already running: the class is taken off, the page is made to
   notice, and it is put back. It is taken off at animationend, or after `ms` plus a little when that event never comes (the element
   was hidden, the animation cancelled), so a stale class cannot replay later. A replay of the same class first ends the one before
   it, whose timer would otherwise take the class off in the middle of the new one. `cutOnFocus` ends it as soon as the element or
   something in it takes the focus. `calmToo` plays it even when the page is calm, for a class whose CSS has its own reduced-motion
   version. */
function replayClass(el, cls, ms = 400, { cutOnFocus = false, calmToo = false } = {}) {
  if (!el || (!calmToo && motionCalm())) return;
  let mine = motionReplays.get(el);
  if (!mine) motionReplays.set(el, mine = new Map());
  mine.get(cls)?.();
  el.classList.remove(cls);
  void el.offsetWidth;
  el.classList.add(cls);
  let timer = null;
  const end = () => {
    clearTimeout(timer);
    el.removeEventListener('animationend', onEnd);
    el.removeEventListener('focusin', end);
    el.classList.remove(cls);
    if (mine.get(cls) === end) mine.delete(cls);
  };
  const onEnd = e => { if (e.target === el) end(); };
  mine.set(cls, end);
  el.addEventListener('animationend', onEnd);
  // For an entrance from opacity 0 on something that can take the focus: the focus ring must not be under the fade.
  if (cutOnFocus) el.addEventListener('focusin', end);
  timer = setTimeout(end, ms + 100);
}

/* The keys of `nextKeys` that were not in `prev` (a Set), for what has just arrived. Empty when there is no earlier set to compare
   with (the first drawing, or one that was reset): everything on the page would be "new". */
function diffKeys(prev, nextKeys) {
  // An empty earlier set is a first drawing too: a board switch draws an empty state before its data arrives, and that must not pop everything in.
  if (!prev || !prev.size) return [];
  return [...nextKeys].filter(k => !prev.has(k));
}

/* What changed between two maps of key → stage: `appeared` (keys not there before), `moved` ({ key, from, to } of those whose stage
   differs) and `finished` (the keys that moved into 'done'). Keys that went are ignored. Empty when there is no earlier map. */
function stageDiff(prev, next) {
  // Empty earlier map: see diffKeys.
  const out = { appeared: [], moved: [], finished: [] };
  if (!prev || !prev.size || !next) return out;
  for (const [key, to] of next) {
    if (!prev.has(key)) { out.appeared.push(key); continue; }
    const from = prev.get(key);
    if (from === to) continue;
    out.moved.push({ key, from, to });
    if (to === 'done') out.finished.push(key);
  }
  return out;
}

/* What a drawing remembers between two of its drawings: `motionTrack(name, sig, next)` stores `next` (a Map) and gives back the
   previous one, or null when `sig` (what the drawing is of: the organisation, the filter, the view) is not the one it was stored
   with. A change of `sig` is a reset, so switching what is shown never plays as if things had arrived. `motionForget` is a reset. */
const motionMemo = new Map();
function motionTrack(name, sig, next) {
  const had = motionMemo.get(name);
  motionMemo.set(name, { sig, value: next });
  return had && had.sig === sig ? had.value : null;
}
function motionForget(name) { motionMemo.delete(name); }

/* A count that has just gone up: true when `n` is more than the last one stored under `name` for the same `sig`. The first value
   after a reset is never one. */
function motionCountedUp(name, sig, n) {
  const had = motionMemo.get(name);
  motionMemo.set(name, { sig, value: n });
  return !!had && had.sig === sig && n > had.value;
}

/* The fixed layer that clones and bursts fly in: over the page, ignoring the pointer, and not read out. */
function motionLayer() {
  let el = document.getElementById('motion-layer');
  if (!el) {
    el = document.createElement('div');
    el.id = 'motion-layer';
    el.setAttribute('aria-hidden', 'true');
    document.body.appendChild(el);
  }
  return el;
}

/* Whether a rect is on screen at all (an element in a column scrolled out of sight is not worth flying to). */
const motionOnScreen = r => !!r && r.width > 0 && r.height > 0 && r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;

/* A screen comes into view: it rises a little while it fades in. `els` are the containers shown (hidden ones are skipped). `fade`
   makes it opacity only, for what hosts the terminal: a transform there would show in xterm's fit. */
function motionEnter(els, { fade = false } = {}) {
  const easing = motionEasing('effects');
  for (const el of els) {
    // getClientRects, not offsetParent: a shown panel that is position: fixed (the narrow layout) has no offsetParent either.
    if (!el || el.hidden || !el.getClientRects().length) continue;
    const from = fade ? { opacity: 0 } : { opacity: 0, transform: 'translateY(12px)' };
    const to = fade ? { opacity: 1 } : { opacity: 1, transform: 'none' };
    motionAnimate(el, [from, to], { duration: 500, easing });
  }
}

/* The cards or rows that came to the board pop in. */
function motionPopIn(els) {
  const easing = motionEasing('effects');
  for (const el of els) {
    const anim = motionAnimate(el, [{ opacity: 0, transform: 'scale(.94)' }, { opacity: 1, transform: 'none' }], { duration: 400, easing });
    if (anim) motionCutOnFocus(el, () => anim.cancel(), 400);
  }
}

/* Runs `cut` once if `el` (or something in it) takes the focus within `ms`; the listener goes either way after that. */
function motionCutOnFocus(el, cut, ms) {
  let timer = null;
  const stop = () => { clearTimeout(timer); el.removeEventListener('focusin', onFocus); };
  const onFocus = () => { stop(); cut(); };
  el.addEventListener('focusin', onFocus);
  timer = setTimeout(stop, ms + 100);
  return stop;
}

/* A card that changed stage flies from where it was to where it is now (`from`, `to`: rects). It flies as a clone in the fixed layer,
   since a column scrolls and would cut it off; the card itself is already in its place, shown again as the clone lands. `ghost` is
   what stands for a row, whose grid cannot be cloned out of its list. Returns how long the flight takes (0: none). */
function motionFly(el, from, to, ghost = false) {
  const dx = from.left - to.left, dy = from.top - to.top;
  if (!dx && !dy) return 0;
  const duration = 500;
  const clone = ghost ? document.createElement('div') : el.cloneNode(true);
  if (ghost) {
    clone.className = 'mo-ghost-row';
    clone.textContent = el.querySelector('.title')?.textContent || '';
  } else {
    clone.removeAttribute('id');
    for (const x of clone.querySelectorAll('[id]')) x.removeAttribute('id');
    clone.classList.remove('selected', 'flash');
  }
  clone.setAttribute('aria-hidden', 'true');
  clone.setAttribute('inert', '');
  clone.removeAttribute('tabindex');
  for (const x of clone.querySelectorAll('[tabindex]')) x.removeAttribute('tabindex');
  Object.assign(clone.style, { position: 'fixed', left: `${to.left}px`, top: `${to.top}px`, width: `${to.width}px`, height: `${to.height}px`, margin: '0', pointerEvents: 'none', boxSizing: 'border-box' });
  motionLayer().appendChild(clone);
  const easing = motionEasing('spatial');
  const flight = motionAnimate(clone, [{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], { duration, easing });
  if (!flight) { clone.remove(); return 0; }
  // The real card shows as the clone lands, and is never hidden past the flight.
  const fade = motionAnimate(el, [{ opacity: 0 }, { opacity: 0, offset: .7 }, { opacity: 1 }], { duration });
  let stopWatch = () => {};
  const end = () => { stopWatch(); clone.remove(); };
  // The card takes the focus mid-flight (a Tab): it is shown at once, and the clone goes, so the focus ring is on the card.
  stopWatch = motionCutOnFocus(el, () => { fade?.cancel(); flight.cancel(); end(); }, duration + 300);
  flight.onfinish = end;
  flight.oncancel = end;
  setTimeout(end, duration + 300);
  return duration;
}

/* A card that was finished: a check that bounces and a few bits of paper, in a container over the card that is gone after. `delay`
   waits for the card's flight to land. */
function motionCelebrate(rect, delay = 0) {
  if (motionCalm()) return;
  const box = document.createElement('div');
  box.className = 'mo-burst';
  Object.assign(box.style, { left: `${rect.left}px`, top: `${rect.top}px`, width: `${rect.width}px`, height: `${rect.height}px` });
  const check = document.createElement('span');
  check.className = 'material-symbols-outlined mo-burst-check';
  check.textContent = 'check_circle';
  box.appendChild(check);
  const colors = ['primary', 'success', 'warning', 'error'];
  const confetti = [];
  for (let i = 0; i < 8; i++) {
    const bit = document.createElement('span');
    bit.className = 'mo-confetti';
    bit.style.background = `var(--md-sys-color-${colors[i % colors.length]})`;
    box.appendChild(bit);
    confetti.push(bit);
  }
  motionLayer().appendChild(box);
  const easing = motionEasing('spatial');
  motionAnimate(check, [
    { transform: 'scale(.4) rotate(-20deg)', opacity: 0 },
    { transform: 'scale(1.2) rotate(4deg)', opacity: 1, offset: .6 },
    { transform: 'none', opacity: 1 },
  ], { duration: 420, easing, delay, fill: 'backwards' });
  confetti.forEach((bit, i) => {
    const a = Math.PI * 2 * i / 8 + Math.random() * .4;
    const r = 30 + Math.random() * 24;
    motionAnimate(bit, [
      { transform: 'translate(0, 0) rotate(0deg)', opacity: 1 },
      { transform: `translate(${Math.cos(a) * r}px, ${Math.sin(a) * r - 10}px) rotate(${Math.random() * 360}deg)`, opacity: 0 },
    ], { duration: 700, easing: 'cubic-bezier(.2, .7, .3, 1)', delay, fill: 'both' });
  });
  setTimeout(() => box.remove(), delay + 900);
}

/* ── Phone-width list/detail slide transitions (shell.css) ───────────────────────────────────────────────────────────────────────
   Drives #side-list and #app-main via transform and --narrow-scrim opacity only, so list scroll position, input drafts and open
   terminals survive the movement. `narrowSlideSetProgress(p)` and `narrowSlideFinish(detail)` let a drag gesture drive the same
   panes and hand them back to finish animating. Nothing touches the DOM at load time. */
const NARROW_SLIDE_MS = 280;
const NARROW_SLIDE_PARALLAX = 26;
const NARROW_SLIDE_SCRIM = 0.16;
const NARROW_SWIPE_EDGE_GUARD_PX = 24;
const NARROW_SWIPE_THRESHOLD = 0.3;
const NARROW_SWIPE_VELOCITY = 0.45;
const NARROW_SWIPE_MIN_FLICK_PX = 36;
const NARROW_SWIPE_LOCK_PX = 8;
const NARROW_SWIPE_AXIS_RATIO = 0.9;
const NARROW_SWIPE_SAMPLE_WINDOW_MS = 120;
const narrowSlideState = { key: null, detail: false, active: false, holdEmpty: false, timer: 0, onEnd: null, resizePending: false, cancelDrag: null };
const narrowLast = new Map();
const narrowDetailSnapshots = new Map();
const NARROW_PREVIEW_MAX_NODES = 1500;
const NARROW_PREVIEW_MAX_BYTES = 250000;
const NARROW_PREVIEW_SCROLL_SEL = '.pc-list, .task-read-body, .cd-index, .wk-term-ask';

function narrowSnapshotKey(item) {
  if (!item) return null;
  if (item.kind === 'pr') return `pr:${item.id}`;
  if (item.kind === 'todo') return `todo:${item.key}`;
  return `${item.board}/${item.task}`;
}

function narrowLastRemember(listKey, item) {
  if (!listKey || !item) return;
  const nextKey = narrowSnapshotKey(item);
  const prevSnap = narrowDetailSnapshots.get(listKey);
  if (prevSnap && prevSnap.itemKey !== nextKey) narrowDetailSnapshots.delete(listKey);
  narrowLast.set(listKey, item);
}

function narrowLastGet(listKey) {
  return listKey ? (narrowLast.get(listKey) || null) : null;
}

function narrowLastForget(listKey) {
  if (listKey) {
    narrowLast.delete(listKey);
    narrowDetailSnapshots.delete(listKey);
  }
}

function narrowLastClear() {
  narrowLast.clear();
  narrowDetailSnapshots.clear();
}

function narrowSnapshotGet(listKey, itemKey) {
  const snap = narrowDetailSnapshots.get(listKey);
  if (!snap || (itemKey && snap.itemKey !== itemKey)) return null;
  return snap;
}

function narrowSnapshotCapture(listKey) {
  if (typeof document === 'undefined') return;
  if (listKey !== 'work:task' && listKey !== 'work:review') return;
  const last = narrowLastGet(listKey);
  const itemKey = narrowSnapshotKey(last);
  if (!itemKey) return;
  const el = document.getElementById('wk-term');
  if (!el || typeof el.cloneNode !== 'function') return;
  // Skip cloning a live terminal screen (canvas cannot be faithfully cloned).
  const chatEl = document.getElementById('wk-term-chat');
  const chatVisible = !!chatEl && !chatEl.hidden && (chatEl.children?.length || 0) > 0;
  if (listKey === 'work:task' && !chatVisible && el.querySelector?.('canvas')) {
    narrowDetailSnapshots.delete(listKey);
    return;
  }
  const allCount = el.querySelectorAll?.('*')?.length ?? 0;
  const byteLen = (el.innerHTML || '').length;
  if (allCount > NARROW_PREVIEW_MAX_NODES || byteLen > NARROW_PREVIEW_MAX_BYTES) {
    narrowDetailSnapshots.delete(listKey);
    return;
  }
  const srcAll = el.querySelectorAll ? [...el.querySelectorAll('*')] : [];
  const clone = el.cloneNode(true);
  const dstAll = clone.querySelectorAll ? [...clone.querySelectorAll('*')] : [];
  // Bind scrollTop directly onto each cloned element before removing hidden nodes, so index shifts (e.g. empty .wk-term-ask) never misalign scrollTop.
  if (srcAll.length === dstAll.length) {
    const toRemove = [];
    for (let i = 0; i < srcAll.length; i++) {
      const hidden = typeof getComputedStyle === 'function' && getComputedStyle(srcAll[i]).display === 'none';
      if (hidden) {
        toRemove.push(dstAll[i]);
      } else if (srcAll[i].matches?.(NARROW_PREVIEW_SCROLL_SEL) && (srcAll[i].scrollTop || 0) > 0) {
        dstAll[i].setAttribute?.('data-narrow-scroll-top', String(srcAll[i].scrollTop));
      }
    }
    for (const node of toRemove) node.remove?.();
  }
  clone.removeAttribute?.('id');
  for (const x of clone.querySelectorAll?.('[id]') || []) x.removeAttribute?.('id');
  for (const x of clone.querySelectorAll?.('canvas, script') || []) x.remove?.();
  clone.setAttribute?.('inert', '');
  clone.setAttribute?.('aria-hidden', 'true');
  narrowDetailSnapshots.set(listKey, { itemKey, node: clone });
}

function narrowPreviewClear() {
  if (typeof document === 'undefined') return;
  document.getElementById('narrow-preview')?.remove?.();
}

function narrowPreviewShow(content) {
  if (typeof document === 'undefined') return;
  if (!content) {
    narrowPreviewClear();
    return;
  }
  const appMain = document.getElementById('app-main');
  if (!appMain) return;
  let el = document.getElementById('narrow-preview');
  if (!el) {
    el = document.createElement('div');
    el.id = 'narrow-preview';
    el.className = 'narrow-preview';
    el.setAttribute('inert', '');
    el.setAttribute('aria-hidden', 'true');
    appMain.appendChild(el);
  }
  if (typeof content === 'object' && content.node) {
    el.innerHTML = '';
    const clone = content.node.cloneNode(true);
    el.appendChild(clone);
    for (const dst of clone.querySelectorAll ? [...clone.querySelectorAll('[data-narrow-scroll-top]')] : []) {
      const top = Number(dst.getAttribute?.('data-narrow-scroll-top'));
      if (top > 0) dst.scrollTop = top;
      dst.removeAttribute?.('data-narrow-scroll-top');
    }
  } else {
    el.innerHTML = String(content);
  }
}

function narrowSlideOnCancelDrag(fn) {
  narrowSlideState.cancelDrag = typeof fn === 'function' ? fn : null;
}

function narrowSlideNotifyCancelDrag() {
  narrowSlideState.cancelDrag?.();
}

function narrowSlideEnabled() {
  return typeof document !== 'undefined' && document.documentElement?.dataset?.shell !== 'app';
}

function narrowSlideCalm() {
  if (!narrowSlideEnabled()) return true;
  return typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
}

function narrowSlideElements() {
  if (typeof document === 'undefined') return { sideList: null, appMain: null };
  return {
    sideList: document.getElementById('side-list'),
    appMain: document.getElementById('app-main'),
  };
}

function narrowSlideClearInline(sideList, appMain) {
  if (sideList) {
    sideList.style.transform = '';
    sideList.style.removeProperty('--narrow-scrim');
  }
  if (appMain) appMain.style.transform = '';
}

function narrowSlideSetInert(sideList, appMain, detail, active) {
  if (!active) {
    sideList?.removeAttribute('inert');
    sideList?.removeAttribute('aria-hidden');
    appMain?.removeAttribute('inert');
    appMain?.removeAttribute('aria-hidden');
    return;
  }
  if (detail) {
    sideList?.setAttribute('inert', '');
    sideList?.setAttribute('aria-hidden', 'true');
    appMain?.removeAttribute('inert');
    appMain?.removeAttribute('aria-hidden');
  } else {
    appMain?.setAttribute('inert', '');
    appMain?.setAttribute('aria-hidden', 'true');
    sideList?.removeAttribute('inert');
    sideList?.removeAttribute('aria-hidden');
  }
}

function narrowSlideCancelTimer(appMain) {
  if (narrowSlideState.timer) {
    clearTimeout(narrowSlideState.timer);
    narrowSlideState.timer = 0;
  }
  if (narrowSlideState.onEnd && appMain) {
    appMain.removeEventListener('transitionend', narrowSlideState.onEnd);
  }
  narrowSlideState.onEnd = null;
}

function narrowSlideHoldingEmpty() {
  return !!narrowSlideState.holdEmpty;
}

function narrowSlideBeginClosing(key) {
  if (!narrowSlideState.active || narrowSlideCalm()) return false;
  if (!key || !key.startsWith('work:')) return false;
  if (narrowSlideState.key !== key || !narrowSlideState.detail) return false;
  narrowSlideState.holdEmpty = true;
  return true;
}

function narrowSlideFlushEmpty() {
  if (!narrowSlideState.holdEmpty) return;
  const sameEmpty = typeof nav !== 'undefined' && !nav.task;
  if (sameEmpty) narrowSnapshotCapture(narrowSlideState.key);
  narrowSlideState.holdEmpty = false;
  if (sameEmpty || (typeof view !== 'undefined' && view !== 'work')) {
    if (typeof clearPersonaChat === 'function') clearPersonaChat();
  }
  if (sameEmpty && typeof renderWorkTerm === 'function') {
    renderWorkTerm();
  }
}

function narrowSlideClear() {
  const { sideList, appMain } = narrowSlideElements();
  narrowSlideNotifyCancelDrag();
  narrowPreviewClear();
  narrowSlideCancelTimer(appMain);
  if (typeof document !== 'undefined' && document.body) {
    document.body.classList.remove('narrow-sliding', 'narrow-dragging');
  }
  narrowSlideClearInline(sideList, appMain);
  narrowSlideFlushEmpty();
}

function narrowSlideMarkResize() {
  narrowSlideState.resizePending = true;
}

function narrowSlideFlushResize(detail) {
  if (!detail || !narrowSlideState.resizePending) return;
  narrowSlideState.resizePending = false;
  if (typeof workTerm === 'undefined' || !workTerm?.term || workTerm.ended != null) return;
  const host = typeof document !== 'undefined' ? document.getElementById('wk-term-host') : null;
  if (!host || host.hasAttribute('inert') || host.closest?.('[inert]')) return;
  workTerm.term.fit?.();
}

/* Position both panes for a drag progress p in [0, 1] (0 = list shown, 1 = detail shown). */
function narrowSlideSetProgress(p) {
  if (!narrowSlideEnabled() || !narrowSlideState.active) return;
  const { sideList, appMain } = narrowSlideElements();
  if (!sideList || !appMain || !document.body) return;
  const clamped = Math.max(0, Math.min(1, Number(p) || 0));
  narrowSlideCancelTimer(appMain);
  document.body.classList.remove('narrow-sliding');
  document.body.classList.add('narrow-dragging');
  appMain.style.transform = `translate3d(${((1 - clamped) * 100).toFixed(2)}%, 0, 0)`;
  sideList.style.transform = `translate3d(${(-NARROW_SLIDE_PARALLAX * clamped).toFixed(2)}%, 0, 0)`;
  sideList.style.setProperty('--narrow-scrim', (NARROW_SLIDE_SCRIM * clamped).toFixed(3));
}

function narrowSlideAnimate(detail, { fromDrag = false } = {}) {
  const { sideList, appMain } = narrowSlideElements();
  const body = typeof document !== 'undefined' ? document.body : null;
  if (!body) return;
  if (!sideList || !appMain || narrowSlideCalm()) {
    narrowSlideClear();
    body.classList.toggle('narrow-detail', detail);
    narrowSlideSetInert(sideList, appMain, detail, true);
    narrowSlideFlushResize(detail);
    return;
  }
  narrowSlideCancelTimer(appMain);
  narrowSlideSetInert(sideList, appMain, detail, true);
  body.classList.add('narrow-sliding');
  if (fromDrag) {
    void appMain.offsetWidth;
    body.classList.remove('narrow-dragging');
    narrowSlideClearInline(sideList, appMain);
    body.classList.toggle('narrow-detail', detail);
  } else {
    body.classList.remove('narrow-dragging');
    void appMain.offsetWidth;
    body.classList.toggle('narrow-detail', detail);
  }
  const finish = () => {
    narrowSlideCancelTimer(appMain);
    body.classList.remove('narrow-sliding', 'narrow-dragging');
    narrowSlideClearInline(sideList, appMain);
    narrowPreviewClear();
    narrowSlideFlushEmpty();
    narrowSlideFlushResize(narrowSlideState.detail);
  };
  const onEnd = e => {
    if (e.target === appMain && e.propertyName === 'transform') finish();
  };
  narrowSlideState.onEnd = onEnd;
  appMain.addEventListener('transitionend', onEnd);
  narrowSlideState.timer = setTimeout(finish, NARROW_SLIDE_MS + 60);
}

/* Hand back from a drag gesture to animate to `detail` (true = detail open, false = back to list). */
function narrowSlideFinish(detail) {
  if (!narrowSlideEnabled() || !narrowSlideState.active) {
    narrowSlideClear();
    return;
  }
  const next = !!detail;
  // Arm holdEmpty before flipping detail=false so a follow-up popstate/go() keeps the viewed detail mounted while sliding out.
  if (!next && narrowSlideState.detail && narrowSlideState.key?.startsWith('work:')) {
    narrowSlideBeginClosing(narrowSlideState.key);
  }
  narrowSlideState.detail = next;
  narrowSlideAnimate(next, { fromDrag: true });
}

function narrowSlideSync(key, detail, { narrow = false, enabled = narrowSlideEnabled(), fromDrag = false } = {}) {
  const { sideList, appMain } = narrowSlideElements();
  const body = typeof document !== 'undefined' ? document.body : null;
  if (!body) return;
  const nextDetail = !!detail;
  const active = !!(narrow && enabled && key);
  narrowSlideState.active = active;
  if (!active) {
    narrowSlideClear();
    body.classList.toggle('narrow-detail', !!(narrow && nextDetail));
    narrowSlideSetInert(sideList, appMain, false, false);
    narrowSlideState.key = key;
    narrowSlideState.detail = nextDetail;
    narrowSlideState.resizePending = false;
    return;
  }
  const prevKey = narrowSlideState.key;
  const prevDetail = narrowSlideState.detail;
  narrowSlideState.key = key;
  narrowSlideState.detail = nextDetail;
  if (nextDetail) narrowSlideState.holdEmpty = false;
  if (prevKey !== null && prevKey === key && prevDetail !== nextDetail) {
    narrowSlideNotifyCancelDrag();
    narrowSlideAnimate(nextDetail, { fromDrag: fromDrag || body.classList.contains('narrow-dragging') });
  } else if (prevKey !== key || fromDrag) {
    narrowSlideClear();
    body.classList.toggle('narrow-detail', nextDetail);
    narrowSlideSetInert(sideList, appMain, nextDetail, true);
    narrowSlideFlushResize(nextDetail);
  } else if (!body.classList.contains('narrow-dragging')) {
    body.classList.toggle('narrow-detail', nextDetail);
    narrowSlideSetInert(sideList, appMain, nextDetail, true);
  }
}

/* ── Phone-width swipe gestures (#app-main right-to-back, #side-list left-to-forward) ─────────────────────────────────────────────
   Follows the finger horizontally across いまの仕事, TODO, and レビュー panes, driving `narrowSlideSetProgress(p)` and handing back
   via `narrowSlideFinish()` + `mobileBackToList()` (back) or `narrowForwardTarget()` (forward).
   Nothing touches the DOM until `narrowSwipeAttach()` is called. */
let narrowSwipeBoundEl = null;
let narrowSwipeBoundListEl = null;

function narrowSwipeNow() {
  return typeof performance !== 'undefined' && typeof performance.now === 'function' ? performance.now() : Date.now();
}

function narrowSwipePushSample(samples, offset, now = narrowSwipeNow()) {
  samples.push({ x: offset, t: now });
  while (samples.length > 2 && now - samples[0].t > NARROW_SWIPE_SAMPLE_WINDOW_MS) {
    samples.shift();
  }
}

function narrowSwipeShouldDismiss(samples, extent, now = narrowSwipeNow()) {
  if (!samples || !samples.length) return false;
  const last = samples[samples.length - 1];
  const first = samples[0];
  const dt = Math.max(1, last.t - first.t);
  const stale = now - last.t > NARROW_SWIPE_SAMPLE_WINDOW_MS;
  const velocity = stale ? 0 : (last.x - first.x) / dt;
  const ratio = last.x / Math.max(1, extent);
  return ratio >= NARROW_SWIPE_THRESHOLD || (velocity >= NARROW_SWIPE_VELOCITY && last.x > NARROW_SWIPE_MIN_FLICK_PX);
}

function narrowSwipeHasHorizontalScroll(el, stopEl) {
  let cur = el;
  while (cur && cur !== stopEl) {
    if (cur.scrollWidth > cur.clientWidth + 1 && typeof getComputedStyle === 'function') {
      const ox = getComputedStyle(cur).overflowX;
      if (ox === 'auto' || ox === 'scroll') return true;
    }
    cur = cur.parentElement;
  }
  return false;
}

function narrowSwipeHasSelection() {
  if (typeof getSelection !== 'function') return false;
  const sel = getSelection();
  return !!sel && !sel.isCollapsed;
}

function narrowSwipeFormTarget(target) {
  if (!target) return false;
  if (target.isContentEditable) return true;
  return !!target.closest?.('input, textarea, select, [contenteditable="true"]');
}

function narrowSwipeBlockedTarget(target) {
  return narrowSwipeFormTarget(target) || !!target?.closest?.('.adj-terminal, .pc-skills');
}

function narrowSwipeBlurInput(appMain) {
  const active = typeof document !== 'undefined' ? document.activeElement : null;
  if (active && appMain?.contains?.(active) && narrowSwipeFormTarget(active)) {
    active.blur?.();
  }
}

function narrowSwipeBindTarget(target, onMove, onEnd, onCancel) {
  if (!target || typeof target.addEventListener !== 'function') return () => {};
  target.addEventListener('touchmove', onMove, { passive: false });
  target.addEventListener('touchend', onEnd, { passive: true });
  target.addEventListener('touchcancel', onCancel, { passive: true });
  let bound = true;
  return () => {
    if (!bound) return;
    bound = false;
    target.removeEventListener?.('touchmove', onMove, { passive: false });
    target.removeEventListener?.('touchend', onEnd, { passive: true });
    target.removeEventListener?.('touchcancel', onCancel, { passive: true });
  };
}

function narrowSwipeAttach() {
  if (typeof document === 'undefined') return;
  const appMain = document.getElementById('app-main');
  const sideList = document.getElementById('side-list');
  let drag = null;
  let fwdDrag = null;
  let suppressListClickUntil = 0;

  const releaseBack = d => {
    d?.unbind?.();
    if (d) d.unbind = null;
  };
  const releaseFwd = d => {
    d?.unbind?.();
    if (d) d.unbind = null;
  };

  const cancelAll = () => {
    releaseBack(drag);
    releaseFwd(fwdDrag);
    drag = null;
    fwdDrag = null;
    narrowPreviewClear();
  };

  if (appMain && narrowSwipeBoundEl !== appMain) {
    narrowSwipeBoundEl = appMain;
    narrowSlideOnCancelDrag(cancelAll);

    const cancelAndSpringBack = () => {
      if (!drag) return;
      const d = drag;
      drag = null;
      releaseBack(d);
      if (d.locked && narrowSlideState.active && narrowSlideState.key === d.key) {
        narrowSlideFinish(true);
      }
    };

    const onBackMove = e => {
      if (!drag) return;
      if (!e.touches || e.touches.length !== 1) {
        cancelAndSpringBack();
        return;
      }
      if (!narrowSlideState.active || !narrowSlideState.detail || narrowSlideState.key !== drag.key) {
        const d = drag;
        drag = null;
        releaseBack(d);
        return;
      }
      const t = e.touches[0];
      const dx = t.clientX - drag.startX;
      const dy = t.clientY - drag.startY;
      if (!drag.locked) {
        if (Math.hypot(dx, dy) < NARROW_SWIPE_LOCK_PX) return;
        if (Math.abs(dy) > Math.abs(dx) * NARROW_SWIPE_AXIS_RATIO || dx <= 0) {
          const d = drag;
          drag = null;
          releaseBack(d);
          return;
        }
        if (narrowSwipeHasSelection()) {
          const d = drag;
          drag = null;
          releaseBack(d);
          return;
        }
        drag.locked = true;
      }
      e.preventDefault();
      const clamped = Math.max(0, dx);
      const p = Math.max(0, Math.min(1, 1 - clamped / drag.width));
      narrowSwipePushSample(drag.samples, clamped);
      narrowSlideSetProgress(p);
    };

    const onBackEnd = () => {
      if (!drag) return;
      const d = drag;
      drag = null;
      releaseBack(d);
      if (!d.locked) return;
      if (!narrowSlideState.active || !narrowSlideState.detail || narrowSlideState.key !== d.key) return;
      const shouldBack = narrowSwipeShouldDismiss(d.samples, d.width);
      if (shouldBack) {
        narrowSwipeBlurInput(appMain);
        narrowSlideFinish(false);
        if (typeof mobileBackToList === 'function') mobileBackToList();
      } else {
        narrowSlideFinish(true);
      }
    };

    appMain.addEventListener('touchstart', e => {
      if (!e.touches || e.touches.length !== 1) {
        cancelAndSpringBack();
        return;
      }
      if (!narrowSlideState.active || !narrowSlideState.detail || narrowSlideCalm()) return;
      if (document.body?.classList?.contains('narrow-sliding')) return;
      if (typeof dialogStack !== 'undefined' && dialogStack.isOpen?.()) return;
      if (typeof railMoreOpen === 'function' && railMoreOpen()) return;
      const t = e.touches[0];
      if (t.clientX < NARROW_SWIPE_EDGE_GUARD_PX) return;
      if (narrowSwipeBlockedTarget(e.target)) return;
      if (narrowSwipeHasHorizontalScroll(e.target, appMain)) return;
      if (narrowSwipeHasSelection()) return;
      releaseBack(drag);
      const width = appMain.clientWidth || (typeof innerWidth === 'number' ? innerWidth : 0) || 1;
      // Attach move/end/cancel directly to the touchstart target so detached DOM nodes (from innerHTML redraws) still finish the gesture.
      const touchTarget = e.target && typeof e.target.addEventListener === 'function' ? e.target : appMain;
      drag = {
        startX: t.clientX,
        startY: t.clientY,
        locked: false,
        width,
        key: narrowSlideState.key,
        samples: [{ x: 0, t: narrowSwipeNow() }],
        unbind: narrowSwipeBindTarget(touchTarget, onBackMove, onBackEnd, cancelAndSpringBack),
      };
    }, { passive: true });
  }

  if (sideList && narrowSwipeBoundListEl !== sideList) {
    narrowSwipeBoundListEl = sideList;
    if (!appMain) narrowSlideOnCancelDrag(cancelAll);

    const cancelForwardAndSpringBack = () => {
      if (!fwdDrag) return;
      const d = fwdDrag;
      fwdDrag = null;
      releaseFwd(d);
      if (d.locked && narrowSlideState.active && !narrowSlideState.detail && narrowSlideState.key === d.key) {
        narrowSlideFinish(false);
      } else {
        narrowPreviewClear();
      }
    };

    const onFwdMove = e => {
      if (!fwdDrag) return;
      if (!e.touches || e.touches.length !== 1) {
        cancelForwardAndSpringBack();
        return;
      }
      if (!narrowSlideState.active || narrowSlideState.detail || narrowSlideState.key !== fwdDrag.key) {
        cancelForwardAndSpringBack();
        return;
      }
      const t = e.touches[0];
      const dx = t.clientX - fwdDrag.startX;
      const dy = t.clientY - fwdDrag.startY;
      if (!fwdDrag.locked) {
        if (Math.hypot(dx, dy) < NARROW_SWIPE_LOCK_PX) return;
        if (Math.abs(dy) > Math.abs(dx) * NARROW_SWIPE_AXIS_RATIO || dx >= 0) {
          const d = fwdDrag;
          fwdDrag = null;
          releaseFwd(d);
          return;
        }
        if (narrowSwipeHasSelection() || !fwdDrag.target.isCurrent()) {
          const d = fwdDrag;
          fwdDrag = null;
          releaseFwd(d);
          return;
        }
        fwdDrag.locked = true;
        narrowPreviewShow(fwdDrag.target.preview());
      }
      e.preventDefault();
      const clamped = Math.max(0, -dx);
      const p = Math.max(0, Math.min(1, clamped / fwdDrag.width));
      narrowSwipePushSample(fwdDrag.samples, clamped);
      narrowSlideSetProgress(p);
    };

    const onFwdEnd = () => {
      if (!fwdDrag) return;
      const d = fwdDrag;
      fwdDrag = null;
      releaseFwd(d);
      if (!d.locked) return;
      suppressListClickUntil = narrowSwipeNow() + 400;
      if (!narrowSlideState.active || narrowSlideState.detail || narrowSlideState.key !== d.key) {
        narrowPreviewClear();
        return;
      }
      const shouldOpen = narrowSwipeShouldDismiss(d.samples, d.width) && d.target.isCurrent();
      if (shouldOpen) {
        narrowSwipeBlurInput(sideList);
        narrowSlideFinish(true);
        d.target.open();
        narrowPreviewClear();
      } else {
        narrowSlideFinish(false);
      }
    };

    sideList.addEventListener('click', e => {
      if (narrowSwipeNow() <= suppressListClickUntil) {
        e.preventDefault();
        e.stopPropagation();
      }
    }, true);

    sideList.addEventListener('touchstart', e => {
      if (!e.touches || e.touches.length !== 1) {
        cancelForwardAndSpringBack();
        return;
      }
      if (!narrowSlideState.active || narrowSlideState.detail || narrowSlideCalm()) return;
      if (document.body?.classList?.contains('narrow-sliding')) return;
      if (typeof dialogStack !== 'undefined' && dialogStack.isOpen?.()) return;
      if (typeof railMoreOpen === 'function' && railMoreOpen()) return;
      const t = e.touches[0];
      const rect = typeof sideList.getBoundingClientRect === 'function' ? sideList.getBoundingClientRect() : null;
      const width = sideList.clientWidth || (typeof innerWidth === 'number' ? innerWidth : 0) || 1;
      const rightEdge = rect && rect.right > 0 ? rect.right : (typeof innerWidth === 'number' && innerWidth > 0 ? innerWidth : width);
      if (t.clientX > rightEdge - NARROW_SWIPE_EDGE_GUARD_PX) return;
      if (narrowSwipeBlockedTarget(e.target)) return;
      if (narrowSwipeHasHorizontalScroll(e.target, sideList)) return;
      if (narrowSwipeHasSelection()) return;
      const target = typeof narrowForwardTarget === 'function' ? narrowForwardTarget(narrowSlideState.key) : null;
      if (!target) return;
      releaseFwd(fwdDrag);
      const touchTarget = e.target && typeof e.target.addEventListener === 'function' ? e.target : sideList;
      fwdDrag = {
        startX: t.clientX,
        startY: t.clientY,
        locked: false,
        width,
        key: narrowSlideState.key,
        target,
        samples: [{ x: 0, t: narrowSwipeNow() }],
        unbind: narrowSwipeBindTarget(touchTarget, onFwdMove, onFwdEnd, cancelForwardAndSpringBack),
      };
    }, { passive: true });
  }
}
