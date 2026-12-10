/* ── The answered questions beside the terminal: the page's half (the markup is qa-side.js, the stack of layers is dialog-stack.js's core) ──
   The first panel of the tool window strip (side-tools-view.js): its icon at the right edge of 「いまの仕事」 opens it to the right of the
   terminal, which it pushes aside by growing in width (the strip does that and keeps the width; this is what is inside), so the terminal
   stays in view while the questions are read. It holds a few layers on one `dialogStackCore`: the list of the answered questions; over it
   the card of one as it was asked (read only, the same one the task detail shows); and over that the Issue, the report in markdown or the
   HTML report of the gate. Nothing in it answers a gate. It follows the selection the strip gives it (`select`): with another task selected
   it starts again from that task's list, and with no task or no answered question it stays open and says why in the list. The strip hides
   it (`hide`: the layers go, a report's blob is let go of) when it is closed or goes away, and it opens again from the list. Its icon's
   count is the number of answered questions, and the widening a report asks for goes through the strip too. Loaded after
   side-tools-view.js (which it registers with) and task-detail-view.js (`taskDetailCardParts`, `taskDetailLayerOf`, `taskDetailFolds`) and
   gate-report.js (`loadGateReport`). */

/* What the panel keeps. `host` is the element the strip gave it, `open` whether the strip has shown it, `ref` is the task it shows ({ board,
   slug, id }: the board and the task's own id, never the row or the title; null for none), `listSig` is the markup of the list as last
   drawn, `wide` whether a report's layer has widened the panel and `cards` the gate and task of each card layer, by layer key. */
const qaSide = { host: null, open: false, ref: null, stack: dialogStackCore(), seq: 0, listSig: '', wide: false, cards: new Map() };

/* What the panel tells the strip with ({ close, setBadge, requestWide }), once it is registered (the bottom of this file). */
let qaStrip = null;

const qaEl = () => qaSide.host;
const qaLayersEl = () => qaEl().querySelector('.wk-qa-layers');
const qaLayerEl = key => [...qaLayersEl().children].find(el => el.dataset.qaKey === key) || null;

const qaRefOf = (task, board = nav.board) => ({ board, slug: task._slug || '', id: task.id });
const qaRefKey = r => (r ? `${r.board}/${r.slug}/${r.id}` : '');
/* The task of `ref` as the page's state has it now (with the state of its own board when it is another's: call it inside `withPanelState`). */
const qaTaskOf = ref => (stateNow().tasks || []).find(t => t.id === ref.id && (!ref.slug || t._slug === ref.slug)) || null;
const qaAnsweredOfTask = task => qaAnsweredOf(gatesOf(task), g => isWaiting(g));

/* Where the answers a task archived stand: 'ready' (a read that succeeded for the history's current key: not one from before a new answer
   changed the key), 'failed' (the last read failed: that is not "no answers") or 'pending'. Reading `historyOf` again with the key
   `gatesOf` just used asks for nothing more. */
function qaHistoryState(task) {
  const h = historyOf(task);
  return h.okKey != null && h.okKey === h.key ? 'ready' : h.key == null ? 'failed' : 'pending';
}

/* What the list says when it has no row (`qaListHtml`): no task says to pick one; a task whose answers have been read says there are none,
   one whose read failed says that, and until they have been read it says it is reading. */
const qaStatusOf = (task, sel = null) => (!task ? (sel?.task ? 'missing' : 'no-task') : { ready: 'empty', failed: 'failed', pending: 'loading' }[qaHistoryState(task)]);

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

/* One level back: the layer under comes in from the left. From the first layer the way back is the way out: the panel goes back to the strip. */
function qaPop() {
  if (!qaSide.stack.backWanted()) return qaStrip?.close({ focus: true });
  const layer = qaSide.stack.pop();
  qaLayerEl(layer.key)?.remove();
  layer.onClose?.(layer);
  if (QA_WIDE_KINDS.includes(layer.kind)) qaSetWide(false);
  const under = qaSide.stack.top() && qaLayerEl(qaSide.stack.top().key);
  if (under) replayClass(under, 'mo-from-left', 300);
  qaShowTop({ focus: true });
  // The list was not drawn while it was covered: it is, once it is on top again.
  setTimeout(sideToolsFollow);
}

/* The list of `task`'s answered questions as the only layer; with no task, or answers still being read, it says so (`status`, as `qaStatusOf`). */
function qaResetRoot(task, status = qaStatusOf(task)) {
  // The layer the keyboard was in goes: it goes to the new list.
  const inside = qaEl().contains(document.activeElement);
  qaClearLayers();
  qaSetWide(false, false);
  qaSide.listSig = qaListHtml(task ? qaAnsweredOfTask(task) : [], status);
  qaPush({ key: 'list', kind: 'list' }, { title: '質問と回答', body: qaSide.listSig }, { focus: inside });
}

/* The widen buttons are there while widening would make the panel wider (or it is wide, and the button is the way back): the work area
   can be too narrow for it to change anything. */
function qaSyncWideButtons() {
  const show = qaSide.wide || sideWideUseful(sideToolsAreaWidth(), sideToolsWidth());
  for (const b of qaEl().querySelectorAll('[data-qa-wide]')) b.hidden = !show;
}

/* The panel as wide as the window allows (a report's layer asks for it), or as the person set it: the strip decides whether there is room
   to widen, and the layers' buttons say which it is. */
function qaSetWide(on, animate = true) {
  qaSide.wide = qaStrip ? qaStrip.requestWide(on, { animate }) : false;
  for (const b of qaEl().querySelectorAll('[data-qa-wide]')) {
    const t = qaSide.wide ? '元の幅に戻す' : '広げて表示';
    b.setAttribute('aria-label', t);
    b.title = t;
    b.querySelector('.material-symbols-outlined').textContent = qaSide.wide ? 'close_fullscreen' : 'open_in_full';
  }
  qaSyncWideButtons();
}

/* ── what the strip tells it ── */

/* `mount`: the host is the panel's, and what is drawn into it stays there while it is hidden. */
function qaMount(host) {
  qaSide.host = host;
  host.classList.add('wk-qa');
  host.innerHTML = '<div class="wk-qa-layers"></div>';
  host.addEventListener('click', e => withPanelState(() => onQaSideClick(e)));
  host.addEventListener('keydown', onQaSideKeydown);
  // A list held back while the keyboard was in it is drawn when the keyboard leaves.
  host.addEventListener('focusout', () => setTimeout(sideToolsFollow));
}

/* `show`: the panel is on screen, from the list of the selected task (`focus`: the keyboard goes into it). */
function qaShow(sel, { focus = false } = {}) {
  qaSide.open = true;
  qaSide.ref = null;
  qaSide.listSig = '';
  qaClearLayers();
  qaSelect(sel, { fresh: true });
  if (focus) qaLayerEl('list')?.querySelector('.qd-body')?.focus({ preventScroll: true });
}

/* `hide`: shut at once, with nothing kept: the layers go (a report's blob is let go of) and it opens again from the list. The strip calls it
   whenever the panel goes, whatever the reason, so there is nothing to do here that depends on which. */
function qaHide() {
  qaSide.open = false;
  qaClearLayers();
  qaSide.ref = null;
  qaSide.listSig = '';
  qaSide.wide = false;
}

/* `resize`: the panel's width has changed (an animation ended, or the handle was dragged), which the widen buttons depend on. */
function qaOnResize() {
  qaSyncWideButtons();
}

/* `select`: the icon's count, always; and, with the panel shown, the list. With it shown: another task starts it again from that task's
   list; the same task has its list drawn again when the markup changed, keeping where it was scrolled to and which folds were open, and
   not while the keyboard is in something of the list (it is drawn when it leaves) or the list is under another layer (when it is on top
   again). `fresh` is the panel having just been shown, which draws it whatever it was. */
function qaSelect(sel, { fresh = false } = {}) {
  withPanelState(() => {
    const task = sel.task ? qaTaskOf({ slug: sel.slug, id: sel.task }) : null;
    qaStrip?.setBadge(task ? qaAnsweredOfTask(task).length : 0);
    if (!qaSide.open) return;
    // A state not read yet (a task of another board that was just selected) lists nothing: not the task being gone. The panel of the
    // same task stays as it is; one of another is not left showing the old task's layers beside the new selection.
    if (!task && sel.task && stateNow().now == null) {
      const r = qaSide.ref;
      if (!fresh && r && r.board === sel.board && r.id === sel.task) return;
      qaSide.ref = { board: sel.board, slug: '', id: sel.task };
      return qaResetRoot(null, 'loading');
    }
    const ref = task ? qaRefOf(task, sel.board) : null;
    if (fresh || qaRefKey(ref) !== qaRefKey(qaSide.ref)) {
      qaSide.ref = ref;
      return qaResetRoot(task, qaStatusOf(task, sel));
    }
    const html = qaListHtml(task ? qaAnsweredOfTask(task) : [], qaStatusOf(task, sel));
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
  });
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

/* ── the layers over the list ── */

/* The card of a question as it was asked. `task` is the one the panel shows. */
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
  if (t.closest('[data-qa-close]')) return qaStrip?.close({ focus: true });
  if (t.closest('[data-qa-wide]')) return qaSetWide(!qaSide.wide);
  const card = t.closest('[data-td-card]');
  const open = t.closest('[data-qc-open]');
  if (!(card || open) || !qaSide.open || !qaSide.ref) return;
  // The panel is of the board it was opened on: after a move to another, its buttons would read the wrong state.
  if (qaSide.ref.board !== nav.board) return note('質問と回答', true, '別のボードに移ったため、ここからは開けません');
  if (card) return qaOpenCard(qaTaskOf(qaSide.ref), card.dataset.tdCard, card);
  qaOpenFromCard(open);
}

/* Escape in the panel: one level back, and from the list it hides the panel. An IME takes Escape to cancel its conversion: that is not ours. */
function onQaSideKeydown(e) {
  if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  e.stopPropagation();
  qaPop();
}

/* The first panel of the strip. Its width is the panel's to say: what the person sets is kept per panel by the strip. */
qaStrip = sideToolsRegister({
  id: 'qa', icon: 'forum', label: '質問と回答', width: { min: 320, def: 420, max: 900 },
  mount: qaMount, show: qaShow, hide: qaHide, resize: qaOnResize, select: sel => qaSelect(sel),
});
