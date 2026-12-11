/* ── The reports of a task beside the terminal: the page's half (the markup is reports-side.js, the stack of layers is dialog-stack.js's core) ──
   The third panel of the tool window strip (side-tools-view.js): its icon at the right edge of 「いまの仕事」 opens it to the right of the
   terminal, which it pushes aside by growing in width (the strip does that and keeps the width; this is what is inside). It holds two layers
   on one `dialogStackCore`: the list of the selected task's reports, and over it the HTML report of the row that was pressed (the same layer
   as the one 質問と回答 opens from a card: the title, the frame, `loadGateReport`, the widen button). Nothing in it answers a gate. It follows
   the selection the strip gives it (`select`): with another task selected it starts again from that task's list, and with no task or no
   report it stays open and says why in the list. The strip hides it (`hide`: the layers go, the report's blob is let go of) when it is
   closed or goes away, and it opens again from the list. Its icon's count is the number of the task's reports, also while it is hidden.
   It borrows the first panel's layer markup, classes and data attributes (`qaLayerHtml`, `.wk-qa`, `data-qa-back`, …): they are looked up
   inside this panel's own host, so the two never meet. Loaded after side-tools-view.js (which it registers with), qa-side-view.js (the
   status words, `qaTaskOf`, `qaRefOf`, `qaRefKey`) and gate-report.js (`loadGateReport`). */

/* What the panel keeps. `host` is the element the strip gave it, `open` whether the strip has shown it, `ref` the task it shows (as
   qaSide's), `listSig` the markup of the list as last drawn, `wide` whether the report's layer has widened the panel. */
const rpSide = { host: null, open: false, ref: null, stack: dialogStackCore(), seq: 0, listSig: '', wide: false };

/* What the panel tells the strip with ({ close, setBadge, requestWide }), once it is registered (the bottom of this file). */
let rpStrip = null;

const rpEl = () => rpSide.host;
const rpLayersEl = () => rpEl().querySelector('.wk-qa-layers');
const rpLayerEl = key => [...rpLayersEl().children].find(el => el.dataset.qaKey === key) || null;

const rpReportsOfTask = task => rpReportsOf(gatesOf(task));

/* ── layers ── */

/* Puts `layer` ({ key, kind, onClose }) on the stack with `parts` (what `qaLayerHtml` takes). The second layer comes in from the right, and
   the keyboard goes into it (`focus`). */
function rpPush(layer, parts, { focus = true } = {}) {
  const n = ++rpSide.seq;
  rpLayersEl().insertAdjacentHTML('beforeend', qaLayerHtml({
    ...parts, key: layer.key, id: `wk-rp-title-${n}`, back: rpSide.stack.depth() > 0, wide: layer.kind === 'html-report' ? rpSide.wide : null,
  }));
  const el = rpLayerEl(layer.key);
  rpSide.stack.push(layer);
  rpSyncWideButtons();
  if (rpSide.stack.depth() > 1) replayClass(el, 'mo-from-right', 300);
  rpShowTop({ focus });
}

/* Shows the layer on top and hides the rest: they keep their markup, so the list is where it was scrolled to when it comes back. */
function rpShowTop({ focus = false } = {}) {
  const top = rpSide.stack.top();
  for (const el of rpLayersEl().children) el.hidden = el.dataset.qaKey !== top?.key;
  if (focus && top) rpLayerEl(top.key)?.querySelector('.qd-body')?.focus({ preventScroll: true });
}

/* Every layer goes, the top first, each told (the report lets go of its blob). */
function rpClearLayers() {
  for (const layer of rpSide.stack.closeAll()) layer.onClose?.(layer);
  rpLayersEl().replaceChildren();
}

/* One level back: the list comes in from the left. From the list the way back is the way out: the panel goes back to the strip. */
function rpPop() {
  if (!rpSide.stack.backWanted()) return rpStrip?.close({ focus: true });
  const layer = rpSide.stack.pop();
  rpLayerEl(layer.key)?.remove();
  layer.onClose?.(layer);
  if (layer.kind === 'html-report') rpSetWide(false);
  const under = rpSide.stack.top() && rpLayerEl(rpSide.stack.top().key);
  if (under) replayClass(under, 'mo-from-left', 300);
  rpShowTop({ focus: true });
  // The list was not drawn while it was covered: it is, once it is on top again.
  setTimeout(sideToolsFollow);
}

/* The list of `task`'s reports as the only layer; with no task, or answers still being read, it says so (`status`, as `qaStatusOf`). */
function rpResetRoot(task, status = qaStatusOf(task)) {
  // The layer the keyboard was in goes: it goes to the new list.
  const inside = rpEl().contains(document.activeElement);
  rpClearLayers();
  rpSetWide(false, false);
  rpSide.listSig = rpListHtml(task ? rpReportsOfTask(task) : [], status, g => isWaiting(g));
  rpPush({ key: 'list', kind: 'list' }, { title: 'レポート', body: rpSide.listSig }, { focus: inside });
}

/* The widen button is there while widening would make the panel wider (or it is wide, and the button is the way back). */
function rpSyncWideButtons() {
  const show = rpSide.wide || sideWideUseful(sideToolsAreaWidth(), sideToolsWidth());
  for (const b of rpEl().querySelectorAll('[data-qa-wide]')) b.hidden = !show;
}

/* The panel as wide as the window allows (the report's layer asks for it), or as the person set it: the strip decides whether there is room. */
function rpSetWide(on, animate = true) {
  rpSide.wide = rpStrip ? rpStrip.requestWide(on, { animate }) : false;
  for (const b of rpEl().querySelectorAll('[data-qa-wide]')) {
    const t = rpSide.wide ? '元の幅に戻す' : '広げて表示';
    b.setAttribute('aria-label', t);
    b.title = t;
    b.querySelector('.material-symbols-outlined').textContent = rpSide.wide ? 'close_fullscreen' : 'open_in_full';
  }
  rpSyncWideButtons();
}

/* ── what the strip tells it ── */

/* `mount`: the host is the panel's, and what is drawn into it stays there while it is hidden. */
function rpMount(host) {
  rpSide.host = host;
  host.classList.add('wk-qa');
  host.innerHTML = '<div class="wk-qa-layers"></div>';
  host.addEventListener('click', e => withPanelState(() => onRpSideClick(e)));
  host.addEventListener('keydown', onRpSideKeydown);
  // A list held back while the keyboard was in it is drawn when the keyboard leaves.
  host.addEventListener('focusout', () => setTimeout(sideToolsFollow));
}

/* `show`: the panel is on screen, from the list of the selected task (`focus`: the keyboard goes into it). */
function rpShow(sel, { focus = false } = {}) {
  rpSide.open = true;
  rpSide.ref = null;
  rpSide.listSig = '';
  rpClearLayers();
  rpSelect(sel, { fresh: true });
  if (focus) rpLayerEl('list')?.querySelector('.qd-body')?.focus({ preventScroll: true });
}

/* `hide`: shut at once, with nothing kept: the layers go (the report's blob is let go of) and it opens again from the list. */
function rpHide() {
  rpSide.open = false;
  rpClearLayers();
  rpSide.ref = null;
  rpSide.listSig = '';
  rpSide.wide = false;
}

/* `resize`: the panel's width has changed, which the widen button depends on. */
function rpOnResize() {
  rpSyncWideButtons();
}

/* `select`: the icon's count, always; and, with the panel shown, the list. With it shown: another task starts it again from that task's
   list; the same task has its list drawn again when the markup changed, keeping where it was scrolled to, and not while the keyboard is in
   the list (it is drawn when it leaves) or the list is under the report (when it is on top again). `fresh` is the panel having just been
   shown, which draws it whatever it was. */
function rpSelect(sel, { fresh = false } = {}) {
  withPanelState(() => {
    const task = sel.task ? qaTaskOf({ slug: sel.slug, id: sel.task }) : null;
    rpStrip?.setBadge(task ? rpReportsOfTask(task).length : 0);
    if (!rpSide.open) return;
    // A state not read yet (a task of another board that was just selected) lists nothing: not the task being gone. The panel of the
    // same task stays as it is; one of another is not left showing the old task's layers beside the new selection.
    if (!task && sel.task && stateNow().now == null) {
      const r = rpSide.ref;
      if (!fresh && r && r.board === sel.board && r.id === sel.task) return;
      rpSide.ref = { board: sel.board, slug: '', id: sel.task };
      return rpResetRoot(null, 'loading');
    }
    const ref = task ? qaRefOf(task, sel.board) : null;
    if (fresh || qaRefKey(ref) !== qaRefKey(rpSide.ref)) {
      rpSide.ref = ref;
      return rpResetRoot(task, qaStatusOf(task, sel));
    }
    const html = rpListHtml(task ? rpReportsOfTask(task) : [], qaStatusOf(task, sel), g => isWaiting(g));
    if (html === rpSide.listSig) return;
    const root = rpLayerEl('list');
    if (!root || root.hidden) return;
    const body = root.querySelector('.qd-body');
    const active = document.activeElement;
    if (active !== body && body.contains(active)) return;
    const top = body.scrollTop;
    body.innerHTML = html;
    body.scrollTop = top;
    rpSide.listSig = html;
  });
}

/* ── the report ── */

/* The report of the gate `ref` names, of the task the panel shows, over the list. */
function rpOpenReport(task, ref) {
  const g = task && gatesOf(task).find(x => gateRef(x) === ref);
  if (!g || !g.report || g.quick) return note('開く', true, 'このレポートは読めません');
  const key = `report:${ref}`;
  if (rpSide.stack.layers.some(l => l.key === key)) return;
  // Read into the layer after it is there, and let go of when it goes (gate-report.js).
  let stop = null;
  rpPush({ key, kind: 'html-report', onClose: () => stop?.() }, {
    title: `レポート — ${task.title || g.title || ''}`, sub: g.report, body: GATE_REPORT_BODY, cls: 'wk-qa-report',
  });
  stop = loadGateReport(g, () => rpLayerEl(key));
}

function onRpSideClick(e) {
  const t = e.target;
  if (t.closest('[data-qa-back]')) return rpPop();
  if (t.closest('[data-qa-close]')) return rpStrip?.close({ focus: true });
  if (t.closest('[data-qa-wide]')) return rpSetWide(!rpSide.wide);
  const row = t.closest('[data-rp-open]');
  if (!row || !rpSide.open || !rpSide.ref) return;
  // The panel is of the board it was opened on: after a move to another, its buttons would read the wrong state.
  if (rpSide.ref.board !== nav.board) return note('レポート', true, '別のボードに移ったため、ここからは開けません');
  rpOpenReport(qaTaskOf(rpSide.ref), row.dataset.rpOpen);
}

/* Escape in the panel: one level back, and from the list it hides the panel. An IME takes Escape to cancel its conversion: that is not ours. */
function onRpSideKeydown(e) {
  if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  e.stopPropagation();
  rpPop();
}

/* The third panel of the strip, as wide as the first by default. */
rpStrip = sideToolsRegister({
  id: 'reports', icon: 'description', label: 'レポート', width: { min: 320, def: 420, max: 900 },
  mount: rpMount, show: rpShow, hide: rpHide, resize: rpOnResize, select: sel => rpSelect(sel),
});
