/* The pure half of the answered-questions sidebar (src/ui/qa-side.js), run with `node --test`. The page's scripts share one global scope, so
   they are loaded into one context the way the browser does; what needs the page is cut out of its file or stubbed. */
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
run(read('question-card.js'), 'question-card.js');
run(read('task-detail.js'), 'task-detail.js');
run(read('qa-side.js'), 'qa-side.js');
const Q = vm.runInContext(`({ QA_SIDE, QA_WIDE_KINDS, qaWideUseful, qaSideRoom, qaSideClamp, qaSideMax, qaAnsweredOf, qaButtonHtml, qaListHtml, qaWideButtonHtml, qaLayerHtml })`, ctx);

const count = (h, needle) => h.split(needle).length - 1;
const evil = '<img src=x onerror=alert(1)>';
const g = (id, at, extra = {}) => ({ id, kind: 'question', title: `Q ${id}`, focus: `Which ${id}?`, wait: true, decision: 'choice', choice: 'a', choices: [{ id: 'a', label: 'Alpha' }], answeredAt: at, ...extra });

test('the answered questions come newest first, and only those that asked a person and are not waiting now', () => {
  const old = g('old', '20260922T050000Z');
  const mid = g('mid', '20260922T060000Z');
  const fresh = g('fresh', '20260922T070000Z');
  const record = g('rec', '20260922T080000Z', { wait: false });
  const waiting = g('wait', '20260922T090000Z');
  const undecided = g('und', '', { decision: undefined });
  const got = Q.qaAnsweredOf([mid, record, fresh, undecided, waiting, old], x => x === waiting);
  assert.deepEqual(got.map(x => x.id), ['fresh', 'mid', 'old']);
});

test('the button has the label, the count, the id of the sidebar it controls and its state; with none answered there is none', () => {
  const closed = Q.qaButtonHtml(3);
  assert.ok(closed.startsWith('<button type="button"'));
  assert.ok(closed.includes('data-wk-term-act="qa"') && closed.includes('aria-controls="wk-qa"') && closed.includes('aria-expanded="false"'));
  assert.ok(closed.includes('質問と回答') && closed.includes('>3<') && closed.includes('forum'));
  assert.ok(Q.qaButtonHtml(1, true).includes('aria-expanded="true"'));
  assert.equal(Q.qaButtonHtml(0), '');
  assert.equal(Q.qaButtonHtml(undefined), '');
  assert.equal(Q.qaButtonHtml(-2), '');
  // Open and waiting for the answers: the button stays, with no number.
  const kept = Q.qaButtonHtml(0, true, { keep: true });
  assert.ok(kept.includes('aria-expanded="true"') && !kept.includes('wk-qa-count'));
});

test('the list draws each question as the task detail does, in the order given, and escapes what came from the gate', () => {
  const h = Q.qaListHtml([g('b', '20260922T070000Z'), g('a', '20260922T060000Z', { title: evil, focus: evil, comment: evil })]);
  assert.equal(count(h, 'class="td-qa"'), 2);
  assert.ok(h.indexOf('Which b?') < h.indexOf('&lt;img'));
  assert.ok(h.includes('data-td-card="b"') && h.includes('data-td-card="a"'));
  assert.ok(!h.includes('<img'));
  // With none yet (the answers are being read) it says so.
  const empty = Q.qaListHtml([]);
  assert.ok(!empty.includes('td-qa') && empty.includes('読み込み中…'));
});

test('a layer has a title that is escaped, a close button, and a body that scrolls and can take the keyboard', () => {
  const h = Q.qaLayerHtml({ key: 'k"1', id: 'ttl', title: evil, body: '<p>x</p>' });
  assert.ok(h.includes('data-qa-key="k&quot;1"'));
  assert.ok(h.includes('<h2 class="qd-title" id="ttl">&lt;img'));
  assert.ok(!h.includes('<img'));
  assert.ok(h.includes('data-qa-close') && h.includes('aria-label="閉じる"'));
  assert.ok(h.includes('class="qd-body" tabindex="0" role="region"') && h.includes('<p>x</p>'));
  assert.ok(h.includes('aria-labelledby="ttl"'));
});

test('the way back is only from the second layer on, and has a name', () => {
  assert.ok(!Q.qaLayerHtml({ key: 'a', title: 't' }).includes('data-qa-back'));
  const second = Q.qaLayerHtml({ key: 'b', title: 't', back: true });
  assert.ok(second.includes('data-qa-back') && second.includes('aria-label="戻る"'));
});

test('the widen button is only for a layer that asks for it, and says which way it goes', () => {
  assert.ok(!Q.qaLayerHtml({ key: 'a', title: 't' }).includes('data-qa-wide'));
  assert.ok(!Q.qaLayerHtml({ key: 'a', title: 't', wide: null }).includes('data-qa-wide'));
  const off = Q.qaLayerHtml({ key: 'r', title: 't', wide: false });
  assert.ok(off.includes('data-qa-wide') && off.includes('aria-label="広げて表示"') && off.includes('open_in_full'));
  const on = Q.qaLayerHtml({ key: 'r', title: 't', wide: true });
  assert.ok(on.includes('aria-label="元の幅に戻す"') && on.includes('close_fullscreen'));
});

test('a head built by the caller replaces the title, and the sub line is escaped', () => {
  const h = Q.qaLayerHtml({ key: 'c', head: '<h2 class="qd-title">Card</h2>', title: 'ignored' });
  assert.ok(h.includes('<h2 class="qd-title">Card</h2>') && !h.includes('ignored'));
  const s = Q.qaLayerHtml({ key: 'r', title: 'T', sub: evil });
  assert.ok(s.includes('<div class="qd-sub">&lt;img') && !s.includes('<img'));
});

test('the width stays within its range and within the room the window leaves, whatever was stored', () => {
  const { min, max, def } = Q.QA_SIDE;
  assert.equal(Q.qaSideClamp(500), 500);
  assert.equal(Q.qaSideClamp(10), min);
  assert.equal(Q.qaSideClamp(99999), max);
  assert.equal(Q.qaSideClamp('abc'), def);
  assert.equal(Q.qaSideClamp(undefined), def);
  assert.equal(Q.qaSideClamp(700, 600), 600);
  // The room is never less than the least width.
  assert.equal(Q.qaSideClamp(700, 100), min);
  assert.equal(Q.qaSideMax(1400), 900);
  assert.equal(Q.qaSideMax(1000), 760);
  assert.equal(Q.qaSideMax(560), min);
  assert.equal(Q.qaSideMax(300), min);
  assert.equal(Q.qaSideMax(0), min);
  assert.equal(Q.qaSideMax(undefined), min);
});

test('the sidebar is offered only where the terminal keeps its room beside it', () => {
  assert.equal(Q.qaSideRoom(560), true);
  assert.equal(Q.qaSideRoom(559), false);
  assert.equal(Q.qaSideRoom(1200), true);
  // A view that is not on screen has no width, which is not "too narrow".
  assert.equal(Q.qaSideRoom(0), true);
  assert.equal(Q.qaSideRoom(undefined), true);
});

test('the reports ask for the widened sidebar, the other layers do not', () => {
  assert.deepEqual([...Q.QA_WIDE_KINDS].sort(), ['html-report', 'report']);
});

test('a failed read of the answers says so in the list, and is not read as there being none', () => {
  const failed = Q.qaListHtml([], 'failed');
  assert.ok(failed.includes('読めませんでした') && !failed.includes('読み込み中'));
  assert.ok(Q.qaListHtml([], 'loading').includes('読み込み中…'));
});

test('widening is offered only where it would make the sidebar wider', () => {
  assert.equal(Q.qaWideUseful(1200, 420), true);
  // 600px area: the terminal keeps 360, so a sidebar of 360 would shrink to 240: no.
  assert.equal(Q.qaWideUseful(600, 360), false);
  assert.equal(Q.qaWideUseful(780, 420), false);
  assert.equal(Q.qaWideUseful(781, 420), false);
  assert.equal(Q.qaWideUseful(790, 420), true);
  assert.equal(Q.qaWideUseful(0, 0), false);
});
