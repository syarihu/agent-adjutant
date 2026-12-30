/* A session terminal has the keyboard: its keys, Escape included, are the agent's. */
const inSessionTerminal = el => !!el?.closest?.('.adj-terminal');

document.addEventListener('keydown', e => {
  // Taken already (a terminal's handler runs before this one and has done what the key asked).
  if (e.defaultPrevented) return;
  if (inSessionTerminal(e.target) || inSessionTerminal(document.activeElement)) return;
  // The board's own shortcuts (shortcuts.js). A focused session terminal takes them through its own handler (terminal.js), which is why this one returns above for it.
  if (runBoardShortcut(e)) return;
  // The session search (isPaletteShortcut). A focused session terminal takes this key through its own handler (terminal.js), which is why this one returns above for it.
  if (isPaletteShortcut(e)) {
    openPaletteFromKey(e);
    return;
  }
  if (e.key === 'Escape') {
    // An IME composition takes Escape to cancel the conversion. keyCode 229 too, as in the
    // Cmd+Enter handlers: where compositionend comes first, isComposing is already false.
    if (e.isComposing || e.keyCode === 229) return;
    // Escape is never a page shortcut: the panel and the selection close with their own buttons,
    // and a terminal that is not focused (a fresh mount, a head click) still needs Escape later.
    // An open dialog takes it, whichever it is; the task panel behind it stays.
    const dialog = document.querySelector('dialog[open]');
    if (dialog?.id === 'handover-dialog') closeHandoverDialog();
    else if (dialog?.id === 'form') dialog.close();
    // Any other dialog closes itself on Escape.
  }
  // Judging a gate has no single-key shortcuts. A bare `c` closed the gate on screen, so a
  // Cmd+C to copy from it closed it too; answering stays a click on a button.
});

/* A dialog closes itself on Escape through `cancel`, not while a terminal in it has the keyboard.
   `cancel` does not bubble, hence capture. */
document.addEventListener('cancel', e => {
  if (e.target.matches?.('dialog') && inSessionTerminal(document.activeElement)) e.preventDefault();
}, true);

let motionScreen = null, motionBooted = false;
function setView(v) {
  const prev = view;
  view = v;
  // What a list remembers of its last drawing is dropped on entering it, before it is drawn, so its rows are not all "new".
  // Which screen is shown: 「いまの仕事」 and 「レビュー」 are both view 'work', told apart by nav.list.
  const screen = v === 'work' ? `work:${nav.list}` : v;
  const screenChanged = screen !== motionScreen;
  motionScreen = screen;
  if (screenChanged) { motionForget('work'); motionForget('todo'); }
  const boardView = document.getElementById('board-view');
  const todoView = document.getElementById('todo-view');

  if (boardView) boardView.style.display = v === 'board' ? 'flex' : 'none';
  if (todoView) todoView.style.display = v === 'todo' ? 'flex' : 'none';
  document.body.classList.toggle('view-work', v === 'work');
  document.body.classList.toggle('view-todo', v === 'todo');
  // 「見張り」 is the board view with another head, list and stages (watch.js).
  document.body.classList.toggle('view-watch', v === 'board' && nav.view === 'watch');
  // Leaving 見張り takes the panel of a left issue with it.
  if (!(v === 'board' && nav.view === 'watch')) watchLeave();
  // The work view's terminal also sits beside the board, so which of the two shows it is decided there.
  syncBoardSide();
  // The TODO has no task panel of its own: the one left open on the board is closed.
  if (v === 'todo' && selectedTaskId) hideTaskPanelState();
  // Opening 「いまの仕事」 with nothing selected brings back the selection last made (workRestoreSelection).
  if (prev !== 'work' && v === 'work') work.restore = !nav.task;
  // The middle terminal is not kept behind another view, and the row that was open is left.
  // What the TODO view marked during this visit stops being drawn unseen the moment it is left.
  if (prev === 'todo' && v !== 'todo') todoLeave();
  if (prev === 'work' && v !== 'work') { workLeave(); disposeTermSlot(workTerm); }

  markRail();
  applyLayout();

  // The address follows the screen when something other than `go` moved it.
  if (!navApplying) {
    const want = v === 'board' ? (nav.view === 'watch' ? 'watch' : 'agent') : v;
    if (nav.view !== want) {
      nav.view = want;
      if (want !== 'work' && (isSessRef(nav.task) || isPrRef(nav.task))) { nav.task = null; nav.pane = 'detail'; }
      history.replaceState(null, '', urlOf());
    }
  }

  renderBoardHead();

  if (v === 'work') {
    renderWorkView();
    renderTaskPanel();
  } else if (v === 'todo') {
    todoFollow(true);
  } else {
    if (/^#(task|gate|sessions?)(\/|$)/.test(location.hash)) history.replaceState(null, '', location.pathname + location.search);
    render();
  }

  // Only when the screen changed: `drawScreen` calls this on every address change (each row selected in 「いまの仕事」). The terminal
  // is never moved.
  // Not before the first navigation is done: the page opening on the work view or the TODO is not a change of screen.
  if (screenChanged && motionBooted) {
    if (!motionCalm()) {
      const g = id => document.getElementById(id);
      // The side list of the screen and its main area; `#work-view` hosts the terminal, so it only fades.
      if (v === 'work') { motionEnter([g('wk-list'), g('task-panel')]); motionEnter([g('work-view')], { fade: true }); }
      else if (v === 'todo') motionEnter([g('todo-list'), g('todo-view')]);
      else motionEnter([g('side-boards'), g('board-view')]);
    }
  }
}

async function refreshAll(base = BASE) {
  const line = 'adj refresh';
  try {
    await boardApi(base, '/api/refresh', { method: 'POST' });
    note(line, false, '外部同期を完了しました');
    await refresh(true);
  } catch (e) { note(`${line} → ${e.message}`, true); }
}


/* 「レビュー」 in the rail: the PR shown last opens again while its record is still in the selected organisation's list (else that organisation would be switched back), else the list with nothing selected. */
function openReviewList() {
  if (view === 'work' && nav.list === 'review') return;
  const last = !isNarrowViewport() && prView.last && othersInOrg().some(r => r.id === prView.last) ? prView.last : null;
  go({ board: 'all', view: 'work', list: 'review', task: last ? PR_REF + last : null, pane: 'detail' });
}

/* 「いまの仕事」 in the rail: from elsewhere or 「レビュー」, open the list; on a phone with a session open, return to the list like the back button. */
function openWorkList() {
  if (view !== 'work' || nav.list !== 'task') go({ board: 'all', view: 'work', list: 'task', task: null, pane: 'detail' });
  else if (isNarrowViewport() && nav.task) mobileBackToList();
}

// Each entry is an arrow so a later optional first parameter never receives the element. One
// entry per line: the_page_wires_no_inline_handlers reads the keys line by line.
const ACTIONS = {
  'new-task': () => openForm(),
  work: () => openWorkList(),
  review: () => openReviewList(),
  todo: () => todoOpen(),
  boards: () => { if (view === 'work' || view === 'todo' || nav.view === 'watch') go({ board: 'all', view: 'agent', task: null, pane: 'detail' }); },
  watch: () => watchOpen(),
  'watch-add': () => openWatchDialog(null),
  'rail-toggle': () => { prefs.railHidden = !prefs.railHidden; applyLayout(); },
  settings: el => openSettings(el.dataset.settingsSection),
  'notify-permission': () => requestNotifyFromDialog(),
  palette: () => openPalette(),
  // A board served alone: its hub's panel, where its detail (再同期 among it) and its terminal are.
  'own-hub': () => openTaskPanel(HUB_REF + (pageHub()?.id || 'hub'), 'term'),
  'handover-close': () => closeHandoverDialog(),
  'nudge-hub': () => nudgeHub(),
};
document.addEventListener('click', e => {
  const el = e.target.closest('[data-action]');
  if (el) ACTIONS[el.dataset.action](el);
});

/* Whether this server serves several boards: the resident answers the list of them, a board
   served on its own does not know the route. Distinguishes 403 (bad/missing token) from 404
   (single-board server, token accepted). Never mutates global `TOKEN` before the probe succeeds,
   and preserves `multiBoard` on transient failures so resident polling does not stop. */
let authEpoch = 0;
let urlTokenRetryTimer = 0;

function clearAuthGate() {
  authBlocked = false;
  document.body.classList.remove('auth-locked');
  const gate = document.getElementById('auth-gate');
  if (gate) gate.hidden = true;
}

function scheduleUrlTokenRetry(candidate, candidateName = '', attempt = 0) {
  clearTimeout(urlTokenRetryTimer);
  if (attempt >= 5) return;
  const epoch = authEpoch;
  urlTokenRetryTimer = setTimeout(async () => {
    if (epoch !== authEpoch) return;
    const res = await probeBoardsWith(candidate);
    if (epoch !== authEpoch) return;
    if (res === 'ok' || res === 'single') {
      TOKEN = candidate;
      writeStoredToken(candidate);
      adoptUrlAppName(candidateName);
      return;
    }
    if (res === 'error') scheduleUrlTokenRetry(candidate, candidateName, attempt + 1);
  }, 2000 * (attempt + 1));
}

async function probeBoardsWith(candidate) {
  try {
    boards = await boardApi('', '/api/boards', { headers: { 'X-Adjutant-Token': candidate } });
    boardsLoaded = true;
    multiBoard = true;
    return 'ok';
  } catch (e) {
    if (e && e.status === 403) return 'unauthorized';
    if (e && e.status === 404) {
      multiBoard = false;
      return 'single';
    }
    return 'error';
  }
}

async function resolveAuthAndBoards(urlToken = URL_TOKEN) {
  const epoch = ++authEpoch;
  const stored = readStoredToken();
  if (urlToken) {
    const res = await probeBoardsWith(urlToken);
    if (epoch !== authEpoch) return false;
    if (res === 'ok' || res === 'single') {
      TOKEN = urlToken;
      writeStoredToken(urlToken);
      adoptUrlAppName(URL_APP_NAME);
      return true;
    }
    if (res === 'unauthorized') {
      applyAppName();
      if (stored && stored !== urlToken) {
        const fallback = await probeBoardsWith(stored);
        if (epoch !== authEpoch) return false;
        if (fallback === 'ok' || fallback === 'single') {
          TOKEN = stored;
          return true;
        }
        if (fallback === 'unauthorized') {
          writeStoredToken('');
          TOKEN = '';
          showAuthGate('invalid');
          return false;
        }
        TOKEN = stored;
        return true;
      }
      TOKEN = stored || '';
      showAuthGate('invalid');
      return false;
    }
    // Transient/network error: keep candidate in memory and retry verification without overwriting stored token.
    TOKEN = urlToken;
    scheduleUrlTokenRetry(urlToken, URL_APP_NAME);
    return true;
  }
  if (stored) {
    const res = await probeBoardsWith(stored);
    if (epoch !== authEpoch) return false;
    if (res === 'unauthorized') {
      writeStoredToken('');
      TOKEN = '';
      applyAppName();
      showAuthGate('invalid');
      return false;
    }
    TOKEN = stored;
    return true;
  }
  applyAppName();
  TOKEN = '';
  showAuthGate('missing');
  return false;
}

async function boot(urlToken = URL_TOKEN) {
  const ok = await resolveAuthAndBoards(urlToken);
  if (!ok) return;
  if (typeof scLoad === 'function') scLoad();
  document.body.classList.toggle('single-board', !multiBoard);
  settingsBoardsKnown();
  if (typeof syncRailMore === 'function') syncRailMore();
  // And #task/<id>/<tab>, from before the panel had the tabs: the task's panel on that tab.
  const deepTask = location.hash.match(/^#task\/([^/]+)(?:\/(\w+))?$/);
  // A malformed escape in a hand-edited link would throw here, before the polling below starts,
  // and leave a page that never loads: such a link opens the board instead.
  let deepTaskId = null;
  try { deepTaskId = deepTask && decodeURIComponent(deepTask[1]); } catch { deepTaskId = null; }
  // The old addresses of the セッション tab and of 要対応 (#gate/<id>, #session/<id>, /review, view=sessions), which
  // parseUrl has already sent to where they land (nav-legacy.js); a gate they name is opened once the work
  // document says where it is.
  const legacy = legacyNav(location, multiBoard);
  Object.assign(nav, { watch: null }, parseUrl(location));
  BASE = multiBoard && nav.board && nav.board !== 'all' ? `/b/${nav.board}` : '';
  pendingGate = legacy?.pendingGate || null;
  // 「すべて」 has no task panel in its address (parseUrl drops `task` there), so the link opens that
  // board's list as it is.
  const taskLinked = !!deepTaskId && nav.board !== 'all';
  if (taskLinked) {
    nav.view = 'agent';
    nav.task = deepTaskId;
    nav.pane = (tabs => Object.hasOwn(tabs, deepTask[2]) ? tabs[deepTask[2]] : 'detail')({ overview: 'detail', review: 'review', check: 'check', history: 'history' });
  }
  // The address in its own spelling, so a go() to the same screen does not push a twin.
  history.replaceState(null, '', urlOf() + (legacy || taskLinked ? '' : location.hash));
  // The page's sections are shown or hidden by the first `setView`; the address has the say on
  // which view that is, so it is not allowed to rewrite it.
  navApplying = true;
  setView('board');
  navApplying = false;
  // Draws the screen the address names and starts its first poll.
  applyNav(true);
  motionBooted = true;
  updateNotifyButton();
  applyReviewsPref(false);
  // The server holds no clock, so the page carries one: it asks, nothing pushes.
  // While hidden, the 2-second poll pauses and the 10-second tick keeps only what can ring a
  // notification (poll-pace.js); showing the page again reads once right away.
  function slowTick() {
    const hidden = document.hidden;
    const reads = pollSlowReads(hidden, view, multiBoard);
    if (reads.boards) refreshBoards();
    if (reads.others) refreshOthers();
    // Skip todoPoll while hidden because the TODO badge is not drawn for a hidden page.
    if (reads.work) {
      if (hidden) refreshWork();
      else refreshWork().then(todoPoll);
    }
    if (reads.state) refresh();
  }
  setInterval(() => { if (pollFastRuns(document.hidden)) refresh(); }, POLL_FAST_MS);
  // The sidebar's count of what is new is the work document's, so the views that do not poll it ask now and then.
  refreshOthers();
  refreshWork().then(todoPoll);
  setInterval(slowTick, POLL_SLOW_MS);
  // Not forced: a forced read redraws the page even when nothing changed. The watch list, which stops while
  // hidden, is read here too.
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) return;
    refresh();
    slowTick();
    if (watchOn()) watchPoll();
  });
}

// Same-document navigation to `#token=...` (for example pasting the tokenized URL into a tab
// already showing the auth gate) only fires `hashchange` instead of reloading the page.
window.addEventListener('hashchange', async () => {
  const incoming = extractUrlToken(location);
  const incomingName = extractUrlAppName({
    search: incoming.cleanSearch,
    hash: incoming.remainingHash,
  });
  if (incoming.source !== 'hash' && incomingName.source !== 'hash') return;
  try {
    history.replaceState(null, '', location.pathname + incomingName.cleanSearch + incomingName.remainingHash);
  } catch {}
  if (!incoming.token) return;
  const epoch = ++authEpoch;
  clearTimeout(urlTokenRetryTimer);
  if (authBlocked) {
    const res = await probeBoardsWith(incoming.token);
    if (epoch !== authEpoch) return;
    if (res === 'ok' || res === 'single') {
      TOKEN = incoming.token;
      adoptUrlAppName(incomingName.name);
      if (writeStoredToken(incoming.token)) {
        location.reload();
      } else {
        clearAuthGate();
        boot(incoming.token);
      }
    } else if (res === 'unauthorized') {
      TOKEN = readStoredToken() || '';
      showAuthGate('invalid');
    }
    return;
  }
  const res = await probeBoardsWith(incoming.token);
  if (epoch !== authEpoch) return;
  if (res === 'ok' || res === 'single') {
    TOKEN = incoming.token;
    writeStoredToken(incoming.token);
    adoptUrlAppName(incomingName.name);
  }
});
if ('serviceWorker' in navigator && !isAppShell()) {
  navigator.serviceWorker.register('/sw.js', { scope: '/' }).catch(() => {});
}
boot();
