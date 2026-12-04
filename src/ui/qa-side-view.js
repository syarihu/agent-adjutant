/* ── The answered questions beside the terminal: the page's half (the markup is qa-side.js, the stack of layers is dialog-stack.js's core) ──
   Opened from 「質問と回答」 in the button row of the heading over the middle terminal in 「いまの仕事」. A sidebar (#wk-qa) to the right
   of the terminal, which it pushes aside by growing in width, so the terminal stays in view while the questions are read. It holds a few
   layers on one `dialogStackCore`: the list of the answered questions; over it the card of one as it was asked (read only, the same
   one the task detail shows); and over that the Issue, the report in markdown or the HTML report of the gate. Nothing in it answers a
   gate. It follows the selection: with another task selected it starts again from that task's list, and with no task, no answered
   question or the board's own sidebar (`body.board-side`) it closes, and leaving 「いまの仕事」 shuts it at once with its layers gone. Loaded after task-detail-view.js (`taskDetailCardParts`,
   `taskDetailLayerOf`, `taskDetailFolds`) and gate-report.js (`loadGateReport`). */

/* The width moves with the emphasized curves of the M3 motion tokens: decelerating when it opens, accelerating when it closes. */
const QA_OPEN = { duration: 300, easing: 'cubic-bezier(.05, .7, .1, 1)' };
const QA_CLOSE = { duration: 200, easing: 'cubic-bezier(.3, 0, .8, .15)' };

/* What the sidebar keeps. `ref` is the task it shows ({ board, slug, id }: the board and the task's own id, never the row or the title);
   `open` is what the person asked for, which is not `el.hidden`: the sidebar stays in the page until its closing animation has ended.
   `listSig` is the markup of the list as last drawn, `wide` whether the report's layer has widened the sidebar, `token` which animation
   is the current one, `cards` the gate and task of each card layer, by layer key. */
const qaSide = { open: false, ref: null, stack: dialogStackCore(), seq: 0, listSig: '', wide: false, anim: null, token: 0, cards: new Map() };

const qaEl = () => wk('wk-qa');
const qaLayersEl = () => qaEl().querySelector('.wk-qa-layers');
const qaLayerEl = key => [...qaLayersEl().children].find(el => el.dataset.qaKey === key) || null;
const qaButtonEl = () => wk('wk-term-head').querySelector('[data-wk-term-act="qa"]');

const qaRefOf = task => ({ board: nav.board, slug: task._slug || '', id: task.id });
const qaRefKey = r => `${r.board}/${r.slug}/${r.id}`;
/* The task of `ref` as the page's state has it now (with the state of its own board when it is another's: call it inside `withPanelState`). */
const qaTaskOf = ref => (stateNow().tasks || []).find(t => t.id === ref.id && (!ref.slug || t._slug === ref.slug)) || null;
const qaAnsweredOfTask = task => qaAnsweredOf(gatesOf(task), g => isWaiting(g));

/* The width of the work area, where the terminal and the sidebar share it; the room the window leaves is measured there (the CSS has the same 240 and 360). */
const qaAreaWidth = () => wk('work-view').clientWidth;

/* Where the answers a task archived stand: 'ready' (a read that succeeded for the history's current key: not one from before a new answer
   changed the key), 'failed' (the last read failed: that is not "no answers") or 'pending'. Reading `historyOf` again with the key
   `gatesOf` just used asks for nothing more. */
function qaHistoryState(task) {
  const h = historyOf(task);
  return h.okKey != null && h.okKey === h.key ? 'ready' : h.key == null ? 'failed' : 'pending';
}

/* Whether the sidebar is on a task whose answers are not known yet (still being read, or the read failed) and there is nothing to list:
   it stays open meanwhile. */
const qaWaiting = task => !!task && qaSide.open && qaHistoryState(task) !== 'ready' && !qaAnsweredOfTask(task).length;

/* What the heading's button says, as { count, keep }: how many questions were answered; none beside the board, where the terminal is the
   sidebar itself, or where the work area has no room for both. An open sidebar waiting for answers keeps its button (`keep`). */
function qaSideButtonOf(task) {
  if (!task || boardSideOn() || !qaSideRoom(qaAreaWidth())) return { count: 0, keep: false };
  const count = qaAnsweredOfTask(task).length;
  return { count, keep: !count && qaWaiting(task) };
}

/* The terminal fits its host again: it has changed size while the sidebar came or went, and what it fitted to on the way is not the end. */
const qaRefit = () => workTerm.term?.fit?.();

/* Plays `frames` on the sidebar's width and calls `done` when it ends, or at once with the motion off (reduced motion, no Element.animate).
   A newer animation takes over from an older: the older one's `done` is never called. The fill is dropped at the end, so the width is
   the stylesheet's again. */
function qaAnimate(frames, opts, done) {
  const mine = ++qaSide.token;
  qaSide.anim?.cancel();
  const anim = motionAnimate(qaEl(), frames, { ...opts, fill: 'forwards' });
  qaSide.anim = anim;
  let ended = false;
  const end = () => {
    if (ended || qaSide.token !== mine) return;
    ended = true;
    qaSide.anim = null;
    done?.();
    try { anim?.cancel(); } catch { /* already gone */ }
    qaRefit();
  };
  if (!anim) return end();
  anim.onfinish = end;
  anim.oncancel = end;
}

/* Stops the animation that is running, wherever it has got to, so the width can be read (or the next animation started) from there. */
function qaStopAnim() {
  qaSide.token++;
  qaSide.anim?.cancel();
  qaSide.anim = null;
}

/* The width the sidebar has: what the person set, or less where the window leaves less room. The handle reads and says this, so its keys
   step from what is on screen. */
const qaSideWidthNow = () => Math.min(prefs.qaSideWidth, qaSideMax(qaAreaWidth()));

function qaSyncHandle() {
  const handle = wk('wk-qa-resize');
  handle.setAttribute('aria-valuemax', String(qaSideMax(qaAreaWidth())));
  handle.setAttribute('aria-valuenow', String(qaSideWidthNow()));
}

/* The button's `aria-expanded`. It is set on the button itself and is not in the heading's markup, so opening or closing never makes the
   heading look changed (the heading is drawn again only when its markup is, and that would take the keyboard off the button). */
function qaSyncButton() {
  qaButtonEl()?.setAttribute('aria-expanded', qaSide.open ? 'true' : 'false');
}

/* ── layers ── */

/* Puts `layer` ({ key, kind, onClose }) on the stack with `parts` (what `qaLayerHtml` takes). From the second layer on it comes in from the
   right, and the keyboard goes into it (`focus`). */
function qaPush(layer, parts, { focus = true } = {}) {
  const n = ++qaSide.seq;
  qaLayersEl().insertAdjacentHTML('beforeend', qaLayerHtml({
    ...parts, key: layer.key, id: `wk-qa-title-${n}`, back: qaSide.stack.depth() > 0, wide: QA_WIDE_KINDS.includes(layer.kind) ? qaSide.wide : null,
  }));
  const el = qaLayerEl(layer.key);
  // A card's head is markup of its own: its heading names the layer, whatever id it came with.
  const h = el.querySelector('.qd-head h2');
  if (h) el.setAttribute('aria-labelledby', h.id ||= `wk-qa-title-${n}`);
  qaSide.stack.push(layer);
  qaSyncWideButtons();
  if (qaSide.stack.depth() > 1) replayClass(el, 'mo-from-right', 300);
  qaShowTop({ focus });
}

/* Shows the layer on top and hides the rest: they keep their markup, so what was scrolled to is there when they come back. */
function qaShowTop({ focus = false } = {}) {
  const top = qaSide.stack.top();
  for (const el of qaLayersEl().children) el.hidden = el.dataset.qaKey !== top?.key;
  if (focus && top) qaLayerEl(top.key)?.querySelector('.qd-body')?.focus({ preventScroll: true });
}

/* Every layer goes, the top first, each told. */
function qaClearLayers() {
  for (const layer of qaSide.stack.closeAll()) layer.onClose?.(layer);
  qaLayersEl().replaceChildren();
  qaSide.cards.clear();
}

/* One level back: the layer under comes in from the left. From the first layer the way back is the way out. */
function qaPop() {
  if (!qaSide.stack.backWanted()) return qaSideClose({ focus: true });
  const layer = qaSide.stack.pop();
  qaLayerEl(layer.key)?.remove();
  layer.onClose?.(layer);
  if (QA_WIDE_KINDS.includes(layer.kind)) qaSetWide(false);
  const under = qaSide.stack.top() && qaLayerEl(qaSide.stack.top().key);
  if (under) replayClass(under, 'mo-from-left', 300);
  qaShowTop({ focus: true });
  // The list was not drawn while it was covered: it is, once it is on top again.
  setTimeout(qaSideFollow);
}

/* The list of `task`'s answered questions as the only layer. */
function qaResetRoot(task) {
  // The layer the keyboard was in goes: it goes to the new list.
  const inside = qaEl().contains(document.activeElement);
  qaClearLayers();
  qaSetWide(false, false);
  // With no task yet (its state is on its way) the list says it is reading, as it does while a task's archived answers are.
  qaSide.listSig = qaListHtml(task ? qaAnsweredOfTask(task) : [], task ? qaHistoryState(task) : 'loading');
  qaPush({ key: 'list', kind: 'list' }, { title: '質問と回答', body: qaSide.listSig }, { focus: inside });
}

/* The widen buttons are there while widening would make the sidebar wider (or it is wide, and the button is the way back): the work area
   can be too narrow for it to change anything. */
function qaSyncWideButtons() {
  const show = qaSide.wide || qaWideUseful(qaAreaWidth(), qaSideWidthNow());
  for (const b of qaEl().querySelectorAll('[data-qa-wide]')) b.hidden = !show;
}

/* The sidebar as wide as the window allows (a report's layer asks for it), or as the person set it. The layers' buttons say which. */
function qaSetWide(on, animate = true) {
  const el = qaEl();
  if (qaSide.wide === on && el.classList.contains('is-wide') === on) return;
  if (on && !qaWideUseful(qaAreaWidth(), qaSideWidthNow())) return;
  // Read from where an animation on the width has got to, then let it go: the width asked of the stylesheet is the one to animate to.
  const from = el.offsetWidth;
  qaStopAnim();
  qaSide.wide = on;
  el.classList.toggle('is-wide', on);
  for (const b of el.querySelectorAll('[data-qa-wide]')) {
    const t = on ? '元の幅に戻す' : '広げて表示';
    b.setAttribute('aria-label', t);
    b.title = t;
    b.querySelector('.material-symbols-outlined').textContent = on ? 'close_fullscreen' : 'open_in_full';
  }
  qaSyncWideButtons();
  const to = el.offsetWidth;
  if (animate && !el.hidden && from !== to) qaAnimate([{ width: `${from}px` }, { width: `${to}px` }], { duration: 250, easing: QA_OPEN.easing });
  else qaRefit();
}

/* ── open and close ── */

function qaSideOpen(task) {
  const el = qaEl();
  // Opened again while it was closing: it grows from the width the closing had reached, not from nothing.
  const from = el.hidden ? 0 : el.offsetWidth;
  qaStopAnim();
  qaSide.open = true;
  qaSide.ref = qaRefOf(task);
  qaResetRoot(task);
  // Shown again at once, whatever was closing: `hidden` is only set when a closing animation has ended with nobody having reopened it.
  el.inert = false;
  el.hidden = false;
  qaSyncHandle();
  const to = el.offsetWidth;
  qaAnimate([{ width: `${from}px` }, { width: `${to}px` }], QA_OPEN);
  qaSyncButton();
}

/* The keyboard to the heading's first enabled button, or the terminal when the heading has none. */
function qaFocusHeading() {
  const next = wk('wk-term-head').querySelector('button:not(:disabled)');
  if (next) next.focus({ preventScroll: true }); else workTerm.term?.focus();
}

/* Closes with the width going back to nothing. The keyboard goes back to the button when it was in the sidebar (or `focus`: closed by a
   key or a button of the sidebar's own), if the button is still on the page. `redraw` (not from inside a drawing of the terminal) draws the
   heading again, so a button kept only for the open sidebar (while its answers were being read) goes; the keyboard, if it was on that
   button, goes to the heading's next button, or the terminal. */
function qaSideClose({ focus = false, redraw = true } = {}) {
  if (!qaSide.open) return;
  const el = qaEl();
  qaSide.open = false;
  const inside = focus || el.contains(document.activeElement);
  if (inside) {
    const b = qaButtonEl();
    if (b?.isConnected) b.focus({ preventScroll: true }); else qaFocusHeading();
  }
  // Nothing in it can be pressed while it goes.
  el.inert = true;
  qaSyncButton();
  if (redraw) renderWorkTerm();
  // The button the keyboard went to may be gone (the heading was drawn without it, or is now): the heading's next button, or the terminal.
  if (inside && !qaButtonEl()) qaFocusHeading();
  qaAnimate([{ width: `${el.offsetWidth}px` }, { width: '0px' }], QA_CLOSE, () => {
    // Opened again while it was closing: the newer animation has taken over and this is not reached; a guard all the same.
    if (qaSide.open) return;
    el.hidden = true;
    qaClearLayers();
    qaSide.ref = null;
    qaSide.listSig = '';
    qaSide.wide = false;
    el.classList.remove('is-wide');
  });
}

/* Shut at once, with no animation, and nothing kept: the layers go (a report's blob is let go of), and it opens again from the list. For
   the view being left or the board's own sidebar coming, where there is nothing to animate and nothing to come back to. Safe whenever it is
   called: with the sidebar already shut it does nothing. */
function qaSideShut() {
  const el = qaEl();
  if (!el || (el.hidden && !qaSide.open)) return;
  const inside = el.contains(document.activeElement);
  qaStopAnim();
  qaSide.open = false;
  el.hidden = true;
  el.inert = false;
  el.classList.remove('is-wide');
  qaClearLayers();
  qaSide.ref = null;
  qaSide.listSig = '';
  qaSide.wide = false;
  qaSyncButton();
  if (inside && workTermOn()) qaFocusHeading();
}

/* The button: opens the sidebar for `task`, or closes it. */
function qaSideToggle(task) {
  if (qaSide.open) return qaSideClose({ focus: true });
  if (!qaAnsweredOfTask(task).length) return;
  qaSideOpen(task);
  qaLayerEl('list')?.querySelector('.qd-body')?.focus({ preventScroll: true });
}

/* Called by `drawWorkTerm` after the heading, and with no task where it draws none (a review request, nothing selected). With the sidebar
   open: no task, no answered question or the board's own sidebar closes it; another task starts it again from that task's list; the same
   task has its list drawn again when the markup changed, keeping where it was scrolled to and which folds were open, and not while the
   keyboard is in something of the list (it is drawn when it leaves) or the list is under another layer (when it is on top again). */
function qaSideRender(task) {
  qaSyncButton();
  if (!qaSide.open) return;
  // Not in 「いまの仕事」 (a deferred call after the view was left): nothing to draw, and nothing to keep.
  if (view !== 'work' || boardSideOn()) return qaSideShut();
  // A state not read yet (a task of another board that was just selected) lists nothing: not the task being gone. The sidebar of the
  // same task stays as it is; one of another is not left showing the old task's layers beside the new selection.
  if (!task && isTaskRef(nav.task) && stateNow().now == null) {
    const r = qaSide.ref;
    if (r && r.board === nav.board && r.id === nav.task) return;
    qaSide.ref = { board: nav.board, slug: '', id: nav.task };
    return qaResetRoot(null);
  }
  const usable = !!task && !boardSideOn() && qaSideRoom(qaAreaWidth());
  const answered = usable ? qaAnsweredOfTask(task) : [];
  // No answered question closes it, once the archived ones have been read: until then the list says it is reading.
  if (!usable || (!answered.length && qaHistoryState(task) === 'ready')) return qaSideClose({ redraw: false });
  if (!qaSide.ref || qaRefKey(qaRefOf(task)) !== qaRefKey(qaSide.ref)) {
    qaSide.ref = qaRefOf(task);
    return qaResetRoot(task);
  }
  const html = qaListHtml(answered, qaHistoryState(task));
  if (html === qaSide.listSig) return;
  const root = qaLayerEl('list');
  if (!root || root.hidden) return;
  const body = root.querySelector('.qd-body');
  const active = document.activeElement;
  if (active !== body && body.contains(active)) return;
  const top = body.scrollTop;
  const folds = qaFolds(body);
  body.innerHTML = html;
  for (const [key, d] of qaFolds(body)) if (folds.has(key)) d.open = folds.get(key).open;
  body.scrollTop = top;
  qaSide.listSig = html;
}

/* The `<details>` of the list by a key that survives a redraw in which answers come in at the top: the question they belong to (the gate
   the row's 「そのときのカード」 names), the text of their summary and which of those it is. */
function qaFolds(root) {
  const seen = new Map();
  return new Map([...root.querySelectorAll('details')].map(d => {
    const gate = d.closest('.td-qa')?.querySelector('[data-td-card]')?.dataset.tdCard || '';
    const base = `${gate}\u0000${d.querySelector(':scope > summary')?.textContent || ''}`;
    const n = seen.get(base) || 0;
    seen.set(base, n + 1);
    return [`${n}\u0000${base}`, d];
  }));
}

/* `qaSideRender` for the selection as the page has it now, for what happens outside a drawing of the terminal. */
function qaSideFollow() {
  withPanelState(() => qaSideRender(workTermOn() && isTaskRef(nav.task) ? taskById(nav.task) || null : null));
}

/* ── the layers over the list ── */

/* The card of a question as it was asked. `task` is the one the sidebar shows. */
function qaOpenCard(task, ref, opener) {
  const g = task && gatesOf(task).find(x => gateRef(x) === ref);
  if (!g) return note('開く', true, 'この質問の記録は読めません');
  const key = `was:${ref}`;
  if (qaSide.stack.layers.some(l => l.key === key)) return;
  const { head, body } = taskDetailCardParts(g);
  qaSide.cards.set(key, { g, task });
  qaPush({ key, kind: 'card', onClose: layer => qaSide.cards.delete(layer.key) }, { head, body });
}

/* What a button of a card as it was asked opens (the card's gate and task are kept for it: a read-only card carries neither). */
function qaOpenFromCard(open) {
  const layer = open.closest('.wk-qa-layer');
  const was = layer && qaSide.cards.get(layer.dataset.qaKey);
  if (!was) return;
  const { g, task } = was;
  const what = open.dataset.qcOpen;
  const key = `${what}:${layer.dataset.qaKey}`;
  if (qaSide.stack.layers.some(l => l.key === key)) return;
  if (what === 'html-report') {
    // Read into the layer after it is there, and let go of when it goes (gate-report.js).
    let stop = null;
    qaPush({ key, kind: 'html-report', onClose: () => stop?.() }, {
      title: `レポート — ${task?.title || g.title || ''}`, sub: g.report || '', body: GATE_REPORT_BODY, cls: 'wk-qa-report',
    });
    stop = loadGateReport(g, () => qaLayerEl(key));
    return;
  }
  const made = taskDetailLayerOf(what, g, task);
  if (!made) return;
  if (made.why) return note('開く', true, made.why);
  qaPush({ key, kind: what }, made.layer);
}

function onQaSideClick(e) {
  const t = e.target;
  if (t.closest('[data-qa-back]')) return qaPop();
  if (t.closest('[data-qa-close]')) return qaSideClose({ focus: true });
  if (t.closest('[data-qa-wide]')) return qaSetWide(!qaSide.wide);
  const card = t.closest('[data-td-card]');
  const open = t.closest('[data-qc-open]');
  if (!(card || open) || !qaSide.open || !qaSide.ref) return;
  // The sidebar is of the board it was opened on: after a move to another, its buttons would read the wrong state.
  if (qaSide.ref.board !== nav.board) return note('質問と回答', true, '別のボードに移ったため、ここからは開けません');
  if (card) return qaOpenCard(qaTaskOf(qaSide.ref), card.dataset.tdCard, card);
  qaOpenFromCard(open);
}

/* Escape in the sidebar: one level back, and from the list it closes. An IME takes Escape to cancel its conversion: that is not ours. */
function onQaSideKeydown(e) {
  if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  e.stopPropagation();
  qaPop();
}

qaEl().addEventListener('click', e => withPanelState(() => onQaSideClick(e)));
qaEl().addEventListener('keydown', onQaSideKeydown);
// A list held back while the keyboard was in it is drawn when the keyboard leaves.
qaEl().addEventListener('focusout', () => setTimeout(qaSideFollow));

/* The width the person set, applied to the page as a variable (the stylesheet clamps it to the room the window leaves). The handle is the
   sidebar's left edge: the width is how far the pointer is from its right edge. */
document.body.style.setProperty('--wk-qa-w', `${prefs.qaSideWidth}px`);
bindWidthHandle(wk('wk-qa-resize'), {
  read: qaSideWidthNow, min: QA_SIDE.min, max: () => qaSideMax(qaAreaWidth()),
  reset: QA_SIDE.def, dir: -1,
  at: x => qaEl().getBoundingClientRect().right - x,
  // `bindWidthHandle` writes `aria-valuenow` after this returns, from the width it was given: the handle says the width the sidebar has (a
  // narrow work area caps it below what was set) once that has been written. The widen buttons follow the width too.
  apply: w => {
    prefs.qaSideWidth = w;
    document.body.style.setProperty('--wk-qa-w', `${w}px`);
    queueMicrotask(() => { qaSyncHandle(); qaSyncWideButtons(); });
  },
});

/* The work area changed width (a window resize, the list's handle, the rail's toggle): whether there is room for the sidebar is asked
   again, the handle says the width it has now, and the widen buttons are shown or not. The heading and the terminal are drawn again only
   when the room flips, which is when the button comes or goes and the sidebar closes. #work-view's own width is not the sidebar's (the
   sidebar sits inside it and only takes from the terminal), so the sidebar's animation does not feed back into this; a width that has
   not changed is ignored. Once a frame. */
let qaAreaSeen = 0;
let qaRoomSeen = true;
let qaAreaQueued = false;
function qaOnArea() {
  qaAreaQueued = false;
  const w = qaAreaWidth();
  if (w === qaAreaSeen) return;
  qaAreaSeen = w;
  if (qaSide.open) qaSyncHandle();
  qaSyncWideButtons();
  const room = qaSideRoom(w);
  if (room === qaRoomSeen) return;
  qaRoomSeen = room;
  if (workTermOn()) renderWorkTerm();
}
if (typeof ResizeObserver === 'function') {
  new ResizeObserver(() => {
    if (qaAreaQueued) return;
    qaAreaQueued = true;
    requestAnimationFrame(qaOnArea);
  }).observe(wk('work-view'));
}
