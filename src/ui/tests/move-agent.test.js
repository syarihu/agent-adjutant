/* 「別のエージェントに引き継ぐ…」: the button, the dialog, what is posted and the pending pill, run with `node --test`. The
   functions are cut out of the page's own sources. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
const cut = (name, re) => {
  const m = read(name).match(re);
  assert.ok(m, `not found in ${name}: ${re}`);
  return m[0];
};

/* Elements that keep what the code writes and run the listeners it adds. */
const els = {};
const el = id => (els[id] ||= {
  id, hidden: false, disabled: false, textContent: '', innerHTML: '', value: '', returnValue: '', open: false, listeners: {},
  addEventListener(type, fn) { this.listeners[type] = fn; },
  showModal() { this.open = true; },
});

const posts = [];
const notices = [];
let answer = {};
let refreshed = 0;
const roles = { roles: [{ role: 'worker', options: ['claude', 'codex', 'mine'].map(name => ({ name, registered: true })) }] };
const ctx = vm.createContext({
  state: { sessions: [] }, sessBusy: new Set(), panelTerm: {}, workTerm: {}, enc: encodeURIComponent,
  sessEl: el, document: { getElementById: el },
  boardOfSession: () => ({ slug: 'own', base: '/b/own' }), restartKey: s => `own/${s.id}`, stateNow: () => ctx.state, sessionKey: s => s.id, baseName: p => p.split('/').pop(),
  restartingNow: s => !!s.restarting, restingState: () => 'idle', sessionActivity: s => s.activity || '', kindOf: k => [k],
  canResume: () => false, canRestart: () => false, linkedWorktree: () => true, boardTerminalReady: () => false,
  note: (...a) => notices.push(a), showSessNotice: (...a) => notices.push(a), warnCheckpoint() {}, refresh: async () => { refreshed++; },
  boardApi: async (base, p, o) => {
    if (p === '/api/roles') return roles;
    posts.push([base, p, o.method, JSON.parse(o.body)]);
    if (answer instanceof Error) throw answer;
    return answer;
  },
  sessAct: async (key, label, fn) => {
    if (ctx.sessBusy.has(key)) return;
    ctx.sessBusy.add(key);
    try { await fn(); } catch (e) { notices.push([`${label}: ${e.message}`, true]); } finally { ctx.sessBusy.delete(key); }
  },
});
vm.runInContext(read('util.js'), ctx);
vm.runInContext(read('agent-choice.js'), ctx);
vm.runInContext([
  cut('sessions.js', /^const checkpointOf = [\s\S]*?(?=^\/\* The element `html` makes)/m),
  cut('session-actions.js', /^function sessionButtons[\s\S]*?^}/m),
  cut('session-actions.js', /^function restartWarnings[\s\S]*?^}/m),
  cut('session-actions.js', /^function fillWarnings[\s\S]*?^}/m),
  cut('session-actions.js', /^\/\* ── Moving a task to another agent ── \*\/[\s\S]*?(?=^\/\* ── Clean up a worktree)/m),
].join('\n'), ctx);
const run = code => vm.runInContext(code, ctx);

const session = (checkpoint, more = {}) => ({
  id: 'worker-wid-1', kind: 'worker', agent: 'claude', present: true, worktree: '/w/<wid-1>', checkpoint, ...more,
});
const of = (expr, s) => { ctx.s = s; return run(expr); };
const moveButton = s => of('sessionButtons(s).bar.find(b => b.act === "move-agent")', s);
const tick = () => new Promise(done => setImmediate(done));

async function open(s) {
  ctx.state.sessions = [s];
  of('openMoveAgentDialog(s)', s);
  await tick();
}
const pick = value => { el('move-agent-select').value = value; el('move-agent-select').listeners.change(); };
async function submit(how) {
  el('move-agent-dialog').returnValue = how;
  el('move-agent-dialog').listeners.close({ target: el('move-agent-dialog') });
  await tick();
}

test('the button is drawn only where the board offers a move, and held while restarting', () => {
  assert.ok(!moveButton(session(null)));
  // An object with every flag off offers nothing.
  assert.ok(!moveButton(session({ canMove: false, canSaveAndMove: false, canRequest: false })));
  assert.strictEqual(moveButton(session({ canMove: true })).disabled, false);
  assert.strictEqual(moveButton(session({ canSaveAndMove: true })).disabled, false);
  assert.strictEqual(moveButton(session({ canMove: true }, { present: false })).disabled, false);
  assert.strictEqual(moveButton(session({ canMove: true }, { restarting: true })).disabled, true);
});

test('a running worker gets both buttons, held until an agent is picked, and its own agent is not offered', async () => {
  await open(session({ canMove: true, canSaveAndMove: true, currentAgent: 'mine' }, { activity: 'working' }));
  const options = el('move-agent-select').innerHTML;
  assert.ok(options.includes('value="claude"') && options.includes('value="codex"') && !options.includes('value="mine"'), options);
  assert.ok(options.startsWith('<option value="">'), options);
  assert.ok(!el('move-agent-save').hidden && !el('move-agent-go').hidden);
  assert.ok(el('move-agent-save').disabled && el('move-agent-go').disabled);
  assert.strictEqual(el('move-agent-go-label').textContent, 'メモなしで今すぐ引き継ぐ');
  assert.strictEqual(el('move-agent-path').textContent, '/w/<wid-1>');
  assert.ok(el('move-agent-warnings').innerHTML.includes('中断されます'));
  assert.ok(el('move-agent-text').textContent.includes('開き直しません'));
  pick('codex');
  assert.ok(!el('move-agent-save').disabled && !el('move-agent-go').disabled);
  // Without a save to ask for, only the move now; the program is the agent when the session has no registry name.
  await open(session({ canMove: true }));
  assert.ok(el('move-agent-save').hidden);
  assert.ok(!el('move-agent-select').innerHTML.includes('value="claude"'));
  assert.ok(el('move-agent-go').disabled, 'the last pick is not carried over');
});

test('a stopped worker gets one button and is told whether a note is there', async () => {
  await open(session({ canMove: true, hasNote: true }, { present: false }));
  assert.ok(el('move-agent-save').hidden && !el('move-agent-go').hidden);
  assert.strictEqual(el('move-agent-go-label').textContent, '引き継ぐ');
  assert.ok(el('move-agent-warnings').hidden);
  assert.ok(el('move-agent-note').textContent.includes('メモがあります'));
  await open(session({ canMove: true, canStart: true }, { present: false }));
  assert.ok(el('move-agent-note').textContent.includes('メモはありません'));
});

test('a running worker with a written note is told the move starts from it', async () => {
  await open(session({ canMove: true, hasNote: true }));
  assert.strictEqual(el('move-agent-go-label').textContent, '今すぐ引き継ぐ');
  assert.ok(el('move-agent-note').textContent.includes('そのメモから'));
});

test('another worker in the same worktree is not the one the dialog was opened on', async () => {
  for (const later of [{ pid: 2 }, { startedAt: 'later' }]) {
    posts.length = 0;
    notices.length = 0;
    await open(session({ canMove: true }, { pid: 1, startedAt: 'first' }));
    pick('codex');
    ctx.state.sessions = [session({ canMove: true }, { pid: 1, startedAt: 'first', ...later })];
    await submit('now');
    assert.deepStrictEqual(posts, []);
    assert.ok(notices.some(n => String(n[0]).includes('状態が変わった')), JSON.stringify(notices));
  }
});

test('the agent and whether to save are posted to the board of the session, once', async () => {
  for (const [how, save] of [['save', true], ['now', false]]) {
    posts.length = 0;
    refreshed = 0;
    answer = { description: 'ok' };
    ctx.panelTerm.sessionId = 'worker-wid-1';
    ctx.panelTerm.reconnect = false;
    await open(session({ canMove: true, canSaveAndMove: true }));
    pick('codex');
    await submit(how);
    await submit(how);
    assert.deepStrictEqual(posts, [['/b/own', '/api/sessions/worker-wid-1/move-agent', 'POST', { agent: 'codex', save }]]);
    assert.strictEqual(ctx.panelTerm.reconnect, !save);
    assert.strictEqual(refreshed, 1);
  }
});

test('nothing is posted on cancel or when the session changed, and a failure shows the reason', async () => {
  posts.length = 0;
  await open(session({ canMove: true }));
  pick('codex');
  await submit('cancel');
  await open(session({ canMove: true }, { present: false }));
  pick('codex');
  ctx.state.sessions = [session({ canMove: true })];
  await submit('now');
  assert.deepStrictEqual(posts, []);
  answer = new Error('codex is not an agent in agents');
  notices.length = 0;
  refreshed = 0;
  await open(session({ canMove: true }));
  pick('codex');
  await submit('now');
  assert.ok(notices.some(n => String(n[0]).includes('codex is not an agent')), JSON.stringify(notices));
  assert.strictEqual(refreshed, 1);
});

test('a pending move says which agent follows', () => {
  const closing = session({ pending: true });
  const moving = session({ pending: true, nextAgent: 'codex' });
  assert.strictEqual(of('checkpointWaitLabel(s)', closing), '保存して閉じる待ち');
  assert.strictEqual(of('checkpointWaitLabel(s)', moving), '保存して引き継ぐ待ち');
  assert.ok(of('checkpointWaitTitle(s)', moving).includes('codex に引き継ぎます'));
  assert.ok(of('checkpointWaitTitle(s)', session({ pending: true, written: true, nextAgent: 'codex' })).includes('codex に引き継ぎます'));
  const pill = of('sessionButtons(s).bar.find(b => b.act === "checkpoint-wait")', moving);
  assert.strictEqual(pill.label, '保存して引き継ぐ待ち');
});

test('the dialog buttons the session does not offer stay hidden whatever their class sets', () => {
  assert.ok(read('sessions.css').includes('#move-agent-save[hidden], #move-agent-go[hidden] { display:none; }'));
});

test('after a save the terminals reconnect when another worker shows, not before', async () => {
  answer = { requested: true };
  const old = (checkpoint, more = {}) => session(checkpoint, { pid: 1, startedAt: 'first', ...more });
  const follow = s => {
    ctx.state.sessions = [s];
    ctx.panelTerm.reconnect = ctx.workTerm.reconnect = false;
    run('followDeferredMoves()');
    return [ctx.panelTerm.reconnect, ctx.workTerm.reconnect];
  };
  ctx.panelTerm.sessionId = 'worker-wid-1';
  ctx.workTerm.sessionId = 'worker-other';
  ctx.panelTerm.reconnect = false;
  await open(old({ canMove: true, canSaveAndMove: true }));
  pick('codex');
  await submit('save');
  assert.strictEqual(ctx.panelTerm.reconnect, false, 'not when the request is only accepted');
  assert.deepStrictEqual(follow(old({ pending: true })), [false, false]);
  // The old session is closed and the new one not up yet.
  assert.deepStrictEqual(follow(old({}, { present: false })), [false, false]);
  assert.deepStrictEqual(follow(old({}, { pid: 2, startedAt: 'later' })), [true, false]);
  assert.deepStrictEqual(follow(old({}, { pid: 3, startedAt: 'still later' })), [false, false], 'once');
  // Withdrawn: the same worker, no longer pending.
  await open(old({ canMove: true, canSaveAndMove: true }));
  pick('codex');
  await submit('save');
  follow(old({ pending: true }));
  follow(old({ canMove: true }));
  assert.deepStrictEqual(follow(old({}, { pid: 2 })), [false, false]);
});

test('a failed request keeps the pick for its own session until one succeeds', async () => {
  const one = session({ canMove: true });
  const other = session({ canMove: true }, { id: 'worker-wid-2' });
  answer = new Error('no slot');
  await open(one);
  pick('codex');
  await submit('now');
  await open(other);
  assert.strictEqual(el('move-agent-select').value, '');
  await submit('cancel');
  await open(one);
  assert.strictEqual(el('move-agent-select').value, 'codex');
  assert.ok(!el('move-agent-go').disabled);
  answer = { description: 'ok' };
  await submit('now');
  await open(one);
  assert.strictEqual(el('move-agent-select').value, '');
});
