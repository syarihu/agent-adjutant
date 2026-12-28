/* What the page knows of a session: its state, the words that name it, the board it belongs to. A session opens in
   the task panel, as a task does (task-panel.js), in 「いまの仕事」 or over a board. Mostly pure (it reads `state` and
   returns). What can be done to a session is in session-actions.js. */

/* A `running` row whose tmux window has been quiet this long reads as idle (seconds; window_activity
   is the only clock there is, so this is a guess at what "quiet" means). Only a row that says
   running is read this way: with no row the window's activity says nothing, since a resize redraws it. */
const IDLE_AFTER_SECS = 60;
/* The phases at which a worker that is gone has finished rather than stopped (see stuckOf). */
const FINISHED_PHASES = ['pr', 'pr-bots', 'review', 'report', 'merge'];
/* What a `permission` session is called where it is drawn from its own session. The ledger's
   `waiting` also covers other dialogs the agent asks, so it is 許可待ち only with a request to
   say what is asked; the tables below hold the neutral word, for where there is no session. */
const PERMISSION_LABELS = { question: '質問への回答待ち', permission: '許可待ち', input: '入力待ち' };
const permissionLabel = s => PERMISSION_LABELS[askOf(s).kind];
/* A question the agent asks with its AskUserQuestion (Claude Code) or ask_question (Antigravity)
   tool reaches the ledger as a permission request whose text starts with one of these
   (src/transport/cli/hook.rs, tool_summary / agy_tool_summary). */
const QUESTION_TOOLS = ['AskUserQuestion', 'ask_question'];
const questionToolOf = request => QUESTION_TOOLS.find(t => request === t || request.startsWith(`${t}: `)) || null;
const isQuestion = s => !!questionToolOf(s?.agentSession?.request || '');
/* The question in the request of a question tool, '' when it carries none; null when the request is not one. */
const questionOf = request => {
  const tool = questionToolOf(request);
  return tool ? request.slice(tool.length + 2).trim() : null;
};
/* What a waiting session asks: `{ kind: 'question' | 'permission' | 'input', text }`, `text` without the tool's name and
   maybe ''. The ledger's request goes first; the prompt on the pane tells only when there is none. */
const askOf = s => {
  const request = s?.agentSession?.request || '';
  if (request) {
    const question = questionOf(request);
    return question === null ? { kind: 'permission', text: request } : { kind: 'question', text: question };
  }
  const p = s?.prompt;
  if (p?.kind === 'choice') return { kind: 'question', text: p.question || '' };
  if (p?.kind === 'permission') return { kind: 'permission', text: p.detail?.length >= 2 ? `${p.detail[0]}: ${p.detail[1]}` : '' };
  return { kind: 'input', text: '' };
};
/* Seconds a status change must follow a gate's opening to count as the worker going on past it: the PostToolUse of
   `adj gate open` itself, after a permission prompt or a hub wake-up, lands a few seconds after, and a person rarely
   types an answer within half a minute. */
const GATE_PASSED_SLACK_SECS = 30;
/* Whether a worker went on past the gate opened at `openedSecs` without an answer: the page reads it as working, waiting
   on a permission, or failed (so a `running` row whose pane went quiet is not), and that status began after the gate
   opened, or the person typed a prompt after it. False whenever anything is missing or unreadable, so the gate comes first; false for a question asked in the
   terminal (the gate's own question, asked there too); false for a hub, whose gates are its questions for the person. */
function passedGate(s, openedSecs, data = state) {
  if (!s || s.kind === 'hub' || !s.present) return false;
  const a = s.agentSession;
  if (!a || a.error) return false;
  const st = ledgerState(s, data);
  if (!['working', 'permission', 'failed'].includes(st)) return false;
  if (st === 'permission' && isQuestion(s)) return false;
  if (!Number.isFinite(openedSecs)) return false;
  // The slack guards against the PostToolUse of `adj gate open` itself; a prompt the person typed after the gate opened
  // is past it however soon (the status then never moves again during that turn). Only a typed prompt sets `lastPromptAt`.
  return (Number.isFinite(a.updatedAt) && a.updatedAt > openedSecs + GATE_PASSED_SLACK_SECS)
    || (Number.isFinite(a.lastPromptAt) && a.lastPromptAt > openedSecs);
}
/* The one rule for several gates: the worker has to be past the newest, and one without a readable time (or no gate at
   all) leaves the gate first. */
const passedGates = (s, openedSecsList, data = state) =>
  openedSecsList.length > 0 && openedSecsList.every(Number.isFinite) && passedGate(s, Math.max(...openedSecsList), data);
/* `passedGates` as the row reads it: several gates on the session keep its gate first, so the lines that say what the
   worker does (the now line, the card, the panel) agree with the row. */
const sessionPassedGates = (s, openedSecsList, data = state) =>
  passedGates(s, openedSecsList, data) && !(s?.waiting && gateFirst(s, data));
/* Whether the session's gate is what it waits on first. With more than one gate only the oldest time is known,
   so the gate stays first. */
const gateFirst = (s, data = state) => !!s?.waiting && !(s.waiting.count <= 1 && passedGates(s, [stampSecs(s.waiting.openedAt)], data));
/* Whether the task's worker went on past all the task's open gates that wait on a person (not a record, not one the hub answers) (see `sessionPassedGates`); false with no open gate. */
const taskPassedGate = (task, data = state) => !!task && sessionPassedGates(sessionOfTask(task),
  (data.gates || []).filter(g => g.wait !== false && !g.answeredByHub && g.task === task.id && (!task._slug || g._slug === task._slug)).map(g => stampSecs(g.openedAt)), data);
/* What the agent asks, in a sentence: a question, or the permission for a tool. Plain text. */
const requestText = s => {
  const request = s?.agentSession?.request || '';
  const question = questionOf(request);
  if (question === null) return `許可を求めています: ${request}`;
  return question ? `質問しています: ${question}` : '質問しています';
};
const STATE_ORDER = { waiting: 0, permission: 1, stopped: 2, restarting: 2, failed: 2, idle: 3, done: 3, unknown: 3, working: 4, ended: 5, none: 6 };
const STATE_LABEL = {
  waiting: '確認待ち', permission: '入力待ち', done: '待機中', failed: 'エラー（API）', stopped: '停止', idle: '待機中（出力なし）', unknown: '状態不明', working: '作業中', ended: '終了', none: 'セッションなし',
  pending: '起動を依頼中…', restarting: '再起動しています…',
};
const STATE_ICON = {
  waiting: 'help', permission: 'front_hand', done: 'hourglass_empty', failed: 'error', stopped: 'error', idle: 'hourglass_empty', unknown: 'visibility_off', working: 'play_circle', ended: 'check_circle', none: 'remove_circle_outline', pending: 'hourglass_top', restarting: 'autorenew',
};
const STATE_PILL = {
  waiting: 'pill-warn', permission: 'pill-warn', done: 'pill-neutral', failed: 'pill-err', stopped: 'pill-err', idle: 'pill-neutral', unknown: 'pill-neutral', working: 'pill-good', ended: 'pill-blue', none: 'pill-neutral', restarting: 'pill-neutral',
};
/* A row's state in the few words it has room for. A quiet window is running too: it only has
   the neutral pill (STATE_PILL), so it is not taken for one that is writing. A session whose
   state is not known is not called running at all. */
const ROW_LABEL = { waiting: '入力待ち', permission: '入力待ち', done: '待機', failed: 'エラー', stopped: '停止', idle: '稼働', unknown: '不明', working: '稼働', ended: '終了', restarting: '再起動' };

const hubOfSession = s => s.kind === 'hub' ? s.id : s.hub;

/* The one place that decides which board a session belongs to. A worker's `hub` names a
   `hubs[]` entry, and that entry's slug is its board: `/b/<slug>` on the resident server.
   Its base is the one a request about it goes to. The terminal socket is not: it stays on this
   page's board, which lists every linked worktree's session, while a parent-task hub's slug
   may be missing from the resident server's address book. */
function boardOfSession(s) {
  const hubId = hubOfSession(s);
  const hub = (state.hubs || []).find(h => h.id === hubId) || null;
  const base = state.resident && hub?.slug ? `/b/${hub.slug}` : BASE;
  return { hubId, hub, slug: hub?.slug || null, base, own: base === BASE };
}

/* The functions below read `data`, a state: the page's own, or one repository's part of 「すべて」,
   where a hub's id is only its repository's. */
function sessionActivity(s, data = state) {
  return data.now != null && s.lastActivityAt != null && data.now - s.lastActivityAt >= IDLE_AFTER_SECS
    ? 'idle' : 'working';
}

/* The agent ledger's statuses this page knows, as its states. */
const AGENT_STATES = { running: 'working', waiting: 'permission', idle: 'done', done: 'done', failed: 'failed' };

/* What the agent's hooks say, as a state of this page, or null when there is no row, the ledger
   could not be read, or the status is one this page does not know. */
function agentStateOf(s) {
  const a = s.agentSession;
  if (!s.present || !a || a.error) return null;
  return Object.hasOwn(AGENT_STATES, a.status) ? AGENT_STATES[a.status] : null;
}

/* The state of a session that runs: the ledger's, except `running`, which defers to the pane. No
   hook fires when a turn is interrupted with Esc, so a row can stay `running` long after the agent
   stopped; the pane going quiet is what tells (on tmux). With no usable row it is `unknown`, not
   a guess from the pane: opening a terminal resizes it, and the redraw counts as activity. */
function ledgerState(s, data) {
  const st = agentStateOf(s);
  if (!st) return 'unknown';
  return st === 'working' ? sessionActivity(s, data) : st;
}

/* Why a running session's state is not known, as plain text, or empty when it is. Three causes,
   told apart: no row (the agent's hooks never reached the ledger), a ledger that could not be
   read, and a status word this page does not know. */
function unknownWhy(s) {
  if (!s?.present || agentStateOf(s)) return '';
  const a = s.agentSession;
  if (!a) return 'エージェントのフックから何も届いていないため、作業中か入力待ちか分かりません。adjutant が起動した Claude Code は「セッションを再起動」で、それ以外は `adjutant setup claude` / `adjutant setup codex` / `adjutant setup agy` のあとに起動し直すとフックが届きます。';
  if (a.error) return 'エージェントの状態を読めません';
  return `エージェントの報告: ${a.status}`;
}

/* What the agent's hooks say beyond its state, as plain text (escaped where it is drawn), or
   empty when they say nothing. */
function agentText(s, data = state) {
  const a = s.agentSession;
  if (!s.present || !a) return '';
  if (a.error) return unknownWhy(s);
  const parts = [];
  if (agentStateOf(s) === 'permission' && (a.request || s.prompt)) parts.push(a.request ? requestText(s) : (typeof workPromptText === 'function' ? workPromptText(s.prompt, s) : ''));
  // What the row says it is: a `running` the pane has gone quiet on is not doing the tool.
  else if (a.activity && ledgerState(s, data) === 'working') parts.push(a.activity);
  const subs = a.subagents?.length || 0;
  if (subs > 0) parts.push(`サブエージェント ${subs}`);
  if (a.pending) parts.push('ターンは終わり、サブエージェントの終了待ち');
  return parts.join(' · ');
}

/* waiting / permission / stopped / idle / done / failed / working / unknown / ended, or none for a worktree that has no session. The
   record says a worker is gone but not why, so a worker that is gone at a phase where its work
   is done reads as ended, as its card does. */
function sessionState(s, data = state) {
  if (data === state && restartingNow(s)) return 'restarting';
  if (gateFirst(s, data)) return 'waiting';
  return restingState(s, data);
}

/* `sessionState` without the gate: whether the session is running, stopped or finished, which a
   session that waits on a gate is too. A worker can go on past a gate (answered in its terminal); it is then read by
   its own state, see `gateFirst`. */
function restingState(s, data = state) {
  if (s.kind === 'hub') {
    if (s.present) return ledgerState(s, data);
    // A parent-task hub none of whose checkouts report to it any more is finished.
    const h = (data.hubs || []).find(x => x.id === s.id);
    return h && h.parent && !h.children ? 'ended' : 'stopped';
  }
  if (s.present) return ledgerState(s, data);
  if (s.stale) return FINISHED_PHASES.includes(s.phase) ? 'ended' : 'stopped';
  return s.conversation ? 'ended' : 'none';
}

/* What a row and the panel's head call a session: the hub's name, or the worktree's directory. */
function sessionKey(s, data = state) {
  if (s.kind === 'hub') {
    const h = (data.hubs || []).find(x => x.id === s.id);
    return h ? hubShortName(h) : s.id;
  }
  return baseName(s.worktree) || s.id;
}

/* What a row and the panel's head title a session with: `title` is the repository's name for its
   hub, the parent task's title for a parent-task hub and the task's title for a worker, empty
   while it is not known; `key` is what sits beside it (the hub's key, the worktree's name).
   `ask` lets a worker's task be asked of its own board, which the rows never do themselves. */
function sessionTitle(s, ask = false, data = state) {
  if (s.kind === 'hub') {
    const h = (data.hubs || []).find(x => x.id === s.id);
    if (!h) return { key: '', title: '' };
    return { key: h.parent ? h.key || '' : '', title: hubTitle(h, data) || '' };
  }
  return { key: sessionKey(s, data), title: s.taskTitle || boardTaskTitle(s, ask) };
}

/* The words of the row's main line: the title with its key beside it, or the key alone while
   there is no title. The key is left out when it would only repeat the text. */
function sessionLabel(s, ask = false, data = state) {
  const { key, title } = sessionTitle(s, ask, data);
  const text = title || sessionKey(s, data);
  return { tag: key && key !== text ? key : '', text };
}

function lastOutputText(s, data = state) {
  if (data.now == null || s.lastActivityAt == null) return null;
  return agoLabel(minutesSince(s.lastActivityAt, data.now));
}

/* `s` as the list and the address name it: a session of 「すべて」 is told apart by the board it
   was read from, since a worker's id is only its repository's. */
const sessionRef = s => s._slug ? `${s._slug}/${s.id}` : s.id;

/* ── What the page keeps of sessions ── */
const sessView = {
  starts: [],        // sessions this page asked a hub for and has not seen start (sessions-start.js)
  dismissed: [],     // pending rows closed on this page, by key
  boards: {},        // slug -> { data, at, key, loading, error }: other boards' state, read for titles
  git: null,         // { id, at, data, error, loading }: the panel's session's git state (sessions-side.js)
  lastMsg: null,     // { key, data, error, loading }: the whole last message the expanded view asked for, for one message (sessions-side.js)
  screens: {},       // session id -> { lines, at }: the last lines this page saw of its terminal
};
const sessEl = id => document.getElementById(id);

/* The tmux pane is gone once the agent exits, so what the person last saw of it exists only in
   this page: kept, for the panel over a session that is not running. */
function keepScreen(rec) {
  const lines = rec.term?.snapshot?.() || [];
  if (lines.length) sessView.screens[rec.sessionId] = { lines, at: state.now };
}

/* What the task panel opens `session:<id>` as: a hub is the hub's, a worker whose task is on the
   board is that task (`taskOfSession`), and any other session stays itself. Other refs are returned as they are. */
function panelRefOf(id) {
  const s = sessOfRef(id);
  if (!s) return id;
  if (s.kind === 'hub') return HUB_REF + s.id;
  // The work view opens a worker on this board when the board of its task is not served: a bare task
  // id here would be the repository's own task of that id.
  if (view === 'work' && s.task && boardOfSession(s).slug && boardOfSession(s).slug !== nav.board) return id;
  const t = taskOfSession(s);
  return t ? t.id : id;
}

/* A session, in the panel over the board it is pressed on: its task when it has one, else the hub or itself, as a task's card
   opens it, and the board stays. Called while 「いまの仕事」 is showing on a resident server, it opens there instead, on the
   board its hub belongs to, as that view has no board of its own to open the panel over. In 「すべて」 a session is another board's, told
   apart by the board it was read from. */
function openSessionRef(ref) {
  const s = (state.sessions || []).find(x => sessionRef(x) === ref);
  if (!s) return;
  const owned = taskOfSession(s);
  const subject = s.kind === 'hub' ? HUB_REF + s.id : owned ? owned.id : SESS_REF + s.id;
  if (multiBoard && view === 'work')
    return go({ board: s._slug || boardOfSession(s).slug || nav.board, view: 'work', task: subject, pane: 'detail' }, { replace: subject === nav.task });
  if (hasSession(s)) return openTaskPanel(subject, 'term');
  // With no terminal to open, a task is read in its detail dialog; the hub or the session with no task keeps the panel.
  // In 「すべて」 that is the board its card is on, whose state the dialog reads.
  if (s.kind !== 'hub' && owned) return onBoard(owned._slug, () => openTaskDetail((state.tasks || []).find(t => t.id === owned.id) || owned));
  openTaskPanel(subject, 'detail');
}

/* A worker's task title when the server did not give one. The task of another board is not in
   this page's state: asked of that board once (when `ask`), and remembered. */
function boardTaskTitle(s, ask) {
  if (!s.task) return '';
  // 「すべて」 holds every board's tasks, told apart by the board they came from.
  if (scopeAll()) return (state.tasks || []).find(t => t.id === s.task && t._slug === s._slug)?.title || '';
  const own = (state.tasks || []).find(t => t.id === s.task);
  if (own) return own.title || '';
  const b = boardOfSession(s);
  if (b.own || !b.slug) return '';
  const known = sessView.boards[b.slug];
  if (!known) {
    if (ask) loadSideBoard(b.slug, b.base);
    return '';
  }
  return (known.data?.tasks || []).find(t => t.id === s.task)?.title || '';
}

/* A row's tooltip: the whole title, where the worktree is, the tab's own title when it says
   something else, and how the session is. */
function sessionTip(s, st, data = state) {
  const { title } = sessionTitle(s, false, data);
  const where = s.kind === 'hub' ? '' : `${sessionKey(s, data)}${s.branch ? ` (${s.branch})` : ''}`;
  const who = sessionAgentTip(s);
  const sub = st ? [STATE_LABEL[st], s.present ? lastOutputText(s, data) : null].filter(Boolean).join(' · ') : '';
  // The ledger's own word, as it was written: only here and in the panel, and never as a class.
  const said = s.present && s.agentSession?.status ? `エージェントの報告: ${s.agentSession.status}` : '';
  const noRow = s.present && !s.agentSession ? unknownWhy(s) : '';
  return [title, where, s.title && s.title !== title && s.kind !== 'hub' ? s.title : '', who, sub, agentText(s, data), said, noRow].filter(Boolean).join('\n');
}

/* What a row says under its title: what it asks permission for, else the last line the session
   wrote, else what the agent's hooks say (which is all an iTerm2 row has), else when it last
   wrote. The sub-agents are counted whichever of them it was. */
function sessionLastText(s, data) {
  const asks = !gateFirst(s, data) && agentStateOf(s) === 'permission' && s.agentSession.request;
  const when = s.present ? lastOutputText(s, data) : null;
  const n = s.present ? s.agentSession?.subagents?.length || 0 : 0;
  const counted = n > 0 ? `サブエージェント ${n}` : '';
  // `agentText` has the count in it already; the others do not.
  const add = text => counted ? `${text}${text ? ' · ' : ''}${counted}` : text;
  if (asks) return add(requestText(s));
  if (s.lastLine) return add(s.lastLine);
  return agentText(s, data) || add(when ? `最後の出力: ${when}` : '');
}

/* The raw model string of a session: what the live ledger row reports when present, else the
   model resolved by the server from the saved session or runner template. Blank strings count
   as absent. */
function sessionModel(s) {
  if (!s) return '';
  const live = s.present ? s.agentSession?.model : '';
  return (typeof live === 'string' && live.trim()) || (typeof s.model === 'string' && s.model.trim()) || '';
}

/* Turn a known Claude model id (or short alias) into a short display name like `Opus 5.5`
   so narrow rows do not repeat `claude / claude-...` or lose the version to a date suffix.
   Already-formatted display names (`Opus 4.6`, `Opus 4.6 (1M context)`) and non-Claude ids
   (`gpt-5-codex`, `gemini-2.5-pro`) pass through unchanged. */
function modelDisplayName(raw) {
  const text = typeof raw === 'string' ? raw.trim() : '';
  if (!text) return '';
  const cap = w => w[0].toUpperCase() + w.slice(1).toLowerCase();
  const alias = text.match(/^(opus|sonnet|haiku)(\[[^\]]+\])?$/i);
  if (alias) return alias[2] ? `${cap(alias[1])} ${alias[2]}` : cap(alias[1]);
  const claude = text.match(
    /^(?:(?:[a-z0-9-]+\.)*anthropic\.)?claude-(?:(\d{1,2})(?:-(\d{1,2}))?-(opus|sonnet|haiku)|(opus|sonnet|haiku)-(\d{1,2})(?:-(\d{1,2}))?)(?:[-@]\d{8}|-latest)?(?:-v\d+:\d+)?(\[[^\]]+\])?$/i,
  );
  if (!claude) return text;
  const family = cap(claude[3] || claude[4]);
  const major = claude[1] || claude[5];
  const minor = claude[2] || claude[6];
  const suffix = claude[7] ? ` ${claude[7]}` : '';
  return `${family} ${minor ? `${major}.${minor}` : major}${suffix}`;
}

/* How a session's agent and model read together: `claude / Opus 5.5`, or the agent alone
   when no model is known. */
function sessionAgentLabel(s) {
  if (!s) return '';
  const agent = typeof s.agent === 'string' ? s.agent.trim() : '';
  const model = modelDisplayName(sessionModel(s));
  if (agent && model) return `${agent} / ${model}`;
  return agent || model;
}

/* Full agent/model text for tooltips when a model is known (empty when only the agent is
   shown). When a model id was shortened to a display name, keeps the raw id beside it. */
function sessionAgentTip(s) {
  const raw = sessionModel(s);
  if (!raw) return '';
  const agent = typeof s.agent === 'string' ? s.agent.trim() : '';
  const display = modelDisplayName(raw);
  const modelPart = display !== raw ? `${display} (${raw})` : raw;
  return agent ? `${agent} / ${modelPart}` : modelPart;
}

/* What the board decided about a worker's checkpoint (`sessions[].checkpoint`, board::view::sessions): the page draws a
   button only where the board says it can be followed, and never works it out from the session's own fields.
   「状態を保存して閉じる」 asks the worker to write its state into the task record and closes its tab once it has;
   「チェックポイントから再開」 starts a new conversation from what it wrote. */
const checkpointOf = s => (s && s.kind === 'worker' && s.checkpoint) || null;
const canCheckpointClose = s => !!s?.present && !!checkpointOf(s)?.canRequest;
const checkpointPending = s => !!checkpointOf(s)?.pending;
const canStartFromCheckpoint = s => !!s && !s.present && !!checkpointOf(s)?.canStart;
/* 「別のエージェントに引き継ぐ…」: offered where the board says the task can be moved, now or after the worker has saved its state. */
const canMoveSession = s => !!(checkpointOf(s)?.canMove || checkpointOf(s)?.canSaveAndMove);
/* What the board says when a start used a saved checkpoint and could not mark it used (`checkpointWarning` of the resume, restart and
   start-from-checkpoint answers): the same note would be offered again. '' when there is none. */
const checkpointWarningOf = data => (data && typeof data.checkpointWarning === 'string' ? data.checkpointWarning.trim() : '');
/* The busy key of a checkpoint action on one session: per session, so asking worker B is not dropped while worker A's request is in flight. */
const checkpointBusyKey = (act, s) => `${act}-${boardOfSession(s).slug}/${s.id}`;
/* What is waited for, and what follows it: the tab closing, or the task going to `nextAgent`. */
const checkpointWaitLabel = s => checkpointOf(s)?.nextAgent ? '保存して引き継ぐ待ち' : '保存して閉じる待ち';
/* And what it waits on: the note, or, once it is written, the end of the worker's turn. */
const checkpointWaitTitle = s => {
  const { written, nextAgent } = checkpointOf(s) || {};
  const then = nextAgent ? `${nextAgent} に引き継ぎます` : 'タブを閉じます';
  return written
    ? `チェックポイントは書かれました。worker のターンが終わりしだい${then}`
    : `worker がチェックポイントを書くのを待っています。${nextAgent ? `ターンが終わると${then}。` : ''}30 分書かれなければ取り下げます`;
};

/* The element `html` makes. */
const htmlNode = html => {
  const t = document.createElement('template');
  t.innerHTML = html.trim();
  return t.content.firstElementChild;
};
