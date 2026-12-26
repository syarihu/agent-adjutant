/* ── いまの仕事: the work under way in every repository, in one list ─────────────────────────────
   Left, the list (`/api/work`, one document for the whole server); middle, the terminal of the
   selected session; right, the body's own task panel, on the board of what was selected. The list
   keeps its own data apart from `state`: `state` is the selected board's, which is what the panel's
   actions and the terminal's socket belong to (`BASE`), and it is empty while nothing is selected.
   The first half is pure (it reads the work document and returns); the second draws. */

const wk = id => document.getElementById(id);

/* The states a session is listed in. A worker that is gone (none, ended) is not work under way: a
   PR whose worker is gone is not here. */
const WORK_LISTED = ['waiting', 'permission', 'working', 'idle', 'unknown', 'done', 'failed', 'stopped', 'restarting'];
const WORK_RUNNING = ['working', 'idle', 'unknown', 'restarting'];
/* What a child of a parent is, as the server's `progress` says: the class of its segment and its words. */
const WORK_PROGRESS = {
  merged: ['merged', 'マージ済み'],
  done: ['done', '完了'],
  closed: ['closed', 'クローズ'],
  pr: ['pr', 'PR あり'],
  working: ['working', '作業中'],
  'not-started': ['not-started', '未着手'],
};
/* The icon of a state: Material Symbols name, then the label read aloud. Colours are the stylesheet's (my-work.css). */
const WORK_GLYPH = {
  waiting: ['hourglass_top', '確認待ち'],
  permission: ['front_hand', '入力待ち'],
  working: ['progress_activity', '作業中'],
  restarting: ['progress_activity', '再起動中'],
  done: ['check_circle', '待機中'],
  failed: ['error', 'エラー'],
  stopped: ['warning', '停止'],
  idle: ['pause_circle', '待機中（出力なし）'],
  unknown: ['visibility_off', '状態不明'],
  seen: ['check_circle', '確認済み'],
  parked: ['schedule', '置いている'],
  ended: ['warning', '動いていない'],
  none: ['warning', '動いていない'],
};
const WORK_SUBAGENTS_SHOWN = 4;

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
};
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
function workTermMayTakeFocus(active = document.activeElement, dialogOpen = dialogStack.isOpen()) {
  if (dialogOpen) return false;
  return !active || active === document.body
    || !!active.closest?.('.adj-terminal, #wk-list .wk-row[data-wk], #wk-list [data-wk-hub]');
}

/* ── what the document says ── */

const workRepos = () => work.doc?.repos || [];

/* The board a row opens on: its own when this server has that board, else the repository's carrier, which lists
   what the board would have (the panel then says the task's board is not here). Before the boards are known, the row's own. */
const workBoardOf = (repo, board) => !boards.length || boards.some(b => b.slug === board) ? board : repo.carrier;

/* A parent by its key, with the repository it is in. */
function workParentOf(key) {
  for (const repo of workRepos()) {
    const p = (repo.parents || []).find(x => x.key === key);
    if (p) return { ...p, repo };
  }
  return null;
}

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

/* Whether the task a row is on has its PR merged (a session with no task: its branch's). */
const workMerged = r => r.task ? r.task.prState === 'merged' : r.s?.branchPr?.state === 'merged';

/* The rows of the list: every session the document lists whose state is work under way, each with the
   session as the page reads it (a gate answered here is not waited on again). */
function workRows(doc = work.doc) {
  const out = [];
  for (const repo of doc?.repos || []) {
    const data = { now: doc.now, repo: repo.nwo, hubs: repo.hubs || [], sessions: [] };
    for (const r of repo.rows || []) {
      let s = r.session;
      if (s.waiting && answeredGates.has(`${s.waiting.slug}/${s.waiting.id}`)) s = { ...s, waiting: null };
      const st = sessionState(s, data);
      const isHub = s.kind === 'hub';
      // A task whose PR is merged is listed after its worker has gone, so that its worktree can be cleaned up from the row.
      if (!WORK_LISTED.includes(st) && !(!isHub && workMerged({ task: r.task, s }))) continue;
      const ref0 = r.task ? r.task.id : isHub ? HUB_REF + s.id : SESS_REF + s.id;
      const board = workBoardOf(repo, r.board);
      // A task whose board is not served is read on the carrier, where a bare task id names the
      // repository's own task: the session opens instead.
      const ref = r.task && board !== r.board ? SESS_REF + s.id : ref0;
      out.push({ id: `${r.board}/${ref0}`, key: `${board}/${ref}`, raw: `${repo.nwo}/${r.board}`, hubSlug: r.board, board, ref, repo, nwo: repo.nwo, s, st, data, task: r.task || null, isHub, persona: r.persona || null });
    }
  }
  // One row to a task: its best session.
  const best = new Map();
  for (const r of out) {
    if (!r.task) continue;
    const k = `${r.raw}/${r.task.id}`;
    if (!best.has(k) || workBetter(r.s, best.get(k).s)) best.set(k, r);
  }
  return out.filter(r => !r.task || best.get(`${r.raw}/${r.task.id}`) === r);
}

/* Which of two sessions of one task is the one to show: a live one over one that is gone, then the one heard from last. */
function workBetter(a, b) {
  if (!!a.present !== !!b.present) return !!a.present;
  return (a.agentSession?.updatedAt || a.phaseAt || 0) > (b.agentSession?.updatedAt || b.phaseAt || 0);
}

/* ── what is new and what was read ── */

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

/* When something last happened to an entry, for ordering: the newest of its items. */
const workNewest = r => Math.max(0, ...(r.live || []).map(i => i.since).filter(Number.isFinite));

/* A row for an entry the list has no session row for: a task that waits on the person with nothing running, or a session
   the list does not show (one that is gone). */
function workTurnRow(e, judged, repo) {
  // The board and ref as `workRows` resolves them: a board this server does not serve is read on the carrier, where the
  // session (if any) is what opens.
  const board = workBoardOf(repo, e.board);
  const ref = board !== e.board && e.session ? SESS_REF + e.session.id : e.ref;
  const gate = e.items.some(i => i.kind === 'gate');
  const parkedOnly = !gate && e.items.every(i => i.kind === 'parked');
  return {
    id: e.id, key: `${board}/${ref}`, raw: `${repo.nwo}/${e.board}`, hubSlug: e.board, board, ref, repo, nwo: repo.nwo,
    s: {}, st: gate ? 'waiting' : parkedOnly ? 'parked' : 'done', data: { now: work.doc.now, repo: repo.nwo, hubs: repo.hubs || [], sessions: [] },
    task: e.task, isHub: e.isHub, turn: true, entry: e, cls: judged.cls, live: judged.live, away: judged.away,
  };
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
  if (typeof clearPersonaChat === 'function') clearPersonaChat();
  const open = work.open;
  work.open = null;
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
// Another tab of this browser marked something: the list and the count follow.
window.addEventListener('storage', e => {
  if (e.key != null && !e.key.startsWith(WORK_SEEN_PREFIX) && e.key !== OTHERS_SEEN_KEY) return;
  if (view === 'work') { renderWorkList(); renderOthersList(); }
  renderWorkBadge();
});

/* A row's place among the others in its group: the order the tasks were made in (a task's id begins with the time it was made), then
   sessions with no task by key. Nothing that changes while a row is alive is in it, neither its state nor a restart's start time, so a row
   does not move and what waits on the person is not pulled to the top (the TODO does that). */
function workRowOrder(a, b) {
  const made = r => r.task ? `0${r.task.id}` : `1${r.key}`;
  return made(a) < made(b) ? -1 : made(a) > made(b) ? 1 : (a.key < b.key ? -1 : a.key > b.key ? 1 : 0);
}
/* How a state sorts, for the counts a folded heading gives. */
const workStateOrder = st => STATE_ORDER[st] ?? STATE_ORDER.done;
const WORKS_ON_PERSON = r => r.st === 'waiting' || r.st === 'permission';

/* The repositories 「いまの仕事」 lists: one with something under way (a running session, a running hub) or waiting on the
   person (新着, a gate, a permission prompt, a parked task or a PR), one whose hub has requests it has not read (its row says so and starts it), one with a merged task to clean up, one that could not be read, and the one holding the selection.
   An idle one is left out and comes back on its own; its board and the hub panel still list it. */
function workListedRepos(repos, rows, turns, chipsByRepo, keep = null) {
  const on = new Set();
  // A done or failed row the person has read no longer keeps its repository listed (#600); a gate, a permission wait, a park or a
  // PR still does, read or not.
  const open = r => (r.live || []).some(i => i.kind !== 'done' && i.kind !== 'failed');
  for (const r of [...rows, ...turns]) if (r.cls || WORKS_ON_PERSON(r) || WORK_RUNNING.includes(r.st) || open(r) || workMerged(r)) on.add(r.repo);
  for (const repo of repos) {
    if (repo.error || repo === keep || (chipsByRepo.get(repo) || []).some(c => c.s.present || c.waits > 0 || c.hub?.requestsUnseen > 0)) on.add(repo);
  }
  return on;
}

/* What 「いまの仕事」 draws of the document: the rows, turns, hub chips and repositories of the listed ones only. */
function workListedView(repos, rows, turns, chipsByRepo, keep = null) {
  const listed = workListedRepos(repos, rows, turns, chipsByRepo, keep);
  const mine = new Map([...chipsByRepo].filter(([repo]) => listed.has(repo)));
  return { rows: rows.filter(r => listed.has(r.repo)), turns: turns.filter(r => listed.has(r.repo)),
    chipsByRepo: mine, chips: [...mine.values()].flat(), repos: repos.filter(r => listed.has(r)) };
}

/* The list as a tree: repository → hub → task, with the rows that belong to no parent issue under the repository's own hub. A
   row is here wherever its state puts it, new or not, as is a task with nothing running (a turn row). A hub is the head of its
   group, a row drawn above the tasks it runs: the repository's own heads the group of the rows with no parent issue (that group goes
   first), and a parent task's heads the group of that parent; a parent-task hub no parent group takes is a row of the own group. A parent has a group only while a parent-task hub that runs it is
   running: otherwise (that includes a parent no parent-task hub runs, whose children the repository's hub carries, and a parent the
   repository does not list) its children are rows of the own group, each carrying `of` (the parent) so the row can say whose it is,
   and the group is back when the hub runs. A
   node is `{ key, kind, label…, rows }` where `rows` are all the task rows below it (a hub is not one), `items` what it holds in
   order (rows and nodes), `head` the hub row that heads it (none: the heading says what it is) and `hubs` the chips on its heading,
   shown while it is folded. With `headings: false` (one repository chosen) the repository's nodes are returned without it. */
function workTreeByParent(rows, chipsByRepo = new Map(), repos = workRepos(), { headings = true } = {}) {
  const repoNodes = [];
  for (const repo of repos) {
    const mine = rows.filter(r => r.repo === repo && !r.isHub);
    const chips = chipsByRepo.get(repo) || [];
    if (!mine.length && !chips.length) continue;
    const items = [];
    const byParent = new Map();
    const loose = [];
    // The parent a row belongs to: the one the hub whose board holds it runs (a task asked of a parent-task hub carries no `parent` of
    // its own), else the parent the task names.
    const hubParent = r => {
      const hub = r.hubSlug && (repo.hubs || []).find(h => h.slug === r.hubSlug && h.parent);
      const runs = hub ? (repo.parents || []).filter(p => p.hub === hub.slug) : [];
      return (runs.find(p => p.key === hub.key) || (runs.length === 1 ? runs[0] : null))?.key || null;
    };
    for (const r of mine) {
      const key = hubParent(r) || r.task?.parent;
      if (key) byParent.set(key, [...(byParent.get(key) || []), r]);
      else loose.push(r);
    }
    const parentNodes = [];
    for (const [key, list] of byParent) {
      const found = (repo.parents || []).find(p => p.key === key);
      const parent = found || { missing: true, key, url: key, children: [], total: list.length, merged: 0, stacked: false, hub: repo.carrier };
      list.sort(workRowOrder);
      parentNodes.push({ key: `parent:${repo.nwo}/${key}`, kind: 'parent', parent: { ...parent, repo }, rows: list, items: list.map(row => ({ row, place: 'tree' })), hubs: [], head: null });
    }
    const left = new Set(workPlaceHubChips(chips, parentNodes));
    // A parent has a group only while a parent-task hub that runs it is running: a parent grouped by nobody (its children are carried by
    // the repository's hub, or the repository does not list it) would be a heading with a bar and no hub to act on. Its children are
    // listed with the rows of the repository's hub, each marked with the parent, and a chip it took (the hub still waits on the person,
    // or has unread requests) goes back to the pool to be a named row of that group.
    // The hub is judged by its slug, whatever the chip's key: that slug names the hub that runs the parent's children.
    const running = node => chips.some(c => c.hub.parent && c.hub.slug === node.parent.hub && workHubRunning(c));
    // A parent the repository does not list takes the carrier's slug for its hub, which may be a running parent-task hub's board
    // that runs other parents: it says nothing about who runs this one.
    const dissolved = n => n.parent.missing || !running(n);
    const marks = new Map();
    // Judged once per parent: a restart that runs out between two reads of the clock must not leave a parent's rows in neither place.
    const kept = [];
    for (const node of parentNodes) {
      if (!dissolved(node)) { kept.push(node); continue; }
      for (const c of node.hubs) left.add(c);
      for (const row of node.rows) { loose.push(row); marks.set(row, node.parent); }
    }
    // The hub that runs a parent heads its group, ahead of the tasks however they sort.
    for (const node of kept) node.head = node.hubs[0] || null;
    const own = chips.find(c => !c.hub.parent) || null;
    // In the order of `chips` (the own hub, then the parent-task hubs by key), whichever way a chip came to be left over.
    const others = chips.filter(c => left.has(c) && c !== own);
    loose.sort(workRowOrder);
    // The group of the rows with no parent: the repository's hub heads it, then the parent-task hubs no parent group took, then the rows.
    if (loose.length || own || others.length) {
      items.push({ key: `none:${repo.nwo}`, kind: 'hub', hub: own, head: own, hubs: own ? [own] : [], rows: loose,
        items: [...others.map(row => ({ row, place: 'tree', named: true })), ...loose.map(row => ({ row, place: 'tree', ...(marks.has(row) ? { of: marks.get(row) } : {}) }))] });
    }
    items.push(...kept);
    repoNodes.push({ key: `repo:${repo.nwo}`, kind: 'repo', nwo: repo.nwo, rows: mine, items, hubs: own ? [own] : [] });
  }
  return headings ? repoNodes : repoNodes.flatMap(n => n.items);
}

/* How many of the children the board does not list the tracker has closed, as the server's `closed` says. Missing is none,
   and it is held to what is unlisted: the bar and the text must not stand for more children than the total. */
function workClosed(p) {
  const rest = Math.max((p.total || 0) - (p.children || []).length, 0);
  const closed = Number.isFinite(p.closed) ? p.closed : 0;
  return Math.min(Math.max(closed, 0), rest);
}

/* The children of a parent as the bar draws them: a segment each for listed children, then up to two segments for the
   unlisted remainder, each as wide as that many children (`grow` is how many): the ones the tracker has closed, then the
   ones not started. So the bar stands for the whole total however large it is. The gaps between those children are part
   of a segment's width; `workBarHtml` adds them. */
function workSegments(p) {
  const segs = (p.children || []).map(c => ({ cls: WORK_PROGRESS[c.progress]?.[0] || 'not-started', title: `${c.id} ${WORK_PROGRESS[c.progress]?.[1] || ''}` }));
  const rest = (p.total || 0) - segs.length;
  const closed = workClosed(p);
  if (closed > 0) segs.push({ cls: 'closed', title: `クローズ ${closed} 件`, grow: closed });
  if (rest - closed > 0) segs.push({ cls: 'not-started', title: `未着手 ${rest - closed} 件`, grow: rest - closed });
  return segs;
}

/* How many children are in each state the bar colours, counted as the bar draws them (a child's own `progress`, never the
   server's merged count, which also counts a cancelled child whose PR is merged), with the total the bar stands for. The
   closed ones are the unlisted children the tracker has closed, as many as the bar draws. What is left of the unlisted is
   not started, so that state is the remainder and is not counted here. */
const WORK_COUNTED = [['merged', 'マージ'], ['done', '完了'], ['closed', 'クローズ'], ['pr', 'PR'], ['working', '作業中']];
function workProgressCounts(p) {
  const children = p.children || [];
  const n = { merged: 0, done: 0, closed: workClosed(p), pr: 0, working: 0 };
  for (const c of children) if (c.progress in n && c.progress !== 'closed') n[c.progress]++;
  return { n, total: Math.max(p.total || 0, children.length) };
}

/* How far a parent's children have got, in words: `5 マージ · 3 完了 · 19 クローズ · 8 PR · 6 作業中 / 42`, the states with none left out. */
function workProgressText(p) {
  const { n, total } = workProgressCounts(p);
  const parts = WORK_COUNTED.filter(([k]) => n[k]).map(([k, word]) => `${n[k]} ${word}`);
  return `${parts.length ? `${parts.join(' · ')} ` : '0 '}/ ${total}`;
}

/* The same, with a dot of the bar's colour before each state. */
function workProgressHtml(p) {
  const { n, total } = workProgressCounts(p);
  const parts = WORK_COUNTED.filter(([k]) => n[k]).map(([k, word]) => `<i class="wk-dot ${k}" aria-hidden="true"></i>${esc(`${n[k]} ${word}`)}`);
  return `${parts.length ? `${parts.join(' · ')} ` : '0 '}/ ${esc(String(total))}`;
}

/* The progress bar of a parent: one segment per listed child, and a wider segment for each part of the unlisted remainder
   (closed, not started). A remainder segment is as wide as `grow` children *including the gaps between them*: a plain
   flex-grow would leave it narrower, because those gaps are not drawn when it is one segment. So its basis is that many
   gaps, and the free space left over is shared by the total, which gives every child the same width. The basis is capped
   at half of what the gaps between all the segments leave of the bar: with a huge total the gaps alone do not fit, and an
   uncapped basis would take all the free space and shrink the listed children to nothing. With two remainder segments the
   half is split between them by `grow`, so together they take no more than one segment would. */
function workBarHtml(p) {
  const segs = workSegments(p);
  const remainder = segs.reduce((sum, x) => sum + (x.grow || 0), 0);
  const gaps = segs.length - 1;
  const style = x => {
    if (!(x.grow > 1)) return '';
    const share = x.grow === remainder ? '' : ` * ${x.grow} / ${remainder}`;
    return ` style="flex:${x.grow} 1 min(calc(${x.grow - 1} * var(--wk-gap)), calc((100% - ${gaps} * var(--wk-gap)) / 2${share}))"`;
  };
  return `<span class="wk-bar" role="img" aria-label="${esc(workProgressText(p))}">${segs.map(x => `<i class="${x.cls}" title="${esc(x.title)}"${style(x)}></i>`).join('')}</span>`;
}

/* The board a selection of `p` opens on: the hub that runs it when this server has its board, else the
   repository's board, which lists that hub's session too. */
const workParentBoard = p => p.repo ? workBoardOf(p.repo, p.hub) : p.hub;

/* The session the middle terminal shows for a parent: its hub's. */
function workParentSession(p) {
  const repo = p.repo;
  if (!repo) return null;
  return (repo.hubSessions || []).find(h => h.board === p.hub)?.session
    || (repo.rows || []).find(r => r.board === p.hub && r.session.kind === 'hub')?.session || null;
}

/* The persona of that hub, for the heading over its terminal. */
function workParentPersona(p) {
  const repo = p.repo;
  if (!repo) return null;
  return (repo.hubSessions || []).find(h => h.board === p.hub)?.persona
    || (repo.rows || []).find(r => r.board === p.hub && r.session.kind === 'hub')?.persona || null;
}

/* What a hub is doing, in words. A failed or unknown hub never reads as waiting: those are the states the person has to look at. */
const WORK_HUB_WORD = { working: '作業中', restarting: '作業中', done: '待機中', idle: '待機中', waiting: '待機中', permission: '待機中',
  failed: 'エラー', unknown: '状態不明', stopped: '動いていない', ended: '動いていない', none: '動いていない' };
const workHubWord = st => WORK_HUB_WORD[st] || '状態不明';

/* The hub of the work document with this slug, as its repository lists it. */
const workHubOfSlug = slug => workRepos().flatMap(r => r.hubs || []).find(h => h.slug === slug) || null;

/* Where a hub's own board answers: its route, or null when this server does not have that board. */
const workHubBase = slug => boards.some(b => b.slug === slug) ? `/b/${slug}` : null;

/* Whether a hub's chip stands for a running hub: its session is present, or the page restarted it and the new process has not shown yet. */
const workHubRunning = c => c.s.present || restartPending(hubRestarting.get(c.hub.id), c.s);

/* The hubs of a repository: its own first, then the parent-task hubs by key. Each has the shape of a row, and is the one object
   that stands for the hub in the list (as a row, and as the chip on a folded heading), so pressing it selects the hub as pressing
   its row did, and it says how many things wait on the person. A hub with no session in the document has no chip; an ended parent-task hub has none unless it waits. */
function workRepoHubChips(repo, now, judged) {
  const data = { now, repo: repo.nwo, hubs: repo.hubs || [], sessions: [] };
  const found = [...(repo.rows || []).filter(r => r.session.kind === 'hub').map(r => ({ r, parent: false })),
    ...(repo.hubSessions || []).map(r => ({ r, parent: true }))];
  const chips = [];
  for (const { r, parent } of found) {
    // `repo.hubs` says which hub it is; a session it does not list (the server falls back to the session's own key) still has a chip.
    const h = (repo.hubs || []).find(x => x.id === r.session.id) || { id: r.session.id, parent: parent || !!r.session.key, key: r.session.key ?? null, slug: r.board };
    let s = r.session;
    if (s.waiting && answeredGates.has(`${s.waiting.slug}/${s.waiting.id}`)) s = { ...s, waiting: null };
    // A hub that is not running reads as waiting while a gate is open on it (the server sets `waiting`): the chip says what it is.
    const state = sessionState(s, data);
    const st = !s.present && (state === 'waiting' || state === 'permission') ? restingState(s, data) : state;
    const ref = HUB_REF + s.id;
    const id = `${r.board}/${ref}`;
    const j = judged.get(id);
    const live = j?.live || [];
    if (h.parent && st === 'ended' && !live.length) continue;
    const board = workBoardOf(repo, r.board);
    // The wake goes to the hub's own board, so only a hub whose board this server has can be woken from here.
    const wakeBase = workHubBase(h.slug);
    chips.push({ id, key: `${board}/${ref}`, board, ref, repo, nwo: repo.nwo, hub: h, s, st, data, task: null, isHub: true, turn: false, persona: r.persona || null,
      entry: j?.entry || null, away: j?.away || 0, live, cls: j?.cls || null, waits: live.length, word: workHubWord(st), wakeBase });
  }
  const own = c => c.hub.parent ? 1 : 0;
  const key = c => c.hub.key ?? '';
  return chips.sort((a, b) => own(a) - own(b) || (a.hub.parent && (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0)));
}

/* The chips given to the parent headings that a parent-task hub runs, one chip to a parent (the one of that parent's own key
   when there is one); a chip no heading takes is returned, to go on the repository's. */
function workPlaceHubChips(chips, parentNodes) {
  const pool = [...chips];
  const give = (node, chip) => { pool.splice(pool.indexOf(chip), 1); node.hubs = [chip]; };
  const real = parentNodes.filter(n => !n.parent.missing);
  // By the parent's own key first, so two parents run by one hub slug each get the chip that belongs to them; then a chip with no key by slug.
  for (const node of real) {
    const chip = pool.find(c => c.hub.parent && c.hub.slug === node.parent.hub && c.hub.key === node.parent.key);
    if (chip) give(node, chip);
  }
  for (const node of real) {
    if (node.hubs.length) continue;
    // Only a chip with no key of its own: a keyed one that no parent matched goes on the repository's heading.
    const chip = pool.find(c => c.hub.parent && !c.hub.key && c.hub.slug === node.parent.hub);
    if (chip) give(node, chip);
  }
  return pool;
}

/* How many things the hubs below this node wait on the person with: what a folded heading says of them, as it hides their rows.
   A hub shown as a chip on this heading is not counted again, nor is one that is in the list twice. */
function workHiddenHubWaits(node) {
  const seen = new Set((node.hubs || []).map(c => c.key));
  let n = 0;
  const walk = items => {
    for (const it of items || []) {
      if (!it.row) walk(it.items);
      else if (it.row.isHub && !seen.has(it.row.key)) {
        seen.add(it.row.key);
        n += it.row.waits || 0;
      }
    }
  };
  walk(node.items);
  return n;
}

/* What the address selects: the row (or parent) and the session whose terminal is in the middle. */
function workSelected() {
  if (!work.doc || !nav.task || !nav.board || nav.board === 'all') return null;
  const ref = nav.task;
  if (isParentRef(ref)) {
    const parent = parentOfRef(ref);
    return parent ? { parent, session: workParentSession(parent), persona: workParentPersona(parent) } : null;
  }
  const board = panelSlug();
  for (const repo of workRepos()) {
    let found = null;
    for (const r of repo.rows || []) {
      if (workBoardOf(repo, r.board) !== board) continue;
      const mine = isHubRef(ref) ? r.session.kind === 'hub' && HUB_REF + r.session.id === ref
        : isSessRef(ref) ? r.session.id === sessIdOfRef(ref) : r.task?.id === ref;
      // Of several sessions of one task, the one the list shows.
      if (mine && (!found || workBetter(r.session, found.session))) found = r;
    }
    if (found) return { row: found, repo, session: found.session };
    // A gate that only has a row of its own: nothing to open beside it.
    if (isGateRef(ref)) {
      const slug = ref.slice(WORK_GATE_REF.length).split('/')[0];
      if (workBoardOf(repo, slug) === board) return { row: { board: slug, session: null, task: null }, repo, session: null };
    }
    // A task that waits on the person with nothing running: there is no session to show.
    if (!isHubRef(ref) && !isSessRef(ref)) {
      const t = (repo.turns || []).find(x => x.task?.id === ref && workBoardOf(repo, x.board) === board);
      if (t) return { row: { board: t.board, session: null, task: t.task }, repo, session: null };
    }
    if (isHubRef(ref)) {
      const h = (repo.hubSessions || []).find(x => workBoardOf(repo, x.board) === board && HUB_REF + x.session.id === ref);
      if (h) return { row: { board: h.board, session: h.session, task: null, persona: h.persona || null }, repo, session: h.session };
    }
  }
  return null;
}

const isGateRef = ref => typeof ref === 'string' && ref.startsWith(WORK_GATE_REF);

/* Whether the address names this row: its board and ref. */
const workIsSelected = r => !!nav.task && !!nav.board && nav.board !== 'all' && !isParentRef(nav.task) && r.board === nav.board && r.ref === nav.task;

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

/* `inner` puts the glyph in a box of its own, one em square, so a badge can stay still while only the glyph turns round its centre. */
const workGlyphHtml = (st, extra = '', icon = null, promptKind = null, inner = false) => {
  const [glyph, defLabel] = WORK_GLYPH[st] || WORK_GLYPH.idle;
  const label = st === 'permission' && promptKind === 'permission' ? '許可待ち' : defLabel;
  // In a badge the spinner is drawn as a ring, not the font's glyph: the glyph is not centred on its box, so it wobbles as it turns.
  const ring = inner && !icon && (st === 'working' || st === 'restarting');
  const text = ring ? '<span class="wk-glyph-in wk-spinner"></span>' : inner ? `<span class="wk-glyph-in">${icon || glyph}</span>` : (icon || glyph);
  return `<span class="material-symbols-outlined wk-glyph ${st}${extra}" role="img" aria-label="${esc(label)}" title="${esc(label)}">${text}</span>`;
};

const workPercent = n => Math.max(0, Math.min(100, Math.round(Number(n) || 0)));

/* The colour family of an agent's terminal icon, by the binary that runs it; one this page does not know is neutral. */
const WORK_AGENT_TONE = { claude: 'claude', 'claude-code': 'claude', codex: 'codex', agy: 'gemini', antigravity: 'gemini', gemini: 'gemini' };
const workAgentTone = agent => WORK_AGENT_TONE[String(agent || '').toLowerCase()] || 'other';

/* What kind of hub a row is, on its first line: a parent-task hub is named by its key where the group is not that parent's. */
const workHubKind = (r, named = false) => r.hub?.parent ? (named && r.hub.key ? `親 hub ${r.hub.key}` : '親 hub') : 'リポジトリ hub';

/* How long a session has gone without its agent working, as the row says it. */
const workIdleLabel = mins => `idle ${mins < 60 ? `${mins}m` : mins < 1440 ? `${Math.floor(mins / 60)}h` : `${Math.floor(mins / 1440)}d`}`;

/* One row, top to bottom: the state with the agent, its model and context (a hub's first, its kind); the title; the branch and how long the session has been idle,
   with the diff at the right end (or 「#N マージ」 once the PR is merged: an Issue or PR number is not shown before that, #751); what it asks,
   what it is running, what it said and the gate; the sub-agents. A hub is a row too,
   with what its inbox holds in place of a branch; `named` says which parent task's hub it is, where that is not the group's. A hub
   that heads a parent's group is that parent's row: `parent` puts the parent's number and title where the hub's would be, and how far its
   children have got on a line of its own under the title, so the bar has the row's width and is not one of the meta's items. */
function workRowHtml(r, cell = '', band = false, named = false, parent = null, of = null) {
  const { s, st, data, task } = r;
  const a = s.present ? s.agentSession || {} : {};
  const ctx = a.contextPercent != null ? workPercent(a.contextPercent) : null;
  const who = sessionAgentLabel(s);
  const whoTip = sessionAgentTip(s);
  const ctxHtml = ctx == null ? '' : `<span class="wk-ctx${ctx >= 90 ? ' crit' : ctx >= 70 ? ' warn' : ''}" title="コンテキスト ${ctx}%">Context: ${ctx}%<span class="wk-ctx-bar"><i style="width:${ctx}%"></i></span></span>`;
  const agentLine = [
    r.isHub ? `<span class="wk-hk">${esc(workHubKind(r, named))}</span>` : '',
    who ? `<span class="wk-who"${whoTip ? ` title="${esc(whoTip)}"` : ''}><span class="material-symbols-outlined wk-agent-icon" data-agent="${workAgentTone(s.agent)}" aria-hidden="true">terminal</span><span class="wk-who-text">${esc(who)}</span></span>` : '',
    ctxHtml,
  ].filter(Boolean).join('<span class="wk-sep" aria-hidden="true">·</span>');
  const label = sessionLabel(s, false, data);
  const title = task?.title || label.text;
  const merged = workMerged(r);
  const prNumber = merged ? (task ? prRefNumber(task.pr) : s.branchPr?.number) : null;
  const since = a.updatedAt ?? s.phaseAt;
  const idle = st !== 'working' && st !== 'restarting' && since != null && data.now != null ? workIdleLabel(minutesSince(since, data.now)) : '';
  const subs = s.present ? (a.subagents || []) : [];
  const u = s.uncommitted;
  const diff = u && (u.insertions || u.deletions) ? `<span class="add">+${Number(u.insertions) || 0}</span> <span class="del">-${Number(u.deletions) || 0}</span>` : '';
  const inbox = r.isHub ? workInboxHtml(r.hub) : [];
  const meta = [
    workAwayChip(r.away),
    // On the meta line, not the title's, so it never pushes the title onto another line in a narrow list.
    task && !r.isHub ? pickedUpPillHtml(task) : '',
    of ? workOfMark(of) : '',
    s.branch && !r.isHub ? { html: esc(s.branch), cls: 'wk-branch' } : '',
    ...inbox,
    idle ? esc(idle) : '',
    r.isHub ? esc(r.word || workHubWord(st)) : '',
  ].filter(Boolean).map(workMetaSpan).join('') + (merged ? workMergedEnd(prNumber) : diff ? `<span class="wk-end">${diff}</span>` : '');
  // The gate is first unless the worker went on past it; its line is drawn either way, for it can still be answered.
  const first = gateFirst(s, data);
  const askText = a.request ? requestText(s) : (s.prompt ? workPromptText(s.prompt, s) : '');
  const asks = !first && agentStateOf(s) === 'permission' && askText ? workChipHtml('wk-line ask', askText) : '';
  // In 新着 a row says what the agent last said when it asks for nothing, and a hub's row does wherever it is. A parked row says so wherever it is listed.
  const said = (band || r.isHub) && !asks && !first && a.lastMessage ? workSaidHtml(a.lastMessage) : '';
  const parked = !s.waiting ? workParkedHtml(r) : '';
  const doing = st === 'working' && a.activity ? `<span class="wk-line">${esc(a.activity)}</span>` : '';
  const tree = subs.length
    ? subs.slice(0, WORK_SUBAGENTS_SHOWN).map(x => `<span class="wk-line tree">${esc(`└ ${x.type || 'サブエージェント'}${x.activity ? ` ${x.activity}` : ''}`)}</span>`).join('')
      + (subs.length > WORK_SUBAGENTS_SHOWN ? `<span class="wk-line tree">${esc(`└ ほか ${subs.length - WORK_SUBAGENTS_SHOWN} 件`)}</span>` : '') : '';
  // A worker stopped at a gate looks done to its agent: the line is what says the ball is the person's.
  const gate = s.waiting ? workChipHtml('wk-gate', workGateWho(s.waiting.kind, task, !first)) : '';
  const pKind = s.prompt?.kind;
  const glyph = r.isHub ? workGlyphHtml(st, ' hubicon', 'hub', pKind) : workGlyphHtml(st, '', null, pKind);
  // With a persona the avatar takes the glyph's place and carries it as a badge; without one the row is what it was.
  const badge = r.isHub ? workGlyphHtml(st, ' hubicon', 'hub', pKind, true) : workGlyphHtml(st, '', null, pKind, true);
  const ava = personaAvatarHtml(r.persona, badge, TOKEN, st, !!r.isHub, !r.isHub);
  return `<button type="button" class="wk-row ${st}${ava ? ' has-ava' : ''}" data-wk="${esc(r.key)}"${cell} title="${esc(sessionTip(s, st, data))}">
    ${todoUnseenDot(r.cls === 'new')}${ava || glyph}<span class="wk-main">
      ${agentLine ? `<span class="wk-agent">${agentLine}</span>` : ''}
      <span class="wk-title">${r.isHub ? hubTitleMarkHtml(r.hub) : ''}${esc(parent ? workParentName(parent) || title : title)}</span>
      ${parent ? workParentLine(parent) : ''}
      ${meta ? `<span class="wk-meta">${meta}</span>` : ''}${asks}${gate}${doing}${said}${parked}${tree}
    </span></button>`;
}

/* The right end of a merged row's meta: the PR's number, shown from the merge on and not before (#751). */
const workMergedEnd = number => `<span class="wk-end">${number ? `#${esc(number)} ` : ''}マージ</span>`;

/* A parent's name as its heading says it: `#number title`, or its key. */
const workParentName = p => `${p.number ? `#${p.number}` : p.key}${p.title ? ` ${p.title}` : ''}`;

/* One span of a row's meta: a string is the html of a plain span, an object brings its class and a tooltip. */
const workMetaSpan = x => typeof x === 'string' ? `<span>${x}</span>` : `<span class="${x.cls}"${x.title ? ` title="${esc(x.title)}"` : ''}>${x.html}</span>`;

/* The mark on a row listed outside its parent's group, because no parent-task hub that runs the parent is running: the parent's title (its key
   when it has none), cut by the stylesheet, with the same in its title: no number is shown before a merge (#751). */
const workOfMark = p => ({ html: esc(`親: ${p.title || p.key}`), cls: 'wk-of', title: `親タスク: ${p.title || p.key}` });

/* How far a parent's children have got, as the line under the title of the row that heads its group: the bar, the count and whether it
   is a stack. It is not part of the meta, whose items wrap among each other and would shrink the bar to its least width. */
function workParentLine(p) {
  return `<span class="wk-line wk-progress">${workBarHtml(p)}<span class="wk-progress-text">${workProgressHtml(p)}</span>${p.stacked ? '<span class="wk-stack">stack</span>' : ''}</span>`;
}

/* The box under a hub's row that says requests are waiting unread, with the newest one's subject when the listed part of the
   inbox has one (it keeps the newest few; the count is of the whole inbox), and 「hub を起動」 when the hub is not running. A sibling
   of the row button, so the start button is never inside it. */
function workRequestsHtml(c) {
  const n = Number(c.hub?.requestsUnseen) || 0;
  if (!n) return '';
  const newest = (c.hub.inbox || []).find(m => m.kind === 'request' && !m.seen && m.counted);
  const subject = newest ? `: 「${esc(String(newest.subject || '').split('\n')[0])}」` : '';
  return `<span class="wk-inbox-req"><span class="material-symbols-outlined" aria-hidden="true">mark_email_unread</span><span class="wk-inbox-text">未読の依頼 ${n}${subject}</span>${workHubStartButtonHtml(c)}</span>`;
}

/* What a hub's inbox holds, as the spans of a row's meta: the messages it has not read, and the ones it has; none for an empty count. */
const workInboxHtml = h => [
  (h?.unseen || 0) > 0 ? `受信箱 未確認 ${Number(h.unseen)}` : '',
  (h?.seen || 0) > 0 ? `確認済み ${Number(h.seen)}` : '',
].filter(Boolean);

/* How many things happened since the person left the task (#556): nothing is drawn for none. */
const workAwayChip = n => n > 0 ? `<span class="wk-away" aria-label="離れていた間に ${n} 件" title="離れていた間に ${n} 件">+${n}</span>` : '';

/* The first line of what the agent said at the end of its turn, cut to one line by the stylesheet; its Markdown markers
   are dropped, as this is one line of plain text. */
const workSaidHtml = message => {
  const line = mdPlain(String(message)).split('\n').map(x => x.trim()).find(Boolean);
  return line ? `<span class="wk-line msg">${esc(line)}</span>` : '';
};

/* The line of a parked row, with since when; nothing for a row that is not parked. */
function workParkedHtml(r) {
  const item = (r.live || []).find(i => i.kind === 'parked');
  return item ? `<span class="wk-line parked">${esc(workParkedText(item, r.data?.now ?? null))}</span>` : '';
}

/* What a row waiting on the person's decision says it waits for, by the gate's kind. */
const WORK_GATE_WAIT = {
  plan: '計画の確認を待っています',
  diff: '差分の確認を待っています',
  verify: '動作確認を待っています',
  result: '調査結果の確認を待っています',
  dispatch: '着手の確認を待っています',
  issue: '起票の確認を待っています',
  question: '質問への答えを待っています',
  relay: 'Jules に回す指摘の確認を待っています',
};
const workGateWait = kind => WORK_GATE_WAIT[kind] || `${kindOf(kind)[0]}の確認を待っています`;
/* A row's state chip: the stylesheet keeps it to one line and cuts it, so its full text is its title too. */
const workChipHtml = (cls, text) => `<span class="${cls}" title="${esc(text)}">${esc(text)}</span>`;
/* The line of a gate on a row: what it waits for, marked when the worker went on past it, or that it is parked (the gate stays open and answerable). */
const workGateWho = (kind, task, passed = false) => parkOf(task) ? `置いている — ${parkLabel(parkOf(task))}`
  : `${workGateWait(kind)}${passed ? '（答えないまま進行中）' : ''}`;

/* A row for something that waits on the person and has no session row of its own: a task whose PR is theirs, or whose gate
   opened with nothing running, or a session the list does not show. */
function workTurnRowHtml(r, cell = '', band = false, of = null) {
  const e = r.entry;
  const title = r.task?.title || (e.session ? sessionLabel(e.session, false, r.data).text : e.gateTitle || r.ref);
  const prNumber = workMerged(r) && r.task ? prRefNumber(r.task.pr) : null;
  const newest = workNewest(r);
  const idle = newest && r.data.now != null ? workIdleLabel(minutesSince(newest, r.data.now)) : '';
  const meta = [workAwayChip(r.away), r.task ? pickedUpPillHtml(r.task) : '', of ? workOfMark(of) : '', idle ? esc(idle) : ''].filter(Boolean).map(workMetaSpan).join('') + (workMerged(r) ? workMergedEnd(prNumber) : '');
  const gate = r.live.find(i => i.kind === 'gate');
  const pr = r.live.find(i => i.kind === 'pr');
  const lines = (gate ? workChipHtml('wk-gate', workGateWho(gate.gate, r.task)) : '')
    + (pr ? workChipHtml('wk-line ask', WORK_PR_NOW[pr.turn] || 'PR があなたの番です') : '');
  const st = r.st === 'parked' ? 'parked' : 'waiting';
  return `<button type="button" class="wk-row ${st}" data-wk="${esc(r.key)}"${cell}>
    ${todoUnseenDot(r.cls === 'new')}${r.isHub ? workGlyphHtml(st, ' hubicon', 'hub') : workGlyphHtml(st)}<span class="wk-main">
      ${r.isHub ? '<span class="wk-agent"><span class="wk-hk">hub</span></span>' : ''}
      <span class="wk-title">${esc(title)}</span>
      ${meta ? `<span class="wk-meta">${meta}</span>` : ''}${lines}${gate ? '' : workParkedHtml(r)}
    </span></button>`;
}

/* A row as the list draws it in `place`: a new row has its 既読 button beside it, wherever it sits, and the row itself stays one
   button, so selecting is the same everywhere. A hub's row has its wake button there too, and its start button in the box of unread requests under it, siblings of the row (they are
   buttons, and one button is not put inside another). */
function workItemHtml(r, place, named = false, parent = null, of = null) {
  const band = r.cls === 'new';
  const cellKey = `${place}/${r.key}`;
  const cell = ` data-wk-cell="${esc(cellKey)}"`;
  const hub = r.isHub && !r.turn;
  // A merged row has the line of 「片付ける」 under it, with its button: a sibling of the row button, so the row is wrapped.
  const clean = workCleanable(r);
  if (!band && !hub && !clean) return r.turn ? workTurnRowHtml(r, cell, false, of) : workRowHtml(r, cell, false, false, null, of);
  const act = (attr, icon, label) => `<button type="button" class="wk-act" ${attr}="${esc(r.id)}" title="${esc(label)}" aria-label="${esc(label)}"><span class="material-symbols-outlined" aria-hidden="true">${icon}</span></button>`;
  const acts = (band ? act('data-wk-read', 'done', '既読にする') : '') + (hub ? workHubWakeButtonHtml(r) + hubTitleReadButtonHtml(r.hub, r.wakeBase) : '');
  const row = r.turn ? workTurnRowHtml(r, '', true, of) : workRowHtml(r, '', band, named, parent, of);
  return `<div class="wk-band-row${hub ? ' wk-hub-row' : ''}${clean ? ' wk-clean-row' : ''}"${cell}>${row}${acts ? `<span class="wk-acts">${acts}</span>` : ''}${clean ? workCleanRowHtml(r) : ''}${hub ? workRequestsHtml(r) + workHubWhyHtml(r) + hubTitleWhyHtml(r.hub, 'wk-hub-why') : ''}</div>`;
}

/* How many rows are in each state, for a header that is folded. */
function workSummaryHtml(rows, hubWaits = 0) {
  const counts = new Map();
  for (const r of rows) counts.set(r.st, (counts.get(r.st) || 0) + 1);
  const hubLabel = esc(`hub があなたを待っています ${hubWaits} 件`);
  const hub = hubWaits > 0 ? `<span role="img" aria-label="${hubLabel}" title="${hubLabel}"><span class="material-symbols-outlined" aria-hidden="true">account_tree</span><span class="material-symbols-outlined wk-glyph waiting" aria-hidden="true">front_hand</span>${hubWaits}</span>` : '';
  return `<span class="wk-sum">${[...counts].sort((a, b) => workStateOrder(a[0]) - workStateOrder(b[0]))
    .map(([st, n]) => `<span>${workGlyphHtml(st)}${n}</span>`).join('')}${hub}</span>`;
}

/* The wake button beside a hub's row or chip while it has unseen messages, with the reason a press typed nothing. It is the row's (or
   chip's) sibling, never inside it, and follows the rules of the board's own (`hubWakeBlocked`). */
function workHubWakeHtml(c) {
  return workHubWakeButtonHtml(c) + workHubWhyHtml(c);
}

function workHubWakeButtonHtml(c) {
  const unseen = c.hub.unseen || 0;
  if (!unseen) return '';
  const off = hubWakeBlocked(c.hub, c.wakeBase);
  const label = `hub を起こす（受信箱の未確認 ${unseen} 件）`;
  return `<button type="button" class="wk-hub-wake" data-wk-wake="${esc(c.key)}" data-wake-slug="${esc(c.hub.slug)}"${off ? ' disabled' : ''} aria-label="${esc(label)}" title="${esc(off || label)}"><span class="material-symbols-outlined" aria-hidden="true">notifications_active</span>${unseen}</button>`;
}

/* 「hub を起動」 in the box of unread requests under a hub's row that is not running (it only shows while they wait): it can only be started from
   the board that owns it, and a parent-task hub only when its key is known. Disabled, it says why. */
function workHubStartButtonHtml(c) {
  if (!(Number(c.hub?.requestsUnseen) > 0) || !['stopped', 'none'].includes(c.st)) return '';
  const off = !c.wakeBase ? 'この hub のボードはこのサーバーにありません' : c.hub.parent && !c.hub.key ? '親タスクのキーが分からない hub は、ここからは起動できません' : '';
  const label = off ? `hub を起動（${off}）` : 'hub を起動して、未読の依頼を読ませる';
  return `<button type="button" class="wk-hub-start" data-wk-start="${esc(c.key)}"${off ? ' disabled' : ''} aria-label="${esc(label)}" title="${esc(label)}">hub を起動</button>`;
}

/* The reason the last wake typed nothing, in a live region that stays in the markup so that its text is announced; a hub's row
   puts it on a line of its own, apart from the buttons. */
function workHubWhyHtml(c) {
  const why = hubWakeWhy(c.hub);
  return c.hub.unseen ? `<span class="hub-wake-why wk-hub-why" role="status">${esc(why)}</span>` : '';
}

/* The hubs on a heading, each a button of its own beside the heading's main button (never inside it). It says the hub, what it
   is doing, and, when it waits on the person, how many things; pressing it opens the hub (a stopped one offers 「hub を起動」
   there). A hub of a parent task is named by its key where the heading is not that parent's. */
function workHubChipsHtml(chips, where, named) {
  if (!chips?.length) return '';
  return `<span class="wk-hubs">${chips.map(c => {
    const off = ['stopped', 'ended', 'none'].includes(c.st);
    // Only a hub that is not there is started from its panel; an ended parent-task hub is closed there.
    const startable = c.st === 'stopped' || c.st === 'none';
    const name = named && c.hub.parent && c.hub.key ? `hub ${c.hub.key}` : 'hub';
    const tip = `${where ? `${where} の ` : ''}${name}${personaTip(c.persona)}: ${c.word}${c.waits ? `。あなたを待っているもの ${c.waits} 件` : ''}`;
    const wait = c.waits ? `<span class="wk-hub-wait${c.cls === 'new' ? ' new' : ''}" role="img" aria-label="${esc(`あなたを待っているもの ${c.waits} 件`)}" title="${esc(`あなたを待っているもの ${c.waits} 件`)}"><span class="material-symbols-outlined" aria-hidden="true">front_hand</span>${c.waits}</span>` : '';
    const chip = `<button type="button" class="wk-hub${c.st === 'working' || c.st === 'restarting' ? ' working' : off ? ' off' : ''}" data-wk-hub="${esc(c.key)}" aria-label="${esc(`${tip}。開く`)}" title="${esc(`${tip}${startable ? '。開くと hub を起動できます' : ''}`)}"><span class="material-symbols-outlined wk-hub-mark" aria-hidden="true">account_tree</span><span>${esc(name)}</span>${personaHtml(c.persona, TOKEN)}<span class="wk-hub-word">${esc(c.word)}</span>${wait}</button>`;
    return chip + workHubWakeHtml(c);
  }).join('')}</span>`;
}

function workFoldButton(key, folded, name) {
  const verb = folded ? '開く' : 'たたむ';
  return `<button type="button" class="wk-fold" data-wk-fold="${esc(key)}" aria-expanded="${!folded}" aria-label="${esc(`${name}を${verb}`)}" title="${esc(`${name}を${verb}`)}"><span class="material-symbols-outlined" aria-hidden="true">expand_more</span></button>`;
}

/* The name of the group of the rows with no parent issue: the repository's hub, and what it is doing, then what its inbox holds
   when something in it is not seen. */
function workHubGroupName(node) {
  const hub = node.hub;
  if (!hub) return { text: 'hub', html: 'hub' };
  const unseen = Number(hub.hub?.unseen) || 0;
  const text = `hub ・ ${hub.word}`;
  const label = `受信箱の未確認 ${unseen} 件`;
  return { text, html: esc(text) + (unseen > 0 ? ` <span class="wk-head-inbox" role="img" aria-label="${esc(label)}" title="${esc(label)}">受信箱 未確認 ${unseen}</span>` : '') };
}

/* The button that marks every new row read, for the list whose click handler is named by `attr` (a data attribute). */
function workReadAllButtonHtml(attr) {
  return `<button type="button" class="wk-act" ${attr} title="新着をすべて既読にする" aria-label="新着をすべて既読にする"><span class="material-symbols-outlined" aria-hidden="true">done_all</span></button>`;
}

/* Where the title of a parent heading stands, and the button that reads that issue now: the hub that gave the heading its title
   (`titleHub`), found by its slug and never by position, since a heading can be run by several hubs. Beside the heading's main button,
   not inside it. The heading has its own counter, so the sub-issue progress is in the button's tooltip only. */
function workTitleToolsHtml(p) {
  const h = p.titleHub ? (p.repo?.hubs || []).find(x => x.slug === p.titleHub) : null;
  if (!h?.titleState) return '';
  return `<span class="hub-title-tools">${hubTitleMarkHtml(h, false)}${hubTitleReadButtonHtml(h, workHubBase(h.slug))}${hubTitleWhyHtml(h)}</span>`;
}

/* A node's header. A folded one says how many rows are in each state, and shows the hubs it runs as chips (opened, they are rows below). */
function workHeadHtml(node, folded) {
  const sum = folded ? workSummaryHtml(node.rows, workHiddenHubWaits(node)) : '';
  const fold = (key, name) => workFoldButton(key, folded, name);
  const chips = (name, named) => folded ? workHubChipsHtml(node.hubs, name, named) : '';
  // A count of task rows: a heading with none says nothing.
  const count = node.rows.length ? `<span class="wk-count">${node.rows.length}</span>` : '';
  // A group the hub heads has the hub's row for a heading: this is the fold button and the count, and, while it is folded, how many rows are in each state.
  if (node.head) return `${fold(node.key, node.kind === 'parent' ? workParentName(node.parent) : 'hub')}${folded ? workSummaryHtml(node.rows, workHiddenHubWaits(node)) : ''}${count}`;
  if (node.kind === 'parent') {
    const p = node.parent;
    const name = `${p.number ? `#${p.number}` : p.key}${p.title ? ` ${p.title}` : ''}`;
    const current = nav.task === PARENT_REF + p.key;
    // A parent the document does not list has nothing to open: its header is plain text.
    const [open, close, attrs] = p.missing ? ['span', 'span', ''] : ['button', 'button', ` type="button" data-wk-parent="${esc(p.key)}"${current ? ' aria-current="true"' : ''}`];
    return `${fold(node.key, name)}<${open} class="wk-head-main"${attrs} title="${esc(`${name}\nこの親 Issue を動かしている hub のターミナルを開く`)}">
      <span class="wk-head-name">${p.number ? `<span class="key">#${p.number}</span>` : `<span class="key">${esc(p.key)}</span>`}${esc(p.title || '')}</span>
      <span class="wk-head-sub">${workBarHtml(p)}
      <span>${workProgressHtml(p)}</span>${p.stacked ? '<span class="wk-stack">stack</span>' : ''}${sum}</span></${close}>${chips(name)}${workTitleToolsHtml(p)}${count}`;
  }
  const hubName = node.kind === 'hub' ? workHubGroupName(node) : null;
  const name = node.kind === 'repo' ? node.nwo : hubName ? hubName.text : node.label;
  return `${fold(node.key, name)}<span class="wk-head-main"><span class="wk-head-name">${hubName ? hubName.html : esc(name)}</span>${sum ? `<span class="wk-head-sub">${sum}</span>` : ''}</span>${chips(name, node.kind === 'repo')}${count}`;
}

/* The tree as markup, and the pieces of it that are redrawn alone: `cells` maps a row's or header's key to its own html. */
function workTreeHtml(items, cells, rowsByKey, folded) {
  return items.map(it => {
    if (it.row) {
      // A row can be in the list twice (a band and the tree): the cell is the row in its place.
      const cell = `row:${it.place}/${it.row.key}`;
      cells.set(cell, workItemHtml(it.row, it.place, !!it.named, null, it.of || null));
      rowsByKey.set(it.row.key, it.row);
      return cells.get(cell);
    }
    const isFolded = folded.has(it.key);
    cells.set(`head:${it.key}`, workHeadHtml(it, isFolded));
    const body = isFolded ? '' : `<div class="wk-body${it.head ? ' wk-kids' : ''}">${it.items.length ? workTreeHtml(it.items, cells, rowsByKey, folded) : it.empty ? `<div class="wk-empty">${esc(it.empty)}</div>` : ''}</div>`;
    if (!it.head) return `<section class="wk-group" data-wk-g="${esc(it.key)}"><div class="wk-head ${it.kind}" data-wk-head="${esc(it.key)}">${cells.get(`head:${it.key}`)}</div>${body}</section>`;
    // The hub's row is the group's head, drawn beside the fold button; the heading's own cell holds the button and the count (the stylesheet puts them either side of the row).
    const row = `row:tree/${it.head.key}`;
    cells.set(row, workItemHtml(it.head, 'tree', false, it.kind === 'parent' ? it.parent : null));
    rowsByKey.set(it.head.key, it.head);
    return `<section class="wk-group wk-hubgrp" data-wk-g="${esc(it.key)}"><div class="wk-hubhead"><div class="wk-head ${it.kind}" data-wk-head="${esc(it.key)}">${cells.get(`head:${it.key}`)}</div>${cells.get(row)}</div>${body}</section>`;
  }).join('');
}

/* The nodes with their keys and what they hold, which is what decides a rebuild: a row or a header that only changed
   its words is replaced alone. */
function workShape(items, folded) {
  return items.map(it => it.row ? `${it.place}:${it.row.key}` : [it.key, folded.has(it.key), it.kind === 'parent' ? 1 : 0, (it.hubs || []).map(c => c.key), it.head ? it.head.key : null, folded.has(it.key) ? [] : workShape(it.items, folded)]);
}

/* How to find again what has the keyboard focus in the list: a row, a fold button or a parent's header. */
const workHeldSel = el => el?.dataset?.wk != null ? `[data-wk="${CSS.escape(el.dataset.wk)}"]`
  : el?.dataset?.wkRead != null ? `[data-wk-read="${CSS.escape(el.dataset.wkRead)}"]`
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

/* The ids of the new rows in the order the tree draws them: a group's head, then what is under it. What is inside a folded group is
   not drawn, so 「処理したら次へ」 does not open it: the person could not see where they were taken. */
function workNewOrder(items, folded = new Set()) {
  const out = [];
  for (const it of items) {
    if (it.row) { if (it.row.cls === 'new') out.push(it.row.id); continue; }
    if (it.head?.cls === 'new') out.push(it.head.id);
    if (!folded.has(it.key)) out.push(...workNewOrder(it.items, folded));
  }
  return out;
}

/* The first session with a task in the tree, in the order the list draws it: the first row that has a task and a session, not a hub's
   and not a task with nothing running, merged or not. What a folded group holds is not drawn, so the rows outside the folded groups
   come first; only when none of them qualifies is a folded group looked into. */
function workFirstTaskRow(items, folded = new Set()) {
  const find = (list, intoFolded) => {
    for (const it of list) {
      if (it.row) {
        if (it.row.task && !it.row.turn && !it.row.isHub) return it.row;
        continue;
      }
      if (folded.has(it.key) && !intoFolded) continue;
      const found = find(it.items, intoFolded);
      if (found) return found;
    }
    return null;
  };
  return find(items, false) || find(items, true);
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
  if (nav.task || nav.list === 'review' || pendingGate || pendingTask) return;
  const last = workResolveLast(workLastRead(currentOrg()));
  if (last?.parent) return selectWorkParent(last.parent, { replace: true });
  const row = last || work.firstTask;
  if (!row) return;
  if (!last) work.autoSel = `${row.board}/${row.ref}`;
  selectWorkRow(row, { replace: true });
}

/* Another organisation was chosen: its first session with a task is selected, or nothing, which shows the empty middle. */
function workSelectFirst({ focusTerm = false } = {}) {
  if (work.firstTask) {
    work.autoSel = `${work.firstTask.board}/${work.firstTask.ref}`;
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

/* What the middle says with nothing selected. */
const WORK_MIDDLE_EMPTY_HTML = '<div class="wk-mid-empty-in"><span class="material-symbols-outlined" aria-hidden="true">terminal</span><strong>セッションを選んでください</strong><span>左の一覧から選ぶと、ここにターミナルが出ます。</span></div>';

/* What the middle of 「レビュー」 says with nothing selected. `kind` is 'some' (the list has PRs to choose from), 'none', or, while the
   records are not here, 'loading' or 'failed' (with `error`): nothing is claimed about a list that is not known. */
/* Which of those the middle says: nothing is claimed before the records have come, and an empty list is 「ありません」 only after a sync
   that finished (none ran, or the last one was cut short or failed: the list may be missing requests). */
function reviewMiddleKind(doc, error, skipped = false) {
  if (!doc) return error ? 'failed' : 'loading';
  if ((doc.records || []).length > 0) return 'some';
  const ls = doc.lastSync;
  if (!ls?.at) return 'unsynced';
  if (skipped) return 'skipped';
  return ls.complete === false || ls.truncated || ls.error || (ls.failed || []).length ? 'partial' : 'none';
}

function reviewMiddleEmptyHtml(kind, error = '') {
  const [head, text] = {
    some: ['PR を選んでください', '左の一覧から選ぶと、ここに AI 下読みが出ます。'],
    none: ['レビューする PR はありません', 'レビューを頼まれた PR と、同期したリポジトリの PR がここに出ます。'],
    unsynced: ['まだ同期していません', '左の「同期」を押すと、レビューを頼まれた PR がここに出ます。'],
    partial: ['PR が見つかりませんでした', '最後の同期が終わりきっていないので、一覧に出ていない PR があるかもしれません。'],
    skipped: ['まだ読み込んでいません', '前回の同期はこの組織を対象にしていません。左の「同期」を押すと、この組織の依頼も読み込みます。'],
    loading: ['読み込み中…', ''],
    failed: ['読み込めませんでした', error],
  }[kind] || ['', ''];
  return `<div class="wk-mid-empty-in"><span class="material-symbols-outlined" aria-hidden="true">rate_review</span><strong>${esc(head)}</strong>${text ? `<span>${esc(text)}</span>` : ''}</div>`;
}

/* What the list says when the organisation has nothing in it. */
const WORK_EMPTY_HTML = '<div class="wk-empty wk-empty-none"><span class="material-symbols-outlined" aria-hidden="true">inbox</span><span>この組織にはまだセッションがありません。<br>「依頼する」から始められます。</span></div>';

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

/* The repository the list is narrowed to (nwo, lowercase), or '' for all of the organisation's: the saved one only while it is a repository of the organisation. */
function workRepoChoice() {
  const org = orgList(boards, work.doc).find(o => o.login === currentOrg());
  return prefs.workRepo && org?.repos.some(r => r.toLowerCase() === prefs.workRepo) ? prefs.workRepo : '';
}

/* The items of the repository menu: the whole organisation, then each repository, the chosen one checked. Pure, for the tests. */
function workRepoMenuHtml(repos, choice) {
  const item = (value, label) => `<button type="button" class="wk-repo-item" role="menuitemradio" aria-checked="${value === choice}" data-wk-repo="${esc(value)}" tabindex="-1"><span class="wk-repo-item-name">${esc(label)}</span><span class="material-symbols-outlined wk-repo-check" aria-hidden="true">check</span></button>`;
  return item('', 'すべてのリポジトリ') + repos.map(r => item(r.toLowerCase(), r)).join('');
}
const workRepoLabel = (repos, choice) => repos.find(r => r.toLowerCase() === choice) || 'すべてのリポジトリ';

/* The button says the repository chosen; the menu is drawn again only when its items change, so a poll does not close or refocus it. */
function renderWorkRepoFilter() {
  const btn = wk('wk-repo-btn'), menu = wk('wk-repo-menu');
  if (!btn || !menu) return;
  const org = orgList(boards, work.doc).find(o => o.login === currentOrg());
  const repos = org ? org.repos : [];
  const choice = workRepoChoice();
  const name = workRepoLabel(repos, choice);
  wk('wk-repo-name').textContent = name;
  btn.setAttribute('aria-label', `リポジトリ: ${name}`);
  btn.title = `リポジトリ: ${name}`;
  const sig = JSON.stringify([repos, choice]);
  if (menu.dataset.sig === sig) return;
  menu.dataset.sig = sig;
  const held = menu.contains(document.activeElement) ? document.activeElement.dataset.wkRepo : null;
  menu.innerHTML = workRepoMenuHtml(repos, choice);
  if (held != null) workRepoItems().find(b => b.dataset.wkRepo === held)?.focus({ preventScroll: true });
}

const workRepoItems = () => [...wk('wk-repo-menu').querySelectorAll('[role="menuitemradio"]')];
let workRepoDismissed = false;

/* Open, as the organisation menu does: the keyboard goes into it only when asked. */
function openWorkRepoMenu({ focus = true } = {}) {
  wk('wk-repo-menu').hidden = false;
  wk('wk-repo-btn').setAttribute('aria-expanded', 'true');
  if (focus) (workRepoItems().find(b => b.getAttribute('aria-checked') === 'true') || workRepoItems()[0])?.focus();
}

/* Shut. `refocus` gives the keyboard back to the button and keeps the hover (`.shut`, until the pointer leaves) and the focus from opening it again. */
function closeWorkRepoMenu(refocus = false) {
  const menu = wk('wk-repo-menu');
  if (!menu) return;
  if (refocus) {
    workRepoDismissed = true;
    wk('wk-repo-filter').classList.add('shut');
  }
  if (!menu.hidden) {
    menu.hidden = true;
    wk('wk-repo-btn').setAttribute('aria-expanded', 'false');
  }
  if (refocus) wk('wk-repo-btn').focus();
}

function chooseWorkRepo(value) {
  closeWorkRepoMenu(true);
  if (value === workRepoChoice()) return;
  prefs.workRepo = value;
  savePrefs();
  renderWorkBadge();
  renderWorkList();
}

wk('wk-repo-btn').addEventListener('click', () => { if (wk('wk-repo-menu').hidden) openWorkRepoMenu(); else closeWorkRepoMenu(true); });
wk('wk-repo-btn').addEventListener('focus', () => {
  if (wk('wk-repo-btn').matches(':focus-visible') && !workRepoDismissed && wk('wk-repo-menu').hidden) openWorkRepoMenu({ focus: false });
});
wk('wk-repo-btn').addEventListener('blur', () => { workRepoDismissed = false; });
wk('wk-repo-btn').addEventListener('keydown', e => {
  // Option+↑/↓ are the board's shortcuts (shortcuts.js), not the menu's.
  if (e.altKey) return;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); openWorkRepoMenu({ focus: true }); }
  else if (e.key === 'Escape' && !wk('wk-repo-menu').hidden) { e.preventDefault(); e.stopPropagation(); closeWorkRepoMenu(true); }
});
wk('wk-repo-filter').addEventListener('pointerleave', () => wk('wk-repo-filter').classList.remove('shut'));
document.addEventListener('focusout', e => {
  if (wk('wk-repo-menu').hidden) return;
  // A null target is a redraw or a click on nothing: the pointer handler below has the clicks.
  if (e.relatedTarget && !e.relatedTarget.closest('#wk-repo-filter')) closeWorkRepoMenu();
});
wk('wk-repo-menu').addEventListener('click', e => {
  const b = e.target.closest('[data-wk-repo]');
  if (b) chooseWorkRepo(b.dataset.wkRepo);
});
wk('wk-repo-menu').addEventListener('keydown', e => {
  if (e.altKey) return;
  const items = workRepoItems();
  const at = items.indexOf(document.activeElement);
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeWorkRepoMenu(true); }
  else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1) + items.length) % items.length].focus();
  } else if (e.key === 'Tab') closeWorkRepoMenu();
});
document.addEventListener('pointerdown', e => {
  if (!e.target.closest('#wk-repo-menu, #wk-repo-btn')) closeWorkRepoMenu();
});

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

/* ── the rate limits ── */

/** What a `pool` of an account's windows is called: Antigravity keeps Gemini models and
 *  third-party models (Claude, GPT and the like) on windows of their own. */
const RATE_POOLS = { gemini: 'Gemini', thirdParty: '他社モデル' };

/* When a rate-limit window resets, in local time: `4:59` for the 5-hour window, `12/9 19:26` for the 7-day one.
   The 5-hour window always resets within five hours, so the time alone stays short and unambiguous even across midnight. */
function workRateResetAt(secs, withDate) {
  const d = new Date(secs * 1000);
  if (Number.isNaN(d.getTime())) return '';
  const time = `${d.getHours()}:${pad2(d.getMinutes())}`;
  return withDate ? `${d.getMonth() + 1}/${d.getDate()} ${time}` : time;
}

function workRateHtml(rl, now) {
  if (!rl) return '';
  const accounts = rl.accounts || [];
  const win = (label, w, withDate) => {
    if (!w || w.usedPercent == null) return '';
    const used = workPercent(w.usedPercent);
    const left = Number.isFinite(w.resetsAt) && Number.isFinite(now) ? w.resetsAt - now : null;
    const at = left != null && left > 0 ? workRateResetAt(w.resetsAt, withDate) : '';
    const shown = left == null ? '' : left <= 0 ? ' · 更新待ち' : at ? ` · ${at}` : '';
    const tipReset = left == null ? '' : left <= 0 ? ' · 更新待ち' : at ? ` · あと${minutesLabel(Math.ceil(left / 60))}でリセット` : '';
    return `<span class="wk-rate-win" title="${esc(`${label}: ${used}% 使用${tipReset}`)}">${esc(label)}<span class="wk-ctx${used >= 90 ? ' crit' : used >= 70 ? ' warn' : ''}"><span class="wk-ctx-bar"><i style="width:${used}%"></i></span>${used}%</span>${esc(shown)}</span>`;
  };
  // An account is named by its directory only when its agent has more than one; agy's two
  // pools (Gemini and third-party models) are two lines of one account.
  const dirsOf = agent => new Set(accounts.filter(x => x.agent === agent).map(x => x.configDir)).size;
  const lines = accounts.map(a => {
    const name = [
      a.agent,
      RATE_POOLS[a.pool] || a.pool,
      dirsOf(a.agent) > 1 ? baseName(a.configDir) || a.configDir : null,
    ].filter(Boolean).join(' · ');
    const wins = win('5時間', a.fiveHour, false) + win('7日', a.sevenDay, true);
    if (!wins) return '';
    const seen = a.lastEventAt != null && now != null ? `最後に聞いたのは${agoLabel(minutesSince(a.lastEventAt, now))}` : '';
    // The name is a line of its own and the windows go under it, so a narrow column never splits
    // one account's windows between the name's line and the next.
    return `<div class="wk-rate-acct" title="${esc(seen)}"><b>${esc(name)}</b><div class="wk-rate-wins">${wins}</div></div>`;
  }).filter(Boolean);
  const error = rl.error ? `<div class="wk-rate-err">${esc(`レート制限を読めません: ${rl.error}`)}</div>` : '';
  return lines.join('') + error;
}

function renderWorkRate() {
  const el = wk('wk-rate');
  if (!el) return;
  const html = work.doc ? workRateHtml(work.doc.rateLimits, work.doc.now) : '';
  if (el.dataset.sig === html) return;
  el.dataset.sig = html;
  el.innerHTML = html;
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

/* The heading's parts for what is selected, or null when there is nothing to head: `ava`, the persona's icon ('' with none); `title`, the
   title (`.wk-term-title`, whose text dialogs reuse, so nothing else goes in it); `line`, the persona's name under the title; `picked`, the
   拾った pill, which follows the state on that line; `meta`, the mono line of the second row (the repository, the branch, the agent and model, the task id; for a session
   with no task its worktree; for a parent's hub its key). `agent` is the session as the board lists it, `agentTip` its long form. The
   state is not here: workTermHeadHtml puts it on the line. */
function workTermTitleHtml(sel, free = null, agent = '', agentTip = '') {
  const agentHtml = agent
    ? (agentTip && agentTip !== agent ? `<span title="${esc(agentTip)}">${esc(agent)}</span>` : esc(agent))
    : '';
  const joinSub = parts => parts.filter(Boolean).join(' · ');
  const ava = persona => {
    const icon = personaIconHtml(persona, TOKEN, 44);
    return icon ? `<span class="wk-hd-ava" title="${esc(PERSONA_TIP)}">${icon}</span>` : '';
  };
  const nameOf = persona => personaName(persona) ? `<span class="persona-name wk-hd-name">${esc(personaName(persona))}</span>` : '';
  if (!sel && free) {
    const label = sessionLabel(free);
    const meta = joinSub([free.branch && esc(free.branch), agentHtml, free.worktree && esc(baseName(free.worktree))]);
    return { ava: '', title: `<div class="wk-term-title">${esc(label.text)}</div>`, line: '', picked: '', meta };
  }
  if (!sel) return null;
  if (sel.parent) {
    const p = sel.parent;
    return {
      ava: ava(sel.persona),
      title: `<div class="wk-term-title">${esc(`${p.number ? `#${p.number} ` : ''}${p.title || p.key}`)}</div>`,
      line: nameOf(sel.persona),
      picked: '',
      meta: joinSub([sel.repo?.nwo && esc(sel.repo.nwo), esc(p.key), 'この親 Issue を動かしている hub']),
    };
  }
  const r = sel.row;
  const data = { now: work.doc?.now, repo: sel.repo.nwo, hubs: sel.repo.hubs || [], sessions: [] };
  const title = r.task?.title || (r.session ? sessionLabel(r.session, false, data).text : r.task?.id || '');
  const meta = joinSub([sel.repo.nwo && esc(sel.repo.nwo), r.session?.branch && esc(r.session.branch), agentHtml, r.task?.id && esc(r.task.id)]);
  // On the line, not in the title: the title's text is reused as the title of dialogs (work-term-view.js), which must not read 拾った.
  const picked = r.task ? pickedUpPillHtml(r.task) : '';
  return { ava: ava(r.persona), title: `<div class="wk-term-title">${esc(title)}</div>`, line: nameOf(r.persona), picked, meta };
}

/* The parent a selection is about, with its repository, or null: the parent itself (`parent:<key>`), or a hub's row when that hub is a
   parent-task hub, paired with its parent as the list pairs them (`hubParent` in `workTree`: by the hub's key, else the one parent its
   board runs). The repository's own hub runs no parent of its own, though its board can be a parent's `hub`. One the document marks
   missing has nothing to open. */
function workSelectedParent(sel) {
  let p = sel?.parent || null;
  const s = sel?.row?.session;
  if (!p && s?.kind === 'hub') {
    const h = (sel.repo.hubs || []).find(x => x.id === s.id) || { parent: !!s.key, key: s.key ?? null, slug: sel.row.board };
    const runs = h.parent ? (sel.repo.parents || []).filter(x => x.hub === (h.slug || sel.row.board)) : [];
    p = runs.find(x => x.key === h.key) || (runs.length === 1 ? runs[0] : null);
  }
  return p && !p.missing ? { ...p, repo: p.repo || sel.repo } : null;
}

/* The entries of a worker's ⋯ menu, from the buttons the session has (so a label, a title and a reason it cannot are said once, in
   `sessionButtons`) and the link and board entries of a session with no task. The heading has 「セッションを閉じる」 and 「IDE」, so
   they are not here; nor is 「再開」, which is in the placeholder over a stopped terminal. */
function workTermMoreItems(s) {
  if (!s || s.kind === 'hub') return [];
  const btns = sessionButtons(s);
  const pick = (list, act) => list.find(b => b.act === act);
  const items = [];
  if (!s.task && sessionState(s) !== 'none') {
    // Linking writes the task and tells the worker, which a session that is not running cannot read.
    const off = s.present ? {} : { disabled: true, title: 'セッションが動いていないため、タスクにも既存のタスクへの紐づけもできません' };
    items.push({ act: 'link-new', icon: 'add_task', label: 'タスクにする…', ...off }, { act: 'link-existing', icon: 'link', label: '既存のタスクに紐づける…', ...off });
  }
  const b = boardOfSession(s);
  const elsewhere = s.task && !b.own && b.slug && boards.some(x => x.slug === b.slug) ? b.slug : null;
  if (elsewhere) items.push({ act: 'goto-board', icon: 'open_in_new', label: 'そのボードで開く', attrs: ` data-board="${esc(elsewhere)}"` });
  items.push(...[pick(btns.bar, 'restart'), pick(btns.bar, 'open'), pick(btns.menu, 'copy'), pick(btns.menu, 'cleanup')].filter(Boolean));
  return items;
}

/* The heading over the terminal. It is pinned: nothing in it depends on the questions, so its height never moves the terminal.
   A hub's has its status in one line; the buttons are on a row under the title, at its right end (a task's Issue and PR, then `workTermHeadActsHtml`, and last a worker's ⋯ menu,
   clicked in work-term-view.js; the answered questions are the strip's, side-tools-view.js). `own` is the session as the board lists it, `hub` the hub when the row is one. */
function workTermHeadHtml(sel, free = null, own = null, hub = null, task = null) {
  const headSession = own || sel?.session || free;
  const parts = workTermTitleHtml(sel, free, sessionAgentLabel(headSession), sessionAgentTip(headSession));
  if (!parts) return '';
  const stateName = own && own.kind !== 'hub' ? sessionState(own) : '';
  const stateWord = STATE_LABEL[stateName] || '';
  const state = stateWord ? `<span class="wk-hd-state" data-state="${esc(stateName)}"><i aria-hidden="true"></i>${esc(stateWord)}</span>` : '';
  let main = parts.title + `<div class="wk-hd-line">${parts.line}${state}${parts.picked}${task ? ghHeadLinksHtml(task) : ''}</div>`;
  if (hub) {
    const hs = hubSessionOf(hub);
    const [text, cls] = hubStatusOf(hub, hs);
    main += workHubStatusLineHtml(text, cls, hubCountsOf(hub));
  }
  const linked = !!own && linkedWorktree(own);
  // The panel's AI 下読み: whether the heading offers to ask for it or to see it.
  taskRead.headMode = task ? taskReadHeadMode(task, taskRead.key === taskReadKey(task) ? taskRead.doc : null, othersNowEst(), prStateOf(task)) : '';
  const acts = workTermHeadActsHtml({
    task: !!task, ownRead: taskRead.headMode, parent: !!workSelectedParent(sel), hub: !!hub, ide: linked,
    close: linked && own.kind === 'worker' && !!own.present,
    closeWhy: own && restartingNow(own) ? '再起動しています' : '',
    checkpointWait: own && checkpointPending(own) ? checkpointWaitTitle(own) : '',
  })
    // The ⋯ menu is the last item of the row.
    + workTermMoreHtml(workTermMoreItems(own));
  // The switch between the terminal and the persona chat view, at the right end of the first row (persona-chat-view.js).
  const view = typeof personaChatHeadMode === 'function' ? personaChatHeadMode() : '';
  const top = `<div class="wk-hd-top">${parts.ava}<div class="wk-hd-main">${main}</div>${view ? workTermViewSwitchHtml(view) : ''}</div>`;
  const second = parts.meta || acts
    ? `<div class="wk-hd-meta"><div class="wk-term-sub">${parts.meta}</div>${acts ? `<span class="wk-hd-acts">${acts}</span>` : ''}</div>`
    : '';
  return `<div class="wk-hd">${top}${second}</div>`;
}

/* Over the terminal whose connection ended while its session is still there: why it is covered, and the way back. */
const workReconnectHtml = () => '<div class="tp-ph-head">ターミナルの接続が切れました</div>'
  + `<div><button type="button" class="btn-m3-tonal" data-tp-reconnect>${qcIcon('sync')}<span>再接続</span></button></div>`;

/* Over the terminal of a session that has none: what the board view's placeholder says, and 「再開」 for a stopped worker that can be
   resumed, so the person can pick up where the terminal was. */
function workPlaceholderHtml(s) {
  const bar = hasSession(s) ? sessionButtons(s).bar : [];
  const resume = canResume(s) ? bar.find(b => b.act === 'resume') : null;
  const fromCheckpoint = bar.find(b => b.act === 'checkpoint-start');
  const buttons = [resume, fromCheckpoint].filter(Boolean).map(actionButtonHtml).join('');
  return termPlaceholderHtml(s) + (buttons ? `<div>${buttons}</div>` : '');
}

/* The selection the heading was last drawn for. */
let workHeadFor = null;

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
  const moreFocus = moreOpen ? document.activeElement?.closest?.('#wk-term-head [data-wk-more-act]')?.dataset.wkMoreAct : null;
  // Drawing the heading again replaces its buttons: the keyboard on one of them (an act, 「下読み」, the ⋯ button, 「ターミナル」 / 「チャット」) is put back on the
  // same button of the new heading, if it has one. (A choice in the ⋯ menu is put back below.)
  const held = document.activeElement?.closest?.('#wk-term-head button');
  const heldAt = !held ? null : held.dataset.wkTermAct ? `[data-wk-term-act="${CSS.escape(held.dataset.wkTermAct)}"]`
    : held.dataset.ownRead != null ? '[data-own-read]' : held.dataset.wkMore != null ? '[data-wk-more]' : held.dataset.pcView != null ? '[data-pc-view]' : null;
  const drawHead = () => setWorkTermPart('head', wk('wk-term-head'), workTermHeadHtml(sel, free, own, hub, task));
  const chatMode = () => (typeof personaChatHeadMode === 'function' ? personaChatHeadMode() : '');
  const chatAtHead = chatMode();
  const restoreHeld = () => {
    if (heldAt && !held.isConnected && !wk('wk-term-head').contains(document.activeElement)) {
      wk('wk-term-head').querySelector(`${heldAt}:not(:disabled)`)?.focus({ preventScroll: true });
    }
  };
  drawHead();
  restoreHeld();
  // The strip's panels are told the selection: the open one draws it, and a hidden one keeps its count.
  sideToolsSync(sideSelOf(task, ds || free));
  if (moreOpen && typeof openWorkMore === 'function' && wk('wk-term-head').querySelector('.wk-more-menu')?.hidden) {
    openWorkMore({ focus: false });
    if (moreFocus) wk('wk-term-head').querySelector(`[data-wk-more-act="${CSS.escape(moreFocus)}"]:not(:disabled)`)?.focus();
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
  if (workTerm.term) workTerm.term.focus();
  else note('ターミナルは開いていません', true, '左の一覧から、セッションのある仕事を選んでください');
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
  const scope = orgScope(), choice = workRepoChoice();
  for (const j of workJudge().values()) {
    // Only what the list shows: the rows of another organisation were not seen to be read.
    if (j.cls !== 'new' || !workInShown(j.entry.nwo, scope, choice)) continue;
    byRepo.set(j.entry.nwo, [...(byRepo.get(j.entry.nwo) || []), [j.entry.id, { left: now, read: now }]]);
  }
  for (const [nwo, patches] of byRepo) workWriteMarks(nwo, patches);
}

/* The button beside a row: 既読にする (`left` too, as mark-all-read writes it, so 離れていた間に starts there). */
function workMarkRow(id, patch) {
  const e = work.entries.get(id);
  if (!e) return;
  workWriteMarks(e.nwo, [[id, patch]]);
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
   the toggle. The inline overflow lives only as long as the animation: the stylesheet must not set it on a group (see my-work.css). */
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
  if ((b = e.target.closest('[data-wk-read]'))) return workMarkRow(b.dataset.wkRead, { read: workServerNow(), left: workServerNow() });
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

/* A row chosen with a click, or with Enter on it (a button's Enter is a click): selected, and its terminal takes the keyboard, so the
   person can type at once. A terminal of this session already up is focused now; one still to be mounted or loaded asks `focusFor`
   when xterm is ready (syncTermSlot). Set after selecting, as drawing the selection may refocus the row, which clears it (shortcuts.js). */
function workChooseRow(r) {
  selectWorkRow(r);
  if (!r.s?.id) return;
  const subject = `${r.board}/${r.s.id}`;
  workTerm.focusFor = subject;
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

/* A width the person drags from an edge, or moves with the arrow keys, or puts back with a double click. `at` is the
   width the pointer's x asks for; `apply` sets it. `dir` is -1 for an edge on the left of what it widens, where the left arrow widens.
   `min` and `reset` may be functions, for a handle whose range is the one of whatever it widens now (the strip's panels, side-tools-view.js).
   Saved when the pointer is let go. */
function bindWidthHandle(handle, { read, apply: set, min: lo, max, reset: back, at, dir = 1 }) {
  const min = () => (typeof lo === 'function' ? lo() : lo);
  const reset = () => (typeof back === 'function' ? back() : back);
  // A separator that can be focused says where it stands.
  // `reset` may be null (the size the page picks itself): the handle then says the width it has now.
  const apply = w => { set(w); handle.setAttribute('aria-valuenow', String(w ?? read())); };
  handle.setAttribute('aria-valuemin', String(min()));
  handle.setAttribute('aria-valuemax', String(max()));
  handle.setAttribute('aria-valuenow', String(read()));
  const clamp = w => Math.round(Math.max(min(), Math.min(max(), w)));
  handle.addEventListener('pointerdown', e => {
    if (matchMedia('(max-width: 720px)').matches) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    document.body.classList.add('wk-dragging');
    // The handle held, for a page with more than one (the columns' and the list's): only it is lit.
    handle.classList.add('dragging');
    const move = ev => apply(clamp(at(ev.clientX)));
    const end = () => {
      handle.classList.remove('dragging');
      handle.removeEventListener('pointermove', move);
      handle.removeEventListener('pointerup', end);
      handle.removeEventListener('pointercancel', end);
      handle.removeEventListener('lostpointercapture', end);
      // A capture lost with no pointerup must not leave the page marked as dragging.
      if (!document.body.classList.contains('wk-dragging')) return;
      document.body.classList.remove('wk-dragging');
      savePrefs();
    };
    handle.addEventListener('pointermove', move);
    handle.addEventListener('pointerup', end);
    handle.addEventListener('pointercancel', end);
    handle.addEventListener('lostpointercapture', end);
  });
  handle.addEventListener('keydown', e => {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
    e.preventDefault();
    apply(clamp(read() + (e.key === 'ArrowRight' ? 24 : -24) * dir));
    savePrefs();
  });
  handle.addEventListener('dblclick', () => {
    apply(reset());
    savePrefs();
  });
}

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
