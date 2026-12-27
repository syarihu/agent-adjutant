/* ── いまの仕事: the rows of the list ──
   What the work document becomes: the rows, their tree by repository, hub and parent, and what the address selects. The page's
   state (`work`, `nav`, `boards`) is read when a function is called. Loaded before my-work.js; it only defines. */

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

/* The nodes with their keys and what they hold, which is what decides a rebuild: a row or a header that only changed
   its words is replaced alone. */
function workShape(items, folded) {
  return items.map(it => it.row ? `${it.place}:${it.row.key}` : [it.key, folded.has(it.key), it.kind === 'parent' ? 1 : 0, (it.hubs || []).map(c => c.key), it.head ? it.head.key : null, folded.has(it.key) ? [] : workShape(it.items, folded)]);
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
