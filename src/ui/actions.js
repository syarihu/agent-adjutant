// ── the actions, each one logging the adj command it maps to ──────────

async function move(id, to, before) {
  // Cards of several boards share one queue order only on their own board.
  if (scopeAll()) return;
  const task = (state.tasks || []).find(t => t.id === id);
  if (!task || !canDrop(columnOf(task), to)) return;
  if (columnOf(task) === 'backlog' && to === 'queued') return openHandoverDialog(id, before);
  if (to === 'backlog') {
    await update(id, { status:'backlog' },
      `adj task update --id ${id} --status backlog`,
      'hub は着手の直前に status を読むため、戻したものはスキップされます');
    return;
  }
  // Reordering inside 待ち: the dropped card takes the position of the one it landed on.
  const order = await queueOrder(id, before);
  if (order == null) return;
  await update(id, { order }, `adj task update --id ${id} --order ${order}`,
    'hub がキューの先頭から取得する順序です');
}

/* The order that puts a task just before `before` in 待ち, or at its end without one.
   Orders are not positions: a new task takes the highest order of every task plus one, so the
   queue can read 12, 15, 20. The task takes the gap below the one it lands on. When there is
   no gap, that one and the ones after it move down first, so no two queued tasks share an
   order. They move from the last one up, each into an order nobody holds, so a request that
   fails part way leaves the queue in the same sequence with no order shared. Null then. */
async function queueOrder(id, before) {
  if (scopeAll()) return null;
  const queue = (state.tasks || []).filter(t => t.status === 'queued' && t.id !== id)
    .sort((a, b) => (a.order || 0) - (b.order || 0));
  const at = before ? queue.findIndex(t => t.id === before) : -1;
  if (at < 0) return (queue.length ? (queue[queue.length - 1].order || 0) : 0) + 1;
  const floor = at > 0 ? (queue[at - 1].order || 0) + 1 : 0;
  const target = queue[at].order || 0;
  if (target > floor) return target - 1;
  const shifts = [];
  let next = floor + 1;
  for (const t of queue.slice(at)) {
    if ((t.order || 0) >= next) break;
    shifts.push([t.id, next++]);
  }
  for (const [tid, order] of shifts.reverse()) {
    const line = `adj task update --id ${tid} --order ${order}`;
    try {
      await api(`/api/tasks/${encodeURIComponent(tid)}`, {
        method:'POST', body: JSON.stringify({ order }),
      });
      note(line, false, '間に入れる場所を空けるため後ろへずらしました');
    } catch (e) {
      note(`${line} → ${e.message}`, true);
      return null;
    }
  }
  return floor;
}

let handoverTargetTaskId = null;
let handoverTargetBefore = null;

/* Opened by an IDE button while no editor is configured: what to write, and where. */
function openIdeDialog() {
  document.getElementById('ide-config-path').textContent = state.configPath || '';
  document.getElementById('ide-dialog').showModal();
}

/* Asked before a worker's tab is closed, in the page rather than with confirm(), which reads
   like any other browser prompt. Only the button that says so closes it: cancel, Escape and the
   header's close button all leave the worker running. 「状態を保存して閉じる」 is a third answer, offered only for a session the
   board says can be asked (`canCheckpointClose`): it asks the worker to write its state first and the board closes the tab after. */
let closeTarget = null;
/* The running worker session of a worktree, as the board lists it: the checkpoint is asked of a session, not of a worktree. */
const workerSessionOf = worktree => (state.sessions || []).find(x => x.kind === 'worker' && x.worktree === worktree && x.present) || null;
function openCloseDialog(worktree) {
  closeTarget = worktree;
  document.getElementById('close-worktree-name').textContent = baseName(worktree);
  document.getElementById('close-worktree-path').textContent = worktree;
  const offer = canCheckpointClose(workerSessionOf(worktree));
  document.getElementById('close-checkpoint').hidden = !offer;
  document.getElementById('close-checkpoint-note').hidden = !offer;
  const dialog = document.getElementById('close-dialog');
  dialog.returnValue = '';
  dialog.showModal();
}
document.getElementById('close-dialog').addEventListener('close', e => {
  const worktree = closeTarget;
  closeTarget = null;
  // A worker that stopped while the dialog was open has no tab left to close.
  const running = (state.workers || []).some(w => w.worktree === worktree && w.present);
  if (e.target.returnValue === 'close' && worktree && running) worktreeAct('close', worktree, true);
  // Looked up again: what the board offered when the dialog opened may have changed under it.
  const session = e.target.returnValue === 'checkpoint' && worktree ? workerSessionOf(worktree) : null;
  if (session && canCheckpointClose(session)) requestCheckpointClose(session);
});

/* Asked before a PR's reader is closed, in the page like the worker's tab above. Only the button that says so closes it; when it
   does, the PR is looked at again, since the reader may have ended while the dialog was open. */
let readerCloseTarget = null;
function openReaderCloseDialog(id) {
  readerCloseTarget = id;
  const rec = prRecOf(id);
  document.getElementById('reader-close-name').textContent = rec ? `${rec.repo} #${rec.number}` : id;
  document.getElementById('reader-close-running').hidden = rec?.ai?.status !== 'running';
  const dialog = document.getElementById('reader-close-dialog');
  dialog.returnValue = '';
  dialog.showModal();
}
document.getElementById('reader-close-dialog').addEventListener('close', e => {
  const id = readerCloseTarget;
  readerCloseTarget = null;
  if (e.target.returnValue === 'close' && id && prReaderOpen(prRecOf(id))) othersCloseReader(id);
});

/* How a hub is named in its panel and where a hub is chosen. */
function hubLabel(h) {
  if (!h.parent) return 'リポジトリの hub';
  return h.key ? `親タスク ${h.key} の hub` : '親タスクの hub（キー不明）';
}
/* The name a hub's row has room for; the whole of `hubLabel` is its title. */
function hubShortName(h) {
  if (!h.parent) return 'リポジトリ';
  return h.key || '親タスク（キー不明）';
}
/* What a hub's row is titled: the repository's name for its own hub, the parent task's title for
   a parent-task hub (null until it is known, when the row keeps its key). */
function hubTitle(h, data = state) {
  if (!h.parent) return repoName(data);
  return h.title || null;
}
function repoName(data = state) {
  return (data.repo || '').split('/').pop() || null;
}
/* The hub this page is served for; the list always includes the board's own. */
function pageHub() {
  return (state.hubs || []).find(h => h.name === state.hubName) || null;
}
/* The tab's title. The board's name comes first so a narrow tab still shows it, and a parent-task
   hub's title is the one the hub's panel shows (`hubTitle`), so the two never disagree. */
function boardTitle() {
  if (watchOn()) return `${watchRepoOf(nav.watch) || '見張り'} — adj`;
  if (view === 'work') return nav.list === 'review' ? 'レビュー — adj' : 'いまの仕事 — adj';
  if (scopeAll()) return 'すべて — adj';
  const entry = selectedBoard();
  if (entry) {
    const repo = entry.nwo.split('/').pop();
    return entry.hub ? `${boardName(entry)} — ${repo}` : `${repo} — adj`;
  }
  const repo = repoName();
  if (!repo) return 'adj';
  const h = pageHub();
  if (!h || !h.parent) return `${repo} — adj`;
  const label = h.key ? [h.key, hubTitle(h)].filter(Boolean).join(' ') : hubShortName(h);
  return `${label} — ${repo}`;
}

/* ── the boards in the sidebar ── */
const selectedBoard = () => multiBoard && nav.board && nav.board !== 'all' ? boards.find(b => b.slug === nav.board) || null : null;
const repoNameOf = b => (b.nwo || '').split('/').pop() || b.nwo || '';
/* A repository's board is named for the repository, a parent-task hub's for its key and, once
   it is known, the parent task's title. */
const boardName = b => b.hub ? [b.hub, b.title].filter(Boolean).join(' ') : repoNameOf(b);

function initialsOf(b) {
  if (b.hub) return (/(\d+)\s*$/.exec(b.hub) || [])[1] || b.hub.slice(0, 3);
  const name = repoNameOf(b);
  const parts = name.split(/[-_.]/).filter(Boolean);
  return (parts.length > 1 ? parts[0][0] + parts[1][0] : name.slice(0, 2)).toUpperCase();
}

const rowStartedAt = {};
const rowStartingNow = b => rowStartedAt[b.slug] != null && Date.now() - rowStartedAt[b.slug] < HUB_STARTING_MS
  // A hand-over's stop and start, which the board's state tells: no start is offered between the two.
  || (state.hubs || []).some(h => h.slug === b.slug && handOverTurning(h));

/* The hub's state in the words a row has room for. */
function boardState(b) {
  if (b.hubPresent) return { tone: 'good', text: b.hub ? '親タスク hub' : 'リポジトリ hub', stopped: false };
  const since = sinceLabel(b.hubLastAlive);
  return {
    tone: b.hubStale ? 'bad' : 'off',
    text: rowStartingNow(b) ? '起動しています…' : `停止中${since ? ` · ${since}` : ''}`,
    stopped: true,
  };
}

/* What a row of the list says under its name: the kind of hub, and that it is stopped. A hub that is being started says so
   in place of the stop. */
function boardSubText(b, st) {
  const kind = b.hub ? '親タスク hub' : 'リポジトリ hub';
  if (!st.stopped) return kind;
  return rowStartingNow(b) ? '起動しています…' : `${kind} · 止まっています`;
}

/* The number of tasks still open on a board, at the right of its row; nothing at zero. */
const openCountHtml = n => `<span class="rail-count${n ? '' : ' zero'}" title="開いているタスク">${n}</span>`;

function boardRowHtml(b, { child, open, chevron, folded }) {
  const st = boardState(b);
  const current = nav.board === b.slug && nav.view !== 'work';
  const sub = boardSubText(b, st);
  const start = st.stopped
    ? `<button type="button" class="start-btn" data-start-slug="${esc(b.slug)}" title="hub を起動します" ${rowStartingNow(b) ? 'disabled' : ''}>起動</button>` : '';
  // A stopped hub opens too: the sidebar offers 「hub を起動」 over its terminal, and 「hub の詳細」 (再同期 among it) from its heading.
  const term = `<button type="button" class="hubterm-btn" data-hub-term="${esc(b.slug)}" title="この hub を開く" aria-label="この hub を開く"><span class="material-symbols-outlined" aria-hidden="true">terminal</span></button>`;
  const toggle = chevron
    ? `<button type="button" class="repo-toggle" data-fold="${esc(b.nwo)}" aria-expanded="${!folded}" title="${folded ? 'hub を開く' : 'hub をたたむ'}" aria-label="${folded ? 'hub を開く' : 'hub をたたむ'}"><span class="material-symbols-outlined" aria-hidden="true">expand_more</span></button>` : '';
  return `<div class="board-row ${child ? 'child' : 'repo'}${st.stopped ? ' stopped' : ' live'}" role="link" tabindex="0" data-board="${esc(b.slug)}"${current ? ' aria-current="page"' : ''} title="${esc(boardName(b))}">
    <span class="avatar" aria-hidden="true">${esc(initialsOf(b))}</span>
    <span class="hub-dot ${st.tone}" title="${esc(st.stopped ? '停止中' : '稼働中')}"></span>
    <span class="txt"><span class="name">${esc(boardName(b))}</span><span class="sub">${esc(sub)}</span></span>
    <span class="counts">${openCountHtml(open)}</span>
    ${start}${term}${toggle}</div>`;
}

/* Boards as the sidebar lists them: repositories by name, each with its own board and then its
   parent-task hubs by name. */
function repoGroups(list) {
  const repos = [];
  for (const b of list) {
    let group = repos.find(r => r.nwo === b.nwo);
    if (!group) repos.push(group = { nwo: b.nwo, repo: null, children: [] });
    if (b.hub) group.children.push(b); else group.repo = b;
  }
  repos.sort((a, b) => a.nwo.localeCompare(b.nwo));
  for (const r of repos) r.children.sort((a, b) => (a.hub || '').localeCompare(b.hub || ''));
  return repos;
}
const orderedBoards = list => repoGroups(list).flatMap(r => [...(r.repo ? [r.repo] : []), ...r.children]);

/* The address `boardFollowOrg` last looked at. */
let boardFollowedAddr = null;

/* The address moved to a board of another organisation (a link, back or forward): the organisation follows it, as the work view's does
   for a row. Only when the address moved, so that choosing another organisation in its menu is not undone. */
function boardFollowOrg() {
  if (!multiBoard) return;
  // The work view has its own; forgetting the address here means a later return to a board address is looked at again.
  if (nav.view === 'work') { boardFollowedAddr = null; return; }
  const addr = nav.board;
  if (addr === boardFollowedAddr) return;
  if (!addr || addr === 'all') { boardFollowedAddr = addr; return; }
  // The list is not in yet: not recorded, so the next draw looks again.
  const b = boards.find(x => x.slug === addr);
  if (!b) return;
  // Recorded before the switch: it tells the listener, which draws the rows again.
  boardFollowedAddr = addr;
  if (b.nwo && orgOf(b.nwo) !== currentOrg()) setCurrentOrg(orgOf(b.nwo));
}

function renderBoardRows() {
  boardFollowOrg();
  const box = document.getElementById('board-rows');
  if (!multiBoard) {
    if (box) box.innerHTML = '';
    return;
  }
  if (!box) return;
  // A parent-task hub that is finished is out of the list, unless it is the one being read.
  // Only the selected organisation's boards are listed.
  const scope = orgScope();
  const shown = boards.filter(b => orgInScope(scope, b.nwo) && (!b.finished || nav.board === b.slug));
  const repos = repoGroups(shown);
  const live = boards.filter(b => !b.finished && orgInScope(scope, b.nwo));
  const open = live.reduce((n, b) => n + (b.open || 0), 0);
  const allCurrent = scopeAll() && nav.view !== 'work';
  let html = `<div class="board-row all" role="link" tabindex="0" data-board="all"${allCurrent ? ' aria-current="page"' : ''} title="すべてのボード">
    <span class="avatar" aria-hidden="true"><span class="material-symbols-outlined" style="font-size:18px;">dashboard</span></span>
    <span class="txt"><span class="name">すべて</span><span class="sub">${repos.length} リポジトリ</span></span>
    <span class="counts">${openCountHtml(open)}</span></div>`;
  for (const r of repos) {
    const folded = prefs.boardsFolded.includes(r.nwo);
    const own = r.repo;
    const withChildren = r.children.length > 0;
    let rows = '';
    if (own) {
      const hidden = folded && withChildren;
      // Folded away, the parent-task hubs' tasks are counted on the repository's row.
      const count = (own.open || 0) + (hidden ? r.children.reduce((n, c) => n + (c.open || 0), 0) : 0);
      rows += boardRowHtml(own, { child: false, open: count, chevron: withChildren, folded });
    } else {
      // Parent-task hubs whose repository has no board of its own: a header with no page.
      rows += `<div class="board-row repo unlinked" title="${esc(r.nwo)}">
        <span class="avatar" aria-hidden="true">${esc((r.nwo.split('/').pop() || '').slice(0, 2).toUpperCase())}</span>
        <span class="txt"><span class="name">${esc(r.nwo.split('/').pop())}</span><span class="sub">${esc(r.nwo.split('/')[0])}</span></span>
        <button type="button" class="repo-toggle" data-fold="${esc(r.nwo)}" aria-expanded="${!folded}" title="${folded ? 'hub を開く' : 'hub をたたむ'}" aria-label="${folded ? 'hub を開く' : 'hub をたたむ'}"><span class="material-symbols-outlined" aria-hidden="true">expand_more</span></button></div>`;
    }
    for (const c of r.children) {
      rows += boardRowHtml(c, { child: true, open: c.open || 0 });
    }
    html += `<div class="repo-group${folded && withChildren ? ' collapsed' : ''}">${rows}</div>`;
  }
  const sig = html;
  // Not rebuilt for the same rows: that would drop the focus and a click in progress.
  if (box.dataset.sig === sig) return;
  box.dataset.sig = sig;
  box.innerHTML = html;
}

document.getElementById('board-rows').addEventListener('click', e => {
  const term = e.target.closest('button[data-hub-term]');
  if (term) {
    e.stopPropagation();
    const b = boards.find(x => x.slug === term.dataset.hubTerm);
    if (b) openHubPanelOf(b);
    return;
  }
  const start = e.target.closest('button[data-start-slug]');
  if (start) {
    e.stopPropagation();
    const b = boards.find(x => x.slug === start.dataset.startSlug);
    if (b) hubStartAt(`/b/${b.slug}`, b.hubId, b.hub, b);
    return;
  }
  const fold = e.target.closest('button[data-fold]');
  if (fold) {
    const nwo = fold.dataset.fold;
    const at = prefs.boardsFolded.indexOf(nwo);
    if (at >= 0) prefs.boardsFolded.splice(at, 1); else prefs.boardsFolded.push(nwo);
    savePrefs();
    renderBoardRows();
    return;
  }
  const row = e.target.closest('.board-row[data-board]');
  if (row) openBoard(row.dataset.board);
});
document.getElementById('board-rows').addEventListener('keydown', e => {
  if (e.key !== 'Enter' && e.key !== ' ') return;
  const row = e.target.closest('.board-row[data-board]');
  if (!row || e.target !== row) return;
  e.preventDefault();
  openBoard(row.dataset.board);
});

// Another organisation was selected: its boards are listed, and 「すべて」 reads them instead of the old one's.
onOrgChange(() => {
  renderBoardRows();
  if (!scopeAll()) return;
  // A round in flight for the old organisation is dropped.
  navEpoch++;
  allRound = false;
  state = Object.keys(boardStates).length ? mergeStates(readBoards(), Math.floor(Date.now() / 1000)) : emptyState();
  boardMotionCached();
  render();
  refreshAllBoards(true);
});

/* A row of the sidebar: that board, in the view that is open. 「いまの仕事」 is not a view of
   a board, so it opens the board's cards. */
function openBoard(slug) {
  go({ board: slug, view: nav.view === 'work' ? 'agent' : nav.view, task: null });
}

/* A board's hub on its terminal, beside the board: in place when this page's state lists the
   hub, else on the board it belongs to, where the address opens it after the first poll. */
function openHubPanelOf(b) {
  const ref = HUB_REF + b.hubId;
  const listed = view === 'board' && !scopeAll() && (state.hubs || []).some(h => h.id === b.hubId && h.slug === b.slug);
  if (listed) return openTaskPanel(ref, 'term');
  go({ board: b.slug, view: 'agent', task: ref, pane: 'term' });
}

/* The hub panel draws from client-side markers (starting, resetting) as well as from state, which
   change without a poll. */
function redrawHubPanel() { if (isHubRef(selectedTaskId)) renderTaskPanel(); }

/* The tab's title, with the count of what is new in front of it: on the resident server that is the number of 新着 in 「いまの仕事」, both lists of it,
   of the selected organisation (the others' wait on the organisation switch's badge); on
   a board served alone what waits on the person on it. */
function renderDocTitle() {
  const sum = multiBoard ? workBadgeCount() : waitingIn() + (state.waits || []).length;
  document.title = (sum ? `(${sum}) ` : '') + boardTitle();
}

/* The board's head: its name in bold, and what the board is. A board's own screen is the only one that has
   it; the tab's title (renderDocTitle) is the page's for every view. */
function renderBoardHead() {
  renderDocTitle();
  const title = document.getElementById('board-title');
  if (!title || view !== 'board') return;
  // 「見張り」 has a head of its own (watch.js), and puts the board's back when it is left.
  if (watchRenderChrome()) return;
  const entry = selectedBoard();
  // A repository's board is named for the repository, a hub's board for the repository and the hub.
  const name = scopeAll() ? 'すべて'
    : entry ? (entry.hub ? `${repoNameOf(entry)} · ${boardName(entry)}` : boardName(entry))
    : (pageHub()?.parent ? (pageHub().key || '') : (repoName() || 'タスクボード'));
  title.innerHTML = `<strong class="board-head-name">${esc(name)}</strong><span class="board-head-sub">エージェントの作業</span>`;
  // On the resident server a hub opens from its row in the list; a board served alone has no list, so the head keeps the way in.
  const hubBtn = document.getElementById('board-hub');
  if (hubBtn) hubBtn.hidden = multiBoard;
}

/* Start the hub of the board at `base`. The route is the resident's, so it works from any
   page. */
async function hubStartAt(base, hubId, key, row = null) {
  if (row && rowStartingNow(row)) return note('hub を起動', false, 'hub を起動しています');
  const line = key ? `adj hub --tab --hub=${key}` : 'adj hub --tab';
  try {
    const data = await boardApi(base, `/api/hubs/${encodeURIComponent(hubId)}/start`, { method: 'POST', body: '{}' });
    if (row && !data.alreadyRunning) rowStartedAt[row.slug] = Date.now();
    note(line, false, data.alreadyRunning ? 'hub はすでに動いています' : 'hub を tmux で起動しました');
    await refreshBoards();
    renderBoardRows();
    redrawHubPanel();
  } catch (e) {
    note(`${line} → ${e.message}`, true);
  }
}

async function hubStart(id) {
  const h = (state.hubs || []).find(x => x.id === id);
  if (!h) return;
  // A start now would resume the old conversation, or open a second window.
  if (hubStartingNow(h)) return note('hub を起動', false, 'hub を起動しています');
  await hubStartAt(BASE, id, h.key);
  await refresh();
}

let hubStopTarget = null;
let hubStopMode = 'stop';
/* One dialog for all four: `mode` is 'stop' for a hub that keeps its place in the list,
   'close' for a parent-task hub that leaves it, 'reset' for one that is started again on
   a new conversation, and 'restart' for one that is started again on the same one. */
function openHubStopDialog(id, mode = 'stop') {
  const h = (state.hubs || []).find(x => x.id === id);
  if (!h) return;
  if (hubTurnover(h)) return note(`${hubTurnover(h)}。終わってから操作してください`, true);
  if (mode === 'close' && hubStartingNow(h)) return note('hub を起動しています。起動してから閉じてください', true);
  hubStopTarget = id;
  hubStopMode = mode;
  const closing = mode === 'close';
  const resetting = mode === 'reset';
  const restarting = mode === 'restart';
  const running = h.state?.present;
  const label = restarting ? 'セッションを再起動' : resetting ? 'hub をリセット' : closing ? 'hub を閉じる' : 'hub を止める';
  document.getElementById('hub-stop-heading').textContent = label;
  document.getElementById('hub-stop-confirm').textContent = label;
  document.getElementById('hub-stop-icon').textContent = restarting ? 'autorenew' : resetting ? 'fiber_new' : 'stop_circle';
  // A restart is not a loss, so it does not wear the red of the others.
  document.getElementById('hub-stop-submit').className = restarting ? 'btn-m3-primary' : 'btn-m3-danger';
  const hubSession = (state.sessions || []).find(x => x.kind === 'hub' && x.id === h.id);
  fillWarnings('hub-stop-warnings', restarting && hubSession ? restartWarnings(hubSession) : []);
  document.getElementById('hub-stop-lead').textContent = restarting
    ? `${h.name} を止めて、同じ会話で起動し直します（adj hub --resume${h.key ? ` --hub ${h.key}` : ''} と同じです）。`
    : resetting
    ? `${h.name} を新しい会話で起動し直します（adj hub --new${h.key ? ` --hub ${h.key}` : ''} と同じです）。${running ? '動いている tmux のペインを閉じて hub を止めてから起動します。' : ''}`
    : closing
      ? `${h.name} を閉じます。${running ? '動いている tmux のペインを閉じて hub を止め、' : ''}一覧から外します。`
      : `${h.name} が動いている tmux のペインを閉じます。hub は止まります。`;
  document.getElementById('hub-stop-note').textContent = restarting
    ? `受信箱・タスク・gate の記録と動いている worker はそのまま残ります。起動し直した hub は受信箱を読み直して続けます${h.inboxCount ? `（未読 ${h.inboxCount} 件）` : ''}。`
    : resetting
    ? '今の会話は再開されません（会話そのものは消えませんが、このあと adj hub --resume で戻るのは新しい会話です。会話を記録しない runner では戻り先がなくなります）。受信箱・タスク・gate の記録と動いている worker はそのまま残り、新しい hub が起動時に受信箱を処理します。'
    : closing
      ? 'このハブを閉じて一覧から外します。タスク・gate・受信箱の記録は残り、同じキーで起動すると引き継ぎます。'
      : '受信箱・タスク・gate の記録は残ります。次に起動すると、hubAutoResumeHours 以内なら同じ会話を再開します。';
  const dialog = document.getElementById('hub-stop-dialog');
  dialog.returnValue = '';
  dialog.showModal();
}
// The dialog is shared with the code-review hub's (my-work-others-view.js), whose own listener acts when `hubStopTarget` is null here.
document.getElementById('hub-stop-dialog').addEventListener('close', e => {
  const id = hubStopTarget;
  hubStopTarget = null;
  if (e.target.returnValue === 'stop' && id) {
    if (hubStopMode === 'close') hubClose(id);
    else if (hubStopMode === 'reset') hubReset(id);
    else if (hubStopMode === 'restart') hubRestart(id);
    else hubStop(id);
  }
});

/* Stop the hub if it runs and start it on a new conversation, as `adj hub --new` does. The
   starting markers are the ones a start from the + menu sets, so no start button is offered
   while the new window comes up. */
async function hubReset(id) {
  const h = (state.hubs || []).find(x => x.id === id);
  if (!h) return;
  if (hubTurnover(h)) return note(`${hubTurnover(h)}。終わってから操作してください`, true);
  const line = `adj hub --tab --new${h.key ? ` --hub=${h.key}` : ''}`;
  const run = async () => {
    const data = await api(`/api/hubs/${encodeURIComponent(id)}/reset`, { method: 'POST', body: '{}' });
    if (!data.alreadyRunning) {
      if (h.parent) { if (h.key) hubKeyStartedAt[h.key] = Date.now(); } else repoHubStartedAt = Date.now();
    }
    return data;
  };
  const body = async () => {
    // From here until the answer the hub counts as starting: the request spans the stop and
    // the window opening, and a poll in between sees a stopped hub whose start button would
    // resume the old conversation. Added and removed in this one function, so that no early
    // return can leave the hub marked.
    hubResetting.add(id);
    renderBoardRows();
    redrawHubPanel();
    showSessNotice('hub をリセットしています…');
    try {
      const data = await run();
      const text = data.reset === false
        ? (data.wasRunning ? 'hub を止めましたが、別の起動が先に hub を立ち上げたため新しい会話にはなっていません' : 'hub はすでに動いているため、リセットしませんでした')
        : data.alreadyRunning ? 'hub はすでに動いています' : '新しい会話で hub を起動しました';
      note(line, false, text);
      showSessNotice(text);
      if (selectedTaskId === HUB_REF + id) panelTerm.reconnect = true;
      // Inside the try and before the id is released: the redraw that follows must see the
      // state after the reset, not the one the old hub left.
      await refresh();
    } catch (e) {
      note(`${line} → ${e.message}`, true);
      showSessNotice(`hub をリセットできませんでした: ${e.message}`, true);
      // The hub may have been stopped before the start failed.
      await refresh();
    } finally {
      hubResetting.delete(id);
      // `refresh` draws nothing when the state is unchanged, so the buttons are redrawn here.
      renderBoardRows();
      redrawHubPanel();
    }
  };
  return sessAct(`hub-reset-${id}`, 'hub をリセット', body);
}

/* Stop the hub and start it again on the same conversation, as `adj hub --resume` does. Like
   `hubReset`, the hub counts as starting from the request until the new process shows, so no
   start button is offered that would open a second window. */
async function hubRestart(id) {
  const h = (state.hubs || []).find(x => x.id === id);
  if (!h) return;
  if (hubTurnover(h)) return note(`${hubTurnover(h)}。終わってから操作してください`, true);
  const line = `adj hub --tab --resume${h.key ? ` --hub=${h.key}` : ''}`;
  const body = async () => {
    // Set here and dropped only on failure: on success it stays until the new hub shows (see
    // `restartPending`), because the answer comes when its window opens, not when it is up.
    hubRestarting.set(id, { pid: h.state?.pid ?? null, at: Date.now() });
    renderBoardRows();
    redrawHubPanel();
    showSessNotice('hub を再起動しています…');
    try {
      const data = await api(`/api/hubs/${encodeURIComponent(id)}/restart`, { method: 'POST', body: '{}' });
      if (data.restarted === false) hubRestarting.delete(id);
      else hubRestarting.set(id, { pid: h.state?.pid ?? null, at: Date.now() });
      const text = data.restarted === false
        ? (data.wasRunning ? 'hub を止めましたが、別の起動が先に hub を立ち上げたため再起動にはなっていません' : 'hub はすでに動いているため、再起動しませんでした')
        : '同じ会話で hub を再起動しました';
      note(line, false, text);
      showSessNotice(text);
      if (panelTerm.sessionId === id) panelTerm.reconnect = true;
      await refresh();
    } catch (e) {
      hubRestarting.delete(id);
      note(`${line} → ${e.message}`, true);
      showSessNotice(`セッションを再起動できませんでした: ${e.message}`, true);
      // The hub may have been stopped before the start failed.
      await refresh();
    } finally {
      renderBoardRows();
      redrawHubPanel();
    }
  };
  return sessAct(`hub-restart-${id}`, 'セッションを再起動', body);
}

async function hubStop(id) {
  const h = (state.hubs || []).find(x => x.id === id);
  if (!h) return;
  if (hubTurnover(h)) return note(`${hubTurnover(h)}。終わってから操作してください`, true);
  const line = `tmux kill-pane (hub ${h.name})`;
  try {
    const data = await api(`/api/hubs/${encodeURIComponent(id)}/stop`, { method: 'POST', body: '{}' });
    clearHubStarting(h);
    redrawHubPanel();
    note(line, false, data.wasRunning ? 'hub を止めました' : 'hub はすでに止まっていました（記録を片付けました）');
    await refresh();
  } catch (e) {
    note(`${line} → ${e.message}`, true);
    showSessNotice(`hub を止められませんでした: ${e.message}`, true);
  }
}

async function hubClose(id) {
  const h = (state.hubs || []).find(x => x.id === id);
  if (!h) return;
  if (hubTurnover(h)) return note(`${hubTurnover(h)}。終わってから操作してください`, true);
  if (hubStartingNow(h)) return note('hub を起動しています。起動してから閉じてください', true);
  const line = `adj hub-close (hub ${h.name})`;
  try {
    const data = await api(`/api/hubs/${encodeURIComponent(id)}/close`, { method: 'POST', body: '{}' });
    clearHubStarting(h);
    redrawHubPanel();
    const unread = data.unread ? `（未読 ${data.unread} 件は残っています）` : '';
    note(line, false, `hub を閉じました${unread}`);
    await refresh();
  } catch (e) {
    note(`${line} → ${e.message}`, true);
    showSessNotice(`hub を閉じられませんでした: ${e.message}`, true);
  }
}

function openHandoverDialog(id, before = null) {
  const task = (state.tasks || []).find(t => t.id === id);
  if (!task) return;
  handoverTargetTaskId = id;
  handoverTargetBefore = before;
  const dialog = document.getElementById('handover-dialog');
  const titleEl = document.getElementById('handover-task-title');
  const textarea = document.getElementById('handover-instruction');
  if (titleEl) titleEl.textContent = task.title;
  if (textarea) {
    textarea.value = task.instruction || '';
    textarea.onkeydown = (e) => {
      // keyCode 229 too: where compositionend comes first, the keydown that confirms the IME
      // text already has isComposing false.
      if ((e.metaKey || e.ctrlKey) && e.key === 'Enter' && !e.isComposing && e.keyCode !== 229) {
        e.preventDefault();
        submitHandover();
      }
    };
  }
  if (dialog) {
    dialog.showModal();
    if (textarea) setTimeout(() => textarea.focus(), 50);
  }
}

function closeHandoverDialog() {
  const dialog = document.getElementById('handover-dialog');
  if (dialog && dialog.open) dialog.close();
  handoverTargetTaskId = null;
  handoverTargetBefore = null;
}

let handoverBusy = false;
async function submitHandover(e) {
  if (e) e.preventDefault();
  // A second press while the first is still being handled would hand the task over twice.
  if (!handoverTargetTaskId || handoverBusy) return;
  handoverBusy = true;
  const submit = document.getElementById('handover-submit-btn');
  if (submit) submit.disabled = true;
  try {
    await submitHandoverNow();
  } finally {
    handoverBusy = false;
    if (submit) submit.disabled = false;
  }
}
document.getElementById('handover-form').addEventListener('submit', submitHandover);

async function submitHandoverNow() {
  const textarea = document.getElementById('handover-instruction');
  const instruction = textarea ? textarea.value.trim() : '';
  const id = handoverTargetTaskId;
  const before = handoverTargetBefore;
  closeHandoverDialog();
  // Dropped onto a card: the place is made in the queue just before it is handed over.
  const order = await queueOrder(id, before);
  if (order == null) return;
  hand(id, instruction, order);
}

async function hand(id, instruction = null, order = null) {
  // Handed over without a place in mind, the task joins the end of the queue. Its own order
  // dates from when it was created, which would put it ahead of tasks handed over before it.
  if (order == null) order = await queueOrder(id, null);
  const body = { status:'queued' };
  // A string came from a field the person saw, so an empty one clears the instruction kept on
  // the task. Null is a hand-over with no field on screen, which leaves it as it was.
  if (instruction != null) body.instruction = instruction.trim();
  if (order != null) {
    body.order = order;
  }
  const cmd = body.instruction ? `adj task update --id ${id} --status queued --instruction -`
    : body.instruction === '' ? `adj task update --id ${id} --status queued --instruction ''`
    : `adj task update --id ${id} --status queued`;
  await update(id, body, cmd,
    'レコードを queued にして、受信箱に kind:request を配置し hubWake を実行します');
}

async function update(id, body, line, why) {
  try {
    const t = (stateNow().tasks || []).find(x => x.id === id);
    const base = t ? baseOf(t) : BASE;
    const data = await boardApi(base, `/api/tasks/${encodeURIComponent(id)}`, {
      method:'POST', body: JSON.stringify(body),
    });
    note(line, false, why + handedNote(data.handed));
    if (data.warnings?.length) {
      note(`${line}: できなかったこと`, true, data.warnings.join(' / '));
    }
    await refresh();
  } catch (e) {
    note(`${line} → ${e.message}`, true);
  }
}

async function nudgeHub(base = BASE) {
  const line = "adj send --kind next --from dashboard --subject 'start the next queued task if a worker slot is free'";
  try {
    const data = await boardApi(base, '/api/hub/next', { method: 'POST' });
    note(line, false, '枠が空いていれば待ちの先頭を着手' + handedNote(data.handed));
    await refresh();
  } catch (e) {
    note(`${line} → ${e.message}`, true);
  }
}

/* The hub's wake button, wherever the page draws it: the 受信箱 card of the
   hub's panel and the button beside a hub's row in 「いまの仕事」 (or its chip on a folded heading). It types the hub's
   wake line and leaves it no message.
   `busy` (by the hub's slug, so a press on one board leaves another's button alone) keeps a second press from sending
   another while one is on its way; `why` is what the last press that typed nothing was told, by the hub's slug, kept
   until the next press or until nothing is left to read. */
const hubWake = { busy: {}, why: {} };
const HUB_WAKE_TITLE = 'hub の端末に確認の合図を入力します（メッセージは追加しません）';

/* Why the hub cannot be woken from here, or '' when it can. `base` is where the hub's own board answers: null when this
   server does not have it, as the wake goes to that board ('' is a board served on its own). */
function hubWakeBlocked(h, base) {
  if (!((h.unseen || 0) > 0)) return '未確認のメッセージはありません';
  if (base == null) return 'この hub のボードはこのサーバーにありません';
  if (!h.state?.present) return 'hub が止まっています';
  if (hubWake.busy[h.slug]) return '起こしています';
  return '';
}

/* What the last press that typed nothing was told; gone once nothing is left unread. */
function hubWakeWhy(h) {
  if (!h.unseen) delete hubWake.why[h.slug];
  return hubWake.why[h.slug] || '';
}

/* Every place a hub is drawn, for a change `hubWake` made that no poll brings. */
function redrawHubWake() {
  redrawHubPanel();
  if (view === 'work') renderWorkList();
}

async function wakeHub(h = pageHub(), base = BASE) {
  // The button's disabled state is the rule; this repeats it for a click that reaches here anyway.
  if (!h || hubWakeBlocked(h, base)) return;
  const slug = h.slug;
  const epoch = navEpoch;
  const line = 'hub を起こす（POST /api/hub/wake）';
  // Focus on the button goes to the next control while it is disabled, and back when it is not.
  const at = document.activeElement;
  // The hub's slug is on every wake button, so a hub opened while the request is on its way never takes the focus.
  const mine = `[data-wake-slug="${CSS.escape(slug)}"]`;
  const refocus = at?.dataset?.wakeSlug !== slug ? null
    : at.dataset.tpHub === 'wake' ? `[data-tp-hub="wake"]${mine}`
    : at.dataset.wkWake != null ? `[data-wk-wake="${CSS.escape(at.dataset.wkWake)}"]${mine}` : null;
  // The work list can draw a hub twice (the band and its group): the copy in the same cell is the one to come back to.
  const cell = at?.closest?.('[data-wk-cell]')?.dataset.wkCell;
  hubWake.busy[slug] = true;
  delete hubWake.why[slug];
  redrawHubWake();
  try {
    const data = await boardApi(base, '/api/hub/wake', { method: 'POST' });
    if (data.woken) note(line, false, 'hub の端末に入力しました');
    else {
      // A refused wake is an answer, and the page says why next to the button.
      hubWake.why[slug] = data.present ? `入力しませんでした: ${data.why || '理由不明'}` : 'hub は停止中のため入力しませんでした';
      note(line, true, hubWake.why[slug]);
    }
  } catch (e) {
    hubWake.why[slug] = `入力できませんでした: ${e.message}`;
    note(`${line} → ${e.message}`, true);
  } finally {
    delete hubWake.busy[slug];
    redrawHubWake();
    // Only where the button was: a person who has moved on is left where they are. A disabled button loses the focus to the page.
    const now = document.activeElement;
    if (refocus && now === document.body) {
      const usable = b => !b.disabled;
      const scope = cell ? [...document.querySelectorAll('[data-wk-cell]')].find(el => el.dataset.wkCell === cell) : null;
      (scope && [...scope.querySelectorAll(refocus)].find(usable) || [...document.querySelectorAll(refocus)].find(usable))?.focus();
    }
  }
  // The board moved on while this was on its way: its answer is not this one's to refresh.
  if (epoch === navEpoch) await refresh();
}

/* The title of a parent-task hub's issue: where it stands (the hub's `titleState`, which the server sends as codes and this
   words) and the button that reads that one issue now. They are drawn wherever the page draws a parent-task hub: the hub
   panel and 「いまの仕事」. `busy` (by the hub's slug, as `hubWake`'s) keeps a second press from sending
   another while one is on its way; `why` is what the last press that read nothing was told, kept until the next press or until
   the issue has been read since. */
const hubTitleRead = { busy: {}, why: {} };
const HUB_TITLE_READ_LABEL = '親 Issue をいま読み込む';

const hubTitleClock = secs => { const d = new Date(secs * 1000); return `${pad2(d.getHours())}:${pad2(d.getMinutes())}`; };

/* What `h.titleState` says, as { icon, tip, read }: `icon` is the mark's glyph, `tip` its words, `read` whether the title is known
   (the mark is then the sub-issue progress, and `tip` says it). null when there is nothing to say: not a parent-task hub, or a title
   that was read without a count. */
function hubTitleWords(h) {
  const st = h?.titleState;
  if (!st) return null;
  const key = st.parentKey || h.key || '';
  switch (st.status) {
    case 'pending': return { icon: 'hourglass_empty', tip: st.reading ? 'タイトルを読み込み中' : 'タイトルはまだ読み込んでいません', read: false };
    case 'failed': return { icon: 'error', tip: `タイトルを読めませんでした: ${st.why || '理由不明'}${st.retryAt != null ? `。${hubTitleClock(st.retryAt)} にもう一度読みます` : ''}`, read: false };
    case 'missing': return { icon: 'link_off', read: false, tip: st.missing === 'noKey' ? 'この hub のキーが分かりません'
      : st.missing === 'notFound' ? `親 Issue ${key} が GitHub に見つかりません` : `キー ${key} に当たる親 Issue がありません` };
    case 'read': {
      if (st.total == null) return null;
      const progress = `サブ Issue 完了 ${st.completed ?? 0} / ${st.total}`;
      return { icon: '', text: progress, tip: st.readAt ? `${progress}（${when(st.readAt)} に読み込み）` : progress, read: true };
    }
  }
  return null;
}

/* The small mark beside a hub's title. Where `progress` is false (a heading, which already has its own counter) a read title has none. */
function hubTitleMarkHtml(h, progress = true) {
  const w = hubTitleWords(h);
  if (!w || (w.read && !progress)) return '';
  const body = w.read ? esc(w.text) : `<span class="material-symbols-outlined" aria-hidden="true">${w.icon}</span>`;
  return `<span class="hub-title-mark${w.read ? ' read' : ''}" role="img" aria-label="${esc(w.tip)}" title="${esc(w.tip)}">${body}</span>`;
}

/* Why this hub's issue cannot be read from here, or '' when it can. `base` is where the hub's own board answers: null when this
   server does not have it ('' is a board served on its own). */
function hubTitleReadBlocked(h, base) {
  if (base == null) return 'この hub のボードはこのサーバーにありません';
  if (hubTitleRead.busy[h.slug] || h.titleState?.reading) return '読み込んでいます';
  const missing = h.titleState?.missing;
  if (missing === 'noKey' || missing === 'noIssue') return '読む親 Issue がありません';
  return '';
}

/* The button, a sibling of whatever else is on the line and never inside another button. `attr` is for the caller's own hook. */
function hubTitleReadButtonHtml(h, base, attr = '') {
  if (!h?.titleState) return '';
  const off = hubTitleReadBlocked(h, base);
  const w = hubTitleWords(h);
  const tip = off || (w?.read ? `${HUB_TITLE_READ_LABEL}\n${w.tip}` : HUB_TITLE_READ_LABEL);
  return `<button type="button" class="hub-title-read" data-hub-title-read="${esc(h.slug)}"${attr ? ` ${attr}` : ''}${off ? ' disabled' : ''} aria-label="${esc(HUB_TITLE_READ_LABEL)}" title="${esc(tip)}"><span class="material-symbols-outlined" aria-hidden="true">refresh</span></button>`;
}

/* What the last press that read nothing was told; gone once the issue has been read since. */
function hubTitleReadWhy(h) {
  const said = hubTitleRead.why[h.slug];
  if (!said) return '';
  if ((h.titleState?.readAt || null) !== said.readAt) { delete hubTitleRead.why[h.slug]; return ''; }
  return said.text;
}

/* The live region for that, which stays in the markup so that its text is announced. */
function hubTitleWhyHtml(h, extra = '') {
  return h?.titleState ? `<span class="hub-wake-why hub-title-why${extra ? ` ${extra}` : ''}" role="status">${esc(hubTitleReadWhy(h))}</span>` : '';
}

async function readHubTitle(h, base) {
  // The button's disabled state is the rule; this repeats it for a click that reaches here anyway.
  if (!h || hubTitleReadBlocked(h, base)) return;
  const slug = h.slug;
  const epoch = navEpoch;
  const line = '親 Issue を読み込む（POST /api/hub/title）';
  const at = document.activeElement;
  const mine = `[data-hub-title-read="${CSS.escape(slug)}"]`;
  const refocus = at?.dataset?.hubTitleRead === slug ? mine : null;
  // The work list can draw a hub twice: the copy in the same cell is the one to come back to.
  const cell = at?.closest?.('[data-wk-cell]')?.dataset.wkCell;
  const readAt = h.titleState?.readAt || null;
  const say = text => { hubTitleRead.why[slug] = { text, readAt }; note(line, true, text); };
  hubTitleRead.busy[slug] = true;
  delete hubTitleRead.why[slug];
  redrawHubWake();
  try {
    const data = await boardApi(base, '/api/hub/title', { method: 'POST' });
    // Another read of it is out: not a failure, and the refresh below shows it when it is done.
    if (data.busy) note(line, false, 'すでに読み込んでいます');
    else if (data.missing === 'notFound') say(`親 Issue ${h.titleState?.parentKey || h.key || ''} が GitHub に見つかりません`);
    else if (data.missing) say('読む親 Issue がありません');
    else note(line, false, '親 Issue を読み込みました');
  } catch (e) {
    say(`読み込めませんでした: ${e.message}`);
  } finally {
    delete hubTitleRead.busy[slug];
    redrawHubWake();
    // Only where the button was: a person who has moved on is left where they are.
    const now = document.activeElement;
    if (refocus && now === document.body) {
      const usable = b => !b.disabled;
      const scope = cell ? [...document.querySelectorAll('[data-wk-cell]')].find(el => el.dataset.wkCell === cell) : null;
      (scope && [...scope.querySelectorAll(refocus)].find(usable) || [...document.querySelectorAll(refocus)].find(usable))?.focus();
    }
  }
  // The board moved on while this was on its way: its answer is not this one's to refresh.
  if (epoch === navEpoch) await refresh(true);
}

/* Read a task's issue again. On a click only: the board never asks the tracker on its own. */
async function fetchIssue(id, e) {
  const line = `adj task fetch-issue --id ${id}`;
  const button = e?.currentTarget;
  if (button) button.disabled = true;
  try {
    const t = (stateNow().tasks || []).find(x => x.id === id);
    const base = t ? baseOf(t) : BASE;
    await boardApi(base, `/api/tasks/${encodeURIComponent(id)}/issue`, { method: 'POST' });
    note(line, false, 'Issue を取得しました');
    await refresh();
  } catch (err) {
    note(`${line} → ${err.message}`, true);
  } finally {
    if (button) button.disabled = false;
  }
}

async function refreshPrs(e) {
  const line = 'adj task refresh';
  const button = e?.currentTarget;
  if (button) button.disabled = true;
  try {
    const data = await api('/api/refresh', { method: 'POST' });
    const left = [['open', 'open'], ['closed', '閉じた'], ['unreadable', '読めない'], ['skipped', '途中で変更'], ['failed', '移せなかった']]
      .filter(([k]) => data[k]?.length)
      .map(([k, label]) => `${label} ${data[k].length}`);
    const moved = data.done.length ? `${data.done.length} 件を完了に` : '完了に移すものは無し';
    note(line, false, moved + (left.length ? ` / 触らなかった: ${left.join('・')}` : ''));
    // One line for all of them: the log keeps five, and the summary above must not scroll off.
    if (data.unreadable?.length) {
      note(`${line}: 状態を読めなかった PR`, true, data.unreadable.map(t => `${t.pr} (${t.error})`).join(' / '));
    }
    if (data.failed?.length) {
      note(`${line}: マージ済みだが完了に移せなかったタスク`, true, data.failed.map(t => `${t.id} (${t.error})`).join(' / '));
    }
    if (data.warnings?.length) {
      note(`${line}: 記録に残せなかった PR の状態`, true, data.warnings.join(' / '));
    }
    await refresh();
  } catch (err) {
    note(`${line} → ${err.message}`, true);
  } finally {
    if (button) button.disabled = false;
  }
}

function handedNote(handed) {
  if (!handed) return '';
  if (!handed.present) return ' / hub は停止中のため、次回起動時に処理されます';
  return handed.woken ? ' / hub を起動/通知しました' : ' / hub は稼働中。次回の受信箱確認時に処理されます';
}

/* The parent a child form was opened for (子タスクを足す): a fact the page already holds, sent with
   the request instead of being left for the hub to read out of the text. */
let formParent = null;
function openForm() {
  // One place to ask where there is more than one board: 「依頼する」 (request-dialog.js). A board served alone keeps this form.
  if (multiBoard) return openRequestDialog();
  if (noBoard() && !boards.some(b => !b.finished)) return note('新しいタスク', true, '作り先のボードがありません');
  // 「すべて」 has no board of its own to create the task in: ask which. A request lands in one hub's
  // inbox and each hub turns away other repositories, so nothing else could route it.
  const field = document.getElementById('f-board');
  if (field) {
    field.hidden = !noBoard();
    if (noBoard()) {
      field.querySelector('select').innerHTML = boards.filter(b => !b.finished)
        .map(b => `<option value="${esc(b.slug)}">${esc(b.hub ? `${repoNameOf(b)} › ${boardName(b)}` : repoNameOf(b))}</option>`).join('');
    }
  }
  formParent = null;
  document.getElementById('f-parent').hidden = true;
  drawFormAgent();
  loadAgentChoices(formBase(), drawFormAgent);
  document.getElementById('form').showModal();
}
/* The board the new-task form sends to, and the agents it offers for that board. */
function formBase() {
  return noBoard() ? `/b/${document.querySelector('#f-board select').value}` : BASE;
}
function drawFormAgent() {
  const base = formBase();
  fillAgentSelect(document.querySelector('#form select[name="agent"]'), base);
  document.getElementById('f-agent-note').textContent = agentChoiceNote(base);
}
document.querySelector('#f-board select').addEventListener('change', () => {
  drawFormAgent();
  loadAgentChoices(formBase(), drawFormAgent);
});
/* The new-task form for a child of the parent at `parentUrl`, shown read-only and sent with the
   request. `slug` is the board the parent's task is on, which 「すべて」 would otherwise ask about. */
function openChildForm(parentUrl, slug) {
  if (multiBoard) return openRequestDialog({ parent: parentUrl, slug });
  openForm();
  const form = document.getElementById('form');
  if (!form.open) return;
  // An entry left from an earlier time would be sent with this child.
  form.querySelector('form').reset();
  formParent = parentUrl;
  const shown = document.getElementById('f-parent');
  shown.textContent = `親タスク: ${parentUrl}`;
  shown.hidden = false;
  const board = form.querySelector('#f-board select');
  if (slug && board && [...board.options].some(o => o.value === slug)) {
    board.value = slug;
    drawFormAgent();
    loadAgentChoices(formBase(), drawFormAgent);
  }
}

async function submitForm(e) {
  const f = new FormData(e.target);
  const status = e.submitter?.value || 'backlog';
  const bodyText = (f.get('body') || '').trim();
  // Only the person's words: the hub reads what is in them and confirms on a gate before it starts.
  const body = { body: bodyText, status, needsReading: true };
  if (formParent) body.parent = formParent;
  if (f.get('agent')) body.agent = f.get('agent');
  const line = 'adj task add --needs-reading --body -' + (status === 'queued' ? ' --queue' : '');
  if (noBoard() && !f.get('board')) return note('adj task add', true, '作り先のボードを選んでください');
  try {
    const into = noBoard() ? `/b/${f.get('board')}` : BASE;
    const data = await boardApi(into, '/api/tasks', { method:'POST', body: JSON.stringify(body) });
    note(line, false, (status === 'queued' ? '記録して受信箱へ。hub が読んで、着手前にボードで確認します' : 'Backlog は受信箱へ送信しません') + handedNote(data.handed));
    e.target.reset();
    formParent = null;
    document.getElementById('f-parent').hidden = true;
    await refresh(true);
  } catch (err) {
    note(`${line} → ${err.message}`, true);
  }
}
document.querySelector('#form form').addEventListener('submit', submitForm);

/* ── Parking a task: setting it aside on purpose, with the reason ── */

const parking = new Set();   // `<base>/<task id>` with a request in flight: a second click must not send it again
/* The one dialog both entry points open (the task summary and the decision dock), so a redraw of the
   page never throws away what was typed. `opening` tells an answer whether its dialog is still the same one. */
const parkDlg = { task: null, base: '', opening: 0 };
const parkEl = id => document.getElementById(id);

/* Park `task` with `parked` ({ reason, text? }), or take the park back with `null`. Resolves to '' when it went through, else why
   not (already logged); a caller with a box of its own shows it there. */
async function setPark(task, base, parked) {
  const key = `${base}/${task.id}`;
  if (parking.has(key)) return '要求を送っています';
  parking.add(key);
  const line = parked ? `adj task park --id ${task.id} --reason ${parked.reason}` : `adj task unpark --id ${task.id}`;
  try {
    await boardApi(base, `/api/tasks/${encodeURIComponent(task.id)}`, { method: 'POST', body: JSON.stringify({ parked }) });
    note(line, false, parked ? '置きました' : '置くのをやめました');
    await refresh(true);
    if (multiBoard) refreshWork(true);
    return '';
  } catch (err) {
    note(`${line} → ${err.message}`, true);
    return err.message;
  } finally {
    parking.delete(key);
  }
}

/* The notification settings: the browser's permission, and which kinds of the page's notifications ring. */
const NOTIFY_BOXES = { waiting: 'notify-waiting', done: 'notify-done', failed: 'notify-failed', review: 'notify-review' };
function drawNotifyDialog() {
  // null: a browser without the API, where the kinds can be read but not changed.
  const perm = 'Notification' in window ? Notification.permission : null;
  parkEl('notify-permission-text').textContent = perm === null ? 'このブラウザはデスクトップ通知に対応していません'
    : perm === 'granted' ? 'ブラウザの通知は許可されています'
    : perm === 'denied' ? 'ブラウザの設定で通知がブロックされています。アドレスバーのサイト設定から許可してください' : 'ブラウザの通知はまだ許可されていません';
  // A blocked permission can only be given back in the browser's settings, which a button here cannot open.
  parkEl('notify-permission-btn').hidden = perm !== 'default';
  for (const [kind, id] of Object.entries(NOTIFY_BOXES)) {
    parkEl(id).checked = prefs.notify[kind];
    parkEl(id).disabled = perm === null;
  }
  const row = parkEl('notify-review-row');
  if (row) row.hidden = !prefs.useReviews;
  const disabledNote = parkEl('notify-review-disabled');
  if (disabledNote) disabledNote.hidden = prefs.useReviews;
  const off = prefs.useReviews ? reviewsOffNames() : [];
  const someNote = parkEl('notify-review-some-off');
  if (someNote) someNote.hidden = !off.length;
  if (off.length) parkEl('notify-review-off-names').textContent = `${off.join('、')} のレビュー依頼は、オフにしているので通知しません`;
}

/* The names of the organisations that have review requests off, for the notification settings. */
const reviewsOffNames = () => othersRows(orgList(boards, work.doc)).filter(o => !othersOn(prefs, o.login)).map(o => o.name);

/* The settings' checkboxes of review requests, one per organisation. Drawn again only when they change, keeping the keyboard. */
function drawReviewsSetting() {
  const box = parkEl('display-reviews-orgs');
  if (!box) return;
  const html = othersSettingsHtml(othersRows(orgList(boards, work.doc)), prefs, boardsLoaded && !!work.doc);
  if (box.dataset.sig === html) return;
  const held = box.contains(document.activeElement) ? document.activeElement.dataset.reviewOrg : null;
  box.dataset.sig = html;
  box.innerHTML = html;
  if (held != null) (box.querySelector(`[data-review-org="${CSS.escape(held)}"]`) || box.querySelector('[data-review-org]'))?.focus({ preventScroll: true });
}

for (const [kind, id] of Object.entries(NOTIFY_BOXES)) {
  parkEl(id).addEventListener('change', e => {
    prefs.notify[kind] = e.target.checked;
    savePrefs();
    updateNotifyButton();
  });
}

async function requestNotifyFromDialog() {
  await requestNotifyPermission();
  if (parkEl('settings-dialog').open) drawNotifyDialog();
}

/* The settings' browser-local switches (review requests, the chat with sessions). */
function drawDisplayDialog() {
  drawReviewsSetting();
  drawSessionChatSetting();
  const pcg = parkEl('display-persona-chat-github');
  if (pcg) pcg.checked = prefs.personaChatGithub;
}

/* The chat's switch, and under it what a session opens in, which says nothing while the chat is off. */
function drawSessionChatSetting() {
  const on = parkEl('display-session-chat');
  if (on) on.checked = prefs.sessionChat;
  const opens = parkEl('display-session-opens');
  if (!opens) return;
  opens.value = prefs.sessionOpensIn;
  opens.disabled = !prefs.sessionChat;
}

/* The persona switch is the machine's, kept by the server, so it is read when its section is shown and written when it changes: unlike the
   settings around it, it is not in `prefs`. It stays disabled until the server has answered, so a click is never made on a guess. */
let personasAsk = 0;
/* The change this page has out, if any. A dialog opened again reads the switch only after it has landed, so the read is not
   of the server before the change and applied over it. */
let personasPost = null;
async function drawPersonasSetting() {
  const cb = parkEl('display-personas');
  const err = parkEl('display-personas-error');
  if (!cb) return;
  // Each read and each change is numbered, and only the latest one is let to touch the box: an answer that a later open or a change
  // has overtaken is a picture of a state that is gone.
  const mine = ++personasAsk;
  cb.disabled = true;
  err.hidden = true;
  if (personasPost) await personasPost.catch(() => {});
  if (mine !== personasAsk) return;
  try {
    const s = await boardApi('', '/api/personas');
    if (mine !== personasAsk) return;
    cb.checked = !!s.enabled;
    cb.disabled = false;
    if (s.error) { err.textContent = s.error; err.hidden = false; }
  } catch (e) {
    if (mine !== personasAsk) return;
    cb.disabled = true;
    err.textContent = `呼び名の設定を読めませんでした: ${e.message}`;
    err.hidden = false;
  }
}

function changePersonasSetting(cb) {
  const err = parkEl('display-personas-error');
  const want = cb.checked;
  const mine = ++personasAsk;
  cb.disabled = true;
  err.hidden = true;
  const post = (async () => {
    try {
      const s = await boardApi('', '/api/personas', { method: 'POST', body: JSON.stringify({ enabled: want }) });
      if (mine !== personasAsk) return;
      cb.checked = !!s.enabled;
      // The mode is switched even when the names could not be handed out (a folder that cannot be read): say why.
      if (s.error) { err.textContent = s.error; err.hidden = false; }
      refreshWork(true);
    } catch (ex) {
      if (mine !== personasAsk) return;
      cb.checked = !want;
      err.textContent = `切り替えられませんでした: ${ex.message}`;
      err.hidden = false;
    } finally {
      if (mine === personasAsk) cb.disabled = false;
    }
  })();
  personasPost = post;
  post.finally(() => { if (personasPost === post) personasPost = null; });
  return post;
}

parkEl('display-personas')?.addEventListener('change', e => { changePersonasSetting(e.target); });

parkEl('display-reviews-orgs')?.addEventListener('change', e => {
  const login = e.target.dataset?.reviewOrg;
  if (login == null) return;
  const logins = othersRows(orgList(boards, work.doc)).map(o => o.login);
  Object.assign(prefs, othersToggled(prefs, logins, login, e.target.checked));
  savePrefs();
  applyReviewsPref();
});

parkEl('display-session-chat')?.addEventListener('change', e => {
  prefs.sessionChat = e.target.checked;
  savePrefs();
  drawSessionChatSetting();
  renderWorkTerm();
});

// Read when a session is selected (persona-chat-view.js): the one on screen stays as it is.
parkEl('display-session-opens')?.addEventListener('change', e => {
  prefs.sessionOpensIn = e.target.value === 'term' ? 'term' : 'chat';
  savePrefs();
});

parkEl('display-persona-chat-github')?.addEventListener('change', e => {
  prefs.personaChatGithub = e.target.checked;
  savePrefs();
  renderWorkTerm();
  if (typeof pcRenderList === 'function') pcRenderList();
});

function openParkDialog(task, base) {
  parkDlg.task = task;
  parkDlg.base = base;
  parkDlg.opening++;
  const now = parkOf(task);
  parkEl('park-title').textContent = `置く — ${task.title}`;
  parkEl('park-reasons').innerHTML = Object.entries(PARK_REASON_LABEL).map(([id, label], i) =>
    `<label><input type="radio" name="park-reason" value="${esc(id)}"${(now ? now.reason === id : i === 0) ? ' checked' : ''}>${esc(label)}</label>`).join('');
  parkEl('park-text').value = now?.text || '';
  parkEl('park-submit').disabled = false;
  showDlgError('park-error', '');
  parkEl('park-dialog').showModal();
  setTimeout(() => parkEl('park-reasons').querySelector('input:checked')?.focus(), 50);
}

async function submitPark(e) {
  e.preventDefault();
  const { task, base } = parkDlg;
  if (!task || parking.has(`${base}/${task.id}`)) return;
  const reason = parkEl('park-reasons').querySelector('input:checked')?.value;
  const text = parkEl('park-text').value.trim();
  if (!reason) return showDlgError('park-error', '待っている相手を選んでください');
  if (reason === 'other' && !text) return showDlgError('park-error', '「その他」は何を待っているか書いてください');
  const opening = parkDlg.opening;
  parkEl('park-submit').disabled = true;
  showDlgError('park-error', '');
  const why = await setPark(task, base, { reason, ...(text ? { text } : {}) });
  if (opening !== parkDlg.opening) return;
  parkEl('park-submit').disabled = false;
  // A failure keeps the dialog and what was typed in it.
  if (why) showDlgError('park-error', why); else closeDialogById('park-dialog');
}
parkEl('park-form').addEventListener('submit', submitPark);
// Enter that confirms IME text must not submit.
parkEl('park-text').addEventListener('keydown', e => { if (e.key === 'Enter' && (e.isComposing || e.keyCode === 229)) e.preventDefault(); });

/* A click on a park button (`data-park-task`, and `data-park-off` to take the park back), wherever it is drawn: true when it was one.
   The task is found among the board's own, on the board the button names when the page holds several. */
function parkClick(e) {
  const b = e.target.closest('[data-park-task]');
  if (!b) return false;
  const task = (stateNow().tasks || []).find(t => t.id === b.dataset.parkTask && (!b.dataset.parkBoard || t._slug === b.dataset.parkBoard));
  if (!task) return true;
  if ('parkOff' in b.dataset) setPark(task, baseOf(task), null); else openParkDialog(task, baseOf(task));
  return true;
}

// The ball count belongs in the tab title: you should know it is your turn without
// having to look at the page. The board's name follows it, so tabs of several boards differ.
registerView('board-rows', { render: () => renderBoardRows() });
registerView('title', { render: () => renderBoardHead() });
