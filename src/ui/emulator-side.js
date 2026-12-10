/* ── The Android emulators beside the middle terminal, in the second panel of the tool window strip: the pure half (emulator-side-view.js draws and wires it) ──
   「エミュレータ」 shows the screen of each emulator that runs on this machine and passes clicks and drags on it to the emulator as taps, with
   a bar of 戻る / ホーム / 最近のアプリ under it. The server does the talking to the emulator (`GET /api/emulators` lists them, and a
   WebSocket at `/api/emulators/screen` carries the screen as PNG pictures and takes touches and keys back); the page never sees a port or a
   token. These functions take what the page read and return markup, messages or numbers, touching neither the page, `state`, `nav` nor the
   network, so `src/ui/tests/emulator-side.test.js` runs them under `node --test`. Loaded after side-tools.js and util.js (`esc`); they are
   called, not read, when the page loads. Everything that comes from the list is escaped here. */

/* The one finger the server takes, and the keys it has (a fixed list: the server ignores any other word). */
const EM_KEYS = { back: '戻る', home: 'ホーム', recents: '最近のアプリ' };
const EM_KEY_ICONS = { back: 'arrow_back', home: 'circle', recents: 'crop_square' };

/* What the panel says where there is nothing to show. */
const EM_EMPTY = '動いているエミュレータがありません';
const EM_EMPTY_HINT = 'Android エミュレータを起動すると、ここに出ます。';
const EM_LIST_FAILED = 'エミュレータの一覧を読めませんでした';
const EM_DISPLAY_OFF = '画面が消えています';
const EM_NOT_CONTROLLABLE = 'このエミュレータは操作できません（gRPC のポートとトークンが見つかりません。新しいエミュレータは既定で gRPC を使います）';

/* How often the list is read while the panel is shown, in ms. */
const EM_POLL_MS = 5000;
/* How long a run of size changes waits for the last, in ms. */
const EM_SIZE_DEBOUNCE_MS = 200;

/* The size of the picture to ask the server for: the screen's box in device pixels (its size on the page times the pixel ratio), as whole
   numbers of at least one. A box that is not there yet (not laid out) is the size the server uses when it is not told. */
function emCanvasSize(boxW, boxH, dpr = 1) {
  const ratio = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
  const w = Math.round((Number(boxW) || 0) * ratio);
  const h = Math.round((Number(boxH) || 0) * ratio);
  return w >= 1 && h >= 1 ? { w, h } : null;
}

/* The listed emulators as the page keeps them: what is read from the list is trusted no further than its shape. */
function emCleanList(raw) {
  if (!Array.isArray(raw)) return [];
  const seen = new Set();
  const out = [];
  for (const e of raw) {
    if (!e || typeof e.id !== 'string' || !/^[A-Za-z0-9._-]{1,64}$/.test(e.id) || seen.has(e.id)) continue;
    seen.add(e.id);
    out.push({ id: e.id, name: typeof e.name === 'string' && e.name.trim() ? e.name : e.id, controllable: e.controllable === true });
  }
  return out;
}

const emIds = list => list.map(e => e.id);
/* Whether two lists are the same to the eye: the tabs, their names and which can be controlled. */
const emSameList = (a, b) => a.length === b.length && a.every((e, i) => e.id === b[i].id && e.name === b[i].name && e.controllable === b[i].controllable);

/* The tab's label: the emulator's name, with its id after it where another has the same name, so two of one AVD are told apart. */
function emLabels(list) {
  const count = new Map();
  for (const e of list) count.set(e.name, (count.get(e.name) || 0) + 1);
  return new Map(list.map(e => [e.id, count.get(e.name) > 1 ? `${e.name}（${e.id}）` : e.name]));
}

/* The box a picture of `imgW` by `imgH` is drawn in inside a canvas of `boxW` by `boxH`: as large as fits with its proportions kept, in the
   middle, so the rest of the canvas is the bars to its sides or over and under it. */
function emFitRect(boxW, boxH, imgW, imgH) {
  if (!(boxW > 0 && boxH > 0 && imgW > 0 && imgH > 0)) return { x: 0, y: 0, w: 0, h: 0 };
  const scale = Math.min(boxW / imgW, boxH / imgH);
  const w = imgW * scale;
  const h = imgH * scale;
  return { x: (boxW - w) / 2, y: (boxH - h) / 2, w, h };
}

/* Where a pointer at (`clientX`, `clientY`) is on the picture, as a fraction of its width and height, from the canvas's box on the page (`rect`,
   `getBoundingClientRect`'s) and the picture's size. Only inside the picture's box: the bars beside it are not the screen, and a press there is
   `null`. With `clamp` the nearest point of the picture is given instead, which is what a drag that has left it still means. */
function emPointToUnit(rect, imgW, imgH, clientX, clientY, { clamp = false } = {}) {
  const fit = emFitRect(rect.width, rect.height, imgW, imgH);
  if (!(fit.w > 0 && fit.h > 0) || !Number.isFinite(clientX) || !Number.isFinite(clientY)) return null;
  const x = (clientX - rect.left - fit.x) / fit.w;
  const y = (clientY - rect.top - fit.y) / fit.h;
  if (!clamp && (x < 0 || x > 1 || y < 0 || y > 1)) return null;
  return { x: Math.min(1, Math.max(0, x)), y: Math.min(1, Math.max(0, y)) };
}

/* ── what is sent ── */

const emSizeMsg = (w, h) => JSON.stringify({ type: 'size', w: Math.max(1, Math.round(w)), h: Math.max(1, Math.round(h)) });
const EM_PHASES = ['down', 'move', 'up', 'cancel'];
/* A touch, with the point a fraction (0 to 1) of the picture. A phase that is none of the four, or a point that is not a number, is nothing. */
function emTouchMsg(phase, x, y) {
  if (!EM_PHASES.includes(phase) || !Number.isFinite(x) || !Number.isFinite(y)) return null;
  const unit = v => Math.round(Math.min(1, Math.max(0, v)) * 1e5) / 1e5;
  return JSON.stringify({ type: 'touch', phase, x: unit(x), y: unit(y) });
}
const emKeyMsg = key => (Object.hasOwn(EM_KEYS, key) ? JSON.stringify({ type: 'key', key }) : null);

/* The address of the screen of emulator `id`: the same host the page came from, over `ws:` or `wss:` as it was. The token is the page's. */
function emStreamUrl({ protocol, host }, id, size, token) {
  const scheme = protocol === 'https:' ? 'wss:' : 'ws:';
  const sized = size ? `&w=${size.w}&h=${size.h}` : '';
  return `${scheme}//${host}/api/emulators/screen?id=${encodeURIComponent(id)}${sized}&token=${encodeURIComponent(token)}`;
}

/* ── what comes back ── */

/* A text message from the server, or null for anything else: `{ type: 'display', on }` says whether the emulator's screen is on, and
   `{ type: 'device', w, h, rotation }` how it is. */
function emParseNote(text) {
  let v;
  try { v = JSON.parse(text); } catch { return null; }
  if (!v || typeof v !== 'object') return null;
  if (v.type === 'display' && typeof v.on === 'boolean') return { type: 'display', on: v.on };
  if (v.type === 'device' && Number.isFinite(v.w) && Number.isFinite(v.h)) return { type: 'device', w: v.w, h: v.h, rotation: Number.isFinite(v.rotation) ? v.rotation : 0 };
  return null;
}

/* What the panel says when the connection ends with `code` (the server's, in the 4000 range, or a standard one) and `reason`. `opened` is whether
   the connection was ever open: a refusal before that (the emulator is not listed, or too many screens are open) is seen by a page as a plain
   failure with no code. */
function emCloseText(code, reason = '', opened = true) {
  if (!opened) return '接続できませんでした。エミュレータが終了したか、開いている画面が多すぎます。';
  if (code === 4404) return 'エミュレータが見つかりません。終了したか、一覧から消えました。';
  if (code === 4401) return 'エミュレータに認証を断られました。エミュレータを起動し直してください。';
  if (code === 4503) return 'エミュレータに接続できないか、操作を受け付けません。';
  if (code === 4410) return 'エミュレータが終了しました。';
  return reason ? `接続が切れました: ${reason}` : '接続が切れました。';
}
/* Whether the connection can be tried again: for every end but the one that says the emulator is not there. */
const emCanReconnect = code => code !== 4404;

/* ── markup ── */

const emKeyButtonsHtml = () => Object.entries(EM_KEYS).map(([key, label]) => `<button type="button" class="emu-key" data-emu-key="${key}" aria-label="${label}" title="${label}">`
  + `<span class="material-symbols-outlined" aria-hidden="true">${EM_KEY_ICONS[key]}</span></button>`).join('');

/* The inside of one emulator's pane. A controllable one has the canvas, the cover that says why there is no picture (and offers 「再接続」)
   and the bar of keys; one that cannot be controlled says why in place of them. */
function emPaneHtml(entry) {
  if (!entry.controllable) return `<p class="emu-note" role="status">${esc(EM_NOT_CONTROLLABLE)}</p>`;
  return `<div class="emu-screen"><canvas class="emu-canvas" aria-label="${esc(entry.name)}の画面"></canvas>`
    + '<div class="emu-cover" role="status" hidden><p class="emu-cover-text"></p><button type="button" class="emu-retry" data-emu-retry hidden>再接続</button></div></div>'
    + `<div class="emu-bar" role="toolbar" aria-label="${esc(entry.name)}の操作">${emKeyButtonsHtml()}</div>`;
}
