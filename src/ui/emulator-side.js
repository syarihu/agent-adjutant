/* ── The Android emulators beside the middle terminal, in the second panel of the tool window strip: the pure half (emulator-side-view.js draws and wires it) ──
   「エミュレータ」 shows the screen of each emulator that runs on this machine and passes clicks and drags on it to the emulator as taps, with
   a bar of 戻る / ホーム / 最近のアプリ under it. The server does the talking to the emulator (`GET /api/emulators` lists them, and a
   WebSocket at `/api/emulators/screen` carries the screen as PNG pictures and takes touches, keys, typed text and pastes back); the page never
   sees a port or a token. While the screen has focus, what is typed goes to the emulator: the keys of `EM_TYPED_KEYS` as keys, a character
   as a text, a paste as a paste, and a Japanese input as the text that was confirmed. These functions take what the page read and return markup, messages or numbers, touching neither the page, `state`, `nav` nor the
   network, so `src/ui/tests/emulator-side.test.js` runs them under `node --test`. Loaded after side-tools.js and util.js (`esc`); they are
   called, not read, when the page loads. Everything that comes from the list is escaped here. */

/* The one finger the server takes, and the keys it has (a fixed list: the server ignores any other word). */
const EM_KEYS = { back: '戻る', home: 'ホーム', recents: '最近のアプリ' };
/* The keys that are typed at the screen while it has focus: KeyboardEvent.key to the word the server takes. */
const EM_TYPED_KEYS = {
  Enter: 'enter', Backspace: 'backspace', Delete: 'delete', Tab: 'tab',
  ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down',
};
/* The longest a text and a paste may be, in UTF-8 bytes: the server's own numbers, which it ignores a longer message by. */
const EM_TEXT_MAX_BYTES = 1024;
const EM_PASTE_MAX_BYTES = 64 * 1024;
const EM_PASTE_TOO_LONG = '貼り付ける文字が長すぎます（64 KiB まで）';
const EM_KEY_HINT = 'キー入力はエミュレータに送られます。Shift+Tab で抜ける・Escape でパネルを隠す';
const EM_KEY_HINT_OFFLINE = '接続していないので送られません';
const EM_KEY_ICONS = { back: 'arrow_back', home: 'circle', recents: 'crop_square' };

/* What the panel says where there is nothing to show. */
const EM_EMPTY = '動いているエミュレータがありません';
const EM_EMPTY_HINT = 'Android エミュレータを起動すると、ここに出ます。';
const EM_LIST_FAILED = 'エミュレータの一覧を読めませんでした';
const EM_DISPLAY_OFF = '画面が消えています';
const EM_NOT_CONTROLLABLE = 'このエミュレータは操作できません（gRPC のポートとトークンが見つかりません。新しいエミュレータは既定で gRPC を使います）';

const EM_NO_SDK = 'Android SDK のエミュレータが見つかりません。ANDROID_HOME を設定するか、SDK を既定の場所に入れてください。';
const EM_NO_AVD = '起動できる AVD がありません。Android Studio の Device Manager などで作ってください。';
const EM_ADD_LABEL = 'エミュレータを起動';

/* How often the list is read while the panel is shown, in ms, and while something is starting or ending. */
const EM_POLL_MS = 5000;
const EM_FAST_POLL_MS = 1500;
/* How long after ending an emulator the list is read often, in ms. */
const EM_FAST_AFTER_STOP_MS = 20000;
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

/* The count the work document (`GET /api/work`) gives for the icon's badge, whole, or null for "leave the badge as it is": the server sends
   null when it could not read the directory the emulators announce themselves in, and a document without the field is one from a server
   that does not count. Anything that is not a non-negative whole number is read as not knowing, never as none. */
const emBadgeOf = doc => {
  const n = doc?.runningEmulators;
  return Number.isInteger(n) && n >= 0 ? n : null;
};

/* The listed emulators as the page keeps them: what is read from the list is trusted no further than its shape. */
const emValidName = n => typeof n === 'string' && /^[A-Za-z0-9._-]{1,64}$/.test(n);
function emCleanList(raw) {
  if (!Array.isArray(raw)) return [];
  const seen = new Set();
  const out = [];
  for (const e of raw) {
    if (!e || !emValidName(e.id) || seen.has(e.id)) continue;
    seen.add(e.id);
    out.push({
      id: e.id, name: typeof e.name === 'string' && e.name.trim() ? e.name : e.id, controllable: e.controllable === true,
      avd: emValidName(e.avd) ? e.avd : null, kind: 'emulator', reason: '',
    });
  }
  return out;
}

/* The AVDs as the server lists them: a name, whether it runs, is being started, and why its start failed. */
function emCleanAvds(raw) {
  if (!Array.isArray(raw)) return [];
  const seen = new Set();
  const out = [];
  for (const a of raw) {
    if (!a || !emValidName(a.name) || seen.has(a.name)) continue;
    seen.add(a.name);
    out.push({ name: a.name, running: a.running === true, launching: a.launching === true, busy: a.busy === true || a.launching === true, failed: typeof a.failed === 'string' && a.failed ? a.failed : null });
  }
  return out;
}

/* What `GET /api/emulators` answers: the emulators that run, the AVDs there are and whether an SDK was found. Anything else is not an answer (null),
   which is a failed read and not an empty list. */
function emParseOverview(body) {
  if (!body || typeof body !== 'object' || !Array.isArray(body.emulators)) return null;
  return { list: emCleanList(body.emulators), avds: emCleanAvds(body.avds), sdk: body.sdk !== false };
}

/* The tab of an emulator that is starting, until it shows up: it has an id of its own, and is told apart from an emulator by `kind`. */
const emPlaceholderId = name => `launch-${name}`;

/* The tabs: the emulators that run, then a placeholder for each AVD that is being started or whose start failed and that has no emulator in the
   list yet (one that runs is its emulator's tab). */
function emTabs(list, avds) {
  const tabs = [...list];
  for (const a of avds) {
    if (a.running || list.some(e => e.avd === a.name) || !(a.launching || a.failed)) continue;
    tabs.push({
      id: emPlaceholderId(a.name), name: a.failed ? `${a.name}（起動に失敗）` : `${a.name} 起動中…`, controllable: false, avd: a.name,
      kind: a.failed ? 'failed' : 'launching', reason: a.failed || '',
    });
  }
  return tabs;
}

/* The placeholders among `viewIds` whose emulator is in `tabs` now, as [placeholder id, emulator id]: the tab changes its id and keeps its place. */
function emRenames(viewIds, tabs) {
  const out = [];
  for (const id of viewIds) {
    if (!id.startsWith('launch-')) continue;
    const avd = id.slice('launch-'.length);
    const real = tabs.find(e => e.kind === 'emulator' && e.avd === avd);
    if (real && !viewIds.includes(real.id)) out.push([id, real.id]);
  }
  return out;
}

/* The items of the add button's menu: the AVDs that are not running or being started (one whose start failed can be tried again). */
function emAddItems(avds, sdk) {
  if (!sdk) return [{ key: '', label: EM_NO_SDK, disabled: true }];
  // An AVD whose start holds its place is not offered again even where it is shown as failed for taking long: asking would only be refused.
  const items = avds.filter(a => !a.running && !a.busy).map(a => ({ key: a.name, label: a.name, disabled: false }));
  return items.length ? items : [{ key: '', label: EM_NO_AVD, disabled: true }];
}

/* What the tab's menu adds: ending an emulator that can be controlled (the others are not ours to end). */
const emExtras = entry => (entry && entry.kind === 'emulator' && entry.controllable ? [{ key: 'stop', label: 'エミュレータを終了' }] : []);
const emStopConfirm = name => `「${name}」を終了します。保存していない内容は失われます。よろしいですか？`;

/* What a refused start says. */
function emLaunchError(status, body) {
  if (status === 404) return 'その AVD は見つかりません。';
  if (status === 409) return 'その AVD はすでに動いているか、起動中です。';
  if (status === 503) return body && body.why === 'no-sdk' ? EM_NO_SDK : '一度に起動できる数の上限です。しばらくしてからもう一度お試しください。';
  return '起動できませんでした。';
}

/* The empty state: nothing runs. With AVDs it lists them with a button each to start it. */
function emEmptyHtml(avds, sdk) {
  const head = `<p class="emu-empty-text">${esc(EM_EMPTY)}</p>`;
  if (!sdk) return `${head}<p class="emu-empty-hint">${esc(EM_NO_SDK)}</p>`;
  const rows = avds.map(a => `<li class="emu-avd"><span class="emu-avd-name">${esc(a.name)}</span>`
    + (a.busy ? '<span class="emu-avd-note">起動中…</span>'
      : `<button type="button" class="emu-launch" data-emu-launch="${esc(a.name)}" aria-label="${esc(a.name)}を起動">起動</button>`) + '</li>').join('');
  return rows
    ? `${head}<p class="emu-empty-hint">AVD を選んで起動できます。</p><ul class="emu-avds">${rows}</ul>`
    : `${head}<p class="emu-empty-hint">${esc(EM_NO_AVD)}</p>`;
}

const emIds = list => list.map(e => e.id);
/* Whether two lists are the same to the eye: the tabs, their names and which can be controlled. */
const emSameList = (a, b) => a.length === b.length && a.every((e, i) => e.id === b[i].id && e.name === b[i].name && e.controllable === b[i].controllable
  && e.kind === b[i].kind && e.reason === b[i].reason && e.avd === b[i].avd);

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
const emKeyMsg = key => (Object.hasOwn(EM_KEYS, key) || Object.values(EM_TYPED_KEYS).includes(key) ? JSON.stringify({ type: 'key', key }) : null);

/* The word for a keydown on the screen, or null when the page is to keep it: one that is part of an input method's composition, one with ctrl, meta
   or alt (the page's own and the browser's shortcuts), and one with shift (Shift+Tab is the way out of the screen, and Shift with an arrow or Enter
   has no meaning to send). */
function emKeyWordOf(e) {
  if (!e || e.isComposing || e.keyCode === 229 || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return null;
  return Object.hasOwn(EM_TYPED_KEYS, e.key) ? EM_TYPED_KEYS[e.key] : null;
}

const emByteLength = text => new TextEncoder().encode(text).length;
/* A text or a paste as a message, or null when it is not a string, is empty, or is over the cap in UTF-8 bytes (the server counts bytes). */
function emTextOrPasteMsg(type, text, max) {
  if (typeof text !== 'string' || text === '' || emByteLength(text) > max) return null;
  return JSON.stringify({ type, text });
}
const emTextMsg = text => emTextOrPasteMsg('text', text, EM_TEXT_MAX_BYTES);
const emPasteMsg = text => emTextOrPasteMsg('paste', text, EM_PASTE_MAX_BYTES);
/* What to send for a text typed: a text, or a paste where it is over the text cap (a text that is long but within the paste cap still goes). */
const emTypedMsg = text => emTextMsg(text) || emPasteMsg(text);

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
  if (entry.kind === 'launching') return '<p class="emu-note" role="status">エミュレータを起動しています。画面が出るまで少しかかります。</p>';
  if (entry.kind === 'failed') {
    return '<div class="emu-note" role="alert"><p>エミュレータを起動できませんでした。</p>'
      + (entry.reason ? `<pre class="emu-reason">${esc(entry.reason)}</pre>` : '')
      + `<button type="button" class="emu-dismiss" data-emu-dismiss="${esc(entry.avd)}">閉じる</button></div>`;
  }
  if (!entry.controllable) return `<p class="emu-note" role="status">${esc(EM_NOT_CONTROLLABLE)}</p>`;
  return `<div class="emu-screen"><canvas class="emu-canvas" aria-label="${esc(entry.name)}の画面"></canvas>`
    + `<textarea class="emu-input" rows="1" aria-label="${esc(entry.name)}へのキーボード入力" autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck="false"></textarea>`
    + `<p class="emu-key-hint" aria-live="polite" data-emu-hint="${esc(EM_KEY_HINT)}">${esc(EM_KEY_HINT)}</p>`
    + '<div class="emu-cover" role="status" hidden><p class="emu-cover-text"></p><button type="button" class="emu-retry" data-emu-retry hidden>再接続</button></div></div>'
    + `<div class="emu-bar" role="toolbar" aria-label="${esc(entry.name)}の操作">${emKeyButtonsHtml()}</div>`;
}
