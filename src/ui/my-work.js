/* ── いまの仕事: the work under way in every repository, in one list ─────────────────────────────
   Left, the list (`/api/work`, one document for the whole server); middle, the terminal of the
   selected session; right, the body's own task panel, on the board of what was selected. The list
   keeps its own data apart from `state`: `state` is the selected board's, which is what the panel's
   actions and the terminal's socket belong to (`BASE`), and it is empty while nothing is selected.
   This file holds the page's state, the reading of the document, the read marks, and the drawing and wiring of the list. The rows are
   built in my-work-rows.js, their markup is in my-work-row-html.js, and the middle terminal is in work-term-draw.js. */

const wk = id => document.getElementById(id);

const work = {
  doc: null,
  json: '',           // the document as last drawn (workSig)
  minute: null,
  busy: false,
  again: false,       // a forced round asked for while one was out
  error: null,
  structure: '',      // what the list was last built from (renderWorkList)
  cells: new Map(),   // each row's and header's own html, by key
  rowsByKey: new Map(),
  hubsByKey: new Map(), // the hubs (rows, and the chips on folded headings), by key (workRepoHubChips)
  open: null,         // the row the person has open: { nwo, id, nav, at } (`at`: the server's time it was opened), the mark `left` is written when it is left (it feeds 離れていた間に only; leaving does not read the row)
  entries: new Map(), // the rows' entries by id (my-work-seen.js), as last drawn
  newOrder: [],       // the ids of the rows of 新着 in the order the list last drew them
  listedByKey: new Map(), // every row of the list as shown, folded groups included (rowsByKey holds the drawn ones only), by key
  firstTask: null,    // the first session with a task in the list as shown (workFirstTaskRow)
  restore: false,     // set when 「いまの仕事」 is opened with nothing selected: the selection last made is brought back once (workRestoreSelection)
  autoSel: null,      // `board/ref` of a row the page selected by itself, which workRemember does not keep
  autoSeenKey: null,  // `board/ref` of a row selected automatically (workRestoreSelection / workSelectFirst); not marked read until the person interacts with it
  termMeta: null,     // latest drawWorkTerm readiness snapshot for `nav.board/nav.task`
};

/* ── what the document says ── */

/* The document reduced to what is drawn, for comparing two. The server's clock and the times that move with
   every event are left out, or rounded to the minute, as the page's other polls compare; the rate limits are
   in it, apart from when they were last heard. */
function workSig(doc) {
  const minutes = secs => secs == null ? null : Math.floor(secs / 60);
  const session = ({ lastActivityAt, agentSession: a, ...s }) => ({
    ...s,
    lastActivityAt: minutes(lastActivityAt),
    ...(a ? { agentSession: {
      ...a, updatedAt: minutes(a.updatedAt), lastEventAt: undefined, lastMessageAt: minutes(a.lastMessageAt),
      subagents: (a.subagents || []).map(x => ({ id: x.id, type: x.type, activity: x.activity })),
    } } : {}),
  });
  const rates = (doc.rateLimits?.accounts || []).map(({ lastEventAt, ...a }) => ({
    ...a,
    fiveHour: a.fiveHour && { ...a.fiveHour, resetsAt: minutes(a.fiveHour.resetsAt) },
    sevenDay: a.sevenDay && { ...a.sevenDay, resetsAt: minutes(a.sevenDay.resetsAt) },
  }));
  return {
    rates, ratesError: doc.rateLimits?.error,
    // A character edited on its own redraws the 担当者 block of an open parent dialog.
    personaCharacters: doc.personaCharacters,
    repos: (doc.repos || []).map(r => ({
      ...r,
      rows: (r.rows || []).map(x => ({ ...x, session: session(x.session) })),
      hubSessions: (r.hubSessions || []).map(x => ({ ...x, session: session(x.session) })),
    })),
  };
}

/* ── what is new and what was read ── */

/* The chat's seen cursor per repository (`adj.chatSeen.<nwo>`): row id to `{ at, talkId, seq, exAt, exSeq }`. Kept separately from
   `adj.seenWork.<nwo>` so the existing read marks stay backward-compatible and future cross-device sync (#1349) stays clean. */
const WORK_CHAT_SEEN_PREFIX = 'adj.chatSeen.';
function workChatSeen(nwo) {
  try { return workParseChatSeen(localStorage.getItem(WORK_CHAT_SEEN_PREFIX + nwo) || ''); } catch { return {}; }
}

function workChatSeenOfOpen() {
  if (!work.open) return null;
  return workChatSeen(work.open.nwo)[work.open.id] || null;
}

function workWriteChatSeen(nwo, patches) {
  if (!nwo || !patches?.length) return;
  let map = workChatSeen(nwo);
  for (const [id, patch] of patches) map = workChatSeenMerge(map, id, patch);
  const repo = workRepos().find(r => r.nwo === nwo);
  if (work.doc && !work.error && repo && !repo.error) {
    const live = new Set(workEntries(work.doc).filter(e => e.nwo === nwo).map(e => e.id));
    map = workPruneChatSeen(map, live, workServerNow());
  }
  try { localStorage.setItem(WORK_CHAT_SEEN_PREFIX + nwo, JSON.stringify(map)); } catch {}
}

/* Whether a surface element belonging to the currently open work row is truly visible to the person right now:
   foreground tab, no dialog covering the page, not inside an `inert` pane (phone list covering detail, or terminal
   behind chat), and not merely auto-selected without user interaction. */
function workSurfaceVisible(el) {
  if (view !== 'work' || !work.open || !work.doc) return false;
  if (document.visibilityState !== 'visible') return false;
  if (typeof document !== 'undefined' && document.body?.classList?.contains('narrow-dragging')) return false;
  if (typeof dialogStack !== 'undefined' && dialogStack.isOpen()) return false;
  if (typeof document.querySelector === 'function' && document.querySelector('dialog[open]')) return false;
  if (work.autoSeenKey && work.autoSeenKey === `${nav.board}/${nav.task}`) return false;
  if (!el || el.hasAttribute?.('inert') || el.closest?.('[inert]')) return false;
  return true;
}

/* Mark the currently open row as read if it is still new (never overwrites `left`, so 離れていた間に stays intact). */
function workMarkOpenRead() {
  if (!work.open || !work.doc) return;
  const j = workJudge().get(work.open.id);
  if (!j || j.cls !== 'new') return;
  workWriteMarks(work.open.nwo, [[work.open.id, { read: workServerNow() }]]);
}

/* Mark a non-chat view (terminal, or a row with no session) as read while its surface is actually visible on screen
   and the middle pane has finished deciding whether it opens in chat or terminal mode. */
function workMaybeMarkNonChatSeen() {
  if (!work.open || !work.doc) return;
  const chatMode = typeof personaChatHeadMode === 'function' ? personaChatHeadMode() : '';
  const meta = work.termMeta;
  const navKey = `${nav.board}/${nav.task}`;
  if (!meta || meta.navKey !== navKey) return;
  const ready = workNonChatReady({
    workDoc: Boolean(work.doc),
    stateLoaded: meta.stateLoaded,
    hasRow: meta.hasRow,
    hasSession: meta.hasSession,
    sessionPresent: meta.sessionPresent,
    hasOwn: meta.hasOwn,
    termMounted: meta.termMounted,
    chatPossible: meta.chatPossible,
    chatMode,
    narrowDragging: typeof document !== 'undefined' && Boolean(document.body?.classList?.contains('narrow-dragging')),
  });
  if (!ready) return;
  const host = wk('wk-term-host');
  const target = (host && !host.hasAttribute('inert')) ? host : (wk('wk-term') || wk('app-main'));
  if (!workSurfaceVisible(target)) return;
  workMarkOpenRead();
}

/* Re-evaluate whether whatever is currently on screen counts as seen (chat bottom/visible slice, or terminal/panel). */
function workCheckVisibleSeen() {
  if (!work.open || !work.doc) return;
  if (typeof pcRecordVisibleSeen === 'function' && typeof personaChatHeadMode === 'function' && personaChatHeadMode() === 'chat') {
    pcRecordVisibleSeen();
    return;
  }
  workMaybeMarkNonChatSeen();
}

/* The marks of one repository, kept in this browser (`adj.seenWork.<nwo>`): row id to { left, read, back, cleared, parked }, in seconds on
   the server's clock (my-work-seen.js says what each means). Read from storage every time, never cached, so that what another
   tab wrote is what is read; a value that is not marks reads as none. Also what the while-away timeline (#556) reads. */
const WORK_SEEN_PREFIX = 'adj.seenWork.';
function workMarks(nwo) {
  try { return workParseMarks(localStorage.getItem(WORK_SEEN_PREFIX + nwo) || ''); } catch { return {}; }
}

/* The server's clock as of the document last drawn: a mark covers what that document showed and nothing that came after. */
const workServerNow = () => work.doc?.now || Date.now() / 1000;

/* Write `patches` ([id, { left | read | back }]) onto the marks of `nwo`. The marks are read again first and each time
   only moves later, so another tab's write is not undone; the ones of rows long gone are dropped, unless the document is
   not a complete reading of the repository (a failed read is not absence). */
function workWriteMarks(nwo, patches) {
  let marks = workMarks(nwo);
  for (const [id, patch] of patches) {
    // Read after a send back, and sent back after a read: each is later than the other's time, whatever the document's clock says.
    // `left` is not coupled: it no longer decides what is new.
    const cur = marks[id] || {};
    const p = { ...patch };
    if (p.read != null && cur.back != null) p.read = Math.max(p.read, cur.back);
    if (p.back != null) p.back = Math.max(p.back, cur.read ?? -Infinity, cur.cleared ?? -Infinity) + 0.001;
    marks = workMarkMerge(marks, id, p);
  }
  const repo = workRepos().find(r => r.nwo === nwo);
  if (work.doc && !work.error && repo && !repo.error) {
    const live = new Set(workEntries(work.doc).filter(e => e.nwo === nwo).map(e => e.id));
    marks = workPruneMarks(marks, live, workServerNow());
  }
  try { localStorage.setItem(WORK_SEEN_PREFIX + nwo, JSON.stringify(marks)); } catch {}
  // The `storage` event is for the other tabs.
  if (view === 'work') renderWorkList();
  renderWorkBadge();
}

/* The entries of the document and the class of each ('new' or none), with the marks they were judged by. */
function workJudge() {
  const entries = workEntries(work.doc, key => answeredGates.has(key));
  const marks = new Map();
  const markOf = nwo => marks.get(nwo) || marks.set(nwo, workMarks(nwo)).get(nwo);
  const out = new Map();
  for (const e of entries) {
    const mark = markOf(e.nwo)[e.id] || {};
    // `live` drops a finished item the person has read, so that a repository with nothing else under way can idle out (#600).
    out.set(e.id, { entry: e, cls: workSeenClass(e.items, mark, workActedAt(e)), live: workLiveItems(e.items, mark, workActedAt(e)),
      // The row open has its away count read as of now: its mark still holds the last visit's `left`, which the panel reads.
      away: workAwayCount(e, mark, work.open?.id === e.id) });
  }
  return out;
}

/* The rows of the list as it is drawn: the session rows, each with its class, and the rows of what waits on the person with no
   session row (the band, 「状態」 and 「親 Issue」 show those too). A read or parked one stays while it has anything live. */
function workListRows() {
  const judged = workJudge();
  const rows = workRows();
  const listed = new Set();
  for (const r of rows) {
    const j = judged.get(r.id);
    listed.add(r.id);
    Object.assign(r, { entry: j?.entry || null, cls: j?.cls || null, live: j?.live || [], away: j?.away || 0 });
  }
  const turns = [];
  for (const [id, j] of judged) {
    const repo = workRepos().find(x => x.nwo === j.entry.nwo);
    if (j.live.length && !listed.has(id) && repo) turns.push(workTurnRow(j.entry, j, repo));
  }
  work.entries = new Map([...judged].map(([id, j]) => [id, j.entry]));
  return { rows, turns, judged };
}

/* Whether a repository is in the list as shown: the selected organisation's, and the one repository chosen of it. */
const workInShown = (nwo, scope, choice) => orgInScope(scope, nwo) && (!choice || String(nwo).toLowerCase() === choice);

/* How many rows of the list as shown are new: what the task tab counts and what the actions on new rows are for. */
function workNewShown() {
  if (!work.doc) return 0;
  const scope = orgScope(), choice = workRepoChoice();
  return [...workJudge().values()].filter(j => j.cls === 'new' && workInShown(j.entry.nwo, scope, choice)).length;
}

/* How many rows are new in the selected organisation, whatever the repository filter narrows the list to (the title is the page's,
   not the list's). What waits in the other organisations is the organisation switch's badge. */
function workNewCount() {
  if (!work.doc) return 0;
  const scope = orgScope();
  return [...workJudge().values()].filter(j => j.cls === 'new' && orgInScope(scope, j.entry.nwo)).length;
}

/* What the page title counts: the selected organisation's new rows of both lists, whichever view is on. */
const workBadgeCount = () => workNewCount() + othersNewCount();

/* The rail's count (the selected organisation's), whatever the repository filter narrows the list to, and the column toggle's, of the list it hides. */
function renderWorkBadge() {
  const el = wk('work-new-count');
  if (!el) return;
  const all = workBadgeCount();
  const counts = [[el, workNewCount()], [wk('rail-toggle-count'), workNewShown()]];
  for (const [box, n] of counts) {
    if (!box) continue;
    box.textContent = n;
    box.classList.toggle('zero', !n);
  }
  // The rail's count going up bumps it, not the first one read, nor one of another organisation (nor before the document is here).
  if (!work.doc) motionForget('rail-work');
  else if (motionCountedUp('rail-work', String(currentOrg()), counts[0][1])) replayClass(el, 'mo-bump', 300);
  renderRailToggle();
  renderDocTitle();
  // What waits in the other organisations is the switch's badge.
  renderOrgSwitch();
  renderWorkTools();
}

/* The row the person leaves: `left` is written for 離れていた間に; the row is not read by it. Called when the address moves off it, when the view does, and when the
   page goes. */
function workLeave() {
  closeOwnReadDialog();
  const holdChat = !nav.task && view === 'work' && typeof narrowSlideHoldingEmpty === 'function' && narrowSlideHoldingEmpty();
  if (!holdChat && typeof clearPersonaChat === 'function') clearPersonaChat();
  const open = work.open;
  work.open = null;
  work.termMeta = null;
  if (open && work.doc) workWriteMarks(open.nwo, [[open.id, { left: workServerNow() }]]);
}

/* The id of the row a selection is, as the entries have it. */
function workSelectedId(sel) {
  const r = sel?.row;
  if (!r) return null;
  const s = r.session;
  return `${r.board}/${r.task ? r.task.id : s ? (s.kind === 'hub' ? HUB_REF : SESS_REF) + s.id : nav.task}`;
}

/* Follow the address: moving it off the open row leaves that one, and arriving on a row (by a click or by a link) opens it. A
   poll that drops the row for a moment is not leaving, as the address has not moved. */
function workTrack() {
  const addr = nav.board && nav.board !== 'all' && nav.task && !isParentRef(nav.task) ? `${panelSlug()}/${nav.task}` : null;
  if (work.open && work.open.nav !== addr) workLeave();
  if (work.open || !addr) return;
  const sel = workSelected();
  const id = workSelectedId(sel);
  if (id && sel.repo) {
    work.open = { nwo: sel.repo.nwo, id, nav: addr, at: workServerNow() };
    // The row just opened has its own away count read as of now: it goes at once, not at the next poll.
    if (view === 'work') renderWorkList();
  }
}

window.addEventListener('pagehide', workLeave);
document.addEventListener('visibilitychange', () => {
  if (document.visibilityState === 'visible') workCheckVisibleSeen();
});
document.addEventListener('close', () => {
  queueMicrotask(workCheckVisibleSeen);
}, true);
(() => {
  const clearAutoAndCheck = () => {
    if (work.autoSeenKey && work.autoSeenKey === `${nav.board}/${nav.task}` && document.visibilityState === 'visible') {
      work.autoSeenKey = null;
      workCheckVisibleSeen();
    }
  };
  for (const id of ['wk-term', 'task-panel']) {
    const el = wk(id);
    if (!el) continue;
    for (const ev of ['pointerdown', 'keydown', 'wheel', 'touchstart']) el.addEventListener(ev, clearAutoAndCheck, { passive: true });
  }
  const main = wk('app-main');
  if (main && typeof MutationObserver === 'function') {
    new MutationObserver(() => {
      if (!main.hasAttribute('inert')) workCheckVisibleSeen();
    }).observe(main, { attributes: true, attributeFilter: ['inert'] });
  }
})();
// Another tab of this browser marked something: the list and the count follow.
window.addEventListener('storage', e => {
  if (e.key != null && !e.key.startsWith(WORK_SEEN_PREFIX) && e.key !== OTHERS_SEEN_KEY) return;
  if (view === 'work') { renderWorkList(); renderOthersList(); }
  renderWorkBadge();
});

/* ── the document ── */

let endState = null;
/* The gate to show on the open task's tab, once its panel is drawn: `{ board, task, gate }` (selectWorkRow). Replaced by the
   next selectWorkRow, and dropped by the next panel draw whose address is off that board's task. */
let wantedGate = null;
/* A session that finishes or fails, as the document shows it: one desktop notification each, for the kinds the person
   chose (「通知」), and not for what was already there when the page opened. The keys are learned whether or not the
   browser lets the page ring. Waits are rung by checkNewGates/checkNewWaits (core.js). */
function checkNewEnds(fetchedAt) {
  // The gates and waits that were rung for before the document knew their task (core.js).
  flushNotifyPending(fetchedAt);
  const result = notifyEndEvents(workEntries(work.doc, key => answeredGates.has(key)), endState,
    { prefs: prefs.notify, openId: work.open?.id, visible: document.visibilityState === 'visible',
      okRepos: (work.doc.repos || []).filter(r => !r.error).map(r => r.nwo) });
  endState = result;
  const { events } = result;
  // Only the ringing is held back for the app: the ends above were learned either way, so closing the app does not ring them.
  if (!(window.Notification && Notification.permission === 'granted')) return;
  for (const { kind, entry, key } of events) {
    // Held back for the app unless this board has a notifier of its own.
    if (appHolds(entry.board)) continue;
    const { title, body } = notifyContent(kind, entry);
    const n = new Notification(title, { body, tag: `adj-${kind}-${key}` });
    n.onclick = () => openNotified(entry, n);
  }
}

async function refreshWork(force = false) {
  if (!multiBoard) return;
  if (work.busy) {
    // An answer to something just done must not be lost to the round already out.
    if (force) work.again = true;
    return;
  }
  work.busy = true;
  try {
    const fetchedAt = Date.now();
    const doc = await boardApi('', '/api/work');
    const failed = work.error != null;
    work.error = null;
    work.doc = doc;
    checkNewEnds(fetchedAt);
    workTrackParks();
    // The sidebar counts what is new on every view; the list is drawn on its own.
    renderWorkBadge();
    // The emulator icon's badge is this document's, so it is kept whether or not the list is drawn.
    if (typeof emuFollowWork === 'function') emuFollowWork(doc);
    // The open chat view reads `work.doc.me`, which can arrive after the first render without changing `workSig`.
    if (typeof pcRenderList === 'function') pcRenderList();
    // The rail's レビュー count is narrowed by the organisations this document lists.
    renderOthersCount();
    if (pendingGate && view === 'work') openPendingGate();
    // The usage is under the list column on every view but the TODO's.
    renderWorkRate();
    if (view !== 'work') {
      // The terminal beside the board is drawn from this document too.
      if (boardSideOn()) renderWorkTerm();
      return;
    }
    const json = JSON.stringify(workSig(doc));
    const minute = Math.floor((doc.now || 0) / 60);
    if (!force && !failed && json === work.json && minute === work.minute) return;
    work.json = json;
    work.minute = minute;
    renderWorkView();
    // The panel reads the document for a parent, and the address may have named one that was not here yet.
    if (pendingTask && isParentRef(pendingTask) && !parentOfRef(pendingTask)) {
      // A parent the document does not have is one the panel says is not here.
      selectedTaskId = pendingTask;
      pendingTask = null;
    } else applyPendingTask();
    renderTaskPanel();
  } catch (e) {
    work.error = e.message;
    // The gates and waits that were to be rung with the document must not wait for one that does not come.
    flushNotifyPending();
    if (view === 'work') renderWorkView();
  } finally {
    work.busy = false;
    if (work.again) {
      work.again = false;
      refreshWork(true);
    }
  }
}

/* ── the list ── */

/* How to find again what has the keyboard focus in the list: a row, a fold button or a parent's header. */
const workHeldSel = el => el?.dataset?.wk != null ? `[data-wk="${CSS.escape(el.dataset.wk)}"]`
  : el?.dataset?.wkReadAll != null ? '[data-wk-read-all]'
  : el?.dataset?.wkAdvance != null ? '[data-wk-advance]'
  : el?.dataset?.wkFold != null ? `[data-wk-fold="${CSS.escape(el.dataset.wkFold)}"]`
  : el?.dataset?.wkClean != null ? `[data-wk-clean="${CSS.escape(el.dataset.wkClean)}"]`
  : el?.dataset?.wkStart != null ? `[data-wk-start="${CSS.escape(el.dataset.wkStart)}"]`
  : el?.dataset?.wkWake != null ? `[data-wk-wake="${CSS.escape(el.dataset.wkWake)}"]`
  : el?.dataset?.hubTitleRead != null ? `[data-hub-title-read="${CSS.escape(el.dataset.hubTitleRead)}"]`
  : el?.dataset?.wkHub != null ? `[data-wk-hub="${CSS.escape(el.dataset.wkHub)}"]`
    : el?.dataset?.wkParent != null ? `[data-wk-parent="${CSS.escape(el.dataset.wkParent)}"]` : null;

/* Focus back on what `held` finds after a rebuild. A row can be drawn twice (the band and its group), so the copy that was in
   the same cell as before is tried first, and only then the first one in the list. */
function workRefocus(root, held, cell) {
  if (!held) return;
  const within = cell ? [...root.querySelectorAll('[data-wk-cell]')].find(el => el.dataset.wkCell === cell) : null;
  const el = (within && (within.matches(held) ? within : within.querySelector(held))) || root.querySelector(held);
  el?.focus({ preventScroll: true });
}

/* A row replaced by the one its html makes, keeping its selection and the keyboard focus. */
function workSwap(old, html) {
  const held = old.contains(document.activeElement) ? workHeldSel(document.activeElement) : null;
  const node = htmlNode(html);
  if (old.hasAttribute('aria-current')) node.setAttribute('aria-current', 'true');
  old.replaceWith(node);
  // The marks follow in `markWorkSelection`; the focus is found again in the new markup.
  if (held) (node.matches(held) ? node : node.querySelector(held))?.focus({ preventScroll: true });
  return node;
}

/* A header's own markup replaced, keeping the keyboard focus of what was in it. */
function workSwapHead(head, html) {
  const held = head.contains(document.activeElement) ? workHeldSel(document.activeElement) : null;
  head.innerHTML = html;
  if (held) head.querySelector(held)?.focus({ preventScroll: true });
}

/* What the person selected last in an organisation is kept in this browser, one key to an organisation (`adj.workLast.<login>`,
   the owner-less one under ORG_NONE_KEY): `{ board, task }`, the address of the row. Only a changed selection is written, and an
   empty one clears nothing. A value that is not an address reads as none. */
const WORK_LAST_PREFIX = 'adj.workLast.';
const workLastKey = login => WORK_LAST_PREFIX + (login || ORG_NONE_KEY);
function workParseLast(raw) {
  try {
    const v = JSON.parse(raw || '');
    return v && typeof v.board === 'string' && v.board && typeof v.task === 'string' && v.task ? { board: v.board, task: v.task } : null;
  } catch { return null; }
}
function workLastRead(login) {
  try { return workParseLast(localStorage.getItem(workLastKey(login))); } catch { return null; }
}

/* Keep the row the address selects as the one of its organisation: only a row of 「いまの仕事」, not a PR or a bare gate. */
function workRemember() {
  // A row the page picked by itself (the fallback, an organisation switch) is not what the person selected, until the address leaves it.
  if (work.autoSeenKey && work.autoSeenKey !== `${nav.board}/${nav.task}`) work.autoSeenKey = null;
  if (work.autoSel && work.autoSel !== `${nav.board}/${nav.task}`) work.autoSel = null;
  if (view !== 'work' || nav.list === 'review' || !nav.task || !nav.board || nav.board === 'all' || isPrRef(nav.task) || isGateRef(nav.task)) return;
  const sel = workSelected();
  const nwo = (sel?.repo || sel?.parent?.repo)?.nwo;
  if (!nwo) return;
  if (work.autoSel) return;
  // A task whose session has ended is not a session to come back to (workResolveLast passes over it).
  if (work.listedByKey.get(`${nav.board}/${nav.task}`)?.turn) return;
  const login = orgOf(nwo);
  const cur = workLastRead(login);
  if (cur && cur.board === nav.board && cur.task === nav.task) return;
  try { localStorage.setItem(workLastKey(login), JSON.stringify({ board: nav.board, task: nav.task })); } catch {}
}

/* What a remembered address is in the list as shown: a row (or a hub) of it, or a parent of the organisation, else null. Rows
   hidden by the repository filter are not in it; a row inside a folded group is. */
function workResolveLast(last) {
  if (!last) return null;
  if (isParentRef(last.task)) {
    const p = workParentOf(parentKeyOfRef(last.task));
    // The parent is opened by its key alone (selectWorkParent), so it is restored only when that key finds the board remembered.
    return p && workParentBoard(p) === last.board && workInShown(p.repo.nwo, orgScope(), workRepoChoice()) ? { parent: p.key } : null;
  }
  // A turn row is the task left behind with no session running: the session selected last is gone.
  const row = work.listedByKey.get(`${last.board}/${last.task}`);
  return (row && !row.turn ? row : null) || work.hubsByKey.get(`${last.board}/${last.task}`) || null;
}

/* Opening 「いまの仕事」 with nothing selected (`work.restore`, set by setView): the session selected last in this organisation, else the
   first session with a task, else the empty middle. Once, as soon as the list is drawn, and not over a link the page is still resolving.
   The address is replaced, so Back does not return to the empty one. */
function workRestoreSelection() {
  if (!work.restore || !work.doc || view !== 'work') return;
  work.restore = false;
  if (typeof isNarrowViewport === 'function' && isNarrowViewport()) return;
  if (nav.task || nav.list === 'review' || pendingGate || pendingTask) return;
  const last = workResolveLast(workLastRead(currentOrg()));
  if (last?.parent) {
    work.autoSeenKey = `${workParentBoard(workParentOf(last.parent))}/${PARENT_REF}${last.parent}`;
    return selectWorkParent(last.parent, { replace: true });
  }
  const row = last || work.firstTask;
  if (!row) return;
  work.autoSeenKey = `${row.board}/${row.ref}`;
  if (!last) work.autoSel = `${row.board}/${row.ref}`;
  selectWorkRow(row, { replace: true });
}

/* Another organisation was chosen: its first session with a task is selected, or nothing, which shows the empty middle. */
function workSelectFirst({ focusTerm = false } = {}) {
  if (work.firstTask) {
    work.autoSel = `${work.firstTask.board}/${work.firstTask.ref}`;
    work.autoSeenKey = `${work.firstTask.board}/${work.firstTask.ref}`;
    if (focusTerm && work.firstTask.s?.id) workTerm.focusFor = `${work.firstTask.board}/${work.firstTask.s.id}`;
    selectWorkRow(work.firstTask);
  } else go({ board: 'all', view: 'work', task: null, pane: 'detail' });
}

/* ── Motion on the list (motion.js): a row that was not there rises in; a row whose state changed bumps its glyph once, and rings
   when the turn is now the person's. What a row was is kept per row (`row key → state`) and compared only with the drawing of the
   same list: another organisation, repository, fold, or entering the view (setView) starts over. The glyph is moved through
   Element.animate on `scale` and `box-shadow`, which leaves the spin (a CSS animation on the same element) running. */
const WORK_MOTION_GLYPH = row => {
  const g = row.querySelector('.wk-glyph');
  return g ? [...g.classList].find(c => WORK_GLYPH[c]) || '' : '';
};
const WORK_HUMAN_TURN = new Set(['waiting', 'permission']);
function workMotion() {
  const root = wk('wk-groups');
  if (!root || !work.doc || view !== 'work' || motionCalm()) return motionForget('work');
  const rows = new Map();
  for (const el of root.querySelectorAll('button.wk-row[data-wk]')) rows.set(el.dataset.wk, el);
  const next = new Map([...rows].map(([key, el]) => [key, WORK_MOTION_GLYPH(el)]));
  const sig = [currentOrg(), prefs.workRepo, [...prefs.workFolded].sort().join(',')].join('|');
  const diff = stageDiff(motionTrack('work', sig, next), next);
  const rowOf = key => rows.get(key);
  for (const key of diff.appeared.slice(0, 12)) { const el = rowOf(key); if (el && !motionHolds(el)) replayClass(el, 'mo-row-in', 400, { cutOnFocus: true }); }
  const easing = motionEasing('spatial');
  const warn = getComputedStyle(document.documentElement).getPropertyValue('--md-sys-color-warning').trim();
  for (const { key, to } of diff.moved) {
    const glyph = rowOf(key)?.querySelector('.wk-glyph');
    if (!glyph || !to) continue;
    motionAnimate(glyph, [{ scale: '1' }, { scale: '1.18', offset: .4 }, { scale: '1' }], { duration: 300, easing });
    if (WORK_HUMAN_TURN.has(to) && warn) {
      motionAnimate(glyph, [{ boxShadow: `0 0 0 0 ${warn}` }, { boxShadow: '0 0 0 10px transparent' }], { duration: 900, iterations: 2, easing: 'ease-out' });
    }
  }
}

function renderWorkList() {
  renderWorkRepoFilter();
  renderWorkTools();
  drawWorkList();
  // Whatever redrew the list (a fold, the other grouping) must not lose the mark.
  markWorkSelection();
  workMotion();
  // The box is set apart from the markup, so a toggle does not redraw the list.
  for (const box of wk('wk-list').querySelectorAll('[data-wk-advance]')) box.checked = !!prefs.reviewNext;
}

function drawWorkList() {
  const root = wk('wk-groups');
  if (!root) return;
  if (!work.doc) {
    const text = work.error ? `読み込めませんでした: ${work.error}` : '読み込み中…';
    if (work.structure !== `text:${text}`) {
      work.structure = `text:${text}`;
      work.cells = new Map();
      root.innerHTML = `<div class="wk-empty">${esc(text)}</div>`;
    }
    return;
  }
  const { rows: allRows, turns: allTurns, judged } = workListRows();
  // Only the selected organisation's repositories (and the one repository chosen of them) are drawn.
  const choice = workRepoChoice();
  const inView = new Set(workRepos().filter(r => inCurrentOrg(r.nwo) && (!choice || r.nwo.toLowerCase() === choice)));
  const allChips = new Map(workRepos().filter(r => inView.has(r)).map(r => [r, workRepoHubChips(r, work.doc.now, judged)]));
  const sel = workSelected();
  const selRepo = sel?.repo || sel?.parent?.repo || null;
  // The repository chosen is listed even while it is idle; the selection's, while it is in view.
  const keep = choice ? [...inView][0] || null : inView.has(selRepo) ? selRepo : null;
  const { rows, turns, chipsByRepo, chips, repos } = workListedView([...inView], allRows.filter(r => inView.has(r.repo)), allTurns.filter(r => inView.has(r.repo)), allChips, keep);
  // The rows with no session row of their own (a task with nothing running) are in the tree like the others.
  // A hub is the chip's object wherever it is drawn: the session row `workRows` made of it is left out, so a key has one object.
  const listed = [...rows, ...turns].filter(r => !r.isHub);
  const tree = workTreeByParent(listed, chipsByRepo, repos, { headings: !choice });
  const folded = new Set(prefs.workFolded);
  work.newOrder = workNewOrder(tree, folded);
  work.firstTask = workFirstTaskRow(tree, folded);
  work.listedByKey = new Map(listed.map(r => [r.key, r]));
  // A merged row's git state is read in the background, a minute at a time; the list is drawn again with each answer.
  for (const r of listed) if (workCleanable(r)) workCleanWant(r);
  const cells = new Map();
  const rowsByKey = new Map();
  // A poll that failed after one that worked, and a repository none of whose boards could be read: said above
  // the list, which is the last that was read.
  const notes = [
    ...(work.error ? [`最新の状態を読めませんでした（表示は前回のものです）: ${work.error}`] : []),
    ...workRepos().filter(r => r.error && inView.has(r)).map(r => `${r.nwo}: ${r.error}`),
  ];
  const html = notes.map(n => `<div class="wk-notice" role="alert">${esc(n)}</div>`).join('') + workTreeHtml(tree, cells, rowsByKey, folded);
  work.rowsByKey = rowsByKey;
  work.hubsByKey = new Map(chips.map(c => [c.key, c]));
  const structure = JSON.stringify([workShape(tree, folded), notes]);
  if (structure === work.structure) {
    // Only what changed in its own words is drawn again, so a poll does not take the scroll or the focus.
    for (const [key, cell] of cells) {
      if (work.cells.get(key) === cell) continue;
      const [kind, id] = [key.slice(0, key.indexOf(':')), key.slice(key.indexOf(':') + 1)];
      const old = kind === 'row' ? [...root.querySelectorAll('[data-wk-cell]')].find(el => el.dataset.wkCell === id)
        : [...root.querySelectorAll('.wk-head[data-wk-head]')].find(el => el.dataset.wkHead === id);
      if (!old) continue;
      if (kind === 'row') workSwap(old, cell);
      else workSwapHead(old, cell);
    }
    work.cells = cells;
    return;
  }
  work.structure = structure;
  work.cells = cells;
  const scroll = root.closest('.wk-list-scroll');
  const top = scroll.scrollTop;
  const at = document.activeElement;
  const held = root.contains(at) ? workHeldSel(at) : null;
  const heldCell = held ? at.closest?.('[data-wk-cell]')?.dataset.wkCell : null;
  root.innerHTML = rows.length || turns.length || notes.length || chips.length ? html : WORK_EMPTY_HTML;
  scroll.scrollTop = top;
  workRefocus(root, held, heldCell);
}

/* What the person's selection is marked on. */
function markWorkSelection() {
  const parent = nav.task && isParentRef(nav.task) ? parentKeyOfRef(nav.task) : null;
  const root = wk('wk-groups');
  if (!root) return;
  for (const el of root.querySelectorAll('.wk-row[data-wk]')) {
    const r = work.rowsByKey.get(el.dataset.wk);
    if (r && workIsSelected(r)) el.setAttribute('aria-current', 'true'); else el.removeAttribute('aria-current');
  }
  for (const el of root.querySelectorAll('[data-wk-hub]')) {
    const c = work.hubsByKey.get(el.dataset.wkHub);
    if (c && workIsSelected(c)) el.setAttribute('aria-current', 'true'); else el.removeAttribute('aria-current');
  }
  for (const el of root.querySelectorAll('[data-wk-parent]')) {
    if (el.dataset.wkParent === parent) el.setAttribute('aria-current', 'true'); else el.removeAttribute('aria-current');
  }
}

/* The marks and the terminal of what the address names. */
/* The address `workFollowOrg` last looked at. */
let workFollowedAddr = null;

/* The address moved to a row of another organisation, or to a PR of 「レビュー」 of one (a link, a notification, back or forward): the list follows it. Only when the
   address moved, so that choosing another organisation in its menu, which leaves the address where it was until it is cleared, is not undone. */
function workFollowOrg() {
  const addr = `${nav.board}/${nav.task}`;
  if (addr === workFollowedAddr) return;
  if (isPrRef(nav.task)) {
    // A review request's organisation is its repository's; the records may not be in yet, and then the next read looks again.
    const rec = othersById(prIdOfRef(nav.task));
    if (!rec) return;
    workFollowedAddr = addr;
    if (orgOf(rec.repo) !== currentOrg()) setCurrentOrg(orgOf(rec.repo));
    return;
  }
  // Before the document is here nothing can be resolved, and an address not recorded is looked at again by the next round.
  if (!work.doc) return;
  // Nothing selected on purpose (the address was cleared, as choosing an organisation does): that is an address too, so going back to the old one follows it.
  if (!nav.task || !nav.board || nav.board === 'all') { workFollowedAddr = addr; return; }
  const sel = workSelected();
  const nwo = (sel?.repo || sel?.parent?.repo)?.nwo;
  if (!nwo) return;
  workFollowedAddr = addr;
  if (orgOf(nwo) !== currentOrg()) setCurrentOrg(orgOf(nwo));
}

function syncWorkSelection() {
  workFollowOrg();
  workRemember();
  renderOrgSwitch();
  workTrack();
  markWorkSelection();
  // The row of 「AI 下読み」 that the address names is marked by its own list (a draw that changes nothing is skipped).
  renderOthersList();
  renderWorkTerm();
}

function renderWorkView() {
  if (view !== 'work') return;
  renderWorkTabs();
  renderWorkList();
  renderOthersList();
  renderWorkRate();
  syncWorkSelection();
  // Not in this call: the selection goes through `go`, which draws the screen again.
  if (work.restore) queueMicrotask(workRestoreSelection);
}

/* ── choosing ── */

/* An old link to a gate (`/review?item=<board>/<id>`, `#gate/<id>`), once the document says where the gate is: the row it is
   on, else the panel of the gate itself. */
function openPendingGate() {
  const ref = pendingGate;
  if (!ref || !work.doc) return;
  pendingGate = null;
  if (openGateRow(ref, { replace: true })) return;
  const slug = ref.slice(0, ref.indexOf('/'));
  go({ board: slug, view: 'work', task: WORK_GATE_REF + ref, pane: 'detail' }, { replace: true });
}

/* Select the row of the list whose entry holds the gate `key` (`<board>/<id>`), with that gate shown: false when no row does. */
function openGateRow(key, { replace = false } = {}) {
  if (!work.doc) return false;
  const { rows, turns, judged } = workListRows();
  const entry = [...judged.values()].map(j => j.entry).find(e => e.items.some(i => i.kind === 'gate' && i.key === key));
  const row = entry && [...rows, ...turns].find(r => r.id === entry.id);
  if (!row) return false;
  const item = entry.items.find(i => i.kind === 'gate' && i.key === key);
  selectWorkRow(row, { replace, gate: { id: key.slice(key.indexOf('/') + 1), kind: item.gate } });
  return true;
}

function selectWorkRow(r, { replace = false, gate: wanted = null } = {}) {
  // The gate a notification or a link is about is the one shown in its tab (renderTaskPanel picks it).
  wantedGate = wanted && r.task ? { board: r.board, task: r.task.id, gate: wanted.id } : null;
  // A task opens on the tab its open gate is judged in, else on the summary.
  const gate = wanted || r.s.waiting || (r.turn && r.live.find(i => i.kind === 'gate') ? { kind: r.live.find(i => i.kind === 'gate').gate } : null);
  const pane = r.task && gate ? paneOfGate(gate) : 'detail';
  go({ board: r.board, view: 'work', task: r.ref, pane }, { replace: replace || workIsSelected(r) });
  // The panel may not draw (the board does not list the task), and what it would have drawn is what follows the address.
  workTrack();
}

function selectWorkParent(key, { replace = false } = {}) {
  const p = workParentOf(key);
  if (!p) return;
  go({ board: workParentBoard(p), view: 'work', task: PARENT_REF + p.key, pane: 'detail' }, { replace: replace || nav.task === PARENT_REF + p.key });
}

/* "Mark all read": every row that is new is read as of now (and `left`, so that 離れていた間に starts there too). */
function workReadAll() {
  const now = workServerNow();
  const byRepo = new Map();
  const chatByRepo = new Map();
  const scope = orgScope(), choice = workRepoChoice();
  for (const j of workJudge().values()) {
    // Only what the list shows: the rows of another organisation were not seen to be read.
    if (j.cls !== 'new' || !workInShown(j.entry.nwo, scope, choice)) continue;
    byRepo.set(j.entry.nwo, [...(byRepo.get(j.entry.nwo) || []), [j.entry.id, { left: now, read: now }]]);
    chatByRepo.set(j.entry.nwo, [...(chatByRepo.get(j.entry.nwo) || []), [j.entry.id, { at: now, exAt: now }]]);
  }
  for (const [nwo, patches] of byRepo) workWriteMarks(nwo, patches);
  for (const [nwo, patches] of chatByRepo) workWriteChatSeen(nwo, patches);
}

/* The parks and un-parks this document shows that the marks have not seen (`workParkPatches`), written once per repository. */
function workTrackParks() {
  const entries = workEntries(work.doc, key => answeredGates.has(key));
  const now = workServerNow();
  for (const repo of workRepos()) {
    if (repo.error) continue;
    const mine = entries.filter(e => e.nwo === repo.nwo);
    const patches = workParkPatches(mine, workMarks(repo.nwo), now);
    if (patches.length) workWriteMarks(repo.nwo, patches);
  }
}

/* The actions on new rows (ask about all, read all, 「処理したら次へ」) are there while something is new in the tasks' list. */
function renderWorkTools() {
  const tools = wk('wk-list-tools');
  if (tools) tools.hidden = nav.list === 'review' || workNewShown() === 0;
}

/* The column shows one of the two lists, by the rail's entry chosen: which is shown, and what belongs to one only (the request
   button and the filter are the tasks'; the dot is the other's). */
function renderWorkTabs() {
  const others = nav.list === 'review';
  markRail();
  wk('wk-task-scroll').hidden = others;
  wk('ov-scroll').hidden = !others;
  // What belongs to the tasks' list only: the place to ask for a task, the filter and the actions on new rows.
  wk('wk-ask').hidden = others;
  renderWorkTools();
  renderOthersStaleDot();
}

/* Folds or opens a group, with its body sliding in or out. Folding animates first and then renders, as the body is gone from the markup
   once folded; opening renders first and then animates the new body. Without motion (reduced motion, or no Element.animate) it is just
   the toggle. The inline overflow lives only as long as the animation: the stylesheet must not set it on a group (see my-work-row-html.css). */
let workFoldBusy = false;
function toggleWorkFold(key) {
  const apply = () => {
    const at = prefs.workFolded.indexOf(key);
    if (at >= 0) prefs.workFolded.splice(at, 1); else prefs.workFolded.push(key);
    savePrefs();
    renderWorkList();
  };
  const bodyOf = () => wk('wk-list').querySelector(`[data-wk-g="${CSS.escape(key)}"] > .wk-body`);
  if (workFoldBusy) return;
  if (typeof Element.prototype.animate !== 'function' || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return apply();
  const css = getComputedStyle(document.documentElement);
  const duration = parseFloat(css.getPropertyValue('--md-sys-motion-spring-fast-spatial-duration')) || 350;
  // An engine that cannot parse the spring's linear() would make animate() throw: it gets a plain ease.
  const spring = css.getPropertyValue('--md-sys-motion-spring-fast-spatial').trim();
  const easing = spring && CSS.supports('transition-timing-function', spring) ? spring : 'ease';
  const run = (el, from, to, done) => {
    el.style.overflow = 'hidden';
    const anim = el.animate([from, to], { duration, easing });
    let ended = false;
    const end = () => {
      if (ended) return;
      ended = true;
      el.style.overflow = '';
      workFoldBusy = false;
      done();
    };
    workFoldBusy = true;
    anim.onfinish = end;
    anim.oncancel = end;
  };
  if (!prefs.workFolded.includes(key)) {
    // Closing: the body shrinks away, then the list is drawn without it (also when the list was drawn again meanwhile and the body is gone).
    const body = bodyOf();
    if (!body) return apply();
    // What is inside is about to go: it takes no focus while it shrinks, and focus inside it moves to the fold button.
    if (body.contains(document.activeElement)) wk('wk-list').querySelector(`[data-wk-fold="${CSS.escape(key)}"]`)?.focus();
    body.inert = true;
    return run(body, { height: `${body.offsetHeight}px`, opacity: 1 }, { height: '0px', opacity: 0 }, apply);
  }
  // Opening: the list is drawn with the body, which then grows from nothing.
  apply();
  const body = bodyOf();
  if (body) run(body, { height: '0px', opacity: 0 }, { height: `${body.scrollHeight}px`, opacity: 1 }, () => {});
}

wk('wk-list').addEventListener('click', e => {
  let b;
  if (e.target.closest('[data-wk-read-all]')) return workReadAll();
  if ((b = e.target.closest('[data-wk-fold]'))) {
    return toggleWorkFold(b.dataset.wkFold);
  }
  if ((b = e.target.closest('[data-wk-wake]'))) {
    const c = work.hubsByKey.get(b.dataset.wkWake);
    return c && !b.disabled && wakeHub(c.hub, c.wakeBase);
  }
  if ((b = e.target.closest('[data-hub-title-read]'))) {
    const h = workHubOfSlug(b.dataset.hubTitleRead);
    return h && !b.disabled && readHubTitle(h, workHubBase(h.slug));
  }
  if ((b = e.target.closest('[data-wk-clean]'))) {
    return workCleanClicked(b, work.rowsByKey);
  }
  if ((b = e.target.closest('[data-wk-start]'))) {
    const c = work.hubsByKey.get(b.dataset.wkStart);
    return c && !b.disabled && workHubStart(c);
  }
  if ((b = e.target.closest('[data-wk-hand-over-cancel]'))) {
    const c = work.hubsByKey.get(b.dataset.wkHandOverCancel);
    return c && !b.disabled && hubHandOverCancel(c.hub, c.wakeBase);
  }
  if ((b = e.target.closest('[data-wk-hub]'))) {
    const c = work.hubsByKey.get(b.dataset.wkHub);
    return c && workChooseRow(c);
  }
  if ((b = e.target.closest('[data-wk-parent]'))) return selectWorkParent(b.dataset.wkParent);
  if ((b = e.target.closest('.wk-row[data-wk]'))) {
    const r = work.rowsByKey.get(b.dataset.wk);
    return r && workChooseRow(r);
  }
});

/* A row chosen with a click, or with Enter on it (a button's Enter is a click): selected, and its terminal (or its chat, in the terminal's place) takes the keyboard, so the
   person can type at once. A terminal of this session already up is focused now; one still to be mounted or loaded asks `focusFor`
   when xterm is ready (syncTermSlot). Set after selecting, as drawing the selection may refocus the row, which clears it (shortcuts.js). */
function workChooseRow(r) {
  // Choosing a row explicitly counts as the person opening it (even if it was auto-selected before).
  work.autoSeenKey = null;
  selectWorkRow(r);
  queueMicrotask(workCheckVisibleSeen);
  if (!r.s?.id) return;
  if (typeof isCoarsePointer === 'function' && isCoarsePointer()) {
    workTerm.focusFor = null;
    if (!document.querySelector?.('#wk-term-chat .pc')) {
      const ph = wk('wk-term-ph');
      const target = ph && !ph.hidden ? (ph.querySelector?.('button:not(:disabled)') || ph) : wk('wk-term-host');
      target?.focus?.({ preventScroll: true });
    }
    return;
  }
  const subject = `${r.board}/${r.s.id}`;
  workTerm.focusFor = subject;
  // The chat is already in the terminal's place (selecting may have opened it): it takes the keyboard instead.
  if (workTermMayTakeFocus() && personaChatTakeFocus(subject)) {
    workTerm.focusFor = null;
    return;
  }
  if (workTerm.taskId === subject && workTerm.term && workTerm.ended == null && workTermMayTakeFocus() && workTerm.term.focus()) {
    workTerm.focusFor = null;
  }
}

/* Start a hub from its row, once at a time per hub; the list follows when the board answers. */
const workStarting = new Set();
async function workHubStart(c) {
  if (workStarting.has(c.key)) return;
  workStarting.add(c.key);
  try { await hubStartAt(c.wakeBase, c.hub.id, c.hub.key); } finally { workStarting.delete(c.key); }
  refreshWork(true);
}

wk('wk-list').addEventListener('change', e => {
  if (!e.target.matches('[data-wk-advance]')) return;
  prefs.reviewNext = e.target.checked;
  savePrefs();
  // The other headers that have the box follow.
  renderWorkList();
});

/* A gate on the selected row was answered or closed (`gateAnswered`, decide.js): with 「処理したら次へ」 on, the next row of 新着 opens,
   by replacing the address, so that going back leaves the list and does not step through what was just answered. */
function workAdvanceAfter(key) {
  if (!prefs.reviewNext || view !== 'work' || !work.doc) return;
  // The task's 「拡大」 dialog goes on to the task's next gate itself, and stays open when there is none.
  if (cardDialogTaskOpen()) return;
  const id = workSelectedId(workSelected());
  const entry = id && work.entries.get(id);
  // Only a gate of the row on screen: another row's was not what the person was working through.
  if (!entry || !entry.items.some(i => i.kind === 'gate' && i.key === key)) return;
  // Another gate still open on it: that is what the person goes on with, here.
  if (entry.items.some(i => i.kind === 'gate' && i.key !== key && !answeredGates.has(i.key))) return;
  const fresh = [...workJudge()].filter(([, j]) => j.cls === 'new').map(([k]) => k);
  const next = workNextNew(work.newOrder, id, fresh);
  if (!next) return;
  const { rows, turns } = workListRows();
  const row = [...rows, ...turns].find(r => r.id === next);
  if (row) selectWorkRow(row, { replace: true });
}

/* ── 離れていた間に (#556) ── */

/* A time as the timeline says it: `when` in the reader's time, `ago` as the hover. */
const workAwayAt = secs => `<span class="at" title="${esc(ago(secsStamp(secs)))}">${esc(when(secsStamp(secs)))}</span>`;

/* The block of 離れていた間に: the last thing the person did, when they left, what happened since, and what the task waits on
   now. `m` is `workAwayModel` or `workParentAway` (which has no `left`); `who` of a line is a child's title, for a parent.
   `heading` false leaves out the title, for a place that names the block itself. */
function workAwayHtml(m, now, heading = true) {
  const li = (at, html, cls = '') => `<li${cls ? ` class="${cls}"` : ''}>${at}<div class="what">${html}</div></li>`;
  const who = ev => ev.title ? `<span class="wk-away-who">${esc(ev.title)}</span>` : '';
  const items = [];
  if (m.last) items.push(li(workAwayAt(m.last.at), `<div>${who(m.last)}最後にしたこと — ${esc(m.last.text)}</div>`, 'last'));
  if (m.left != null && now != null) items.push(li(workAwayAt(m.left), `<div>${esc(agoLabel(minutesSince(m.left, now)))}に離れた</div>`, 'left'));
  if (m.events.length) for (const ev of m.events) items.push(li(workAwayAt(ev.at), `<div>${who(ev)}${esc(workAwayText(ev))}</div>`));
  else items.push(li('<span class="at"></span>', '<div class="tp-muted">離れていた間の動きはありません</div>'));
  if (m.more) items.push(li('<span class="at"></span>', `<div class="tp-muted">${esc(`ほか ${m.more} 件`)}</div>`));
  if (m.now) items.push(li('<span class="at">いま</span>', `<div>${esc(m.now)}</div>`, 'now'));
  return `${heading ? secTitle('離れていた間に') : ''}<ol class="timeline wk-away-list">${items.join('')}</ol>`;
}

/* The block above a task's or a session's タスクサマリ: filled into #tp-away, which the page keeps, and hidden unless the work
   view has a task or session the person has left or acted on. `sel` is { task, sess, all } (`all` the gates of the task, answered
   ones too), or null. */
function renderWorkAway(sel) {
  const el = tp('tp-away');
  if (!el) return;
  let html = '';
  const id = view === 'work' && sel ? workSelectedId(workSelected()) : null;
  const e = id ? work.entries.get(id) : null;
  if (e && !e.isHub && work.doc) {
    const m = workAwayModel(e, workMarks(e.nwo)[e.id], sel.all || [], workServerNow(),
      // What happens while the row is open is this visit's, not what was missed.
      work.open?.id === e.id ? work.open.at : Infinity);
    if (m) html = `<div class="m3-filled-card wk-away-card">${workAwayHtml(m, workServerNow())}</div>`;
  }
  if (el.dataset.sig === html) return;
  el.dataset.sig = html;
  el.innerHTML = html;
  el.hidden = !html;
}

/* The same for a parent, over its children, as the markup of its detail's 離れていた間に ('' when there is nothing). A child is the
   entry of a task whose parent this is; a merged child with no row is read from its PR's time and the mark its row had, which is
   pruned a week after it merges. Opening a parent writes no marks: each child is judged by its own. */
function workParentAwayHtml(p) {
  const marks = workMarks(p.repo.nwo);
  const entries = [...work.entries.values()].filter(e => e.nwo === p.repo.nwo && !e.isHub && e.task?.parent === p.key);
  const kids = entries.map(e => ({ title: e.task.title || e.ref, entry: e, mark: marks[e.id] }));
  for (const c of p.children || []) {
    if (c.progress !== 'merged' || entries.some(e => e.board === c.hub && e.task.id === c.id)) continue;
    kids.push({ title: c.title || `#${c.id}`, entry: null, mark: marks[`${c.hub}/${c.id}`], mergedAt: awaySecs(c.prTurnAt) });
  }
  const m = workParentAway(kids, workServerNow());
  return m ? workAwayHtml({ ...m, left: null }, workServerNow(), false) : '';
}

/* ── the parent's detail dialog ── */

const workRepoName = nwo => (nwo || '').split('/').pop() || nwo;

/* The groups of a parent's detail for `tocDialogHtml`: 概要 (the issue, how far it is, every child), 離れていた間に and 操作. The page
   gives what it knows as arguments: `rowOf(child)` the child's row or null, `stateOf(child)` its session's state or null, `away` the
   markup of 離れていた間に ('' for none), `served` whether this server has the parent's hub's board. */
function parentDetailGroups(p, { rowOf = () => null, stateOf = () => null, away = '', served = true } = {}) {
  const children = p.children || [];
  const link = httpUrl(p.url);
  const inStack = c => !!c.on || children.some(x => x.on === c.id && x.onHub === c.hub);
  const root = p.stacked ? children.find(inStack) : null;
  const step = c => {
    const st = stateOf(c);
    const [cls, label] = WORK_PROGRESS[c.progress] || WORK_PROGRESS['not-started'];
    const after = afterText(afterTitlesOf(children, c, x => rowOf(x)?.task?.title || x.title));
    return `<li><span class="seg ${cls}" role="img" aria-label="${esc(label)}" title="${esc(label)}"></span>${st ? workGlyphHtml(st) : ''}<span>${esc(rowOf(c)?.task?.title || c.title || `#${c.id}`)}</span>${c.branch ? `<span class="base">${esc(c.branch)}</span>` : ''}${after ? `<span class="base">${esc(after)}</span>` : ''}</li>`;
  };
  const list = children.length
    ? `<ul class="wk-stack-list">${root?.base ? `<li><span class="base">${esc(root.base)} ←</span></li>` : ''}${children.map(step).join('')}</ul>`
    : '<p class="tp-muted">子タスクはまだありません</p>';
  const overview = `<div class="wk-overview">${link ? `<p><a href="${esc(link)}" target="_blank" rel="noopener noreferrer">GitHub で開く</a></p>` : ''}`
    + `<div class="wk-ov-bar">${workBarHtml(p)}<span class="wk-ov-n">${workProgressHtml(p)}</span></div>`
    + `${list}</div>`;
  const nextWhy = served ? '' : 'この hub のボードはこのサーバーにありません';
  const actions = `<div class="tp-gate-actions"><button type="button" class="btn-m3-tonal" data-pd-act="next"${nextWhy ? ' disabled' : ''} title="${esc(nextWhy || 'adj send --kind next (着手を促す)')}">`
    + `<span class="material-symbols-outlined" style="font-size:16px;" aria-hidden="true">bolt</span><span>次を着手させる</span></button>`
    + (link ? `<button type="button" class="btn-m3-tonal" data-pd-act="add-child"><span class="material-symbols-outlined" style="font-size:16px;" aria-hidden="true">add</span><span>子タスクを足す</span></button>` : '')
    + '</div>';
  return [
    { key: 'overview', icon: 'info', label: '概要', html: overview },
    { key: 'away', icon: 'history', label: '離れていた間に', html: away || '<p class="tp-muted">離れていた間の動きはありません</p>' },
    { key: 'actions', icon: 'bolt', label: '操作', html: actions },
  ];
}

/* The head and the body of the detail of the parent `p` (with its repository), as the page has it now. */
function parentDetailParts(p) {
  const rowOf = c => (p.repo?.rows || []).find(r => r.board === c.hub && r.task?.id === c.id) || null;
  const stateOf = c => {
    const r = rowOf(c);
    return r?.session ? sessionState(r.session, { now: work.doc?.now, repo: p.repo.nwo, hubs: p.repo.hubs || [], sessions: [] }) : null;
  };
  const key = `parent:${nav.board}/${p.key}`;
  const persona = workParentPersona(p);
  return tocDialogHtml({
    lead: personaAssigneeHtml(persona, {
      nwo: p.repo?.nwo || '', token: TOKEN, open: personaOpenKeys.has(key),
      character: personaCharacterOf(persona, work.doc?.personaCharacters),
    }),
    sub: [workRepoName(p.repo?.nwo), p.number ? `親 Issue #${p.number}` : '', p.stacked ? 'stack' : ''],
    title: `${p.number ? `#${p.number} ` : ''}${p.title || p.key}`,
    now: workProgressText(p),
    groups: parentDetailGroups(p, { rowOf, stateOf, away: workParentAwayHtml(p), served: boards.some(b => b.slug === p.hub) }),
    idPrefix: 'pd',
  });
}

/* ── widths ── */

bindWidthHandle(wk('list-resize'), {
  read: () => prefs.listWidths[listWidthKey(listWidthView())], min: LIST_W.min, max: () => LIST_W.max, reset: LIST_W.def,
  at: x => x - wk('nav-rail').offsetWidth,
  apply: w => { prefs.listWidths[listWidthKey(listWidthView())] = w; document.body.style.setProperty('--list-w-set', `${w}px`); },
});

/* The sidebar beside the board: as wide as the person made it, within what the window leaves the board (320px and the columns before it). */
bindWidthHandle(wk('board-side-resize'), {
  read: () => prefs.boardSideWidth, min: 360, max: () => Math.min(1400, Math.max(360, innerWidth - wk('nav-rail').offsetWidth - wk('side-list').offsetWidth - 320)),
  reset: 640, dir: -1,
  at: x => innerWidth - x,
  apply: w => { prefs.boardSideWidth = w; document.body.style.setProperty('--board-side-w', `${w}px`); },
});
wk('board-side-close').addEventListener('click', () => go({ task: null, pane: 'detail' }));

registerView('work-view', { render: () => renderWorkView() });
