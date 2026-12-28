/* 「別のエージェントに引き継ぐ…」 for a hub: the button, what the dialog says, what is posted and the words of a pending move, run
   with `node --test`. The functions are cut out of the page's own sources. */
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
const ctx = vm.createContext({
  state: { hubs: [], sessions: [], hubStart: { available: true } }, others: { doc: null }, sessBusy: new Set(), hubKeyStartedAt: {}, repoHubStartedAt: null,
  HUB_STARTING_MS: 15000, sessView: { starts: [] }, sessEl: el, document: { getElementById: el }, enc: encodeURIComponent,
  stateNow: () => ctx.state, hubBaseOf: () => '/b/own', restingState: s => s.resting || 'idle', sessionActivity: s => s.activity || '',
  fillWarnings: (id, items) => { el(id).textContent = items.join(' '); el(id).hidden = !items.length; },
  note: (...a) => notices.push(a), showSessNotice: (...a) => notices.push(a), redrawHubPanel() {}, refresh: async () => {}, refreshWork() {},
  refreshOthers: async () => {}, renderOthersList() {}, prRedraw() {},
  boardApi: async (base, p, o) => {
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
vm.runInContext([
  cut('sessions-start.js', /^const hubResetting = [^\n]*;/m),
  cut('sessions-start.js', /^const hubMoving = [^\n]*;/m),
  cut('sessions-start.js', /^const hubMovingKey = [^\n]*;/m),
  cut('sessions-start.js', /^const RESTART_MS = [^\n]*;/m),
  cut('sessions-start.js', /^const hubRestarting = [^\n]*;/m),
  cut('sessions-start.js', /^function restartPending[\s\S]*?^}/m),
  cut('sessions-start.js', /^const hubRestartPending = [^\n]*;/m),
  cut('sessions-start.js', /^const hubTurnover = [\s\S]*?: '';/m),
  cut('sessions-start.js', /^const hubWaitWhy = [^\n]*;/m),
  cut('sessions-start.js', /^const handOverTurning = [^\n]*;/m),
  cut('sessions-start.js', /^function hubStartingNow[\s\S]*?^}/m),
  cut('session-actions.js', /^const HAND_OVER_LABEL[\s\S]*?(?=^function sessionButtons)/m),
].join('\n'), ctx);
vm.runInContext(cut('my-work-others-view.js', /^const othersHubBusy = [^\n]*/m), ctx);
vm.runInContext(read('hub-move-agent.js'), ctx);
const run = code => vm.runInContext(code, ctx);

const hub = (handOver = {}, extra = {}) => ({
  id: 'hub', slug: 'own', name: 'adjutant-acme-widget', parent: false, state: { present: true },
  handOver: {
    canRequest: true, pending: false, written: false, stopping: false, nextAgent: null,
    currentAgent: 'claude', agents: ['codex', '<mine>'], canMove: true, canSaveAndMove: true, moveWhy: null, ...handOver,
  }, ...extra,
});
const of = (expr, h) => { ctx.h = h; return run(expr); };
const close = async (value, agent) => {
  el('hub-move-select').value = agent;
  await el('hub-move-dialog').listeners.close({ target: { returnValue: value } });
  await new Promise(resolve => setImmediate(resolve));
};

test('the button is offered, or disabled with why the hub cannot be moved', () => {
  const ok = of('hubMoveButtonOf(h)', hub());
  assert.deepStrictEqual([ok.label, ok.disabled], ['別のエージェントに引き継ぐ…', false]);
  const refused = of('hubMoveButtonOf(h)', hub({ canMove: false, moveWhy: 'no other agent can be a hub' }));
  assert.deepStrictEqual([refused.disabled, refused.title], [true, 'no other agent can be a hub']);
  // A board that says nothing of it offers nothing.
  assert.strictEqual(of('hubMoveButtonOf(h)', { id: 'hub', state: {}, handOver: {} }), null);
});

test('the dialog offers the note only to a hub that can write one, and warns of a running turn', () => {
  const open = (h, sessions = []) => {
    ctx.state.sessions = sessions;
    of('openHubMoveDialog(h)', h);
  };
  open(hub());
  assert.strictEqual(el('hub-move-save').hidden, false);
  assert.strictEqual(el('hub-move-go').disabled, true, 'nothing is picked');
  assert.ok(el('hub-move-select').innerHTML.includes('&lt;mine&gt;'));
  assert.ok(el('hub-move-setting').textContent.includes('roles.hub の設定は変えません'));
  assert.strictEqual(el('hub-move-warnings').hidden, true);

  open(hub(), [{ id: 'hub', kind: 'hub', present: true, activity: 'working' }]);
  assert.ok(el('hub-move-warnings').textContent.includes('マージや片付け'));

  open(hub({ canSaveAndMove: false }, { state: { present: false } }));
  assert.strictEqual(el('hub-move-save').hidden, true);
  assert.strictEqual(el('hub-move-go-label').textContent, '引き継いで起動');
});

test('a move is posted to the hub\'s own board with what was picked, and said', async () => {
  ctx.state.sessions = [];
  ctx.state.hubs = [hub()];
  for (const [how, save, data, said] of [
    ['save', true, { requested: true, woken: true }, 'codex に引き継ぎます'],
    ['now', false, { started: true, moved: true }, 'codex に引き継ぎました'],
    ['now', false, { alreadyRunning: true, moved: false }, 'codex には引き継いでいません'],
  ]) {
    posts.length = 0;
    notices.length = 0;
    answer = data;
    of('openHubMoveDialog(h)', ctx.state.hubs[0]);
    await close(how, 'codex');
    assert.deepStrictEqual(posts, [['/b/own', '/api/hubs/hub/move-agent', 'POST', { agent: 'codex', save, stopped: false }]]);
    assert.ok(notices.some(n => String(n[0]).includes(said) || String(n[2]).includes(said)), JSON.stringify(notices));
    assert.strictEqual(run('hubMoving.size'), 0);
  }
  // A hub that stopped since the dialog opened is not what was agreed to.
  posts.length = 0;
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  ctx.state.hubs = [hub({}, { state: { present: false } })];
  await close('now', 'codex');
  assert.deepStrictEqual(posts, []);
  // Nor is the hub of another repository, which has the same id.
  ctx.repoHubStartedAt = null;
  ctx.state.hubs = [hub()];
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  ctx.state.hubs = [hub({}, { slug: 'other' })];
  await close('now', 'codex');
  assert.deepStrictEqual(posts, []);
  ctx.state.hubs = [hub({}, { state: { present: false } })];
  // Shown stopped: the server is told so. The earlier move's starting marker is cleared first.
  ctx.repoHubStartedAt = null;
  answer = { started: true, moved: true };
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  await close('now', 'codex');
  assert.deepStrictEqual(posts.map(p => p[3]), [{ agent: 'codex', save: false, stopped: true }]);
});

test('a move another start got ahead of keeps the pick, as a failed one does', async () => {
  ctx.repoHubStartedAt = null;
  ctx.state.hubs = [hub()];
  answer = { alreadyRunning: true, moved: false };
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  await close('now', 'codex');
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  assert.strictEqual(el('hub-move-select').value, 'codex');
  answer = { requested: true, woken: true };
  await close('save', 'codex');
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  assert.strictEqual(el('hub-move-select').value, '');
});

test('the button the dialog does not offer stays hidden whatever its class sets', () => {
  assert.ok(read('sessions.css').includes('#hub-move-save[hidden] { display:none; }'));
});

test('the code-review hub is moved from its row, without a note', async () => {
  posts.length = 0;
  answer = { started: true, moved: true };
  ctx.others.doc = { hub: { slug: 'review', state: 'running', canMove: true, agents: ['codex'] } };
  run('openReviewHubMoveDialog()');
  assert.strictEqual(el('hub-move-save').hidden, true);
  await close('now', 'codex');
  assert.deepStrictEqual(posts, [['', '/api/others/hub/move-agent', 'POST', { agent: 'codex', stopped: false }]]);
});

test('a waiting move names the agent in its pill, its cancel and the hub turning over', () => {
  const waiting = hub({ pending: true, nextAgent: 'codex' });
  assert.ok(of('hubHandOverPillHtml(h)', waiting).includes('codex に引き継ぎ待ち'));
  assert.ok(of('hubHandOverCancelOf(h)', waiting).title.includes('codex への引き継ぎ'));
  assert.strictEqual(of('hubTurnover(h)', hub({ pending: true, stopping: true, nextAgent: 'codex' })), 'hub を codex に引き継いでいます');
});

test('the agent of a move that failed is offered again, to that hub only', async () => {
  ctx.repoHubStartedAt = null;
  ctx.state.sessions = [];
  ctx.state.hubs = [hub()];
  answer = new Error('no');
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  await close('now', 'codex');
  of('openHubMoveDialog(h)', ctx.state.hubs[0]);
  assert.strictEqual(el('hub-move-select').value, 'codex');
  of('openHubMoveDialog(h)', hub({}, { slug: 'other' }));
  assert.strictEqual(el('hub-move-select').value, '');

  ctx.others.doc = { hub: { slug: 'review', state: 'running', canMove: true, agents: ['codex'] } };
  run('openReviewHubMoveDialog()');
  await close('now', 'codex');
  run('openReviewHubMoveDialog()');
  assert.strictEqual(el('hub-move-select').value, 'codex');
});

test('a late answer marks no other repository\'s hub as starting', async () => {
  ctx.repoHubStartedAt = null;
  const h = hub();
  ctx.state.hubs = [hub({}, { slug: 'other' })];
  answer = { started: true, moved: true };
  ctx.h = h;
  await run('moveHubAgent(h, "codex", false, false, "/b/own")');
  assert.strictEqual(ctx.repoHubStartedAt, null);
  ctx.state.hubs = [h];
  await run('moveHubAgent(h, "codex", false, false, "/b/own")');
  assert.ok(ctx.repoHubStartedAt);
});

test('one request of the code-review hub at a time', () => {
  posts.length = 0;
  ctx.others = { doc: { hub: { slug: 'review', state: 'running', canMove: true, agents: ['codex'] } }, stopping: true };
  notices.length = 0;
  run('openReviewHubMoveDialog()');
  run('moveReviewHub("codex", false)');
  assert.deepStrictEqual(posts, []);
  ctx.others = { doc: null };
});
