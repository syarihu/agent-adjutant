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

/* 「作業中 N · PR N · 見送り N」. A missing count is 0. */
function watchCountsLine(counts) {
  const n = k => Number(counts?.[k]) || 0;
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
  'claimed-elsewhere': ['他のマシンが着手済み', 'pill-blue', 'terminal'],
  'no-write-access': ['書き込み権限のない人の書き込み', 'pill-warn', 'lock'],
  'bot-author': ['bot の書き込み', 'pill-warn', 'smart_toy'],
  'bot-editor': ['bot の書き込み', 'pill-warn', 'smart_toy'],
  'no-author': ['書いた人が分からない', 'pill-warn', 'help'],
  'no-comment-author': ['書いた人が分からない', 'pill-warn', 'help'],
  'too-many-comments': ['コメントが多すぎる', 'pill-warn', 'forum'],
  closed: ['閉じられた', 'pill-neutral', 'check_circle'],
};
function watchReasonOf(item) {
  if (item?.kind === 'skip') return ['条件に合わない', 'pill-neutral', 'block'];
  if (item?.kind === 'lost') return ['他のマシンが着手済み', 'pill-blue', 'terminal'];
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

/* What `boardStages` is given in a watch: the stages, the ids of the tasks the watch picked up (only those are the board's cards
   here), and the issues that are not tasks, by the stage they sit in: waiting ones with 着手前, left ones in 見送り. */
function watchScopeOf(detail, defs) {
  const items = detail?.items || {};
  return {
    defs: watchStageDefs(defs),
    taskIds: new Set((items.started || []).map(s => s.taskId)),
    extras: {
      before: (items.waiting || []).map(x => ({ ...x, extra: 'waiting' })),
      skip: (items.skipped || []).map(x => ({ ...x, extra: 'skipped' })),
    },
  };
}

/* `owner/repo` as the address carries it: refused for anything else, so what is in `?watch=` never reaches a path as it came. */
const watchRefOf = text => (/^[A-Za-z0-9][A-Za-z0-9-]{0,38}\/[A-Za-z0-9._-]{1,100}$/.test(text || '') && !/^\.\.?$/.test(String(text).split('/')[1]) ? String(text).toLowerCase() : null);

/* The path of the watch's own record, under a board. */
const watchPathOf = repo => `/api/watches/${repo}`;

/* What the dialog's controls say, from what is in it.
   `watch` is the saved watch (null when adding), `condition` the textarea, `confirmed` the box 「この検索条件で確認した」, `vis` the
   repository's visibility. `making` is when the hub was asked and has not answered. */
function watchFormView({ watch, condition, confirmed, vis, making }) {
  const text = String(condition || '').trim();
  const proposal = watch?.proposedQuery || null;
  // A query the person can confirm: a proposal that is there, for the condition as saved (an edited condition has none until it is saved).
  const changed = !!watch && text !== String(watch.condition || '').trim();
  const queryShown = changed ? null : proposal || watch?.query || null;
  const canConfirm = !!proposal && !changed;
  const forced = vis !== 'private';
  const query = !text ? 'empty' : changed || !watch ? 'unsaved' : making ? 'making' : proposal ? 'proposal' : watch.query ? 'query' : 'making';
  return {
    query, queryShown, proposal,
    canConfirm,
    confirmChecked: canConfirm && !!confirmed,
    // 開始 is for a proposal that was confirmed, or for a stopped watch that has its confirmed query; a changed condition is saved first.
    startDisabled: !(canConfirm && confirmed) && !(watch?.query && !changed && !proposal),
    saveDisabled: !text,
    // Said under the condition when saving it would make the watch start over: the query is made again and the watch waits for it.
    conditionNote: changed ? (watch.state === 'running' ? '条件を変えて保存すると、いまの検索条件は外れ、見張りは止まります' : '条件を変えて保存すると、いまの検索条件は外れます') : '',
    writeForced: forced,
    writeNote: forced
      ? (vis === 'public'
        ? 'public リポジトリでは外せません。コメントは誰でも書けるので、書き込み権限のある人のコメントだけを指示として読みます。'
        : 'リポジトリが public か分からないので、外せません。書き込み権限のある人のコメントだけを指示として読みます。')
      : 'private リポジトリはメンバーしかコメントできないので、外してもかまいません。',
  };
}

/* The calls a save or a start makes, in order, as [verb, body]. The first is the one that matters: `add` for a new watch, `edit` when the
   condition or the write access check changed, then `confirm` for the proposal the person ticked (with `start` when 開始 was pressed). A
   save that changes nothing makes no call. `watch` is null when adding. */
function watchSavePlan({ watch, repo, condition, writeAccessCheck, confirmed, start }) {
  const text = String(condition || '').trim();
  if (!watch) return [['add', { repo, condition: text, writeAccessCheck: !!writeAccessCheck }]];
  const calls = [];
  const condChanged = text !== String(watch.condition || '').trim();
  const checkChanged = !!writeAccessCheck !== !!watch.writeAccessCheck;
  if (condChanged || checkChanged) {
    calls.push(['edit', { action: 'edit', ...(condChanged ? { condition: text } : {}), ...(checkChanged ? { writeAccessCheck: !!writeAccessCheck } : {}) }]);
  }
  // A changed condition drops the proposal on the server: nothing to confirm after it.
  if (!condChanged && watch.proposedQuery && (confirmed || start)) {
    calls.push(['confirm', { action: 'confirm', query: watch.proposedQuery, start: !!start }]);
  } else if (!condChanged && start && watch.query && watch.state !== 'running') {
    calls.push(['start', { action: 'start' }]);
  }
  return calls;
}

/* Whether two lists of watches say the same, so a poll that found nothing new draws nothing. */
const watchSame = (a, b) => JSON.stringify(a) === JSON.stringify(b);
