/* The settings' 「エージェント」 (src/ui/settings-agents.js) and what the board state's refusals disable, run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const src = read('settings-agents.js');
const cut = (text, re) => { const m = text.match(re); assert.ok(m, `not found: ${re}`); return m[0]; };

/* The pure half: everything before the drawing. */
const pure = vm.createContext({});
vm.runInContext(src.slice(0, src.indexOf('/* ── drawing ── */')), pure);
const plain = v => JSON.parse(JSON.stringify(v));

const board = (nwo, slug, hub = null) => ({ nwo, slug, hub });

test('one entry to a repository, through its own hub, without the code-review hub', () => {
  const boards = [board('acme/widget', 'w-parent', 'K-1'), board('@review', 'review', '@review'), board('acme/widget', 'w'), board('Acme/Gadget', 'g-parent', 'K-2')];
  assert.deepStrictEqual(plain(pure.agentRepos(true, boards)), [{ nwo: 'Acme/Gadget', base: '/b/g-parent' }, { nwo: 'acme/widget', base: '/b/w' }]);
  assert.deepStrictEqual(plain(pure.agentRepos(false, [])), [{ nwo: '', base: '' }]);
  const repos = pure.agentRepos(true, boards);
  assert.strictEqual(pure.agentStartRepo(repos, boards, 'w-parent'), 'acme/widget');
  assert.strictEqual(pure.agentStartRepo(repos, boards, 'all'), 'Acme/Gadget');
  assert.strictEqual(pure.agentStartRepo([], [], null), null);
});

const now = (over = {}) => ({ agent: 'claude', command: 'claude {prompt}', program: 'claude', source: null, olderKey: null, setAside: [], refusal: null, ...over });
const view = (over = {}) => ({
  role: 'worker', board: null, current: now(), withoutBoard: now(),
  options: [{ name: 'claude', registered: true, refusal: null }, { name: 'agy', registered: true, refusal: 'no hubRunner' }], ...over,
});

test('the first entry names what the config comes to, and what cannot be picked says so', () => {
  const older = now({ agent: null, program: 'mine', source: 'defaults', olderKey: 'agentRunner' });
  assert.deepStrictEqual(plain(pure.agentOptions(view({ withoutBoard: older }))), [
    { value: '', label: '設定ファイルのまま（mine、defaults の agentRunner）', disabled: false },
    { value: 'claude', label: 'claude', disabled: false },
    { value: 'agy', label: 'agy（使えません）', disabled: true },
  ]);
  assert.strictEqual(pure.agentOptions(view({ withoutBoard: now({ refusal: 'x' }) }))[0].label, '設定ファイルのまま（このままでは起動できません）');
  // What the board chose stays shown, registered or not.
  const gone = pure.agentOptions(view({ board: 'gone', options: [{ name: 'gone', registered: false, refusal: 'not an agent' }] }));
  assert.deepStrictEqual(plain(gone[1]), { value: 'gone', label: 'gone（登録されていません）', disabled: false });
  assert.deepStrictEqual(plain(pure.agentReasons(view())), ['agy: no hubRunner']);
});

test('what is in force says where it is said and which keys are not used', () => {
  assert.deepStrictEqual(plain(pure.agentNow(view())), { head: 'claude ／ 組み込みの既定', command: 'claude {prompt}', notes: [], refusal: '' });
  const older = now({ agent: null, program: 'mine', command: 'mine {prompt}', source: 'repository', olderKey: 'agentRunner' });
  const said = pure.agentNow(view({ current: older }));
  assert.strictEqual(said.head, 'mine ／ このリポジトリの設定の agentRunner');
  assert.deepStrictEqual(plain(said.notes), ['いまはこのリポジトリの設定の agentRunner が使われています。']);
  const chosen = pure.agentNow(view({ board: 'codex', current: now({ agent: 'codex', source: 'board', setAside: [{ key: 'agentRunner', level: 'defaults' }] }) }));
  assert.strictEqual(chosen.head, 'codex ／ この画面の選択');
  assert.deepStrictEqual(plain(chosen.notes), ['defaults の agentRunner は使われません。']);
  assert.strictEqual(pure.agentNow(view({ current: now({ source: 'topLevel' }) })).head, 'claude ／ 設定のトップレベルの roles.worker');
  const review = pure.agentNow(view({ role: 'selfReview', current: now({ agent: 'auto', command: null, program: null }) }));
  assert.match(review.notes[0], /手順に沿って/);
  assert.strictEqual(pure.agentNow(view({ current: now({ refusal: 'why', command: null }) })).refusal, '起動できません: why');
});

/* The drawing, over elements that keep only what it sets. */
function page(answers) {
  const els = {}, sent = [];
  const doc = { activeElement: null };
  const element = () => ({ dataset: {}, hidden: false, disabled: false, value: '', textContent: '', children: [], replaceChildren(...c) { this.children = c; }, addEventListener() {} });
  doc.getElementById = id => (els[id] ||= element());
  doc.createElement = element;
  const boardApi = (base, url, options) => new Promise((resolve, reject) => sent.push({ base, url, body: options?.body, resolve, reject }));
  const ctx = vm.createContext({ document: doc, multiBoard: true, boards: [board('acme/widget', 'w'), board('acme/gadget', 'g')], nav: { board: 'w' }, boardApi });
  vm.runInContext(src, ctx);
  return { ctx, els, sent, doc, run: code => vm.runInContext(code, ctx) };
}
const answer = (chosen = null, over = {}) => ({
  repository: 'acme/widget', path: '/cfg/config.roles.json', unreadable: null,
  roles: ['hub', 'worker', 'selfReview'].map(role => view({ role, board: role === 'worker' ? chosen : null })), ...over,
});
const tick = () => new Promise(setImmediate);

test('an answer overtaken by another repository does not draw over it', async () => {
  const p = page();
  p.run('drawAgentsSetting()');
  p.run('agentsUi.picked = "acme/gadget"; drawAgentsSetting()');
  assert.deepStrictEqual(p.sent.map(s => s.base), ['/b/w', '/b/g']);
  p.sent[1].resolve(answer(null, { path: 'gadget' }));
  p.sent[0].resolve(answer(null, { path: 'widget' }));
  await tick();
  assert.strictEqual(p.els['agents-path'].textContent, 'gadget');
});

test('one write at a time, and a failed one puts the old choice back and says why', async () => {
  const p = page();
  p.run('drawAgentsSetting()');
  p.sent[0].resolve(answer('claude'));
  await tick();
  p.els['agents-worker'].value = 'codex';
  p.run('changeAgent("worker")');
  assert.strictEqual(p.els['agents-hub'].disabled, true);
  assert.strictEqual(p.els['agents-repo'].disabled, true);
  p.els['agents-worker'].value = 'agy';
  p.run('changeAgent("worker")');
  assert.strictEqual(p.sent.length, 2);
  assert.strictEqual(p.els['agents-worker'].value, 'codex');
  assert.strictEqual(p.sent[1].body, '{"role":"worker","agent":"codex"}');
  p.sent[1].reject(new Error('refused'));
  await tick();
  assert.strictEqual(p.els['agents-worker'].value, 'claude');
  assert.strictEqual(p.els['agents-worker-error'].textContent, '保存できませんでした: refused');
  assert.strictEqual(p.els['agents-hub'].disabled, false);
  // Clearing is sent as null.
  p.els['agents-worker'].value = '';
  p.run('changeAgent("worker")');
  assert.strictEqual(p.sent[2].body, '{"role":"worker","agent":null}');
});

const worker = p => p.els['agents-worker'];
const choose = (p, value) => { worker(p).value = value; p.run('changeAgent("worker")'); };
async function drawn(chosen = 'claude') {
  const p = page();
  p.run('drawAgentsSetting()');
  p.sent[0].resolve(answer(chosen));
  await tick();
  return p;
}

test('nothing can be chosen while a read is out', async () => {
  const p = await drawn();
  p.run('drawAgentsSetting()');
  assert.strictEqual(worker(p).disabled, true);
  choose(p, 'codex');
  assert.strictEqual(p.sent.length, 2);
  p.sent[1].resolve(answer('claude'));
  await tick();
  assert.strictEqual(worker(p).disabled, false);
  assert.strictEqual(p.els['agents-loading'].hidden, true);
  // A read that fails leaves nothing to choose in, and the next one opens it again.
  p.run('drawAgentsSetting()');
  p.sent[2].reject(new Error('down'));
  await tick();
  assert.strictEqual(p.els['agents-body'].hidden, true);
  p.run('drawAgentsSetting()');
  p.sent[3].resolve(answer('claude'));
  await tick();
  assert.strictEqual(worker(p).disabled, false);
});

test('a write that lands while a later read is delayed leaves the choices closed until it answers', async () => {
  const p = await drawn();
  choose(p, 'codex');
  // The section is shown again: this read waits for the write and is then slow.
  p.run('drawAgentsSetting()');
  p.sent[1].resolve(answer('codex'));
  await tick();
  assert.strictEqual(worker(p).disabled, true);
  // Going back to the value the screen last drew must not be taken for no change.
  choose(p, 'claude');
  assert.strictEqual(p.sent.length, 3);
  p.sent[2].resolve(answer('codex'));
  await tick();
  assert.strictEqual(worker(p).value, 'codex');
  assert.strictEqual(worker(p).disabled, false);
  choose(p, 'claude');
  assert.strictEqual(p.sent[3].body, '{"role":"worker","agent":"claude"}');
});

test('a write that fails while a later read is out still says so once that read has drawn', async () => {
  const p = await drawn();
  choose(p, 'codex');
  p.run('drawAgentsSetting()');
  p.sent[1].reject(new Error('refused'));
  await tick();
  p.sent[2].resolve(answer('claude'));
  await tick();
  assert.strictEqual(worker(p).value, 'claude');
  assert.strictEqual(p.els['agents-worker-error'].textContent, '保存できませんでした: refused');

  // Opened again on another repository before the write failed: said by name, not under its selects.
  const q = await drawn();
  choose(q, 'codex');
  q.run('agentsUi.picked = "acme/gadget"; drawAgentsSetting()');
  q.sent[1].reject(new Error('refused'));
  await tick();
  q.sent[2].resolve(answer(null));
  await tick();
  assert.strictEqual(q.els['agents-error'].textContent, 'acme/widget: 保存できませんでした: refused');
  assert.strictEqual(q.els['agents-worker-error'].textContent, '');
});

test('a choice saved but not read back is kept, and said to be saved', async () => {
  const p = await drawn();
  const text = id => p.els[`agents-worker-${id}`].textContent;
  assert.strictEqual(text('command'), 'claude {prompt}');
  p.els['agents-worker-notes'].children = [{}];
  choose(p, 'codex');
  p.sent[1].resolve({ saved: true, unread: 'no config' });
  await tick();
  assert.strictEqual(worker(p).value, 'codex');
  assert.strictEqual(worker(p).disabled, false);
  assert.strictEqual(p.els['agents-worker-error'].textContent, '保存しましたが、読み直せませんでした: no config');
  assert.strictEqual(text('head'), '読み直すまで分かりません');
  assert.strictEqual(p.els['agents-worker-command'].hidden, true);
  assert.strictEqual(p.els['agents-worker-notes'].children.length, 0);
  // Nothing of another role is known either: the self-review's command follows the worker's agent. The selections stay.
  for (const role of ['hub', 'selfReview']) {
    assert.strictEqual(p.els[`agents-${role}-head`].textContent, '読み直すまで分かりません');
    assert.strictEqual(p.els[`agents-${role}-command`].hidden, true);
    assert.strictEqual(p.els[`agents-${role}-notes`].children.length, 0);
    assert.strictEqual(p.els[`agents-${role}`].value, '');
  }
  // The saved value is now what a change is compared with.
  choose(p, 'claude');
  assert.strictEqual(p.sent[2].body, '{"role":"worker","agent":"claude"}');
  p.sent[2].resolve(answer('claude'));
  await tick();
  assert.strictEqual(text('command'), 'claude {prompt}');
});

test('entries held back for a focused select are dropped once a later draw matches what is shown', async () => {
  const p = await drawn(null);
  const select = worker(p);
  const before = select.children;
  p.doc.activeElement = select;
  p.ctx.next = answer(null);
  p.ctx.next.roles[1].options = [];
  p.run('renderAgents(next)');
  p.ctx.next = answer(null);
  p.run('renderAgents(next)');
  p.doc.activeElement = null;
  select.agentsLater?.();
  assert.strictEqual(select.children, before);
});

test('a select with the focus keeps its entries until it is left, and an unreadable file stops every choice', async () => {
  const p = page();
  p.run('drawAgentsSetting()');
  p.sent[0].resolve(answer());
  await tick();
  const select = p.els['agents-worker'];
  const before = select.children;
  p.doc.activeElement = select;
  p.ctx.next = answer(null, { unreadable: 'x cannot be read' });
  p.ctx.next.roles[1].options = [];
  p.run('renderAgents(next)');
  assert.strictEqual(select.children, before);
  assert.strictEqual(select.disabled, true);
  p.doc.activeElement = null;
  select.agentsLater();
  assert.strictEqual(select.children.length, 1);
});

test('a refusal disables a start and a reset, and not a start that reopens the last conversation', () => {
  const actions = read('session-actions.js');
  const ctx = vm.createContext({ stateNow: () => ({ hubStart: { available: true, refusal: 'why', resumes: ['hub'] }, sessionStart: { refusal: 'no' } }) });
  vm.runInContext([cut(actions, /^function hubStartRefusal[\s\S]*?^}/m), cut(actions, /^const sessionStartRefusal = .*$/m)].join('\n'), ctx);
  const call = code => vm.runInContext(code, ctx);
  assert.strictEqual(call('hubStartRefusal({ id: "hub" })'), '');
  assert.strictEqual(call('hubStartRefusal({ id: "hub" }, true)'), 'why');
  assert.strictEqual(call('hubStartRefusal({ id: "hub-K" })'), 'why');
  // A hub of the merged page answers for its own repository.
  assert.strictEqual(call('hubStartRefusal({ id: "hub", _hubStart: { available: true } })'), '');
  assert.strictEqual(call('sessionStartRefusal({ _sessionStart: {} })'), '');
  assert.strictEqual(call('sessionStartRefusal({})'), 'no');
});

test('a session form left open takes the agent the board answers with now, and keeps what was typed', () => {
  const start = read('sessions-start.js');
  const els = {};
  // A select keeps the value of the option it was filled with.
  const element = () => ({ value: '', set innerHTML(html) { this.value = (html.match(/value="([^"]*)"/) || [])[1] || ''; this.filled = (this.filled || 0) + 1; } });
  const state = { hubs: [{ id: 'hub' }], sessionStart: { agent: 'claude' } };
  const ctx = vm.createContext({ state, stateNow: () => state, sessEl: id => (els[id] ||= element()), esc: s => s, BASE: '' });
  vm.runInContext(read('agent-choice.js'), ctx);
  vm.runInContext([cut(start, /^const START_PICKED = [^\n]*;/m), cut(start, /^function fillStartAgent[\s\S]*?^}/m)].join('\n'), ctx);
  els['start-hub'] = { value: 'hub' };
  els['start-instruction'] = { value: 'half typed' };
  ctx.fillStartAgent();
  assert.strictEqual(els['start-agent'].value, 'claude');
  ctx.fillStartAgent();
  assert.strictEqual(els['start-agent'].filled, 1);
  state.sessionStart = { agent: 'codex' };
  assert.strictEqual(ctx.fillStartAgent(), 'codex');
  assert.strictEqual(els['start-agent'].value, 'codex');
  assert.strictEqual(els['start-instruction'].value, 'half typed');
  // Every redraw of the open form fills it again.
  assert.match(cut(start, /^function syncStartDialog[\s\S]*?^}/m), /const agent = fillStartAgent\(\);/);
});

test('a hub is restarted by what its own saved session answers', () => {
  const state = { hubResume: { available: false, reason: 'board' }, hubs: [] };
  const why = vm.runInNewContext(cut(read('session-actions.js'), /^function restartWhy[\s\S]*?^}/m) + '\nrestartWhy', {
    restartingNow: () => false, state,
  });
  const hub = { kind: 'hub', id: 'hub', conversation: 'c' };
  assert.strictEqual(why(hub), 'board');
  assert.strictEqual(why({ ...hub, hubResume: { available: true, reason: null } }), '');
  assert.strictEqual(why({ ...hub, hubResume: { available: false, reason: 'own' } }), 'own');
});
