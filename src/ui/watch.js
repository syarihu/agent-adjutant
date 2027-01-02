/* ── 見張り: the watches of the repositories, and the board of the work each picked up ───────────────────────────────────────────
   One screen of the board view (`view === 'board'`, `nav.view === 'watch'`, `body.view-watch`): the list column holds the watches
   (GET /api/watches, resident), the main area is the board of the watch chosen. The board is the watch's own (`nav.board` is its
   slug), so its tasks, the card's sidebar, the detail and the questions work as they do on 工程; this file adds what the board has
   not: the head with where the watch stands, the strip with its condition and query, the issues that are no task (waiting ones in
   着手前, left ones in 見送り) and the panel of a left one. The words and the stages are watch-model.js's; the dialog is
   watch-dialog.js's. */

const watchUi = {
  rows: [],          // /api/watches: every watch of every repository hub
  rowsJson: '',
  errors: [],        // the boards whose watches could not be read
  loaded: false,
  detail: null,      // the chosen watch with its issues
  detailJson: '',
  last: null,        // { slug, repo }: `repo` is the watch's key here and below (watch-model.js `watchKey`); the watch 「見張り」 opens on next
  item: null,        // { extra, number }: the left issue whose panel is open
  failedOnce: false,
  acting: new Set(), // slug|repo of a start or stop in flight
  missing: 0,        // how many reads in a row did not hold the watch chosen (it was removed, from here or from another page)
  missingFor: '',    // the slug|repo that count is of: choosing another watch starts it over
  seq: 0,            // numbers the refreshes as they start
  committed: 0,      // the number of the last one taken in
};

const watchOn = () => view === 'board' && nav.view === 'watch';
const watchRowOf = (slug, repo) => watchUi.rows.find(r => r.slug === slug && watchKeyOf(r) === repo) || null;
const watchChosen = () => (nav.board && nav.board !== 'all' && nav.watch) ? { slug: nav.board, repo: nav.watch } : null;
/* The chosen watch as the page knows it: the list's row, with what the watch's own document adds (its issues). */
function watchSelected() {
  const at = watchChosen();
  if (!at) return null;
  const row = watchRowOf(at.slug, at.repo);
  const d = watchUi.detail;
  return d && d.slug === at.slug && watchKeyOf(d) === at.repo ? { ...row, ...d } : row;
}
const watchScope = () => {
  const d = watchSelected();
  return watchScopeOf(d?.items ? d : { role: d?.role, items: {} }, AGENT_COLUMNS);
};

/* 「見張り」 in the rail: the watch looked at last, else the list with none chosen. */
function watchOpen() {
  // Watches are the resident server's: a board served alone has none.
  if (!multiBoard) return;
  if (watchOn() && !watchChosen()) return;
  const last = watchUi.last && watchRowOf(watchUi.last.slug, watchUi.last.repo) ? watchUi.last : null;
  go({ board: last?.slug || 'all', view: 'watch', watch: last?.repo || null, task: null, pane: 'detail' });
}

/* The count of reads that missed the chosen watch belongs to the choice it was made under: any change of it starts over. */
const watchMissingReset = () => { watchUi.missing = 0; watchUi.missingFor = ''; };

function watchSelect(slug, repo) {
  watchMissingReset();
  watchUi.last = { slug, repo };
  watchItemClose();
  go({ board: slug, view: 'watch', watch: repo, task: null, pane: 'detail' });
}

/* The screen was drawn for the address: what is shown is redrawn and the polls are asked now. */
function watchSync() {
  watchMissingReset();
  const at = watchChosen();
  if (at) watchUi.last = at;
  if (!(watchUi.detail && at && watchUi.detail.slug === at.slug && watchKeyOf(watchUi.detail) === at.repo)) { watchUi.detail = null; watchUi.detailJson = ''; }
  if (!boardSideOn()) watchItemSync(); else watchItemClose();
  watchRenderList();
  render();
  watchPoll(true);
}

/* ── reading ── */
let watchPolling = null;
async function watchPoll(force = false) {
  if (!watchOn() || !multiBoard) return;
  if (watchPolling && !force) return;
  const epoch = navEpoch;
  const at = watchChosen();
  const mine = ++watchUi.seq;
  const run = (async () => {
    try {
      const doc = await boardApi('', '/api/watches');
      if (epoch !== navEpoch || !watchSeqAccept(watchUi.committed, mine)) return;
      watchUi.committed = mine;
      const rows = Array.isArray(doc.watches) ? doc.watches : [];
      const json = JSON.stringify([rows, doc.errors || []]);
      let changed = json !== watchUi.rowsJson;
      watchUi.rows = rows;
      watchUi.errors = doc.errors || [];
      watchUi.loaded = true;
      // The watch chosen is gone from the list (removed on another page, or by `adj watch remove`): the selection goes with it. Two
      // reads in a row, so a watch that was added a moment ago and is not in a read that began before is not taken for gone; and not
      // while the board's own watches could not be read, which is not the same as none.
      const missingKey = at ? `${at.slug}|${at.repo}` : '';
      if (watchUi.missingFor !== missingKey) { watchUi.missingFor = missingKey; watchUi.missing = 0; }
      // A read that began under another choice says nothing of this one.
      const now = watchChosen();
      const same = at && now && now.slug === at.slug && now.repo === at.repo;
      const gone = same && !watchRowOf(at.slug, at.repo) && !watchErrorHides(doc.errors, at);
      watchUi.missing = gone ? watchUi.missing + 1 : 0;
      if (gone && watchUi.missing >= 2) {
        watchUi.missing = 0;
        watchForget(at.slug, at.repo);
        watchRenderList();
        return;
      }
      if (at) {
        let d = null;
        try { d = await boardApi(`/b/${at.slug}`, watchPathOf(at.repo)); } catch (e) { if (e.status !== 400 && e.status !== 404) throw e; }
        if (epoch !== navEpoch || !watchOn() || nav.board !== at.slug || nav.watch !== at.repo || !watchSeqAccept(watchUi.committed, mine)) return;
        const dj = JSON.stringify(d);
        if (dj !== watchUi.detailJson) { watchUi.detail = d; watchUi.detailJson = dj; changed = true; }
      }
      // Taken as seen only when both reads have: a detail read that failed leaves the list to be drawn by the next poll.
      watchUi.rowsJson = json;
      watchUi.failedOnce = false;
      if (changed || force) { watchRenderList(); if (watchOn()) render(); watchDialogFollow(); }
    } catch (e) {
      if (epoch !== navEpoch) return;
      if (!watchUi.failedOnce) { watchUi.failedOnce = true; note('見張りを取得できませんでした', true, e.message); }
    }
  })();
  watchPolling = run;
  await run;
  if (watchPolling === run) watchPolling = null;
}
// The watch list rings nothing, so skip polling while the page is hidden; the next tick after it is shown reads again.
setInterval(() => { if (!document.hidden && watchOn()) watchPoll(); }, 10000);

/* ── the list column ── */
function watchRowHtml(r, shared) {
  const [label, cls] = watchStatusOf(r);
  const vis = watchVisOf(r);
  const current = nav.board === r.slug && nav.watch === watchKeyOf(r);
  const visHtml = vis ? `<span class="watch-vis"><span class="material-symbols-outlined" aria-hidden="true">${vis === 'public' ? 'public' : 'lock'}</span>${vis}</span>` : '';
  return `<button type="button" class="todo-row watch-row${r.state === 'stopped' ? ' stopped' : ''}" data-watch-slug="${esc(r.slug)}" data-watch-repo="${esc(watchKeyOf(r))}" aria-current="${current}">
    <span class="watch-row-top"><span class="todo-title">${esc(r.repo)}</span><span class="m3-pill ${cls}">${esc(label)}</span></span>
    ${watchIsPrs(r) ? `<span class="watch-vis"><span class="material-symbols-outlined" aria-hidden="true">inbox</span>${WATCH_ROLES.prs.label}</span>` : ''}
    ${shared.has(r.repo) && r.hubRepo ? `<span class="watch-vis">${esc(`· ${r.hubRepo}`)}</span>` : ''}
    <span class="todo-ask watch-ask">${esc(r.condition)}</span>
    <span class="watch-counts">${visHtml}<span>${esc(watchCountsLine(r.counts, r.role))}</span></span>
  </button>`;
}

let watchRowsHtml = '';
function watchRenderList() {
  const box = document.getElementById('watch-rows');
  const count = document.getElementById('watch-count');
  if (!box) return;
  if (count) count.textContent = String(watchRowsIn(watchUi.rows, currentOrg()).length);
  const org = currentOrg();
  const nwoOfSlug = slug => boards.find(b => b.slug === slug)?.nwo || '';
  const rows = watchRowsIn(watchUi.rows, org);
  const errors = watchErrorsIn(watchUi.errors, org, nwoOfSlug).map(e => `<p class="todo-hint err">${esc([e.slug, e.repo].filter(Boolean).join(' '))}: ${esc(e.error)}</p>`).join('');
  const empty = watchUi.loaded && !watchRowsIn(watchUi.rows, currentOrg()).length ? '<p class="todo-hint">まだ見張りがありません。「見張りを追加」から作ります</p>' : '';
  const shared = watchSharedRepos(rows.map(r => ({ repo: r.repo, hub: r.hubRepo })));
  const html = errors + empty + rows.map(r => watchRowHtml(r, shared)).join('');
  if (html === watchRowsHtml) return;
  watchRowsHtml = html;
  box.innerHTML = html;
}

document.getElementById('watch-rows')?.addEventListener('click', e => {
  const row = e.target.closest('[data-watch-repo]');
  if (row) watchSelect(row.dataset.watchSlug, row.dataset.watchRepo);
});

/* ── the head, the warnings and the strip over the board ── */
const iconHtml = (name, size) => `<span class="material-symbols-outlined" aria-hidden="true"${size ? ` style="font-size:${size}px"` : ''}>${name}</span>`;

/* Draws what 「見張り」 puts in the board's head and above its stages, or puts the board's back. True while the screen is 「見張り」,
   which then has the head, and the caller (renderBoardHead) leaves it alone. */
function watchRenderChrome() {
  const on = watchOn();
  const $ = id => document.getElementById(id);
  const status = $('watch-status'), acts = $('watch-acts'), banners = $('watch-banners'), info = $('watch-info'), empty = $('watch-empty'), boardsEl = $('boards');
  const tools = document.querySelector('#board-head .board-head-tools');
  if (!on) {
    for (const el of [status, acts, banners, info, empty]) if (el) el.hidden = true;
    if (boardsEl) boardsEl.style.display = '';
    if (tools) tools.hidden = false;
    return false;
  }
  const w = watchSelected();
  const title = $('board-title');
  const hubBtn = $('board-hub');
  if (hubBtn) hubBtn.hidden = true;
  if (!w) {
    title.innerHTML = '<strong class="board-head-name">見張り</strong>';
    for (const el of [status, acts, banners, info]) if (el) el.hidden = true;
    if (tools) tools.hidden = true;
    if (boardsEl) boardsEl.style.display = 'none';
    empty.hidden = false;
    // A chosen watch that the list does not (yet) hold is waited for, not called empty.
    const waiting = watchChosen() && !watchUi.loaded;
    empty.innerHTML = waiting ? '<div>読み込んでいます…</div>'
      : watchChosen() ? `${iconHtml('visibility')}<div>この見張りは見つかりません</div>`
        : `${iconHtml('visibility')}<div>見張りを選ぶと、拾った仕事がここに出ます</div>`;
    return true;
  }
  empty.hidden = true;
  if (boardsEl) boardsEl.style.display = '';
  if (tools) tools.hidden = false;
  title.innerHTML = `<strong class="board-head-name">${esc(w.repo)}</strong><span class="board-head-sub">${esc([watchIsPrs(w) ? WATCH_ROLES.prs.label : '', watchHeadSub(w, Date.now() / 1000)].filter(Boolean).join(' · '))}</span>`;
  const [label, cls] = watchStatusOf(w);
  status.hidden = false;
  status.className = `m3-pill ${cls}`;
  status.textContent = label;
  acts.hidden = false;
  const running = w.state === 'running';
  const canStart = !running && !!w.query;
  const busy = watchUi.acting.has(`${w.slug}|${watchKeyOf(w)}`);
  acts.innerHTML = `<button type="button" class="m3-icon-button" data-watch-act="edit">${iconHtml('edit', 14)}<span>編集</span></button>`
    + `<button type="button" class="m3-icon-button" data-watch-act="remove"${busy ? ' disabled' : ''}>${iconHtml('delete', 14)}<span>削除</span></button>`
    + (running
      ? `<button type="button" class="btn-m3-tonal" data-watch-act="stop"${busy ? ' disabled' : ''}>${iconHtml('stop')}<span>停止</span></button>`
      : `<button type="button" class="btn-m3-primary" data-watch-act="start"${canStart && !busy ? '' : busy ? ' disabled' : ' disabled title="検索条件を確認すると押せる"'}>${iconHtml('play_arrow')}<span>開始</span></button>`);
  const lines = [];
  if (w.state === 'pending') {
    lines.push(`<div class="banner-warn" role="status">${iconHtml('warning')}<span>${w.proposedQuery ? 'hub が作った検索条件の確認が終わっていないので、まだ開始できません。内容を見て「この検索条件で確認した」を付けてください。' : 'hub が検索条件を作るのを待っています。できたら、内容を見て確認してください。'}</span><button type="button" class="btn-m3-text" data-watch-act="edit">確認する</button></div>`);
  }
  for (const why of w.errors || []) lines.push(`<div class="banner-warn" role="status">${iconHtml('error')}<span>${esc(why)}</span></div>`);
  if (w.poll?.error) lines.push(`<div class="banner-warn" role="status">${iconHtml('error')}<span>前回の確認に失敗しました: ${esc(w.poll.error)}</span></div>`);
  banners.hidden = !lines.length;
  banners.innerHTML = lines.join('');
  const query = w.query ? `<code class="eg-code">${esc(w.query)}</code>`
    : w.proposedQuery ? `<code class="eg-code">${esc(w.proposedQuery)}</code> <span class="tp-muted">未確認</span>`
      : '<span class="tp-muted">まだありません</span>';
  const write = watchWriteCheckView(w);
  info.hidden = false;
  info.innerHTML = `<div class="watch-info-main"><span class="tp-sec-title">${WATCH_FORM_WORDS[watchIsPrs(w) ? 'prs' : 'issues'].condition}</span><div class="watch-inst">${esc(w.condition)}</div></div>
    <div class="watch-info-main"><span class="tp-sec-title">hub が作った検索条件</span><div>${query}</div></div>
    <div class="watch-kv"><div class="tp-kv"><span>書き込み権限チェック</span><b>${write.on ? 'オン' : 'オフ'}${esc(write.note)}</b></div>
    ${watchIsPrs(w) ? `<div class="tp-kv"><span>受け取ったあと</span><b>${w.startWorker ? 'worker を立ち上げる' : '見せるだけ'}</b></div>` : `<div class="tp-kv"><span>作業が終わったらドラフトを外す</span><b>${w.readyWhenDone ? 'オン' : 'オフ'}</b></div>
    <div class="tp-kv"><span>ドラフト PR 後の自動片付け</span><b>${w.cleanupAfterDraft ? 'オン' : 'オフ'}</b></div>`}
    <div class="tp-kv"><span>検索条件の確認</span><b>${w.query ? '確認済み' : '未確認'}</b></div></div>`;
  return true;
}

/* The head's buttons and the banner's. */
document.addEventListener('click', async e => {
  const b = e.target.closest('[data-watch-act]');
  if (!b || !watchOn()) return;
  const w = watchSelected();
  if (b.dataset.watchAct === 'item-close') return watchItemClose();
  if (!w) return;
  if (b.dataset.watchAct === 'edit') return openWatchDialog(w);
  if (b.disabled) return;
  if (b.dataset.watchAct === 'remove') return openWatchRemoveDialog(w);
  const act = b.dataset.watchAct;
  if (act !== 'start' && act !== 'stop') return;
  // One start or stop of a watch at a time: the renderer dims the buttons while it is in flight, and a second press is refused here too.
  const at = watchKeyOf(w);
  const key = `${w.slug}|${at}`;
  if (watchUi.acting.has(key)) return;
  watchUi.acting.add(key);
  b.disabled = true;
  try {
    await boardApi(`/b/${w.slug}`, watchPathOf(at), { method: 'POST', body: JSON.stringify(watchBodyOf(at, { action: act })) });
    note(`adj watch ${act} ${watchCliOf(at)}`, false, act === 'start' ? '見張りを始めました' : '見張りを止めました');
  } catch (err) {
    note(`adj watch ${act} ${watchCliOf(at)} → ${err.message}`, true);
  } finally {
    watchUi.acting.delete(key);
    // The buttons come back now, even when the refresh below fails or finds nothing changed.
    watchRenderChrome();
  }
  await watchPoll(true);
});

/* ── the issues that are no task: a card or a row ── */
const watchItemIsPr = x => /\/pull\/\d+$/.test(x?.url || '');
const watchItemLink = x => (watchItemIsPr(x) ? '' : ghChipPartsOf({ issueUrl: x.url }).issue) || (httpUrl(x.url) && watchItemIsPr(x) ? `<a class="card-task-id" href="${esc(httpUrl(x.url))}" target="_blank" rel="noopener noreferrer" title="GitHub で開く（新しいタブ）">#${esc(x.number)}</a>` : '') || `<span class="card-task-id">#${esc(x.number)}</span>`;
const watchItemTitle = x => x.title || `${watchItemIsPr(x) ? 'PR' : 'Issue'} #${x.number}`;
const watchItemKey = x => `${x.extra}:${x.number}`;
const watchItemOpenNow = x => watchUi.item && watchItemKey(x) === `${watchUi.item.extra}:${watchUi.item.number}`;
/* What the pill of such an item says: [label, tone, icon]. */
const watchItemPill = x => (x.extra === 'skipped' ? watchReasonOf(x) : x.extra === 'received' ? ['レビューで開く', 'pill-blue', 'rate_review']
  : watchItemIsPr(x) && x.state === 'taken' ? ['受け取り待ち', 'pill-blue', 'hourglass_top'] : [...watchWaitingOf(x), x.state === 'taken' || x.state === 'starting' ? 'hourglass_top' : 'help']);
/* Whether pressing it does something: a left one opens its panel, a received pull request the reading screen. */
const watchItemPresses = x => x.extra === 'skipped' || x.extra === 'received';
/* What a received pull request says of its worker, when the watch starts one on each. */
const watchWorkerText = x => (x.extra !== 'received' ? '' : x.worker?.state === 'started' ? 'worker を立ち上げ済み' : othersWorkerStartText(x.worker));
const watchWhen = x => (x.extra === 'received' ? `${ago(x.at)}に受け取り` : x.extra === 'skipped' ? `${ago(x.at)}に判定` : `${ago(x.at)}に確認`);

function watchItemCard(x) {
  const el = document.createElement('div');
  const skipped = x.extra === 'skipped';
  const [label, cls, icon] = watchItemPill(x);
  el.className = `card watch-item${watchItemOpenNow(x) ? ' selected' : ''}`;
  el.dataset.watchItem = watchItemKey(x);
  el.innerHTML = `<div class="card-header-row"><span class="card-gh-chips">${watchItemLink(x)}</span><span class="m3-pill ${cls}">${iconHtml(icon, 12)}<span>${esc(label)}</span></span></div>
    <div class="title${x.title ? '' : ' watch-item-muted'}">${esc(watchItemTitle(x))}</div>
    ${watchWorkerText(x) ? `<div class="card-worker-status">${iconHtml('terminal', 14)}<span>${esc(watchWorkerText(x))}</span></div>` : ''}
    ${skipped && watchJudgeText(x) ? `<div class="card-worker-status judge">${iconHtml('info', 14)}<span>${esc(watchJudgeText(x))}</span></div>` : ''}
    <div class="card-footer-row"><div class="card-meta-slug">${esc(watchWhen(x))}</div></div>`;
  if (watchItemPresses(x)) {
    el.setAttribute('role', 'button');
    el.tabIndex = 0;
  }
  return el;
}

/* The row of such an issue, in the cells of the list (LIST_COLS). */
function watchItemRow(x) {
  const el = document.createElement('div');
  const skipped = x.extra === 'skipped';
  const [label, cls, icon] = watchItemPill(x);
  el.className = `list-row${watchItemOpenNow(x) ? ' selected' : ''}`;
  el.dataset.watchItem = watchItemKey(x);
  const judge = skipped ? watchJudgeText(x) : watchWorkerText(x);
  el.innerHTML = `<span data-lc="wait"><span class="list-dur">${esc(watchWhen(x))}</span></span><span data-lc="stack"></span><span data-lc="key" class="list-key">${watchItemLink(x)}</span>`
    + `<span data-lc="title" class="title${x.title ? '' : ' watch-item-muted'}" title="${esc(watchItemTitle(x))}">${esc(watchItemTitle(x))}</span><span data-lc="parent" class="c-parent"></span>`
    + `<span data-lc="for" class="list-st c-for" title="${esc(judge)}">${esc(judge)}</span>`
    + `<span data-lc="state" class="list-state"><span class="m3-pill ${cls}">${iconHtml(icon, 12)}<span>${esc(label)}</span></span></span>`;
  if (watchItemPresses(x)) pressableRowTitle(el, [watchItemTitle(x), label].join('、'));
  return el;
}

/* A card or row of a left issue is pressed (not a link, not a pill): its panel opens. */
function watchItemOf(key) {
  const [extra, number] = String(key || '').split(':');
  const items = watchSelected()?.items;
  const list = extra === 'skipped' ? items?.skipped : extra === 'received' ? items?.received : null;
  const found = (list || []).find(x => String(x.number) === number);
  return found ? { ...found, extra } : null;
}
document.getElementById('boards')?.addEventListener('click', e => {
  const el = e.target.closest('[data-watch-item]');
  if (!el || !watchOn() || e.target.closest('a')) return;
  const x = watchItemOf(el.dataset.watchItem);
  if (x) watchItemOpen(x);
});
document.getElementById('boards')?.addEventListener('keydown', e => {
  const el = e.target.closest('.card[data-watch-item]');
  if (!el || e.target !== el || e.isComposing || (e.key !== 'Enter' && e.key !== ' ')) return;
  e.preventDefault();
  el.click();
});

/* ── the panel of a left issue ── */
function watchItemHtml(x, w) {
  const [label, , icon] = watchReasonOf(x);
  const sub = ['見送り', label, `#${x.number}`, w.repo].join(' · ');
  return `<button type="button" class="tool-btn board-side-close" data-watch-act="item-close" aria-label="閉じる" title="閉じる">${iconHtml('close')}</button>
    <section class="wk-term" aria-label="見送った ${watchItemIsPr(x) ? 'PR' : 'Issue'}">
      <div class="wk-term-head"><div class="wk-term-title">${esc(watchItemTitle(x))}</div><div class="wk-term-sub">${esc(sub)}</div></div>
      <div class="wk-mid-empty"><div class="wk-mid-empty-in">${iconHtml(icon)}<strong>${esc(label)}</strong>${watchJudgeText(x) ? `<span>${esc(watchJudgeText(x))}</span>` : ''}
        <span class="tp-muted">${esc(ago(x.at))}に判定。${watchItemIsPr(x) ? 'この PR は「レビュー」に出ていません。' : 'この Issue には worker がいないので、ターミナルはありません。'}</span></div></div>
    </section>`;
}

function watchItemSync() {
  const side = document.getElementById('watch-item-side');
  if (!side) return;
  const w = watchSelected();
  const x = watchUi.item && w?.items ? watchItemOf(`${watchUi.item.extra}:${watchUi.item.number}`) : null;
  if (!x || !watchOn() || boardSideOn()) {
    watchUi.item = null;
    side.hidden = true;
    side.innerHTML = '';
    document.body.classList.remove('watch-item-open');
    return;
  }
  side.hidden = false;
  side.innerHTML = watchItemHtml(x, w);
  document.body.classList.add('watch-item-open');
}

function watchItemOpen(x) {
  if (x.extra === 'received') return othersOpenReceived(`${watchRepoOf(nav.watch)}#${x.number}`);
  watchUi.item = { extra: x.extra, number: x.number };
  // One sidebar at a time: a card's terminal gives way.
  if (nav.task || selectedTaskId) go({ task: null, pane: 'detail' });
  watchItemSync();
  render();
}

/* 見張り was left (for 工程, 「いまの仕事」 …): the panel of a left issue and what marks the page for it go. */
function watchLeave() {
  watchUi.item = null;
  watchItemSync();
  document.body.classList.remove('watch-item-open');
}

/* A card's terminal opened beside the board: the one sidebar is its, so the panel of a left issue goes (called by syncBoardSide). */
function watchItemYield() {
  if (!watchUi.item) return;
  watchUi.item = null;
  watchItemSync();
}

function watchItemClose() {
  if (!watchUi.item) return;
  watchUi.item = null;
  watchItemSync();
  if (watchOn()) render();
}

/* The page redraws the board often: the panel follows the document (a left issue that is gone closes it). */
// Another organisation was selected: the list is that one's, and a watch chosen in the old one is no longer chosen (the address loses it too).
onOrgChange(org => {
  watchRenderList();
  if (!watchOn()) return;
  if (watchOutsideOrg(watchSelected(), org)) { watchItemClose(); go({ board: 'all', view: 'watch', watch: null, task: null, pane: 'detail' }); }
  else render();
});

registerView('watch', { render: () => { if (watchOn()) { watchItemSync(); watchRenderList(); } }, reset: () => { watchUi.item = null; } });
