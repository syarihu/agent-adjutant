/* ── 「レビュー」: the list of the PRs others asked you to review, drawn ──────────────────────
   The list of the rail's 「レビュー」, drawn while `nav.list` is 'review'. It reads `GET /api/others` (one document for
   the server, as `/api/work` is) and syncs with GitHub only when asked (`POST /api/others/sync`). The pure half (what a
   row says, what is new, the order, the hub's row) is my-work-others.js; this file draws and keeps what the page holds:
   the document, the read marks in this browser (`adj.seenOthers`), and the sync in flight. Loaded after my-work.js, which
   calls into it at run time. */

const others = {
  doc: null,          // the document as last read
  fetchedMs: 0,       // when this page read it (Date.now()): the server's `now` is as of then
  error: null,        // the message of a read that failed; the document is then the last that was read
  busy: false,
  again: false,       // a forced read asked for while one was out
  syncing: false,     // a sync this page started is out
  syncError: null,    // why the last sync this page started could not be done
  sig: '',            // what the list was last drawn from
  asking: new Set(),  // ids whose AI 下読み this page asked for and the answer is not back
  looking: new Set(), // the heads (`<id>@<sha>`) whose being looked at this page is telling the server
  closing: new Set(), // ids whose reader this page is closing and the answer is not back
  starting: false,    // the code-review hub's start this page asked for is out
  stopping: false,    // the code-review hub's stop this page asked for is out
  moving: false,      // the code-review hub's move to another agent is out
  stopAsked: false,   // the confirmation of stopping the code-review hub is open (the dialog is shared with the repositories' hubs)
};

/* The server's clock now, as far as this page can tell: the document's `now` and the time since it was read. */
const othersNowEst = () => others.doc ? others.doc.now + (Date.now() - others.fetchedMs) / 1000 : Date.now() / 1000;
const othersRecords = () => others.doc?.records || [];
// Null too for a request whose organisation is off. A received PR is not one: a watch the person set up brought it.
const othersById = id => othersRecords().find(r => r.id === id && (othersOn(prefs, orgOf(id)) || othersIsReceived(r))) || null;
// The records of the selected organisation: what the list shows and the counts count.
const othersInOrg = () => { const inScope = todoInScope(); return othersRecords().filter(r => inScope(r.repo) && (othersOn(prefs, orgOf(r.repo)) || othersIsReceived(r))); };
// The received ones of them, which are listed whatever the setting of the review requests says.
const othersReceivedInOrg = () => othersReceivedRows(othersInOrg());
/* The organisation whose setting hides 「レビュー」, or the PR `id` when given: the selected one first, then the PR's own.
   Undefined while neither does (null is an answer: every organisation is off and none is selected). */
function othersHiddenBy(id) {
  const here = currentOrg();
  if (id ? othersIsReceived(othersById(id)) : othersReceivedInOrg().length) return undefined;
  if (!othersOn(prefs, here)) return here;
  if (id && !othersOn(prefs, orgOf(id))) return orgOf(id);
  return undefined;
}
// The owner-less one has no box to name.
const othersHiddenFor = login => othersHiddenHtml(login ? orgList(boards, work.doc).find(o => o.login === login)?.name || login : '');

/* The marks of this browser, read from storage every time so that what another tab wrote is what is read. */
function othersMarks() {
  try { return workParseMarks(localStorage.getItem(OTHERS_SEEN_KEY) || ''); } catch { return {}; }
}

/* Write `patches` ([id, { read }]) onto the marks. The marks are read again first and a time only moves later, so another
   tab's write is not undone; the marks of records long gone are dropped, unless the last read failed (a failed read is not
   absence). A mark covers what the document showed (`now` of it) and nothing that came after. */
function othersWriteMarks(patches) {
  let marks = othersMarks();
  for (const [id, patch] of patches) marks = workMarkMerge(marks, id, patch);
  if (others.doc && !others.error) marks = workPruneMarks(marks, new Set(othersRecords().map(r => r.id)), others.doc.now);
  try { localStorage.setItem(OTHERS_SEEN_KEY, JSON.stringify(marks)); } catch {}
  // The `storage` event is for the other tabs.
  if (view === 'work') renderOthersList();
  renderWorkBadge();
}

/* How many records of the selected organisation are new, whatever the list is narrowed to: the page title's share, scoped as the rail's
   レビュー count is. Nothing before the first read; a failed read keeps the last. */
const othersNewCount = () => {
  if (!othersOn(prefs, currentOrg()) || !others.doc) return 0;
  return othersNewIds(othersAsked(othersInOrg()), othersMarks()).length;
};

/* The dot on the switch's 「AI 下読み」: the last sync is more than 30 minutes old, or left the selected organisation out. */
function renderOthersStaleDot() {
  const dot = wk('ov-stale-dot');
  if (!dot) return;
  const org = currentOrg();
  const ls = others.doc?.lastSync;
  dot.hidden = !othersOn(prefs, org) || !(others.doc && (othersStale(ls, othersNowEst()) || othersSkipped(ls, org)));
  if (typeof syncRailMore === 'function') syncRailMore();
}

/* The rail entry, and the settings' checkboxes if open, after the selected organisation or the list of them changed. */
function syncReviewRail() {
  const navReview = document.getElementById('nav-review');
  if (navReview) navReview.hidden = !othersOn(prefs, currentOrg()) && !othersReceivedInOrg().length;
  renderOthersCount();
  renderOthersStaleDot();
  if (document.getElementById('settings-dialog')?.open) {
    if (typeof drawReviewsSetting === 'function') drawReviewsSetting();
    if (typeof drawNotifyDialog === 'function') drawNotifyDialog();
  }
  if (typeof syncRailMore === 'function') syncRailMore();
}

/* Apply the review prefs without a reload: hide or show the rail entry, redraw the marks, the settings' notification section if open, and the
   review list / middle if on screen. `fetch` reads the records again when the setting is on (boot reads them by itself). */
function applyReviewsPref(fetch = true) {
  // The records stay: with it off, `othersById` and `othersInOrg` reach the received ones only.
  syncReviewRail();
  if (typeof renderWorkBadge === 'function') renderWorkBadge();
  if (typeof updateNotifyButton === 'function') updateNotifyButton();
  if (view === 'work' && nav.list === 'review') {
    renderOthersList(true);
    renderWorkTerm();
  }
  // A PR open in the panel is drawn again now, not at the next poll: off, it says the list is hidden.
  if (isPrRef(selectedTaskId)) renderTaskPanel();
  if (fetch) refreshOthers(true);
}

async function refreshOthers(force = false) {
  if (!multiBoard) return;
  if (others.busy) {
    // An answer to a sync just done must not be lost to the read already out, which may predate it.
    if (force) others.again = true;
    return;
  }
  others.busy = true;
  try {
    const doc = await boardApi('', '/api/others');
    for (const r of doc.records || []) r.worker = doc.workers?.[r.id] || null;
    others.doc = doc;
    others.fetchedMs = Date.now();
    others.error = null;
  } catch (e) {
    // The list stays as it was: a failed read is not an empty list, and does not zero the count.
    others.error = e.message;
  } finally {
    others.busy = false;
  }
  if (others.again) {
    others.again = false;
    refreshOthers(true);
  }
  renderWorkBadge();
  syncReviewRail();
  // What was received waits in the TODO.
  if (typeof todoFollow === 'function') todoFollow();
  // The records just arrived: a PR named by the address can be resolved, and its organisation followed, before the draws.
  if (view === 'work') workFollowOrg();
  if (view === 'work') renderOthersList(force);
  // The review list's empty middle says whether there is anything to choose from: drawn again when the records come or change.
  if (view === 'work' && nav.list === 'review' && !nav.task) renderWorkTerm();
  // The PR that is open follows its record, and one named by the address is opened once the records are here.
  prFollow();
}

/* The rail's レビュー count: the records that wait on the person, in the selected organisation. */
function renderOthersCount() {
  const badge = document.getElementById('review-count');
  if (!badge) return;
  if (!othersOn(prefs, currentOrg())) {
    badge.textContent = '0';
    badge.classList.add('zero');
    motionForget('rail-review');
    if (typeof syncRailMore === 'function') syncRailMore();
    return;
  }
  const n = othersWaiting(othersInOrg()).length;
  badge.textContent = n;
  badge.classList.toggle('zero', n === 0);
  // Going up bumps it; not the first count read, nor another organisation's.
  if (!others.doc) motionForget('rail-review');
  else if (motionCountedUp('rail-review', String(currentOrg()), n)) replayClass(badge, 'mo-bump', 300);
  if (typeof syncRailMore === 'function') syncRailMore();
}
// Another organisation was selected: the rail entry, the list, the middle and the panel are of that one.
onOrgChange(() => {
  syncReviewRail();
  if (view === 'work') renderOthersList();
  if (view === 'work' && nav.list === 'review') renderWorkTerm();
  if (isPrRef(selectedTaskId)) renderTaskPanel();
});

/* Open the PR in the panel and the middle, as a task opens (pr-panel.js); selecting a row does not read a request. A received PR is looked
   at by being opened: it leaves the TODO until another commit comes. */
function othersSelect(rec) {
  prOpen(rec);
  othersLook(rec);
}

/* Tell the server which head of a received PR the person has in front of them. A failure is said, and the PR goes on waiting. */
async function othersLook(rec) {
  // One that is also requested is looked at all the same: the request may go away, and it was seen.
  const head = `${rec?.id}@${rec?.headSha}`;
  if (!rec?.received?.waiting || others.looking.has(head)) return;
  others.looking.add(head);
  try {
    await boardApi('', '/api/others/looked', { method: 'POST', body: JSON.stringify({ id: rec.id, sha: rec.headSha }) });
  } catch (e) {
    note('受け取った PR', true, `見たことを記録できませんでした: ${e.message}`);
  } finally {
    others.looking.delete(head);
  }
  await refreshOthers(true);
}

/* Open a received PR by its id from another view (the TODO, 見張り). One the page no longer lists is said so. */
function othersOpenReceived(id) {
  const rec = othersById(String(id).toLowerCase());
  if (!rec) return note('受け取った PR', true, 'この PR は「レビュー」にありません。マージされたか、閉じられたか、このマシンのタスクになっています');
  othersSelect(rec);
}

/* 「worker を開く」: the task of the worker a watch started on it, with its terminal. */
function othersOpenWorker(rec) {
  const at = othersWorkerTask(rec);
  if (!at) return;
  // It is opened from here to say what to do: the PR was seen.
  othersLook(rec);
  go({ board: at.board, view: 'work', list: 'task', task: at.task, pane: 'term' });
}

/* 「引き継ぐ」: the request dialog, on the hub that received the PR, with what to ask for. Nothing is sent until the person sends it. */
function othersTakeOver(rec) {
  if (!rec || !othersCanTakeOver(rec)) return;
  // Only the hub that received it: the dialog would open on another board when that one is gone.
  if (!boards.some(b => b.slug === rec.received.board && !b.finished)) return note('引き継ぐ', true, 'この PR を受け取った hub のボードがないため、引き継ぎを頼めません');
  openRequestDialog({ slug: rec.received.board, text: othersTakeOverText(rec) });
}

/* ── sync ── */

/* The click on a notification of review requests: this page, on the 「レビュー」 list. `ids` are the PRs it was about: when the
   selected organisation is off, one of theirs is selected, else the first that is on. */
function openReviewNotified(notification, ids = []) {
  try { notification?.close(); } catch {}
  window.focus();
  if (!othersOn(prefs, currentOrg())) {
    const on = othersRows(orgList(boards, work.doc)).map(o => o.login).filter(l => othersOn(prefs, l));
    const login = ids.map(orgOf).find(l => on.includes(l)) ?? on[0];
    if (login != null) setCurrentOrg(login);
  }
  go({ board: 'all', view: 'work', list: 'review', task: null, pane: 'detail' });
}

/* One desktop notification for what a sync brought in, from the tab that synced; the tag makes the next sync's replace it. */
function ringReviewRequests(res) {
  const arrived = (res.arrived || []).filter(id => othersOn(prefs, orgOf(id)));
  const content = notifyReviewContent(arrived, res.records);
  const eff = notifyEffective(prefs.notify, prefs.useReviews);
  if (!content || !eff.review || !(window.Notification && Notification.permission === 'granted')) return;
  const n = new Notification(content.title, { body: content.body, tag: `adj-review-${res.lastSync?.at || ''}` });
  n.onclick = () => openReviewNotified(n, arrived);
}

async function syncOthers() {
  if (!multiBoard || !prefs.useReviews || others.syncing) return;
  others.syncing = true;
  others.syncError = null;
  renderOthersList();
  let busyElsewhere = false;
  let res = null;
  try {
    res = await boardApi('', '/api/others/sync', { method: 'POST', body: JSON.stringify({ skipOwners: prefs.reviewsOff }) });
  } catch (e) {
    // Another process is syncing: not a failure, and what it reads is what the next read shows.
    if (e.status === 409) {
      busyElsewhere = true;
      note('adj others sync', false, 'ほかで同期しています');
    } else others.syncError = e.message;
  } finally {
    others.syncing = false;
  }
  // The button stops saying 「同期中…」 now, whether or not a read is out to carry the answer.
  if (view === 'work') renderOthersList();
  // A notification that cannot be shown does not make a sync that worked a failed one.
  if (res) { try { ringReviewRequests(res); } catch {} }
  // The sync stands when a reader of a merged or closed PR could not be closed; it is tried again at the next one.
  if (res?.closeWarning) note('adj others sync', true, res.closeWarning);
  await refreshOthers(true);
  if (busyElsewhere) setTimeout(() => refreshOthers(true), 2000);
}

/* ── AI 下読み and the code-review hub ── */

/* Ask for a read-through of one PR, or with `mode` 'split' for a split proposal. One request per PR at a time; the answer is read
   back either way, since a refusal (the hub stopped, the PR done) is also something the list now shows. */
async function othersRequestAi(id, mode) {
  if (!multiBoard || others.asking.has(id)) return;
  others.asking.add(id);
  renderOthersList(true);
  prRedraw();
  try {
    const res = await boardApi('', '/api/others/ai', { method: 'POST', body: JSON.stringify(mode ? { id, mode } : { id }) });
    // The request stands; this is what the queue could not do after it.
    if (res?.warning) note('adj review request', true, res.warning);
  } catch (e) {
    note('adj review request', true, e.message);
  } finally {
    others.asking.delete(id);
    prRedraw();
  }
  await refreshOthers(true);
}

/* Close the reader of one PR: its window goes, and the read-through, the drafts and the record stay. One close per PR at a time;
   the answer is read back either way, since a refusal (no reader any more) is also something the list now shows. */
async function othersCloseReader(id) {
  if (!multiBoard || others.closing.has(id)) return;
  others.closing.add(id);
  prRedraw();
  try {
    const res = await boardApi('', '/api/others/reader/close', { method: 'POST', body: JSON.stringify({ id }) });
    note('下読みを閉じる', false, '閉じました');
    // The reader is closed; this is what the queue could not do after a running read gave its place up.
    if (res?.warning) note('下読みを閉じる', true, res.warning);
  } catch (e) {
    note('下読みを閉じる', true, e.message);
  } finally {
    // Not before the records are read again: the button would be on again against the record as it was.
    try {
      await refreshOthers(true);
      // A task's own document says the same, and its panel must not offer the button against the old one.
      if (typeof taskReadRefresh === 'function') await taskReadRefresh(true);
    } finally {
      others.closing.delete(id);
      prRedraw();
    }
  }
}

/* A start, a stop or a move of the code-review hub is out: none of the three is taken on top of another. */
const othersHubBusy = () => !!(others.starting || others.stopping || others.moving);

/* Start the code-review hub in a new window. `starting` stays on until the records are read again (the task's document too, unless
   a read of it is already out), which narrows the time a start button is offered against a hub that is already up. */
async function othersStartHub() {
  if (!multiBoard || othersHubBusy()) return;
  others.starting = true;
  renderOthersList(true);
  prRedraw();
  try {
    const res = await boardApi('', '/api/others/hub/start', { method: 'POST', body: JSON.stringify({}) });
    if (res.started === false) note('adj hub --review', false, 'すでに動いています');
  } catch (e) {
    note('adj hub --review', true, e.message);
  } finally {
    try {
      await refreshOthers(true);
      if (typeof taskReadRefresh === 'function') await taskReadRefresh(true);
    } finally {
      others.starting = false;
      renderOthersList(true);
      prRedraw();
    }
  }
}

/* Ask whether to stop the code-review hub, in the dialog the repositories' hubs use (`openHubStopDialog` in actions.js fills it
   for those). Its `close` listener below stops the hub when it was confirmed. */
function othersOpenHubStop() {
  if (!multiBoard || others.stopping || others.moving) return;
  if (others.starting) return note('hub を止める', true, 'hub を起動しています。起動してから止めてください');
  const text = othersHubStopText(othersHubView(others.doc?.hub, othersRecords()));
  document.getElementById('hub-stop-heading').textContent = 'hub を止める';
  document.getElementById('hub-stop-confirm').textContent = 'hub を止める';
  document.getElementById('hub-stop-icon').textContent = 'stop_circle';
  document.getElementById('hub-stop-submit').className = 'btn-m3-danger';
  fillWarnings('hub-stop-warnings', text.warnings);
  document.getElementById('hub-stop-lead').textContent = text.lead;
  document.getElementById('hub-stop-note').textContent = text.note;
  const dialog = document.getElementById('hub-stop-dialog');
  others.stopAsked = true;
  dialog.returnValue = '';
  dialog.showModal();
}
// The dialog is shared with actions.js's listener, which does nothing unless it was opened for a repository's hub.
document.getElementById('hub-stop-dialog').addEventListener('close', e => {
  if (!others.stopAsked) return;
  others.stopAsked = false;
  if (e.target.returnValue === 'stop') othersStopHub();
});

/* Stop the code-review hub (its pane closes). The records, the read-throughs and the queue stay, and so do the readers that run.
   The records are read again before the button is drawn, since it would be offered against the hub as it was. */
async function othersStopHub() {
  if (!multiBoard || othersHubBusy()) return;
  others.stopping = true;
  renderOthersList(true);
  try {
    const res = await boardApi('', '/api/others/hub/stop', { method: 'POST', body: JSON.stringify({}) });
    note('tmux kill-pane (hub コードレビュー)', false, res.wasRunning ? 'hub を止めました' : 'hub はすでに止まっていました（記録を片付けました）');
  } catch (e) {
    note('tmux kill-pane (hub コードレビュー)', true, e.message);
  } finally {
    try {
      await refreshOthers(true);
      if (typeof taskReadRefresh === 'function') await taskReadRefresh(true);
    } finally {
      others.stopping = false;
      renderOthersList(true);
      prRedraw();
    }
  }
}

/* ── the list ── */

const OTHERS_SYNC_WHY = 'AI 下読みはまだ始められません';

/* A glyph of a state, as the list of tasks draws its own. */
const othersGlyphHtml = rec => {
  const [icon, label, cls] = othersIsReceived(rec) && rec.state === 'requested' ? ['inbox', '受け取った PR', rec.received.waiting ? 'ov-requested' : 'ov-dim'] : othersStateOf(rec);
  return `<span class="material-symbols-outlined wk-glyph ${cls}" role="img" aria-label="${esc(label)}" title="${esc(label)}">${icon}</span>`;
};

function othersRowHtml(rec, isNew, hubView, nowEst, records) {
  const received = othersIsReceived(rec);
  const line = received ? othersReceivedLine(rec, records, nowEst) : othersStateLine(rec, records, nowEst);
  const when_ = received ? '' : othersRequestedLabel(rec, nowEst);
  const author = rec.author ? `@${esc(rec.author)}` : '（削除されたアカウント）';
  const ai = othersAiView(rec, records, nowEst);
  const stage = othersStageOfKind(ai.kind);
  const meta = [
    `<span class="ov-stage ov-stage-${stage}">${OTHERS_STAGE_MARK[stage]}</span>`,
    `#${esc(rec.number)}`,
    author,
    `<span class="add">+${Number(rec.additions) || 0}</span> <span class="del">-${Number(rec.deletions) || 0}</span>`,
    `${Number(rec.changedFiles) || 0} files`,
    `<span class="ov-size" title="変更の大きさ（追加と削除の行数の合計）">${othersSize(rec)}</span>`,
    ...(received ? othersStandingMarks(rec).map(([words, tip]) => `<span class="ov-mark" title="${esc(tip)}">${esc(words)}</span>`) : []),
    when_ ? `<span title="${esc(when(rec.requestedAt))}">${esc(when_)}</span>` : '',
  ].filter(Boolean).map(x => `<span>${x}</span>`).join('');
  // A PR too large to read is offered 「分割案」 where it would be offered 「AI 下読み」, and 「AI 下読み」 is not offered on its row.
  const oor = OTHERS_LIVE.includes(rec.state) ? othersOutOfReview(rec) : null;
  const asking = others.asking.has(rec.id);
  // Disabled for good while a read cannot be asked for (the hub is down, or no reader can be opened), with why as the title; while a request is out it only ignores the click.
  const askAttrs = `${hubView.canRead ? '' : ` disabled title="${esc(hubView.why || OTHERS_SYNC_WHY)}"`}${asking ? ' aria-disabled="true"' : ''}`;
  // What a button asks for follows whether the PR is out of review now (`othersAiView` words it so), not what was asked before.
  // The actions are described once: drawn for real beside the row button (a button cannot hold buttons) and again, invisible, at the end of the state line, which reserves their room there.
  const acts = [];
  if (ai.action) {
    const [name, icon, label] = oor ? ['split', 'call_split', '分割案'] : ['ai', 'menu_book', ai.action];
    acts.push({ cls: 'ov-act', attrs: ` data-ov-${name}="${esc(rec.id)}"${askAttrs}`, html: `<span class="material-symbols-outlined" aria-hidden="true">${icon}</span>${esc(asking ? '依頼中…' : label)}` });
  }
  if (isNew) acts.push({ cls: 'wk-act', attrs: ` data-ov-read="${esc(rec.id)}" aria-label="既読にする" title="既読にする"`, html: '<span class="material-symbols-outlined" aria-hidden="true">done</span>' });
  const realActs = acts.map(a => `<button type="button" class="${a.cls}"${a.attrs}>${a.html}</button>`).join('');
  const ghostActs = acts.length ? `<span class="ov-acts-ghost" aria-hidden="true">${acts.map(a => `<span class="${a.cls}">${a.html}</span>`).join('')}</span>` : '';
  const stateLine = line.text || acts.length
    ? `<span class="wk-line ov-line${line.cls ? ` ${line.cls}` : ''}${line.text ? '' : ' ov-line-bare'}">${esc(line.text)}${ghostActs}</span>` : '';
  const dim = othersStateOf(rec)[2] === 'ov-dim' ? ' dim' : '';
  const selected = nav.task === PR_REF + rec.id;
  return `<div class="wk-band-row ov-row-wrap" data-ov-cell="${esc(rec.id)}">
    <button type="button" class="wk-row ov-row${dim}${isNew ? ' new' : ''}${selected ? ' selected' : ''}" data-ov="${esc(rec.id)}"${selected ? ' aria-current="true"' : ''} title="開く">
      ${othersGlyphHtml(rec)}<span class="wk-main">
        <span class="wk-title">${isNew ? '<span class="ov-new">新着</span>' : ''}${rec.requested ? '<span class="ov-req">依頼</span>' : ''}${received && rec.received.waiting ? '<span class="ov-new">未確認</span>' : ''}${esc(rec.title)}</span>
        <span class="wk-meta">${meta}</span>
        ${oor ? `<span class="wk-line ov-oor-line">${esc(othersOutOfReviewLine(oor))}</span>
        ` : ''}${stateLine}
      </span></button>${realActs ? `<span class="wk-acts ov-acts">${realActs}</span>` : ''}
  </div>`;
}

/* The code-review hub's row. Not a button: it opens nothing here; its own button starts it when it is stopped and can be started, and
   stops it (after asking) when it runs and can be stopped. */
function othersHubHtml(hubView) {
  const stopped = hubView.state === 'stopped';
  const startStop = hubView.startable
    ? `<button type="button" class="ov-act" data-ov-hub-start${othersHubBusy() ? ' aria-disabled="true"' : ''}>${others.starting ? '起動中…' : 'hub を起動'}</button>`
    : hubView.stoppable
      ? `<button type="button" class="ov-act" data-ov-hub-stop${othersHubBusy() ? ' aria-disabled="true"' : ''}>${others.stopping ? '止めています…' : 'hub を止める'}</button>` : '';
  const move = hubView.canMove
    ? `<button type="button" class="ov-act" data-ov-hub-move title="別のエージェントに引き継ぐ…" aria-label="hub を別のエージェントに引き継ぐ"${othersHubBusy() ? ' aria-disabled="true"' : ''}>${others.moving ? '引き継ぎ中…' : '引き継ぐ…'}</button>` : '';
  const hubActHtml = startStop || move ? `<span class="wk-acts">${move}${startStop}</span>` : '';
  return `<div class="wk-row ov-hub${stopped ? ' dim' : ''}" data-ov-hub>
    <span class="material-symbols-outlined wk-glyph ${stopped ? 'ov-dim' : 'ov-ready'}" aria-hidden="true">smart_toy</span><span class="wk-main">
      <span class="wk-title"><span class="wk-tag">hub</span>コードレビュー</span>${personaHtml(hubView.persona, TOKEN) ? `<span class="wk-agent">${personaHtml(hubView.persona, TOKEN)}</span>` : ''}
      <span class="wk-meta"><span>AI 下読み ${hubView.running} / ${hubView.max}${hubView.queued ? ` · 順番待ち ${hubView.queued}` : ''}</span><span>${esc(stopped ? '止まっています' : hubView.state === 'running' ? '動いています' : hubView.state)}</span></span>
      ${hubView.why ? `<span class="wk-line">${esc(hubView.why)}</span>` : ''}
    </span>${hubActHtml}
  </div>`;
}

/* The sync button: its words are the time of the last sync; while one is out it says so and does nothing (aria-disabled, so the
   keyboard stays where it is). It is highlighted when the last sync is old. */
function othersSyncButtonHtml(lastSync, nowEst, stale, label = '', lite = false) {
  const at = stampSecs(lastSync?.at);
  const words = others.syncing ? '同期中…' : label || othersSyncWords(lastSync, nowEst, false);
  const tip = at == null ? '' : `最後の同期: ${when(lastSync.at)}${stale ? '（30 分以上たっています）' : ''}`;
  return `<button type="button" class="ov-sync-btn${stale ? ' stale' : ''}${lite ? ' lite' : ''}" data-ov-sync${others.syncing ? ' aria-disabled="true"' : ''}${tip ? ` title="${esc(tip)}"` : ''}><span class="material-symbols-outlined" aria-hidden="true">sync</span>${esc(words)}</button>`;
}

/* What the last sync could not do, one line each. `skipped` is that it left the selected organisation out. */
function othersNotes(lastSync, skipped = false) {
  const out = [];
  const failedAfter = lastSync?.error && lastSync.errorAt && (!lastSync.at || lastSync.errorAt > lastSync.at) ? lastSync.error : null;
  const why = others.syncError || failedAfter;
  if (why) out.push({ alert: true, text: `前回の同期に失敗しました: ${why}` });
  if (lastSync?.complete === false) {
    const n = (lastSync.failed || []).length;
    out.push({ text: n ? `${n} 件を読めませんでした` : '一部を読めませんでした' });
  }
  if (lastSync?.truncated) out.push({ text: '100 件を超えたため一部だけです' });
  if (skipped) out.push({ text: '前回の同期はこの組織を対象にしていません。「同期」を押すと、この組織の依頼も読み込みます' });
  return out;
}

function othersListHtml() {
  const hidden = othersHiddenBy();
  if (hidden !== undefined) return othersHiddenFor(hidden);
  const doc = others.doc;
  if (!doc) return `<div class="wk-empty">${esc(others.error ? `読み込めませんでした: ${others.error}` : '読み込み中…')}</div>`;
  const nowEst = othersNowEst();
  // `all` is the whole queue (the hub and the queue place are about it); `records` are the selected organisation's, what the list covers.
  const all = doc.records || [];
  const records = othersAsked(othersInOrg());
  const lastSync = doc.lastSync;
  const skipped = othersSkipped(lastSync, currentOrg());
  const stale = othersStale(lastSync, nowEst);
  const hideDone = othersHidesDone(prefs.othersHideDone);
  const shown = othersShown(records, hideDone);
  const repo = othersEffectiveRepo(shown, prefs.othersRepo);
  const stage = othersEffectiveStage(prefs.othersStage);
  const marks = othersMarks();
  const hubView = othersHubView(doc.hub, all);
  // What a watch received is apart from what the person was asked for: no chip narrows it, and no sync is needed for it.
  const received = othersReceivedRows(othersInOrg());
  const receivedHtml = received.length ? `<section class="wk-group" aria-label="受け取った PR">
      <div class="wk-head repo"><span class="wk-head-main"><span class="wk-head-name">受け取った PR</span></span><span class="wk-count">${received.length}</span></div>
      <div class="wk-body">${received.map(r => othersRowHtml(r, false, hubView, nowEst, all)).join('')}</div>
    </section>` : '';
  if (!othersOn(prefs, currentOrg())) return `${othersHubHtml(hubView)}${others.error ? '<div class="wk-notice" role="alert">最新の状態を読めませんでした（表示は前回のものです）</div>' : ''}${receivedHtml}`;
  const never = !lastSync?.at;

  const chips = records.length ? [{ key: '', label: 'すべて' }, ...othersRepoChips(shown)] : [];
  const chipsHtml = chips.length
    ? `<div class="ov-chips" role="group" aria-label="リポジトリで絞り込む">${chips.map(c => `<button type="button" class="ov-chip" data-ov-repo="${esc(c.key)}" aria-pressed="${c.key === repo}">${esc(c.label)}</button>`).join('')}</div>` : '';
  const stageChips = records.length ? othersStageChips(shown, repo, nowEst) : [];
  const stageChipsHtml = stageChips.length
    ? `<div class="ov-chips" role="group" aria-label="AI 下読みで絞り込む">${stageChips.map(c => `<button type="button" class="ov-chip" data-ov-stage="${esc(c.key)}" aria-pressed="${c.key === stage}">${esc(c.label)} <span class="ov-chip-count">${c.count}</span></button>`).join('')}</div>` : '';
  // The toggle stays while everything is hidden, since it is what brings the rows back.
  const doneToggleHtml = records.length
    ? `<button type="button" class="ov-chip" data-ov-done aria-pressed="${hideDone}" title="マージ・クローズ・取り下げ・承認で終わった PR を隠します">終わったものを除く</button>` : '';
  const alerts = [
    ...(others.error ? [{ alert: true, text: '最新の状態を読めませんでした（表示は前回のものです）' }] : []),
    ...othersNotes(lastSync, skipped),
  ].map(n => n.alert ? `<div class="wk-notice" role="alert">${esc(n.text)}</div>` : `<div class="ov-note">${esc(n.text)}</div>`).join('');

  let body;
  if (never && !records.length) {
    body = `<div class="wk-empty">あなたにレビューを頼んでいる PR は、同期すると読み込みます<br>${othersSyncButtonHtml(lastSync, nowEst, false, 'いま同期する', true)}</div>`;
  } else if (!records.length) {
    // A sync that did not look cannot say there are none: the note above says why.
    body = skipped ? '' : '<div class="wk-empty">あなたにレビューを頼んでいる PR はありません</div>';
  } else {
    const groups = othersGroups(shown, repo, stage, nowEst);
    if (!groups.length) {
      // Counted over all the records with the repository that applies above, so the number is of what the toggle would bring back.
      const hiddenN = hideDone ? othersGroups(records, repo, stage, nowEst).reduce((n, g) => n + g.rows.length, 0) : 0;
      const showBtn = '<button type="button" class="ov-sync-btn lite" data-ov-done><span class="material-symbols-outlined" aria-hidden="true">visibility</span>終わったものも表示</button>';
      const label = stage ? stageChips.find(c => c.key === stage)?.label || '' : '';
      const text = stage ? `「${label}」の PR はありません` : skipped ? '読み込んだ PR に、終わっていないものはありません' : '終わっていない PR はありません';
      body = `<div class="wk-empty">${esc(text)}${hiddenN > 0 ? `。終わった PR ${hiddenN} 件を隠しています<br>${showBtn}` : ''}</div>`;
    } else body = groups.map(g => `<section class="wk-group" aria-label="${esc(g.label)}">
      <div class="wk-head repo"><span class="wk-head-main"><span class="wk-head-name">${esc(g.label)}${g.unregistered ? ' <span class="ov-unreg" title="adj に登録していないリポジトリです（同じオーナーなので依頼だけ出ます）">未登録</span>' : ''}</span></span><span class="wk-count">${g.rows.length}</span></div>
      <div class="wk-body">${g.rows.map(r => othersRowHtml(r, othersSeenClass(r, marks[r.id] || {}) === 'new', hubView, nowEst, all)).join('')}</div>
    </section>`).join('');
  }
  // Every new row counts, the ones the repository and AI 下読み chips hide too (as 「タスク」 marks every new entry whatever is folded).
  const readAllHtml = othersNewIds(records, marks).length ? workReadAllButtonHtml('data-ov-read-all') : '';
  return `${othersHubHtml(hubView)}${receivedHtml}<div class="ov-sync-row">${othersSyncButtonHtml(lastSync, nowEst, stale)}${chipsHtml}${stageChipsHtml}${doneToggleHtml}${readAllHtml}</div>${alerts}${body}`;
}

/* How to find again what has the keyboard focus after a redraw: the control by its own data, else (a button that has gone, as
   既読 does once pressed) the row it was on. */
function othersHeldSel(el) {
  const d = el?.dataset || {};
  const q = (name, v) => `[data-${name}="${CSS.escape(v)}"]`;
  const rowOf = id => q('ov', id);
  if (d.ov != null) return [rowOf(d.ov)];
  if (d.ovRead != null) return [q('ov-read', d.ovRead), rowOf(d.ovRead)];
  if (d.ovAi != null) return [q('ov-ai', d.ovAi), rowOf(d.ovAi)];
  if (d.ovHubStart != null) return ['[data-ov-hub-start]', '[data-ov-hub-stop]', '[data-ov-hub]'];
  if (d.ovHubStop != null) return ['[data-ov-hub-stop]', '[data-ov-hub-start]', '[data-ov-hub]'];
  if (d.ovHubMove != null) return ['[data-ov-hub-move]', '[data-ov-hub-stop]', '[data-ov-hub-start]', '[data-ov-hub]'];
  if (d.ovSplit != null) return [q('ov-split', d.ovSplit), rowOf(d.ovSplit)];
  if (d.ovRepo != null) return [q('ov-repo', d.ovRepo)];
  if (d.ovStage != null) return [q('ov-stage', d.ovStage)];
  if (d.ovDone != null) return ['[data-ov-done]'];
  if (d.ovReadAll != null) return ['[data-ov-read-all]', '.ov-sync-row [data-ov-sync]', '[data-ov-sync]'];
  if (d.ovSync != null) return ['.ov-sync-row [data-ov-sync]', '[data-ov-sync]'];
  return [];
}

function renderOthersList(force = false) {
  const root = wk('ov-groups');
  if (!root || nav.list !== 'review') return;
  const sig = JSON.stringify([prefs.useReviews, prefs.reviewsOff, others.doc ? othersSig(others.doc, othersNowEst()) : null, prefs.othersRepo, prefs.othersStage, prefs.othersHideDone, othersMarks(), others.error, others.syncing, others.syncError, [...others.asking], [...others.closing], others.starting, others.stopping, others.moving, nav.task, currentOrg()]);
  if (!force && sig === others.sig) return;
  others.sig = sig;
  const scroll = root.closest('.wk-list-scroll');
  const top = scroll.scrollTop;
  const at = document.activeElement;
  const held = root.contains(at) ? othersHeldSel(at) : [];
  root.innerHTML = othersListHtml();
  scroll.scrollTop = top;
  for (const sel of held) {
    const el = root.querySelector(sel);
    if (el) { el.focus({ preventScroll: true }); break; }
  }
}

wk('ov-groups').addEventListener('click', e => {
  let b;
  if ((b = e.target.closest('[data-ov-sync]'))) return syncOthers();
  if ((b = e.target.closest('[data-ov-repo]'))) {
    prefs.othersRepo = b.dataset.ovRepo;
    savePrefs();
    return renderOthersList();
  }
  if ((b = e.target.closest('[data-ov-stage]'))) {
    prefs.othersStage = othersEffectiveStage(b.dataset.ovStage);
    savePrefs();
    return renderOthersList();
  }
  if (e.target.closest('[data-ov-done]')) {
    prefs.othersHideDone = !othersHidesDone(prefs.othersHideDone);
    savePrefs();
    return renderOthersList();
  }
  if (e.target.closest('[data-ov-read-all]')) {
    if (!others.doc) return;
    const patches = othersReadAllPatches(othersAsked(othersInOrg()), othersMarks(), others.doc.now);
    if (patches.length) othersWriteMarks(patches);
    return;
  }
  if ((b = e.target.closest('[data-ov-read]'))) {
    if (others.doc) othersWriteMarks([[b.dataset.ovRead, { read: others.doc.now }]]);
    return;
  }
  // A button that is disabled, or only marked so while its request is out, does nothing.
  if ((b = e.target.closest('[data-ov-ai]'))) {
    if (b.disabled || b.getAttribute('aria-disabled') === 'true') return;
    return othersRequestAi(b.dataset.ovAi);
  }
  if ((b = e.target.closest('[data-ov-hub-start]'))) {
    if (b.getAttribute('aria-disabled') === 'true') return;
    return othersStartHub();
  }
  if ((b = e.target.closest('[data-ov-hub-move]'))) {
    if (b.getAttribute('aria-disabled') === 'true') return;
    return openReviewHubMoveDialog();
  }
  if ((b = e.target.closest('[data-ov-split]'))) {
    if (b.disabled || b.getAttribute('aria-disabled') === 'true') return;
    return othersRequestAi(b.dataset.ovSplit, 'split');
  }
  if ((b = e.target.closest('[data-ov-hub-stop]'))) {
    if (b.getAttribute('aria-disabled') === 'true') return;
    return othersOpenHubStop();
  }
  // The hub's row opens nothing.
  if (e.target.closest('[data-ov-hub]')) return;
  if ((b = e.target.closest('.ov-row[data-ov]'))) {
    const rec = othersById(b.dataset.ov);
    if (rec) othersSelect(rec);
  }
});
