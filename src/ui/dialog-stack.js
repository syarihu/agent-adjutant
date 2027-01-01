/* ── Dialogs that stack ──────────────────────────────────────────────────────────────────────────────────────────────────────────
   One dialog (#question-dialog), with one layer per level: a question's card, and over it the full diff, the Issue body or a
   report. Only the top layer is shown; the ones below are hidden, not destroyed, so what was typed and where it was scrolled to is
   there when they come back. 「←」 or Escape returns one level, × closes them all. The card is the first user (question-dialog.js);
   the next dialogs push their own layers here. Loaded before question-dialog.js. */

/* The stack itself, with no page in it: the layers in the order they were pushed, the top last. */
function dialogStackCore() {
  const layers = [];
  return {
    layers,
    push(layer) { layers.push(layer); return layers.length; },
    /* The top layer, or null; the stack is empty after the last one. */
    pop() { return layers.pop() || null; },
    /* Every layer, the top first, which is the order they are closed in. */
    closeAll() { return layers.splice(0).reverse(); },
    top: () => layers[layers.length - 1] || null,
    depth: () => layers.length,
    /* A way back is only wanted from the second layer on. */
    backWanted: () => layers.length > 1,
  };
}

/* The head of a layer: a line over the title, then the title. `sub` is markup the caller has escaped. */
const dialogHeadHtml = ({ sub = '', title = '' }) => `${sub ? `<div class="qd-sub">${sub}</div>` : ''}<h2 class="qd-title">${esc(title)}</h2>`;

/* The button that widens the dialog (every layer's head has one, and all of them show the same state). */
const dialogWideButtonHtml = wide => `<button type="button" class="m3-icon-button qd-wide-btn" data-qd-wide aria-label="${wide ? '元の幅に戻す' : '広げて表示'}" title="${wide ? '元の幅に戻す' : '広げて表示'}"><span class="material-symbols-outlined" aria-hidden="true">${wide ? 'close_fullscreen' : 'open_in_full'}</span></button>`;

/* `dialogStack.push({ key, head | { title, sub }, body, foot, gate, cls, sheet, opener, onClose })`: `head`, `body` and `foot` are markup the caller
   has escaped (`foot` is optional); `gate` is the key of the gate the layer answers, which its clicks find through `data-qc-gate`;
   `cls` (optional) is a class added to the layer's section, which a stylesheet can use to shape the dialog for that layer;
   `sheet` makes the dialog a bottom sheet on a phone while this layer is on top (sheet.js);
   `opener` is the element focus returns to when everything closes (the focused one when left out); `onClose(layer)` runs when the layer
   goes, however it goes, with what it drew still there. */
const dialogStack = (() => {
  const core = dialogStackCore();
  let bound = false;
  let baseOpener = null;
  let seq = 0;
  let leaving = 0;
  const dlg = () => document.getElementById('question-dialog');
  const holder = () => dlg().querySelector('.qd-layers');
  const layerEl = key => [...holder().children].find(el => el.dataset.qdKey === key) || null;

  /* Whether the dialog is a sheet is the top layer's to say. */
  const applySheet = () => dlg().classList.toggle('sheet-dialog', !!core.top()?.sheet);

  /* What shows the layer on top and says what the dialog is called. */
  function showTop() {
    const top = core.top();
    applySheet();
    for (const el of holder().children) el.hidden = el.dataset.qdKey !== top?.key;
    const el = top && layerEl(top.key);
    if (el) {
      const h = el.querySelector('h2');
      if (h) dlg().setAttribute('aria-labelledby', h.id); else dlg().removeAttribute('aria-labelledby');
      el.querySelector('.qd-body')?.focus({ preventScroll: true });
    }
  }

  /* What the closed layers drew goes. A sheet is still seen going down (sheet.css): its layers are no longer the stack's, and go once it
     is out of sight or the dialog opens again. */
  function clear() {
    clearTimeout(leaving);
    leaving = 0;
    holder().replaceChildren();
  }
  function clearLayers() {
    if (!sheetLeaves(dlg())) return clear();
    for (const el of holder().children) { delete el.dataset.qdKey; el.inert = true; }
    clearTimeout(leaving);
    leaving = setTimeout(clear, NARROW_SLIDE_MS + 60);
  }

  /* Everything is closed: each layer is told, top first, what it drew goes, and focus goes back to where it came from. */
  function finish(gone) {
    for (const layer of gone) layer.onClose?.(layer);
    clearLayers();
    const back = baseOpener;
    baseOpener = null;
    if (back?.isConnected) back.focus();
  }

  function closeAll() {
    if (!bound) return;
    const gone = core.closeAll();
    if (dlg().open) dlg().close();
    finish(gone);
  }

  function pop() {
    // From the first layer, a way back is the way out.
    if (core.depth() <= 1) return closeAll();
    const layer = core.pop();
    // Told while what it drew is still there, as in `finish`: a layer keeps what was typed in it.
    layer.onClose?.(layer);
    layerEl(layer.key)?.remove();
    // The layer under comes back from the left. It is hidden until `showTop`, so the animation starts as it shows.
    const under = core.top() && layerEl(core.top().key);
    if (under) replayClass(under, 'mo-from-left', 300);
    showTop();
  }

  /* The saved width is put on the dialog and on every layer's button, hidden layers included; the buttons keep their place, so focus stays. */
  function applyWide() {
    const wide = prefs.questionWide;
    dlg().classList.toggle('qd-wide', wide);
    for (const b of dlg().querySelectorAll('[data-qd-wide]')) {
      const t = wide ? '元の幅に戻す' : '広げて表示';
      b.setAttribute('aria-label', t);
      b.title = t;
      b.querySelector('.material-symbols-outlined').textContent = wide ? 'close_fullscreen' : 'open_in_full';
    }
  }

  /* Bound on first use: the page's element is not there when this script is read. */
  function bind() {
    if (bound) return;
    bound = true;
    const d = dlg();
    // Pulled down or tapped beside, a sheet over another layer goes one level back, as the phone's back does: what is under it stays.
    sheetAttachDialog(d, pop);
    d.addEventListener('click', e => {
      if (e.target.closest('[data-qd-back]')) pop();
      else if (e.target.closest('[data-qd-close]')) closeAll();
      else if (e.target.closest('[data-qd-wide]')) { prefs.questionWide = !d.classList.contains('qd-wide'); savePrefs(); applyWide(); }
    });
    // An IME takes Escape to cancel the conversion (keyCode 229 where compositionend came first): it closes nothing. The key is left
    // to the IME, and only the `cancel` it may raise is stopped.
    let imeEscape = false;
    d.addEventListener('keydown', e => {
      if (e.key !== 'Escape') return;
      if (e.isComposing || e.keyCode === 229) { imeEscape = true; setTimeout(() => { imeEscape = false; }); return; }
      if (core.depth() > 1) { e.preventDefault(); pop(); }
    }, true);
    // Escape in a browser that raises `cancel` without the key first: one level back, and the last level closes with the dialog.
    d.addEventListener('cancel', e => {
      if (imeEscape) { imeEscape = false; e.preventDefault(); return; }
      if (core.depth() > 1) { e.preventDefault(); pop(); }
    });
    // Closed by the browser rather than by `closeAll`: the same bookkeeping.
    // Not when the dialog was opened again since: a `close` event comes after the call that closed it.
    d.addEventListener('close', () => { if (core.depth() && !d.open) finish(core.closeAll()); });
  }

  function push(layer) {
    bind();
    if (layerEl(layer.key)) return false;
    if (leaving) clear();
    const n = ++seq;
    if (!core.depth()) baseOpener = layer.opener || document.activeElement;
    const back = core.depth() > 0
      ? '<button type="button" class="m3-icon-button qd-back" data-qd-back aria-label="戻る" title="戻る"><span class="material-symbols-outlined" aria-hidden="true">arrow_back</span></button>' : '';
    const head = layer.head ?? dialogHeadHtml(layer);
    holder().insertAdjacentHTML('beforeend', `<section class="qd-layer${layer.cls ? ` ${esc(layer.cls)}` : ''}" data-qd-key="${esc(layer.key)}"${layer.gate ? ` data-qc-gate="${esc(layer.gate)}"` : ''}>`
      + `<header class="qd-head">${back}<div class="qd-head-main">${head}</div>`
      + dialogWideButtonHtml(prefs.questionWide)
      + '<button type="button" class="m3-icon-button qd-x" data-qd-close aria-label="閉じる" title="閉じる"><span class="material-symbols-outlined" aria-hidden="true">close</span></button></header>'
      + `<div class="qd-body" tabindex="0" role="region" aria-label="内容">${layer.body}</div>`
      + `${layer.foot ? `<footer class="qd-foot">${layer.foot}</footer>` : ''}</section>`);
    // The layer's heading names the dialog while it is on top, whatever markup the head was given in.
    const h = layerEl(layer.key).querySelector('.qd-head h2');
    if (h) h.id ||= `qd-title-${n}`;
    core.push(layer);
    // A layer going on over another comes in from the right; the first one has the dialog's own entrance. Set before the others are
    // hidden, cleared by replayClass once it has played, so a later layer coming back does not replay this one.
    if (core.depth() > 1) replayClass(layerEl(layer.key), 'mo-from-right', 300);
    // A sheet before it opens, or its way in would not play.
    if (!dlg().open) { applyWide(); applySheet(); dlg().showModal(); }
    showTop();
    return true;
  }

  return {
    push, pop, closeAll, layerEl,
    isOpen: () => bound && dlg().open && core.depth() > 0,
    depth: () => core.depth(),
    has: key => core.layers.some(l => l.key === key),
    /* The layers, bottom first. */
    layers: () => core.layers,
  };
})();
