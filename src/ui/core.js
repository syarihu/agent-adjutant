/* The token arrives in the URL fragment (`#token=`, or `?token=` for compatibility with older
   links) on first open, is kept in localStorage (scoped per origin and port), and is stripped from
   the address bar right away. Every API call sends it back in the `X-Adjutant-Token` header. */
const TOKEN_STORAGE_KEY = 'adj.token';

function readStoredToken() {
  try { return localStorage.getItem(TOKEN_STORAGE_KEY) || ''; } catch { return ''; }
}

function writeStoredToken(tok) {
  try {
    if (tok) localStorage.setItem(TOKEN_STORAGE_KEY, tok);
    else localStorage.removeItem(TOKEN_STORAGE_KEY);
    return true;
  } catch {
    return false;
  }
}

function extractUrlToken(loc = location) {
  const hash = loc.hash || '';
  const search = loc.search || '';
  let cleanSearch = search;
  let queryToken = '';
  let hasQueryToken = false;
  if (search) {
    const sp = new URLSearchParams(search);
    if (sp.has('token')) {
      hasQueryToken = true;
      queryToken = sp.get('token') || '';
      sp.delete('token');
      const rest = sp.toString();
      cleanSearch = rest ? `?${rest}` : '';
    }
  }
  if (hash.startsWith('#') && /(^#|[&#])token=/.test(hash)) {
    const hp = new URLSearchParams(hash.slice(1));
    const tok = hp.get('token') || '';
    hp.delete('token');
    const rest = hp.toString();
    return { token: tok, source: 'hash', remainingHash: rest ? `#${rest}` : '', cleanSearch };
  }
  if (hasQueryToken) {
    return { token: queryToken, source: 'query', remainingHash: hash, cleanSearch };
  }
  return { token: '', source: '', remainingHash: hash, cleanSearch: search };
}

const MAX_APP_NAME_CHARS = 64;
const cleanAppName = v => {
  if (typeof v !== 'string') return undefined;
  const cleaned = [...v.replace(/[\u0000-\u001f\u007f-\u009f]/g, '').trim()].slice(0, MAX_APP_NAME_CHARS).join('').trim();
  return cleaned || undefined;
};

function extractUrlAppName(loc = location) {
  const hash = loc.hash || '';
  const search = loc.search || '';
  let cleanSearch = search;
  let queryName = '';
  let hasQueryName = false;
  if (search) {
    const sp = new URLSearchParams(search);
    if (sp.has('name')) {
      hasQueryName = true;
      queryName = sp.get('name') || '';
      sp.delete('name');
      const rest = sp.toString();
      cleanSearch = rest ? `?${rest}` : '';
    }
  }
  if (hash.startsWith('#') && /(^#|[&#])name=/.test(hash)) {
    const hp = new URLSearchParams(hash.slice(1));
    const raw = hp.get('name') || '';
    hp.delete('name');
    const rest = hp.toString();
    return { name: cleanAppName(raw) || '', source: 'hash', remainingHash: rest ? `#${rest}` : '', cleanSearch };
  }
  if (hasQueryName) {
    return { name: cleanAppName(queryName) || '', source: 'query', remainingHash: hash, cleanSearch };
  }
  return { name: '', source: '', remainingHash: hash, cleanSearch: search };
}

const initialUrlAuth = extractUrlToken(location);
const initialUrlAppName = extractUrlAppName({
  search: initialUrlAuth.cleanSearch,
  hash: initialUrlAuth.remainingHash,
});
if (initialUrlAuth.source || initialUrlAppName.source) {
  try {
    history.replaceState(null, '', location.pathname + initialUrlAppName.cleanSearch + initialUrlAppName.remainingHash);
  } catch {}
}
const URL_TOKEN = initialUrlAuth.token;
const URL_APP_NAME = initialUrlAppName.name;
let TOKEN = URL_TOKEN || readStoredToken() || '';
let authBlocked = false;

function showAuthGate(reason = 'missing') {
  authBlocked = true;
  document.body.classList.add('auth-locked');
  const gate = document.getElementById('auth-gate');
  if (!gate) return;
  const title = document.getElementById('auth-gate-title');
  const desc = document.getElementById('auth-gate-desc');
  if (reason === 'invalid') {
    if (title) title.textContent = 'トークンを確認できませんでした';
    if (desc) desc.textContent = 'リンクまたはブラウザに保存されているトークンが無効です。サーバーから最新の URL を取得して開き直してください。';
  } else {
    if (title) title.textContent = 'ボードを開くにはトークンが必要です';
    if (desc) desc.textContent = 'このブラウザにはまだこのポート用のトークンが保存されていません。次のコマンドで出力される URL（#token=... 付き）から開いてください。';
  }
  gate.hidden = false;
}

/* Where the selected board lives: the root for a board served on its own, and `/b/<slug>` when
   the resident server serves it. Every call the page makes is relative to it, so it follows the
   selected board: `go()` reassigns it on a board switch, and nothing may keep a copy of it. */
let BASE = (m => m ? `/b/${m[1]}` : '')(/^\/b\/([^/]+)/.exec(location.pathname));

const emptyState = () => ({ tasks: [], workers: [], pending: [], gates: [] });
let state = emptyState();
let view = 'board';
let selectedTaskId = null;   // what the panel is open on: a task id, a hub as HUB_REF + its id, or a session with no task as SESS_REF + its id
// The panel's terminal, kept while its task (or hub) is open: moving the panel or switching to 詳細 must
// not take the socket down. `reconnect` asks the next draw to mount a fresh one (after 再開).
const panelTerm = { host: () => document.getElementById('tp-term-host'), redraw: () => renderTaskPanel(), base: () => BASE,
  taskId: null, sessionId: null, term: null, ended: null, reconnect: false };

/* A hub opens in the task panel as `hub:<id>`, where a task opens as its id: in `selectedTaskId`
   and in the address's `task=`. A session with no task opens the same way, as `session:<id>`, until
   it is linked to one: then the panel shows the task. */
const HUB_REF = 'hub:';
const isHubRef = id => typeof id === 'string' && id.startsWith(HUB_REF);
const hubIdOfRef = id => id.slice(HUB_REF.length);
const hubOfRef = (id, data = stateNow()) => isHubRef(id) ? (data.hubs || []).find(h => h.id === hubIdOfRef(id)) || null : null;
/* The hub's own session; a hub with none is only as alive as its record says. */
const hubSessionOf = h => (state.sessions || []).find(s => s.kind === 'hub' && s.id === h.id)
  || { kind: 'hub', id: h.id, present: !!h.state?.present };
const SESS_REF = 'session:';
const isSessRef = id => typeof id === 'string' && id.startsWith(SESS_REF);
const sessIdOfRef = id => id.slice(SESS_REF.length);
const sessOfRef = (id, data = stateNow()) => isSessRef(id) ? (data.sessions || []).find(s => s.id === sessIdOfRef(id)) || null : null;
/* A parent issue opens in the work view as `parent:<key>`: the terminal of the hub that runs it in the
   middle, and its overview in a dialog opened from the heading over it (「親タスクの詳細」). The key is the one `parents[].key` carries. */
const PARENT_REF = 'parent:';
const isParentRef = id => typeof id === 'string' && id.startsWith(PARENT_REF);
const parentKeyOfRef = id => id.slice(PARENT_REF.length);
const parentOfRef = id => isParentRef(id) ? workParentOf(parentKeyOfRef(id)) : null;
/* A PR waiting on your review opens in the work view as `pr:<owner/repo#N>` (its record's id), on board `all`: it belongs to
   no board. The middle is its read-through in one view (`detail`: the groups and the annotated diff, with the person's comments on the lines),
   and the panel is its reader's (pr-panel.js). Any other `pane=` of an older address (`diff`, `drafts`) lands on it. */
const PR_REF = 'pr:';
const isPrRef = id => typeof id === 'string' && id.startsWith(PR_REF);
const prIdOfRef = id => id.slice(PR_REF.length);
const PR_PANES = ['detail'];
/* The ref of a task: its id, which carries none of the prefixes of the other things the work view opens. */
const isTaskRef = id => typeof id === 'string' && id !== '' && ![PR_REF, HUB_REF, SESS_REF, PARENT_REF, WORK_GATE_REF].some(prefix => id.startsWith(prefix));

const PREF_KEY = 'adj-board-split';
// boardsFolded holds the repositories (owner/name) whose hubs are folded away in the sidebar;
// panelDock is the side the task panel sits on (left or right), panelDialog is whether panels open as a
// dialog instead, and panelWidth is how wide the docked panel is; all three are remembered per browser;
// reviewNext is whether answering a gate in 「いまの仕事」 opens the next new row;
// listWidths is how wide the list column is, kept per view (work, todo, board); railHidden is whether it is hidden in 「いまの仕事」 (the toggle at the head of the middle);
// boardSideWidth is how wide the terminal beside the board is; sidePanel is the panel of the tool window strip that was open in 「いまの仕事」 ('' for none; side-tools-view.js checks it against the panels) and sidePanelWidths how wide each panel was made, by id (a panel with two layouts keeps one per layout); questionWide is whether the question dialog is widened to the window;
// boardView is 'list' or 'cols' and boardGroup whether the list groups セルフレビュー by parent Issue; boardColWidth is the least width of a column in the columns view, boardListCols the widths (px, by id) of the list's columns that were set.
const prefs = Object.assign({ boardsFolded:[], panelDock:'right', panelDialog:false, panelWidth:520, reviewNext:true,
  workFolded:[], othersRepo:'', railHidden:false, questionWide:false },
  (() => { try { return JSON.parse(localStorage.getItem(PREF_KEY)) || {}; } catch { return {}; } })());
// The old side key is not carried over: savePrefs() writes the whole object, so anyone who ever changed
// a pref has 'left' saved there whether they chose it or not. A new key lets everyone get the right default once.
delete prefs.panelSide;
// The セッション tab, whose folded groups this was, is gone.
delete prefs.sessionsFolded;
// The board's tabs, its layout switches and the human board they chose between are gone.
delete prefs.layout;
delete prefs.arrange;
delete prefs.tab;
if (prefs.panelDock !== 'left') prefs.panelDock = 'right';
prefs.panelDialog = prefs.panelDialog === true;
prefs.railHidden = prefs.railHidden === true;
prefs.questionWide = prefs.questionWide === true;
prefs.useReviews = prefs.useReviews !== false;
// The organisations turned off while `useReviews` is on: lower-case logins.
const cleanReviewsOff = v => Array.isArray(v) ? [...new Set(v.filter(x => typeof x === 'string' && x).map(x => x.toLowerCase()))] : [];
prefs.reviewsOff = cleanReviewsOff(prefs.reviewsOff);
// The chat in place of the terminal, and what a session opens in while it is on. Off was the default under the old key, and savePrefs()
// writes the whole object, so an old `false` says nothing of a choice: it is not read, and a new key gives everyone the default once.
delete prefs.personaChat;
prefs.sessionChat = prefs.sessionChat !== false;
prefs.sessionOpensIn = prefs.sessionOpensIn === 'term' ? 'term' : 'chat';
prefs.personaChatGithub = prefs.personaChatGithub !== false;
// Not shrunk to the window here: that would be saved back. The panel's max-width bounds it.
if (!(prefs.panelWidth >= 320)) prefs.panelWidth = 520;
// What is in the browser's storage is not trusted: a width outside its range is the default, a fold
// list is a list of strings.
// The list column's width, kept per view so that widening it in one place does not widen the others.
// Before this there was one `listWidth` (and before that the sidebar's `railWidth`, 300 by default): it is carried over only
// when it was set on purpose, and it seeds every view once. A width is clamped, not reset, when the range moved.
const LIST_W = { min: 240, max: 560, def: 330 };
const clampListWidth = v => Math.min(LIST_W.max, Math.max(LIST_W.min, Math.round(Number(v)) || LIST_W.def));
// 「いまの仕事」 and 「レビュー」 are both the 'work' view and share one width; anything but work and todo is the board's.
const listWidthKey = v => (v === 'work' || v === 'todo' || v === 'watch') ? v : 'board';
/* The view whose list width is shown: 「見張り」 is the board view with a list of its own. */
const listWidthView = () => (view === 'board' && nav.view === 'watch') ? 'watch' : view;
function cleanListWidths(raw, legacy) {
  const saved = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  const width = key => Number.isFinite(saved[key]) ? clampListWidth(saved[key]) : clampListWidth(legacy);
  return { work: width('work'), todo: width('todo'), board: width('board'), watch: width('watch') };
}
if (prefs.listWidth === undefined && Number(prefs.railWidth) !== 300) prefs.listWidth = prefs.railWidth;
prefs.listWidths = cleanListWidths(prefs.listWidths, prefs.listWidth);
delete prefs.listWidth;
delete prefs.railWidth;
// The terminal beside the board: its width is clamped when read, and to the window when it is applied (applyLayout).
prefs.boardSideWidth = Math.min(1400, Math.max(360, Number(prefs.boardSideWidth) || 640));
// The panels of the tool window strip in 「いまの仕事」 (side-tools-view.js). This file is read before the panels are known, so it keeps the
// shape only: which panel is open is a string, and a width is a number (or, for a panel with two layouts, numbers by layout). The strip
// checks the id against its panels when it starts and clamps each width to its panel's range when the panel registers.
prefs.sidePanel = typeof prefs.sidePanel === 'string' ? prefs.sidePanel.trim() : '';
function cleanSidePanelWidths(raw) {
  const saved = raw && typeof raw === 'object' && !Array.isArray(raw) ? raw : {};
  const out = {};
  for (const [id, w] of Object.entries(saved)) {
    if (id === '__proto__') continue;
    if (typeof w === 'number' && Number.isFinite(w)) out[id] = w;
    else if (w && typeof w === 'object' && !Array.isArray(w)) {
      // Only the two layouts a panel may have (side-tools.js `SIDE_LAYOUTS`), and only numbers in them.
      const layouts = Object.fromEntries(['tabs', 'split'].filter(l => typeof w[l] === 'number' && Number.isFinite(w[l])).map(l => [l, w[l]]));
      if (Object.keys(layouts).length) out[id] = layouts;
    }
  }
  return out;
}
prefs.sidePanelWidths = cleanSidePanelWidths(prefs.sidePanelWidths);
// The answered-questions panel's width was kept on its own (`qaSideWidth`) before the strip: it is the panel's width now, once.
if (typeof prefs.sidePanelWidths.qa !== 'number' && typeof prefs.qaSideWidth === 'number' && Number.isFinite(prefs.qaSideWidth) && prefs.qaSideWidth > 0) prefs.sidePanelWidths.qa = prefs.qaSideWidth;
delete prefs.qaSideWidth;
delete prefs.workListWidth;
delete prefs.workGroup;
// The repository the 「レビュー」 list is narrowed to (lower case; '' is すべて).
// The list the work view shows is `nav.list`, from the address: it is not a pref (an older one is dropped).
delete prefs.workTab;
prefs.othersRepo = typeof prefs.othersRepo === 'string' ? prefs.othersRepo.toLowerCase() : '';
prefs.workFolded = Array.isArray(prefs.workFolded) ? prefs.workFolded.filter(k => typeof k === 'string') : [];
// Which of the page's desktop notifications ring (my-work-notify.js). With 確認待ち on and the browser's permission the page
// rings waits and gates itself and the server's `notification` stays silent for them; see pageRings. A browser page rings no wait, gate or end
// while the desktop app is open (appHolds); review requests are not held back, since only the page that synced learns of them.
prefs.notify = notifyPrefs(prefs.notify);
// The board's view: the list (the default) or the columns, and whether the list groups 「セルフレビュー」 by parent Issue.
prefs.boardView = prefs.boardView === 'cols' ? 'cols' : 'list';
prefs.boardGroup = prefs.boardGroup === true;
// How wide each column of the columns view is at least (one value for all the columns), within its range; a value that is not a number is the default.
const BOARD_COL_W = { min: 200, max: 520, def: 280 };
const clampBoardColWidth = v => Math.min(BOARD_COL_W.max, Math.max(BOARD_COL_W.min, Math.round(Number(v)) || BOARD_COL_W.def));
prefs.boardColWidth = clampBoardColWidth(prefs.boardColWidth);
// The columns of the list, in order, and how wide each may be made (px). A column never touched has no width and sizes to its content.
const LIST_COLS = [
  { id:'wait',   label:'待ち時間',       min:48,  max:800 },
  { id:'stack',  label:'スタック',       min:48,  max:800 },
  { id:'key',    label:'キー',           min:48,  max:800 },
  { id:'title',  label:'タイトル',       min:120, max:800 },
  { id:'parent', label:'親',             min:48,  max:800 },
  { id:'for',    label:'待っているもの', min:48,  max:800 },
  { id:'state',  label:'PR・状態',       min:48,  max:800 },
];
/* What is kept in the browser is not trusted: only the list's columns, each a number within its range; anything else is left out
   (the column sizes to its content). */
function cleanListCols(v) {
  const out = {};
  if (!v || typeof v !== 'object' || Array.isArray(v)) return out;
  for (const c of LIST_COLS) {
    if (typeof v[c.id] === 'number' && Number.isFinite(v[c.id])) out[c.id] = Math.min(c.max, Math.max(c.min, Math.round(v[c.id])));
  }
  return out;
}
/* The custom properties that give the list's grid its widths: one per column that has one (`--lc-<id>`; the stylesheet has the
   content-sized default for the rest, and 0 for 親 and 待っているもの when the window is narrow). */
const listColVars = widths => Object.fromEntries(LIST_COLS.filter(c => widths[c.id] != null).map(c => [`--lc-${c.id}`, `${widths[c.id]}px`]));
prefs.boardListCols = cleanListCols(prefs.boardListCols);
// The theme chosen in the settings: 'light' or 'dark', or no key at all to follow the system. page-head.html applies it before the first
// paint from the same storage key.
const cleanTheme = v => v === 'light' || v === 'dark' ? v : undefined;
if (cleanTheme(prefs.theme) === undefined) delete prefs.theme;
const colorSchemeMedia = typeof matchMedia === 'function' ? matchMedia('(prefers-color-scheme: dark)') : null;
const isEffectiveDarkTheme = () => prefs.theme === 'dark' || (prefs.theme !== 'light' && !!colorSchemeMedia?.matches);
function applyTheme() {
  const root = document.documentElement;
  if (prefs.theme) root.dataset.theme = prefs.theme; else delete root.dataset.theme;
  applyAppName();
}
if (colorSchemeMedia?.addEventListener) colorSchemeMedia.addEventListener('change', () => {
  if (!prefs.theme) applyAppName();
});
const cleanAppNameSource = v => v === 'url' ? 'url' : undefined;
if (cleanAppName(prefs.appName) === undefined) {
  delete prefs.appName;
  delete prefs.appNameSource;
} else {
  prefs.appName = cleanAppName(prefs.appName);
  if (cleanAppNameSource(prefs.appNameSource) === undefined) delete prefs.appNameSource;
}
function applyAppName() {
  const manifest = document.getElementById('app-manifest');
  if (!manifest) return;
  const name = cleanAppName(prefs.appName);
  const params = [];
  if (name && name !== 'adj') params.push(`name=${encodeURIComponent(name)}`);
  if (isEffectiveDarkTheme()) params.push('theme=dark');
  manifest.setAttribute('href', params.length ? `/manifest.webmanifest?${params.join('&')}` : '/manifest.webmanifest');
}
function adoptUrlAppName(name) {
  const cleaned = cleanAppName(name);
  if (!cleaned) return false;
  const current = cleanAppName(prefs.appName);
  if (current && prefs.appNameSource !== 'url') return false;
  if (current === cleaned && prefs.appNameSource === 'url') return false;
  prefs.appName = cleaned;
  prefs.appNameSource = 'url';
  savePrefs();
  applyAppName();
  const appNameInput = document.getElementById('settings-app-name');
  if (appNameInput && document.activeElement !== appNameInput) appNameInput.value = cleaned;
  return true;
}
const savePrefs = () => { try { localStorage.setItem(PREF_KEY, JSON.stringify(prefs)); } catch {} };

/* The list column's toggle: its icon, and its name, which carries the 新着 count its badge shows while the column is hidden (the label
   replaces the button's content for a screen reader). Called when the pref changes and when the count does. */
function renderRailToggle() {
  const rt = document.getElementById('rail-toggle');
  if (!rt) return;
  const n = Number(document.getElementById('rail-toggle-count')?.textContent) || 0;
  const label = !prefs.railHidden ? '一覧を隠す' : n ? `一覧を表示（新着 ${n} 件）` : '一覧を表示';
  rt.setAttribute('aria-expanded', String(!prefs.railHidden));
  rt.setAttribute('aria-label', label);
  rt.title = label;
  rt.querySelector('.material-symbols-outlined').textContent = prefs.railHidden ? 'left_panel_open' : 'left_panel_close';
}

/* The rail's entry for the place on screen is the one `aria-current="page"`: the work view's two lists are 「いまの仕事」 and
   「レビュー」, the TODO is its own, and every board is under 「工程」 and 「見張り」 is the board view with the watch's own. */
function markRail() {
  const on = view === 'work' ? (nav.list === 'review' ? 'nav-review' : 'nav-work') : view === 'todo' ? 'nav-todo' : nav.view === 'watch' ? 'nav-watch' : 'nav-boards';
  for (const id of ['nav-work', 'nav-review', 'nav-todo', 'nav-boards', 'nav-watch']) {
    const b = document.getElementById(id);
    if (!b) continue;
    if (id === on) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  }
  // 「依頼する」 tops the list column of every place but 「レビュー」, whose list is of other people's work.
  // (On a phone-width window 「いまの仕事」 and the TODO have it at the list's lower right instead: my-work.css.)
  const ask = document.getElementById('list-ask');
  if (ask) ask.hidden = on === 'nav-review';
  if (typeof syncRailMore === 'function') syncRailMore();
}

/* Whether the window is phone-width (≤ 720px), where work and TODO show one pane at a time and the rail sits at the bottom. */
const narrowMedia = typeof matchMedia === 'function' ? matchMedia('(max-width: 720px)') : null;
const isNarrowViewport = () => !!narrowMedia?.matches;
function syncNarrowPane() {
  const inTodo = view === 'todo';
  const inWork = view === 'work';
  const detail = inWork ? !!nav.task : inTodo ? (typeof todo !== 'undefined' && !!todo.narrowOpen && !!todo.sel) : false;
  const emptyGuide = document.body.classList.contains('empty-guide-on');
  const singleBoard = document.body.classList.contains('single-board');
  const key = (inWork || inTodo) && !emptyGuide && !singleBoard ? `${view}:${inWork ? nav.list : ''}` : null;
  if (typeof narrowSlideSync === 'function') {
    narrowSlideSync(key, detail, { narrow: isNarrowViewport() });
  } else {
    document.body.classList.toggle('narrow-detail', isNarrowViewport() && detail);
  }
}
if (typeof window !== 'undefined' && window.addEventListener) window.addEventListener('resize', () => {
  if (isNarrowViewport() && !document.body.classList.contains('narrow-detail') && typeof narrowSlideMarkResize === 'function') {
    narrowSlideMarkResize();
  }
});
if (narrowMedia?.addEventListener) narrowMedia.addEventListener('change', () => {
  syncNarrowPane();
  if (!isNarrowViewport() && typeof closeRailMore === 'function') {
    const menu = document.getElementById('nav-more-menu');
    const focused = menu?.contains(document.activeElement) ? document.activeElement.dataset?.moreFor : null;
    closeRailMore({ refocus: false, pop: true, immediate: true });
    if (focused) {
      const target = document.getElementById(focused) || document.querySelector('#nav-rail > .rail-btn[aria-current="page"]');
      target?.focus?.();
    }
  }
});

function applyLayout() {
  const boards = document.getElementById('boards');
  if (!boards) return;
  // The width of the list column of the view shown; the panel's own is set by renderTaskPanel.
  const listW = prefs.listWidths[listWidthKey(listWidthView())];
  document.body.style.setProperty('--list-w-set', `${listW}px`);
  // The handle is shared by the views, so it says the width of the one shown, not the last one dragged.
  document.getElementById('list-resize')?.setAttribute('aria-valuenow', String(listW));
  // The class only takes effect in 「いまの仕事」, whose middle has the toggle (my-work.css).
  document.body.classList.toggle('rail-hidden', prefs.railHidden);
  syncNarrowPane();
  renderRailToggle();
  document.body.style.setProperty('--board-side-w', `${prefs.boardSideWidth}px`);
  document.body.style.setProperty('--board-col-w', `${prefs.boardColWidth}px`);
  savePrefs();
}
/* Brings the card `id` of the board into view, on the board view. */
function jump(id) {
  if (view !== 'board' || nav.view !== 'agent') go({ view: 'agent' });
  const el = document.getElementById(`agent-${id}`);
  if (!el) return;
  el.scrollIntoView({ behavior:'smooth', block:'nearest', inline:'center' });
  el.classList.remove('flash'); void el.offsetWidth; el.classList.add('flash');
}

/* The stages of the board, in the order they are drawn: what waits on the person first. The `step` of a task stays the
   worker's phase alone; the stage is a condition over the phase, the PR's turn and whose ball it is (`agentColOf`). */
const AGENT_COLUMNS = [
  { id:'me',     label:'セルフレビュー',      icon:'person' },
  { id:'merge',  label:'マージ待ち',          icon:'merge' },
  { id:'rev',    label:'コードレビュー待ち',  icon:'rate_review' },
  { id:'ai',     label:'AIレビュー',          icon:'rule' },
  { id:'work',   label:'計画・実装',          icon:'code' },
  { id:'before', label:'着手前',              icon:'inbox' },
  { id:'done',   label:'完了',                icon:'check_circle' },
];
/* The stage of a worker's phase on its own, for a session with no task and for a phase `agentColOf` has nothing more to read. */
const AGENT_COL_OF_PHASE = {
  plan:'work',
  implement:'work',
  'self-review':'ai',
  verify:'ai',
  pr:'ai',
  'pr-bots':'ai',
  review:'rev',
  report:'ai',
  merge:'merge',
};

/* What a card says it waits for, by the person's column (`humanColOf`): the columns of the board that was removed are only these words now. */
const HUMAN_LABEL = {
  dispatch: '着手確認',
  plan: '計画の承認',
  diff: '差分レビュー',
  verify: '動作確認',
  prreview: 'PRレビュー',
  question: '質問',
};

/* 要対応 is derived from the gate directory, never stored as a status — so the board reads
   the thing it is describing rather than a second copy of it. */
const openGate = (t, data = stateNow()) => (data.gates || []).find(g => g.task === t.id && (!t._slug || g._slug === t._slug));

const humanLabel = col => HUMAN_LABEL[col] || col;
const agentLabel = col => (AGENT_COLUMNS.find(c => c.id === col) || {}).label || col;

// A worker that names another task is that task's, whatever worktree a stale record still points
// at; one that names none is a session waiting to be linked, and the worktree joins it.
const workerOf = (t, data = stateNow()) => t && t.worktree && (data.workers || []).find(w => w.worktree === t.worktree && (!w.task || w.task === t.id));

/* The person's column a card sits in: its open gate's (`humanCol`), else the PR's when the
   server says the PR waits on the person (`waitsOnPerson`). The page puts the two together
   itself, not the server, because it drops a gate it has just answered from a state that was
   already on its way (`dropGate`, `refresh`, `mergeStates`), and the card must leave that
   gate's column at once. */
function humanColOf(t, data = stateNow()) {
  if (!t) return null;
  if (t.ownerHub) return t.ownerHub.humanCol || null;
  return openGate(t, data)?.humanCol || (t.waitsOnPerson ? 'prreview' : null);
}

/* An open PR a person has approved: only the merge is left. The server's `waitsOnPerson` is not read for it, because that is
   false whenever the worker's phase is not pr / pr-bots (review, report), which left an approved PR among the reviewers'. */
const approvedOpenPr = t => t.prStatus?.state === 'open' && t.prStatus?.review === 'approved';

/* The stage of a task that has a PR: merged is done; approved is マージ待ち; a review asked for (or the phase review) is the
   reviewers'; the rest (bots and CI still reading, a draft that does not wait on the person) is the AI's. Decided by the review,
   not by `prTurn`: CI pending outranks the review in `prTurn`, which would move a card between stages on every push. For the
   same reason an approved PR stays in マージ待ち with CI pending or failed; its badge still shows the CI state. */
function prColOf(t, phase) {
  const st = t.prStatus?.state;
  const review = t.prStatus?.review;
  if (st === 'merged') return 'done';
  if (approvedOpenPr(t)) return 'merge';
  // The worker handed the PR to the hub to merge: the hub is the one acting on it, whatever the review says.
  if (phase === 'merge' && st === 'open') return 'merge';
  if (review === 'required' || phase === 'review') return 'rev';
  return 'ai';
}

/* The stage a task is in, first match wins:
   1. backlog / queued is 着手前; done / cancelled is 完了.
   2. The person's ball — a diff or verify gate open, or the PR on the person's turn — is セルフレビュー, whatever the phase
      says; except the PR's own wait on an approved open PR, which is マージ待ち (rule 5). An open diff, verify or relay gate is
      still セルフレビュー.
   3. An open plan gate, or the phase plan / implement, is 計画・実装.
   4. The phase self-review / verify is AIレビュー.
   5. With a PR: merged is 完了, approved (or handed to the hub to merge, the phase merge, while open) is マージ待ち, a review asked for (or the phase review) is コードレビュー待ち, else
      AIレビュー.
   6. With no PR yet: the phase pr / pr-bots / report is AIレビュー, merge is マージ待ち, review is コードレビュー待ち; anything else is 計画・実装. */
function agentColOf(t, data = stateNow()) {
  if (!t) return 'before';
  if (t.status === 'backlog' || t.status === 'queued') return 'before';
  if (t.status === 'done' || t.status === 'cancelled') return 'done';

  // The same reading as the card's waiting mark (`humanColOf`), so a gate just answered leaves the stage at once.
  const hc = humanColOf(t, data);
  if (hc === 'diff' || hc === 'verify') return 'me';
  // A relay gate (humanCol prreview) is one the person must answer, so it stays theirs on an approved PR; only the wait the PR
  // itself puts on the person is skipped there. A prreview with no PR wait can only have come from a gate, which is how a
  // parent hub's card (whose humanCol is built on the server from its hub's gate) shows one; when both are there, the parent
  // hub's card cannot tell them apart and reads as the PR's.
  if ((!t.ownerHub && openGate(t, data)?.kind === 'relay') || (hc === 'prreview' && !t.waitsOnPerson)) return 'me';
  if ((hc === 'prreview' || t.waitsOnPerson) && !approvedOpenPr(t)) return 'me';

  // A parent-task hub's task has no gate among this board's: an id is unique only within one hub, so a gate of this board's own
  // task of the same id is not its.
  const g = t.ownerHub ? null : openGate(t, data);
  const hasPr = !!t.pr || t.status === 'pr';

  // Jules task: once it has a PR it is read like any other; before that, by the session's state.
  if (t.executor === 'jules' || t.julesSession) {
    if (hasPr) return prColOf(t, null);
    const js = t.jules?.state;
    if (js === 'COMPLETED') return 'ai';
    if (['QUEUED', 'PLANNING', 'AWAITING_PLAN_APPROVAL', 'IN_PROGRESS', 'AWAITING_USER_FEEDBACK', 'PAUSED', 'FAILED'].includes(js)) return 'work';
    return g?.kind === 'diff' || g?.kind === 'verify' ? 'ai' : 'work';
  }

  if (g?.kind === 'plan') return 'work';
  const phase = workerOf(t, data)?.phase;
  const byPhase = phase && AGENT_COL_OF_PHASE[phase];
  if (byPhase === 'work') return 'work';
  if (phase === 'self-review' || phase === 'verify') return 'ai';
  if (hasPr) return prColOf(t, phase);
  return byPhase || 'work';
}

/* When the task started waiting on the person (ms): its open gate's `openedAt`; else, for a PR on the person's turn, when
   the turn last changed (`prTurnAt`); else when the worker entered its phase; else when the task was last written. */
function waitingSinceMs(t, data = stateNow()) {
  const g = t.ownerHub ? null : openGate(t, data);
  if (g && g.openedAt) {
    const s = stampSecs(g.openedAt);
    if (s) return s * 1000;
  }
  if (t.waitsOnPerson) {
    const s = stampSecs(t.prTurnAt);
    if (s) return s * 1000;
  }
  const w = workerOf(t, data);
  if (w && w.phaseAt) return w.phaseAt * 1000;
  return updatedMs(t);
}

function waitingMinutes(t, data = stateNow()) {
  const since = waitingSinceMs(t, data);
  return minutesSince(since / 1000, Date.now() / 1000);
}

function columnOf(t, data = stateNow()) {
  // Human-owned moves and the hand-over form key off the status-level columns.
  if (t && (t.status === 'backlog' || t.status === 'queued')) return t.status;
  const hc = humanColOf(t, data);
  if (hc) return hc;
  return agentColOf(t, data);
}

/* The only human-owned moves. Everything else belongs to the hub and its workers. */
const ALLOWED = { backlog:['queued'], queued:['backlog','queued'] };
const canDrop = (from, to) => (ALLOWED[from] || []).includes(to);

// Shown after a title made from the issue URL, until the issue has been read.
const titlePendingPill = task => task.titlePending
  ? '<span class="m3-pill pill-neutral" style="margin-left:6px;" title="Issue をまだ読めていません">タイトル未取得</span>' : '';

/* Missing before the first poll, when no button has been drawn yet: read as configured so a
   state without the key never dims them. */
const ideReady = () => stateNow().ideConfigured !== false;
const ideTitle = () => ideReady() ? 'IDEでworktreeを開く' : 'エディタが未設定です（押すと設定方法を表示します）';

/* Whether this page shows desktop notifications for waits and gates. Sent with every request, so that the server rings its
   own `notification` for them only when no client that does is open. */
/* Whether this page can show a desktop notification at all, whatever the 確認待ち toggle says. */
const canNotify = () => 'Notification' in window && notifyCanRing(Notification.permission);
const pageRings = () => 'Notification' in window && notifyPageRings(Notification.permission, prefs.notify);

/* `api`, against any board of this server: `base` is that board's root, as `BASE` is this
   page's own. The token is the same for every board on the machine. */
/* Whether this page is the desktop app's webview (app/src-tauri/src/js/shell.js stamps `data-shell="app"` on <html>). */
const isAppShell = () => document.documentElement.getAttribute('data-shell') === 'app';

/* Whether the desktop app is open, as the server last said (`X-Adjutant-App-Open`, read from every server process). In a browser
   page it silences the page's own desktop notifications: the app rings them. */
let appOpen = false;
/* The boards (slugs; "" for a board served alone) that have a notifier of their own, as the server last said (`X-Adjutant-Own-Notifier`). */
let ownNotifier = [];
/* Whether the app rings in this page's place for the board `slug`: not for one that has a notifier of its own. */
const appHolds = slug => notifyAppHolds(isAppShell(), appOpen, slug, ownNotifier);

/* A notice the server queued for whichever client is open (mail and `adj notify` with `notification` unset): rung here once,
   since taking it is what removes it from the queue. */
function ringNotices(list) {
  if (!('Notification' in window) || Notification.permission !== 'granted') return;
  for (const notice of list) {
    const { title, body, tag } = notifyNoticeContent(notice);
    // A wait or gate this page rang from its own state a moment ago (or will): once.
    // A wait or gate follows 確認待ち, as the page's own rings do; it is off the queue either way.
    if (!notifyNoticeRings(notice, pageRings())) continue;
    if (notifyRungHas(rungTags, tag, Date.now())) continue;
    // Quiet as the page's own rings are: the row on screen, a parked task. Only when the document has the event.
    const match = notifyTagEntryMatch(tag);
    const entry = match ? notifyEntryOf(match) : null;
    if (entry && notifyQuiet(entry, work.open?.id, document.visibilityState === 'visible')) continue;
    const n = showNotification(title, { body, tag });
    n.onclick = () => { window.focus(); try { n.close(); } catch {} };
  }
}

/* This board's own slug, as a board served alone says it (`X-Adjutant-Board-Slug`): its page's gates carry no slug of their own,
   and a gate id is only unique within its hub. */
let boardSlug = '';
/* What an event is rung under, the same as the server's notice for it (my-work-notify.js notifyWaitTag, notifyGateTag). */
const eventTag = item => item.gate ? notifyGateTag(item.gate._slug || boardSlug, item.gate.id) : notifyWaitTag(item.wait.agentSessionId, item.wait.since);

/* What was rung lately, by tag (my-work-notify.js notifyRungHas): the page's own wait and gate rings and the server's notices share it. */
const rungTags = new Map();
function showNotification(title, options) {
  notifyRungAdd(rungTags, options.tag, Date.now());
  return new Notification(title, options);
}

/* What every answer carries about notifications, taken here so that no caller can miss a notice the server has already
   taken off the queue. The headers are not in the body, so a notice does not make a state look changed. */
function takeNotifyHeaders(res) {
  const open = res.headers.get('X-Adjutant-App-Open');
  if (open !== null) appOpen = open === '1';
  if (open !== null) ownNotifier = notifyOwnNotifier(res.headers.get('X-Adjutant-Own-Notifier') || '[]');
  const slug = res.headers.get('X-Adjutant-Board-Slug');
  if (slug !== null) boardSlug = slug;
  const raw = res.headers.get('X-Adjutant-Notices');
  if (raw) ringNotices(notifyNotices(raw));
}

async function boardApi(base, path, options = {}) {
  const shell = isAppShell() ? { 'X-Adjutant-Shell': 'app' } : {};
  const res = await fetch(base + path, {
    ...options,
    headers: { 'X-Adjutant-Token': TOKEN, 'X-Adjutant-Notify': pageRings() ? '1' : '0', 'X-Adjutant-Can-Notify': canNotify() ? '1' : '0', ...shell, 'Content-Type': 'application/json', ...(options.headers || {}) },
  });
  takeNotifyHeaders(res);
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw Object.assign(new Error(data.error || `${res.status}`), { status: res.status, why: data.why || null, problems: Array.isArray(data.problems) ? data.problems : null });
  return data;
}

/* Cached `/api/state` responses keyed by `base + path` -> `{ etag, data }`, so the 2-second polls
   send `If-None-Match` and skip re-parsing unchanged bodies. A clone is stored and handed back so
   later mutations (such as filtering answered gates) never corrupt the cached copy. */
const stateApiCache = new Map();
const cloneState = data => typeof structuredClone === 'function' ? structuredClone(data) : JSON.parse(JSON.stringify(data));

async function boardStateApi(base, path) {
  const url = base + path;
  const cached = stateApiCache.get(url);
  const send = etag => {
    const shell = isAppShell() ? { 'X-Adjutant-Shell': 'app' } : {};
    const match = etag ? { 'If-None-Match': etag } : {};
    return fetch(url, {
      headers: { 'X-Adjutant-Token': TOKEN, 'X-Adjutant-Notify': pageRings() ? '1' : '0', 'X-Adjutant-Can-Notify': canNotify() ? '1' : '0', ...shell, 'Content-Type': 'application/json', ...match },
    });
  };
  let res = await send(cached?.etag || null);
  takeNotifyHeaders(res);
  if (res.status === 304) {
    if (cached) {
      const copy = cloneState(cached.data);
      copy.now = Number(res.headers.get('X-Adjutant-Now')) || cached.data.now;
      return copy;
    }
    // Should not happen without a cached entry: retry once unconditionally.
    res = await send(null);
    takeNotifyHeaders(res);
  }
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw Object.assign(new Error(data.error || `${res.status}`), { status: res.status, why: data.why || null, problems: Array.isArray(data.problems) ? data.problems : null });
  const etag = res.headers.get('ETag');
  if (etag) stateApiCache.set(url, { etag, data: cloneState(data) });
  else stateApiCache.delete(url);
  return data;
}

const api = (path, options) => boardApi(BASE, path, options);

let lastStateJson = '';
let lastMinute = null;
let seenGateIds = null;

/* The kinds the page rings for, in words, for the button's tooltip. Single-board mode has no 「いまの仕事」, so only waits. */
function notifyKindsText() {
  const eff = notifyEffective(prefs.notify, prefs.useReviews);
  const on = [eff.waiting && '確認待ち', multiBoard && eff.done && '完了', multiBoard && eff.failed && '失敗', multiBoard && eff.review && 'レビュー依頼'].filter(Boolean);
  return on.length ? on.join('・') : 'なし';
}

/* The notification state is told in the title of the rail's 「設定」 button, after its name and shortcut (its aria-label, set by
   settings.js). The button is never hidden or relabelled. */
function updateNotifyButton() {
  const btn = document.getElementById('btn-settings');
  if (!btn) return;
  const name = btn.getAttribute('aria-label') || '設定';
  if (!('Notification' in window)) {
    btn.title = name;
    return;
  }
  const state = Notification.permission === 'granted' ? `デスクトップ通知は有効です（${notifyKindsText()}）`
    : Notification.permission === 'denied' ? 'デスクトップ通知はブラウザの設定でブロックされています'
      : `デスクトップ通知はまだ許可されていません（いまは ${notifyKindsText()}）`;
  btn.title = `${name}。${state}`;
}

/* Ask the browser's permission to notify: the button in the settings' 通知. */
async function requestNotifyPermission() {
  if (!('Notification' in window)) return;
  if (Notification.permission === 'default') {
    const perm = await Notification.requestPermission();
    updateNotifyButton();
    if (perm === 'granted') {
      new Notification('adj', {
        body: '通知の設定に合わせて、デスクトップ通知でお知らせします',
        tag: 'adj-notify-init',
      });
    }
  } else if (Notification.permission === 'denied') {
    alert('ブラウザの設定で通知がブロックされています。ブラウザのアドレスバーのサイト設定から通知を許可してください。');
  }
}

/* The work entry a notification is about, found in the document the page last read; null when there is none (a
   board served alone has no document), and the notification then says what it always said. */
function notifyEntryOf(match) {
  if (!multiBoard || !work.doc) return null;
  return workEntries(work.doc, key => answeredGates.has(key)).find(match) || null;
}

/* Open the task a notification is about in 「いまの仕事」. */
function openNotified(entry, notification) {
  try { notification?.close(); } catch {}
  window.focus();
  const { rows, turns } = workListRows();
  const r = [...rows, ...turns].find(x => x.id === entry.id);
  if (r) selectWorkRow(r);
  else go({ board: entry.board, view: 'work', task: entry.ref, pane: 'detail' });
}

/* What the page last read of /api/work may be a poll behind /api/boards, so a gate or wait whose task it does not
   know yet is kept (`notifyPending`) and rung when the next document is in (checkNewEnds, my-work.js); one retry,
   then it rings in its old wording, so nothing is lost. */
let notifyPending = [];
const NOTIFY_PENDING_MS = 15000;

/* Try the queued items again. `fetchedAt` is when the /api/work request that gave the document just read began: an item
   queued before it had its chance with that document and is rung now, in its old wording if it still has no entry; a
   younger one is matched against the document and, with no entry, stays queued. Without it (the boards poll, a failed
   request) only an item that has waited NOTIFY_PENDING_MS is final: /api/work may be slow or failing, and a gate must
   not wait on it for ever. */
function flushNotifyPending(fetchedAt = null) {
  if (!notifyPending.length) return;
  const now = Date.now();
  const queue = notifyPending;
  notifyPending = [];
  for (const item of queue) ringWaiting(item, notifyPendingFinal(item.at, fetchedAt, now, NOTIFY_PENDING_MS));
}

/* Ring a gate or a wait (`item`: {gate} or {wait}) the person is to be told of. `final` is the retry. */
function ringWaiting(item, final) {
  const { gate: g, wait: w } = item;
  if (!pageRings() || appHolds((g || w)._slug || '')) return;
  // The same event may reach this page as a server's notice too (ringNotices): whichever comes second is skipped.
  const tag = eventTag(item);
  if (notifyRungHas(rungTags, tag, Date.now())) return;
  // A retry (an item that was queued) is for what is still open: answered or gone meanwhile, it is not rung.
  if ((final || item.at) && !(g ? seenGateIds?.has(item.ref) : seenWaitKeys?.has(item.ref))) return;
  const entry = !multiBoard || !work.doc ? null : notifyEntryOf(g
    ? e => notifyGateMatch(e, g._slug, g.id, g.task)
    : e => notifyWaitMatch(e, w._slug, w.session, w.agentSessionId));
  if (entry) {
    // The row open on screen, and a parked task, are not rung for.
    if (notifyQuiet(entry, work.open?.id, document.visibilityState === 'visible')) return;
    const content = g ? notifyContent('gate', entry, { gate: g.title, label: kindOf(g.kind)[0] })
      : notifyContent('permission', entry, { request: w.request ? requestText({ agentSession: { request: w.request } }) : 'ターミナルで入力を待っています' });
    const n = showNotification(content.title, { body: content.body, tag });
    n.onclick = () => openNotified(entry, n);
    return;
  }
  if (multiBoard && !final) { notifyPending.push({ ...item, at: item.at ?? Date.now() }); return; }
  if (g) {
    const [label] = kindOf(g.kind);
    const wtName = baseName(g.worktree);
    const n = showNotification(`【${label}】${g.title}`, {
      body: wtName ? `${wtName} から確認依頼が届きました` : '確認依頼が届きました',
      tag,
    });
    n.onclick = () => {
      window.focus();
      openGateInWork(g);
    };
    return;
  }
  // The board's own wording (sessions.js), from a session shaped like the ones it reads.
  const asked = { agentSession: { request: w.request } };
  const n = showNotification(`【${permissionLabel(asked)}】${w.name}`, {
    body: w.request ? requestText(asked) : 'ターミナルで入力を待っています',
    tag,
  });
  n.onclick = () => {
    window.focus();
    openWait(w);
  };
}

function checkNewGates(gates) {
  const list = gates || [];
  const refOf = g => g._slug ? `${g._slug}/${g.id}` : g.id;
  const currentIds = new Set(list.map(refOf));
  if (seenGateIds === null) {
    seenGateIds = currentIds;
    return;
  }
  for (const g of list) {
    if (!seenGateIds.has(refOf(g))) ringWaiting({ gate: g, ref: refOf(g) }, false);
  }
  seenGateIds = currentIds;
  flushNotifyPending();
}

/* Open the session a wait is about, in 「いまの仕事」 on its board: the notification's click. A board served alone has no list
   of work: the session opens in the panel. */
function openWait(w) {
  if (multiBoard && w._slug) return go({ board: w._slug, view: 'work', task: SESS_REF + w.session, pane: 'detail' });
  openSessionRef(w.session);
}

let seenWaitKeys = null;
/* A session that has waited on a person for a few seconds, as the server announces it
   (`waits` of /api/state and /api/boards): once per wait, and not for the ones already there
   when the page opened. The page rings these while it may notify (pageRings); otherwise the server rings its configured
   notifier, so one wait is never announced on both. */
function checkNewWaits(waits) {
  const list = waits || [];
  const keyOf = w => `${w._slug || ''}/${w.agentSessionId}/${w.since}`;
  const current = new Set(list.map(keyOf));
  if (seenWaitKeys === null) {
    seenWaitKeys = current;
    return;
  }
  for (const w of list) {
    // Not rung for: the person was at its terminal, or it was up first.
    if (seenWaitKeys.has(keyOf(w)) || w.quiet) continue;
    ringWaiting({ wait: w, ref: keyOf(w) }, false);
  }
  seenWaitKeys = current;
  flushNotifyPending();
}

/* The waits of every board, as /api/boards lists them. */
const everyWait = () => boards.flatMap(b => (b.waits || []).map(w => ({ ...w, _slug: b.slug })));

/* The gates of every board, as /api/boards lists them: with several boards, a gate that opens
   on one that is not shown is still announced. */
const everyGate = () => boards.flatMap(b => (b.gates || []).map(g => ({ ...g, _slug: b.slug })));

let boardsBusy = false;
let boardsAgain = false;
let boardsFetchedAt = 0;
let boardsTimer = null;
const BOARDS_GAP_MS = 5000;
/* The sidebar's list of boards, asked for at most once per BOARDS_GAP_MS however often the
   page wants it: each answer costs the server a `ps` and a `git worktree list` per repository,
   and the selected board's own 2-second poll must stay cheap. A request that comes too soon
   is not lost; it is made when the gap is over. */
function refreshBoards() {
  if (!multiBoard) return Promise.resolve();
  const wait = boardsFetchedAt + BOARDS_GAP_MS - Date.now();
  if (wait <= 0) return fetchBoards();
  if (!boardsTimer) boardsTimer = setTimeout(() => { boardsTimer = null; fetchBoards(); }, wait);
  return Promise.resolve();
}

/* Each board's counts and gates, as /api/boards lists them; it reads records only. */
async function fetchBoards() {
  if (!multiBoard) return;
  if (boardsBusy) { boardsAgain = true; return; }
  boardsBusy = true;
  boardsFetchedAt = Date.now();
  try {
    boards = await boardApi('', '/api/boards');
    boardsLoaded = true;
    // A list that was on its way when a gate was answered still has it: ids are claimed fresh,
    // so a ref answered in this page is never a new gate.
    for (const b of boards) {
      const gone = (b.gates || []).filter(g => answeredGates.has(`${b.slug}/${g.id}`));
      if (!gone.length) continue;
      b.gates = b.gates.filter(g => !gone.includes(g));
      b.waiting = Math.max(0, (b.waiting || 0) - gone.length);
    }
    checkNewGates(everyGate());
    checkNewWaits(everyWait());
    renderBoardRows();
    renderBoardHead();
    // The hub panel reads the list for its origin, address and counts.
    redrawHubPanel();
    // So are the rail's 「レビュー」, its count and the settings' list, by the organisations the list adds.
    syncReviewRail();
    // The first-run guide and the banner it stands in for follow the list (scDraw draws both).
    scDraw();
  } catch {
    // The list is a convenience; the board polls keep reporting a server that is gone.
  } finally {
    boardsBusy = false;
    if (boardsAgain) { boardsAgain = false; refreshBoards(); }
  }
}

/* The boards 「すべて」 reads, in the order the sidebar lists them. A hub that is finished has
   nothing left to show. Only the selected organisation's. */
const readBoards = () => { const scope = orgScope(); return boards.filter(b => !b.finished && orgInScope(scope, b.nwo)); };

let allBusy = false;
let allAgain = false;            // a forced round asked for while one was out
let allRound = false;            // the first full round of this scope has been drawn
let allSkip = false;
let allMinute = null;
/* The boards that answer for their repository in 「すべて」: its own board, which lists its
   parent-task hubs too, else each parent-task board. */
function sessionCarriers(listed) {
  const by = new Map();
  for (const b of listed) by.set(b.nwo, [...(by.get(b.nwo) || []), b]);
  // A repository with no board of its own has only its parent tasks': each lists its own hub,
  // so each is asked.
  return [...by.values()]
    .flatMap(boards => boards.some(b => !b.hub) ? [boards.find(b => !b.hub)] : boards)
    .sort((a, b) => a.nwo.localeCompare(b.nwo));
}

/* 「すべて」: each board's state, one after another, without its sessions, since listing them is the
   dearest part of a poll.
   A board whose state is unchanged is not redrawn, and nothing is drawn at all unless one is. */
async function refreshAllBoards(force) {
  if (allBusy) {
    // An answer to something just done must not be lost to the round already out.
    if (force) allAgain = true;
    return;
  }
  allBusy = true;
  const epoch = navEpoch;
  try {
    if (!boards.length) await fetchBoards();
    if (epoch !== navEpoch) return;
    const listed = readBoards();
    let changed = force;
    let now = 0;
    for (const b of listed) {
      try {
        const next = await boardStateApi(`/b/${b.slug}`, '/api/state?sessions=0');
        if (epoch !== navEpoch) return;
        // The rate limits are left out as `now` is: they move on their own, and the view that draws
        // them redraws with the next real change.
        const { now: at, rateLimits, ...rest } = next;
        now = Math.max(now, at || 0);
        // As `refresh` compares them, so a minute turning over does not redraw each board.
        const json = JSON.stringify({ ...rest, sessions: minuteSessions(rest.sessions, at, view) });
        if (boardStates[b.slug]?.json !== json) changed = true;
        boardStates[b.slug] = { json, data: next };
      } catch (e) {
        if (epoch !== navEpoch) return;
        // A board that cannot answer drops out of the round rather than failing it.
        if (boardStates[b.slug]) { delete boardStates[b.slug]; changed = true; }
      }
    }
    // The person may have moved on while the last board was answering.
    if (epoch !== navEpoch || !scopeAll()) return;
    const slugs = new Set(listed.map(b => b.slug));
    for (const slug of Object.keys(boardStates)) {
      if (!slugs.has(slug)) { delete boardStates[slug]; changed = true; }
    }
    const minute = Math.floor(now / 60);
    if (!changed && minute === allMinute) return;
    allMinute = minute;
    state = mergeStates(listed, now);
    allRound = true;
    if (window.__from) return;
    render();
    runBoardJob();
    if (changed) refreshBoards();
  } finally {
    allBusy = false;
    if (allAgain) {
      allAgain = false;
      if (scopeAll()) refreshAllBoards(true);
    }
  }
}

/* One state out of the boards': tasks and gates tagged with the board they came from, workers
   once each (a parent-task hub's board lists its repository's worktrees too). The hubs are the
   carrier boards' (see sessionCarriers), tagged the same way, since a hub's id is only its own
   repository's: the repository hub of every repository is `hub`. There are no sessions in it.
   The inbox is left empty. */
function mergeStates(listed, now) {
  const parts = listed.filter(b => boardStates[b.slug]).map(b => ({ slug: b.slug, data: boardStates[b.slug].data }));
  const carried = sessionCarriers(listed).map(b => b.slug).filter(slug => boardStates[slug]);
  const tag = (list, slug) => (list || []).map(x => ({ ...x, _slug: slug, _base: `/b/${slug}` }));
  const seen = new Set();
  const workers = [];
  for (const { slug, data } of parts) {
    for (const w of data.workers || []) {
      if (seen.has(w.worktree)) continue;
      seen.add(w.worktree);
      workers.push({ ...w, _slug: slug, _base: `/b/${slug}` });
    }
  }
  const first = parts[0]?.data || {};
  const lead = boardStates[carried[0]]?.data || first;
  return {
    repo: '',
    resident: true,
    tasks: parts.flatMap(p => tag(p.data.tasks, p.slug)),
    gates: parts.flatMap(p => tag(p.data.gates, p.slug)).filter(g => !answeredGates.has(gateRef(g))),
    waits: parts.flatMap(p => tag(p.data.waits, p.slug)),
    parents: parts.flatMap(p => tag(p.data.parents, p.slug)),
    workers,
    sessions: [],
    // What is chosen is each repository's own, so a hub takes its board's answer about starting with it.
    hubs: carried.flatMap(slug => {
      const { hubs, hubStart, sessionStart } = boardStates[slug].data;
      return tag(hubs, slug).map(h => ({ ...h, _hubStart: hubStart, _sessionStart: sessionStart }));
    }),
    pending: [],
    // The characters of the personas the boards show, for the detail dialogs.
    personaCharacters: Object.assign({}, ...parts.map(p => p.data.personaCharacters)),
    now,
    // One poll serves every board, so any board's word is the poll's: one that is failing first.
    prPoll: parts.map(p => p.data.prPoll).find(p => p?.error) || parts.map(p => p.data.prPoll).find(Boolean) || null,
    ideConfigured: first.ideConfigured,
    stuckAfterMinutes: first.stuckAfterMinutes,
    configPath: first.configPath,
    // What the buttons ask of the server is the same for every board of it.
    boardTerminal: lead.boardTerminal,
    hubStart: lead.hubStart,
    sessionOpen: lead.sessionOpen,
    sessionResume: lead.sessionResume,
    sessionStart: lead.sessionStart,
    hubRunner: lead.hubRunner,
  };
}

/* The sessions as two polls are compared: a session's last activity as the whole minutes it has
   been idle at `now`, which is as fine as the page shows it. `mode` is the view being drawn: the
   board draws the last activity, and others leave it out. The agent's own part is cut to what the
   view draws, since activity and request change on every tool call: the board only the state and,
   while it waits on a permission prompt, the request its card shows, and any other view only the
   state. In board mode the activity and the last message are left out on purpose,
   though the session card and the task panel draw them: they show with the next real change or the
   minute redraw (a new last message comes with a change of the state or the held state). Clamped
   at 0: tmux's activity can be a second later than the poll's clock, and -1 against 0 between two
   polls would redraw for nothing. */
function minuteSessions(sessions, now, mode) {
  const minutes = secs => Math.max(0, Math.floor((now - secs) / 60));
  const shows = mode === 'board';
  // The diff, the branch's PR and their errors are read in the background and change on their own;
  // what draws them redraws with the next real change. Sub-agents are compared by how many run,
  // since each one's tool changes on every call.
  return (sessions || []).map(({ lastActivityAt, agentSession: a, uncommitted, uncommittedError, branchPr, branchPrError, ...s }) => {
    const agent = !a ? {} : { agentSession: {
      status: a.status, pending: a.pending, subagents: a.subagents?.length || 0, error: a.error,
      ...(mode === 'board' && a.status === 'waiting' ? { request: a.request } : {}),
      ...(shows && a.updatedAt != null ? { updatedAt: minutes(a.updatedAt) } : {}),
    } };
    return !shows || lastActivityAt == null ? { ...s, ...agent } : { ...s, ...agent, lastActivityAt: minutes(lastActivityAt) };
  });
}

/* A hub process the last state did not show: it has finished starting, whatever the page started it for, and a terminal on
   the hub it replaced is connected again. Told by the pid as well as by presence, as a stop and a start can both fall between
   two polls. */
function takeNewHubs(before, next) {
  for (const h of next || []) {
    if (!h.state?.present) continue;
    const old = (before || []).find(x => x.slug === h.slug);
    if (old?.state?.present && old.state.pid === h.state.pid) continue;
    if (old) {
      if (panelTerm.sessionId === h.id) panelTerm.reconnect = true;
      if (workTerm.sessionId === h.id) workTerm.reconnect = true;
    }
    clearHubStarting(h);
  }
}

async function refresh(force = false) {
  // The work view's list is its own document; the selected board's state below is what the panel and
  // the terminal read, and there is none while nothing is selected.
  // The TODO reads the work document and the state of each board that has a gate; the review records are read on the
  // side, for the rail's レビュー count, and the TODO does not wait for them.
  if (view === 'todo') {
    refreshOthers(force);
    await refreshWork(force);
    await todoLoadBoards(force);
    todoFollow();
    return;
  }
  // 「見張り」 with no watch chosen has no board to read: its own poll (watch.js) keeps the list.
  if (view === 'board' && nav.view === 'watch' && (!nav.board || nav.board === 'all')) return;
  if (view === 'work') {
    // The popover over the list follows the work document too.
    refreshOthers(force);
    // The rail's TODO badge follows the work document here too: red is the news that something arrived, and this view is where
    // the page usually is.
    if (todo.popOpen) refreshWork(force).then(todoPoll);
    else refreshWork(force).then(() => todoFollow());
    // A task's PR has a read-through of its own, whose state the heading's button says (task-read-view.js).
    taskReadRefresh(force);
    if (nav.board === 'all' || !nav.board) return;
  }
  // The terminal beside the board is drawn from the work document as well, which the board's poll does not read otherwise;
  // its heading's 下読み button says the task's read-through state, so that document is read here too.
  if (boardSideOn()) { refreshWork(force); taskReadRefresh(force); }
  if (scopeAll()) {
    // Every board is read, so this runs half as often.
    if (!force) {
      allSkip = !allSkip;
      if (allSkip) return;
    }
    return refreshAllBoards(force);
  }
  const base = BASE;
  const epoch = navEpoch;
  try {
    // The last line of each session's pane is read from tmux, so only what shows it asks: the
    // board view, for the hub's own.
    const next = await boardStateApi(base, view === 'board' ? '/api/state?lines=hub' : '/api/state');
    // The person moved to another board while this was on its way.
    if (epoch !== navEpoch) return;
    if (!multiBoard) {
      checkNewGates(next.gates);
      checkNewWaits(next.waits);
    }
    // Compared without the server's clock, which changes on every poll: with it in, every
    // refresh redrew the page, and a comment being typed into a gate lost its IME
    // composition every two seconds. The clock only moves the elapsed times on the board, so
    // the board is redrawn for it once a minute. Its one box to type into, the instruction in
    // the task panel, is kept across a redraw (renderHandForm).
    // A session's last activity is compared by `minuteSessions`: the timestamp itself moves on
    // nearly every poll. The views that do not show it leave it out, so a minute turning over
    // does not redraw them (and cut a comment being typed there); a view switch draws its view
    // afresh.
    const { now, rateLimits, ...rest } = next;
    if (rest.sessions) rest.sessions = minuteSessions(rest.sessions, now, view);
    const nextJson = JSON.stringify(rest);
    const minute = Math.floor((now || 0) / 60);
    const changed = nextJson !== lastStateJson;
    const clockOnly = !changed && minute !== lastMinute && (view === 'board' || view === 'work');
    if (!force && !changed && !clockOnly) {
      if (view === 'board' && typeof refreshPanelOther === 'function' && (panelOtherSlug() || panelOther.slug)) refreshPanelOther(false);
      return;
    }
    lastStateJson = nextJson;
    lastMinute = minute;
    // Only a fresh state says so, never a redraw of an old one.
    takeNewHubs(state.hubs, next.hubs);
    // Same for a state that was on its way (see fetchBoards).
    if ((next.gates || []).some(g => answeredGates.has(gateKey(g)))) next.gates = next.gates.filter(g => !answeredGates.has(gateKey(g)));
    state = next;
    if (window.__from) return;
    render();
    applyPendingTask(true);
    runBoardJob();
    // What changed here changes the counts in the sidebar: read them now rather than at the
    // next tick.
    if (multiBoard && (changed || force)) refreshBoards();
    if (view === 'board' && typeof refreshPanelOther === 'function' && (panelOtherSlug() || panelOther.slug)) refreshPanelOther(false);
  } catch (e) {
    note(`状態を取得できませんでした: ${e.message}`, true);
    if (view === 'board' && typeof refreshPanelOther === 'function' && (panelOtherSlug() || panelOther.slug)) refreshPanelOther(false);
  }
}

/* How many things wait on the person in `data`: tasks with the ball, and gates whose task is
   not on the board. */
function waitingIn(data = stateNow()) {
  const humanItems = (data.tasks || []).filter(t => humanColOf(t, data));
  const taskIds = new Set((data.tasks || []).map(t => t.id));
  const standalone = (data.gates || []).filter(g => !g.task || !taskIds.has(g.task));
  return humanItems.length + standalone.length;
}

/* The parts of the page, in the order `render` draws them and `resetViews` resets them. Each
   script registers its own parts at its end. */
const VIEW_ORDER = ['columns', 'watch', 'board-rows', 'title', 'notify', 'work-view', 'task-panel', 'question-dialog', 'task-detail', 'todo-view', 'layout'];
const viewsByName = new Map();

/* `render(data)` draws the part (from the page's `state`); `reset()`, where there is one, forgets
   what the part keeps for the board being left. A name not in VIEW_ORDER, or one registered
   twice, throws, so a typo shows at load. */
function registerView(name, part) {
  if (!VIEW_ORDER.includes(name)) throw new Error(`unknown view: ${name}`);
  if (viewsByName.has(name)) throw new Error(`view registered twice: ${name}`);
  viewsByName.set(name, part);
}

function render() {
  document.body.classList.toggle('ide-unset', !ideReady());
  // A part whose script has not registered it yet is skipped.
  for (const name of VIEW_ORDER) viewsByName.get(name)?.render(state);
}

function resetViews() {
  for (const name of VIEW_ORDER) viewsByName.get(name)?.reset?.();
}

registerView('notify', { render: () => updateNotifyButton() });
registerView('layout', { render: () => applyLayout() });
