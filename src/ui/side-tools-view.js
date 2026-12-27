/* ── The tool window strip at the right edge of 「いまの仕事」: the page's half (side-tools.js has the rules and the markup) ──
   A strip of icons (#side-strip) and, beside it, the column a panel opens in (#side-col, with a host in it for each panel). A panel is
   registered with `sideToolsRegister` (the contract is in side-tools.js); the strip gives it its host, tells it when it is shown, hidden
   and resized and what is selected, and the panel tells the strip when it wants to close, has a count to show, or wants room. One
   panel is open at a time: another icon switches. The column is the second of #work-view's three (the terminal, the panel, the strip)
   and pushes the terminal aside by growing in width; where the work area cannot leave the terminal its room beside even the least width, the
   column is laid over the terminal from the right instead (`#work-view.side-overlay`).

   The strip is there only in 「いまの仕事」's own list (not in レビュー's, not beside the board, not in a window 720px or narrower). Whenever
   it goes away (the view is left, the review list, the board's sidebar, a narrow window, the page unloading) the open panel is told `hide`,
   at once, and it opens again where it was when the strip comes back: what the person had open is `prefs.sidePanel`, which only closing
   a panel (not the strip going away) clears. `sideToolsSync` is the one place that decides it, and is called wherever the view, the list
   or the board's sidebar can change. Loaded after width-handle.js (`bindWidthHandle`) and work-term-draw.js (`workTermOn`), and before the panels that register. */

/* The width moves with the emphasized curves of the M3 motion tokens: decelerating when it opens, accelerating when it closes. */
const SIDE_OPEN = { duration: 300, easing: 'cubic-bezier(.05, .7, .1, 1)' };
const SIDE_CLOSE = { duration: 200, easing: 'cubic-bezier(.3, 0, .8, .15)' };
const SIDE_NARROW = '(max-width: 720px)';

/* What the strip keeps. `regs` are the registered panels in the strip's order, `hosts` and `badges` are by id. `open` is the panel the
   person asked for: it is not `shownId`, the panel whose `show` has been called and `hide` has not, which lasts until a closing animation
   has ended. `sel` is the selection last given, `wide` whether a panel has asked for the room, `token` which animation is the current
   one, `drawn` whether the buttons are in the page (they need `IS_MAC`, which is read later than this file) and `checked` whether the
   saved panel has been checked against the registry. `absent` is the optional panels that have no button now (`setPresent`), and `back` the
   optional panel that was open when the strip went away, which comes back with it: an optional panel is never `prefs.sidePanel`, so nothing
   else would bring it back. */
const sideTools = { regs: [], hosts: new Map(), badges: new Map(), absent: new Set(), back: '', open: null, shownId: null, sel: sideSel(), wide: false, anim: null, token: 0, drawn: false, checked: false, shown: false, openSeq: 0 };

const sideColEl = () => wk('side-col');
const sideStripEl = () => wk('side-strip');
/* Every registration, absent or not: what a panel's own calls (`hide`, `select`, a close in flight) are looked up by. */
const sideRegOf = id => sideTools.regs.find(r => r.id === id) || null;
/* Whether the panel has a button now: all of them do but an optional one that has not been made present. What opens, is numbered and is
   remembered goes through this, not through `sideRegOf`. */
const sideIsPresent = id => !sideTools.absent.has(id);
const sideButtonOf = id => sideStripEl().querySelector(`[data-side-btn="${CSS.escape(id)}"]`);

/* Whether the strip is there now: in 「いまの仕事」's own list, not beside the board, not in a window 720px or narrower, and with the work view
   really on screen (the first-run guide hides it with `body.empty-guide-on`, empty-guide.js, which calls `sideToolsSync` when it comes and goes). */
const sideToolsOn = () => view === 'work' && nav.list !== 'review' && !boardSideOn() && !matchMedia(SIDE_NARROW).matches
  && !document.body.classList.contains('empty-guide-on');

/* The width of the work area, where the terminal and the panel share it: #work-view less the strip. The room the window leaves is
   measured there (the stylesheet measures the same with 100cqw less the strip). 0 is a view not on screen. */
function sideToolsAreaWidth() {
  const w = wk('work-view').clientWidth;
  return w > 0 ? Math.max(0, w - SIDE_TOOLS.strip) : 0;
}

/* The width the shown panel has on screen now (not widened). */
function sideToolsWidth() {
  const reg = sideRegOf(sideTools.shownId);
  return reg ? sideEffectiveWidth(sideBounds(reg), sideWidthOf(reg, prefs.sidePanelWidths), sideToolsAreaWidth()) : 0;
}

/* The terminal fits its host again: it has changed size while the column came or went, and what it fitted to on the way is not the end. */
const sideRefit = () => workTerm.term?.fit?.();

/* The shown panel is told its size. */
function sideNotifyResize() {
  const reg = sideRegOf(sideTools.shownId);
  const col = sideColEl();
  if (!reg || col.hidden) return;
  try { reg.resize({ width: col.offsetWidth, height: col.clientHeight, area: sideToolsAreaWidth() }); } catch (e) { console.error(`side panel ${reg.id}: resize failed`, e); }
}

/* ── the strip ── */

/* The buttons are drawn when the strip is first shown, and from then on only their state changes (a press would otherwise lose the keyboard). */
function sideDrawStrip() {
  sideStripEl().innerHTML = sideStripHtml(sideTools.regs, { openId: sideTools.open, badges: sideTools.badges, mac: IS_MAC, absent: sideTools.absent });
  sideTools.drawn = true;
}

function sideSyncStrip() {
  if (!sideTools.drawn) return;
  for (const reg of sideTools.regs) {
    const b = sideButtonOf(reg.id);
    if (!b) continue;
    const badge = sideBadgeText(sideTools.badges.get(reg.id));
    b.setAttribute('aria-expanded', sideTools.open === reg.id ? 'true' : 'false');
    b.setAttribute('aria-label', sideButtonLabel(reg, sideTools.badges.get(reg.id)));
    const el = b.querySelector('.side-badge');
    el.textContent = badge;
    el.hidden = !badge;
  }
}

/* The width the stylesheet clamps to the room, and whether the column is laid over the terminal. */
function sideSyncLayout() {
  const reg = sideRegOf(sideTools.shownId);
  if (reg) document.body.style.setProperty('--side-w', `${sideWidthOf(reg, prefs.sidePanelWidths)}px`);
  wk('work-view').classList.toggle('side-overlay', !!reg && sideOverlays(sideBounds(reg), sideToolsAreaWidth()));
}

/* The handle says the width the panel has (a narrow work area caps it below what was set) and the range it can be dragged in. */
function sideSyncHandle() {
  const reg = sideRegOf(sideTools.shownId);
  if (!reg) return;
  const handle = wk('side-resize');
  const [min, max] = sideHandleRange(reg);
  handle.setAttribute('aria-valuemin', String(min));
  handle.setAttribute('aria-valuemax', String(max));
  handle.setAttribute('aria-valuenow', String(sideToolsWidth()));
}

/* The range the handle moves in: the panel's, but where the work area leaves less than its least width (laid over a narrow terminal) the
   least is the room there is, so the range is never upside down. */
function sideHandleRange(reg) {
  const b = sideBounds(reg);
  const max = sideDragMax(b, sideToolsAreaWidth());
  return [Math.min(b.min, max), max];
}

/* ── animation ── */

/* Plays `frames` on the column's width and calls `done` when it ends, or at once with the motion off (reduced motion, no Element.animate).
   A newer animation takes over from an older: the older one's `done` is never called. The fill is dropped at the end, so the width is the
   stylesheet's again. */
function sideAnimate(frames, opts, done) {
  const mine = ++sideTools.token;
  sideTools.anim?.cancel();
  const anim = motionAnimate(sideColEl(), frames, { ...opts, fill: 'forwards' });
  sideTools.anim = anim;
  let ended = false;
  const end = () => {
    if (ended || sideTools.token !== mine) return;
    ended = true;
    sideTools.anim = null;
    done?.();
    try { anim?.cancel(); } catch { /* already gone */ }
    sideRefit();
    sideNotifyResize();
  };
  if (!anim) return end();
  anim.onfinish = end;
  anim.oncancel = end;
}

/* Stops the animation that is running, wherever it has got to, so the width can be read (or the next animation started) from there. */
function sideStopAnim() {
  sideTools.token++;
  sideTools.anim?.cancel();
  sideTools.anim = null;
}

/* ── open and close ── */

/* The shown panel is told `hide` and its host goes: the one place that happens, whatever the reason. */
function sideHide() {
  const id = sideTools.shownId;
  if (!id) return;
  sideTools.shownId = null;
  const reg = sideRegOf(id);
  try { reg?.hide(); } catch (e) { console.error(`side panel ${id}: hide failed`, e); }
  const host = sideTools.hosts.get(id);
  if (host) host.hidden = true;
  sideTools.wide = false;
  sideColEl().classList.remove('is-wide');
}

/* Opens panel `id` (another that is open is switched away from, at once, and the width moves from where it is to the new panel's). `focus`
   puts the keyboard into the panel, for what the person asked for with a press or a key. Returns whether it is open. */
function sideToolsOpen(id, { animate = true, focus = false } = {}) {
  const reg = sideRegOf(id);
  if (!reg || !sideIsPresent(id) || !sideToolsOn()) return false;
  const col = sideColEl();
  if (sideTools.open === id && sideTools.shownId === id) return true;
  // Opened again while it was closing, or another panel is open: that one goes before this comes. The width starts from where it is.
  const from = col.hidden ? 0 : col.offsetWidth;
  sideStopAnim();
  sideHide();
  const mine = ++sideTools.openSeq;
  sideTools.open = id;
  sideTools.shownId = id;
  sideTools.back = '';
  // An optional panel is not what is remembered: the one the person had stays, for the next load. Hiding or closing it clears that, as any close does.
  if (!reg.optional && prefs.sidePanel !== id) { prefs.sidePanel = id; savePrefs(); }
  for (const [hid, host] of sideTools.hosts) host.hidden = hid !== id;
  sideSyncLayout();
  // Shown again at once, whatever was closing: `hidden` is only set when a closing animation has ended with nobody having reopened it.
  col.inert = false;
  col.hidden = false;
  sideSyncHandle();
  try { reg.show(sideTools.sel, { focus }); } catch (e) { console.error(`side panel ${id}: show failed`, e); }
  // The panel closed itself in `show` (or another open began): that is the newer operation's, and the column is not animated open over it.
  if (sideTools.openSeq !== mine || sideTools.open !== id) return false;
  sideSyncStrip();
  const to = col.offsetWidth;
  if (animate && from !== to) sideAnimate([{ width: `${from}px` }, { width: `${to}px` }], SIDE_OPEN);
  else { sideRefit(); sideNotifyResize(); }
  return true;
}

/* The person closes the open panel: the width goes back to nothing, the panel is told `hide` when it has, and it is not opened again.
   The keyboard goes back to the panel's button when it was in the column (or `focus`: closed by a key or a button of the panel's own). */
function sideToolsClose({ focus = false } = {}) {
  const id = sideTools.open;
  if (!id) return;
  const col = sideColEl();
  const inside = focus || col.contains(document.activeElement);
  sideTools.open = null;
  sideTools.back = '';
  // Whatever panel it was: nothing is open now, so nothing is remembered as open (the panel that was remembered while an optional one was
  // shown would otherwise come back, unasked, on the next `sideToolsSync`).
  if (prefs.sidePanel) { prefs.sidePanel = ''; savePrefs(); }
  if (inside) sideButtonOf(id)?.focus({ preventScroll: true });
  // Nothing in it can be pressed while it goes.
  col.inert = true;
  sideSyncStrip();
  sideAnimate([{ width: `${col.offsetWidth}px` }, { width: '0px' }], SIDE_CLOSE, () => {
    // Opened again while it was closing: the newer animation has taken over and this is not reached; a guard all the same.
    if (sideTools.open) return;
    col.hidden = true;
    sideHide();
  });
}

/* The strip goes away, or the page leaves: the shown panel is told `hide` at once with no animation, and nothing is forgotten (what was open
   comes back with the strip). Safe whenever it is called: with nothing shown it does nothing. */
function sideToolsShut() {
  const col = sideColEl();
  if (!col || (col.hidden && !sideTools.shownId)) return;
  const inside = col.contains(document.activeElement);
  sideStopAnim();
  if (sideRegOf(sideTools.open)?.optional) sideTools.back = sideTools.open;
  sideTools.open = null;
  col.hidden = true;
  col.inert = false;
  sideHide();
  wk('work-view').classList.remove('side-overlay');
  sideSyncStrip();
  if (inside && workTermOn()) workTerm.term?.focus?.();
}

/* A press of a button or of a key: opens the panel, or closes it when it is the one open. Inert where the strip is not there. */
function sideToolsToggle(id, { focus = false } = {}) {
  if (!sideToolsOn() || !sideRegOf(id) || !sideIsPresent(id)) return false;
  if (sideTools.open === id) sideToolsClose({ focus });
  else sideToolsOpen(id, { focus });
  return true;
}

/* The id of the panel the Nth button (1 is the first) is, or null. */
const sideToolsIdAt = n => sideIdAt(sideTools.regs, n, sideTools.absent);

/* An optional panel gets its button, or loses it. Gone, it is shut at once if it is open or still closing (no animation, `hide` called, the
   keyboard to the middle terminal if it was in the column), what is remembered is forgotten if it was open or names the panel, and the buttons are
   drawn again without it, the keyboard staying on the strip where it was there: on the same button, or the one nearest it. */
function sideSetPresent(id, on) {
  if (!sideRegOf(id) || sideIsPresent(id) === on) return;
  if (on) {
    sideTools.absent.delete(id);
    // Not drawn yet (the strip is not shown): the next `sideToolsSync` draws it, with the button.
    if (sideTools.shown) sideDrawStrip();
    else sideTools.drawn = false;
    return;
  }
  const wasOpen = sideTools.open === id || sideTools.shownId === id;
  if (wasOpen) sideToolsShut();
  sideTools.absent.add(id);
  if (sideTools.back === id) sideTools.back = '';
  // Shut by this, nothing is open, as when the person closes a panel; and what is remembered is forgotten if it names the panel.
  if (prefs.sidePanel && (wasOpen || prefs.sidePanel === id)) { prefs.sidePanel = ''; savePrefs(); }
  if (!sideTools.drawn) return;
  const strip = sideStripEl();
  const held = strip.contains(document.activeElement) ? document.activeElement.dataset?.sideBtn : null;
  const order = sideTools.regs.map(r => r.id);
  sideDrawStrip();
  if (!held) return;
  // The button that had the keyboard is gone with the panel: the one before it, else the one after, else the terminal.
  const near = [...order.slice(0, order.indexOf(held)).reverse(), ...order.slice(order.indexOf(held) + 1)].find(sideIsPresent);
  const target = sideIsPresent(held) ? held : near;
  if (target) sideButtonOf(target)?.focus({ preventScroll: true });
  else if (workTermOn()) workTerm.term?.focus?.();
}

/* A panel asks for the room (a report is wide): the column is as wide as the window allows, or as the person set it. Returns whether it is
   wide now: it is not where widening would not make it wider. */
function sideSetWide(on, animate = true) {
  const col = sideColEl();
  // A close in flight (the person has closed it, `hide` has not run yet) is not interrupted: stopping its animation would leave the column
  // shown and inert.
  if (!sideTools.shownId || sideTools.open !== sideTools.shownId) return false;
  if (sideTools.wide === on && col.classList.contains('is-wide') === on) return on;
  if (on && !sideWideUseful(sideToolsAreaWidth(), sideToolsWidth())) return false;
  // Read from where an animation on the width has got to, then let it go: the width asked of the stylesheet is the one to animate to.
  const from = col.offsetWidth;
  sideStopAnim();
  sideTools.wide = on;
  col.classList.toggle('is-wide', on);
  const to = col.offsetWidth;
  if (animate && !col.hidden && from !== to) sideAnimate([{ width: `${from}px` }, { width: `${to}px` }], { duration: 250, easing: SIDE_OPEN.easing });
  else { sideRefit(); sideNotifyResize(); }
  return on;
}

/* A panel has changed its layout (a `multi` panel's `layout`): the width of the new layout is applied, moving from where the column is. */
function sideRelayout(animate = true) {
  const col = sideColEl();
  // A close in flight is not interrupted, as for `sideSetWide`.
  if (!sideTools.shownId || sideTools.open !== sideTools.shownId) return;
  const from = col.hidden ? 0 : col.offsetWidth;
  sideStopAnim();
  sideSyncLayout();
  sideSyncHandle();
  const to = col.offsetWidth;
  if (animate && !col.hidden && from !== to) sideAnimate([{ width: `${from}px` }, { width: `${to}px` }], { duration: 250, easing: SIDE_OPEN.easing });
  else { sideRefit(); sideNotifyResize(); }
}

/* ── the selection and the page ── */

/* What each panel is told is selected: given to every registered panel, shown or not, on every drawing of the middle terminal, so a hidden
   panel can keep its count current (it does nothing heavier while hidden: that starts in `show`). */
function sideToolsSelect(sel) {
  sideTools.sel = sideSel(sel);
  if (!sideTools.drawn) return;
  for (const reg of sideTools.regs) {
    try { reg.select(sideTools.sel); } catch (e) { console.error(`side panel ${reg.id}: select failed`, e); }
  }
}

/* The selection as the page has it now, for a task (null for none) and the session whose terminal is in the middle. Call it inside
   `withPanelState`: the task is the one of the board that was selected. */
const sideSelOf = (task, session = null) => sideSel({
  board: nav.board, slug: task?._slug || '', task: isTaskRef(nav.task) ? nav.task : null, session: session?.id || null,
});

/* The selection as the page has it now, for what happens outside a drawing of the terminal (`sideToolsFollow` gives it to the panels). */
function sideSelNow() {
  return withPanelState(() => {
    const task = workTermOn() && isTaskRef(nav.task) ? taskById(nav.task) || null : null;
    // A worktree with no process is no row of the list, but it is the session in the middle (as `drawWorkTerm` has it).
    const session = !workTermOn() ? null : workSelected()?.session || (isSessRef(nav.task) ? sessOfRef(nav.task) : null);
    return sideSelOf(task, session);
  });
}
function sideToolsFollow() {
  sideToolsSelect(sideSelNow());
}

/* The strip as the page is now: shown where it belongs and gone where it does not, with the open panel told `hide` when it goes, and the
   saved panel opened again when it is back. Called wherever the view, the list or the board's sidebar can change. With `sel` (a drawing of
   the middle terminal has one) the panels are told the selection too, after the saved one has been opened, which is shown with it. */
function sideToolsSync(sel) {
  if (!sideTools.regs.length) return;
  if (sel) sideTools.sel = sideSel(sel);
  const on = sideToolsOn();
  const strip = sideStripEl();
  strip.hidden = !on;
  const was = sideTools.shown;
  sideTools.shown = on;
  if (!on) return sideToolsShut();
  if (!sideTools.drawn) sideDrawStrip();
  // What was saved is trusted no further than the registry: an id that is no panel is none.
  if (!sideTools.checked) {
    sideTools.checked = true;
    if (typeof prefs.sidePanel !== 'string' || !sideRegOf(prefs.sidePanel) || !sideIsPresent(prefs.sidePanel)) prefs.sidePanel = '';
  }
  const back = sideTools.back && sideIsPresent(sideTools.back) ? sideTools.back : '';
  sideTools.back = '';
  if (!sideTools.open && (back || prefs.sidePanel)) {
    // Coming back before the view has drawn: the selection kept is the one from before, so the panel is shown the one there is now.
    if (!sel) sideTools.sel = sideSelNow();
    sideToolsOpen(back || prefs.sidePanel, { animate: false });
  }
  else if (sideTools.shownId) { sideSyncLayout(); sideSyncHandle(); }
  // Back after being away: what was selected meanwhile was stored but not delivered, so a hidden panel's count is the new selection's.
  if (sel) sideToolsSelect(sel);
  else if (!was) sideToolsSelect(sideTools.sel);
}

/* Registers panel `reg` (side-tools.js says what it is): it gets its host here and is told `mount` at once. Returns what the panel tells the
   strip with (`{ close({ focus }), setBadge(n), requestWide(on, { animate }), relayout({ animate }), setPresent(on) }`, `requestWide` saying whether the panel is wide now), or null when the registration is not taken (the reason is on the console). */
function sideToolsRegister(reg) {
  const why = sideRegistrationProblem(reg) || (sideRegOf(reg?.id) ? 'already registered' : null);
  if (why) {
    console.error(`side panel not registered: ${why}`);
    return null;
  }
  const host = document.createElement('div');
  host.className = 'side-host';
  host.id = `side-host-${reg.id}`;
  host.dataset.sideHost = reg.id;
  host.setAttribute('role', 'region');
  host.setAttribute('aria-label', reg.label);
  host.hidden = true;
  wk('side-hosts').appendChild(host);
  try {
    reg.mount(host);
  } catch (e) {
    host.remove();
    console.error(`side panel ${reg.id}: mount failed`, e);
    return null;
  }
  sideTools.hosts.set(reg.id, host);
  if (reg.optional === true) sideTools.absent.add(reg.id);
  sideTools.regs = sideOrdered([...sideTools.regs, reg]);
  // What was saved for it is made to fit its range here, so a width that is too wide or too narrow is not carried.
  prefs.sidePanelWidths = { ...prefs.sidePanelWidths, [reg.id]: sideCleanWidthOf(reg, prefs.sidePanelWidths?.[reg.id]) };
  sideTools.drawn = false;
  return {
    close: opts => (sideTools.open === reg.id ? sideToolsClose(opts) : undefined),
    setBadge: n => {
      sideTools.badges.set(reg.id, n);
      sideSyncStrip();
    },
    requestWide: (on, opts) => (sideTools.shownId === reg.id ? sideSetWide(!!on, opts?.animate !== false) : false),
    relayout: opts => (sideTools.shownId === reg.id ? sideRelayout(opts?.animate !== false) : undefined),
    setPresent: on => sideSetPresent(reg.id, !!on),
  };
}

/* ── wiring ── */

for (const [name, value] of Object.entries(sideCssVars())) document.body.style.setProperty(name, value);

sideStripEl().addEventListener('click', e => {
  const b = e.target.closest('[data-side-btn]');
  if (b) sideToolsToggle(b.dataset.sideBtn, { focus: true });
});

/* The panel's left edge is the handle for its width, which is how far the pointer is from the column's right edge. The range and the
   default are those of the panel that is shown, and the width is kept for it (in the layout it is in). */
bindWidthHandle(wk('side-resize'), {
  read: sideToolsWidth,
  min: () => { const r = sideRegOf(sideTools.shownId); return r ? sideHandleRange(r)[0] : 0; },
  max: () => { const r = sideRegOf(sideTools.shownId); return r ? sideHandleRange(r)[1] : 0; },
  reset: () => { const r = sideRegOf(sideTools.shownId); return r ? sideBounds(r).def : 0; },
  dir: -1,
  at: x => sideColEl().getBoundingClientRect().right - x,
  // `bindWidthHandle` writes `aria-valuenow` after this returns, from the width it was given: the handle says the width the panel has (a
  // narrow work area caps it below what was set) once that has been written.
  apply: w => {
    const reg = sideRegOf(sideTools.shownId);
    if (!reg) return;
    prefs.sidePanelWidths = sideWithWidth(prefs.sidePanelWidths, reg, w);
    sideSyncLayout();
    queueMicrotask(() => { sideSyncHandle(); sideNotifyResize(); });
  },
});

/* Escape on the handle is the panel's, as it is anywhere in the panel: it is passed to the shown panel's host, which decides what it means
   (the strip has no meaning for it of its own). An IME conversion's Escape is not ours. */
wk('side-resize').addEventListener('keydown', e => {
  if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
  const host = sideTools.hosts.get(sideTools.shownId);
  if (!host || sideTools.open !== sideTools.shownId) return;
  e.preventDefault();
  e.stopPropagation();
  host.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
});

/* The window became narrow or wide again: the strip is shown or not. */
matchMedia(SIDE_NARROW).addEventListener('change', () => sideToolsSync());
/* The page is going: the panel is told `hide`, so what it holds open (a report's address, a stream) is let go. */
addEventListener('pagehide', () => sideToolsShut());

/* The work area changed width (a window resize, the list's handle, the rail's toggle): whether the column is laid over the terminal is
   asked again, the handle says the width it has now, and the panel is told its size. #work-view's own width is not the column's (the
   column sits inside it and only takes from the terminal), so the column's animation does not feed back into this; a width that has not
   changed (in neither width nor height: the panel is told its height too) is ignored. Once a frame. */
let sideAreaSeen = '';
let sideAreaQueued = false;
function sideOnArea() {
  sideAreaQueued = false;
  const area = wk('work-view');
  const size = `${area.clientWidth}x${area.clientHeight}`;
  if (size === sideAreaSeen) return;
  sideAreaSeen = size;
  if (!sideTools.shownId) return;
  sideSyncLayout();
  sideSyncHandle();
  sideRefit();
  sideNotifyResize();
}
if (typeof ResizeObserver === 'function') {
  new ResizeObserver(() => {
    if (sideAreaQueued) return;
    sideAreaQueued = true;
    requestAnimationFrame(sideOnArea);
  }).observe(wk('work-view'));
}
