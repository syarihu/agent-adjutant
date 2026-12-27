/* The pure half of the answered-questions panel (src/ui/qa-side.js), run with `node --test`. The page's scripts share one global scope, so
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
const Q = vm.runInContext(`({ QA_LIST_SAYS, QA_WIDE_KINDS, qaAnsweredOf, qaListHtml, qaWideButtonHtml, qaLayerHtml })`, ctx);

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

test('a layer has a title that is escaped, a button that hides the panel, and a body that scrolls and can take the keyboard', () => {
  const h = Q.qaLayerHtml({ key: 'k"1', id: 'ttl', title: evil, body: '<p>x</p>' });
  assert.ok(h.includes('data-qa-key="k&quot;1"'));
  assert.ok(h.includes('<h2 class="qd-title" id="ttl">&lt;img'));
  assert.ok(!h.includes('<img'));
  // 「－」 hides the panel back to the strip: it is not the dialog's ×.
  assert.ok(h.includes('data-qa-close') && h.includes('aria-label="隠す"') && h.includes('>remove<') && !h.includes('>close<'));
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

test('the reports ask for the widened panel, the other layers do not', () => {
  assert.deepEqual([...Q.QA_WIDE_KINDS].sort(), ['html-report', 'report']);
});

test('a failed read of the answers says so in the list, and is not read as there being none', () => {
  const failed = Q.qaListHtml([], 'failed');
  assert.ok(failed.includes('読めませんでした') && !failed.includes('読み込み中'));
  assert.ok(Q.qaListHtml([], 'loading').includes('読み込み中…'));
});

test('with no row the list says why, and the panel stays open for each reason', () => {
  const says = status => Q.qaListHtml([], status);
  assert.ok(says('empty').includes('まだ回答した質問はありません') && !says('empty').includes('読み込み中'));
  assert.ok(says('no-task').includes('仕事を選ぶと、その仕事の質問と回答が出ます'));
  assert.ok(says('missing').includes('この仕事は見つかりません') && !says('missing').includes('仕事を選ぶと'));
  assert.ok(says('failed').includes('読めませんでした'));
  assert.ok(says('loading').includes('読み込み中…'));
  // An unknown status is read as the answers being read, never as a blank.
  assert.ok(says('nope').includes('読み込み中…'));
  assert.ok(says('empty').includes('role="status"'));
  // A task with answers draws them whatever the status says.
  const h = Q.qaListHtml([g('a', '20260922T060000Z')], 'empty');
  assert.ok(h.includes('class="td-qa"') && !h.includes('まだ回答した質問はありません'));
  assert.deepEqual(Object.keys(Q.QA_LIST_SAYS).sort(), ['empty', 'failed', 'loading', 'missing', 'no-task']);
});

/* The page's half reads the page: what it must keep is checked on the source. */
test('the panel is the strip\'s first registrant, with its own range and no button in the heading', () => {
  const view = read('qa-side-view.js');
  assert.match(view, /qaStrip = sideToolsRegister\(\{\s*id: 'qa', icon: 'forum', label: '質問と回答', width: \{ min: 320, def: 420, max: 900 \},/);
  for (const call of ['mount: qaMount', 'show: qaShow', 'hide: qaHide', 'resize: qaOnResize', 'select:']) assert.ok(view.includes(call), call);
  assert.ok(!/qaButtonHtml|qaSideButtonOf|data-wk-term-act="qa"/.test(view + read('qa-side.js') + read('my-work.js') + read('my-work-rows.js') + read('my-work-row-html.js') + read('work-term-head.js') + read('work-term-draw.js')));
  assert.ok(!read('work-term-view.js').includes("act === 'qa'"));
  // It does not close itself for having nothing to show, and does not measure the window or keep a width of its own.
  assert.ok(!/QA_SIDE|qaSideWidth|qaAreaWidth|qaSideClose|qaSideShut/.test(view));
  assert.ok(!/prefs\.qaSideWidth\s*=[^=]/.test(read('core.js').replace(/\/\/.*$/gm, '')));
});

test('the panel takes its host from the strip and draws nothing outside it', () => {
  const view = read('qa-side-view.js');
  assert.ok(!view.includes("wk('wk-qa"));
  assert.match(view, /function qaMount\(host\) \{\s*qaSide\.host = host;\s*host\.classList\.add\('wk-qa'\);/);
});

test('Escape in the panel is its own: one layer back, and from the list it hides the panel through the strip', () => {
  const view = read('qa-side-view.js');
  assert.match(view, /function qaPop\(\) \{\s*if \(!qaSide\.stack\.backWanted\(\)\) return qaStrip\?\.close\(\{ focus: true \}\);/);
  assert.match(view, /host\.addEventListener\('keydown', onQaSideKeydown\)/);
});
