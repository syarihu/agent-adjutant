/* ── 「レビュー」: the PRs others asked you to review, as rows ───────────────────────────────
   Pure, like my-work-seen.js: these read a record of `GET /api/others` (docs/internals/pr-review.md, "PRs others
   asked you to review") and the read marks they are handed and return, touching neither the page nor local
   storage, so `src/ui/tests/my-work-others.test.js` runs them under `node --test`. Loaded after
   my-work-seen.js (the marks) and before my-work-notify.js; my-work-others-view.js draws and keeps the marks.

   新着 here is judged per event. A record says when each thing happened to it (`events`: a request, a
   re-request, a finished AI 下読み, a push since your review), and a row is new when one of them is later than
   when the person last read it. They read it by pressing 既読 (a mark, `read`, in seconds on the server's clock) or
   by acting on it (the AI 下読み they started: `ai.startedAt`). Selecting the row reads nothing. A PR waiting on
   its author, or done, has nothing for the person and is never new. */

/* The state of a record: Material Symbols name, the words, and the class the stylesheet colours it by. A state this
   page does not know is shown as it came, never as a request: a row that asks for nothing must not look like it does. */
const OTHERS_STATE = {
  requested: ['rate_review', 'レビュー依頼', 'ov-requested'],
  'ai-reading': ['progress_activity', 'AI 下読み中', 'ov-reading'],
  'ai-ready': ['menu_book', '下読み済み', 'ov-ready'],
  pushed: ['update', 'push された', 'ov-pushed'],
  'waiting-on-author': ['hourglass_top', '作者の対応待ち', 'ov-dim'],
  done: ['check_circle', '終わった', 'ov-dim'],
};
function othersStateOf(rec) {
  return OTHERS_STATE[rec?.state] || ['help', rec?.state ? String(rec.state) : '状態不明', 'ov-dim'];
}

/* A list not synced for more than this many seconds is called stale. */
const OTHERS_STALE_SECS = 1800;
/* Additions plus deletions: below the first bound is S, below the second M, and the rest L. */
const OTHERS_SIZE = [[200, 'S'], [1000, 'M']];
/* How long a reader may stay running, in seconds, before a new request takes its read over (the server's HUNG_READER_SECS). */
const OTHERS_HUNG_SECS = 1800;
/* How many AI 下読み the code-review hub runs at once, when the hub does not say. */
const OTHERS_AI_MAX = 3;
/* A PR is out of review when the change of ONE file (additions plus deletions) is over this many lines. */
const OTHERS_OUT_OF_REVIEW_LINES = 1500;
/* Where this browser keeps its read marks: record id to { read }, in server seconds. */
const OTHERS_SEEN_KEY = 'adj.seenOthers';

const OTHERS_EVENTS = ['requested', 'rerequested', 'aiReady', 'pushed'];
/* The states in which the PR is waiting on the person. */
const OTHERS_LIVE = ['requested', 'ai-reading', 'ai-ready', 'pushed'];
/* A record that is listed because a watch of this machine received the PR (見張りの「PR を受け取る」), not because the person was asked for a
   review: it has a heading of its own, and is the TODO's to count. One that is also requested of them is a request, unless the requests of its
   organisation are off (`prefs`, core.js), where a request is shown nowhere. */
const othersIsReceived = rec => !!rec?.received && (!rec.requested || (typeof prefs !== 'undefined' && !othersOn(prefs, orgOf(rec.repo))));
/* The records that are not listed as received: the requests. */
const othersAsked = records => (records || []).filter(r => !othersIsReceived(r));
/* The records that wait on the person's review, in the repositories `inScope` keeps: the rail's レビュー count. */
const othersWaiting = (records, inScope = () => true) => (records || []).filter(r => OTHERS_LIVE.includes(r.state) && !othersIsReceived(r) && inScope(r.repo));

/* What is said beside a received PR of whose it is, as [words, title]. Only what is known: a write access that could not be read says so. */
function othersStandingMarks(rec) {
  const s = rec?.received?.standing || {};
  const out = [];
  if (rec?.draft) out.push(['ドラフト', 'ドラフトの PR です']);
  if (s.fork) out.push(['fork', 'ブランチが別のリポジトリにあるので、引き継げません']);
  if (s.bot) out.push(['bot', 'bot が作った PR です']);
  else if (s.canWrite === false) out.push(['書き込み権限なし', '作者はこのリポジトリに書き込めません']);
  else if (s.canWrite == null) out.push(['権限不明', '作者の書き込み権限を確かめられませんでした']);
  return out;
}

/* Why a received PR has no worker, for a watch that starts one on each (src/watch/model.rs `NoWorker`). */
const OTHERS_NO_WORKER = {
  fork: 'ブランチが別のリポジトリにある',
  'bot-author': 'bot が作った PR',
  'no-author': '作者が分からない',
  'no-write-access': '作者に書き込み権限がない',
  'own-task': 'このマシンのタスクがある',
  'checked-out': 'ブランチがこのマシンでチェックアウト済み',
  closed: 'マージされたか、閉じられた',
  'received-before': '設定を変える前に受け取った',
  'cut-off': '起動が途中で切れた。worktree が残っていることがある',
  failed: '起動に失敗した。worktree が残っていることがある（理由はサーバーのログ）',
  worktree: 'worktree を作れなかった（理由はサーバーのログ）。次の確認でやり直す',
  'not-matched': 'いまは見張りの条件に合わない',
  lookup: '確かめられなかった。次の確認でやり直す',
  limit: '見張りの上限に達している。空きが出たら始める',
  'max-workers': 'worker の上限（maxWorkers）に達している。空きが出たら始める',
  'not-startable': 'いまの設定ではボードから worker を起動できない（ターミナルは tmux が必要）',
  stopped: '見張りが止まっている',
};
/* What is said of the start of a worker (`PrWorker`), or '' when there is nothing to say. */
function othersWorkerStartText(start) {
  const why = OTHERS_NO_WORKER[start?.reason] || String(start?.reason || '');
  if (start?.state === 'starting') return 'worker を起動中';
  if (start?.state === 'waiting') return why ? `worker は起動待ち（${why}）` : 'まもなく worker を起動';
  return start?.state === 'refused' ? `worker なし（${why}）` : '';
}
/* The worker of a received PR, from `workers` of `GET /api/others` (`refreshOthers` puts it on the record): `{ board, task }` is where it is. */
const othersWorkerTask = rec => (rec?.received && rec.worker?.task ? { board: rec.worker.board, task: rec.worker.task } : null);
const othersWorkerText = rec => (othersWorkerTask(rec) ? 'worker あり' : othersWorkerStartText(rec?.worker?.start));

/* Where a received PR stands for the person: `{cls, text}`, as `othersStateLine` gives for a request. */
function othersReceivedLine(rec, records, nowSecs) {
  if (rec.state === 'done') return othersStateLine(rec, records, nowSecs);
  const ai = othersAiView(rec, records, nowSecs).text;
  const r = rec.received;
  const where = r.setAside ? (rec.draft ? 'ドラフトに戻されました' : 'いまは見張りの条件に合いません')
    : !r.waiting ? '見ました' : r.lookedSha ? '見たあとに新しいコミットがあります' : 'まだ見ていません';
  return { cls: r.waiting ? '' : 'dim', text: [where, othersWorkerText(rec), ai].filter(Boolean).join(' · ') };
}

/* The received PRs as the list shows them: what waits first, then the newest. One that is merged or closed is gone from it. */
const othersReceivedRows = records => (records || []).filter(r => othersIsReceived(r) && r.state !== 'done')
  .sort((a, b) => Number(!!b.received.waiting) - Number(!!a.received.waiting) || String(b.received.since || '').localeCompare(String(a.received.since || '')) || (b.number || 0) - (a.number || 0));

/* What 「引き継ぐ」 asks the hub for: the number and the address of the PR only, since its title and its branch are other people's words. */
const othersTakeOverText = rec => `PR #${rec.number} を引き継いで、手元の worktree で確認できるようにしてください。\n${httpUrl(rec.url)}`;
/* Whether it can be asked for: the hub that received it refuses a fork's branch, and one that a worker has already. */
const othersCanTakeOver = rec => othersIsReceived(rec) && !othersWorkerTask(rec) && rec.state !== 'done' && !rec.received.standing?.fork && !!httpUrl(rec.url);

/* What the record has for the person, with when each began: its events, those that have a time. None for a PR that waits
   on its author or is done, and for a state this page does not know. */
function othersItems(rec) {
  if (!OTHERS_LIVE.includes(rec?.state)) return [];
  const out = [];
  for (const kind of OTHERS_EVENTS) {
    const since = stampSecs(rec.events?.[kind]);
    if (since != null) out.push({ kind, since });
  }
  return out;
}

/* When the person last acted on the record other than by pressing 既読: they started its AI 下読み, or put drafts into a pending
   review (`pendingReviewAt`). -Infinity when never. */
function othersActedAt(rec) {
  const times = [stampSecs(rec?.ai?.startedAt), stampSecs(rec?.pendingReviewAt)];
  return Math.max(-Infinity, ...times.filter(x => Number.isFinite(x)));
}

/* 'new' or null: an event later than both the mark and the last action. A record with no event time is never new. */
function othersSeenClass(rec, mark = {}) {
  const items = othersItems(rec);
  if (!items.length) return null;
  const read = Math.max(Number.isFinite(mark.read) ? mark.read : -Infinity, othersActedAt(rec));
  return items.some(i => i.since > read) ? 'new' : null;
}

/* The ids of the new records among `records`, judged by `marks` (id to mark). Not narrowed by any filter. */
function othersNewIds(records, marks) {
  return (records || []).filter(r => othersSeenClass(r, marks?.[r.id] || {}) === 'new').map(r => r.id);
}

/* The patches that mark every new record among `records` read as of `now`, for one `othersWriteMarks`. Not narrowed by any filter. */
function othersReadAllPatches(records, marks, now) {
  return othersNewIds(records, marks).map(id => [id, { read: now }]);
}

/* S, M or L, by additions plus deletions. */
function othersSize(rec) {
  const n = (Number(rec?.additions) || 0) + (Number(rec?.deletions) || 0);
  for (const [below, label] of OTHERS_SIZE) if (n < below) return label;
  return 'L';
}

/* How long ago the last sync was, in seconds, as of `nowEst` (null when there was none). */
function othersSyncAge(lastSync, nowEst) {
  const at = stampSecs(lastSync?.at);
  return at == null ? null : nowEst - at;
}

/* Whether the last sync is more than 30 minutes old. A list never synced is not stale: it says so in its own words. */
function othersStale(lastSync, nowEst) {
  const age = othersSyncAge(lastSync, nowEst);
  return age != null && age > OTHERS_STALE_SECS;
}

/* The words of the sync button: 同期中… while one is out, the time of the last sync, or that there was none. */
function othersSyncWords(lastSync, nowEst, syncing) {
  if (syncing) return '同期中…';
  const at = stampSecs(lastSync?.at);
  return at == null ? 'まだ同期していません' : `同期・最終同期: ${agoLabel(minutesSince(at, nowEst))}`;
}

/* `依頼 5分前`, or nothing when the record has no request time. */
function othersRequestedLabel(rec, nowSecs) {
  const at = stampSecs(rec?.requestedAt);
  return at == null ? '' : `依頼 ${agoLabel(minutesSince(at, nowSecs))}`;
}

function othersRepoKey(rec) {
  return String(rec?.repo || '').toLowerCase();
}

/* The repository filter that applies: `filter` (lower case; '' is すべて), or すべて when no record is in that repository
   (the chip is not kept for a repository that has dropped out, and nothing is saved by this). */
function othersEffectiveRepo(records, filter) {
  return filter && (records || []).some(r => othersRepoKey(r) === filter) ? filter : '';
}

/* Where an AI 下読み stands, for the chips and the row's mark: 'done', 'reading' or 'none' (a read that failed, or hung, is none). */
const OTHERS_STAGES = [['done', '下読み済み'], ['reading', '下読み中'], ['none', '未']];
/* The words of a row's mark of it. */
const OTHERS_STAGE_MARK = { done: '下読み済み', reading: '下読み中', none: '未下読み' };
function othersStageOfKind(kind) {
  return kind === 'done' || kind === 'stale' ? 'done' : kind === 'queued' || kind === 'running' ? 'reading' : 'none';
}
function othersAiStage(rec, records, nowSecs) {
  return othersStageOfKind(othersAiView(rec, records, nowSecs).kind);
}
/* The AI 下読み filter that applies: `stage` when it is one of the stages, else '' (すべて). */
function othersEffectiveStage(stage) {
  return OTHERS_STAGES.some(([k]) => k === stage) ? stage : '';
}

/* A row's place in its group: what is done last, then the oldest request first (none last), then by number. */
function othersRowOrder(a, b) {
  const done = x => x.state === 'done' ? 1 : 0;
  if (done(a) !== done(b)) return done(a) - done(b);
  if ((a.requestedAt == null) !== (b.requestedAt == null)) return a.requestedAt == null ? 1 : -1;
  if (a.requestedAt !== b.requestedAt && a.requestedAt != null) return a.requestedAt < b.requestedAt ? -1 : 1;
  return (a.number || 0) - (b.number || 0);
}

/* The records as groups, one per repository in name order with case ignored: `{key, label, unregistered, rows}`. The label is
   the repository as GitHub spells it, and `unregistered` is set when adj has no board for it. `repoFilter` narrows to
   one repository (lower case), falling back to all of them when it names none that is here, and `stage` to the records whose AI 下読み
   stands there (see `othersAiStage`; '' is all). A group left with no row is not made. `records` is all of them, for the queue places. */
function othersGroups(records, repoFilter = '', stage = '', nowSecs) {
  const only = othersEffectiveRepo(records, repoFilter);
  const byKey = new Map();
  for (const r of records || []) {
    const key = othersRepoKey(r);
    if (only && key !== only) continue;
    if (stage && othersAiStage(r, records, nowSecs) !== stage) continue;
    if (!byKey.has(key)) byKey.set(key, { key, label: r.repo, unregistered: false, rows: [] });
    const g = byKey.get(key);
    if (r.registered === false) g.unregistered = true;
    g.rows.push(r);
  }
  const groups = [...byKey.values()].sort((a, b) => a.key < b.key ? -1 : a.key > b.key ? 1 : 0);
  for (const g of groups) g.rows.sort(othersRowOrder);
  return groups;
}

/* The chips that narrow the list: one per repository, in name order, with how many records it has. */
function othersRepoChips(records) {
  return othersGroups(records, '').map(g => ({ key: g.key, label: g.label, count: g.rows.length }));
}

/* The chips of the AI 下読み: すべて, then one per stage, with how many records of the repository that applies each has. */
function othersStageChips(records, repoFilter, nowSecs) {
  const only = othersEffectiveRepo(records, repoFilter);
  const here = (records || []).filter(r => !only || othersRepoKey(r) === only);
  const count = key => here.filter(r => othersAiStage(r, records, nowSecs) === key).length;
  return [{ key: '', label: 'すべて', count: here.length }, ...OTHERS_STAGES.map(([key, label]) => ({ key, label, count: count(key) }))];
}

/* Whether finished PRs (`done`, whatever the reason: merged, closed, withdrawn or approved) are left out of the list: `pref` is the
   saved choice, on unless it was turned off (`false`). */
function othersHidesDone(pref) { return pref !== false; }
/* The records the list shows: all of them, or with `hide` none that is done. The chips and the groups are made from these; the rail's
   count (`othersWaiting`) and 新着 are not narrowed by it. */
function othersShown(records, hide) { return hide ? (records || []).filter(r => r.state !== 'done') : (records || []); }

const OTHERS_DONE_WORD = { approved: '承認しました', merged: 'マージされました', closed: '閉じられました', withdrawn: '依頼が取り下げられました' };

/* Where a queued read stands: its 1-based place among the records waiting, by when it was asked, then id. 0 when `records`
   does not hold it (then no number is said). */
function othersQueuePlace(rec, records) {
  const queued = (records || []).filter(r => r.ai?.status === 'queued')
    .sort((a, b) => String(a.ai.startedAt || '') < String(b.ai.startedAt || '') ? -1 : String(a.ai.startedAt || '') > String(b.ai.startedAt || '') ? 1 : a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  return queued.findIndex(r => r.id === rec?.id) + 1;
}

/* What the AI 下読み of a record says, and the one button it offers: `{kind, text, action}`. `kind` is none, queued, running,
   done, stale or failed; `action` is the label of the button (or null), and the button is offered only on a PR that waits on
   the person. A read running for longer than 30 minutes (`nowSecs` says when it is) is a reader that has hung: it is offered
   the same button, since asking again takes it over. A status this page does not know says nothing and offers nothing. */
function othersAiView(rec, records, nowSecs) {
  const ai = rec?.ai;
  const live = ['requested', 'ai-ready', 'pushed'].includes(rec?.state);
  if (!ai) return { kind: 'none', text: '', action: live && rec.state !== 'ai-ready' ? '下読みする' : null };
  // A split proposal says its own words. Its buttons ask for another proposal (`mode`) only while the PR is out of review now: a PR
  // that has become small is read in the usual way, whatever the stored read-through is.
  const split = ai.mode === 'split';
  const asksSplit = split && !!othersOutOfReview(rec) && OTHERS_LIVE.includes(rec?.state);
  const view = (kind, text, action, splitAction) => asksSplit ? { kind, text, action: action && splitAction, mode: 'split' } : { kind, text, action };
  switch (ai.status) {
    case 'queued': {
      const place = othersQueuePlace(rec, records);
      const what = split ? '分割案' : 'AI 下読み';
      return view('queued', place ? `${what}の順番待ち（${place} 番目）` : `${what}の順番待ち`, null, null);
    }
    case 'running': {
      const launched = stampSecs(ai.launchedAt);
      const what = split ? '分割案を作成中' : 'AI 下読み中';
      if (Number.isFinite(nowSecs) && launched != null && nowSecs - launched > OTHERS_HUNG_SECS) {
        return view('hung', `${what}（30 分以上たっています）`, live || rec.state === 'ai-reading' ? 'もう一度 AI 下読み' : null, 'もう一度 分割案');
      }
      return view('running', what, null, null);
    }
    case 'ready': {
      if (ai.stale) {
        const sha = ai.sha ? String(ai.sha).slice(0, 7) : '';
        return view('stale', split ? `分割案あり（前の push 時点${sha ? ` ${sha}` : ''}）` : `下読み済み（前の push 時点${sha ? ` ${sha}` : ''}）`,
          live ? '下読みし直す' : null, '分割案を作り直す');
      }
      // A proposal of a PR that is not out of review now is no read of it: the usual button is offered.
      if (split) return asksSplit ? view('done', '分割案あり', null, null) : { kind: 'done', text: '分割案あり', action: live ? '下読みする' : null };
      const c = ai.counts;
      const parts = [['要注意', c?.attention], ['確認', c?.check], ['気になる', c?.concerns], ['下書き', c?.drafts]].filter(([, n]) => Number.isFinite(n)).map(([w, n]) => `${w} ${n}`);
      return { kind: 'done', text: ['下読み済み', ...parts].join(' · '), action: null };
    }
    case 'failed': {
      // Closed by the person (or a sync): the error is only that, so it is said in words of its own.
      const text = ai.readerClosedAt ? `${split ? '分割案の作成を閉じました' : 'AI 下読みを閉じました'}（途中で止めました）`
        : `${split ? '分割案の作成に失敗しました' : 'AI 下読みに失敗しました'}${ai.error ? `: ${ai.error}` : ''}`;
      return view('failed', text, live ? 'もう一度 AI 下読み' : null, 'もう一度 分割案');
    }
    default:
      return { kind: 'none', text: '', action: null };
  }
}

/* What the latest request of a record asked for: `split` for a split proposal, else `read`. */
function othersReadMode(rec) {
  return rec?.ai?.mode === 'split' ? 'split' : 'read';
}

/* The line a row says about its state: `{cls, text}`, `cls` 'dim' for what asks nothing of the person. `records` gives a
   queued read its place. */
function othersStateLine(rec, records, nowSecs) {
  const ai = othersAiView(rec, records, nowSecs);
  const withAi = text => ai.text ? `${text} · ${ai.text}` : text;
  const rerequest = rec?.rerequest ? 'レビューを頼み直されました' : '';
  switch (rec?.state) {
    case 'requested':
      return { cls: '', text: withAi(`あなたのレビュー待ち${rerequest ? ` · ${rerequest}` : ''}`) };
    case 'ai-reading':
      return { cls: '', text: ai.text || 'AI 下読み中' };
    case 'ai-ready':
      return { cls: '', text: ai.text || '下読み済み' };
    case 'pushed': {
      const n = rec.commitsSinceReview;
      const text = Number.isFinite(n) ? `前回のレビューから +${n} コミット` : '前回のレビューのあとに push されました';
      return { cls: '', text: withAi(rerequest ? `${text} · ${rerequest}` : text) };
    }
    case 'waiting-on-author': {
      const changes = rec.myReview?.state === 'changes-requested';
      return { cls: 'dim', text: `作者の対応待ち — ${changes ? '変更を依頼しました' : 'コメントしました'}` };
    }
    case 'done': {
      const word = OTHERS_DONE_WORD[rec.doneReason];
      return { cls: 'dim', text: `終わった${word ? ` — ${word}` : ''} · 1日で消えます` };
    }
    default:
      return { cls: 'dim', text: String(rec?.state || '') };
  }
}

/* Whether the PR is too large to read, and what makes it so: `{ limit, files }`, `files` being each file whose change is over the
   limit, `{ path, additions, deletions }`, the largest first (then by path), or null. Not counted: a file deleted whole, and a lock
   file, a snapshot or any other generated file (`prDiffIsGenerated`). The total of the PR is not counted. It is judged from the
   files the sync read (`rec.files`): past 1,000 files, from those it has. The row and the read-through in the middle both ask it. */
function othersOutOfReview(rec) {
  const files = (rec?.files || [])
    .filter(f => f && f.change !== 'deleted' && !prDiffIsGenerated(f.path))
    .map(f => ({ path: f.path, additions: Number(f.additions) || 0, deletions: Number(f.deletions) || 0 }))
    .filter(f => f.additions + f.deletions > OTHERS_OUT_OF_REVIEW_LINES)
    .sort((a, b) => (b.additions + b.deletions) - (a.additions + a.deletions) || (a.path < b.path ? -1 : a.path > b.path ? 1 : 0));
  return files.length ? { limit: OTHERS_OUT_OF_REVIEW_LINES, files } : null;
}

/* The row's line for a PR that is out of review: the largest file, and how many more are over the limit. */
function othersOutOfReviewLine(oor) {
  const f = oor?.files?.[0];
  if (!f) return '';
  const more = oor.files.length - 1;
  return `レビュー対象外 · ${f.path}（+${f.additions} −${f.deletions}）${more > 0 ? ` ほか ${more} 件` : ''}`;
}

/* The code-review hub's row: `hub` is the `hub` of the document (absent from an older server). An absent or stopped hub is
   stopped, and says that AI 下読み is unavailable while sync and the list still work. `running`, `queued`, `max`, `startable`
   and `stoppable` are the hub's; when it does not say how many are running, they are counted from the records. `canRead` is whether a read can
   be asked for now: the hub is running and a reader can be opened (the server says; an older one that does not is taken to
   mean that a running hub can). When it cannot, `why` says what is missing, and is the title of the buttons. */
function othersHubView(hub, records) {
  const counted = status => (records || []).filter(r => r.ai?.status === status).length;
  const max = Number.isFinite(hub?.max) && hub.max > 0 ? hub.max : OTHERS_AI_MAX;
  const stopped = !hub || !hub.state || hub.state === 'stopped';
  const canRead = !stopped && (typeof hub.canRead === 'boolean' ? hub.canRead : true);
  const why = !hub ? 'コードレビュー hub はまだありません。AI 下読みは使えません（同期と一覧はそのまま使えます）'
    : stopped ? 'hub が止まっています。AI 下読みは使えません（同期と一覧はそのまま使えます）'
    : !canRead ? 'このターミナルでは読み手を開けません。AI 下読みには terminal.preset の tmux が必要です（同期と一覧はそのまま使えます）' : '';
  return {
    state: stopped ? 'stopped' : String(hub.state),
    running: Number.isFinite(hub?.running) ? hub.running : counted('running'),
    queued: Number.isFinite(hub?.queued) ? hub.queued : counted('queued'),
    max, startable: stopped && !!hub?.startable, stoppable: !stopped && !!hub?.stoppable, canRead, why,
    // The name the hub holds while persona mode is on (src/ui/persona.js draws it).
    ...(hub?.persona ? { persona: hub.persona } : {}),
    // Absent from an older server, which moves no hub.
    ...(hub?.canMove ? { canMove: true } : {}),
  };
}

/* What the confirmation of 「hub を止める」 says: `lead` is what happens, `warnings` are the lines about the readers that run and the
   reads that wait (only those that there are), and `note` is what stays and what changes. */
function othersHubStopText(hubView) {
  const warnings = [];
  if (hubView.running > 0) warnings.push(`AI 下読み中の worker ${hubView.running} 件は止まりません。そのまま読み終えて、下読みを残します（途中で止めるときは、PR ごとに「下読みを閉じる」を使います）。`);
  if (hubView.queued > 0) warnings.push(`順番待ちの ${hubView.queued} 件は、hub をもう一度起動するまで始まりません。`);
  return {
    lead: 'コードレビュー hub が動いている tmux のペインを閉じます。hub は止まります。',
    warnings,
    note: 'PR の記録・下読み・下書き・順番待ちは残ります。下読みの worker からの報告は受信箱に残り、次に起動した hub が読みます。止めているあいだは AI 下読みを頼めません（同期と一覧はそのまま使えます）。次に起動すると、hubAutoResumeHours 以内なら同じ会話を再開します。',
  };
}

/* What a redraw of the list depends on, from the document: the fields the rows show, the last sync, the hub, and the minute
   (times are shown to the minute), so a poll that changes none of them draws nothing. */
function othersSig(doc, nowEst) {
  const recs = (doc?.records || []).map(r => [r.id, r.title, r.author, r.repo, r.registered, r.state, r.doneReason, r.rerequest, r.additions, r.deletions,
    r.changedFiles, othersOutOfReview(r), r.requestedAt, r.commitsSinceReview, r.myReview?.state, r.events, r.ai, r.ai?.stale, r.url, r.received, r.requested, r.draft, r.worker]);
  const ls = doc?.lastSync;
  return JSON.stringify([recs, ls ? [ls.at, ls.complete, ls.truncated, (ls.failed || []).length, ls.error, ls.errorAt, ls.owners, ls.skipped] : null, doc?.hub ?? null,
    Math.floor(nowEst / 60), othersStale(ls, nowEst)]);
}

/* ── on or off per organisation ──
   `p.useReviews` says that some organisation is on, and `p.reviewsOff` names the ones that are off while it is. An older page
   reads the first and keeps the second. `login` is lower case; null or '' (no owner) follows `useReviews`. */
const othersOn = (p, login) => !!p.useReviews && !(p.reviewsOff || []).includes(login);

/* The organisations that have a setting: the registered ones (`orgList`) with an owner, as GitHub has none without. */
const othersRows = orgs => (orgs || []).filter(o => o.login);

/* The two prefs after the box of `login` is set to `on`, with `logins` the rows. A login that has no row now is kept as it
   was. With no row at all the box is `useReviews` itself. */
function othersToggled(p, logins, login, on) {
  const off = p.reviewsOff || [];
  if (!logins.length) return { useReviews: on, reviewsOff: off };
  const kept = off.filter(l => !logins.includes(l));
  const rowsOff = logins.filter(l => l === login ? !on : !othersOn(p, l));
  return rowsOff.length < logins.length
    ? { useReviews: true, reviewsOff: [...kept, ...rowsOff] }
    : { useReviews: false, reviewsOff: kept };
}

/* Whether the last sync left `login` out, because the browser that asked for it had it off. An older binary keeps `skipped`
   but rewrites `owners`, so an owner listed there was searched since. */
function othersSkipped(lastSync, login) {
  return !!login && (lastSync?.skipped || []).includes(login) && !(lastSync.owners || []).includes(login);
}

/* The settings' checkboxes. `known` is false until every repository has been read, as the rows are not all known before that.
   One organisation, or none, is one box that reads as the switch it was. */
function othersSettingsHtml(rows, p, known) {
  const box = (login, checked, label) => `<label><input type="checkbox" data-review-org="${esc(login)}" aria-describedby="display-help"${checked ? ' checked' : ''}${known ? '' : ' disabled'}> ${label}</label>`;
  if (rows.length > 1) return rows.map(o => box(o.login, othersOn(p, o.login), esc(o.name))).join('');
  const only = rows[0]?.login || '';
  return box(only, othersOn(p, only), 'レビュー依頼を使う');
}

/* What is shown in place of the review list, the middle and the PR panel when review requests are off. `name` is the
   organisation's, when there is one to name. */
function othersHiddenHtml(name) {
  return '<div class="wk-empty">'
    + '<div class="tp-ph-head">レビュー依頼は隠しています</div>'
    + `<p class="tp-muted">「設定」の「レビュー」で${name ? ` ${esc(name)} の` : ''}レビュー依頼をオフにしています。そこでオンにすると、ここに一覧が戻ります。</p>`
    + '<div><button type="button" class="btn-m3-tonal" data-action="settings" data-settings-section="reviews">設定を開く</button></div>'
    + '</div>';
}
