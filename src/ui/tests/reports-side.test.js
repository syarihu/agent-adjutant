/* The pure half of the reports panel (src/ui/reports-side.js), run with `node --test`. The page's scripts share one global scope, so they are
   loaded into one context the way the browser does; what needs the page is cut out of its file or stubbed. */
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

const ctx = vm.createContext({ TextEncoder, TextDecoder, URL });
const run = (code, name) => vm.runInContext(code, ctx, { filename: name });
for (const file of ['util.js', 'my-work-seen.js', 'my-work-others.js', 'pr-read.js', 'pr-diff.js', 'gate-evidence.js']) run(read(file), file);
run(cut(read('decide.js'), /^const gateRef = [^\n]*\n/m), 'stubs');
run(cut(read('task-view.js'), /^const claimSeq = [^\n]*\n/m), 'stubs');
run(read('question-card.js'), 'question-card.js');
run(read('task-detail.js'), 'task-detail.js');
run(read('qa-side.js'), 'qa-side.js');
run(read('reports-side.js'), 'reports-side.js');
const R = vm.runInContext('({ RP_LIST_SAYS, RP_PARTIAL_SAYS, rpReportsOf, rpRowHtml, rpListHtml })', ctx);

const count = (h, needle) => h.split(needle).length - 1;
const evil = '<img src=x onerror=alert(1)>';
const g = (id, at, extra = {}) => ({ id, kind: 'question', title: `T ${id}`, wait: true, openedAt: at, report: `${id}.html`, ...extra });

test('only gates with a report that are not quick are listed, newest first', () => {
  const list = R.rpReportsOf([
    g('a', '20260922T050000Z'),
    g('none', '20260922T060000Z', { report: '' }),
    g('absent', '20260922T060500Z', { report: undefined }),
    g('quick', '20260922T070000Z', { quick: true }),
    g('c', '20260922T080000Z', { wait: false }),
    g('b', '20260922T060000Z'),
    null,
  ]);
  assert.deepStrictEqual(list.map(x => x.id), ['c', 'b', 'a']);
  assert.strictEqual(R.rpReportsOf(undefined).length, 0);
});

test('gates opened in the same second go by the sequence at the end of the id, latest first', () => {
  const at = '20260922T050000Z';
  const list = R.rpReportsOf([g('x', at), g('x-2', at), g('x-10', at)]);
  assert.deepStrictEqual(list.map(x => x.id), ['x-10', 'x-2', 'x']);
});

test('a row is a button naming the gate, with its kind, title and when; a waiting one says so', () => {
  const h = R.rpRowHtml(g('a', '20260922T050000Z', { _slug: 'org-repo' }));
  assert.match(h, /^<button type="button" class="wk-rp-row" data-rp-open="org-repo\/a">/);
  assert.ok(h.includes('T a'));
  assert.ok(h.includes('qc-kind'));
  assert.ok(h.includes('class="wk-rp-at" title="'));
  assert.ok(!h.includes('回答待ち'));
  assert.ok(R.rpRowHtml(g('a', '20260922T050000Z'), true).includes('<span class="wk-rp-wait">回答待ち</span>'));
});

test('the list marks the gates that are still waiting, and only those', () => {
  const reports = R.rpReportsOf([g('a', '20260922T050000Z'), g('b', '20260922T060000Z')]);
  const h = R.rpListHtml(reports, 'ready', x => x.id === 'b');
  assert.strictEqual(count(h, 'data-rp-open='), 2);
  assert.strictEqual(count(h, '回答待ち'), 1);
  assert.ok(h.indexOf('data-rp-open="b"') < h.indexOf('data-rp-open="a"'));
});

test('everything that comes from a gate is escaped', () => {
  const h = R.rpListHtml([g(evil, '20260922T050000Z', { title: evil, kind: evil })], 'ready');
  assert.ok(!h.includes('<img'));
  assert.ok(h.includes('&lt;img'));
  assert.ok(!/data-rp-open="[^"]*"[^>]*onerror/.test(h));
});

test('with no row the list says why, by status; an unknown status is read as loading', () => {
  assert.ok(R.rpListHtml([], 'empty').includes('まだレポートはありません'));
  assert.ok(R.rpListHtml([], 'failed').includes('読めませんでした'));
  assert.ok(R.rpListHtml([], 'no-task').includes('仕事を選ぶと'));
  assert.ok(R.rpListHtml([], 'missing').includes('見つかりません'));
  assert.ok(R.rpListHtml([], 'loading').includes('読み込み中'));
  assert.ok(R.rpListHtml(undefined, 'nope').includes('読み込み中'));
  assert.ok(!R.rpListHtml([], 'empty').includes('data-rp-open'));
});

test('rows with the history still being read, or its read failed, say the list may be incomplete under them', () => {
  const reports = R.rpReportsOf([g('a', '20260922T050000Z')]);
  const loading = R.rpListHtml(reports, 'loading');
  assert.strictEqual(count(loading, 'data-rp-open='), 1);
  assert.ok(loading.includes('回答済みのレポートを読み込み中…'));
  assert.ok(loading.includes('role="status"'));
  const failed = R.rpListHtml(reports, 'failed');
  assert.strictEqual(count(failed, 'data-rp-open='), 1);
  assert.ok(failed.includes('ほかにもある場合があります'));
});

test('rows with a status that is complete say nothing more', () => {
  const reports = R.rpReportsOf([g('a', '20260922T050000Z')]);
  for (const status of ['empty', 'ready', 'no-task', 'missing']) {
    const h = R.rpListHtml(reports, status);
    assert.strictEqual(count(h, 'role="status"'), 0, status);
    assert.strictEqual(count(h, 'data-rp-open='), 1, status);
  }
});
