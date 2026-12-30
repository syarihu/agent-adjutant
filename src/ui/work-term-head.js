/* ── いまの仕事: the middle's heading, placeholders and empty states ──
   What stands over the middle terminal (the title, the heading and the ⋯ menu's entries), what covers it (the reconnect and the
   resume placeholders), and what the middle says with nothing selected, in the tasks' list and in 「レビュー」. Loaded after
   work-term.js; it only defines. */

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
  items.push(...[pick(btns.bar, 'move-agent'), pick(btns.bar, 'restart'), pick(btns.bar, 'open'), pick(btns.menu, 'copy'), pick(btns.menu, 'cleanup')].filter(Boolean));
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
    main += workHubStatusLineHtml(text, cls, hubCountsOf(hub), workHubHandOverHtml(hub, hs));
  }
  const linked = !!own && linkedWorktree(own);
  // The panel's AI 下読み: whether the heading offers to ask for it or to see it.
  taskRead.headMode = task ? taskReadHeadMode(task, taskRead.key === taskReadKey(task) ? taskRead.doc : null, othersNowEst(), prStateOf(task)) : '';
  const actsMain = workTermHeadActsHtml({
    task: !!task, ownRead: taskRead.headMode, parent: !!workSelectedParent(sel), hub: !!hub, ide: linked,
    close: linked && own.kind === 'worker' && !!own.present,
    closeWhy: own && restartingNow(own) ? '再起動しています' : '',
    checkpointWait: own && checkpointPending(own) ? checkpointWaitTitle(own) : '',
    ...(own && checkpointPending(own) ? { checkpointWaitLabel: checkpointWaitLabel(own) } : {}),
  });
  // What moves into the ⋯ menu at phone width (≤ 720px), keeping the heading to one line.
  const lineHtml = `${parts.line}${state}${parts.picked}${task ? ghHeadLinksHtml(task) : ''}`;
  const hubStatusHtml = hub ? (() => {
    const hs = hubSessionOf(hub);
    const [text, cls] = hubStatusOf(hub, hs);
    return workHubStatusLineHtml(text, cls, hubCountsOf(hub), workHubHandOverHtml(hub, hs));
  })() : '';
  const mobileMeta = lineHtml || parts.meta || hubStatusHtml
    ? `<div class="wk-more-meta" role="group" aria-label="詳細">${lineHtml ? `<div class="wk-hd-line">${lineHtml}</div>` : ''}${hubStatusHtml}${parts.meta ? `<div class="wk-term-sub">${parts.meta}</div>` : ''}</div>`
    : '';
  const mobileActsHtml = actsMain.replace(/<button\b/g, '<button role="menuitem" tabindex="-1"');
  const mobileActs = mobileActsHtml ? `<div class="wk-more-acts">${mobileActsHtml}</div>` : '';
  const acts = actsMain
    // The ⋯ menu is the last item of the row.
    + workTermMoreHtml(workTermMoreItems(own), mobileMeta + mobileActs);
  // The switch between the terminal and the persona chat view, at the right end of the first row (persona-chat-view.js).
  const view = typeof personaChatHeadMode === 'function' ? personaChatHeadMode() : '';
  const back = `<button type="button" class="tool-btn wk-hd-back" data-wk-back aria-label="一覧に戻る" title="一覧に戻る">${qcIcon('arrow_back')}</button>`;
  const top = `<div class="wk-hd-top">${back}${parts.ava}<div class="wk-hd-main">${main}</div>${view ? workTermViewSwitchHtml(view) : ''}</div>`;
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
