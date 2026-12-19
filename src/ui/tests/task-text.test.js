/* A finished task's text (src/ui/task-view.js `withText`): /api/state leaves it out, and the history read
   when the task is opened carries it. Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const view = fs.readFileSync(path.join(__dirname, '..', 'task-view.js'), 'utf8');
const cut = re => {
  const m = view.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};

function world(history, extra = {}) {
  const reads = [];
  const draws = [];
  const ctx = vm.createContext({
    BASE: '', reads, draws, view: 'board', selectedTaskId: null, Date, setTimeout() {},
    baseOf: t => t?._base || '', stateNow: () => ({ gates: [] }), openGate: () => null,
    note() {}, sideToolsFollow() {}, renderTaskPanel() { draws.push(ctx.selectedTaskId); },
    boardApi: async (base, url) => { reads.push(url); return history; },
    ...extra,
  });
  vm.runInContext([
    cut(/^const histories = [^\n]*;/m),
    cut(/^const historyFailed = [^\n]*;/m),
    cut(/^const historyKey = [^\n]*;/m),
    cut(/^function historyOf\([^\n]*\) \{[\s\S]*?\n\}/m),
    cut(/^function redrawHistoryOf\([^\n]*\) \{[\s\S]*?\n\}/m),
    cut(/^function withText\([^\n]*\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { withText, historyOf });',
  ].join('\n'), ctx);
  return ctx;
}

const settle = () => new Promise(r => setImmediate(r));

test('a finished card gets its text from the history, read once however often it is drawn', async () => {
  const ctx = world({ answered: [], records: [], text: { instruction: 'note', plan: { goal: 'G' } } });
  const card = { id: 't1', status: 'done', updatedAt: '20261219T000000Z', textOmitted: true };
  assert.strictEqual(ctx.withText(card), card, 'nothing to merge before the history arrives');
  await settle();
  const full = ctx.withText(card);
  assert.strictEqual(full.instruction, 'note');
  assert.strictEqual(full.plan.goal, 'G');
  assert.strictEqual(full.textOmitted, undefined);
  assert.strictEqual(full.issueSnapshot, undefined);
  // The views read the history again with the copy (gatesOf, withDiff): it must find the same entry,
  // or each read of one starts a read of the other.
  ctx.historyOf(full);
  ctx.withText(card);
  ctx.historyOf(full);
  await settle();
  assert.deepStrictEqual(ctx.reads, ['/api/tasks/t1/history']);
});

test('a live card is returned as it is and reads nothing', async () => {
  const ctx = world({ answered: [], records: [] });
  const card = { id: 't2', status: 'dispatched', instruction: 'kept' };
  assert.strictEqual(ctx.withText(card), card);
  assert.strictEqual(ctx.withText(undefined), undefined);
  await settle();
  assert.deepStrictEqual(ctx.reads, []);
});

test('a panel judging a gate of the task is drawn again when its text arrives; one on another task card is not', async () => {
  const history = { answered: [], records: [], text: { issueSnapshot: { title: 'Issue' } } };
  const card = { id: 't1', status: 'cancelled', textOmitted: true };
  const cards = new Set(['t9']);
  for (const [selected, drawn] of [['gate:g1', true], ['t1', true], ['t9', false]]) {
    const ctx = world(history, { taskById: id => cards.has(id) ? { id } : undefined });
    ctx.selectedTaskId = selected;
    ctx.withText(card);
    await settle();
    assert.deepStrictEqual(ctx.draws, drawn ? [selected] : [], selected);
  }
});

test('after the card changes, the text read for its old state is not merged until the new read is back', async () => {
  let release;
  const ctx = world(null);
  let n = 0;
  ctx.boardApi = async (base, url) => {
    ctx.reads.push(url);
    n++;
    if (n === 1) return { answered: [], records: [], text: { instruction: 'old' } };
    await new Promise(r => { release = r; });
    return { answered: [], records: [], text: { instruction: 'new' } };
  };
  const card = { id: 't1', status: 'done', updatedAt: '20261219T000000Z', textOmitted: true };
  ctx.withText(card);
  await settle();
  assert.strictEqual(ctx.withText(card).instruction, 'old');
  const changed = { ...card, updatedAt: '20261219T000100Z' };
  const pending = ctx.withText(changed);
  assert.strictEqual(pending, changed, 'still loading: the card as it is, not the old text');
  assert.strictEqual(pending.textOmitted, true);
  release();
  await settle();
  assert.strictEqual(ctx.withText(changed).instruction, 'new');
});

test('a failed first read leaves the card loading, not loaded with nothing', async () => {
  const ctx = world(null);
  ctx.boardApi = async url => { ctx.reads.push(url); throw new Error('down'); };
  const card = { id: 't1', status: 'done', updatedAt: '20261219T000000Z', textOmitted: true };
  ctx.withText(card);
  await settle();
  const after = ctx.withText(card);
  assert.strictEqual(after, card);
  assert.strictEqual(after.textOmitted, true);
});
