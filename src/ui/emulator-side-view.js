/* ── The Android emulators beside the terminal: the page's half (emulator-side.js has the markup, the messages and the numbers) ──
   The second panel of the tool window strip (side-tools-view.js). It lists the emulators that run on this machine (`GET /api/emulators`, on
   `show` and then every EM_POLL_MS while shown; selecting a task reads nothing; the icon's badge is the exception, below), puts them in tabs (side-tabs-view.js, which also splits two
   of them side by side and folds the split back to tabs where there is no room) and streams the screen of the ones that are on screen: one
   in tabs, two in a split. A screen is a WebSocket of its own to `/api/emulators/screen`, opened when its pane is visible and closed
   when it is not and whenever the panel is hidden, so nothing runs for a panel nobody sees. The one thing read while it is hidden is the count on the icon's badge, which comes from the work document (`emuFollowWork`), not from the listing. Pictures are PNG in binary messages, decoded
   one at a time and drawn on a canvas with their proportions kept (the latest one waits while one is decoding, so the screen never ends on
   a picture that was dropped). A press, a drag and a release on the picture are sent as one finger (primary pointer, captured); a finger that
   is down when the pane goes (a tab switched, the panel hidden, the connection lost) is cancelled first. The bar under the screen sends
   戻る, ホーム and 最近のアプリ. A press on the picture also gives the keyboard to a text area that is not seen (`.emu-input`): while it has
   it, keys (`EM_TYPED_KEYS`), typed characters and a paste go to the emulator, an input method's confirmed text goes as one text, and a frame
   shows that the keys are the emulator's. Tab goes to the emulator, Shift+Tab leaves, Escape hides the panel, and the page's own shortcuts and
   ctrl / meta / alt combinations are left alone. Loaded after side-tools-view.js (which it registers with) and side-tabs-view.js. */

/* What the panel keeps. `views` are the emulators by id (each with its pane, its connection and what the finger is doing), `list` the
   listing last read, `gen` which show it is (an answer that comes after the panel was hidden is dropped), `fetching` the show a read is
   under way for, `loaded` whether a listing has come in this show, and `wantFocus` that the keyboard is to go in when it has. */
const emuSide = { host: null, frame: null, views: new Map(), list: [], labels: new Map(), shown: false, gen: 0, fetching: -1, loaded: false, failed: false, timer: 0, wantFocus: false, focusWas: null, avds: [], sdk: true, fastUntil: 0, running: [], mutations: 0, again: false };

/* What the panel tells the strip with ({ close, setBadge, requestWide, relayout }), once it is registered (the bottom of this file). */
let emuStrip = null;

/* The panel's registration. It keeps its layout here, which the strip reads (`sideLayout`): two screens side by side need more room than one. */
const emuReg = {
  id: 'emulator', icon: 'smartphone', label: 'エミュレータ', multi: true,
  widths: { tabs: { min: 300, def: 380, max: 640 }, split: { min: 600, def: 780, max: 1200 } },
  layout: 'tabs',
};

const emuEl = () => emuSide.host;
/* Whether the message was sent: a socket that is still connecting or closed takes nothing. */
const emuSend = (v, msg) => {
  if (!msg || !v.ws || v.ws.readyState !== WebSocket.OPEN) return false;
  v.ws.send(msg);
  return true;
};

/* ── one emulator's screen ── */

function emuMakeView(entry) {
  const pane = document.createElement('section');
  pane.className = 'emu-pane';
  pane.dataset.emuId = entry.id;
  pane.innerHTML = emPaneHtml(entry);
  const v = {
    id: entry.id, entry, pane, state: 'idle', ws: null, opened: false, bitmap: null, decoding: false, queued: null, token: 0,
    off: false, pressed: false, pointerId: null, last: null, moveRaf: 0, sizeTimer: 0, sentSize: '', ro: null,
  };
  if (entry.controllable) emuWireView(v);
  return v;
}

const emuCanvasOf = v => v.pane.querySelector('.emu-canvas');
const emuBoxOf = v => v.pane.querySelector('.emu-screen')?.getBoundingClientRect() || { width: 0, height: 0 };
const emuSizeOf = v => { const b = emuBoxOf(v); return emCanvasSize(b.width, b.height, window.devicePixelRatio || 1); };

/* The canvas has as many pixels as the screen's box has on the display (a canvas of another size is scaled blurred), and the picture is
   drawn again after it was cleared by resizing it. */
function emuFitCanvas(v) {
  const canvas = emuCanvasOf(v);
  const size = emuSizeOf(v);
  if (!canvas || !size) return;
  if (canvas.width !== size.w || canvas.height !== size.h) { canvas.width = size.w; canvas.height = size.h; }
  emuDraw(v);
}

function emuDraw(v) {
  const canvas = emuCanvasOf(v);
  const ctx = canvas?.getContext('2d');
  if (!ctx) return;
  ctx.clearRect(0, 0, canvas.width, canvas.height);
  if (!v.bitmap) return;
  const fit = emFitRect(canvas.width, canvas.height, v.bitmap.width, v.bitmap.height);
  ctx.drawImage(v.bitmap, fit.x, fit.y, fit.w, fit.h);
}

/* What the cover over the screen says (nothing hides it), and whether it offers 「再接続」. */
function emuCover(v, text, retry = false) {
  const cover = v.pane.querySelector('.emu-cover');
  if (!cover) return;
  cover.hidden = !text;
  cover.querySelector('.emu-cover-text').textContent = text || '';
  cover.querySelector('.emu-retry').hidden = !retry;
}

/* A picture is decoded one at a time; one that comes in meanwhile waits (the latest of them), and is the next. */
function emuOnFrame(v, buf) {
  if (v.decoding) { v.queued = buf; return; }
  v.decoding = true;
  const mine = v.token;
  createImageBitmap(new Blob([buf], { type: 'image/png' })).then(bitmap => {
    if (mine !== v.token) { bitmap.close?.(); return; }
    v.bitmap?.close?.();
    v.bitmap = bitmap;
    emuFitCanvas(v);
    if (!v.off) emuCover(v, '');
  }).catch(() => { /* a picture that cannot be decoded is skipped: the next one is drawn */ }).finally(() => {
    v.decoding = false;
    if (v.queued) { const next = v.queued; v.queued = null; emuOnFrame(v, next); }
  });
}

function emuOnNote(v, text) {
  const note = emParseNote(text);
  if (note?.type === 'display') {
    v.off = !note.on;
    v.hintRefresh?.();
    // The picture of before is not the screen now, off or coming back: it is let go of (and a decode of it that is under way is
    // dropped), so that nothing can be touched until a picture that came after is drawn, which takes the cover away.
    v.token++;
    v.queued = null;
    v.bitmap?.close?.();
    v.bitmap = null;
    emuDraw(v);
    emuCover(v, v.off ? EM_DISPLAY_OFF : '画面を読み込み中…');
  }
}

/* The finger is lifted: with `phase` ('cancel' for a pane that goes), the emulator is told; without, it is not (the connection is gone). */
function emuEndPress(v, phase) {
  if (!v.pressed) return;
  if (v.moveRaf) cancelAnimationFrame(v.moveRaf);
  v.moveRaf = 0;
  v.pressed = false;
  v.pointerId = null;
  if (phase && v.last) emuSend(v, emTouchMsg(phase, v.last.x, v.last.y));
}

function emuConnect(v) {
  if (v.ws || !v.entry.controllable) return;
  v.state = 'connecting';
  v.opened = false;
  v.off = false;
  v.hintRefresh?.();
  emuCover(v, '接続中…');
  const size = emuSizeOf(v);
  const ws = new WebSocket(emStreamUrl(location, v.id, size, TOKEN));
  ws.binaryType = 'arraybuffer';
  v.ws = ws;
  v.sentSize = size ? `${size.w}x${size.h}` : '';
  ws.onopen = () => {
    if (v.ws !== ws) return;
    v.opened = true;
    v.state = 'live';
    v.hintRefresh?.();
    emuCover(v, '画面を読み込み中…');
    // The box may have changed while it connected, and a size sent then was dropped: the stream is asked for the size it has now.
    emuSendSize(v);
  };
  ws.onmessage = e => {
    if (v.ws !== ws) return;
    if (typeof e.data === 'string') emuOnNote(v, e.data);
    else emuOnFrame(v, e.data);
  };
  ws.onclose = e => {
    if (v.ws !== ws) return;
    v.ws = null;
    emuEndPress(v, null);
    v.state = 'closed';
    v.code = e.code;
    v.hintRefresh?.();
    v.token++;
    v.queued = null;
    emuCover(v, emCloseText(e.code, e.reason, v.opened), emCanReconnect(e.code));
  };
}

/* The connection goes, by the page's choice: a finger that is down is cancelled first, and the picture is let go of. */
function emuDisconnect(v) {
  emuEndPress(v, 'cancel');
  clearTimeout(v.sizeTimer);
  const ws = v.ws;
  v.ws = null;
  v.token++;
  v.queued = null;
  if (ws) { ws.onclose = null; ws.close(1000); }
  v.bitmap?.close?.();
  v.bitmap = null;
  v.state = 'idle';
  v.hintRefresh?.();
  emuDraw(v);
}

function emuDestroy(v) {
  emuDisconnect(v);
  v.ro?.disconnect();
  v.pane.remove();
}

/* The pointer is a finger: only the primary one, only the main button, and only a press on the picture (the bars beside it are not the screen). */
function emuWireView(v) {
  const canvas = emuCanvasOf(v);
  const point = (e, clamp) => (v.bitmap ? emPointToUnit(canvas.getBoundingClientRect(), v.bitmap.width, v.bitmap.height, e.clientX, e.clientY, { clamp }) : null);
  const input = v.pane.querySelector('.emu-input');
  const hint = v.pane.querySelector('.emu-key-hint');
  const live = () => v.state === 'live' && !v.off;
  // What the hint says: the text being composed while an input method has one open, else where the keys go.
  let preview = '';
  const renderHint = () => {
    if (hint) hint.textContent = preview || (live() ? hint.dataset.emuHint : EM_KEY_HINT_OFFLINE);
  };
  const showHint = composing => { preview = composing; renderHint(); };
  // Called whenever the connection or the display changes, so that the hint does not say what was true before; a preview in progress stays.
  v.hintRefresh = renderHint;
  // A text typed: over the text cap it goes as a paste, which has a larger one.
  const sendTyped = text => {
    if (!live()) return;
    const msg = emTypedMsg(text);
    // Over the paste's cap too: said as a refused paste is, not dropped unseen.
    if (msg) emuSend(v, msg); else emuStatus(EM_PASTE_TOO_LONG);
  };
  // The text area only receives; whatever it ends up holding is not wanted, and it is emptied after the event that put it there is over.
  const clearInput = () => { if (input) input.value = ''; };
  // The text an input method confirmed in this turn of the event loop, which WebKit may report once more as an `insertText`.
  let committed = null;
  // The pending emptying of the text area after a confirmation: a composition that starts before it runs must not lose its marked text.
  let cleanup = 0;
  // Whether an input method has a composition open in the text area.
  let composing = false;
  canvas.addEventListener('pointerdown', e => {
    // Focus goes to the text area even for a press that is not sent (beside the picture, or before it is live): the keys follow where the
    // pointer was last put. The press's own default would take the focus off it again (to the body), so that is cancelled for every press.
    e.preventDefault();
    // A conversion that is open is confirmed first, so that its text goes to the field it was typed for and not to the one this press may
    // move Android's focus to: leaving the text area ends the composition (`compositionend` sends it) before the touch below is sent.
    if (composing) input?.blur();
    input?.focus({ preventScroll: true });
    showHint('');
    if (!e.isPrimary || e.button !== 0 || v.pressed || v.state !== 'live' || v.off) return;
    const pt = point(e, false);
    if (!pt) return;
    canvas.setPointerCapture?.(e.pointerId);
    v.pressed = true;
    v.pointerId = e.pointerId;
    v.last = pt;
    emuSend(v, emTouchMsg('down', pt.x, pt.y));
  });
  canvas.addEventListener('pointermove', e => {
    if (!v.pressed || e.pointerId !== v.pointerId) return;
    v.last = point(e, true) || v.last;
    // Once a frame, whatever the pointer's rate: the latest place is the one that is sent.
    if (!v.moveRaf) v.moveRaf = requestAnimationFrame(() => { v.moveRaf = 0; if (v.pressed) emuSend(v, emTouchMsg('move', v.last.x, v.last.y)); });
  });
  canvas.addEventListener('pointerup', e => {
    if (!v.pressed || e.pointerId !== v.pointerId) return;
    v.last = point(e, true) || v.last;
    emuEndPress(v, 'up');
    canvas.releasePointerCapture?.(e.pointerId);
  });
  canvas.addEventListener('pointercancel', e => { if (e.pointerId === v.pointerId) emuEndPress(v, 'cancel'); });
  canvas.addEventListener('lostpointercapture', e => { if (e.pointerId === v.pointerId) emuEndPress(v, 'cancel'); });
  canvas.addEventListener('contextmenu', e => e.preventDefault());
  if (input) {
    input.addEventListener('focus', () => {
      showHint('');
      // The screen the keyboard is on is the selected tab of its side, and its side the one in use, as a click on its tab makes it: a split
      // that folds keeps that side, so the screen being typed into is not the one hidden.
      const st = emuSide.frame?.state();
      const side = st && stSideOf(st, v.id);
      if (side && (st.focus !== side || st[side].sel !== v.id)) emuSide.frame.select(v.id);
    });
    input.addEventListener('keydown', e => {
      if (e.isComposing || e.keyCode === 229 || e.key === 'Escape') return;
      if (e.metaKey || e.ctrlKey || e.altKey || (typeof boardShortcut === 'function' && boardShortcut(e))) return;
      const word = emKeyWordOf(e);
      // Not live: nothing is sent, so the key is the page's own (Tab moves on to 「再接続」).
      if (!word || !live()) return;
      e.preventDefault();
      emuSend(v, emKeyMsg(word));
    });
    input.addEventListener('beforeinput', e => {
      // An input method's own steps are its business until it confirms (`compositionend`), and cannot be cancelled anyway.
      if (e.isComposing || /^(insertCompositionText|deleteCompositionText|insertFromComposition)$/.test(e.inputType)) return;
      e.preventDefault();
      if (e.inputType !== 'insertText' || typeof e.data !== 'string' || e.data === '') return;
      if (committed !== null && e.data === committed) return;
      sendTyped(e.data);
    });
    input.addEventListener('compositionstart', () => { composing = true; clearTimeout(cleanup); cleanup = 0; });
    input.addEventListener('compositionupdate', e => showHint(e.data || ''));
    input.addEventListener('compositionend', e => {
      composing = false;
      showHint('');
      if (e.data) {
        sendTyped(e.data);
        committed = e.data;
      }
      // Not at once: the input method is still writing to the text area, and WebKit reports the confirmed text as an insertText right after.
      clearTimeout(cleanup);
      cleanup = setTimeout(() => { cleanup = 0; committed = null; clearInput(); }, 0);
    });
    input.addEventListener('input', e => { if (!e.isComposing) clearInput(); });
    input.addEventListener('paste', e => {
      e.preventDefault();
      const text = e.clipboardData?.getData('text/plain') || '';
      if (!text) return;
      const msg = emPasteMsg(text);
      if (!msg) emuStatus(EM_PASTE_TOO_LONG);
      else if (live()) emuSend(v, msg);
    });
  }
  if (typeof ResizeObserver === 'function') {
    v.ro = new ResizeObserver(() => {
      emuFitCanvas(v);
      clearTimeout(v.sizeTimer);
      v.sizeTimer = setTimeout(() => emuSendSize(v), EM_SIZE_DEBOUNCE_MS);
    });
    v.ro.observe(v.pane.querySelector('.emu-screen'));
  }
}

/* The size of the screen changed (a window, the split): the server is asked for pictures of that size, when it is another. */
function emuSendSize(v) {
  const size = emuSizeOf(v);
  const key = size ? `${size.w}x${size.h}` : '';
  if (!size || key === v.sentSize || v.pane.hidden) return;
  // Recorded only when it went: a socket that is still connecting drops it, and it is sent when it opens.
  if (emuSend(v, emSizeMsg(size.w, size.h))) v.sentSize = key;
}

/* ── which screens run ── */

/* The panes on screen (one in tabs, two in a split) stream while the panel is shown; the rest and a hidden panel do not. */
function emuSync() {
  const visible = new Set(emuSide.frame?.info().visible || []);
  for (const v of emuSide.views.values()) {
    // A tab of the browser that is in the background holds none: the server has a few screens to give.
    // Not before a list of this show has come in: a screen opened from what was kept may be of an emulator that has gone.
    const run = emuSide.shown && emuSide.loaded && !document.hidden && visible.has(v.id) && v.entry.controllable;
    if (run && v.state === 'idle') emuConnect(v);
    else if (!run && v.ws) emuDisconnect(v);
  }
}

/* The frame says what is on screen and in which layout: the strip is told the layout (it has a width for each), and the screens follow. */
function emuOnChange(info) {
  if (emuReg.layout !== info.layout) {
    emuReg.layout = info.layout;
    emuStrip?.relayout();
  }
  emuSync();
}

/* ── the list ── */

function emuStatus(text) {
  const el = emuEl()?.querySelector('.emu-status');
  if (el) el.textContent = text;
}

/* What the server said (`emParseOverview`'s): the tabs are the emulators that run and a placeholder for each AVD that is starting or failed. */
/* Whether the keyboard has been lost from the panel's controls: nowhere, or on an element that is gone or hidden (the frame of the tabs is hidden when the
   last emulator leaves the list). */
function emuFocusLost() {
  const at = document.activeElement;
  // Nowhere, or on an element that is gone or hidden. A control outside the panel (the terminal, where the person went meanwhile) is not lost.
  return !at || at === document.body || !at.isConnected || !!at.closest('[hidden]');
}

/* The keyboard goes to what is there now: the first 「起動」 of the empty state, else the selected tab, else the way to hide the panel. */
function emuRefocus() {
  (emuEl().querySelector('.emu-empty:not([hidden]) .emu-launch') || emuEl().querySelector('.st-tab[tabindex="0"]') || emuEl().querySelector('[data-emu-close]'))?.focus({ preventScroll: true });
}

/* `had`: whether the keyboard was in the panel before what has brought this about (a button that is disabled while its request is made has let go of it). */
function emuApplyData({ list: running, avds, sdk }, { had = emuEl().contains(document.activeElement) } = {}) {
  emuSide.avds = avds;
  emuSide.sdk = sdk;
  emuSide.running = running;
  const list = emTabs(running, avds);
  const first = !emuSide.loaded;
  const same = !first && emSameList(emuSide.list, list);
  emuSide.loaded = true;
  emuSide.failed = false;
  emuStatus('');
  // The frame is on screen before the panes are told they are visible, so that a screen opens at the size it has.
  const empty = emuEl().querySelector('.emu-empty');
  empty.hidden = list.length > 0;
  emuEl().querySelector('.emu-frame').hidden = list.length === 0;
  // Drawn again only when it differs: a list read every few seconds must not take the keyboard off a button in it.
  const emptyHtml = list.length === 0 ? emEmptyHtml(avds, sdk) : '';
  if (empty.dataset.drawn !== emptyHtml) { empty.dataset.drawn = emptyHtml; empty.innerHTML = emptyHtml; }
  if (!same) {
    // An emulator that was starting is in the list: its tab changes its id and keeps its place and whether it is selected.
    for (const [from, to] of emRenames([...emuSide.views.keys()], list)) {
      emuSide.views.set(to, emuMakeView(list.find(e => e.id === to)));
      emuSide.frame.rename(from, to);
      emuDestroy(emuSide.views.get(from));
      emuSide.views.delete(from);
    }
    const byId = new Map(list.map(e => [e.id, e]));
    for (const [id, v] of emuSide.views) {
      const e = byId.get(id);
      // Gone from the list, or its pane is another one (it can be controlled now or no more, a start failed): the pane is made again.
      if (!e || e.controllable !== v.entry.controllable || e.kind !== v.entry.kind || e.reason !== v.entry.reason) { emuDestroy(v); emuSide.views.delete(id); }
      else v.entry = e;
    }
    for (const e of list) if (!emuSide.views.has(e.id)) emuSide.views.set(e.id, emuMakeView(e));
    emuSide.list = list;
    emuSide.labels = emLabels(list);
    emuSide.frame.setIds(emIds(list), emuSide.frame.addedOn());
    emuSide.frame.refresh();
  }
  // An emulator that was not found has come back into the list (the AVD started again): its screen opens again. The ends that offer 「再接続」 wait for it.
  for (const v of emuSide.views.values()) if (v.state === 'closed' && v.code === 4404) v.state = 'idle';
  emuSync();
  // What had the keyboard is gone or hidden (a tab, its menu button, the frame): it is not left nowhere.
  if (had && emuFocusLost()) emuRefocus();
  if (emuSide.wantFocus) {
    emuSide.wantFocus = false;
    // Only if the keyboard is where it was when the panel opened (or in the panel, or nowhere): the list can come after the person has gone elsewhere.
    const at = document.activeElement;
    if (!at || at === document.body || at === emuSide.focusWas || emuEl().contains(at)) (emuEl().querySelector('.st-tab[tabindex="0"]') || emuEl().querySelector('[data-emu-close]'))?.focus({ preventScroll: true });
  }
}

/* The list is read again in EM_POLL_MS, or in EM_FAST_POLL_MS while an emulator is starting or has just been told to end: what is waited for shows up soon. */
function emuSchedule() {
  clearTimeout(emuSide.timer);
  if (!emuSide.shown) return;
  const fast = emuSide.avds.some(a => a.launching) || Date.now() < emuSide.fastUntil;
  emuSide.timer = setTimeout(() => emuReadList().then(emuSchedule), fast ? EM_FAST_POLL_MS : EM_POLL_MS);
}

/* A call to the server that changes something: the token as a header, a JSON body, and the answer's status and body. */
async function emuPost(path, body) {
  const res = await fetch(path, { method: 'POST', headers: { 'X-Adjutant-Token': TOKEN, 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  return { status: res.status, body: await res.json().catch(() => ({})) };
}

/* Something the person asked for is under way, by a key of what it is: asked again meanwhile (a second press or key), it is not done twice. The
   buttons that ask are disabled for as long. */
const emuBusy = new Set();
async function emuOnce(key, buttons, run) {
  if (emuBusy.has(key)) return;
  emuBusy.add(key);
  // A change to what the server holds: a list asked before it has ended does not know of it (see `emuReadList`).
  emuSide.mutations++;
  for (const b of buttons) b.disabled = true;
  try { await run(); } finally {
    emuSide.mutations++;
    emuBusy.delete(key);
    for (const b of buttons) b.disabled = false;
  }
}
const emuButtons = (attr, value) => [...(emuEl()?.querySelectorAll(`[${attr}]`) || [])].filter(b => b.getAttribute(attr) === value);

/* An AVD is started: its tab is there at once as 「起動中…」, and the list is read often until the emulator shows up. */
async function emuLaunch(name) {
  // What had the keyboard (a button of the empty state is disabled while it asks, and lets go of it).
  const from = emuEl().contains(document.activeElement) ? document.activeElement : null;
  let started = false;
  let mine = false;
  await emuOnce(`launch:${name}`, emuButtons('data-emu-launch', name), async () => {
    emuStatus(`${name} を起動しています…`);
    try {
      const { status, body } = await emuPost('/api/emulators/launch', { avd: name });
      if (status !== 202) {
        emuStatus(emLaunchError(status, body));
        // A list read while the request was held may say it is starting: it is read again once this has settled.
        emuSide.again = true;
        emuReadList().then(emuSchedule);
        return;
      }
      started = true;
      emuStatus('');
      // The keyboard goes to the new tab only if it is still in the panel (or nowhere): the answer can come after the person has gone on to the terminal.
      mine = !document.activeElement || document.activeElement === document.body || emuEl().contains(document.activeElement);
      emuApplyData({ list: emuSide.running, avds: emuSide.avds.map(a => (a.name === name ? { ...a, launching: true, busy: true, failed: null } : a)), sdk: emuSide.sdk });
      // The keyboard goes to the new tab, which the menu it was chosen from has let go of.
      // On the side whose ＋ was used, selected and with the keyboard: a retry of a failed start reuses its tab, which may be on the other side.
      emuSide.frame.place(emPlaceholderId(name));
      if (mine) emuSide.frame.focusTab(emPlaceholderId(name));
      emuReadList().then(emuSchedule);
    } catch {
      emuStatus('起動できませんでした。');
    }
  });
  // Refused: the button is enabled again, and the keyboard goes back to where the request came from.
  if (!started && from && from.isConnected && !from.closest('[hidden]') && emuFocusLost()) from.focus({ preventScroll: true });
}

/* Asked in the page, as a worker's tab is before it is closed (actions.js), not with confirm(): the macOS app's web view answers that with no, unasked.
   Only the button that says so ends it: cancel, Escape and the header's close all leave the emulator running. */
function emuAskStop(name) {
  const dialog = document.getElementById('emulator-stop-dialog');
  document.getElementById('emulator-stop-text').textContent = emStopConfirm(name);
  dialog.returnValue = '';
  return new Promise(resolve => {
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'stop'), { once: true });
    dialog.showModal();
  });
}

/* An emulator is ended, after the person has said yes: it goes from the list when it has gone, which is read often meanwhile. */
function emuStop(id) {
  return emuOnce(`stop:${id}`, [], async () => {
    const v = emuSide.views.get(id);
    if (!v || !(await emuAskStop(v.entry.name))) return;
    emuStatus('終了しています…');
    try {
      const { status } = await emuPost('/api/emulators/stop', { id });
      if (status !== 200) return emuStatus('終了できませんでした。');
      emuSide.fastUntil = Date.now() + EM_FAST_AFTER_STOP_MS;
      emuReadList().then(emuSchedule);
    } catch {
      emuStatus('終了できませんでした。');
    }
  });
}

/* A failed start has been read: the tab goes, once the server has forgotten it (else it would be back with the next list). */
function emuDismiss(name) {
  // Whether the keyboard is in the panel, before the button that was pressed is disabled (which takes the focus off it).
  const had = emuEl().contains(document.activeElement);
  return emuOnce(`dismiss:${name}`, emuButtons('data-emu-dismiss', name), async () => {
    try {
      const { status } = await emuPost('/api/emulators/dismiss', { avd: name });
      if (status !== 200) return emuStatus('閉じられませんでした。');
    } catch {
      return emuStatus('閉じられませんでした。');
    }
    // The button that was pressed went with its tab: the keyboard goes to what is there now (`had` was read before it was disabled).
    emuApplyData({ list: emuSide.running, avds: emuSide.avds.map(a => (a.name === name ? { ...a, failed: null } : a)), sdk: emuSide.sdk }, { had });
  });
}

async function emuReadList() {
  const gen = emuSide.gen;
  if (!emuSide.shown || emuSide.fetching === gen || document.hidden) return;
  emuSide.fetching = gen;
  // A change made after this was asked (or while it is) is not in its answer: the answer is not applied, and the list is read again.
  const asked = emuSide.mutations;
  let stale = false;
  try {
    const res = await fetch('/api/emulators', { headers: { 'X-Adjutant-Token': TOKEN } });
    if (!res.ok) throw new Error(String(res.status));
    const body = await res.json();
    // Anything but an overview is a failed read, not an empty list: the tabs and the screens stay as they are.
    const overview = emParseOverview(body);
    if (!overview) throw new Error('not an overview');
    if (asked !== emuSide.mutations) stale = true;
    else if (gen === emuSide.gen && emuSide.shown) emuApplyData(overview);
  } catch {
    // What was shown stays, and the panel says the list is not being kept up to date.
    if (gen === emuSide.gen && emuSide.shown) { emuSide.failed = true; emuStatus(EM_LIST_FAILED); }
  } finally {
    if (emuSide.fetching === gen) emuSide.fetching = -1;
  }
  if ((stale || emuSide.again) && gen === emuSide.gen && emuSide.shown) {
    emuSide.again = false;
    return emuReadList();
  }
}

/* ── what the strip tells it ── */

/* The icon's badge, from the work document (my-work.js calls this after each read of it): the number of emulators that run, also while the
   panel is hidden and right after the page loads, when nothing else has read the list. Only the document writes it; the panel's own listing
   does not, so the two cannot disagree for the length of a poll. A document that does not know the count leaves the badge as it was. */
function emuFollowWork(doc) {
  const n = emBadgeOf(doc);
  if (n !== null) emuStrip?.setBadge(n);
}

function emuMount(host) {
  emuSide.host = host;
  host.classList.add('emu-panel');
  host.innerHTML = '<header class="emu-head"><h2 class="emu-title">エミュレータ</h2><span class="emu-status" role="status"></span>'
    + '<button type="button" class="m3-icon-button emu-x" data-emu-close aria-label="隠す" title="隠す（右端の列に戻ります）"><span class="material-symbols-outlined" aria-hidden="true">remove</span></button></header>'
    + `<div class="emu-empty" role="status" hidden><p class="emu-empty-text">${esc(EM_EMPTY)}</p><p class="emu-empty-hint">${esc(EM_EMPTY_HINT)}</p></div>`
    + '<div class="emu-frame" hidden></div>';
  emuSide.frame = sideTabsCreate(host.querySelector('.emu-frame'), {
    prefix: 'emu', labelOf: id => emuSide.labels.get(id) || id, paneOf: id => emuSide.views.get(id)?.pane || null,
    splitBounds: emuReg.widths.split, tablistLabel: 'エミュレータ', onChange: emuOnChange,
    // ＋ at the end of the row: the AVDs that can be started. The menu of a tab has 「エミュレータを終了」 for an emulator that can be controlled.
    add: { label: EM_ADD_LABEL, items: () => emAddItems(emuSide.avds, emuSide.sdk), onPick: name => emuLaunch(name) },
    extras: id => emExtras(emuSide.views.get(id)?.entry), onExtra: (key, id) => { if (key === 'stop') emuStop(id); },
  });
  host.addEventListener('click', e => {
    const t = e.target;
    if (t.closest('[data-emu-close]')) return emuStrip?.close({ focus: true });
    const launch = t.closest('[data-emu-launch]');
    if (launch) return emuLaunch(launch.dataset.emuLaunch);
    const dismiss = t.closest('[data-emu-dismiss]');
    if (dismiss) return emuDismiss(dismiss.dataset.emuDismiss);
    const retry = t.closest('[data-emu-retry]');
    if (retry) { const v = emuSide.views.get(retry.closest('.emu-pane')?.dataset.emuId); if (v && v.state === 'closed') { v.state = 'idle'; emuSync(); } return; }
    const key = t.closest('[data-emu-key]');
    if (key) { const v = emuSide.views.get(key.closest('.emu-pane')?.dataset.emuId); if (v) emuSend(v, emKeyMsg(key.dataset.emuKey)); }
  });
  // Escape in the panel hides it back to the strip, as the first panel's does; an open tab menu takes its own first. An IME's is not ours.
  host.addEventListener('keydown', e => {
    if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    emuStrip?.close({ focus: true });
  });
}

/* `show`: the list is read at once and then every EM_POLL_MS, and the screens that are on screen open. */
function emuShow(_sel, { focus = false } = {}) {
  emuSide.shown = true;
  emuSide.gen++;
  emuSide.loaded = false;
  emuSide.wantFocus = focus;
  emuSide.focusWas = document.activeElement;
  emuStatus('読み込み中…');
  emuReadList().then(emuSchedule);
}

/* `hide`: every connection is closed (a finger that is down is cancelled first), the list is not read, and an answer that is still on its
   way is dropped. What is on the screen stays until it is shown again, which reads the list first. */
function emuHide() {
  emuSide.shown = false;
  emuSide.gen++;
  emuSide.fetching = -1;
  emuSide.wantFocus = false;
  clearTimeout(emuSide.timer);
  emuSide.frame?.closeMenu();
  for (const v of emuSide.views.values()) {
    emuDisconnect(v);
  }
}

/* `resize`: the room the split has is the work area's, so the frame is told that (it folds the split to tabs, or opens it again). */
function emuResize({ area }) {
  emuSide.frame?.setArea(area);
}

emuReg.mount = emuMount;
emuReg.show = emuShow;
emuReg.hide = emuHide;
emuReg.resize = emuResize;
emuReg.select = () => {};
emuStrip = sideToolsRegister(emuReg);

/* The browser tab goes to the background: the screens are closed (a finger that is down is cancelled first) so that it does not hold the
   server's few slots, and the visible ones open again, with the list read at once, when it is back. */
document.addEventListener('visibilitychange', () => {
  if (!emuSide.shown) return;
  emuSync();
  if (!document.hidden) emuReadList();
});
