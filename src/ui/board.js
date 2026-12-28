/* The decision a gate button of the task panel ends up sending, for the label it is drawn with. */
const sentDecision = (action, kind) =>
  action === 'approve' ? (kind === 'result' ? 'ack' : 'approve')
  : action === 'start' ? 'approve'
  : action === 'shelve' ? 'reject'
  : action === 'reject' && (kind === 'plan' || kind === 'verify' || kind === 'diff') ? 'changes'
  : action;
const actLabel = (action, kind) => decisionLabel(sentDecision(action, kind), kind);

/* Minutes since the worker entered its phase, by the server's clock so a laptop that slept
   does not make every card look stuck. */
const phaseMinutes = w => w && w.phaseAt != null && state.now != null
  ? minutesSince(w.phaseAt, state.now) : null;

/* Minutes the worker has had the ball: since it entered its phase, or since a person last
   answered its gate, whichever is later. */
const workerMinutes = (task, w) => {
  const mins = phaseMinutes(w);
  const answered = stampSecs(task.gateAnsweredAt);
  if (mins == null || answered == null || state.now == null) return mins;
  return Math.min(mins, minutesSince(answered, state.now));
};

/* Why a card is stuck, or null. A badge rather than a column: moved to a column of its own,
   the card would lose the column that says where it got to. */
function stuckOf(task) {
  if (!['dispatched', 'pr'].includes(task.status)) return null;
  // Handed to Jules: the worker is expected to have gone, and the session is what moves the
  // card. Only a session that failed needs a person.
  if (task.julesSession) return task.jules?.state === 'FAILED' ? 'session を開いて確認' : null;
  // Bound for Jules but not with it yet: no worker is ever started in that worktree, so its
  // absence says nothing. The hub is having the plan written, or a person is reading it; with
  // no gate open for long, the planning stopped (the hub restarted, or the hand-over failed).
  if (task.executor === 'jules') {
    if (openGate(task)) return null;
    const since = Math.max(updatedMs(task), (stampSecs(task.gateAnsweredAt) || 0) * 1000);
    const mins = minutesSince(since / 1000, Date.now() / 1000);
    const limit = state.stuckAfterMinutes;
    return limit > 0 && mins >= limit ? `計画が ${minutesLabel(mins)} 止まっています` : null;
  }
  if (!task.worktree) return null;
  // Once its PR is open the card waits on reviewers or bots, and a worker whose tab was
  // closed then has simply finished — flagging those would bury the ones that are stuck.
  if (task.status === 'pr') return null;
  const w = workerOf(task);
  // The worker is gone and nothing will move this card: the one thing a person must hear.
  // Not in the first two minutes, while a worker that was just dispatched is still opening.
  if (!w || !w.present) return Date.now() - updatedMs(task) < 120000 ? null : 'worker 停止';
  // Time only counts while the ball is the worker's. A card waiting on a person's answer to a
  // gate is not the worker being stuck.
  if (openGate(task)) return null;
  // Nor is one that is waiting for a person to allow what it asked for.
  const asked = sessionOfTask(task);
  if (asked && sessionState(asked) === 'permission') return null;
  const mins = workerMinutes(task, w);
  const limit = state.stuckAfterMinutes;
  if (mins != null && limit > 0 && mins >= limit) return `${minutesLabel(mins)} 同じ工程`;
  return null;
}

/* What a card says about the Jules session behind it, in the words the card shows. `working`
   comes from the server, which knows which states mean Jules is busy. */
const JULES_LABEL = { QUEUED:'待機中', PLANNING:'計画中', IN_PROGRESS:'作業中', AWAITING_PLAN_APPROVAL:'計画の承認待ち',
                      AWAITING_USER_FEEDBACK:'返事待ち', PAUSED:'一時停止', COMPLETED:'完了', FAILED:'失敗' };
/* The one rule for what a session's state reads as, for the card and the task panel alike:
   an answer not in yet, or one that failed, is said as such rather than as a state. */
const julesText = j => j.error ? '状態を読めません' : j.checking ? '確認中' : (JULES_LABEL[j.state] || j.state || '');
function julesLine(task) {
  const j = task.jules;
  if (!j) return '';
  const text = julesText(j);
  const url = httpUrl(j.url);
  const label = `<span style="font-weight:700;">Jules ${esc(text)}</span>`;
  return `
    <div class="card-worker-status" title="${esc(j.error || `session ${j.session}`)}">
      ${j.working ? '<span class="pulse-dot"></span>' : '<span class="material-symbols-outlined" style="font-size:14px;">smart_toy</span>'}
      ${url ? `<a href="${esc(url)}" target="_blank" rel="noopener noreferrer" style="color:inherit;text-decoration:none;">${label}</a>` : label}
    </div>
  `;
}

/* Done cards older than this fold away. The records stay; the column is for
   what finished recently, not an archive to scroll past. */
const DONE_SHOWN_HOURS = 24;
let showOlderDone = false;

/* The buttons a card has for the worker behind it. Each runs on the server through the same
   templates the commands use; the log line says which command that was. */
async function focusHub(slug = null) {
  const line = 'adj focus';
  try {
    const data = await boardApi(slug ? `/b/${slug}` : BASE, '/api/hub/focus', { method: 'POST', body: '{}' });
    note(line, false, data.present ? (data.ran ? 'hub のタブを前に出しました' : 'hub のタブが見つかりませんでした') : 'hub は動いていません');
  } catch (e) { note(`${line} → ${e.message}`, true); }
}

/* `confirmed` is set by the close dialog: closing stops the worker, so it is asked there first. */
/* The board a worktree belongs to, for the merged state of 「すべて」. */
const slugOfWorktree = wt => ((state.gates || []).find(g => g.worktree === wt) || (state.tasks || []).find(t => t.worktree === wt))?._slug || null;

async function worktreeAct(action, worktree, confirmed = false, slug = null) {
  if (!slug && scopeAll()) slug = slugOfWorktree(worktree);
  const line = { focus: `adj focus --worktree ${worktree}`, ide: `adj ide --worktree ${worktree}`,
                 close: `adj close --worktree ${worktree}` }[action];
  // With no editor configured the server can only refuse, so say how to set one instead.
  if (action === 'ide' && !ideReady()) { openIdeDialog(); return; }
  // Closing under a restart would race it: the restart closes this window itself.
  if (action === 'close') {
    const restarting = (state.sessions || []).find(x => x.kind === 'worker' && x.worktree === worktree && restartingNow(x));
    if (restarting) return note(line, true, '再起動しています。終わってから操作してください');
  }
  if (action === 'close' && !confirmed) { openCloseDialog(worktree); return; }
  try {
    const data = await boardApi(slug ? `/b/${slug}` : BASE, `/api/worktrees/${action}`, { method: 'POST', body: JSON.stringify({ worktree }) });
    const why = action === 'focus' ? (data.present ? (data.ran ? 'タブを前に出しました' : 'worker のタブが見つかりませんでした') : 'worker は動いていません')
              : action === 'close' ? (data.closed ? 'タブを閉じました' : 'まだ閉じていません（確認待ちかもしれません）')
              : 'エディタで開きました';
    note(line, false, why);
    await refresh();
  } catch (e) {
    note(`${line} → ${e.message}`, true);
    showSessNotice(`${line}: ${e.message}`, true);
  }
}

const DONE_WHEN = { 'report-only':'調査のみ', verify:'動作確認まで', pr:'PR作成まで', review:'レビュー対応まで' };
const STOP_AT = { plan:'計画の承認を待つ', diff:'計画と差分レビューを待つ', all:'計画・差分・動作確認を待つ', none:'承認を待たない', 'plan-only':'計画の承認だけ待つ(差分・動作確認は記録)', 'plan-then-run':'計画の承認後は止まらず進む(差分・動作確認は記録)' };

/* The rules a worker's procedure stops a diff or verify gate by, in the words the board
   shows. The second value marks the two that mean something went wrong, rather than that a
   person was asked for. */
const STOP_RULE = {
  'round-limit':   ['レビューが上限ラウンドに達して must が残った', true],
  'verify-failed': ['verify が失敗して直せなかった', true],
  'manual-check':  ['人が見る確認がある', false],
  'unsure':        ['迷っている点がある', false],
  'stop-at':       ['タスクの止める所に含まれている', false],
};
const stopWhy = g => (g?.stoppedBy || []).map(r => (STOP_RULE[r] || [r])[0]);
const stopBad = g => (g?.stoppedBy || []).some(r => STOP_RULE[r]?.[1]);

/* ── records: what a worker wrote down without stopping ── */
const SEEN_KEY = () => `adj.seenRecords.${state.repo || ''}`;
let seenCache = null, seenCacheKey = null;
function seenRecords() {
  if (seenCache && seenCacheKey === SEEN_KEY()) return seenCache;
  seenCacheKey = SEEN_KEY();
  try { seenCache = new Set(JSON.parse(localStorage.getItem(SEEN_KEY()) || '[]')); }
  catch { seenCache = new Set(); }
  return seenCache;
}
// Keyed by board and id (`gateRef`), so records of several boards do not share a mark.
const isUnread = r => !seenRecords().has(gateRef(r));
function markSeen(id) {
  seenCache = null;
  const seen = seenRecords();
  if (seen.has(id)) return;
  seen.add(id);
  // A hub's card lists its records in the page's hubTasks, which the chips on it are read from (chipsOf).
  const live = new Set([...allRecords(), ...(state.hubTasks || []).flatMap(t => (t.records || []).map(r => t._slug && !r._slug ? { ...r, _slug: t._slug } : r))].map(gateRef));
  try { localStorage.setItem(SEEN_KEY(), JSON.stringify([...seen].filter(x => live.has(x)))); }
  catch {}
}
window.addEventListener('storage', e => {
  if (e.key !== SEEN_KEY()) return;
  seenCache = null;
  if (view === 'board') render();
  // The task panel's tabs show the unread mark too; the board's render reaches it already.
  if (view === 'work') renderTaskPanel();
});
// A record of a merged state carries its board, so answering it reaches the right one.
const allRecords = () => (stateNow().tasks || []).flatMap(t => t._base ? (t.records || []).map(r => ({ ...r, _slug: t._slug, _base: t._base })) : t.records || []);
const recordById = id => allRecords().find(r => r.id === id);
const recordByRef = ref => allRecords().find(r => gateRef(r) === ref) || (ref && !String(ref).includes('/') ? recordById(ref) : undefined);
const recordSeq = r => +(/-record-(\d+)$/.exec(r.id)?.[1] || 1);
const recordsOf = task => [...(task.records || [])].sort((a, b) =>
  (a.openedAt || '').localeCompare(b.openedAt || '') || recordSeq(a) - recordSeq(b));

function recordSummary(r) {
  if (r.kind === 'diff') {
    const rounds = r.reviewRounds || [];
    const openMust = (r.findings || []).filter(f => f.severity === 'must' && f.outcome === 'open').length;
    const last = rounds[rounds.length - 1];
    if (openMust) return [`レビュー ${rounds.length ? `${rounds.length}R ` : ''}✗ must 残り ${openMust}件`, 'bad'];
    if (!rounds.length) return ['レビュー', ''];
    return last.must ? [`レビュー ${rounds.length}R ✗ 未収束`, 'bad'] : [`レビュー ${rounds.length}R ✓ 収束`, 'good'];
  }
  if (r.kind === 'verify') {
    const commands = r.commands || [];
    const failed = commands.filter(c => c.result === 'fail').length;
    if (!commands.length) return ['動作確認', ''];
    return failed ? [`verify ✗ ${failed}件失敗`, 'bad'] : ['verify ✓', 'good'];
  }
  // A plan kept as a record: the worker went on without asking, which is how the task was handed over.
  if (r.kind === 'plan') return ['計画(承認なしで進めた)', ''];
  return [kindOf(r.kind)[0], ''];
}

function chipsOf(task) {
  const latest = {};
  for (const r of recordsOf(task)) latest[r.kind] = r;
  const chips = [];
  for (const r of Object.values(latest)) {
    const [text, tone] = recordSummary(r);
    // `ref` is what the unread mark was read by, so a press can take the mark off the chip without drawing the board again.
    const own = task._slug && !r._slug ? { ...r, _slug: task._slug } : r;
    chips.push({ id: r.id, ref: gateRef(own), text: text + ((r.answers || []).length ? ' ↩' : ''), tone, unread: isUnread(own) });
    if (r.kind === 'verify' && (r.manual || []).length) {
      chips.push({ id: r.id, ref: gateRef(own), text: `手で見る ${r.manual.length}件`, tone: '', unread: false });
    }
  }
  return chips;
}

/* The chips on the page for the record `ref` stop looking unread: the dot and the 「未読 — 」 of the title go, and the button stays, as it
   is what a dialog opened from it returns focus to (a draw of the board would replace it). */
function showRecordRead(ref) {
  for (const b of document.querySelectorAll('[data-record][data-ref]')) {
    if (b.dataset.ref !== ref) continue;
    b.querySelector('[data-unread-dot]')?.remove();
    b.title = b.title.replace(/^未読 — /, '');
  }
}

/* The detail dialog of a task, opened at the group its record of `kind` is in (plan in 概要, diff and check in 変更, the rest in 経過):
   a record is read there, with nothing to answer. */
const openTaskDetailAt = (task, rec, el) => openTaskDetail(task, el, detailSectionOfPane(paneOfGate({ kind: rec?.kind })), rec?.id || null);

/* The record of a chip is read once it is pressed, by the ref the chip's own unread mark was read by (chipsOf), before a move to
   another board changes which one that is. */
function markChipSeen(task, rec) {
  const r = task._slug && !rec._slug ? { ...rec, _slug: task._slug } : rec;
  if (!isUnread(r)) return;
  markSeen(gateRef(r));
  showRecordRead(gateRef(r));
}

/* The task a chip is on, from its card or row. */
function chipTaskOf(chip) {
  const id = chip.closest('[data-id]')?.dataset.id;
  const slug = slugOf(chip);
  return (state.tasks || []).find(t => t.id === id && (!slug || !t._slug || t._slug === slug)) || null;
}

/* A chip on the card of a parent-task hub's task (`card`, from the page's hubTasks): the card is tagged with the hub that owns it, as
   openCardTask tags it, since the dialog reads that hub's state. A record the card no longer lists (a poll came between) opens at 経過. */
function openHubRecord(card, slug, recordId, el) {
  if (!card) return;
  const rec = (card.records || []).find(r => r.id === recordId);
  const owner = card.ownerHub?.slug || slug;
  if (rec) markChipSeen(card, rec);
  openTaskDetailAt({ ...card, _slug: owner, _base: `/b/${owner}` }, rec, el);
  refreshPanelOther(true);
}

/* `el` is the chip pressed, which the dialog returns focus to. A record with no task card on the board is read as its gate. */
function openRecord(id, el) {
  const r = recordById(id);
  const task = r && r.task ? (stateNow().tasks || []).find(t => t.id === r.task) : null;
  if (task) return openTaskDetailAt(task, r, el);
  goToGate(id);
}

const acting = new Set(); // guard against duplicate in-flight requests

/* A button of the task panel's gate (`data-tp-act`) and the 「PR確認」 button of the セルフレビュー stage (`data-act`). */
async function act(action, id) {
  // 「PR確認」 names no task: it is kept from running twice at once under its own name.
  const key = action === 'refresh-prs' ? action : id;
  if (acting.has(key)) return;
  if (action === 'refresh-prs') {
    acting.add(key);
    try { return await refreshPrs(); } finally { acting.delete(key); }
  }
  acting.add(id);

  try {
    const t = (stateNow().tasks || []).find(x => x.id === id);
    const gate = t ? openGate(t) : (stateNow().gates || []).find(g => gateRef(g) === id);
    let succeeded = true;

    if (action === 'start') {
      if (gate) {
        succeeded = await answer('approve', undefined, gateRef(gate), '');
      } else if (t) {
        try {
          await boardApi(baseOf(t), `/api/tasks/${encodeURIComponent(t.id)}`, {
            method: 'POST', body: JSON.stringify({ autoStart: true }),
          });
        } catch (e) {
          note(`adj task update --id ${t.id} → ${e.message}`, true);
          succeeded = false;
        }
      }
    } else if (action === 'approve') {
      if (gate) succeeded = await answer(gate.kind === 'result' ? 'ack' : 'approve', undefined, gateRef(gate), '');
    }
    if (succeeded) await refresh(true);
  } finally {
    acting.delete(id);
  }
}

/* The stage a session with no task is in: by its phase, and never セルフレビュー, which is the person's. A phase with no
   stage of its own (or none) sits with the work under way, so no card vanishes. */
const bareCol = w => {
  const c = AGENT_COL_OF_PHASE[w.phase];
  return c && c !== 'before' && c !== 'done' ? c : 'work';
};

/* The workers that have no card: a session with no task has no phase to place it by, so it is placed by `bareCol`.
   The repository's board also lists the parent-task hubs' tasks (`hubTasks`), so their workers have cards. */
function bareSessions(all) {
  const known = new Set(all.map(t => t.worktree).filter(Boolean));
  // The hub this worker's board is: its own tag in 「すべて」, else this page's. Unknown means nothing is told apart.
  const ownSlugOf = w => w._slug || pageHub()?.slug || null;
  // A task id is only unique within a hub, so a worker belongs to a card of the hub it reports to.
  const ofHub = (t, w) => t.ownerHub ? t.ownerHub.slug === w.hubSlug : !ownSlugOf(w) || !w.hubSlug || w.hubSlug === ownSlugOf(w);
  // A worker that names a task of the board belongs to that task's card, which finds its session by `s.task`.
  const ofBoard = w => w.task && all.some(t => t.id === w.task && (!w._slug || t._slug === w._slug) && ofHub(t, w));
  // A worker that reports to another hub is that hub's, and its board has the card.
  const elsewhere = w => !!w.task && !!ownSlugOf(w) && !!w.hubSlug && w.hubSlug !== ownSlugOf(w);
  return (state.workers || []).filter(w => w.present && !known.has(w.worktree) && !ofBoard(w) && !elsewhere(w));
}

/* What each stage holds, in the order it is drawn, for the columns and the list alike: `tasks` as shown (完了 folds what is
   older than a day away unless asked for), `bare` the sessions with no task, `extras` what is in the stage without being a task,
   `older` how many 完了 cards are folded, and `count` what the stage's name says.
   `scope` is null for a board. In 「見張り」 (watch-model.js `watchScopeOf`) it names the stages (the board's and 見送り), the tasks
   the watch picked up (the only cards of the board there) and the issues that are no task, by stage: no session without a task is
   the watch's. */
function boardStages(scope = null) {
  const all = scope ? (state.tasks || []).filter(t => scope.taskIds.has(t.id)) : [...(state.tasks || []), ...(state.hubTasks || [])];
  const bare = scope ? [] : bareSessions(all);
  return (scope ? scope.defs : AGENT_COLUMNS).map(def => {
    const items = all.filter(t => agentColOf(t) === def.id);
    const bareIn = def.id === 'before' || def.id === 'done' ? [] : bare.filter(w => bareCol(w) === def.id);
    const extras = scope?.extras?.[def.id] || [];
    if (def.id === 'before') return { def, tasks: orderBefore(items), bare: bareIn, extras, older: 0, count: items.length + extras.length };
    let shown = items;
    let older = 0;
    if (def.id === 'done') {
      const cutoff = Date.now() - DONE_SHOWN_HOURS * 3600 * 1000;
      older = items.filter(t => updatedMs(t) < cutoff).length;
      if (!showOlderDone) shown = items.filter(t => updatedMs(t) >= cutoff);
    }
    // Done cards folded away still count: the stage holds them behind the 以前の完了 button.
    return { def, tasks: orderStage(shown, state), bare: bareIn, extras, older, count: shown.length + bareIn.length + extras.length };
  });
}

/* In 見張り neither button is offered: both act on the whole board's hub, not on the watch chosen.
   「PR確認」 is where a PR's state is read again, and the warning says that the automatic reading has stopped: both are
   セルフレビュー's, where the PRs that wait on the person are. */
const prBtnHtml = id => id === 'me' && !scopeAll() && !watchOn()
  ? '<button type="button" class="col-btn-nudge" title="PR の状態を読み直す" data-act="refresh-prs"><span class="material-symbols-outlined" aria-hidden="true" style="font-size:13px;">sync</span><span>PR確認</span></button>' : '';
const prWarnHtml = id => id === 'me' && state.prPoll?.error
  ? `<div class="col-warn" title="${esc(state.prPoll.error)}">PR の自動確認が止まっています: ${esc(state.prPoll.error)}</div>` : '';
const nextBtnHtml = id => id === 'before' && !scopeAll() && !watchOn()
  ? '<button type="button" class="col-btn-nudge" title="workerの枠が空いていれば次を着手" data-action="nudge-hub"><span class="material-symbols-outlined" aria-hidden="true" style="font-size:13px;">bolt</span><span>次を流す</span></button>' : '';

/* The scroll position each drawing had when it was last on screen: the list's, and each column's. The drawing that is not shown
   is emptied, so the position is kept here and put back when it returns. */
const boardScroll = { list: 0, listX: 0, colsX: 0, cols: {} };
function rememberBoardScroll() {
  // Not on screen (another view is open): every scrollTop reads 0, which is not where the person left it.
  if (document.getElementById('board-view')?.offsetParent === null) return;
  const rows = document.getElementById('board-list');
  if (rows?.childElementCount) { boardScroll.list = rows.scrollTop; boardScroll.listX = rows.scrollLeft; }
  const ab = document.getElementById('board-agent');
  if (ab?.childElementCount) {
    boardScroll.colsX = ab.scrollLeft;
    for (const cards of ab.querySelectorAll('.col-cards')) {
      const colId = cards.parentElement.dataset.col;
      if (colId) boardScroll.cols[colId] = cards.scrollTop;
    }
  }
}

/* The handle in a column's head: dragged (or moved with the arrow keys) it sets the least width of every column, as the sidebar's
   handle does for the sidebar (`bindWidthHandle`, width-handle.js). A drag starts from the column's width as it is drawn (columns that
   fill a wide window are wider than the setting) and moves it by how far the pointer went, shared out over the columns up to
   this one: every one of them widens, so the k-th column's edge moves k times as far as the width does. */
function bindColResize(handle, col) {
  let drag = null;
  handle.addEventListener('pointerdown', e => {
    const k = [...col.parentElement.children].filter(c => c.classList.contains('col')).indexOf(col) + 1 || 1;
    drag = { x: e.clientX, w: Math.min(col.getBoundingClientRect().width, BOARD_COL_W.max), k };
    // `bindWidthHandle` does not drag below 720px, and nothing would end this one.
    colDrag = !matchMedia('(max-width: 720px)').matches;
  });
  bindWidthHandle(handle, {
    read: () => prefs.boardColWidth, min: BOARD_COL_W.min, max: () => BOARD_COL_W.max, reset: BOARD_COL_W.def,
    at: x => drag ? drag.w + (x - drag.x) / drag.k : prefs.boardColWidth,
    apply: w => {
      prefs.boardColWidth = w;
      document.body.style.setProperty('--board-col-w', `${w}px`);
      for (const h of document.querySelectorAll('#board-agent .col-resize')) h.setAttribute('aria-valuenow', String(w));
    },
  });
}

/* Draws the columns afresh. */
function renderColumns(stages) {
  const ab = document.getElementById('board-agent');
  if (!ab) return;

  ab.innerHTML = '';
  for (const { def, tasks, bare, extras = [], older, count } of stages) {
    const col = document.createElement('section');
    col.className = 'col' + (def.id === 'me' && count ? ' attention' : '');
    col.dataset.col = def.id;

    col.insertAdjacentHTML('afterbegin', `
      <div class="col-header">
        <div class="col-header-top">
          <div class="col-title-badge">
            <span class="material-symbols-outlined">${def.icon}</span>
            <span class="col-title-text" title="${esc(def.label)}">${esc(def.label)}</span>
            <span class="col-count-pill">${count}</span>
          </div>
          ${nextBtnHtml(def.id)}${prBtnHtml(def.id)}
        </div>
        ${prWarnHtml(def.id)}
      </div>
    `);

    const cards = document.createElement('div');
    cards.className = 'col-cards';
    if (!tasks.length && !bare.length && !extras.length) cards.insertAdjacentHTML('beforeend', '<div class="col-empty-placeholder">なし</div>');
    for (const t of tasks) cards.appendChild(agentCard(t));
    for (const w of bare) cards.appendChild(sessionCard(w));
    for (const x of extras) cards.appendChild(watchItemCard(x));
    if (older && def.id === 'done') {
      cards.insertAdjacentHTML('beforeend',
        `<button type="button" class="more" style="width:100%;margin-top:6px;padding:6px;font-size:11.5px;border:1px dashed var(--md-sys-color-outline-variant);border-radius:var(--md-shape-corner-sm);background:transparent;color:var(--md-sys-color-primary);">${showOlderDone ? '以前の完了を畳む' : `以前の完了 ${older} 件`}</button>`);
      cards.querySelector('.more').addEventListener('click', () => { showOlderDone = !showOlderDone; render(); });
    }

    // In the head, so it spans the head's height and the keyboard reaches it before the cards; it is placed by CSS. One tab stop
    // for the handles, the first: each sets the same width.
    const handle = document.createElement('div');
    handle.className = 'col-resize';
    handle.setAttribute('role', 'separator');
    handle.setAttribute('aria-orientation', 'vertical');
    handle.setAttribute('aria-label', '列の幅');
    handle.tabIndex = def.id === stages[0].def.id ? 0 : -1;
    handle.title = 'ドラッグで幅を変える（矢印キーでも変えられます。ダブルクリックで元に戻します）';
    (col.querySelector('.col-header') || col).appendChild(handle);
    bindColResize(handle, col);
    col.appendChild(cards);
    ab.appendChild(col);
  }
  ab.scrollLeft = boardScroll.colsX;

  // Restore scroll positions
  for (const cards of ab.querySelectorAll('.col-cards')) {
    const top = boardScroll.cols[cards.parentElement.dataset.col];
    if (top) cards.scrollTop = top;
  }
}

/* The card or row of a task as the list or the columns draw it: its `data-id` and the board it is on. */
const boardItemOf = (id, slug) => [...document.querySelectorAll('#boards .card[data-id], #boards .list-row[data-id]')]
  .find(el => el.dataset.id === id && (el.dataset.slug || '') === slug) || null;

/* Draws the board, as the list or as the columns, and keeps what the person was in the middle of across the redraw:
   the scroll position (each drawing's own is remembered, so it comes back after a switch) and the focus on a card, a row's
   title, a stack chip or the 「以前の完了」 button. Only the drawing that is shown is drawn: the other is emptied, so no card
   is in the page twice. */
function renderBoard() {
  // The handle in hand would be replaced under the pointer, ending the drag: the drawing waits, and is made when the drag is over.
  if (colDrag) { boardRenderPending = true; return; }
  drawBoard();
}

/* Whether a column handle is being dragged, and whether a drawing was held back meanwhile. */
let colDrag = false, boardRenderPending = false;
function flushBoardRender() {
  colDrag = false;
  if (!boardRenderPending) return;
  boardRenderPending = false;
  // What changed while the drawing was held is not shown as arriving: the person has been looking at the drag.
  boardMotion.skip = true;
  drawBoard();
}
// However the drag ends, even with no pointerup (a lost capture), the held drawing is made.
for (const t of ['pointerup', 'pointercancel', 'lostpointercapture']) document.addEventListener(t, flushBoardRender);

/* Which control of a card or row has the focus, so the same one can be found in the drawing that replaces it: its place among the
   item's focusable elements, and what it is (tag, href and data-*). The item itself is `self`. */
const FOCUSABLE = 'a[href], button, [tabindex]';
function focusClueOf(item, active) {
  if (active === item) return { self: true };
  const index = [...item.querySelectorAll(FOCUSABLE)].indexOf(active);
  if (index < 0) return null;
  return { index, tag: active.tagName, href: active.getAttribute('href'), data: JSON.stringify(Object.entries(active.dataset || {})) };
}
/* The control of `item` the clue describes: of those that are the same kind, the one at the same place, else the first; null when
   there is none (the caller falls back). */
function focusByClue(item, clue) {
  if (!clue) return null;
  if (clue.self) return item;
  const all = [...item.querySelectorAll(FOCUSABLE)];
  const same = all.filter(x => x.tagName === clue.tag && x.getAttribute('href') === clue.href && JSON.stringify(Object.entries(x.dataset || {})) === clue.data);
  return same.find(x => all.indexOf(x) === clue.index) || same[0] || null;
}

/* ── Motion on the board (motion.js): a card that arrives pops in, one that changes stage flies to its new place, one that is finished
   is celebrated. What changed is read from the tasks' stages (`slug|id` → stage), never from the cards. A drawing is only compared with
   the one before when it is of the same thing: another board, organisation, drawing (columns or list), the older 完了 folded in or out,
   or another screen all just store the new stages, as does the first drawing and the one after a drag that held the drawing back. */
const boardMotion = { map: null, sig: '', skip: false, cached: false };

/* Said where the page draws what it kept (a board switch, 「すべて」 from its cache, an organisation change) before a fresh read:
   the stages that come next are those of that read, and what happened while the person was away is not news. */
function boardMotionCached() { boardMotion.cached = true; }

function boardStageMap() {
  const map = new Map();
  for (const t of [...(state.tasks || []), ...(state.hubTasks || [])]) map.set(`${slugKeyOf(t)}|${t.id}`, agentColOf(t));
  return map;
}

/* Called before the board is drawn, while the cards of the last drawing are still there: what changed, and where the cards that move
   were. Null when nothing is to be played. */
function boardMotionPlan() {
  const next = boardStageMap();
  const sig = [navEpoch, currentOrg(), prefs.boardView, showOlderDone, view].join('|');
  const shown = document.getElementById('board-view')?.offsetParent !== null;
  const prev = boardMotion.map;
  // A draw of kept data (「すべて」 before its round has answered), and the first one after it, only store the stages: a baseline is
  // only trusted between two fresh states.
  const cachedNow = scopeAll() && !allRound;
  const afterCached = boardMotion.cached;
  boardMotion.cached = cachedNow;
  const same = !boardMotion.skip && shown && sig === boardMotion.sig && !afterCached && !cachedNow;
  boardMotion.map = next;
  boardMotion.sig = sig;
  boardMotion.skip = false;
  if (!same || motionCalm()) return null;
  const diff = stageDiff(prev, next);
  if (!diff.appeared.length && !diff.moved.length) return null;
  const itemOf = key => { const i = key.lastIndexOf('|'); return boardItemOf(key.slice(i + 1), key.slice(0, i)); };
  const from = new Map();
  for (const m of diff.moved) { const el = itemOf(m.key); if (el) from.set(m.key, el.getBoundingClientRect()); }
  return { diff, from, itemOf };
}

/* Called after the board is drawn, the scroll and the focus put back. At most a few cards fly: a bulk change is not a show. */
function boardMotionPlay(plan) {
  if (!plan || motionCalm()) return;
  const { diff, from, itemOf } = plan;
  const MAX = 6;
  // A card holding the keyboard focus stays as it is: an entrance from opacity 0 would take its focus ring away.
  motionPopIn(diff.appeared.slice(0, MAX).map(itemOf).filter(el => el && !motionHolds(el) && motionOnScreen(el.getBoundingClientRect())));
  const done = new Set(diff.finished);
  let flown = 0;
  for (const m of diff.moved) {
    const el = itemOf(m.key);
    const was = from.get(m.key);
    const now = el?.getBoundingClientRect();
    if (!el || !motionOnScreen(now)) continue;
    // Off screen before, it did not leave anything to fly from: it comes as a new card.
    const held = motionHolds(el);
    const delay = !held && was && motionOnScreen(was) && flown < MAX ? motionFly(el, was, now, el.classList.contains('list-row')) : 0;
    if (delay) flown++; else if (!held) motionPopIn([el]);
    if (done.has(m.key)) motionCelebrate(now, delay ? delay - 130 : 0);
  }
}

function drawBoard() {
  const motion = boardMotionPlan();
  const list = prefs.boardView !== 'cols';
  // Before the head hides the drawing being left: a hidden one reads a scroll of 0.
  rememberBoardScroll();
  syncBoardHead(list);
  const active = document.activeElement;
  const inBoard = !!active && !!active.closest?.('#boards');
  // A task's card or row has a `data-id`; a session's has a `data-worktree`. The control that had the focus in it is put back; a row
  // whose control is gone gets the focus on its title, a card on itself.
  const held = inBoard ? active.closest('[data-id], [data-worktree]') : null;
  const focus = held ? { id: held.dataset.id, worktree: held.dataset.worktree, slug: held.dataset.slug || '', clue: focusClueOf(held, active) } : null;
  const resizing = inBoard && active.matches('.col-resize') ? active.closest('[data-col]')?.dataset.col : null;
  const listResizing = inBoard && active.matches('.list-col-resize') ? active.dataset.lcH : null;
  const more = inBoard && !held && active.matches('.more, [data-more-done]');
  const stages = boardStages(watchOn() ? watchScope() : null);
  if (list) {
    document.getElementById('board-agent')?.replaceChildren();
    renderBoardList(stages);
  } else {
    document.getElementById('board-list')?.replaceChildren();
    renderColumns(stages);
  }
  if (focus) {
    const el = focus.id != null ? boardItemOf(focus.id, focus.slug)
      : [...document.querySelectorAll('#boards [data-worktree]')].find(x => x.dataset.worktree === focus.worktree && (x.dataset.slug || '') === focus.slug);
    const target = el && (focusByClue(el, focus.clue) || (el.classList.contains('list-row') ? el.querySelector('.title') : el));
    target?.focus({ preventScroll: true });
  }
  if (resizing) document.querySelector(`#board-agent [data-col="${resizing}"] .col-resize`)?.focus({ preventScroll: true });
  if (listResizing) document.querySelector(`#board-list .list-col-resize[data-lc-h="${listResizing}"]`)?.focus({ preventScroll: true });
  if (more) document.querySelector('#boards .more, #boards [data-more-done]')?.focus({ preventScroll: true });
  syncStackPop();
  boardMotionPlay(motion);
}

/* Open the panel of a gate, where the person is: a gate is named by its board and id, since two boards
   can open a gate of one kind in the same second. `slug` is the board it is on; from a board's own page
   that is the board shown, and a board served alone has none to name. In the work view the address
   names it; elsewhere the board is shown first, and the panel opens over it. The panel is the task's
   when the gate has its task on the board (`landGateRef`), else the gate's own. */
function goToGate(gateId, slug = null) {
  const on = slug || (multiBoard && nav.board && nav.board !== 'all' ? nav.board : null);
  const ref = WORK_GATE_REF + (on ? `${on}/${gateId}` : gateId);
  // On a resident server a gate is answered in 「いまの仕事」, not in a panel over the board (which has no such panel any more); a board
  // served alone has only the panel.
  if (view === 'work' || (multiBoard && on)) return go({ board: on || nav.board, view: 'work', task: ref, pane: 'detail' }, { replace: nav.task === ref });
  onBoard(on, () => openTaskPanel(ref));
}

/* Where a notification about a gate lands: 「いまの仕事」 on its task, on the hub when the hub answers it, else on the gate
   itself. A board served alone has no such list: the panel of the gate opens on its board. */
function openGateInWork(g) {
  const slug = g._slug;
  if (!multiBoard || !slug) return goToGate(g.id, slug || null);
  // The row whose entry holds the gate (its task's, the hub's or its own), with the gate shown; else the gate's own panel.
  if (openGateRow(`${slug}/${g.id}`)) return;
  go({ board: slug, view: 'work', task: `${WORK_GATE_REF}${slug}/${g.id}`, pane: 'detail' });
}

/* The review comments of the task the panel is open on, once a person asked for them.
   Kept here rather than in /api/state: listing them is a round trip to GitHub, done when
   somebody wants to choose, and the choice has to survive the panel being redrawn. */
let relay = { taskId: null, base: null, loading: false, error: '', findings: [], picked: new Set() };

async function loadFindings(id, base = null) {
  const t = (stateNow().tasks || []).find(x => x.id === id);
  const targetBase = base || (t ? baseOf(t) : BASE);
  const asked = { taskId: id, base: targetBase, loading: true, error: '', findings: [], picked: new Set() };
  relay = asked;
  renderTaskPanel();
  let data = null, failed = null;
  try { data = await boardApi(targetBase, `/api/tasks/${encodeURIComponent(id)}/findings`); } catch (e) { failed = e; }
  // Another list was asked for meanwhile — another task's, or this one again. That one's
  // answer is the one to show; this one would put its comments under the wrong card.
  if (relay !== asked) return;
  if (failed) {
    relay.error = failed.message;
    note(`adj jules findings --id ${id} → ${failed.message}`, true);
  } else {
    relay.findings = data.findings || [];
    note(`adj jules findings --id ${id}`, false, `${relay.findings.length} 件`);
  }
  relay.loading = false;
  renderTaskPanel();
}

async function relayPicked(id) {
  const comments = [...relay.picked];
  // One at a time: a second click while the first is posting would only come back refused.
  if (!comments.length || relay.posting) return;
  const asked = relay;
  asked.posting = true;
  renderTaskPanel();
  const line = `adj jules relay --id ${id} ${comments.map(c => `--comment ${c}`).join(' ')}`;
  const t = (stateNow().tasks || []).find(x => x.id === id);
  const base = t ? baseOf(t) : BASE;
  try {
    await boardApi(base, `/api/tasks/${encodeURIComponent(id)}/relay`, { method: 'POST', body: JSON.stringify({ comments }) });
    note(line, false, `${comments.length} 件を PR にコメントしました。Jules が読んで直します`);
    // Read again only if the panel is still on this list; otherwise the reload would
    // replace whatever is being looked at now.
    if (relay === asked && selectedTaskId === id) await loadFindings(id, base);
  } catch (e) { note(`${line} → ${e.message}`, true); }
  asked.posting = false;
  if (relay === asked) renderTaskPanel();
}

function relayHtml(task) {
  const mine = relay.taskId === task.id && relay.base === baseOf(task);
  let h = `
    <div class="m3-filled-card">
      <div style="font-size:11px;font-weight:800;color:var(--md-sys-color-outline);text-transform:uppercase;margin-bottom:6px;">レビュー指摘を Jules に回す</div>
      <p style="font-size:12px;color:var(--md-sys-color-on-surface-variant);margin:0 0 8px;">Jules は起動した本人以外のコメントには反応しないので、選んだ指摘をあなたの名前で PR にコメントし直します。</p>`;
  if (!mine || (!relay.loading && !relay.findings.length && !relay.error)) {
    h += `<button type="button" class="btn-m3-tonal" style="padding:6px 14px;font-size:12px;align-self:flex-start;" data-findings="${esc(task.id)}">
      <span class="material-symbols-outlined" style="font-size:16px;">download</span><span>${mine ? '指摘はありません — 読み直す' : '指摘を読み込む'}</span></button>`;
  } else if (relay.loading) {
    h += `<div style="font-size:12px;color:var(--md-sys-color-outline);">読み込み中…</div>`;
  } else if (relay.error) {
    h += `<div style="font-size:12px;color:var(--md-sys-color-error);overflow-wrap:anywhere;">${esc(relay.error)}</div>
      <button type="button" class="btn-m3-text" style="padding:2px 6px;font-size:11.5px;" data-findings="${esc(task.id)}">読み直す</button>`;
  } else {
    h += `<div style="display:flex;flex-direction:column;gap:6px;">` + relay.findings.map(f => {
      const place = f.line != null ? `${f.path}:${f.line}` : f.path;
      return `<label style="display:flex;gap:8px;align-items:flex-start;font-size:12px;${f.relayed ? 'opacity:.55;' : ''}">
        <input type="checkbox" data-relay-pick="${esc(f.id)}" ${relay.picked.has(f.id) ? 'checked' : ''} ${f.relayed ? 'disabled' : ''} style="margin-top:2px;">
        <span style="display:flex;flex-direction:column;gap:2px;min-width:0;">
          <code style="font-family:var(--font-mono);font-size:11.5px;word-break:break-all;">${esc(place)}${f.relayed ? '（回し済み）' : ''}</code>
          <span style="font-size:11px;color:var(--md-sys-color-outline);">${esc(f.author)}</span>
          <span style="color:var(--md-sys-color-on-surface-variant);overflow-wrap:anywhere;">${esc((f.text || '').split('\n')[0].slice(0, 160))}</span>
          ${httpUrl(f.url) ? `<a href="${esc(f.url)}" target="_blank" rel="noopener noreferrer" style="color:var(--md-sys-color-primary);font-size:11px;">GitHub で見る</a>` : ''}
        </span>
      </label>`;
    }).join('') + `</div>
      <div style="display:flex;gap:8px;margin-top:8px;">
        <button type="button" class="btn-m3-tonal" style="padding:6px 14px;font-size:12px;" data-relay="${esc(task.id)}" ${relay.picked.size && !relay.posting ? '' : 'disabled'}>
          <span class="material-symbols-outlined" style="font-size:16px;">forward</span><span>選んだ ${relay.picked.size} 件を Jules に回す</span></button>
        <button type="button" class="btn-m3-text" style="padding:2px 6px;font-size:11.5px;" data-findings="${esc(task.id)}">読み直す</button>
      </div>`;
  }
  return h + `</div>`;
}

/* The board a card came from: 「すべて」 draws cards of several, and a parent-task hub's card on the repository board is that hub's. */
const slugOf = el => el.closest('[data-owner]')?.dataset.slug || (scopeAll() ? el.closest('[data-slug]')?.dataset.slug || null : null);

document.addEventListener('click', e => {
  if (!e.target.closest('#boards')) return;
  const a = e.target.closest('[data-act]');
  if (a) {
    e.stopPropagation();
    return act(a.dataset.act, a.dataset.id, a.dataset.choice);
  }
  const dh = e.target.closest('[data-hand]');
  if (dh) {
    e.stopPropagation();
    return onBoard(slugOf(dh), () => openHandoverDialog(dh.dataset.hand));
  }
  const di = e.target.closest('[data-ide]');
  if (di) {
    e.stopPropagation();
    return worktreeAct('ide', di.dataset.ide, false, slugOf(di));
  }
  const sl = e.target.closest('[data-sess-link]');
  if (sl) {
    e.stopPropagation();
    // The dialog posts to the page's board, so it opens once the session's board is current.
    // The id lookup is safe: the all view's card carries data-slug, and onBoard has made that board current.
    return onBoard(slugOf(sl), () => {
      const id = sl.dataset.sref.split('/').pop();
      const s = (state.sessions || []).find(x => x.id === id);
      if (s) openLinkDialog(s, sl.dataset.sessLink);
    });
  }
  const dr = e.target.closest('[data-record]');
  if (dr) {
    e.stopPropagation();
    const ownerCard = dr.closest('[data-owner]');
    // The dialog gets its board from the task it is given, so a chip leaves the hub picked for the sidebar as it is.
    if (ownerCard && !scopeAll()) {
      const card = hubTaskOf(ownerCard.dataset.id, ownerCard.dataset.slug || null);
      return openHubRecord(card, ownerCard.dataset.slug || null, dr.dataset.record, dr);
    }
    const on = chipTaskOf(dr);
    const rec = on && (on.records || []).find(r => r.id === dr.dataset.record);
    if (rec) markChipSeen(on, rec);
    return onBoard(slugOf(dr), () => openRecord(dr.dataset.record, dr));
  }
});

registerView('columns', { render: () => renderBoard(), reset: () => closeStackPop() });
