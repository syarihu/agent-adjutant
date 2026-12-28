/* The rules of the hub's wake button (hubWakeBlocked, src/ui/actions.js), run with `node --test`. The rules are the same wherever the
   button is drawn: the hub panel and the chip in 「いまの仕事」. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const src = fs.readFileSync(path.join(__dirname, '..', 'actions.js'), 'utf8');
const cut = re => {
  const m = src.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
const panelSrc = fs.readFileSync(path.join(__dirname, '..', 'task-panel.js'), 'utf8');
const cutPanel = re => {
  const m = panelSrc.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
const posts = [];
const looked = [];
const ctx = vm.createContext({
  BASE: '/b/own', multiBoard: true, boards: [{ slug: 'own' }, { slug: 'other' }], navEpoch: 0, note() {}, refresh: async () => {},
  // The hand-over's buttons are tested in hub-hand-over.test.js.
  handOverSuggestionHtml: () => '', handOverFailureHtml: () => '', hubHandOverPillHtml: () => '', hubHandOverCancelOf: () => null, hubHandOverButtonOf: () => null, hubMoveButtonOf: () => null, hubMoving: new Map(), hubMovingKey: h => `${h.slug}/${h.id}`,
  redrawHubWake() {}, pageHub: () => ({ id: 'own', slug: 'own' }), document: { activeElement: null, body: {}, querySelectorAll: sel => { looked.push(sel); return []; } },
  CSS: { escape: x => x }, boardApi: async (base, p, o) => { posts.push([base, p, o.method]); return { woken: true }; },
  esc: x => String(x), state: { tasks: [], resident: true }, stateNow: () => ctx.state, TOKEN: 'tok',
});
vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'persona.js'), 'utf8'), ctx);
vm.runInContext([
  cut(/^const hubWake = [^\n]*;/m),
  cut(/^const HUB_WAKE_TITLE = [^\n]*;/m),
  cut(/^async function wakeHub[\s\S]*?^}/m),
  cutPanel(/^const hubOther = [^\n]*;/m),
  cutPanel(/^const hubRowOf = [^\n]*;/m),
  cutPanel(/^const hubBaseOf = [^\n]*;/m),
  cutPanel(/^const hubAway = [^\n]*;/m),
  cutPanel(/^const hubPanelWakeBase = [^\n]*;/m),
  cut(/^function hubWakeBlocked[\s\S]*?^}/m),
  cut(/^function hubWakeWhy[\s\S]*?^}/m),
].join('\n'), ctx);
const blocked = (h, base) => { ctx.h = h; ctx.base = base; return vm.runInContext('hubWakeBlocked(h, base)', ctx); };
const hub = (extra = {}) => ({ slug: 'a', unseen: 1, state: { present: true }, ...extra });

test('a running hub with something unseen and a board to ask can be woken', () => {
  assert.strictEqual(blocked(hub(), '/b/a'), '');
  // A board served on its own is asked at the root.
  assert.strictEqual(blocked(hub(), ''), '');
});

test('the reasons come in the order of the board: nothing unseen, no board here, stopped, on its way', () => {
  const stopped = hub({ state: { present: false }, unseen: 0 });
  assert.strictEqual(blocked(stopped, null), '未確認のメッセージはありません');
  assert.strictEqual(blocked(hub({ unseen: undefined }), '/b/a'), '未確認のメッセージはありません');
  assert.strictEqual(blocked(hub({ state: { present: false } }), null), 'この hub のボードはこのサーバーにありません');
  assert.strictEqual(blocked(hub({ state: { present: false } }), '/b/a'), 'hub が止まっています');
  assert.strictEqual(blocked(hub({ state: undefined }), '/b/a'), 'hub が止まっています');
  vm.runInContext('hubWake.busy.a = true', ctx);
  assert.strictEqual(blocked(hub(), '/b/a'), '起こしています');
  // A press on one board leaves another's button alone.
  assert.strictEqual(blocked(hub({ slug: 'b' }), '/b/b'), '');
  vm.runInContext('delete hubWake.busy.a', ctx);
});

test('wakeHub posts to the base it is given, and does nothing while blocked', async () => {
  posts.length = 0;
  await vm.runInContext('wakeHub({ slug: "other", unseen: 1, state: { present: true } }, "/b/other")', ctx);
  assert.deepStrictEqual(posts, [['/b/other', '/api/hub/wake', 'POST']]);
  posts.length = 0;
  await vm.runInContext('wakeHub({ slug: "other", unseen: 0, state: { present: true } }, "/b/other")', ctx);
  await vm.runInContext('wakeHub({ slug: "other", unseen: 1, state: { present: true } }, null)', ctx);
  await vm.runInContext('wakeHub({ slug: "other", unseen: 1, state: { present: false } }, "/b/other")', ctx);
  assert.deepStrictEqual(posts, []);
});

test('the panel wakes the hub on its own board: the page\'s, another served one, or none when this server lacks it', () => {
  const base = h => { ctx.h = h; return vm.runInContext('hubPanelWakeBase(h)', ctx); };
  // `hubOther` compares with the page's hub; another board's is counted by its row in the board list.
  assert.strictEqual(base({ id: 'own', slug: 'own' }), '/b/own');
  assert.strictEqual(base({ id: 'o2', slug: 'other' }), '/b/other');
  assert.strictEqual(base({ id: 'x', slug: 'gone' }), null);
});

test('the hub panel draws the wake button in its 受信箱 card, enabled for an unseen message and off for none', () => {
  const names = ['hubStartWhy', 'hubRunWhy', 'sessionStartRefusal', 'hubWaitWhy', 'sessionPendingRows', 'sinceLabel', 'secTitle', 'kv', 'agentFactsHtml', 'waitingIn', 'hubListMore', 'hubActionOf', 'canRestart', 'restartWhy', 'idleWorktreesHtml', 'when', 'pendingRowHtml', 'hubCountsOf'];
  for (const n of names) ctx[n] = n === 'sessionPendingRows' || n === 'hubCountsOf' ? () => [] : () => '';
  Object.assign(ctx, { state: { tasks: [], resident: true }, stateNow: () => ctx.state, HUB_LIST_MAX: 5, NO_START: 'x', hubActionOf: () => null });
  vm.runInContext(cutPanel(/^function hubDetailHtml[\s\S]*?^}/m), ctx);
  const html = h => { ctx.h = h; return vm.runInContext('hubDetailHtml(h, { present: true })', ctx); };
  const hub = (extra = {}) => ({ id: 'own', slug: 'own', unseen: 1, seen: 0, inbox: [], inboxCount: 1, state: { present: true }, ...extra });
  const on = html(hub());
  assert.match(on, /data-tp-hub="wake" data-wake-slug="own"(?! disabled)[^>]*title="hub の端末/);
  assert.match(html(hub({ unseen: 0, seen: 1 })), /data-tp-hub="wake" data-wake-slug="own" disabled title="未確認のメッセージはありません"/);
  assert.ok(!html(hub({ unseen: 0, seen: 0 })).includes('data-tp-hub="wake"'));
});

test('the hub panel names the hub and the sender of each message by persona, and from stays as the message says', () => {
  const persona = { key: 'builtin:1', name: 'つらら', nameEn: 'tsurara', icon: { shape: 'circle', color: 'blue' } };
  const hub = { id: 'own', slug: 'own', unseen: 0, seen: 0, persona: { ...persona, name: 'どんぐり' }, inbox: [
    { name: 'm1', subject: 'S', kind: 'report', from: 'adjutant-x', counted: true, seen: false, persona },
    { name: 'm2', subject: 'old', kind: 'report', from: 'unknown', counted: false, seen: true }], inboxCount: 2, state: { present: true } };
  ctx.h = hub;
  const html = vm.runInContext('hubDetailHtml(h, { present: true })', ctx);
  assert.ok(html.includes('宛先') && html.includes('どんぐり'));
  assert.ok(html.includes('つらら') && html.includes('report ・ adjutant-x'));
  assert.strictEqual((html.match(/persona-name/g) || []).length, 2);
});

test('focus after a wake goes back only to the woken hub\'s button', async () => {
  const wake = async (button, slug) => {
    looked.length = 0;
    ctx.document.activeElement = button;
    // Focus has fallen to the page by the time the request answers.
    ctx.document.body = {};
    const p = vm.runInContext(`wakeHub({ slug: "${slug}", unseen: 1, state: { present: true } }, "/b/${slug}")`, ctx);
    ctx.document.activeElement = ctx.document.body;
    await p;
    return looked.slice();
  };
  assert.deepStrictEqual(await wake({ dataset: { tpHub: 'wake', wakeSlug: 'a' } }, 'a'), ['[data-tp-hub="wake"][data-wake-slug="a"]']);
  assert.deepStrictEqual(await wake({ dataset: { wkWake: 'k/hub:a', wakeSlug: 'a' } }, 'a'), ['[data-wk-wake="k/hub:a"][data-wake-slug="a"]']);
  // Focus that was not on this hub's button is not restored anywhere.
  assert.deepStrictEqual(await wake({ dataset: { tpHub: 'wake', wakeSlug: 'b' } }, 'a'), []);
});

test('focus after a wake prefers the copy of the button in its own cell of the work list', async () => {
  const focused = [];
  const mk = name => ({ disabled: false, focus: () => focused.push(name) });
  const scope = { dataset: { wkCell: 'tree/k' }, querySelectorAll: () => [mk('own cell')] };
  const other = { dataset: { wkCell: 'new/k' }, querySelectorAll: () => [mk('band')] };
  const had = ctx.document.querySelectorAll;
  ctx.document.querySelectorAll = sel => sel === '[data-wk-cell]' ? [other, scope] : [mk('first')];
  try {
    const button = { dataset: { wkWake: 'k/hub:a', wakeSlug: 'a' }, closest: () => ({ dataset: { wkCell: 'tree/k' } }) };
    ctx.document.activeElement = button;
    ctx.document.body = {};
    const p = vm.runInContext('wakeHub({ slug: "a", unseen: 1, state: { present: true } }, "/b/a")', ctx);
    ctx.document.activeElement = ctx.document.body;
    await p;
    assert.deepStrictEqual(focused, ['own cell']);
  } finally {
    ctx.document.querySelectorAll = had;
  }
});
