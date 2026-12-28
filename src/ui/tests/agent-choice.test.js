/* The agent picked for one start (src/ui/agent-choice.js, and what the forms send), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = file => fs.readFileSync(path.join(__dirname, '..', file), 'utf8');
const cut = (src, re) => {
  const m = src.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};

/* A select that remembers what it was filled with and, like the page's, takes the first option then. */
const select = () => ({
  value: '',
  set innerHTML(html) { this.html = html; this.value = (html.match(/value="([^"]*)"/) || [])[1] || ''; },
});
function setup() {
  const pending = [];
  const ctx = vm.createContext({ boardApi: base => new Promise((ok, no) => pending.push({ base, ok, no })) });
  vm.runInContext(read('util.js'), ctx);
  vm.runInContext(read('agent-choice.js'), ctx);
  return { ctx, pending };
}
const view = (...names) => ({ roles: [{ role: 'hub', options: [{ name: 'other', registered: true }] },
  { role: 'worker', options: names.map(name => ({ name, registered: true })) }] });

test('the options are the default and the registered agents of the worker, escaped', async () => {
  const { ctx, pending } = setup();
  const box = select();
  const done = ctx.loadAgentChoices('/b/a', () => ctx.fillAgentSelect(box, '/b/a'));
  pending[0].ok({ roles: [{ role: 'worker', options: [{ name: 'agy', registered: true }, { name: '<x>', registered: true },
    { name: 'gone', registered: false }] }] });
  await done;
  assert.ok(box.html.startsWith('<option value="">標準（設定どおり）</option><option value="agy">agy</option>'), box.html);
  assert.ok(box.html.includes('&lt;x&gt;'), box.html);
  assert.ok(!box.html.includes('gone'), box.html);
});

test('a redraw and a newer read keep the selection', async () => {
  const { ctx, pending } = setup();
  const box = select();
  const redraw = () => ctx.fillAgentSelect(box, '/b/a');
  let done = ctx.loadAgentChoices('/b/a', redraw);
  pending[0].ok(view('agy', 'codex'));
  await done;
  box.value = 'codex';
  redraw();
  done = ctx.loadAgentChoices('/b/a', redraw);
  redraw();
  assert.strictEqual(box.value, 'codex');
  pending[1].ok(view('agy', 'codex', 'mine'));
  await done;
  assert.strictEqual(box.value, 'codex');
});

test('an answer for a board no longer chosen changes nothing, and a failed read says so', async () => {
  const { ctx, pending } = setup();
  const box = select();
  let base = '/b/a';
  const redraw = () => ctx.fillAgentSelect(box, base);
  const first = ctx.loadAgentChoices('/b/a', redraw);
  base = '/b/b';
  const second = ctx.loadAgentChoices('/b/b', redraw);
  pending[1].no(new Error('nope'));
  await second;
  pending[0].ok(view('agy'));
  await first;
  assert.ok(!box.html.includes('agy'), box.html);
  assert.ok(vm.runInContext('agentChoiceNote("/b/b")', ctx).includes('読めません'));
});

test('a read answered after a newer one changes nothing, and a failed re-read keeps the list', async () => {
  const { ctx, pending } = setup();
  const box = select();
  const redraw = () => ctx.fillAgentSelect(box, '/b/a');
  const older = ctx.loadAgentChoices('/b/a', redraw);
  const newer = ctx.loadAgentChoices('/b/a', redraw);
  pending[1].ok(view('agy', 'codex'));
  await newer;
  box.value = 'codex';
  pending[0].ok(view('agy'));
  await older;
  assert.ok(box.html.includes('codex'), box.html);
  assert.strictEqual(box.value, 'codex');

  const stale = ctx.loadAgentChoices('/b/a', redraw);
  const failing = ctx.loadAgentChoices('/b/a', redraw);
  pending[3].no(new Error('nope'));
  await failing;
  pending[2].no(new Error('nope'));
  await stale;
  assert.ok(box.html.includes('agy') && box.html.includes('codex'), box.html);
  assert.strictEqual(box.value, 'codex');
  assert.strictEqual(vm.runInContext('agentChoiceNote("/b/a")', ctx), '');
});

test('a picked agent stays picked when the list shown does not have it', async () => {
  const { ctx, pending } = setup();
  const box = select();
  // Before its board's list is read, as on a dialog opened again or a hub just changed.
  ctx.fillAgentSelect(box, '/b/a', { want: 'codex' });
  assert.strictEqual(box.value, 'codex');
  const done = ctx.loadAgentChoices('/b/a', () => ctx.fillAgentSelect(box, '/b/a'));
  pending[0].ok(view('agy'));
  await done;
  assert.strictEqual(box.value, 'codex');
  assert.ok(box.html.includes('codex（一覧にありません）'), box.html);
});

test('a session with no task sends what it did unless an agent was picked', () => {
  const start = read('sessions-start.js');
  const ctx = vm.createContext({});
  vm.runInContext([cut(start, /^const START_PICKED = [^\n]*;/m), cut(start, /^const startPicked = [^\n]*;/m),
    cut(start, /^function startBody[\s\S]*?^}/m)].join('\n'), ctx);
  const typed = { instruction: 'i', hub: 'hub', worktreeName: 'w' };
  assert.strictEqual(JSON.stringify(ctx.startBody(typed, 'claude', 'claude')),
    '{"instruction":"i","hub":"hub","worktreeName":"w","agent":"claude"}');
  assert.strictEqual(JSON.stringify(ctx.startBody(typed, 'claude', 'agent/claude')),
    '{"instruction":"i","hub":"hub","worktreeName":"w","agent":"claude","chosenAgent":"claude"}');
});

test('the new-task form adds the agent only when one is picked', () => {
  const submit = cut(read('actions.js'), /^async function submitForm[\s\S]*?^}/m);
  assert.ok(submit.includes("if (f.get('agent')) body.agent = f.get('agent');"));
});

/* Like the page's select: a value no option has leaves nothing selected. */
test('a poll of the session dialog keeps the default selected, and a picked agent too', async () => {
  const { ctx, pending } = setup();
  const box = {
    options: [], chosen: '',
    set innerHTML(html) { this.options = [...html.matchAll(/value="([^"]*)"/g)].map(m => m[1]); this.chosen = this.options[0] || ''; },
    get value() { return this.chosen; },
    set value(v) { this.chosen = this.options.includes(v) ? v : ''; },
  };
  const state = { hubs: [{ id: 'hub' }], sessionStart: { agent: 'claude' } };
  Object.assign(ctx, { state, stateNow: () => state, BASE: '', sessEl: id => id === 'start-agent' ? box : { value: 'hub' } });
  const start = read('sessions-start.js');
  vm.runInContext([cut(start, /^const START_PICKED = [^\n]*;/m), cut(start, /^function fillStartAgent[\s\S]*?^}/m)].join('\n'), ctx);
  const done = ctx.loadAgentChoices('', () => ctx.fillStartAgent());
  pending[0].ok(view('claude', 'agy'));
  await done;
  ctx.fillStartAgent();
  assert.strictEqual(box.value, 'claude');
  box.value = 'agent/agy';
  ctx.fillStartAgent();
  state.sessionStart = { agent: 'codex' };
  ctx.fillStartAgent();
  assert.strictEqual(box.value, 'agent/agy');
});
