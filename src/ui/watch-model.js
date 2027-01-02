/* ── 見張り: what the screen says, as pure functions ─────────────────────────────────────────────────────────────────────────────
   The records come from /api/watches (the list) and /b/<slug>/api/watches/<owner>/<repo> (one watch with its issues); this file turns
   them into words, stages and the steps a save takes. No DOM and no globals of the page but `AGENT_COLUMNS`, `stampSecs` and the
   minute words of util.js, so it can be run on its own (src/ui/tests/watch-model.test.js). watch.js draws from it. */

/* How often the job looks, in minutes (src/board/jobs/watch_poll.rs EVERY): the page words "next in about N minutes" from it. */
const WATCH_EVERY_MIN = 5;

/* The state the server derives from a watch, in the words and the pill the screen gives it. */
const WATCH_STATUS = {
  running: ['開始中', 'pill-good'],
  stopped: ['停止中', 'pill-neutral'],
  pending: ['検索条件の確認待ち', 'pill-warn'],
};
/* The server's word for a watch that only has the record's own fields (what an action answers with). */
const watchStateOf = w => (w?.running ? 'running' : w?.query ? 'stopped' : 'pending');
/* An unknown state is shown as it came, in the neutral pill: a newer server may have one this page does not. */
const watchStatusOf = w => WATCH_STATUS[w?.state] || [String(w?.state || ''), 'pill-neutral'];

/* `public`, `private`, or nothing for a repository whose visibility could not be read. */
const watchVisWord = vis => (vis === 'public' || vis === 'private' ? vis : '');
const watchVisOf = w => watchVisWord(w?.poll?.visibility);

/* A repository can have a watch of each role: one that picks issues up (`issues`, and a row that says none) and one that receives pull
   requests (`prs`). The page names a watch by its key: the repository, with `@prs` after it for the second. It is what the address, the
   list and the marks of the page hold, and no repository's name has an `@`. */
const WATCH_ROLES = {
  issues: { label: 'Issue を拾う', hint: '条件に合う Issue を見つけて、hub が worker に渡す' },
  prs: { label: 'PR を受け取る', hint: '条件に合う PR を見つけて、TODO と「レビュー」に出す。設定すれば、指示を待つ worker も立ち上げる' },
};
const watchIsPrs = w => w?.role === 'prs';
const watchKey = (repo, role) => (role === 'prs' ? `${repo}@prs` : repo);
const watchKeyOf = w => watchKey(w?.repo, w?.role);
const watchRepoOf = key => String(key || '').replace(/@prs$/, '');
/* How the command line names it. */
const watchCliOf = key => `${watchRepoOf(key)}${watchRoleOf(key) === 'prs' ? ' --role prs' : ''}`;
const watchRoleOf = key => (/@prs$/.test(String(key || '')) ? 'prs' : 'issues');

/* 「作業中 N · PR N · 見送り N」, or for a watch of pull requests 「受け取り N · 判定待ち N · 見送り N」. A missing count is 0. */
function watchCountsLine(counts, role) {
  const n = k => Number(counts?.[k]) || 0;
  if (role === 'prs') return `受け取り ${n('received')} · 判定待ち ${n('waiting')} · 見送り ${n('skipped')}`;
  return `作業中 ${n('working')} · PR ${n('pr')} · 見送り ${n('skipped')}`;
}

/* The line under the repository's name in the head. `nowSecs` is the reader's clock; the time of the last check is the server's
   stamp, so what is said is how long ago it was, and when the next one is due while the watch runs. */
function watchCheckedLine(w, nowSecs) {
  const at = stampSecs(w?.poll?.checkedAt);
  if (at == null) return 'まだ確認していない';
  const mins = Math.max(0, Math.floor((nowSecs - at) / 60));
  const ago = agoLabel(mins);
  if (w.state === 'running') {
    const next = WATCH_EVERY_MIN - mins;
    return `${mins < 1 ? 'たった今' : `${minutesLabel(mins)}前`}に確認・${next > 0 ? `次は約${next}分後` : '次はまもなく'}`;
  }
  return `停止中・最後の確認は${ago}`;
}

/* The one-line "<public|private> · <checked line>" of the head. */
function watchHeadSub(w, nowSecs) {
  return [watchVisWord(w?.poll?.visibility), watchCheckedLine(w, nowSecs)].filter(Boolean).join(' · ');
}

/* Why an issue was left, in words, with the pill's tone and the icon: [label, pill class, icon]. A reason this page does not know is
   shown as it came; one that is absent is a plain 「見送り」. */
const WATCH_CHECK_REASON = {
  fetch: ['取得に失敗（次回再試行）', 'pill-err', 'warning'],
  'permission-lookup': ['取得に失敗（次回再試行）', 'pill-err', 'warning'],
  'claimed-elsewhere': ['他で着手済み', 'pill-blue', 'terminal'],
  'no-write-access': ['書き込み権限のない人の書き込み', 'pill-warn', 'lock'],
  'bot-author': ['bot の書き込み', 'pill-warn', 'smart_toy'],
  'bot-editor': ['bot の書き込み', 'pill-warn', 'smart_toy'],
  'no-author': ['書いた人が分からない', 'pill-warn', 'help'],
  'no-comment-author': ['書いた人が分からない', 'pill-warn', 'help'],
  'too-many-comments': ['コメントが多すぎる', 'pill-warn', 'forum'],
  'own-task': ['このマシンのタスクの PR', 'pill-blue', 'terminal'],
  closed: ['閉じられた', 'pill-neutral', 'check_circle'],
};
function watchReasonOf(item) {
  if (item?.kind === 'skip') return ['条件に合わない', 'pill-neutral', 'block'];
  if (item?.kind === 'lost') return ['他で着手済み', 'pill-blue', 'terminal'];
  if (item?.kind === 'check') return WATCH_CHECK_REASON[item.reason] || [String(item.reason || '見送り'), 'pill-neutral', 'block'];
  return [String(item?.reason || '見送り'), 'pill-neutral', 'block'];
}

/* What the hub or the check said about it: the judgement of a skip, the reason another machine's claim is given, the detail of a failed check. */
function watchJudgeText(item) {
  if (item?.kind === 'check') return String(item.detail || '');
  return String(item?.reason || '');
}

/* A waiting issue's card: [pill label, tone]. */
const WATCH_WAITING = {
  undecided: ['判定待ち', 'pill-warn'],
  unjudged: ['判定待ち', 'pill-warn'],
  taken: ['着手待ち', 'pill-blue'],
  starting: ['着手待ち', 'pill-blue'],
};
const watchWaitingOf = item => WATCH_WAITING[item?.state] || ['判定待ち', 'pill-neutral'];

/* The stages of a watch: the board's, and 「見送り」 after them. */
const WATCH_SKIP_STAGE = { id: 'skip', label: '見送り', icon: 'block' };
const watchStageDefs = defs => [...defs, WATCH_SKIP_STAGE];
/* Those of a watch of pull requests, whose tasks are not cards here: what waits for the hub, what the person was given, and what was left. */
const WATCH_PR_STAGES = [{ id: 'received', label: '受け取った PR', icon: 'inbox' }, { id: 'judge', label: '判定待ち', icon: 'help' }, WATCH_SKIP_STAGE];

/* What `boardStages` is given in a watch: the stages, the ids of the tasks the watch picked up (only those are the board's cards
   here), and the issues that are not tasks, by the stage they sit in: waiting ones with 着手前, left ones in 見送り. */
function watchScopeOf(detail, defs) {
  const items = detail?.items || {};
  if (watchIsPrs(detail)) {
    return {
      defs: WATCH_PR_STAGES,
      taskIds: new Set(),
      extras: {
        received: (items.received || []).map(x => ({ ...x, extra: 'received' })),
        judge: (items.waiting || []).map(x => ({ ...x, extra: 'waiting' })),
        skip: (items.skipped || []).map(x => ({ ...x, extra: 'skipped' })),
      },
    };
  }
  return {
    defs: watchStageDefs(defs),
    taskIds: new Set((items.started || []).map(s => s.taskId)),
    extras: {
      before: (items.waiting || []).map(x => ({ ...x, extra: 'waiting' })),
      skip: (items.skipped || []).map(x => ({ ...x, extra: 'skipped' })),
    },
  };
}

/* A watch's key (`owner/repo`, or `owner/repo@prs`) as the address carries it: refused for anything else, so what is in `?watch=` never reaches a path as it came. */
const watchRefOf = text => (/^[A-Za-z0-9][A-Za-z0-9-]{0,38}\/[A-Za-z0-9._-]{1,100}$/.test(watchRepoOf(text)) && !/^\.\.?$/.test(watchRepoOf(text).split('/')[1]) ? String(text).toLowerCase() : null);

/* The path of the watch's own record, under a board, and the body of what is asked of it: both say the role of one that is not for issues. */
const watchPathOf = key => `/api/watches/${watchRepoOf(key)}${watchRoleOf(key) === 'prs' ? '?role=prs' : ''}`;
const watchBodyOf = (key, body) => (watchRoleOf(key) === 'prs' ? { ...body, role: 'prs' } : body);

/* What the condition of a new watch of pull requests starts out as, for the person to edit. */
const WATCH_PR_CONDITION = 'オープンで、ドラフトではない PR';
/* The words of the dialog that depend on what the watch is for. */
const WATCH_FORM_WORDS = {
  issues: {
    condition: '拾う条件', placeholder: '例: bug ラベルで担当者なし、1〜2ファイルで直せそうなもの',
    write: '書き込み権限のない人のコメントを指示として拾わない',
    judged: 'ファイル数や難しさは検索では絞れないので、拾った Issue ごとに hub が判定する。見つかった Issue は、まず検索条件で絞ってから判定にかける。',
  },
  prs: {
    condition: '受け取る条件', placeholder: `例: ${WATCH_PR_CONDITION}`,
    write: '書き込み権限のない人と bot の PR は受け取らない',
    judged: '検索で絞れない条件は、見つかった PR ごとに hub がタイトルと本文から判定する。',
  },
};

/* What happens once the hub took a pull request, as [value of `startWorker`, label, note]. */
const WATCH_RECEIVE = [
  [false, '見せるだけ', '「引き継ぐ…」を押すまで何も始めない'],
  [true, 'worker を立ち上げる', 'ブランチを worktree に取り出して worker を開く。worker は、タブで指示されるまで何もしない'],
];
/* What to know before choosing the second. */
const WATCH_RECEIVE_NOTE = '立ち上げるのは、このリポジトリのブランチで、作者に書き込み権限がある PR だけ（上の設定によらず確かめる）。待っている worker も含めて同時に 2 つまで。これから受け取る PR に適用。マージは人が行う';

/* The tick on 「この検索条件で確認した」 is for one thing: the proposal as it was on screen, under the watch's generation then. It
   stands only while the screen still shows exactly that pair, so a poll that replaces the proposal (or a change that moves the
   generation) takes it off, and what is sent is the pair that was ticked, never whatever is shown at the moment of the press. */
const watchConfirmOf = (watch, ticked) => (ticked && watch?.proposedQuery && ticked.query === watch.proposedQuery && ticked.generation === watch.generation ? ticked : null);

/* What the dialog's controls say, from what is in it.
   `watch` is the saved watch (null when adding), `condition` the textarea, `confirmedFor` the pair that was ticked ({ generation, query } or null),
   `role` what the watch is for, `vis` the repository's visibility: 'public', 'private', '' when it could not be read, and null while it is still being read. `making` is
   when the hub was asked and has not answered. */
function watchFormView({ watch, condition, confirmedFor, vis, making, role = 'issues' }) {
  const text = String(condition || '').trim();
  const proposal = watch?.proposedQuery || null;
  // A query the person can confirm: a proposal that is there, for the condition as saved (an edited condition has none until it is saved).
  const changed = !!watch && text !== String(watch.condition || '').trim();
  const queryShown = changed ? null : proposal || watch?.query || null;
  const canConfirm = !!proposal && !changed;
  const ticked = canConfirm && !!watchConfirmOf(watch, confirmedFor);
  // Only a repository known to be public, or one that could not be read, is forced on; while it is being read the saved choice stands.
  const loading = vis === null || vis === undefined;
  // Starting a worker on a pull request asks by itself, so there the choice is the person's whatever the repository is.
  const prs = role === 'prs';
  const forced = !prs && !loading && vis !== 'private';
  // A proposal that is there is shown ahead of the wait for one: the hub may have answered before the form says so, and what can be
  // confirmed is only what is visible.
  const query = !text ? 'empty' : changed || !watch ? 'unsaved' : proposal ? 'proposal' : making ? 'making' : watch.query ? 'query' : 'making';
  return {
    query, queryShown, proposal,
    canConfirm,
    confirmChecked: ticked,
    // 開始 is for a proposal that was confirmed, or for a stopped watch that has its confirmed query; a changed condition is saved first.
    startDisabled: !ticked && !(watch?.query && !changed && !proposal),
    saveDisabled: !text,
    // Said under the condition when saving it would make the watch start over: the query is made again and the watch waits for it.
    conditionNote: changed ? (watch.state === 'running' ? '条件を変えて保存すると、いまの検索条件は外れ、見張りは止まります' : '条件を変えて保存すると、いまの検索条件は外れます') : '',
    writeForced: forced,
    writeNote: prs ? 'オフなら、fork・bot・権限のない人の PR も、印を付けて受け取ります。それらの PR に worker は立ち上げません。' : loading ? '公開かどうかを確かめています…'
      : forced
        ? (vis === 'public'
          ? 'public リポジトリでは外せません。コメントは誰でも書けるので、書き込み権限のある人のコメントだけを指示として読みます。'
          : 'リポジトリが public か分からないので、外せません。書き込み権限のある人のコメントだけを指示として読みます。')
        : 'private リポジトリはメンバーしかコメントできないので、外してもかまいません。',
  };
}

/* The calls a save or a start makes, in order, as [verb, body]. `add` for a new watch; for an existing one `edit` when the condition or a
   setting changed, `confirm` for the pair the person ticked (`confirmedFor`, sent as it was ticked: the server refuses it when the watch has
   moved on), and `start` when 開始 was pressed. A proposal that was not ticked is never confirmed, 開始 or not. A save that changes nothing makes
   no call. `watch` is null when adding.
   A confirmation goes before an edit of the write access check, which moves the generation it was made under; the start goes last, so the watch
   starts with the check as it was saved. */
function watchSavePlan({ watch, repo, role = 'issues', condition, writeAccessCheck, cleanupAfterDraft, readyWhenDone, startWorker, confirmedFor, start }) {
  const text = String(condition || '').trim();
  if (!watch && role === 'prs') return [['add', { repo, role, condition: text, startWorker: !!startWorker, writeAccessCheck: !!writeAccessCheck }]];
  if (!watch) return [['add', { repo, condition: text, cleanupAfterDraft: !!cleanupAfterDraft, readyWhenDone: !!readyWhenDone, writeAccessCheck: !!writeAccessCheck }]];
  const calls = [];
  const condChanged = text !== String(watch.condition || '').trim();
  // `writeAccessCheck` is left out (undefined) when the box is forced on: what is saved stays as it was, and an untouched save moves nothing.
  const checkChanged = writeAccessCheck !== undefined && !!writeAccessCheck !== !!watch.writeAccessCheck;
  const cleanupChanged = cleanupAfterDraft !== undefined && cleanupAfterDraft !== !!watch.cleanupAfterDraft;
  const readyChanged = readyWhenDone !== undefined && readyWhenDone !== !!watch.readyWhenDone;
  const startChanged = startWorker !== undefined && startWorker !== !!watch.startWorker;
  const settingsChanged = checkChanged || cleanupChanged || readyChanged || startChanged;
  const edit = () => ['edit', { action: 'edit', ...(cleanupChanged ? { cleanupAfterDraft } : {}), ...(readyChanged ? { readyWhenDone } : {}), ...(startChanged ? { startWorker } : {}), ...(condChanged ? { condition: text } : {}), ...(checkChanged ? { writeAccessCheck: !!writeAccessCheck } : {}) }];
  // A changed condition drops the proposal on the server: nothing to confirm after it.
  if (condChanged) return [edit()];
  const confirm = watchConfirmOf(watch, confirmedFor);
  if (confirm) {
    calls.push(['confirm', { action: 'confirm', query: confirm.query, generation: confirm.generation, start: !!start && !settingsChanged }]);
    if (settingsChanged) calls.push(edit());
    if (start && settingsChanged) calls.push(['start', { action: 'start' }]);
    return calls;
  }
  if (settingsChanged) calls.push(edit());
  if (start && !watch.proposedQuery && watch.query && watch.state !== 'running') calls.push(['start', { action: 'start' }]);
  return calls;
}

/* The tick for what is on screen now, or null when it is taken off. */
const watchTickFrom = (checked, watch) => (checked && watch?.proposedQuery ? { generation: watch.generation, query: watch.proposedQuery } : null);

/* What the dialog does with an event (`ev`: { type, field, checked }, `field` the control's `data-wf`): the tick that follows, and whether the
   controls are drawn again. A checkbox fires `input` and then `change`, and drawing again at the `input` would put the box back from a tick
   that is not made until the `change`: so typing in the condition is the only `input` that draws, and the tick is taken from the box at its
   `change`. */
function watchFormOnEvent(ticked, watch, ev) {
  if (ev.type === 'change' && ev.field === 'confirm') ticked = watchTickFrom(ev.checked, watch);
  return { ticked, rerender: ev.type === 'change' || ev.field === 'condition' };
}

/* Whether the saved watch moved under an open dialog in a way the dialog shows: the proposal, the query, the state, or the generation. */
const watchFollowChanged = (old, row) => !!old && !!row && ((old.proposedQuery || null) !== (row.proposedQuery || null) || (old.query || null) !== (row.query || null)
  || old.state !== row.state || old.generation !== row.generation || old.condition !== row.condition || !!old.cleanupAfterDraft !== !!row.cleanupAfterDraft || !!old.readyWhenDone !== !!row.readyWhenDone || !!old.startWorker !== !!row.startWorker || !!old.writeAccessCheck !== !!row.writeAccessCheck);

/* The condition and the checkboxes after the saved watch changed under the dialog: a field the person has not touched (it still holds
   what was saved before) takes the new saved value; one they changed is their draft and stays. */
function watchDraftAfter(oldSaved, newSaved, draft) {
  const untouched = (draftValue, saved) => draftValue === saved;
  return {
    condition: untouched(String(draft.condition), String(oldSaved?.condition || '')) ? String(newSaved?.condition || '') : draft.condition,
    cleanup: untouched(!!draft.cleanup, !!oldSaved?.cleanupAfterDraft) ? !!newSaved?.cleanupAfterDraft : draft.cleanup,
    ready: untouched(!!draft.ready, !!oldSaved?.readyWhenDone) ? !!newSaved?.readyWhenDone : draft.ready,
    startWorker: untouched(!!draft.startWorker, !!oldSaved?.startWorker) ? !!newSaved?.startWorker : draft.startWorker,
    write: untouched(!!draft.write, !!oldSaved?.writeAccessCheck) ? !!newSaved?.writeAccessCheck : draft.write,
  };
}

/* The write access check as the head shows it: what is in force, not what was saved. A public repository, and one whose visibility is not
   known, are always asked; only a private one follows the saved choice. */
function watchWriteCheckView(w) {
  const vis = watchVisWord(w?.poll?.visibility);
  if (watchIsPrs(w)) return { on: !!w.writeAccessCheck, note: '' };
  const forced = vis !== 'private';
  const known = vis === 'public';
  return {
    on: forced || !!w?.writeAccessCheck,
    note: !forced ? '' : known ? '（public のため固定）' : '（公開かどうか不明のため固定）',
  };
}

/* A repository that two hubs can both watch (two code repositories that share one issue repository) is told apart by the hub's own repository.
   `items` are { repo, hub }: the set of repositories that appear under more than one hub. */
function watchSharedRepos(items) {
  const hubs = new Map();
  for (const { repo, hub } of items || []) {
    if (!hubs.has(repo)) hubs.set(repo, new Set());
    hubs.get(repo).add(hub || '');
  }
  return new Set([...hubs].filter(([, set]) => set.size > 1).map(([repo]) => repo));
}

/* The label of a repository in the dialog's select: `acme/tracker（private）`, and when another hub can watch it too, `· acme/android` after it. */
const watchRepoLabel = (c, shared) => `${c.repo}（${watchVisWord(c.vis) || '不明'}）${shared && c.hub ? ` · ${c.hub}` : ''}`;

/* Refreshes of the list and of the chosen watch are numbered as they start; one that started before the last that was taken in is dropped, so an
   early answer that comes late cannot undo what a later one (after a stop or a start) showed. */
const watchSeqAccept = (committed, mine) => mine >= committed;

/* 見張り is split by organisation as the rest of the page is, and by the owner of the hub's repository (`hubRepo`, a board's `nwo`), not of
   the repository watched: an issue repository may belong to another organisation. `org` is the login selected (`currentOrg()`); null, while
   none is known, shows everything. `orgOf` is org.js's. */
const watchRowsIn = (rows, org) => (rows || []).filter(r => org == null || orgOf(r.hubRepo) === org);

/* The errors of the boards in that organisation: an error names the board by slug, and `nwoOfSlug` says its repository. An error of a board
   that is not known is kept (it cannot be placed, and hiding it would hide a failure). */
const watchErrorsIn = (errors, org, nwoOfSlug) => (errors || []).filter(e => org == null || !nwoOfSlug(e.slug) || orgOf(nwoOfSlug(e.slug)) === org);

/* The dialog's choices ({ slug, hub, ... }) of the boards in that organisation. */
const watchChoicesIn = (choices, org) => (choices || []).filter(c => org == null || orgOf(c.hub) === org);

/* Whether the watch chosen (by its hub's repository) is outside the organisation just selected, so the choice is cleared. */
const watchOutsideOrg = (row, org) => !!row && org != null && orgOf(row.hubRepo) !== org;

/* Whether two lists of watches say the same, so a poll that found nothing new draws nothing. */
const watchSame = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/* ── 削除 ── */
/* How many picked-up tasks a watch has open: the ones a worker is on and the ones whose PR is out. */
const watchOpenTasksOf = w => (Number(w?.counts?.working) || 0) + (Number(w?.counts?.pr) || 0);

/* What the confirmation of a removal says, one paragraph a line. The tasks the watch picked up stay, and so does the assignee on
   GitHub: neither is the page's to remove, so each is said. */
function watchRemoveLines(w) {
  const open = watchOpenTasksOf(w);
  if (watchIsPrs(w)) {
    return [
      `${w.repo} の PR を受け取る見張りを削除します。動いている場合は先に止めます。`,
      'PR ごとの判定と見送りの理由は消えます。',
      '受け取った PR は、マージされるか閉じられるまで「レビュー」に残ります。',
      ...(w.startWorker ? ['立ち上げた worker と worktree も残ります。'] : []),
    ];
  }
  return [
    `${w?.repo || ''} の見張りを削除します。動いている場合は先に止めます。`,
    'Issue ごとの確認結果・判定・見送りの理由は消えます。',
    open ? `この見張りが拾ったタスクは消えません（作業中・PR が ${open} 件）。` : 'この見張りが拾ったタスクは消えません。',
    '着手を宣言して、まだタスクを作っていない Issue は、GitHub であなたが担当者のままになっているか、古い版の宣言コメントが残っていることがあります。見張りは担当者のいる Issue も、そのコメントのある Issue も拾わないので、同じリポジトリをまた見張っても、その Issue は拾いません。',
  ];
}

/* The toast after a removal. `removed` is what the server answered ({ repo, openTasks, claimedNotStarted, unreadableRecords }): which tasks
   stayed (the issue's number, or the task's id when the URL named none) and which issues were claimed with no task, as `adj watch remove` says. */
function watchRemovedText(removed) {
  const tasks = (removed?.openTasks || []).map(t => (t.number != null ? `#${t.number}` : t.taskId));
  const claimed = (removed?.claimedNotStarted || []).map(n => `#${n}`);
  const unreadable = Number(removed?.unreadableRecords) || 0;
  return ['見張りを削除しました',
    tasks.length ? `拾ったタスク ${tasks.length} 件は残っています（${tasks.join('、')}）` : '',
    claimed.length ? `着手を宣言して未着手の Issue（${claimed.join('、')}）は、GitHub であなたが担当者のままになっているか、古い版の宣言コメントが残っていることがあります` : '',
    unreadable ? `読めなかった Issue の記録が ${unreadable} 件あり、着手を宣言していたかは分かりません` : '',
  ].filter(Boolean).join('。');
}

/* What the dialog says when the server could not remove the watch yet: a pass was still running. */
const watchRemoveBusyText = busy => (busy?.stopped
  ? '見張りは止めましたが、確認がまだ動いているので削除できませんでした。少ししてから、もう一度削除してください'
  : '確認がまだ動いているので削除できませんでした。少ししてから、もう一度削除してください');

/* Whether the list's errors leave it open that the chosen watch is still there: one about the whole hub (no repository), about
   the chosen repository, or about its owner's directory (`owner/`). An error about another watch of the hub says nothing of it. */
const watchErrorHides = (errors, at) => !!at && (errors || []).some(e => e.slug === at.slug && (e.role || 'issues') === watchRoleOf(at.repo)
  && (!e.repo || e.repo === watchRepoOf(at.repo) || (String(e.repo).endsWith('/') && at.repo.startsWith(e.repo))));
