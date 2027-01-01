/* ── Where the page is: one board, every board, or the work under way ────────────────────────
   Navigation state lives in the address, so back/forward and a pasted link land on the same
   screen without a reload; what is only a preference (layout, folded repositories) does not.
     /b/<slug>/?task=<id>&pane=term                        one board; pane is detail (the default),
                                                           term, review, check or history. On the resident server
                                                           term is the terminal beside the board (boardSideOn)
     /b/<slug>/?task=hub:<id>&pane=term                    one board, a hub in the panel
     /b/<slug>/?task=session:<id>                          one board, a session with no task in the panel
     /b/<slug>/?task=gate:<slug>/<id>                      one board, a gate in the panel (`gate:<id>` on a board
                                                           served alone)
     /                                                     いまの仕事, every board (the view DEFAULT_MULTI_VIEW names)
     /?view=agent                                          すべて, every board
     /?view=todo                                           TODO, every board: what waits on you, and the question selected
     /?view=work                                           いまの仕事, every board; nothing selected, so the
                                                           middle is the empty state
     /b/<slug>/?view=work&task=<ref>&pane=detail           いまの仕事 with a row selected: the board of
                                                           the row's task, hub or parent (<ref> may also
                                                           be parent:<key>)
     /?view=review                                         レビュー, every board; nothing selected, so the
                                                           middle is the empty state
     /?view=review&task=pr:<owner/repo#N>&pane=detail      レビュー with a PR waiting on your review in the
                                                           middle (one view, pane=detail: the read-through with its annotated diff; an older pane=diff or pane=drafts lands on it), its reader on the right
                                                           (/?view=work&task=pr:... from older links lands on the same)
   /?view=watch                                          見張り, no watch chosen
     /b/<slug>/?view=watch&watch=<owner/repo>              見張り with a watch chosen: the board is the watch's (its tasks, the sidebar and the
                                                           detail work as on the board); task and pane as on a board
   /b/<slug>/?view=work&task=<id>&pane=ai                 an older link to a task's AI 下読み (pane: ai, or ai-drafts): the task opens
                                                           in いまの仕事 and its AI 下読み dialog opens over it
   A board served on its own has no list of boards, so it is `board: null` at `/`. Every
   The token is stored in localStorage and sent as a header, so internal links keep clean URLs. The addresses of the セッション
   tab and of 要対応, which are gone, are sent on by nav-legacy.js. */
/* The task panel's tabs, as `pane=` names them; anything else is 詳細 (タスクサマリ). */
const PANES = ['detail', 'term', 'review', 'check', 'history'];
const nav = { board: null, view: 'agent', list: 'task', task: null, pane: 'detail', watch: null };
let boards = [];                 // /api/boards: the sidebar's rows
let boardsLoaded = false;        // the list has been read at least once: an empty `boards` before that is not "no boards"
let multiBoard = /^\/b\//.test(location.pathname);   // the resident server: more than one board
let pendingOwnRead = null;       // '<board>/<task id>' of an older AI 下読み link: its dialog opens once the task is drawn (task-read-view.js)
let navEpoch = 0;                // bumped on a board switch, so a late answer for the old one is dropped
let navApplying = false;
let pendingTask = null;          // opened once the board's first state is in
let pendingGate = null;          // `<board>/<gate>` of an old link, opened once the work document is in (my-work.js)
let boardJob = null;             // { slug, fn }: run once that board has loaded
const boardStates = {};          // 「すべて」: each board's last state, by slug
const baseOf = x => x?._base || BASE;

/* A card in the page's hubTasks with that id and optionally owner slug, or null. */
const hubTaskOf = (id, slug = null) => (state.hubTasks || []).find(t => t.id === id && (!slug || t.ownerHub?.slug === slug)) || null;

/* The owner hub chosen when a card was pressed, kept across the move to it. */
let panelOwnerPick = null; // { id, slug }

/* On a resident server showing a real board in the board view, the owner slug for a hub task not listed in the
   page's own tasks; null when the task is this board's or no hub owns it. */
function panelOwnerSlug(ref) {
  if (!multiBoard || !nav.board || nav.board === 'all' || nav.view !== 'agent' || !isTaskRef(ref)) return null;
  // The hub of the card that was pressed. While it is picked, another hub's card of the same id never stands in for it.
  if (panelOwnerPick?.id === ref) {
    if (!hubTaskOf(ref, panelOwnerPick.slug)) return null;
    return panelOwnerPick.slug === nav.board ? null : panelOwnerPick.slug;
  }
  if ((state.tasks || []).some(t => t.id === ref)) return null;
  const card = hubTaskOf(ref);
  const slug = card?.ownerHub?.slug;
  if (!slug || slug === nav.board) return null;
  return slug;
}

/* The state of the other board whose task or detail dialog is currently open beside this one. */
const panelOther = { slug: null, asked: null, data: null, json: '', epoch: 0 };
let panelOtherBusy = false;
let panelOtherFailed = false;

/* The slug whose state is needed now: the owner of the selected task, else the open detail dialog's. */
function panelOtherSlug() {
  const s = panelOwnerSlug(nav.task);
  if (s) return s;
  if (typeof taskDetailOwnerSlug === 'function') {
    const td = taskDetailOwnerSlug();
    if (td) return td;
  }
  return null;
}

/* The board the selected task belongs to, falling back to the page's board. */
const panelSlug = () => panelOwnerSlug(nav.task) || nav.board;

/* Fetch the owner hub's /api/state when a card of another board is open, and redraw when it changed. */
async function refreshPanelOther(force = false) {
  const slug = panelOtherSlug();
  if (!slug) {
    panelOther.slug = null;
    panelOther.asked = null;
    panelOther.data = null;
    panelOther.json = '';
    panelOtherFailed = false;
    panelOtherBusy = false;
    return;
  }
  // The board last asked, not the last answered: until its first answer is in, a poll must not drop the request on its way.
  const slugChanged = slug !== panelOther.asked;
  if (!force && !slugChanged && panelOtherBusy) return;
  panelOther.asked = slug;
  panelOther.epoch++;
  const epoch = panelOther.epoch;
  panelOtherBusy = true;
  const nEpoch = navEpoch;
  try {
    const next = await boardApi('/b/' + slug, '/api/state');
    if (epoch !== panelOther.epoch || nEpoch !== navEpoch || panelOtherSlug() !== slug) return;
    panelOtherFailed = false;
    const isAnswered = g => (typeof answeredGates !== 'undefined' && answeredGates) ? answeredGates.has(typeof gateKey === 'function' ? gateKey({ ...g, _slug: slug }) : `${slug}/${g.id}`) : false;
    if ((next.gates || []).some(isAnswered)) {
      next.gates = next.gates.filter(g => !isAnswered(g));
    }
    const { now, rateLimits, ...rest } = next;
    const nextJson = JSON.stringify(rest);
    const changed = nextJson !== panelOther.json;
    if (!changed && !force) return;
    panelOther.slug = slug;
    panelOther.data = next;
    panelOther.json = nextJson;
    if (typeof renderTaskPanel === 'function') renderTaskPanel();
    if (typeof taskDetailFollow === 'function') taskDetailFollow();
  } catch (e) {
    if (epoch !== panelOther.epoch || nEpoch !== navEpoch) return;
    if (!panelOtherFailed) {
      panelOtherFailed = true;
      if (typeof note === 'function') note(`状態を取得できませんでした: ${e.message}`, true);
    }
  } finally {
    if (panelOther.epoch === epoch) panelOtherBusy = false;
  }
}

let panelStateMemo = { state: null, otherData: null, slug: null, task: null, owner: null, result: null };

/* The state the panel, the terminal beside the board and the detail dialog draw from: the page's own, with the owner
   hub's tasks, gates and waits added, tagged with their board. The page's own tasks stay in it, so a task panel of this
   board that is open while a hub card's detail is (or the other way round) is not taken for gone; the other hubs' cards
   are added too, as the last copy the page has of them, and so is this hub's card until its state is in. */
function panelState() {
  const slug = panelOtherSlug();
  if (!slug) return state;
  const owner = panelOwnerSlug(nav.task);
  if (panelStateMemo.state === state && panelStateMemo.otherData === panelOther.data && panelStateMemo.slug === slug && panelStateMemo.task === nav.task
    && panelStateMemo.owner === owner) {
    return panelStateMemo.result;
  }
  const tag = (list, s) => (list || []).map(x => ({ ...x, _slug: s, _base: '/b/' + s }));
  const data = panelOther.data && panelOther.slug === slug ? panelOther.data : null;
  const dropOtherDup = data && panelOwnerSlug(nav.task) === slug && !(data.tasks || []).some(t => t.id === nav.task);
  const cards = (state.hubTasks || []).filter(t => {
    if (!t.ownerHub?.slug) return false;
    if (data && t.ownerHub.slug === slug) return false;
    if (dropOtherDup && t.id === nav.task && t.ownerHub.slug !== slug) return false;
    return true;
  }).map(t => ({ ...t, _slug: t.ownerHub.slug, _base: '/b/' + t.ownerHub.slug }))
    // Ids are unique only per hub: this hub's card is found before another hub's of the same id.
    .sort((x, y) => (y._slug === slug) - (x._slug === slug));
  const hubTasks = data ? tag(data.tasks, slug) : cards.filter(c => c._slug === slug);
  const otherCards = cards.filter(c => c._slug !== slug);
  const ownTasks = state.tasks || [];
  const tasks = panelOwnerSlug(nav.task)
    ? [...hubTasks, ...ownTasks, ...otherCards]
    : [...ownTasks, ...hubTasks, ...otherCards];
  const result = {
    ...state,
    tasks,
    gates: [...(state.gates || []), ...(data ? tag(data.gates, slug) : [])],
    waits: [...(state.waits || []), ...(data ? tag(data.waits, slug) : [])],
  };
  panelStateMemo = { state, otherData: panelOther.data, slug, task: nav.task, owner, result };
  return result;
}

/* Run `fn` inside the owner hub's state when viewing a task of another board, else in the page's. */
function withPanelState(fn) {
  return panelOtherSlug() ? withViewState(panelState(), fn) : fn();
}
/* 「すべて」 is the merged board. The work view has no board of its own while nothing is selected, and
   reads its own document instead (my-work.js): it is not 「すべて」, whatever `nav.board` says. */
const scopeAll = () => multiBoard && nav.board === 'all' && nav.view !== 'work' && nav.view !== 'watch';
/* No board is chosen: 「すべて」, or the work view with nothing selected. What would be sent to a board is asked for one. */
const noBoard = () => multiBoard && (!nav.board || nav.board === 'all');
/* The view `/` opens on a server that serves several boards. A constant so that one change moves it. */
const DEFAULT_MULTI_VIEW = 'work';

function parseUrl(loc = location) {
  const q = new URLSearchParams(loc.search);
  const task = q.get('task');
  const p = q.get('pane');
  // A PR has its own tabs; any other task has the board's.
  const out = { board: null, view: 'agent', list: 'task', task, pane: PANES.includes(p) || (isPrRef(task) && PR_PANES.includes(p)) ? p : 'detail' };
  const m = /^\/b\/([^/]+)/.exec(loc.pathname);
  out.board = m ? m[1] : multiBoard ? 'all' : null;
  // `/` on a server with several boards opens the view its constant names; a board's own address, the one before.
  if (multiBoard && out.board === 'all') out.view = DEFAULT_MULTI_VIEW;
  const v = q.get('view');
  // `/` on a resident server is the work view, so 「すべて」 has to be asked for by name. The human board is gone: its old address opens the board.
  if (v === 'human' || v === 'agent') out.view = 'agent';
  // The work view reads every board of a resident server: a board served alone has none.
  if (v === 'work' && multiBoard) out.view = 'work';
  // 「レビュー」 is the work view on a resident server with list: 'review' and board: 'all'.
  if (v === 'review' && multiBoard) { out.view = 'work'; out.list = 'review'; out.board = 'all'; }
  // The TODO reads every board too, and is on none of them.
  if (v === 'todo' && multiBoard) { out.view = 'todo'; out.board = 'all'; }
  // 「見張り」: the board of the watch chosen (or 「すべて」 for none), and the watch as `owner/repo`.
  if (v === 'watch' && multiBoard) {
    out.view = 'watch';
    out.watch = out.board && out.board !== 'all' ? watchRefOf(q.get('watch')) : null;
    if (!out.watch) out.board = 'all';
  }
  // The addresses of the セッション tab and of 要対応, which are gone, land where nav-legacy.js says.
  const legacy = legacyNav(loc, multiBoard);
  if (legacy) Object.assign(out, legacy.nav);
  // With view=review, a task that is not a PR ref is dropped.
  if (v === 'review' && !isPrRef(out.task)) out.task = null;
  // The task panel opens on a board of its own; 「すべて」 switches to the card's board first.
  // A PR waiting on your review belongs to no board: its address stays on 「すべて」, in the work view.
  if (out.board === 'all' && !(out.view === 'work' && isPrRef(out.task))) out.task = null;
  // And it is kept nowhere else: another view, or a board's own address (a board served alone never reads the records), has no panel for it.
  if (isPrRef(out.task) && (out.view !== 'work' || out.board !== 'all')) out.task = null;
  // An older link to a task's AI 下読み opens the task, and the dialog of its read-through once the task is drawn (pendingOwnRead).
  if (/^ai(-drafts)?$/.test(p) && out.view === 'work' && isTaskRef(out.task)) pendingOwnRead = `${out.board}/${out.task}`;
  // A PR address (with view=work as older links have it, or view=review) is list: 'review'. Everything else is list: 'task'.
  if (out.view !== 'work') out.list = 'task';
  else if (isPrRef(out.task)) out.list = 'review';
  return out;
}

function urlOf(n = nav) {
  const path = n.board && n.board !== 'all' ? `/b/${n.board}/` : '/';
  const params = [];
  if (n.view === 'work') params.push(n.list === 'review' ? 'view=review' : 'view=work');
  else if (n.view === 'todo') params.push(`view=${n.view}`);
  else if (n.view === 'watch') {
    params.push('view=watch');
    if (n.watch) params.push(`watch=${encodeURIComponent(n.watch).replace(/%2F/g, '/')}`);
  }
  // 「すべて」 is what `/` no longer opens.
  else if (n.view === 'agent' && multiBoard && path === '/') params.push('view=agent');
  if (n.task) params.push(`task=${encodeURIComponent(n.task)}`);
  if (n.task && n.pane !== 'detail') params.push(`pane=${n.pane}`);
  return params.length ? `${path}?${params.join('&')}` : path;
}

/* A change of address that is not a move: the card being looked at, the gate being read. */
function setNav(patch) {
  Object.assign(nav, patch);
  // A sheet of the bottom rail that is open keeps its entry (sheet.js).
  history.replaceState(typeof sheetMarks === 'function' ? sheetMarks(history.state) : null, '', urlOf());
}

const sameNav = (a, b) => a.board === b.board && a.view === b.view && a.list === b.list && a.task === b.task && a.pane === b.pane && (a.watch || null) === (b.watch || null);

/* Everything that pointed into the board being left. */
function switchBoard() {
  navEpoch++;
  BASE = multiBoard && nav.board && nav.board !== 'all' ? `/b/${nav.board}` : '';
  lastStateJson = '';
  lastMinute = null;
  if (!multiBoard) seenGateIds = null;
  panelOther.slug = null;
  panelOther.asked = null;
  panelOther.data = null;
  panelOther.json = '';
  panelOther.epoch++;
  panelOtherBusy = false;
  panelOtherFailed = false;
  panelOwnerPick = null;
  // Each view forgets what it kept for the board being left.
  resetViews();
  boardJob = null;
  // 「すべて」 shows what it last read while the new round is on its way.
  allRound = false;
  state = scopeAll() && Object.keys(boardStates).length ? mergeStates(readBoards(), Math.floor(Date.now() / 1000)) : emptyState();
  boardMotionCached();
}

/* From 「レビュー」 to 「いまの仕事」 with nothing selected: the view did not change, so `setView` does not bring back the session
   selected last; it is asked for here, as arriving from another view asks for it (not on phone-width windows, which start on the list). */
function backToWorkList(prev) {
  if (prev.view === 'work' && prev.list === 'review' && nav.view === 'work' && nav.list === 'task' && !nav.task && !isNarrowViewport()) work.restore = true;
}

/* Returns from a selected session, PR or TODO card to its list on phone-width windows, reusing the history entry when we pushed one. */
function mobileBackToList() {
  if (typeof recordNarrowLast === 'function') recordNarrowLast();
  if (view === 'todo') {
    if (history.state?.adjTodoDetail) return void history.back();
    if (typeof todo !== 'undefined') todo.narrowOpen = false;
    syncNarrowPane();
    return;
  }
  if (view === 'work') {
    if (history.state?.adjFromList) return void history.back();
    go({ board: 'all', view: 'work', list: nav.list, task: null, pane: 'detail' });
  }
}

/* From the work view to 「すべて」: the board did not change, but the state was emptied while the work view
   was on screen, so it is drawn from what the boards last said as a board switch does. */
function leaveWork(prev) {
  // Into the work view from 「すべて」: its round in flight must not write over the empty state.
  if (prev.view !== 'work' && nav.view === 'work' && prev.board === 'all' && nav.board === 'all') {
    navEpoch++;
    state = emptyState();
    return;
  }
  if (prev.view !== 'work' || nav.view === 'work' || !scopeAll()) return;
  allRound = false;
  state = Object.keys(boardStates).length ? mergeStates(readBoards(), Math.floor(Date.now() / 1000)) : emptyState();
  boardMotionCached();
}

function go(patch = {}, { replace = false } = {}) {
  // The person moves on: an old link's gate is no longer wanted.
  pendingGate = null;
  if (boardJob && 'board' in patch && patch.board !== boardJob.slug) boardJob = null;
  const prev = { ...nav };
  Object.assign(nav, patch);
  if (nav.board !== prev.board && !('task' in patch)) nav.task = null;
  // A watch is chosen only in 「見張り」; a task of the board in the panel is kept across the move to the watch's own board.
  if (nav.view !== 'watch') nav.watch = null;
  // A session with no task is shown over 「いまの仕事」: it does not follow a move off it.
  // A PR waiting on your review is shown over 「いまの仕事」 only, as a session with no task is.
  if (nav.view !== 'work' && !('task' in patch) && (isSessRef(nav.task) || isPrRef(nav.task))) { nav.task = null; nav.pane = 'detail'; }
  if (nav.view !== 'work') nav.list = 'task';
  else if (isPrRef(nav.task)) nav.list = 'review';
  else if (nav.task) nav.list = 'task';
  else if ('list' in patch) nav.list = patch.list;
  // The person moves on: an old link's dialog is no longer wanted.
  if (pendingOwnRead && pendingOwnRead !== `${nav.board}/${nav.task}`) pendingOwnRead = null;
  const boardChanged = nav.board !== prev.board;
  backToWorkList(prev);
  if (prev.view === 'work' && nav.view === 'work' && prev.list === nav.list && !!prev.task && !nav.task && typeof narrowSlideBeginClosing === 'function') {
    narrowSlideBeginClosing(`${nav.view}:${nav.list}`);
  }
  if (boardChanged) switchBoard(); else leaveWork(prev);
  const url = urlOf();
  const fromList = prev.view === 'work' && nav.view === 'work' && prev.list === nav.list && !prev.task && !!nav.task;
  const stay = url === location.pathname + location.search;
  // The entry of a sheet of the bottom rail is over the place being left: the new place takes it, opened from the list all the same.
  const over = !!(history.state?.adjRailMore || history.state?.adjOrgSheet);
  const popped = typeof orgSheetLeave === 'function' && orgSheetLeave(stay) && stay;
  if (popped) { /* the sheet's entry is on its way out, and the one under it is this address */ }
  else if (replace || over || stay) history.replaceState(over && fromList && !replace ? { adjFromList: true } : null, '', url);
  else history.pushState(fromList ? { adjFromList: true } : null, '', url);
  if (nav.view !== 'todo' && typeof todo !== 'undefined') todo.narrowOpen = false;
  applyNav(boardChanged, onlyPanelMoved(prev));
  recordNarrowLast();
  syncNarrowPane();
  askWorkOnMove(prev.view, boardChanged);
}

/* Only the task panel's card or tab changed: the screen under it is as it was, and drawing it
   again would only rebuild the list under it. */
const onlyPanelMoved = prev => nav.board === prev.board && nav.view === prev.view && nav.list === prev.list && (nav.watch || null) === (prev.watch || null)
  && (nav.view === 'work' ? view === 'work' : view === 'board');

/* A move to or from the work view changes what the next poll asks for (the work document, the last
   lines of a board's), so it is made now. */
function askWorkOnMove(prevView, boardChanged) {
  if (!boardChanged && ((nav.view === 'work') !== (prevView === 'work') || (nav.view === 'todo') !== (prevView === 'todo'))) refresh(true);
}

/* Draw the screen the address names. */
function applyNav(boardChanged, panelOnly = false) {
  const wantTask = nav.task;
  // A hub picked by pressing its card holds only while the address stays on that card's task: any other way there (a link, back or
  // forward) is not a press of that card.
  if (panelOwnerPick && panelOwnerPick.id !== wantTask) panelOwnerPick = null;
  if (!panelOnly) drawScreen(boardChanged);
  // The address names the card that is open: back to one with none closes the panel, back to
  // the card that is open shows its tab, and another card is opened below.
  if (view === 'board' || view === 'work') {
    if (!nav.task) { if (selectedTaskId || boardSideShown) hideTaskPanelState(); }
    else if (selectedTaskId === nav.task) renderTaskPanel();
  }
  // A draw above that read the address and cleared it (the task opened as the detail dialog) leaves nothing pending.
  pendingTask = nav.task ? wantTask : null;
  if (boardChanged) render();
  if (boardChanged) refresh(true);
  else applyPendingTask();
  if (panelOwnerSlug(wantTask)) refreshPanelOther(true);
  // The first-run guide shows on some screens only, and the banner steps aside while it does (scDraw draws both).
  scDraw();
}

function drawScreen(boardChanged) {
  navApplying = true;
  try {
    if (nav.view === 'work') {
      setView('work');
    } else if (nav.view === 'todo') {
      setView('todo');
    } else {
      // 「見張り」 is the board's own view with a different head, list and stages: `setView` puts the page in that mode.
      const watching = nav.view === 'watch';
      if (view !== 'board' || document.body.classList.contains('view-watch') !== watching) setView('board'); else applyLayout();
      if (watching) watchSync();
    }
  } finally { navApplying = false; }
}

/* `final` is a state the board really answered with: a task it does not list is not coming. */
function applyPendingTask(final = false) {
  if (!pendingTask || (view !== 'board' && view !== 'work')) return;
  // A gate whose task is on this board is opened as that task, on the tab the gate is judged in.
  const landed = isGateRef(pendingTask) ? landGateRef(pendingTask) : null;
  if (landed) { pendingTask = landed.id; setNav({ task: landed.id, pane: landed.pane }); }
  // A session that has been linked to a task (or is a hub) is opened as that: the address follows.
  const id = panelRefOf(pendingTask);
  if (id !== pendingTask) { pendingTask = id; setNav({ task: id }); }
  // A parent is in the work document, not in this board's state. In the work view, a board that has
  // no such task answers for it: the panel says so (renderTaskPanel) instead of closing.
  const there = isPrRef(id) ? prReady() : isParentRef(id) ? !!parentOfRef(id) : isHubRef(id) ? !!hubOfRef(id) : isSessRef(id) ? !!sessOfRef(id) : isGateRef(id) ? !!gateOfPanelRef(id) : ((state.tasks || []).some(t => t.id === id) || !!panelOwnerSlug(id));
  if (!there) {
    // A parent is in the work document, which may not have come yet: the pending task waits for it (refreshWork).
    if (final && !isParentRef(id) && !isPrRef(id)) {
      pendingTask = null;
      if (view === 'work' || boardSideOn()) { selectedTaskId = id; renderTaskPanel(); }
    }
    return;
  }
  pendingTask = null;
  // A gate that landed on its task has selected it already, and still has to be drawn.
  if (landed || selectedTaskId !== id) showTaskPanel(id);
}

/* Run `fn` on the board `slug`: now when it is the one shown, else after switching to it and
   after its first state is in, since what `fn` opens is read from that state. */
function onBoard(slug, fn) {
  if (!slug || !multiBoard || nav.board === slug) return fn();
  go({ board: slug, view: 'agent' });
  boardJob = { slug, fn };
}
function runBoardJob() {
  if (!boardJob || nav.board !== boardJob.slug) return;
  const { fn } = boardJob;
  boardJob = null;
  fn();
}

window.addEventListener('popstate', e => {
  const next = parseUrl(location);
  const same = sameNav(next, nav);
  if (typeof sheetPopstate === 'function' && sheetPopstate(e.state, same)) return;
  pendingGate = null;
  // An older link's dialog is armed again only if the address now shown carries it.
  pendingOwnRead = null;
  boardJob = null;
  if (sameNav(next, nav)) {
    if (view === 'todo' && typeof todo !== 'undefined') {
      if (todo.narrowOpen && !e.state?.adjTodoDetail) {
        todo.narrowOpen = false;
        syncNarrowPane();
      } else if (!todo.narrowOpen && e.state?.adjTodoDetail && todo.sel) {
        todo.narrowOpen = true;
        if (typeof narrowLastRemember === 'function') narrowLastRemember('todo:', { kind: 'todo', key: todo.sel });
        syncNarrowPane();
      }
    }
    return;
  }
  const boardChanged = next.board !== nav.board;
  const prev = { ...nav };
  Object.assign(nav, { watch: null }, next);
  if (nav.view !== 'todo' && typeof todo !== 'undefined') todo.narrowOpen = false;
  else if (nav.view === 'todo' && typeof todo !== 'undefined') todo.narrowOpen = !!e.state?.adjTodoDetail && !!todo.sel;
  backToWorkList(prev);
  if (prev.view === 'work' && nav.view === 'work' && prev.list === nav.list && !!prev.task && !nav.task && typeof narrowSlideBeginClosing === 'function') {
    narrowSlideBeginClosing(`${nav.view}:${nav.list}`);
  }
  if (boardChanged) switchBoard(); else leaveWork(prev);
  applyNav(boardChanged, onlyPanelMoved(prev));
  recordNarrowLast();
  syncNarrowPane();
  askWorkOnMove(prev.view, boardChanged);
});

function recordNarrowLast() {
  if (typeof narrowLastRemember !== 'function') return;
  if (nav.view === 'work' && nav.task) {
    if (nav.list === 'review' && typeof isPrRef === 'function' && isPrRef(nav.task)) {
      narrowLastRemember('work:review', { kind: 'pr', id: prIdOfRef(nav.task), task: nav.task });
    } else if (nav.list === 'task' && nav.board && nav.board !== 'all' && !(typeof isPrRef === 'function' && isPrRef(nav.task)) && !(typeof isGateRef === 'function' && isGateRef(nav.task))) {
      narrowLastRemember('work:task', { kind: typeof isParentRef === 'function' && isParentRef(nav.task) ? 'parent' : 'row', board: nav.board, task: nav.task, pane: nav.pane || 'detail' });
    }
  } else if (nav.view === 'todo' && typeof todo !== 'undefined' && todo.narrowOpen && todo.sel) {
    narrowLastRemember('todo:', { kind: 'todo', key: todo.sel });
  }
}

function narrowPreviewHtml(title, meta) {
  const safe = typeof esc === 'function' ? esc : (s => String(s ?? '').replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c])));
  return `<header class="narrow-preview-head">`
    + `<span class="material-symbols-outlined narrow-preview-back" aria-hidden="true">arrow_back</span>`
    + `<div class="narrow-preview-head-main"><div class="narrow-preview-title">${safe(title || '')}</div>`
    + (meta ? `<div class="narrow-preview-meta">${safe(meta)}</div>` : '')
    + `</div></header>`
    + `<div class="narrow-preview-body"></div>`;
}

function narrowForwardTarget(listKey) {
  if (typeof narrowLastGet !== 'function') return null;
  const entry = narrowLastGet(listKey);
  if (!entry) return null;

  if (listKey === 'work:task') {
    if (typeof work === 'undefined' || !work?.doc) return null;
    const resolve = () => {
      if (entry.kind === 'parent') {
        if (typeof workParentOf !== 'function' || typeof parentKeyOfRef !== 'function') return null;
        const p = workParentOf(parentKeyOfRef(entry.task));
        if (!p || (typeof workParentBoard === 'function' && workParentBoard(p) !== entry.board)) return null;
        if (typeof workInShown === 'function' && !workInShown(p.repo?.nwo, orgScope(), workRepoChoice())) return null;
        return { kind: 'parent', p };
      }
      const key = `${entry.board}/${entry.task}`;
      const row = work.listedByKey?.get(key) || work.hubsByKey?.get(key) || null;
      return row ? { kind: 'row', row } : null;
    };
    const found = resolve();
    if (!found) {
      if (typeof narrowLastForget === 'function') narrowLastForget(listKey);
      return null;
    }
    return {
      isCurrent: () => {
        const cur = resolve();
        if (!cur && typeof narrowLastForget === 'function') narrowLastForget(listKey);
        return !!cur;
      },
      preview: () => {
        const cur = resolve();
        if (!cur) return '';
        const snap = typeof narrowSnapshotGet === 'function' ? narrowSnapshotGet(listKey, `${entry.board}/${entry.task}`) : null;
        if (snap) return snap;
        if (cur.kind === 'parent') {
          const p = cur.p;
          return narrowPreviewHtml(`${p.number ? `#${p.number} ` : ''}${p.title || p.key}`, p.repo?.nwo || entry.board);
        }
        const r = cur.row;
        const title = r.task?.title || (r.isHub ? 'hub' : r.s?.branch || r.s?.worktree || r.s?.id) || r.ref || entry.task;
        const meta = [r.repo?.nwo || r.nwo || entry.board, r.task?.id || r.s?.id || ''].filter(Boolean).join(' · ');
        return narrowPreviewHtml(title, meta);
      },
      open: () => {
        const cur = resolve();
        if (!cur) return;
        if (cur.kind === 'parent' && typeof selectWorkParent === 'function') {
          selectWorkParent(cur.p.key);
        } else if (cur.kind === 'row' && typeof selectWorkRow === 'function') {
          selectWorkRow(cur.row);
        } else if (typeof go === 'function') {
          go({ board: entry.board, view: 'work', task: entry.task, pane: entry.pane || 'detail' });
        }
      },
    };
  }

  if (listKey === 'work:review') {
    if (typeof others === 'undefined' || !others?.doc) return null;
    const resolve = () => {
      if (typeof othersHiddenBy === 'function' && othersHiddenBy(entry.id) !== undefined) return null;
      const rec = typeof othersById === 'function' ? othersById(entry.id) : null;
      if (!rec) return null;
      if (typeof othersInOrg === 'function' && !othersInOrg().some(r => r.id === entry.id)) return null;
      return rec;
    };
    if (!resolve()) {
      if (typeof narrowLastForget === 'function') narrowLastForget(listKey);
      return null;
    }
    return {
      isCurrent: () => {
        const cur = resolve();
        if (!cur && typeof narrowLastForget === 'function') narrowLastForget(listKey);
        return !!cur;
      },
      preview: () => {
        const rec = resolve();
        if (!rec) return '';
        const snap = typeof narrowSnapshotGet === 'function' ? narrowSnapshotGet(listKey, `pr:${entry.id}`) : null;
        if (snap) return snap;
        const title = `${rec.number ? `#${rec.number} ` : ''}${rec.title || rec.id}`;
        const meta = [rec.repo || '', rec.author || ''].filter(Boolean).join(' · ');
        return narrowPreviewHtml(title, meta);
      },
      open: () => {
        const rec = resolve();
        if (!rec) return;
        if (typeof othersSelect === 'function') othersSelect(rec);
        else if (typeof prOpen === 'function') prOpen(rec);
      },
    };
  }

  if (listKey === 'todo:') {
    if (typeof todo === 'undefined') return null;
    const resolve = () => {
      const inKeys = Array.isArray(todo.keys) && todo.keys.includes(entry.key);
      const inAns = typeof todoAnsweredHas === 'function' && todoAnsweredHas(entry.key);
      return inKeys || inAns;
    };
    if (!resolve()) {
      if (typeof narrowLastForget === 'function') narrowLastForget(listKey);
      return null;
    }
    return {
      isCurrent: () => {
        const ok = resolve();
        if (!ok && typeof narrowLastForget === 'function') narrowLastForget(listKey);
        return ok;
      },
      preview: () => {
        // Keep the live #todo-card visible when it already holds the last-viewed item.
        if (todo.card?.key === entry.key) return null;
        const g = (typeof todoGateOf === 'function' && todoGateOf(entry.key))
          || (typeof todoAnsweredFind === 'function' && todoAnsweredFind(entry.key))
          || null;
        const title = g?.title || g?.summary || entry.key;
        const meta = g?._slug || '';
        return narrowPreviewHtml(title, meta);
      },
      open: () => {
        if (!resolve()) return;
        if (typeof todoSelect === 'function') todoSelect(entry.key);
      },
    };
  }

  return null;
}

if (typeof onOrgChange === 'function') {
  onOrgChange(() => {
    if (typeof narrowLastClear === 'function') narrowLastClear();
  });
}

if (typeof narrowSwipeAttach === 'function') narrowSwipeAttach();
