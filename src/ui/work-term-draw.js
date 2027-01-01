/* ── いまの仕事: drawing the middle terminal ──
   The terminal slot, the board's sidebar and the drawing of what is selected (`renderWorkTerm`). It calls `wk` as it loads, so it
   is loaded after my-work.js. */

/* The middle terminal: a second slot beside the panel's. It connects through the
   board that was selected, since `state` is that board's. */
const workTerm = { host: () => wk('wk-term-host'), redraw: () => renderWorkTerm(), base: () => BASE,
  taskId: null, sessionId: null, term: null, ended: null, reconnect: false, board: null,
  // A redraw, a poll or a move with the arrow keys must not take the keyboard from the list. The exceptions go through `focusFor`, which
  // names the session (`board/session id`, as syncTermSlot's subject) whose terminal takes the keyboard when it is ready, once: a move by
  // the keyboard (shortcuts.js) that came from this terminal, and a row chosen with a click or Enter (workChooseRow).
  focus: false, focusFor: null,
  // Asked just before that focus is given: not over a dialog, nor from a text field or a menu the person moved to meanwhile.
  mayFocus: () => workTermMayTakeFocus(),
  // A Markdown path clicked in this terminal (with the platform's modifier) opens in the viewer panel of the strip. Where the strip is not there (a
  // narrow window, the terminal beside the board) there is nowhere to open it, and the person is told so rather than left with a click that did nothing.
  onMarkdownPath: file => {
    if (sideToolsOn()) return mvOpenFile(file);
    note('Markdown を開けません', true, '右端のツール列が出ていません。ウィンドウを広げるか、「いまの仕事」の一覧から開いてください');
  } };

/* Whether the middle terminal may take the keyboard now: nothing holds it (the terminal that had it was disposed), or the list's row
   that was chosen, or a terminal. A dialog open over the page, a menu or a text field (the questions' comment box) keep it. */
function workTermMayTakeFocus(active = document.activeElement, dialogOpen = dialogStack.isOpen(), coarse = typeof isCoarsePointer === 'function' && isCoarsePointer()) {
  if (dialogOpen || coarse) return false;
  return !active || active === document.body
    || !!active.closest?.('.adj-terminal, #wk-list .wk-row[data-wk], #wk-list [data-wk-hub]');
}

/* ── the middle terminal ── */

/* The work view's terminal also stands beside the board, on a resident server: pressing a card (or a hub's terminal button) selects a
   task, a hub or a session with `pane=term`, and the board's own view then shows #work-view as a sidebar instead of the task panel.
   Everything the work view draws for its middle (the heading, the questions over the terminal, the floating buttons) is drawn there
   by the same code, from `nav.board` + `nav.task` and the work document. */
const boardSideRef = ref => isTaskRef(ref) || isHubRef(ref) || isSessRef(ref);
const boardSideOn = () => multiBoard && view === 'board' && nav.pane === 'term' && !!nav.board && nav.board !== 'all'
  && !!nav.task && boardSideRef(nav.task);
/* Whether the middle terminal is on screen: in the work view, or beside the board. */
const workTermOn = () => view === 'work' || boardSideOn();
/* The view a move made from the middle terminal stays in: the board's, when the terminal is the board's sidebar. */
const workNavView = () => boardSideOn() ? (nav.view === 'watch' ? 'watch' : 'agent') : 'work';
/* Whether the sidebar was shown at the last sync. */
let boardSideShown = false;

/* Shows #work-view beside the board while the sidebar is on, and takes the terminal down when it goes (to the work view, which draws
   it itself, it is left to that view). Called when the screen is set (setView) and when the panel is drawn (renderTaskPanel), the two
   places the address's selection is read. */
function syncBoardSide() {
  const on = boardSideOn();
  const workView = wk('work-view');
  if (workView) workView.style.display = view === 'work' || on ? 'grid' : 'none';
  document.body.classList.toggle('board-side', on);
  // 見張り's panel of a left issue is the same place: the card's terminal takes it.
  if (on) watchItemYield();
  // The tool window strip belongs to 「いまの仕事」: its open panel is told `hide`, not animated, when the view is left or the board's own
  // sidebar comes, and the saved panel opens again when the view is back (after #work-view is shown, which its width is measured on).
  sideToolsSync();
  if (on === boardSideShown) return;
  boardSideShown = on;
  // The heading and the questions are the document's: a fresh one when the sidebar opens.
  if (on) {
    // The board narrows under the sidebar: the card or row that was pressed is brought back into view once it has.
    requestAnimationFrame(() => document.querySelector('#board-agent .card.selected, #board-list .list-row.selected')?.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
    return void refreshWork(true);
  }
  // The own-read dialog belongs to the sidebar's task: it does not outlive the sidebar (`workLeave` does the same for the work view).
  closeOwnReadDialog();
  if (view !== 'work') {
    if (typeof clearPersonaChat === 'function') clearPersonaChat();
    disposeTermSlot(workTerm);
    workTerm.board = null;
  }
}

const workTermPart = {};
function setWorkTermPart(name, el, html) {
  if (!el || workTermPart[name] === html) return;
  workTermPart[name] = html;
  el.innerHTML = html;
}

/* The selection the heading was last drawn for. */
let workHeadFor = null;
/* Hold a heading redraw while a pointer is pressed on a hand-over button so a poll cannot replace it between pointerdown and click. */
let workHeadHeld = false;
let workHeadDirty = false;
/* The `${panelSlug()}/${nav.task}` key active when the pointer went down on a hand-over button, so a held press cannot act on another hub. */
let workHeadPressFor = null;
wk('wk-term-head')?.addEventListener('pointerdown', e => {
  if (e.target.closest?.('[data-wk-term-act="hand-over"], [data-wk-term-act="hand-over-cancel"]')) {
    workHeadHeld = true;
    workHeadPressFor = `${panelSlug()}/${nav.task}`;
  }
});
const releaseWorkHeadPress = () => {
  if (!workHeadHeld) return;
  workHeadHeld = false;
  // Let the browser dispatch `click` on the intact button before clearing the recorded key or flushing any deferred redraw.
  setTimeout(() => {
    if (!workHeadHeld) workHeadPressFor = null;
    if (!workHeadHeld && workHeadDirty) {
      workHeadDirty = false;
      renderWorkTerm();
    }
  }, 0);
};
document.addEventListener('pointerup', releaseWorkHeadPress);
document.addEventListener('pointercancel', releaseWorkHeadPress);
window.addEventListener('blur', releaseWorkHeadPress);

const HAND_OVER_FOCUS_CHAIN = {
  'hand-over': ['[data-wk-term-act="hand-over"]', '[data-wk-term-act="hand-over-cancel"]', '[data-wk-term-act="hubinfo"]'],
  'hand-over-cancel': ['[data-wk-term-act="hand-over-cancel"]', '[data-wk-term-act="hand-over"]', '[data-wk-term-act="hubinfo"]'],
};
function focusFirstEnabled(root, selectors) {
  for (const sel of selectors) {
    const el = root?.querySelector(`${sel}:not(:disabled)`);
    if (el) { el.focus({ preventScroll: true }); return true; }
  }
  return false;
}

/* The terminal of what is selected, in the middle. A session of the board that was selected is the page's
   own (its actions and its socket are that board's); one that board does not list is shown without them. */
function renderWorkTerm() {
  withPanelState(drawWorkTerm);
}

function drawWorkTerm() {
  if (!workTermOn()) {
    if (typeof clearPersonaChat === 'function') clearPersonaChat();
    return void sideToolsSync();
  }
  const review = nav.list === 'review';
  // While the detail pane is sliding back to the list on a phone, keep the viewed detail mounted until the slide ends.
  if (!nav.task && typeof narrowSlideHoldingEmpty === 'function' && narrowSlideHoldingEmpty()) return;
  // Review requests off for the selected organisation, or for the PR's: the middle says so.
  const offBy = review ? othersHiddenBy(isPrRef(nav.task) ? prIdOfRef(nav.task) : null) : undefined;
  const hiddenReview = offBy !== undefined;
  // With nothing selected the middle is the empty state in the place of the terminal and the read-through.
  const empty = !nav.task || hiddenReview;
  wk('wk-term').classList.toggle('wk-mid-empty-on', empty);
  setWorkTermPart('empty', wk('wk-mid-empty'), !empty ? '' : hiddenReview ? othersHiddenFor(offBy) : review ? reviewMiddleEmptyHtml(reviewMiddleKind(others.doc && { ...others.doc, records: othersInOrg() }, others.error, othersSkipped(others.doc?.lastSync, currentOrg())), others.error || '') : WORK_MIDDLE_EMPTY_HTML);
  wk('wk-mid-empty').hidden = !empty;
  // No session's terminal stays in the middle under the review list.
  if (empty && review) { disposeTermSlot(workTerm); workTerm.board = null; }
  if (hiddenReview) {
    if (typeof clearPersonaChat === 'function') clearPersonaChat();
    sideToolsSync(sideSelOf(null));
    return;
  }
  // From the address, not `selectedTaskId`, which lags while the PR's record is still on its way (pr-panel.js).
  // A review request's middle is its read-through, with tabs of its own (pr-panel.js).
  if (isPrRef(nav.task)) {
    setWorkTermPart('ask', wk('wk-term-ask'), '');
    setWorkTermPart('fabs', wk('wk-term-fabs'), '');
    clearPersonaTalk();
    clearPersonaChat();
    setWorkTermPart('askStatus', wk('wk-term-ask-status'), '');
    sideToolsSync(sideSelOf(null));
    return renderPrRead(othersById(prIdOfRef(nav.task)));
  }
  const sel = workSelected();
  // A worktree with no process (the hub's 「動いていない worktree」) is no row of the list, but the board lists it.
  const free = !sel && isSessRef(nav.task) ? sessOfRef(nav.task) : null;
  const ds = sel?.session || null;
  const own = ds ? (stateNow().sessions || []).find(x => x.id === ds.id) || null : free;
  const s = own || ds;
  const task = isTaskRef(nav.task) ? taskById(nav.task) || null : null;
  // The hub of a hub's row, or of a parent's: its status and its detail dialog are the heading's, and its terminal is the middle.
  const hub = ds?.kind === 'hub' ? (stateNow().hubs || []).find(h => h.id === ds.id) || null : null;
  const { revealed } = taskReadFollow(task);
  // The ⋯ menu stays open, with the keyboard where it was, when the heading of the same selection is drawn again under it (a poll
  // changes the state word); another selection's heading starts with it shut.
  const moreMenu = wk('wk-term-head').querySelector('.wk-more-menu');
  const headFor = `${panelSlug()}/${nav.task}`;
  const moreOpen = !!moreMenu && !moreMenu.hidden && workHeadFor === headFor;
  workHeadFor = headFor;
  const moreFocusEl = moreOpen ? document.activeElement?.closest?.('#wk-term-head .wk-more-menu button') : null;
  const moreFocus = moreFocusEl?.dataset.wkMoreAct || null;
  const moreFocusAct = moreFocusEl?.dataset.wkTermAct || null;
  const moreFocusSels = !moreFocusEl || moreFocus ? null
    : moreFocusAct ? (HAND_OVER_FOCUS_CHAIN[moreFocusAct] || [`[data-wk-term-act="${CSS.escape(moreFocusAct)}"]`])
    : moreFocusEl.dataset.ownRead != null ? ['[data-own-read]'] : null;
  // Drawing the heading again replaces its buttons: the keyboard on one of them (an act, 「下読み」, the ⋯ button, 「ターミナル」 / 「チャット」) is put back on the
  // same button of the new heading, if it has one. (A choice in the ⋯ menu is put back below.)
  const held = document.activeElement?.closest?.('#wk-term-head button');
  const heldInMore = !!held?.closest?.('.wk-more-menu');
  const heldAct = !held || heldInMore ? null : held.dataset.wkTermAct || null;
  const heldSels = !held || heldInMore ? null
    : heldAct ? (HAND_OVER_FOCUS_CHAIN[heldAct] || [`[data-wk-term-act="${CSS.escape(heldAct)}"]`])
    : held.dataset.ownRead != null ? ['[data-own-read]'] : held.dataset.wkMore != null ? ['[data-wk-more]'] : held.dataset.pcView != null ? ['[data-pc-view]'] : held.dataset.wkBack != null ? ['[data-wk-back]'] : null;
  const drawHead = () => {
    const html = workTermHeadHtml(sel, free, own, hub, task);
    if (workHeadHeld && workHeadPressFor === headFor) {
      if (workTermPart.head !== html) workHeadDirty = true;
      return;
    }
    workHeadDirty = false;
    setWorkTermPart('head', wk('wk-term-head'), html);
  };
  const chatMode = () => (typeof personaChatHeadMode === 'function' ? personaChatHeadMode() : '');
  const chatAtHead = chatMode();
  const restoreHeld = () => {
    if (heldSels && !held.isConnected && !wk('wk-term-head').contains(document.activeElement)) {
      const menu = isNarrowViewport() ? wk('wk-term-head').querySelector('.wk-more-menu') : null;
      const root = menu && !menu.hidden ? menu : wk('wk-term-head');
      if (!focusFirstEnabled(root, heldSels) && root !== wk('wk-term-head')) focusFirstEnabled(wk('wk-term-head'), heldSels);
    }
  };
  drawHead();
  restoreHeld();
  // The strip's panels are told the selection: the open one draws it, and a hidden one keeps its count.
  sideToolsSync(sideSelOf(task, ds || free));
  if (moreOpen && typeof openWorkMore === 'function' && wk('wk-term-head').querySelector('.wk-more-menu')?.hidden) {
    openWorkMore({ focus: false });
    if (moreFocus) wk('wk-term-head').querySelector(`[data-wk-more-act="${CSS.escape(moreFocus)}"]:not(:disabled)`)?.focus();
    else if (moreFocusSels) focusFirstEnabled(wk('wk-term-head').querySelector('.wk-more-menu'), moreFocusSels);
  }
  // Session ids are the board's own (every repository has a `hub`): a socket is not carried to another board.
  if (workTerm.board !== nav.board) disposeTermSlot(workTerm);
  workTerm.board = nav.board;
  syncTermSlot(workTerm, `${nav.board}/${s?.id || ''}`, own, own ? 'term' : 'none');
  const ph = wk('wk-term-ph');
  const hubUp = !!hub && hubSessionOf(hub).present;
  const hubStarting = !!hub && !hubUp && (hubStartingNow(hub) || workHubStartPending(hub));
  const stopped = workStoppedHubShown({ isHub: !!hub, present: hubUp, starting: hubStarting });
  // A hub on its way up has a dead terminal behind, if one was mounted: covered, rather than shown dead.
  const coming = hubStarting;
  // The connection ended: the placeholder covers the dead screen. Over a session that is still ready it offers the reconnect; over one
  // that stopped it says so, with 「再開」 where that is possible.
  const closed = !!workTerm.term && workTerm.ended != null;
  const again = closed && !!own && boardTerminalReady(own);
  ph.hidden = !!workTerm.term && !stopped && !coming && !closed;
  const loaded = stateNow().now != null;
  const text = coming ? '<div class="tp-muted">起動しています…</div>' : again ? workReconnectHtml() : workTerm.term && !closed ? ''
    : !nav.task || nav.board === 'all' ? ''
      : !work.doc ? '<div class="tp-muted">読み込み中…</div>'
      : free ? workPlaceholderHtml(free)
      : !sel ? '<div class="tp-muted">選んだ仕事は、いまの一覧にありません</div>'
        : !ds ? `<div class="tp-muted">${sel.parent ? 'この親 Issue を動かしている hub のセッションが見つかりません' : 'この仕事にはセッションがありません'}</div>`
          : !loaded ? '<div class="tp-muted">接続しています…</div>'
            : !own ? '<div class="tp-muted">このボードにはこのセッションが見えないため、ターミナルを開けません</div>'
              : workPlaceholderHtml(own);
  setWorkTermPart('ph', ph, stopped ? workHubStoppedBlock(hub) : text);
  renderWorkTermOverlays({ sel, own, task, hub, stopped });
  // The overlays open or close the chat view, or make it available (a selection that opens it, a session that went away): the
  // heading's switch between the terminal and the chat follows.
  if (chatMode() !== chatAtHead) {
    drawHead();
    restoreHeld();
  }
  // Sized while it was hidden, which a terminal skips: asked again now that it has a size.
  if (revealed) workTerm.term?.fit();
  ownReadDialogFollow();
  workTermDialogsFollow();
  work.termMeta = {
    navKey: `${nav.board}/${nav.task}`,
    stateLoaded: loaded,
    hasRow: Boolean(sel),
    hasSession: Boolean(ds),
    sessionPresent: Boolean(s?.present),
    hasOwn: Boolean(own),
    termMounted: Boolean(workTerm.term && !closed),
    chatPossible: typeof personaChatCouldOpen === 'function' ? personaChatCouldOpen(sel, hub ? hubSessionOf(hub) : own) : false,
  };
  if (typeof workCheckVisibleSeen === 'function') workCheckVisibleSeen();
}

/* The buttons over the middle terminal's placeholder: 再接続, 再開, and a stopped hub's own. Heard on the pane. */
function onWorkTermPaneClick(e) {
  const b = e.target.closest('[data-sess-act], [data-tp-reconnect]');
  if (!b || b.disabled) return;
  const sel = workSelected();
  const id = sel?.session?.id || (isSessRef(nav.task) ? sessIdOfRef(nav.task) : null);
  // A stopped hub may have no session in the state: it is only as alive as its record says (`hubSessionOf`).
  const hub = sel?.session?.kind === 'hub' ? (stateNow().hubs || []).find(x => x.id === id) : null;
  const s = id ? (stateNow().sessions || []).find(x => x.id === id) || (hub ? hubSessionOf(hub) : null) : null;
  if (!s) return;
  if (b.dataset.tpReconnect != null) {
    workTerm.reconnect = true;
    return renderWorkTerm();
  }
  // A session resumed or started from here is connected to once its window exists (syncTermSlot).
  if (b.dataset.sessAct === 'hub-start' && hub) return workStartHub(hub);
  if (['resume', 'checkpoint-start'].includes(b.dataset.sessAct) || b.dataset.sessAct === 'hub-start') workTerm.reconnect = true;
  runSessionAction(b.dataset.sessAct, s);
}
wk('wk-term-pane').addEventListener('click', e => withPanelState(() => onWorkTermPaneClick(e)));

/* 「ターミナルで話す」: the middle terminal takes the keyboard now. The other ways in go through `workTerm.focusFor` (a row chosen in the
   list, workChooseRow; a keyboard move from the terminal, shortcuts.js; an organisation switched from the terminal, workSelectFirst). */
function focusWorkTerm() {
  // The chat in its place hides it: closing that goes to the terminal, with the keyboard.
  if (typeof personaChatHeadMode === 'function' && personaChatHeadMode() === 'chat') return void personaChatClose();
  if (workTerm.term) workTerm.term.focus();
  else note('ターミナルは開いていません', true, '左の一覧から、セッションのある仕事を選んでください');
}
