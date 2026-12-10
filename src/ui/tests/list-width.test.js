/* The width of the list column, kept per view (src/ui/core.js `listWidthKey`, `cleanListWidths`), run with `node --test`.
   core.js has the page's side effects, so only the block of the list width is cut out of it. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const core = fs.readFileSync(path.join(__dirname, '..', 'core.js'), 'utf8');
const m = core.match(/^const LIST_W = [\s\S]*?^function cleanListWidths[\s\S]*?\n\}\n/m);
assert.ok(m, 'list width block not found in core.js');
const ctx = vm.createContext({});
vm.runInContext(`${m[0]}\nthis.api = { listWidthKey, cleanListWidths };`, ctx, { filename: 'core.js' });
const { listWidthKey, cleanListWidths } = ctx.api;
const plain = o => JSON.parse(JSON.stringify(o));

test('listWidthKey: work and todo have their own, anything else is the board', () => {
  assert.strictEqual(listWidthKey('work'), 'work');
  assert.strictEqual(listWidthKey('todo'), 'todo');
  assert.strictEqual(listWidthKey('watch'), 'watch');
  assert.strictEqual(listWidthKey('board'), 'board');
  assert.strictEqual(listWidthKey('nope'), 'board');
  assert.strictEqual(listWidthKey(undefined), 'board');
});

test('cleanListWidths: nothing saved is the default for every view', () => {
  assert.deepStrictEqual(plain(cleanListWidths(undefined, undefined)), { work: 330, todo: 330, board: 330, watch: 330 });
});

test('cleanListWidths: a width saved before seeds every view', () => {
  assert.deepStrictEqual(plain(cleanListWidths(undefined, 400)), { work: 400, todo: 400, board: 400, watch: 400 });
  assert.deepStrictEqual(plain(cleanListWidths(undefined, 9999)), { work: 560, todo: 560, board: 560, watch: 560 });
});

test('cleanListWidths: a saved map is kept per key', () => {
  assert.deepStrictEqual(plain(cleanListWidths({ work: 300, todo: 450, board: 500, watch: 350 }, 400)), { work: 300, todo: 450, board: 500, watch: 350 });
});

test('cleanListWidths: out-of-range values are clamped and non-numbers fall back to the legacy width', () => {
  assert.deepStrictEqual(plain(cleanListWidths({ work: 100, todo: 9999, board: 'wide' }, 400)), { work: 240, todo: 560, board: 400, watch: 400 });
  assert.deepStrictEqual(plain(cleanListWidths({ work: null, todo: NaN, board: {} }, undefined)), { work: 330, todo: 330, board: 330, watch: 330 });
});

test('cleanListWidths: an array or a missing key falls back to the legacy width', () => {
  assert.deepStrictEqual(plain(cleanListWidths([300, 400, 500], 420)), { work: 420, todo: 420, board: 420, watch: 420 });
  assert.deepStrictEqual(plain(cleanListWidths({ todo: 450 }, 420)), { work: 420, todo: 450, board: 420, watch: 420 });
});
