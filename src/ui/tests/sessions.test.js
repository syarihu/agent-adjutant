/* The state of a session as the page reads it (src/ui/sessions.js), run with `node --test`. The page's scripts
   share one global scope, so they are loaded into one context the way the browser does. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const ctx = vm.createContext({ state: {}, BASE: '' });
for (const file of ['util.js', 'sessions.js']) {
  vm.runInContext(fs.readFileSync(path.join(__dirname, '..', file), 'utf8'), ctx, { filename: file });
}
const { ledgerState, sessionState, sessionTip, unknownWhy, passedGate, sessionLastText, sessionModel, modelDisplayName, sessionAgentLabel, sessionAgentTip } = ctx;
const table = name => vm.runInContext(name, ctx);
const gateFirst = s => table('gateFirst')(s);
const plain = x => JSON.parse(JSON.stringify(x));

const NOW = 10_000;
// A `data` that is not the page's own `state`, so a restart in progress is not looked up.
const data = { now: NOW, hubs: [], sessions: [] };
const session = (extra = {}) => ({ id: 'w1', kind: 'worker', present: true, hub: 'hub', worktree: '/w/w1', ...extra });
const fresh = { lastActivityAt: NOW - 5 };
const quiet = { lastActivityAt: NOW - 600 };

test('a session with no row is unknown, whatever its window did', () => {
  assert.strictEqual(sessionState(session(fresh), data), 'unknown');
  assert.strictEqual(sessionState(session(quiet), data), 'unknown');
  assert.strictEqual(sessionState(session({ lastActivityAt: null }), data), 'unknown');
  assert.strictEqual(sessionState(session(), data), 'unknown');
});

test('a hub with no row is unknown', () => {
  assert.strictEqual(sessionState(session({ kind: 'hub', id: 'hub' }), data), 'unknown');
});

test('an unreadable ledger and an unknown status word are unknown', () => {
  assert.strictEqual(ledgerState(session({ ...fresh, agentSession: { error: 'boom' } }), data), 'unknown');
  assert.strictEqual(ledgerState(session({ ...fresh, agentSession: { status: 'brand-new' } }), data), 'unknown');
});

test('a running row defers to the pane', () => {
  const agentSession = { status: 'running' };
  assert.strictEqual(ledgerState(session({ ...fresh, agentSession }), data), 'working');
  assert.strictEqual(ledgerState(session({ ...quiet, agentSession }), data), 'idle');
});

test('the other statuses are the ledger\'s own', () => {
  const of = status => ledgerState(session({ ...fresh, agentSession: { status } }), data);
  assert.strictEqual(of('waiting'), 'permission');
  assert.strictEqual(of('idle'), 'done');
  assert.strictEqual(of('done'), 'done');
  assert.strictEqual(of('failed'), 'failed');
});

test('why a state is unknown tells the three causes apart', () => {
  assert.match(unknownWhy(session()), /adjutant setup claude/);
  assert.match(unknownWhy(session()), /adjutant setup agy/);
  assert.strictEqual(unknownWhy(session({ agentSession: { error: 'boom' } })), 'エージェントの状態を読めません');
  assert.strictEqual(unknownWhy(session({ agentSession: { status: 'brand-new' } })), 'エージェントの報告: brand-new');
  assert.strictEqual(unknownWhy(session({ agentSession: { status: 'idle' } })), '');
  const tip = sessionTip(session({ agentSession: { error: 'boom' } }), 'unknown', data);
  assert.ok(tip.includes('エージェントの状態を読めません'));
  assert.ok(!tip.includes('setup'));
  assert.ok(sessionTip(session(), 'unknown', data).includes('setup'));
});

test('every state has its words, icon, pill and row label', () => {
  for (const st of Object.keys(table('STATE_ORDER'))) {
    if (st === 'none' || st === 'pending') continue;
    for (const name of ['STATE_LABEL', 'STATE_ICON']) assert.ok(table(`${name}['${st}']`), `${name} ${st}`);
  }
  for (const st of ['unknown', 'idle']) {
    for (const name of ['STATE_LABEL', 'STATE_ICON', 'STATE_PILL', 'ROW_LABEL']) assert.ok(table(`${name}['${st}']`), `${name} ${st}`);
  }
  assert.strictEqual(table("STATE_LABEL['unknown']"), '状態不明');
});

// my-work.js draws into the page as it loads, so only its tables and pure helpers are cut out of the source
// and evaluated here.
const mySrc = fs.readFileSync(path.join(__dirname, '..', 'my-work.js'), 'utf8');
const cut = re => {
  const m = mySrc.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
vm.runInContext([
  cut(/^const WORK_LISTED = \[[^\]]*\];/m),
  cut(/^const WORK_RUNNING = \[[^\]]*\];/m),
  cut(/^const WORK_GLYPH = \{[\s\S]*?^\};/m),
  cut(/^const WORKS_ON_PERSON = [^\n]*;/m),
].join('\n'), ctx);

test('an unknown session is listed and counted as running, and is neither work on a person nor working', () => {
  assert.ok(table("WORK_LISTED.includes('unknown')"));
  assert.ok(table("WORK_RUNNING.includes('unknown')"));
  assert.deepStrictEqual(plain(table("WORK_GLYPH.unknown")), ['visibility_off', '状態不明']);
  assert.strictEqual(table("WORKS_ON_PERSON({ st: 'unknown' })"), false);
  assert.strictEqual(table("WORKS_ON_PERSON({ st: 'permission' })"), true);
});

test('the row pill of an unknown session does not read as running', () => {
  assert.strictEqual(table("ROW_LABEL['unknown']"), '不明');
  assert.notStrictEqual(table("ROW_LABEL['unknown']"), table("ROW_LABEL['working']"));
});

// openSessionRef reads the page's globals when called; set the ones the scripts above do not define, then put them back.
const openWith = (over, ref = 'w1') => {
  const keys = ['multiBoard', 'view', 'nav', 'go', 'openTaskPanel', 'openTaskDetail', 'onBoard', 'taskOfSession', 'hasSession', 'HUB_REF', 'SESS_REF', 'state'];
  const saved = Object.fromEntries(keys.map(k => [k, ctx[k]]));
  const calls = { go: [], panel: [], detail: [] };
  Object.assign(ctx, {
    multiBoard: true, view: 'board', nav: { board: 'a', task: null }, HUB_REF: 'hub:', SESS_REF: 'session:',
    go: (patch, opts) => calls.go.push([patch, opts]),
    openTaskPanel: (id, pane) => calls.panel.push([id, pane]),
    openTaskDetail: t => calls.detail.push(t.id),
    onBoard: (slug, fn) => fn(),
    taskOfSession: () => null, hasSession: () => true,
    state: { hubs: [{ id: 'hub', slug: 'a' }, { id: 'other', slug: 'b' }], sessions: [session()] },
  }, over);
  try {
    ctx.openSessionRef(ref);
  } finally {
    for (const k of keys) if (saved[k] === undefined) delete ctx[k]; else ctx[k] = saved[k];
  }
  return calls;
};

test('on a board of a resident server a session opens in that board\'s panel, on its terminal', () => {
  const c = openWith({});
  assert.deepStrictEqual(c.panel, [['session:w1', 'term']]);
  assert.strictEqual(c.go.length, 0);
});

test('a session whose hub is another board\'s still opens in the panel it is pressed on', () => {
  const c = openWith({ state: { hubs: [{ id: 'hub', slug: 'b' }], sessions: [session()] } });
  assert.deepStrictEqual(c.panel, [['session:w1', 'term']]);
  assert.strictEqual(c.go.length, 0);
});

test('in 「いまの仕事」 a session opens there, on the board of its hub', () => {
  const c = openWith({ view: 'work', state: { hubs: [{ id: 'hub', slug: 'b' }], sessions: [session()] } });
  assert.strictEqual(c.panel.length, 0);
  assert.strictEqual(c.go.length, 1);
  assert.deepStrictEqual(plain(c.go[0][0]), { board: 'b', view: 'work', task: 'session:w1', pane: 'detail' });
});

test('a board served alone opens the panel, on the terminal only when the session has one', () => {
  assert.deepStrictEqual(openWith({ multiBoard: false }).panel, [['session:w1', 'term']]);
  const c = openWith({ multiBoard: false, hasSession: () => false });
  assert.deepStrictEqual(c.panel, [['session:w1', 'detail']]);
  assert.strictEqual(c.go.length, 0);
});

test('a session that owns a task opens that task\'s panel', () => {
  const c = openWith({ taskOfSession: () => ({ id: 'T-1' }) });
  assert.deepStrictEqual(c.panel, [['T-1', 'term']]);
  assert.strictEqual(c.go.length, 0);
});

// A gate opened at G; `secsStamp` is not loaded here, so the stamps are written out.
const G = Date.UTC(2026, 9, 1) / 1000;
const stampAt = secs => new Date(secs * 1000).toISOString().replace(/[-:]|\.\d{3}/g, '');
const gated = (agentSession, extra = {}) => session({ ...fresh, waiting: { id: 'g1', kind: 'plan', openedAt: stampAt(G), count: 1 }, agentSession, ...extra });

test('a worker went on past its gate only by a status that began after the gate opened', () => {
  const past = (s, secs = G) => passedGate(s, secs, data);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 60 })), true);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 25 })), false);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G - 100 })), false);
  assert.strictEqual(past(gated({ status: 'done', updatedAt: G + 60 })), false);
  assert.strictEqual(past(gated({ status: 'idle', updatedAt: G + 60 })), false);
  assert.strictEqual(past(gated({ status: 'failed', updatedAt: G + 60 })), true);
  assert.strictEqual(past(gated({ status: 'waiting', request: 'Bash: make', updatedAt: G + 60 })), true);
  assert.strictEqual(past(gated({ status: 'waiting', request: 'AskUserQuestion: どちら？', updatedAt: G + 60 })), false);
  assert.strictEqual(past(gated({ status: 'waiting', request: 'ask_question: どちら？', updatedAt: G + 60 })), false);
  assert.strictEqual(table('requestText')(session({ agentSession: { request: 'ask_question: どちら？' } })), '質問しています: どちら？');
  assert.strictEqual(table('requestText')(session({ agentSession: { request: 'ask_question' } })), '質問しています');
  assert.strictEqual(table('permissionLabel')(session({ agentSession: { request: 'ask_question: どちら？' } })), '質問への回答待ち');
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 31 })), true);
  // A prompt typed after the gate opened counts inside the slack; one typed before it, or a worker at rest, does not.
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 5, lastPromptAt: G + 5 })), true);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 5 })), false);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 5, lastPromptAt: G - 10 })), false);
  assert.strictEqual(past(gated({ status: 'done', updatedAt: G + 60, lastPromptAt: G + 60 })), false);
  // A `running` row whose pane went quiet is read as idle, so the worker has not gone on.
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 60 }, quiet)), false);
  assert.strictEqual(past(gated({ status: 'running' })), false);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 60, error: 'boom' })), false);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 60 }, { present: false })), false);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 60 }, { kind: 'hub' })), false);
  assert.strictEqual(past(gated({ status: 'running', updatedAt: G + 60 }), null), false);
  assert.strictEqual(past(null), false);
});

test('a session is read by its gate first unless it went on past it', () => {
  const run = { status: 'running', updatedAt: G + 60 };
  assert.strictEqual(gateFirst(gated(run)), false);
  assert.strictEqual(gateFirst(gated({ status: 'done', updatedAt: G + 60 })), true);
  assert.strictEqual(gateFirst(gated(run, { waiting: { id: 'g1', kind: 'plan', openedAt: 'garbage', count: 1 } })), true);
  assert.strictEqual(gateFirst(gated(run, { waiting: { id: 'g1', kind: 'plan', openedAt: stampAt(G), count: 2 } })), true);
  assert.strictEqual(gateFirst(session()), false);
});

test('a session with a gate it went on past reads by its own state', () => {
  assert.strictEqual(sessionState(gated({ status: 'running', updatedAt: G + 60 }), data), 'working');
  assert.strictEqual(sessionState(gated({ status: 'running', updatedAt: G + 60 }, quiet), data), 'waiting');
  assert.strictEqual(sessionState(gated({ status: 'waiting', request: 'Bash: make', updatedAt: G + 60 }), data), 'permission');
  assert.strictEqual(sessionState(gated({ status: 'done', updatedAt: G + 60 }), data), 'waiting');
  const asks = status => sessionLastText(gated({ status, request: 'Bash: make', updatedAt: G + 60 }), data);
  assert.match(asks('waiting'), /Bash: make/);
  assert.doesNotMatch(asks('done'), /Bash: make/);
});

test('one rule for several gates: past the newest, and every time readable', () => {
  const s = gated({ status: 'running', updatedAt: G + 60 });
  const past = list => table('passedGates')(s, list, data);
  assert.strictEqual(past([G, G + 10]), true);
  assert.strictEqual(past([G, G + 50]), false);
  assert.strictEqual(past([G, null]), false);
  assert.strictEqual(past([]), false);
});

test('a task is past its gates only by the ones that wait on a person', () => {
  const task = { id: 't1' };
  const worker = session({ ...fresh, task: 't1', agentSession: { status: 'running', updatedAt: G + 60 } });
  const run = gates => {
    ctx.state = { gates, sessions: [worker], now: NOW };
    // The page's own lookup is in terminal.js; the task's worker is the only session here.
    ctx.sessionOfTask = t => ctx.state.sessions.find(x => x.task === t.id);
    return table('taskPassedGate')(task, ctx.state);
  };
  const plan = { task: 't1', openedAt: stampAt(G) };
  assert.strictEqual(run([plan]), true);
  assert.strictEqual(run([plan, { task: 't1', wait: false, openedAt: stampAt(G + 300) }]), true);
  assert.strictEqual(run([{ ...plan, answeredByHub: true }]), false);
  assert.strictEqual(run([]), false);
});

test('a task is not past its gates where the session row keeps its gate first', () => {
  const worker = gated({ status: 'running', updatedAt: G + 60 }, { task: 't1', waiting: { id: 'g1', kind: 'plan', openedAt: stampAt(G), count: 2 } });
  ctx.state = { gates: [{ task: 't1', openedAt: stampAt(G) }, { task: 't1', openedAt: stampAt(G + 5) }], sessions: [worker], now: NOW };
  ctx.sessionOfTask = t => ctx.state.sessions.find(x => x.task === t.id);
  assert.strictEqual(table('taskPassedGate')({ id: 't1' }, ctx.state), false);
});

test('a session whose task has no terminal opens that task\'s detail dialog, not the panel', () => {
  const c = openWith({ taskOfSession: () => ({ id: 't1' }), hasSession: () => false, state: { hubs: [{ id: 'hub', slug: 'a' }], sessions: [session()], tasks: [{ id: 't1', title: 'T' }] } });
  assert.deepStrictEqual(c.panel, []);
  assert.deepStrictEqual(c.detail, ['t1']);
});

test('a session whose task has a terminal still opens the panel on it', () => {
  const c = openWith({ taskOfSession: () => ({ id: 't1' }) });
  assert.deepStrictEqual(c.panel, [['t1', 'term']]);
  assert.deepStrictEqual(c.detail, []);
});

test('a session with no task and no terminal keeps the panel', () => {
  const c = openWith({ hasSession: () => false });
  assert.deepStrictEqual(c.panel, [['session:w1', 'detail']]);
  assert.deepStrictEqual(c.detail, []);
});

test('modelDisplayName shortens known Claude model ids and aliases and leaves other names as-is', () => {
  assert.strictEqual(modelDisplayName('Opus 5.5'), 'Opus 5.5');
  assert.strictEqual(modelDisplayName('Opus 4.6 (1M context)'), 'Opus 4.6 (1M context)');
  assert.strictEqual(modelDisplayName('opus'), 'Opus');
  assert.strictEqual(modelDisplayName('sonnet[1m]'), 'Sonnet [1m]');
  assert.strictEqual(modelDisplayName('claude-opus-5-5'), 'Opus 5.5');
  assert.strictEqual(modelDisplayName('claude-opus-4-6[1m]'), 'Opus 4.6 [1m]');
  assert.strictEqual(modelDisplayName('claude-opus-4-20250514'), 'Opus 4');
  assert.strictEqual(modelDisplayName('claude-sonnet-4-5-20250929'), 'Sonnet 4.5');
  assert.strictEqual(modelDisplayName('claude-3-7-sonnet-20250219'), 'Sonnet 3.7');
  assert.strictEqual(modelDisplayName('claude-3-5-sonnet-latest'), 'Sonnet 3.5');
  assert.strictEqual(modelDisplayName('claude-3-opus-20240229'), 'Opus 3');
  assert.strictEqual(modelDisplayName('us.anthropic.claude-sonnet-4-5-20250929-v1:0'), 'Sonnet 4.5');
  assert.strictEqual(modelDisplayName('claude-opus-4-5@20251101'), 'Opus 4.5');
  assert.strictEqual(modelDisplayName('gpt-5-codex'), 'gpt-5-codex');
  assert.strictEqual(modelDisplayName('gemini-2.5-pro'), 'gemini-2.5-pro');
  assert.strictEqual(modelDisplayName('o3'), 'o3');
  assert.strictEqual(modelDisplayName('  '), '');
  assert.strictEqual(modelDisplayName(null), '');
});

test('sessionModel, sessionAgentLabel and sessionAgentTip follow live -> saved precedence and include raw ids in tooltips', () => {
  assert.strictEqual(sessionModel({ present: true, model: 'sonnet', agentSession: { model: 'Opus 5.5' } }), 'Opus 5.5');
  assert.strictEqual(sessionModel({ present: true, model: 'claude-opus-5-5', agentSession: {} }), 'claude-opus-5-5');
  assert.strictEqual(sessionModel({ present: false, model: 'claude-opus-5-5', agentSession: { model: 'Opus 5.5' } }), 'claude-opus-5-5');
  assert.strictEqual(sessionModel({ present: true, model: '  ', agentSession: { model: ' ' } }), '');

  assert.strictEqual(sessionAgentLabel({ present: true, agent: 'claude', agentSession: { model: 'Opus 5.5' } }), 'claude / Opus 5.5');
  assert.strictEqual(sessionAgentLabel({ present: true, agent: 'claude', model: 'claude-opus-5-5' }), 'claude / Opus 5.5');
  assert.strictEqual(sessionAgentLabel({ present: true, agent: 'codex', model: 'gpt-5-codex' }), 'codex / gpt-5-codex');
  assert.strictEqual(sessionAgentLabel({ present: true, agent: 'agy' }), 'agy');

  assert.strictEqual(sessionAgentTip({ present: true, agent: 'claude', agentSession: { model: 'Opus 5.5' } }), 'claude / Opus 5.5');
  assert.strictEqual(sessionAgentTip({ present: true, agent: 'claude', model: 'claude-opus-5-5' }), 'claude / Opus 5.5 (claude-opus-5-5)');
  assert.strictEqual(sessionAgentTip({ present: true, agent: 'agy' }), '');

  const tip = sessionTip(session({ agent: 'claude', model: 'claude-opus-5-5' }), 'working', data);
  assert.ok(tip.includes('claude / Opus 5.5 (claude-opus-5-5)'), tip);
});

// ── the checkpoint buttons: only what the board decided ──────────────

const checkpointOf = s => table('checkpointOf')(s);
const canCheckpointClose = s => table('canCheckpointClose')(s);
const checkpointPending = s => table('checkpointPending')(s);
const canStartFromCheckpoint = s => table('canStartFromCheckpoint')(s);
const checkpointWaitTitle = s => table('checkpointWaitTitle')(s);

test('「状態を保存して閉じる」 is offered only to a running worker the board says can be asked', () => {
  assert.strictEqual(canCheckpointClose(session({ checkpoint: { canRequest: true } })), true);
  assert.strictEqual(canCheckpointClose(session()), false);
  assert.strictEqual(canCheckpointClose(session({ checkpoint: { canRequest: false, pending: true } })), false);
  // A stopped session has no tab to close, whatever the board once said.
  assert.strictEqual(canCheckpointClose(session({ present: false, checkpoint: { canRequest: true } })), false);
  // A hub has no checkpoint: it is not a worker with a task record.
  assert.strictEqual(canCheckpointClose(session({ kind: 'hub', checkpoint: { canRequest: true } })), false);
  assert.strictEqual(checkpointOf(null), null);
  assert.strictEqual(canCheckpointClose(null), false);
});

test('「チェックポイントから再開」 is offered only to a stopped worker the board says can be started', () => {
  const stopped = extra => session({ present: false, ...extra });
  assert.strictEqual(canStartFromCheckpoint(stopped({ checkpoint: { canStart: true } })), true);
  assert.strictEqual(canStartFromCheckpoint(stopped()), false);
  assert.strictEqual(canStartFromCheckpoint(session({ checkpoint: { canStart: true } })), false);
  assert.strictEqual(canStartFromCheckpoint(null), false);
});

test('a pending request says what it waits on', () => {
  assert.strictEqual(checkpointPending(session({ checkpoint: { pending: true } })), true);
  assert.strictEqual(checkpointPending(session()), false);
  assert.match(checkpointWaitTitle(session({ checkpoint: { pending: true } })), /書くのを待っています/);
  assert.match(checkpointWaitTitle(session({ checkpoint: { pending: true, written: true } })), /ターンが終わりしだい/);
});

test('a checkpoint action is busy per session, not for the whole page', () => {
  const key = (act, s) => table('checkpointBusyKey')(act, s);
  const a = session({ id: 'worker-a' });
  const b = session({ id: 'worker-b' });
  assert.notStrictEqual(key('checkpoint-close', a), key('checkpoint-close', b));
  assert.notStrictEqual(key('checkpoint-close', a), key('checkpoint-start', a));
  assert.strictEqual(key('checkpoint-close', a), key('checkpoint-close', a));
});

test('a checkpoint warning from the board is read as text, and nothing else is', () => {
  const warn = data => table('checkpointWarningOf')(data);
  assert.strictEqual(warn({ checkpointWarning: ' could not be marked ' }), 'could not be marked');
  assert.strictEqual(warn({ checkpointWarning: null }), '');
  assert.strictEqual(warn({ checkpointWarning: 3 }), '');
  assert.strictEqual(warn({}), '');
  assert.strictEqual(warn(null), '');
});

test('what a session asks is told apart as a question, a permission or input', () => {
  const of = (request, prompt) => plain(table('askOf')(session({ ...(request ? { agentSession: { request } } : {}), ...(prompt ? { prompt } : {}) })));
  assert.deepStrictEqual(of('AskUserQuestion: どちら？'), { kind: 'question', text: 'どちら？' });
  assert.deepStrictEqual(of('ask_question'), { kind: 'question', text: '' });
  assert.deepStrictEqual(of('Bash: make'), { kind: 'permission', text: 'Bash: make' });
  // The ledger's request goes before what the pane shows.
  assert.deepStrictEqual(of('Bash: make', { kind: 'choice', question: 'どれ？' }), { kind: 'permission', text: 'Bash: make' });
  assert.deepStrictEqual(of('', { kind: 'choice', question: 'どれ？' }), { kind: 'question', text: 'どれ？' });
  assert.deepStrictEqual(of('', { kind: 'choice' }), { kind: 'question', text: '' });
  assert.deepStrictEqual(of('', { kind: 'permission', detail: ['Bash', 'make'] }), { kind: 'permission', text: 'Bash: make' });
  assert.deepStrictEqual(of('', { kind: 'permission', detail: ['Bash'] }), { kind: 'permission', text: '' });
  assert.deepStrictEqual(of(''), { kind: 'input', text: '' });
  assert.deepStrictEqual(plain(table('askOf')(null)), { kind: 'input', text: '' });
});
