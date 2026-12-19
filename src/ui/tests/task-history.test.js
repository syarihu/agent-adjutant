/* A task's history (`historyOf` in src/ui/task-view.js): a read counts as done only when the body is the history. A 200 whose body
   is not JSON reaches it from `boardApi` as `{}`, and must go the way of a failed read (retried later), not be kept as a task with
   nothing answered. Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const cut = (src, re) => {
  const m = src.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
const fn = (src, name) => cut(src, new RegExp(`^function ${name}\\(.*\\) \\{[\\s\\S]*?\\n\\}`, 'm'));
const line = (src, re) => cut(src, re);

const tvSrc = read('task-view.js');

function world(answer) {
  const w = { notes: [], redraws: [], timers: 0, reads: 0 };
  w.ctx = vm.createContext({
    BASE: 'main', baseOf: () => 'main', stateNow: () => ({}), openGate: () => null,
    boardApi: () => { w.reads++; return answer(); },
    note: (msg, bad) => w.notes.push({ msg, bad }),
    sideToolsFollow: () => {},
    redrawHistoryOf: id => w.redraws.push(id),
    setTimeout: () => { w.timers++; },
    Date,
  });
  vm.runInContext([
    line(tvSrc, /^const histories = \{\};$/m),
    line(tvSrc, /^const historyFailed = new Set\(\);$/m),
    line(tvSrc, /^const historyKey = .*$/m),
    fn(tvSrc, 'historyOf'),
    'this.historyOf = historyOf; this.histories = histories;',
  ].join('\n'), w.ctx);
  return w;
}

const task = { id: 't1', status: 'running', records: [] };
const settle = () => new Promise(r => setImmediate(r));

test('a history read that comes back as the history is kept as read for the key', async () => {
  const w = world(() => Promise.resolve({ answered: [{ id: 'g1' }], records: [] }));
  const entry = w.ctx.historyOf(task);
  await settle();
  assert.strictEqual(entry.loaded, true);
  assert.strictEqual(entry.okKey, entry.key);
  assert.strictEqual(entry.answered.length, 1);
  assert.deepStrictEqual(w.notes, []);
  assert.deepStrictEqual(w.redraws, ['t1']);
});

for (const [what, body] of [
  ['a 200 that is not JSON (boardApi gives {})', {}],
  ['a body without records', { answered: [] }],
  ['a body whose answered is not a list', { answered: 'x', records: [] }],
]) {
  test(`${what} is a failed read, retried later, not a task with nothing answered`, async () => {
    const w = world(() => Promise.resolve(body));
    const entry = w.ctx.historyOf(task);
    const key = entry.key;
    await settle();
    assert.strictEqual(entry.loaded, false);
    assert.strictEqual(entry.okKey, null);
    assert.strictEqual(entry.key, null);
    assert.strictEqual(entry.failedKey, key);
    assert.ok(entry.retryAt > Date.now());
    assert.strictEqual(w.notes.length, 1);
    assert.strictEqual(w.notes[0].bad, true);
    assert.strictEqual(w.timers, 1);
  });
}

test('a failed read is asked for again only once its wait is over, and a second failure is not said again', async () => {
  const w = world(() => Promise.resolve({}));
  const entry = w.ctx.historyOf(task);
  await settle();
  // The panel of answered questions reads this as failed (qa-side-view.js qaHistoryState), not as a task with nothing answered.
  assert.strictEqual(entry.key, null);
  assert.ok(!(entry.okKey != null && entry.okKey === entry.key));
  assert.strictEqual(w.ctx.historyOf(task), entry);
  assert.strictEqual(w.reads, 1);
  entry.retryAt = 0;
  const again = w.ctx.historyOf(task);
  await settle();
  assert.strictEqual(w.reads, 2);
  assert.strictEqual(again.key, null);
  assert.strictEqual(w.notes.length, 1);
});
