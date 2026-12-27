/* The owner level and the 状態 boxes' repository level of 「いまの仕事」 (src/ui/my-work.js), and the items of its repository menu
   (src/ui/my-work-repo-menu.js), run with `node --test`. Both files touch the page as they load, so only the pure helpers are cut out of the source and evaluated here. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const src = fs.readFileSync(path.join(__dirname, '..', 'my-work.js'), 'utf8');
const cut = re => {
  const m = src.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
// STATE_ORDER and stampSecs live in other files of the page; a stub is enough for the ordering the rows here need.
const actions = fs.readFileSync(path.join(__dirname, '..', 'actions.js'), 'utf8');
const cutActions = re => {
  const m = actions.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
// The page's own restart tracking, cut from sessions-start.js.
const sessionsStart = fs.readFileSync(path.join(__dirname, '..', 'sessions-start.js'), 'utf8');
const cutStart = re => {
  const m = sessionsStart.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
const cards = fs.readFileSync(path.join(__dirname, '..', 'cards.js'), 'utf8');
const cutCards = re => {
  const m = cards.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
const repoMenu = fs.readFileSync(path.join(__dirname, '..', 'my-work-repo-menu.js'), 'utf8');
const cutRepoMenu = re => {
  const m = repoMenu.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};
const ctx = vm.createContext({
  boards: [],
  STATE_ORDER: { working: 0, waiting: 1, done: 2 }, stampSecs: () => 0,
  // What the page's other files give: a session's state is its own `state` here, and a board is served as it is named.
  sessionState: s => s.waiting && !s.went ? 'waiting' : s.state, gateFirst: s => !!s.waiting && !s.went, restingState: s => s.rest || 'stopped', workBoardOf: (repo, board) => board, answeredGates: new Map(), HUB_REF: 'hub:', PARENT_REF: 'parent:', nav: { task: null }, workCleanable: () => false, workCleanRowHtml: () => '',
  workRepos: () => [], SESS_REF: 'sess:', work: { doc: null }, esc: x => String(x), pad2: n => String(n).padStart(2, '0'), when: x => `W(${x})`, workGlyphHtml: (st, extra = '', icon = null) => `<g ${st}${icon ? ` ${icon}` : ''}>`,
  // What a row's own markup reads from the page's other files.
  sessionLabel: () => ({ text: 'the title' }), sessionTip: () => '', agoLabel: () => '', minutesSince: () => 0, prRefNumber: () => null, workNewest: () => null, WORK_PR_NOW: {}, agentStateOf: () => 'working',
  requestText: () => '', workAwayChip: () => '', workParkedHtml: () => '', workSaidHtml: m => `<said>${m}</said>`, kindOf: () => ['gate'], workGateWho: (kind, t, passed) => passed ? 'who-passed' : 'who', WORK_SUBAGENTS_SHOWN: 4,
  todoUnseenDot: u => (u ? '<span class="todo-unseen"></span>' : ''),
  httpUrl: u => (/^https?:\/\//i.test(u || '') ? u : null), TOKEN: 'tok',
});
vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'persona.js'), 'utf8'), ctx);
vm.runInContext([
  cutStart(/^const RESTART_MS = [^\n]*;/m),
  cutStart(/^const hubRestarting = [^\n]*;/m),
  cutStart(/^function restartPending[\s\S]*?^}/m),
  cutActions(/^const hubWake = [^\n]*;/m),
  cutActions(/^const HUB_WAKE_TITLE = [^\n]*;/m),
  cutActions(/^function hubWakeBlocked[\s\S]*?^}/m),
  cutActions(/^function hubWakeWhy[\s\S]*?^}/m),
  cutActions(/^const hubTitleRead = [^\n]*;/m),
  cutActions(/^const HUB_TITLE_READ_LABEL = [^\n]*;/m),
  cutActions(/^const hubTitleClock = [^\n]*;/m),
  cutActions(/^function hubTitleWords[\s\S]*?^}/m),
  cutActions(/^function hubTitleMarkHtml[\s\S]*?^}/m),
  cutActions(/^function hubTitleReadBlocked[\s\S]*?^}/m),
  cutActions(/^function hubTitleReadButtonHtml[\s\S]*?^}/m),
  cutActions(/^function hubTitleReadWhy[\s\S]*?^}/m),
  cutActions(/^function hubTitleWhyHtml[\s\S]*?^}/m),
  cut(/^const workHubBase = [^\n]*;/m),
  cut(/^function workTitleToolsHtml[\s\S]*?^}/m),
  cut(/^const WORK_RUNNING = [^\n]*;/m),
  cut(/^const workMerged = [^\n]*;/m),
  cut(/^let workFollowedAddr = [^\n]*;/m),
  cut(/^function workFollowOrg[\s\S]*?^}/m),
  cut(/^const workInShown = [^\n]*;/m),
  cut(/^function workNewShown[\s\S]*?^}/m),
  cut(/^function workReadAll\(\)[\s\S]*?^}/m),
  cut(/^const WORK_LISTED = \[[^\]]*\];/m),
  cut(/^function workRows[\s\S]*?^}/m),
  cut(/^function workBetter[\s\S]*?^}/m),
  cut(/^function workShape[\s\S]*?^}/m),
  cut(/^function workNewOrder[\s\S]*?^}/m),
  cut(/^const WORK_PROGRESS = \{[\s\S]*?^\};/m),
  cut(/^function workClosed[\s\S]*?^}/m),
  cut(/^function workSegments[\s\S]*?^}/m),
  cut(/^const WORK_COUNTED = [^\n]*;/m),
  cut(/^function workProgressCounts[\s\S]*?^}/m),
  cut(/^function workProgressText[\s\S]*?^}/m),
  cut(/^function workProgressHtml[\s\S]*?^}/m),
  cut(/^function workBarHtml[\s\S]*?^}/m),
  cut(/^const workParentName = [^\n]*;/m),
  cut(/^function workParentLine[\s\S]*?^}/m),
  ...['afterTitlesOf', 'afterText'].map(n => fs.readFileSync(path.join(__dirname, '..', 'util.js'), 'utf8').match(new RegExp(`^function ${n}\\([\\s\\S]*?^}`, 'm'))[0]),
  ...['sessionModel', 'modelDisplayName', 'sessionAgentLabel', 'sessionAgentTip'].map(n => fs.readFileSync(path.join(__dirname, '..', 'sessions.js'), 'utf8').match(new RegExp(`^function ${n}\\([\\s\\S]*?^}`, 'm'))[0]),
  cut(/^function parentDetailGroups[\s\S]*?^}/m),
  cut(/^function workSelectedParent[\s\S]*?^}/m),
  cut(/^function workRequestsHtml[\s\S]*?^}/m),
  cut(/^function workHubStartButtonHtml[\s\S]*?^}/m),
  cut(/^function workRowOrder[\s\S]*?^}/m),
  cut(/^const workStateOrder = [^\n]*;/m),
  cut(/^const WORKS_ON_PERSON = [^\n]*;/m),
  cut(/^const WORK_HUB_WORD = [\s\S]*?\};/m),
  cut(/^const workHubWord = [^\n]*;/m),
  cut(/^function workRepoHubChips[\s\S]*?^}/m),
  cut(/^const workHubRunning = [^\n]*;/m),
  cut(/^function workPlaceHubChips[\s\S]*?^}/m),
  cut(/^const WORK_GLYPH = \{[\s\S]*?^\};/m),
  cut(/^const workPercent = [^\n]*;/m),
  cut(/^const WORK_AGENT_TONE = [^\n]*;/m),
  cut(/^const workAgentTone = [^\n]*;/m),
  cut(/^const workHubKind = [^\n]*;/m),
  cut(/^const workIdleLabel = [^\n]*;/m),
  cut(/^const WORK_GATE_WAIT = \{[\s\S]*?^\};/m),
  cut(/^const workGateWait = [^\n]*;/m),
  cut(/^const workChipHtml = [^\n]*;/m),
  cutRepoMenu(/^function workRepoMenuHtml[\s\S]*?^}/m),
  cutRepoMenu(/^const workRepoLabel = [^\n]*;/m),
  cut(/^const WORK_EMPTY_HTML = [^\n]*;/m),
  cut(/^const WORK_MIDDLE_EMPTY_HTML = [^\n]*;/m),
  cut(/^function reviewMiddleKind[\s\S]*?^}/m),
  cut(/^function reviewMiddleEmptyHtml[\s\S]*?^}/m),
  cut(/^const workInboxHtml = [\s\S]*?^\]\.filter\(Boolean\);/m),
  cut(/^const workMergedEnd = [^\n]*;/m),
  cut(/^const workMetaSpan = [^\n]*;/m),
  cut(/^const workOfMark = [^\n]*;/m),
  cutCards(/^function pickedUpPillHtml\(task\) \{[\s\S]*?\n\}\n/m),
  cut(/^function workTurnRowHtml[\s\S]*?^}/m),
  cut(/^function workRowHtml[\s\S]*?^}/m),
  cut(/^function workTermTitleHtml[\s\S]*?^}/m),
  cut(/^function workItemHtml[\s\S]*?^}/m),
  cut(/^function workRefocus[\s\S]*?^}/m),
  cut(/^function workHubWakeButtonHtml[\s\S]*?^}/m),
  cut(/^function workHubWhyHtml[\s\S]*?^}/m),
  cut(/^const workNewest = [^\n]*;/m),
  cut(/^function workNewOrder[\s\S]*?^}/m),
  cut(/^function workFirstTaskRow[\s\S]*?^}/m),
  cut(/^const WORK_LAST_PREFIX = [^\n]*;/m),
  cut(/^const workLastKey = [^\n]*;/m),
  cut(/^function workParseLast[\s\S]*?^}/m),
  cut(/^function workFoldButton[\s\S]*?^}/m),
  cut(/^function workHubGroupName[\s\S]*?^}/m),
  cut(/^function workHiddenHubWaits[\s\S]*?^}/m),
  cut(/^function workListedRepos[\s\S]*?^}/m),
  cut(/^function workListedView[\s\S]*?^}/m),
  cut(/^function workTreeByParent[\s\S]*?^}/m),
  cut(/^function workReadAllButtonHtml[\s\S]*?^}/m),
  cut(/^function workHeadHtml[\s\S]*?^}/m),
  cut(/^function workSummaryHtml[\s\S]*?^}/m),
  cut(/^function workHubWakeHtml[\s\S]*?^}/m),
  cut(/^function workHubChipsHtml[\s\S]*?^}/m),
].join('\n'), ctx);
const plain = v => JSON.parse(JSON.stringify(v));
ctx.input = null;
/* ── hubs as chips on the headings (#599) ── */
const run = (code, vars) => { Object.assign(ctx, vars); return vm.runInContext(code, ctx); };
const hubRow = (id, state, extra = {}) => ({ board: `b-${id}`, session: { id, kind: 'hub', state, present: state !== 'stopped', ...extra }, task: null });
const hubInfo = (id, parent, key = id) => ({ id, parent, key, slug: `b-${id}` });
const judgedOf = obj => new Map(Object.entries(obj));
const chipsOf = (repo, judged = new Map()) => plain(run('workRepoHubChips(repo, 1, judged)', { repo, judged }));

test('the state words: failure and unknown never read as waiting, and a stopped hub is not running', () => {
  const w = st => run('workHubWord(st)', { st });
  assert.strictEqual(w('working'), '作業中');
  assert.strictEqual(w('restarting'), '作業中');
  for (const st of ['done', 'idle', 'waiting', 'permission']) assert.strictEqual(w(st), '待機中');
  assert.strictEqual(w('failed'), 'エラー');
  assert.strictEqual(w('unknown'), '状態不明');
  assert.strictEqual(w('something-new'), '状態不明');
  for (const st of ['stopped', 'ended', 'none']) assert.strictEqual(w(st), '動いていない');
});

test('chips: the repository own hub first, then parent-task hubs by key; a stopped hub still has one', () => {
  const repo = { nwo: 'acme/w', hubs: [hubInfo('p2', true, '#9'), hubInfo('own', false), hubInfo('p1', true, '#2')],
    rows: [hubRow('own', 'stopped')], hubSessions: [{ board: 'b-p2', session: hubRow('p2', 'working').session }, { board: 'b-p1', session: hubRow('p1', 'idle').session }] };
  const chips = chipsOf(repo);
  assert.deepStrictEqual(chips.map(c => c.hub.id), ['own', 'p1', 'p2']);
  assert.strictEqual(chips[0].word, '動いていない');
  assert.strictEqual(chips[0].key, 'b-own/hub:own');
  assert.strictEqual(chips[0].isHub, true);
});

test('chips: a hub with no session has none, and an ended parent-task hub only while it waits', () => {
  const repo = { nwo: 'acme/w', hubs: [hubInfo('own', false), hubInfo('p1', true), hubInfo('p2', true)], rows: [hubRow('own', 'done')],
    hubSessions: [{ board: 'b-p1', session: hubRow('p1', 'ended').session }, { board: 'b-p2', session: hubRow('p2', 'ended').session }] };
  assert.deepStrictEqual(chipsOf(repo).map(c => c.hub.id), ['own']);
  const waits = judgedOf({ 'b-p2/hub:p2': { live: [{ kind: 'gate' }], cls: 'new' } });
  assert.deepStrictEqual(chipsOf(repo, waits).map(c => [c.hub.id, c.waits, c.cls]), [['own', 0, null], ['p2', 1, 'new']]);
  assert.strictEqual(chipsOf({ nwo: 'acme/w', hubs: [hubInfo('own', false)], rows: [], hubSessions: [] }).length, 0);
});

test('chips: what waits comes from the judged entry of the hub; an answered gate is not waited on', () => {
  const waiting = hubRow('own', 'waiting', { waiting: { slug: 'b-own', id: 'g1' } });
  const repo = { nwo: 'acme/w', hubs: [hubInfo('own', false)], rows: [waiting], hubSessions: [] };
  const judged = judgedOf({ 'b-own/hub:own': { live: [{ kind: 'gate' }, { kind: 'gate' }], cls: null } });
  const c = chipsOf(repo, judged)[0];
  assert.deepStrictEqual([c.waits, c.cls], [2, null]);
  const gates = ctx.answeredGates;
  try {
    ctx.answeredGates = new Map([['b-own/g1', true]]);
    // The judged entry is the page's own reading of the same answered gates; the row itself is no longer waiting.
    assert.strictEqual(plain(run('workRepoHubChips(repo, 1, new Map())', { repo }))[0].s.waiting, null);
  } finally {
    ctx.answeredGates = gates;
  }
});

const chip = (id, parent, key = id, slug = `b-${id}`, waits = 0) => ({ id, key: `${slug}/hub:${id}`, nwo: 'acme/w', hub: { id, parent, key: parent ? key : id, slug }, s: { present: true }, st: 'idle', waits, word: '待機中' });
const parentNode = (key, hub, extra = {}) => ({ key: `parent:${key}`, kind: 'parent', parent: { key, hub, ...extra }, rows: [], items: [], hubs: [] });

test('placing: a parent-task hub goes to the parent it runs; the repo own hub and a missing parent get none', () => {
  const own = chip('own', false), p1 = chip('p1', true, '#2', 'b-p1');
  const nodes = [parentNode('#2', 'b-p1'), parentNode('#3', 'b-own'), parentNode('#4', 'b-p1', { missing: true })];
  const rest = plain(run('workPlaceHubChips(chips, nodes)', { chips: [own, p1], nodes }));
  assert.deepStrictEqual(plain(nodes.map(n => n.hubs.map(c => c.id))), [['p1'], [], []]);
  assert.deepStrictEqual(rest.map(c => c.id), ['own']);
});

test('placing: a hub no parent heading takes is left over; one chip is never placed twice', () => {
  const p1 = chip('p1', true, '#2', 'b-p1');
  let nodes = [parentNode('#7', 'b-other')];
  assert.deepStrictEqual(plain(run('workPlaceHubChips(chips, nodes)', { chips: [p1], nodes })).map(c => c.id), ['p1']);
  nodes = [parentNode('#2', 'b-p1'), parentNode('#5', 'b-p1')];
  const rest = plain(run('workPlaceHubChips(chips, nodes)', { chips: [p1], nodes }));
  assert.strictEqual(nodes.flatMap(n => n.hubs).length, 1);
  assert.strictEqual(nodes[0].hubs.length, 1);
  assert.strictEqual(rest.length, 0);
});

const repoA = { nwo: 'acme/a', carrier: 'b-own', parents: [{ key: '#2', hub: 'b-p1', number: 2 }] };
const trow = (id, parent) => ({ key: id, id, repo: repoA, nwo: 'acme/a', st: 'idle', s: {}, task: { id, parent } });
const treeOf = (rows, chipsByRepo, repos = [repoA]) => plain(run('workTreeByParent(rows, byRepo, repos)', { rows, byRepo: chipsByRepo, repos }));
const reposOf = tree => tree;

test('the parent tree: the own hub heads the group of the rows with no parent, first in the repository, and is not a task row', () => {
  const hub = { key: 'h', id: 'b-own/hub:own', repo: repoA, nwo: 'acme/a', st: 'idle', s: {}, isHub: true, task: null };
  const own = chip('own', false), p1 = chip('p1', true, '#2', 'b-p1');
  const [repoNode] = run('workTreeByParent(rows, byRepo, repos)', { rows: [hub, trow('t1', '#2'), trow('t2')], byRepo: new Map([[repoA, [own, p1]]]), repos: [repoA] });
  assert.strictEqual(repoNode.rows.length, 2);
  assert.ok(!repoNode.rows.includes(hub));
  assert.deepStrictEqual(plain(repoNode.hubs.map(c => c.id)), ['own']);
  const [none, parent] = repoNode.items;
  assert.deepStrictEqual([none.key, none.kind, none.hub.id, none.head.id], ['none:acme/a', 'hub', 'own', 'own']);
  assert.deepStrictEqual(plain(none.items.map(i => i.row.key)), ['t2']);
  assert.strictEqual(none.head, own);
  assert.deepStrictEqual(plain(none.rows.map(r => r.key)), ['t2']);
  assert.deepStrictEqual(plain(parent.hubs.map(c => c.id)), ['p1']);
  assert.deepStrictEqual(plain(parent.items.map(i => i.row.key)), ['t1']);
  assert.deepStrictEqual(plain(parent.rows.map(r => r.key)), ['t1']);
  assert.strictEqual(parent.head, p1);
});

test('the parent tree: the hub heads its group, whatever order the tasks sort in', () => {
  const p1 = chip('p1', true, '#2', 'b-p1');
  const early = { ...trow('a-first', '#2'), st: 'waiting' };
  const late = trow('z-last', '#2');
  const [parent] = reposOf(treeOf([late, early], new Map([[repoA, [p1]]])))[0].items;
  assert.strictEqual(parent.head.id, 'p1');
  assert.deepStrictEqual(parent.items.map(i => i.row.key), ['a-first', 'z-last']);
});

test('the parent tree: a parent-task hub no parent group takes is a row after the own hub, named by its key', () => {
  const own = chip('own', false), stray = chip('p9', true, '#9', 'b-p9');
  const [none] = reposOf(treeOf([trow('t2')], new Map([[repoA, [stray, own]]])))[0].items;
  assert.deepStrictEqual(none.items.map(i => [i.row.id, !!i.named]), [['p9', true], ['t2', false]]);
  assert.strictEqual(none.head.id, 'own');
  assert.deepStrictEqual(none.hubs.map(c => c.id), ['own']);
});

test('the parent tree: the hub group is first, above the parents, and only the hub, or only loose rows, is enough for it', () => {
  const [none, parent] = reposOf(treeOf([trow('t1', '#2'), trow('t2')], new Map([[repoA, [chip('own', false), chip('p1', true, '#2', 'b-p1')]]])))[0].items;
  assert.deepStrictEqual([none.kind, parent.kind], ['hub', 'parent']);
  const onlyHub = reposOf(treeOf([], new Map([[repoA, [chip('own', false)]]])))[0].items;
  assert.deepStrictEqual(onlyHub.map(n => [n.kind, n.rows.length, n.items.length]), [['hub', 0, 0]]);
  assert.strictEqual(onlyHub[0].head.id, 'own');
  const onlyLoose = reposOf(treeOf([trow('t2')], new Map()))[0].items;
  assert.deepStrictEqual(onlyLoose.map(n => [n.kind, n.hub, n.hubs.length, n.rows.length, n.items.length]), [['hub', null, 0, 1, 1]]);
  assert.strictEqual(onlyLoose[0].head, null);
  // Only tasks with a parent whose hub runs: no group of rows with no parent, and no own hub, so none at all.
  assert.deepStrictEqual(reposOf(treeOf([trow('t1', '#2')], new Map([[repoA, [chip('p1', true, '#2', 'b-p1')]]])))[0].items.map(n => n.kind), ['parent']);
});

test('the parent tree: the repository counts task rows only, and its chip is its own hub', () => {
  const own = chip('own', false, 'own', 'b-own', 3);
  const [repoNode] = reposOf(treeOf([trow('t1', '#2'), trow('t2')], new Map([[repoA, [own]]])));
  assert.strictEqual(repoNode.rows.length, 2);
  assert.deepStrictEqual(repoNode.hubs.map(c => c.id), ['own']);
});

test('the parent tree places a turn row (a task with nothing running) under its parent, or under none', () => {
  const turn = id => ({ ...trow(id, id === 't1' ? '#2' : undefined), turn: true, st: 'done' });
  const tree = treeOf([turn('t1'), turn('t2')], new Map([[repoA, [chip('p1', true, '#2', 'b-p1')]]]));
  const [none, parent] = reposOf(tree)[0].items;
  assert.deepStrictEqual(parent.items.map(i => i.row.key), ['t1']);
  assert.deepStrictEqual(none.items.map(i => i.row.key), ['t2']);
});

test('the parent tree: a repository with only a hub has a node, one with neither has none', () => {
  const only = treeOf([], new Map([[repoA, [chip('own', false)]]]));
  assert.strictEqual(reposOf(only).length, 1);
  assert.strictEqual(reposOf(only)[0].hubs.length, 1);
  assert.deepStrictEqual(treeOf([], new Map()), []);
});

test('hidden waits: the hub rows below a heading, each once, and not the chip on the heading itself', () => {
  const hubRowOf = (id, waits, key = id) => ({ row: { ...chip(id, true, key, `b-${id}`, waits), isHub: true } });
  const shared = hubRowOf('p1', 2);
  const node = { hubs: [chip('x', false, 'x', 'b-x', 9)], items: [
    { hubs: [], items: [shared, { row: {} }] },
    { hubs: [], items: [{ hubs: [], items: [hubRowOf('p2', 3)] }, shared] },
    { row: { ...chip('x', false, 'x', 'b-x', 9), isHub: true } },
    { row: { key: 't', waits: 7 } },
  ] };
  assert.strictEqual(run('workHiddenHubWaits(node)', { node }), 5);
  assert.strictEqual(run('workHiddenHubWaits(node)', { node: { hubs: [chip('x', false, 'x', 'b-x', 9)], items: [] } }), 0);
});

test('the folded summary says the hub waits only when some do', () => {
  assert.ok(!run('workSummaryHtml([], 0)', {}).includes('account_tree'));
  const html = run('workSummaryHtml([], 3)', {});
  assert.ok(html.includes('account_tree') && html.includes('hub があなたを待っています 3 件'));
});

test('the mark of a chip is marked so a working hub can turn a ring round it', () => {
  const html = st => run('workHubChipsHtml([c], "acme/a", true)', { c: { ...chip('own', false), st } });
  for (const st of ['working', 'restarting', 'idle']) assert.ok(html(st).includes('<span class="material-symbols-outlined wk-hub-mark" aria-hidden="true">account_tree</span>'), st);
  assert.match(html('working'), /class="wk-hub working"/);
  assert.match(html('restarting'), /class="wk-hub working"/);
  assert.doesNotMatch(html('idle'), /class="wk-hub working"/);
});

test('the chip is its own button with the state word, and the waiting badge only when something waits', () => {
  const quiet = run('workHubChipsHtml([c], "acme/a", true)', { c: chip('own', false) });
  assert.match(quiet, /<button type="button" class="wk-hub" data-wk-hub="b-own\/hub:own"/);
  assert.ok(quiet.includes('待機中') && !quiet.includes('front_hand'));
  const busy = run('workHubChipsHtml([c], "acme/a", true)', { c: { ...chip('p1', true, '#2', 'b-p1', 2), st: 'stopped', word: '動いていない', cls: 'new' } });
  assert.ok(busy.includes('hub #2') && busy.includes('front_hand') && busy.includes('wk-hub-wait new') && busy.includes('hub を起動'));
  assert.strictEqual(run('workHubChipsHtml([], "x")', {}), '');
});

const srow = (nwo, id, st, cls, isHub) => ({ key: id, nwo, st, cls, isHub, s: {} });
const schip = (nwo, id, present) => ({ ...chip(id, false), nwo, s: { present } });

test('the chip names the hub by its key only for a parent-task hub on a repository heading', () => {
  const html = (c, named) => run('workHubChipsHtml([c], "acme/a", named)', { c, named });
  const own = html({ ...chip('own', false), hub: { id: 'own', parent: false, key: null, slug: 'b-own' } }, true);
  assert.ok(!own.includes('undefined') && !own.includes('null'));
  assert.ok(own.includes('<span>hub</span>'));
  const onRepo = html(chip('p1', true, '#2', 'b-p1'), true);
  assert.ok(onRepo.includes('<span>hub #2</span>'));
  const onParent = html(chip('p1', true, '#2', 'b-p1'), false);
  assert.ok(onParent.includes('<span>hub</span>') && !onParent.includes('hub #2'));
  const noKey = html({ ...chip('p1', true, '#2', 'b-p1'), hub: { id: 'p1', parent: true, key: null, slug: 'b-p1' } }, true);
  assert.ok(noKey.includes('<span>hub</span>') && !noKey.includes('null'));
});

test('the start hint is only on a stopped hub, not an ended one', () => {
  const hint = st => run('workHubChipsHtml([c], "x", false)', { c: { ...chip('own', false), st } }).includes('hub を起動');
  assert.ok(hint('stopped') && hint('none'));
  assert.ok(!hint('ended') && !hint('working'));
});

test('chips: a hub session the hubs list does not name still gets a chip, as the server falls back to the session', () => {
  const stray = hubRow('x', 'idle', { key: '#8' });
  const repo = { nwo: 'acme/w', hubs: [], rows: [hubRow('own', 'idle')], hubSessions: [{ board: 'b-x', session: stray.session }] };
  const chips = chipsOf(repo);
  assert.deepStrictEqual(chips.map(c => [c.hub.id, c.hub.parent, c.hub.key, c.hub.slug]), [['own', false, null, 'b-own'], ['x', true, '#8', 'b-x']]);
});

test('placing: two parents sharing a hub slug each get the chip of their own key', () => {
  const second = chip('p2', true, '#5', 'b-shared');
  const nodes = [parentNode('#2', 'b-shared'), parentNode('#5', 'b-shared')];
  const rest = plain(run('workPlaceHubChips(chips, nodes)', { chips: [second], nodes }));
  assert.deepStrictEqual(plain(nodes.map(n => n.hubs.map(c => c.id))), [[], ['p2']]);
  assert.strictEqual(rest.length, 0);
});

test('a heading shows the chips of its hubs only while it is folded, and always has its fold button', () => {
  // The pieces the heading calls are stubbed for this test only, and put back after.
  const had = ['workHubChipsHtml', 'workSegments', 'nav'].map(k => [k, k in ctx, ctx[k]]);
  const html = (node, folded) => run('workHeadHtml(node, folded)', { node, folded, nav: {}, workSegments: () => [], workHubChipsHtml: () => '<chips>' });
  try {
    for (const node of [{ kind: 'repo', nwo: 'a/b', key: 'repo:a/b', rows: [], items: [], hubs: [{}] }, { kind: 'brepo', label: 'a/b', key: 'k', rows: [], items: [{}], hubs: [{}] },
      { kind: 'parent', key: 'p', parent: { key: '#2', repo: {} }, rows: [], items: [], hubs: [{}] }, { kind: 'hub', key: 'none:a/b', hub: null, rows: [], items: [], hubs: [{}] }]) {
      assert.ok(html(node, true).includes('<chips>'), node.kind);
      assert.ok(!html(node, false).includes('<chips>'), node.kind);
      for (const folded of [true, false]) assert.ok(html(node, folded).includes('data-wk-fold'), node.kind);
    }
    assert.ok(!html({ kind: 'repo', nwo: 'a/b', key: 'repo:a/b', rows: [], items: [], hubs: [{}] }, false).includes('wk-fold-gap'));
  } finally {
    for (const [k, had_, v] of had) { if (had_) ctx[k] = v; else delete ctx[k]; }
  }
});

test('the group of the rows with no parent is named for its hub and what it is doing, with the unseen count only when above 0', () => {
  const head = node => run('workHeadHtml(node, false)', { node: { key: 'none:a/b', kind: 'hub', rows: [], items: [], hubs: [], ...node } });
  const own = (word, unseen) => ({ ...chip('own', false), word, hub: { id: 'own', parent: false, key: 'own', slug: 'b-own', unseen } });
  assert.ok(head({ hub: own('作業中', 0) }).includes('hub ・ 作業中') && !head({ hub: own('作業中', 0) }).includes('受信箱'));
  const unseen = head({ hub: own('待機中', 3) });
  assert.ok(unseen.includes('hub ・ 待機中') && unseen.includes('受信箱 未確認 3') && unseen.includes('role="img" aria-label="受信箱の未確認 3 件"'));
  assert.ok(head({ hub: own('動いていない', 0) }).includes('hub ・ 動いていない'));
  const none = head({ hub: null });
  assert.ok(none.includes('>hub<') && !none.includes('親なし') && !none.includes('・'));
});

test('a group the hub heads has the fold button and the count for its heading, and the summary only while folded', () => {
  const node = { key: 'none:a/b', kind: 'hub', rows: [{ st: 'working' }], items: [{}], hubs: [], head: chip('own', false) };
  const open = run('workHeadHtml(node, false)', { node });
  assert.ok(open.includes('data-wk-fold="none:a/b"') && open.includes('wk-count') && !open.includes('wk-sum') && !open.includes('wk-head-main'));
  assert.ok(run('workHeadHtml(node, true)', { node }).includes('wk-sum'));
  const parent = { ...node, kind: 'parent', parent: { key: '#2', number: 2, title: 'Parent' } };
  assert.ok(run('workHeadHtml(node, false)', { node: parent }).includes('#2 Parent'));
});

test('the group name escapes what it draws', () => {
  const plainEsc = ctx.esc;
  ctx.esc = x => String(x).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  try {
    const hub = { ...chip('own', false), word: '<b>x</b>', hub: { id: 'own', parent: false, key: 'own', slug: 'b-own', unseen: 1 } };
    const html = run('workHeadHtml(node, false)', { node: { key: 'none:a/b', kind: 'hub', rows: [], items: [], hubs: [hub], hub } });
    assert.ok(html.includes('hub ・ &lt;b&gt;x&lt;/b&gt;') && !html.includes('<b>x</b>'));
  } finally {
    ctx.esc = plainEsc;
  }
});

test('the folded hub-waits item is an image with its own label', () => {
  const html = run('workSummaryHtml([], 2)', {});
  assert.ok(html.includes('role="img" aria-label="hub があなたを待っています 2 件"'));
});

test('a hub that is not running reads as not running even with a gate open, and keeps its waiting badge', () => {
  const stopped = hubRow('own', 'idle', { present: false, waiting: { slug: 'b-own', id: 'g9' } });
  const repo = { nwo: 'acme/w', hubs: [hubInfo('own', false)], rows: [stopped], hubSessions: [] };
  const judged = judgedOf({ 'b-own/hub:own': { live: [{ kind: 'gate' }], cls: 'new' } });
  const [c] = run('workRepoHubChips(repo, 1, judged)', { repo, judged });
  assert.deepStrictEqual([c.st, c.word, c.waits], ['stopped', '動いていない', 1]);
  const html = run('workHubChipsHtml([c], "acme/a", false)', { c });
  assert.ok(html.includes('wk-hub off') && html.includes('hub を起動') && html.includes('front_hand'));
});

test('placing: a keyed chip no parent matches goes to the repository heading, even when a parent shares its slug', () => {
  const lone = chip('p9', true, '#9', 'b-shared');
  const nodes = [parentNode('#2', 'b-shared')];
  const rest = plain(run('workPlaceHubChips(chips, nodes)', { chips: [lone], nodes }));
  assert.deepStrictEqual(rest.map(c => c.id), ['p9']);
  assert.strictEqual(nodes[0].hubs.length, 0);
});

test('placing: a chip with no key falls back to the parent whose hub has its slug', () => {
  const keyless = { ...chip('p1', true, '#2', 'b-p1'), hub: { id: 'p1', parent: true, key: null, slug: 'b-p1' } };
  const nodes = [parentNode('#2', 'b-p1')];
  assert.strictEqual(plain(run('workPlaceHubChips(chips, nodes)', { chips: [keyless], nodes })).length, 0);
  assert.deepStrictEqual(plain(nodes[0].hubs.map(c => c.id)), ['p1']);
});

// workListedRepos: an idle repository is left out of 「いまの仕事」.
const lrA = { nwo: 'acme/a' }, lrB = { nwo: 'acme/b' }, lrC = { nwo: 'zed/c' };
const lrow = (repo, st, cls = null, extra = {}) => ({ key: `${repo.nwo}#${st}${cls}`, id: `${repo.nwo}#${st}${cls}`, repo, nwo: repo.nwo, st, cls, s: {}, ...extra });
const lchip = (repo, present, waits = 0, parent = false) => ({ ...chip(parent ? 'p1' : 'own', parent, '#2', parent ? 'b-p1' : 'b-own', waits), repo, nwo: repo.nwo, s: { present } });
const listedOf = (repos, rows, turns, byRepo, keep) => plain(run('[...workListedRepos(repos, rows, turns, byRepo, keep)].map(r => r.nwo)', { repos, rows, turns, byRepo: new Map(byRepo), keep: keep ?? null }));

test('listed repositories: one with only a stopped own hub is left out', () => {
  assert.deepStrictEqual(listedOf([lrA], [], [], [[lrA, [lchip(lrA, false)]]]), []);
});

test('listed repositories: rows that are done, stopped or failed with no class leave it out', () => {
  const rows = ['done', 'stopped', 'failed'].map(st => lrow(lrA, st));
  assert.deepStrictEqual(listedOf([lrA], rows, [], []), []);
});

test('listed repositories: a running hub keeps it, whatever its state word says', () => {
  for (const st of ['idle', 'done', 'failed']) {
    assert.deepStrictEqual(listedOf([lrA], [], [], [[lrA, [{ ...lchip(lrA, true), st }]]]), ['acme/a']);
  }
});

test('listed repositories: a stopped hub with requests it has not read keeps it, so its row can say so and start it', () => {
  const hub = { ...lchip(lrA, false), hub: { ...lchip(lrA, false).hub, requestsUnseen: 2 } };
  assert.deepStrictEqual(listedOf([lrA], [], [], [[lrA, [hub]]]), ['acme/a']);
  assert.deepStrictEqual(listedOf([lrA], [], [], [[lrA, [lchip(lrA, false)]]]), []);
});

test('listed repositories: a stopped hub with something waiting on the person keeps it', () => {
  assert.deepStrictEqual(listedOf([lrA], [], [], [[lrA, [lchip(lrA, false, 1)]]]), ['acme/a']);
});

test('listed repositories: a session that is running keeps it', () => {
  for (const st of ['working', 'idle', 'unknown', 'restarting']) assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, st)], [], []), ['acme/a'], st);
});

test('listed repositories: a read done row with nothing else lets it idle out; one with a PR or a park keeps it (#600)', () => {
  const live = (...kinds) => ({ live: kinds.map(kind => ({ kind })) });
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'done', null, live())], [], []), []);
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'done', null, live('done'))], [], []), []);
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'failed', null, live('failed'))], [], []), []);
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'done', null, live('pr'))], [], []), ['acme/a']);
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'done', null, live('parked'))], [], []), ['acme/a']);
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'done', 'new', live('done'))], [], []), ['acme/a']);
});

test('listed repositories: a waiting or permission row keeps it even with no class', () => {
  for (const st of ['waiting', 'permission']) assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, st)], [], []), ['acme/a'], st);
});

test('listed repositories: a row with no session, which is in the lists by its class, keeps it', () => {
  const turn = lrow(lrA, 'waiting', 'new', { s: {}, turn: true });
  assert.deepStrictEqual(listedOf([lrA], [], [turn], []), ['acme/a']);
  assert.deepStrictEqual(listedOf([lrA], [], [lrow(lrA, 'done', null, { turn: true })], []), []);
});

test('listed repositories: one that could not be read stays, so its notice is not lost', () => {
  assert.deepStrictEqual(listedOf([{ ...lrA, error: 'boom' }], [], [], []), ['acme/a']);
});

test('listed repositories: the one holding the selection stays, though it is idle', () => {
  assert.deepStrictEqual(listedOf([lrA, lrB], [], [], [], lrB), ['acme/b']);
});

test('listed repositories: a running parent-task hub alone keeps its repository', () => {
  assert.deepStrictEqual(listedOf([lrA], [], [], [[lrA, [lchip(lrA, true, 0, true)]]]), ['acme/a']);
});

test('listed repositories: idle ones are left out of the tree', () => {
  const idle = lrow(lrB, 'done'), busy = lrow(lrA, 'working');
  const byRepo = new Map([[lrA, [lchip(lrA, true)]], [lrB, [lchip(lrB, false)]], [lrC, [lchip(lrC, false)]]]);
  const v = run('workListedView([a, b, c], rows, [], byRepo)', { a: lrA, b: lrB, c: lrC, rows: [busy, idle], byRepo });
  assert.deepStrictEqual(plain(v.repos.map(r => r.nwo)), ['acme/a']);
  const tree = plain(run('workTreeByParent(v.rows, v.chipsByRepo, v.repos)', { v }));
  assert.deepStrictEqual(tree.map(r => r.nwo), ['acme/a']);
  assert.ok(!JSON.stringify(tree).includes('acme/b') && !JSON.stringify(tree).includes('zed/c'));
  assert.deepStrictEqual(plain(run('workTreeByParent(rows, new Map(), [a, b])', { a: lrA, b: lrB, rows: run('workListedView([a, b], rows, [], new Map())', { a: lrA, b: lrB, rows: [idle] }).rows })), []);
});

test('listed repositories: the keep given to the view keeps an idle repository with its rows and chip', () => {
  const idle = lrow(lrB, 'done');
  const byRepo = new Map([[lrB, [lchip(lrB, false)]]]);
  const v = run('workListedView([b], rows, [], byRepo, b)', { b: lrB, rows: [idle], byRepo });
  assert.deepStrictEqual([v.rows.length, v.chips.length, v.repos.length], [1, 1, 1]);
});

/* ── the wake button beside a hub's chip ── */
const wakeChip = (hub = {}, extra = {}) => ({ ...chip('own', false), hub: { id: 'own', parent: false, key: 'own', slug: 'b-own', unseen: 2, state: { present: true }, ...hub }, wakeBase: '/b/b-own', ...extra });
const chipHtml = c => run('workHubChipsHtml([c], "acme/a", true)', { c });

test('wake: no button when nothing is unseen or the count is missing', () => {
  for (const unseen of [0, undefined]) assert.ok(!chipHtml(wakeChip({ unseen })).includes('data-wk-wake'));
});

test('wake: an enabled button is the chip\'s sibling with the count, never inside the chip', () => {
  const html = chipHtml(wakeChip());
  assert.match(html, /<button type="button" class="wk-hub-wake" data-wk-wake="b-own\/hub:own" data-wake-slug="b-own" aria-label="hub を起こす（受信箱の未確認 2 件）"/);
  assert.ok(!/<button type="button" class="wk-hub-wake"[^>]* disabled/.test(html));
  const chipPart = html.slice(html.indexOf('<button type="button" class="wk-hub"'), html.indexOf('</button>') + 9);
  assert.ok(!chipPart.includes('data-wk-wake') && !chipPart.includes('notifications_active'));
  assert.ok(html.indexOf('data-wk-wake') > html.indexOf('</button>'));
});

test('wake: disabled with the reason when the hub is stopped, its board is not here, or a wake is on its way', () => {
  const off = c => { const m = chipHtml(c).match(/<button type="button" class="wk-hub-wake"[^>]*>/)[0]; return [/ disabled/.test(m), m.match(/title="([^"]*)"/)[1]]; };
  assert.deepStrictEqual(off(wakeChip({ state: { present: false } })), [true, 'hub が止まっています']);
  assert.deepStrictEqual(off(wakeChip({}, { wakeBase: null })), [true, 'この hub のボードはこのサーバーにありません']);
  run('hubWake.busy["b-own"] = true', {});
  // The label names the button whatever the reason; the reason is the title.
  assert.ok(chipHtml(wakeChip({ state: { present: false } })).includes('aria-label="hub を起こす（受信箱の未確認 2 件）"'));
  try {
    assert.deepStrictEqual(off(wakeChip()), [true, '起こしています']);
  } finally {
    run('delete hubWake.busy["b-own"]', {});
  }
});

test('wake: the reason it did not wake is escaped, in a live region, and gone once nothing is unseen', () => {
  const plainEsc = ctx.esc;
  ctx.esc = x => String(x).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  run('hubWake.why["b-own"] = "入力しませんでした: <b>x</b>"', {});
  try {
    assert.ok(chipHtml(wakeChip()).includes('<span class="hub-wake-why wk-hub-why" role="status">入力しませんでした: &lt;b&gt;x&lt;/b&gt;</span>'));
    assert.ok(chipHtml(wakeChip({ unseen: 0 })).indexOf('hub-wake-why') < 0);
    assert.strictEqual(run('hubWake.why["b-own"]', {}), undefined);
  } finally {
    ctx.esc = plainEsc;
    run('delete hubWake.why["b-own"]', {});
  }
});

test('wake: a hub with no unseen messages forgets its reason', () => {
  run('hubWake.why["b-own"] = "入力しませんでした"', {});
  assert.strictEqual(run('hubWakeWhy(h)', { h: { slug: 'b-own', unseen: 1 } }), '入力しませんでした');
  assert.strictEqual(run('hubWakeWhy(h)', { h: { slug: 'b-own', unseen: 0 } }), '');
  assert.strictEqual(run('hubWake.why["b-own"]', {}), undefined);
});

test('wake: a chip carries the base of its hub\'s board only when this server has it', () => {
  const repo = { nwo: 'acme/w', hubs: [hubInfo('own', false)], rows: [hubRow('own', 'done')], hubSessions: [] };
  run('boards = [{ slug: "b-own" }]', {});
  try {
    assert.strictEqual(chipsOf(repo)[0].wakeBase, '/b/b-own');
    run('boards = [{ slug: "other" }]', {});
    assert.strictEqual(chipsOf(repo)[0].wakeBase, null);
  } finally {
    run('boards = []', {});
  }
});

test('wake: a folded repository heading and a folded parent heading both show the button of their hub', () => {
  const repoNode = { key: 'repo:acme/w', kind: 'repo', nwo: 'acme/w', label: 'acme/w', rows: [], items: [], hubs: [wakeChip()] };
  assert.ok(run('workHeadHtml(node, true)', { node: repoNode }).includes('data-wk-wake="b-own/hub:own"'));
  assert.ok(!run('workHeadHtml(node, false)', { node: repoNode }).includes('data-wk-wake'));
  // The parent heading takes the same chips through `workHubChipsHtml`.
  const p1 = wakeChip({ id: 'p1', parent: true, key: '#2', slug: 'b-p1' }, { key: 'b-p1/hub:p1', wakeBase: '/b/b-p1' });
  assert.ok(run('workHubChipsHtml([c], "t")', { c: p1 }).includes('data-wk-wake="b-p1/hub:p1"'));
});

/* ── a hub as a row (#610) ── */
const hubItem = (hub = {}, extra = {}) => ({ ...wakeChip(hub), id: 'b-own/hub:own', isHub: true, turn: false, task: null, data: { now: 1 },
  s: { present: true, agent: 'claude', agentSession: { model: 'opus', contextPercent: 42, lastMessage: 'did a thing\nmore', subagents: [{ type: 'x' }] } }, ...extra });
const itemHtml = (r, place = 'tree', named = false) => run('workItemHtml(r, place, named)', { r, place, named });
// The markup with every `<button ...>...</button>` taken out one level deep, to find what sits outside the row button.
const outsideRow = html => html.replace(/<button type="button" class="wk-row[\s\S]*?<\/button>/, '');

test('a hub row carries what a session row does, with the inbox counts in place of the branch', () => {
  const html = itemHtml(hubItem({ unseen: 2, seen: 4 }, {}), 'tree');
  const rowPart = html.match(/<button type="button" class="wk-row[\s\S]*?<\/button>/)[0];
  assert.ok(rowPart.includes('data-wk="b-own/hub:own"') && rowPart.includes('<g idle hub>'));
  assert.ok(rowPart.includes('リポジトリ hub') && rowPart.includes('claude / Opus') && rowPart.includes('class="wk-who-text"') && rowPart.includes('title="claude / Opus (opus)"') && rowPart.includes('Context: 42%') && rowPart.includes('data-agent="claude"') && rowPart.includes('wk-line tree') && rowPart.includes('└ x'));
  assert.ok(rowPart.includes('<said>did a thing\nmore</said>'));
  assert.ok(rowPart.includes('受信箱 未確認 2') && rowPart.includes('確認済み 4'));
  assert.ok(!rowPart.includes('wk-tag'));
  assert.ok(rowPart.includes('動いていない') === false && rowPart.includes('待機中'));
  const withBranch = itemHtml(hubItem({}, { s: { present: true, branch: 'feat/x', agentSession: {} } }), 'tree');
  assert.ok(!withBranch.includes('feat/x'));
});

test('a session row shows agent / model from ledger or fallback, keeps one-line ellipsis markup, and escapes model names', () => {
  const mk = s => itemHtml({ ...hubItem(), isHub: false, id: 'k', key: 'k', st: 'working', s }, 'tree');
  const saved = mk({ present: true, agent: 'claude', model: 'claude-opus-5-5', agentSession: {} });
  assert.ok(saved.includes('<span class="wk-who" title="claude / Opus 5.5 (claude-opus-5-5)">'), saved);
  assert.ok(saved.includes('<span class="wk-who-text">claude / Opus 5.5</span>'), saved);

  const live = mk({ present: true, agent: 'claude', model: 'sonnet', agentSession: { model: 'Opus 5.5' } });
  assert.ok(live.includes('<span class="wk-who" title="claude / Opus 5.5">'), live);
  assert.ok(live.includes('<span class="wk-who-text">claude / Opus 5.5</span>'), live);

  const stopped = mk({ present: false, agent: 'agy', model: 'gemini-2.5-pro' });
  assert.ok(stopped.includes('<span class="wk-who" title="agy / gemini-2.5-pro">'), stopped);
  assert.ok(stopped.includes('<span class="wk-who-text">agy / gemini-2.5-pro</span>'), stopped);

  const agentOnly = mk({ present: true, agent: 'codex', agentSession: {} });
  assert.ok(agentOnly.includes('<span class="wk-who"><span class="material-symbols-outlined'), agentOnly);
  assert.ok(agentOnly.includes('<span class="wk-who-text">codex</span>'), agentOnly);

  const prevEsc = ctx.esc;
  try {
    ctx.esc = s => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
    const evil = mk({ present: true, agent: 'claude', model: '"><img src=x>', agentSession: {} });
    assert.ok(!evil.includes('<img'), evil);
    assert.ok(evil.includes('&quot;&gt;&lt;img src=x&gt;'), evil);
  } finally {
    ctx.esc = prevEsc;
  }
  // Check the CSS keeps .wk-who bounded to one line with ellipsis truncation while .wk-agent can wrap.
  const css = fs.readFileSync(path.join(__dirname, '..', 'my-work.css'), 'utf8');
  assert.match(css, /\.wk-agent\s*\{[^}]*flex-wrap:\s*wrap/);
  assert.match(css, /\.wk-who\s*\{[^}]*max-width:\s*100%/);
  assert.match(css, /\.wk-who-text\s*\{[^}]*white-space:\s*nowrap/);
  assert.match(css, /\.wk-who-text\s*\{[^}]*text-overflow:\s*ellipsis/);

  // Terminal heading carries the raw model id in a title tooltip when shortened, escaped.
  const sel = { repo: { nwo: 'acme/w', hubs: [] }, row: { session: { branch: 'feat/x' }, task: { id: 't1', title: 'T' } } };
  const head = run('workTermTitleHtml(sel, null, "claude / Sonnet 4.5", "claude / Sonnet 4.5 (claude-sonnet-4-5-20250929)")', { sel });
  assert.ok(head.meta.includes('<span title="claude / Sonnet 4.5 (claude-sonnet-4-5-20250929)">claude / Sonnet 4.5</span>'), head.meta);
  const headPlain = run('workTermTitleHtml(sel, null, "codex / gpt-5-codex", "codex / gpt-5-codex")', { sel });
  assert.ok(!headPlain.meta.includes('<span title='), headPlain.meta);
});

test('a row whose worker went on past its gate keeps the gate line, marked, and is not in the waiting state', () => {
  const row = went => itemHtml({ ...hubItem(), isHub: false, id: 'k', key: 'k', st: went ? 'working' : 'waiting',
    s: { present: true, agent: 'claude', waiting: { kind: 'plan' }, went, agentSession: {} } }, 'tree');
  assert.ok(row(true).includes('who-passed') && row(true).includes('<g working>') && !row(true).includes('<g waiting>'));
  assert.ok(row(false).includes('who') && !row(false).includes('who-passed') && row(false).includes('<g waiting>'));
});

test('a hub row has no inbox spans for empty counts, and names a parent-task hub by its key only when told to', () => {
  const quiet = itemHtml(hubItem({ unseen: 0, seen: 0 }), 'tree');
  assert.ok(!quiet.includes('受信箱') && !quiet.includes('確認済み'));
  const parent = hubItem({ id: 'p1', parent: true, key: '#9', slug: 'b-p1', unseen: 0 }, { key: 'b-p1/hub:p1', id: 'b-p1/hub:p1' });
  assert.ok(itemHtml(parent, 'tree', true).includes('親 hub #9'));
  assert.ok(itemHtml(parent, 'tree', false).includes('親 hub') && !itemHtml(parent, 'tree', false).includes('#9'));
  assert.ok(!itemHtml(hubItem({ unseen: 0 }), 'tree', true).includes('undefined'));
});

test('a hub row has its wake button beside the row button, never inside it', () => {
  const html = itemHtml(hubItem({ unseen: 2 }), 'tree');
  assert.match(html, /^<div class="wk-band-row wk-hub-row" data-wk-cell="tree\/b-own\/hub:own"><button type="button" class="wk-row/);
  assert.ok(!html.match(/<button type="button" class="wk-row[\s\S]*?<\/button>/)[0].includes('data-wk-wake'));
  const rest = outsideRow(html);
  assert.ok(rest.includes('<span class="wk-acts">') && rest.includes('data-wk-wake="b-own/hub:own"') && !rest.includes('data-wk-read'));
  // Nothing unseen: no wake button, and no empty actions either.
  const quiet = itemHtml(hubItem({ unseen: 0 }), 'tree');
  assert.ok(!quiet.includes('data-wk-wake') && !quiet.includes('wk-acts'));
});

test('a parent-task hub row says where its title stands in the title line, and has the read button beside the row', () => {
  const hub = { parent: true, key: 'ALPHA-9', titleState: { status: 'read', reading: false, total: 5, completed: 2 } };
  const html = itemHtml(hubItem(hub), 'tree');
  const rowPart = html.match(/<button type="button" class="wk-row[\s\S]*?<\/button>/)[0];
  assert.ok(rowPart.includes('サブ Issue 完了 2 / 5') && !rowPart.includes('data-hub-title-read'));
  const rest = outsideRow(html);
  assert.ok(rest.includes('data-hub-title-read="b-own"') && rest.includes('hub-title-why wk-hub-why'));
  // The repository's own hub has no title state: nothing is added.
  const own = itemHtml(hubItem({ parent: false }), 'tree');
  assert.ok(!own.includes('hub-title') && !own.includes('data-hub-title-read'));
});

test('a parent heading draws the title state of the hub that gave it its title, found by slug, beside its main button', () => {
  const repo = { hubs: [
    { slug: 'x', titleState: { status: 'pending', reading: true } },
    { slug: 'b-own', titleState: { status: 'failed', why: 'nope', retryAt: 0 } },
  ] };
  const head = parent => run('workHeadHtml(node, false)', { node: { kind: 'parent', key: 'p', parent: { key: 'acme/widget#9', repo, ...parent }, rows: [], items: [], hubs: [] },
    nav: {} });
  ctx.boards = [{ slug: 'b-own' }];
  const html = head({ titleHub: 'b-own' });
  assert.ok(html.includes('data-hub-title-read="b-own"') && html.includes('タイトルを読めませんでした: nope'));
  assert.ok(!html.includes('data-hub-title-read="x"') && !html.includes('タイトルを読み込み中'));
  // Outside the heading's main button, never inside it.
  assert.ok(!html.match(/<(button|span) class="wk-head-main"[\s\S]*?<\/(button|span)>/)[0].includes('hub-title'));
  assert.ok(!head({}).includes('hub-title'));
  // A hub that is read has its progress in the button's tooltip only: the heading counts merges itself.
  repo.hubs[1].titleState = { status: 'read', reading: false, total: 5, completed: 2 };
  const read = head({ titleHub: 'b-own' });
  assert.ok(!read.includes('hub-title-mark') && read.includes('サブ Issue 完了 2 / 5'));
  ctx.boards = [];
});

test('a hub row in 新着 has 既読 as well as the wake button, both beside the row', () => {
  const rest = outsideRow(itemHtml(hubItem({ unseen: 1 }, { cls: 'new' }), 'tree'));
  assert.ok(rest.includes('data-wk-read="b-own/hub:own"') && rest.includes('data-wk-wake="b-own/hub:own"'));
  assert.ok(!outsideRow(itemHtml(hubItem({ unseen: 1 }), 'tree')).includes('data-wk-read'));
});

test('a task row is a bare row button unless it is new, and then has 既読 beside it, wherever it sits', () => {
  const task = { key: 'b/t1', id: 'b/t1', st: 'working', s: { present: true }, data: { now: 1 }, task: { id: 't1' } };
  assert.ok(itemHtml(task, 'tree').startsWith('<button type="button" class="wk-row'));
  assert.ok(itemHtml({ ...task, cls: 'new' }, 'tree').startsWith('<div class="wk-band-row" '));
});

test('a new row has the unread dot inside its row button, and a row that is not new has none', () => {
  const dots = html => (html.match(/class="todo-unseen"/g) || []).length;
  const inRow = html => dots(html.match(/<button type="button" class="wk-row[\s\S]*?<\/button>/)[0]);
  const session = { key: 'b/t1', id: 'b/t1', st: 'working', s: { present: true }, data: { now: 1 }, task: { id: 't1' } };
  const turn = { ...session, turn: true, entry: {}, live: [], r: null };
  for (const r of [session, turn]) {
    assert.strictEqual(dots(itemHtml({ ...r, cls: 'new' }, 'tree')), 1);
    assert.strictEqual(inRow(itemHtml({ ...r, cls: 'new' }, 'tree')), 1);
    assert.strictEqual(dots(itemHtml({ ...r, cls: null }, 'tree')), 0);
  }
});

test('a folded node counts the hubs below it once, and a stopped hub is not counted from its row twice', () => {
  const hub = { ...hubItem(), waits: 2 };
  const node = { hubs: [], items: [{ items: [{ row: hub, place: 'tree' }] }, { items: [{ row: hub, place: 'new' }] }] };
  assert.strictEqual(run('workHiddenHubWaits(node)', { node }), 2);
});

test('the new rows are the ones of class new, in the order the tree draws them: a group\'s head, then what is under it', () => {
  const mk = (id, cls) => ({ key: id, id, cls, st: 'waiting', s: {} });
  const tree = [{ key: 'repo:a', kind: 'repo', items: [
    { key: 'g1', kind: 'hub', head: mk('h1', 'new'), items: [{ row: mk('t1', 'new'), place: 'tree' }, { row: mk('t2', null), place: 'tree' }] },
    { key: 'g2', kind: 'parent', head: mk('h2', null), items: [{ row: mk('t3', 'new'), place: 'tree' }] },
    { key: 'g3', kind: 'hub', head: null, items: [{ row: mk('t4', 'new'), place: 'tree' }] },
  ] }];
  assert.deepStrictEqual(plain(run('workNewOrder(tree)', { tree })), ['h1', 't1', 't3', 't4']);
});

test('a parent-task hub no parent group takes is tagged with its key in the own group', () => {
  const stray = { ...chip('p1', true, '#9', 'b-p1'), nwo: 'acme/a' };
  const [repoNode] = treeOf([], new Map([[repoA, [stray]]]));
  const [none] = repoNode.items;
  assert.strictEqual(none.items[0].named, true);
  assert.ok(run('workItemHtml(r, "tree", n)', { r: { ...hubItem({ id: 'p1', parent: true, key: '#9', slug: 'b-p1', unseen: 0 }), key: none.items[0].row.key }, n: none.items[0].named }).includes('親 hub #9'));
});

test('a hub row puts the wake reason on a line of its own, outside the buttons and the row', () => {
  run('hubWake.why["b-own"] = "入力しませんでした: 長い理由"', {});
  try {
    const html = itemHtml(hubItem({ unseen: 2 }), 'tree');
    const rest = outsideRow(html);
    const acts = rest.match(/<span class="wk-acts">[\s\S]*?<\/button><\/span>/)[0];
    assert.ok(acts.includes('data-wk-wake') && !acts.includes('hub-wake-why'));
    assert.ok(rest.includes('<span class="hub-wake-why wk-hub-why" role="status">入力しませんでした: 長い理由</span></div>'));
    assert.ok(!html.match(/<button type="button" class="wk-row[\s\S]*?<\/button>/)[0].includes('hub-wake-why'));
    // A folded heading's chip keeps the reason beside its button.
    assert.ok(chipHtml(wakeChip()).includes('hub-wake-why'));
  } finally {
    run('delete hubWake.why["b-own"]', {});
  }
});

test('a hub chip carries the entry and the away count of its judged entry, as a session row does', () => {
  const repo = { nwo: 'acme/w', hubs: [hubInfo('own', false)], rows: [hubRow('own', 'done')], hubSessions: [] };
  const entry = { id: 'b-own/hub:own' };
  const [c] = chipsOf(repo, judgedOf({ 'b-own/hub:own': { entry, live: [], cls: null, away: 3 } }));
  assert.deepStrictEqual([c.entry, c.away], [entry, 3]);
  const [none] = chipsOf(repo);
  assert.deepStrictEqual([none.entry, none.away], [null, 0]);
  ctx.workAwayChip = r => r > 0 ? `+${r}` : '';
  try {
    assert.ok(itemHtml({ ...hubItem(), away: 3 }, 'tree').includes('<span>+3</span>'));
  } finally { ctx.workAwayChip = () => ''; }
});

test('focus after a rebuild goes back to the copy in the same cell, else to the first', () => {
  const log = [];
  const el = (name, cell, held) => ({ dataset: { wkCell: cell }, matches: sel => sel === held, querySelector: sel => sel === held ? inner : null, focus: () => log.push(name) });
  const inner = { focus: () => log.push('inner') };
  const band = el('band', 'new/k', '[data-wk="k"]'), group = el('group', 'tree/k', '[data-wk="k"]');
  const first = { focus: () => log.push('first') };
  const root = { querySelectorAll: () => [band, group], querySelector: () => first };
  const go = (held, cell) => { log.length = 0; run('workRefocus(root, held, cell)', { root, held, cell }); return log.slice(); };
  assert.deepStrictEqual(go('[data-wk="k"]', 'tree/k'), ['group']);
  assert.deepStrictEqual(go('[data-wk="k"]', 'new/k'), ['band']);
  assert.deepStrictEqual(go('[data-wk-wake="k"]', 'tree/k'), ['first']);
  assert.deepStrictEqual(go('[data-wk="k"]', 'gone'), ['first']);
  assert.deepStrictEqual(go('[data-wk="k"]', null), ['first']);
  assert.deepStrictEqual(go(null, 'tree/k'), []);
  // A wake button inside the wrapper of the cell is found within it.
  const wrap = { dataset: { wkCell: 'tree/k' }, matches: () => false, querySelector: () => inner };
  assert.deepStrictEqual((log.length = 0, run('workRefocus(root, held, cell)', { root: { querySelectorAll: () => [band, wrap], querySelector: () => first }, held: '[data-wk-wake="k"]', cell: 'tree/k' }), log.slice()), ['inner']);
});

/* ── the list as the organisation's repositories, hubs and sessions (#728) ── */

test('with one repository chosen the tree is that repository\'s groups, with no repository node', () => {
  const rows = [trow('t1', '#2'), trow('t2')];
  const byRepo = new Map([[repoA, [chip('own', false), chip('p1', true, '#2', 'b-p1')]]]);
  const withHeadings = treeOf(rows, byRepo);
  assert.deepStrictEqual(withHeadings.map(n => n.kind), ['repo']);
  const flat = plain(run('workTreeByParent(rows, byRepo, [repoA], { headings: false })', { rows, byRepo, repoA }));
  assert.deepStrictEqual(flat.map(n => n.kind), ['hub', 'parent']);
  assert.deepStrictEqual(flat.map(n => n.key), withHeadings[0].items.map(n => n.key));
});

test('a parent group headed by its hub row says the parent, and how far it has got, in that row', () => {
  const p1 = chip('p1', true, '#2', 'b-p1');
  const parent = { key: '#2', number: 2, title: 'Ship it', merged: 1, total: 3, children: [{ id: 'a', progress: 'merged' }], stacked: true };
  const html = run('workItemHtml(r, "tree", false, p)', { r: { ...hubItem({ id: 'p1', parent: true, key: '#2', slug: 'b-p1', unseen: 0 }), hub: p1.hub }, p: parent });
  assert.ok(html.includes('#2 Ship it') && html.includes('1 マージ / 3') && html.includes('wk-dot merged') && html.includes('wk-stack') && html.includes('class="wk-bar"'));
  // Without a running parent-task hub there is no group: the children are rows of the own group, marked with the parent.
  const [repoNode] = treeOf([trow('t1', '#2')], new Map());
  const [group] = repoNode.items;
  assert.deepStrictEqual([repoNode.items.length, group.kind, group.items.map(i => i.of?.key)], [1, 'hub', ['#2']]);
});

test('a merged task is listed after its worker has gone, and keeps its repository; one not merged is not', () => {
  const doc = { now: 1, repos: [{ nwo: 'acme/a', hubs: [], rows: [
    { board: 'b', session: { id: 's1', kind: 'worker', state: 'ended' }, task: { id: 't1', prState: 'merged' } },
    { board: 'b', session: { id: 's2', kind: 'worker', state: 'ended' }, task: { id: 't2', prState: 'open' } },
    { board: 'b', session: { id: 's3', kind: 'worker', state: 'none', branchPr: { state: 'merged' } }, task: null },
  ] }] };
  assert.deepStrictEqual(plain(run('workRows(doc).map(r => r.s.id)', { doc })), ['s1', 's3']);
  const merged = { ...lrow(lrA, 'ended'), task: { id: 't1', prState: 'merged' } };
  assert.deepStrictEqual(listedOf([lrA], [merged], [], []), ['acme/a']);
  assert.deepStrictEqual(listedOf([lrA], [lrow(lrA, 'ended')], [], []), []);
});

test('a hub says how many requests it has not read, with the newest one\'s subject', () => {
  const hub = (extra, st = 'stopped', more = {}) => ({ ...hubItem({ unseen: 1, ...extra }), st, ...more });
  assert.strictEqual(run('workRequestsHtml(c)', { c: hub({ requestsUnseen: 0 }) }), '');
  assert.strictEqual(run('workRequestsHtml(c)', { c: hub({}) }), '');
  const inbox = [{ kind: 'report', seen: false, counted: true, subject: 'a report' }, { kind: 'request', seen: false, counted: false, subject: 'the hub\'s own' }, { kind: 'request', seen: false, counted: true, subject: 'newest <b>' }, { kind: 'request', seen: false, counted: true, subject: 'older' }, { kind: 'request', seen: true, subject: 'read' }];
  const line = run('workRequestsHtml(c)', { c: hub({ requestsUnseen: 2, inbox }) });
  assert.ok(line.includes('未読の依頼 2') && line.includes('「newest <b>」') && !line.includes('older') && !line.includes('a report') && !line.includes('the hub'));
  // The listed inbox keeps only the newest few, so the count can be more than it names.
  const far = run('workRequestsHtml(c)', { c: hub({ requestsUnseen: 3, inbox: [{ kind: 'report', seen: false, subject: 's' }] }) });
  assert.ok(far.includes('未読の依頼 3') && !far.includes('「'));
  // The box is the row's sibling, so the row button itself does not say it.
  const item = hub({ requestsUnseen: 2, inbox });
  assert.ok(!run('workRowHtml(r)', { r: item }).includes('未読の依頼'));
  assert.ok(outsideRow(run('workItemHtml(r, "tree", false)', { r: item })).includes('未読の依頼 2'));
});

test('「hub を起動」 is beside a hub that is not running and has unread requests, and says why when it cannot', () => {
  const hub = (st, extra = {}, more = {}) => ({ ...hubItem({ unseen: 0, requestsUnseen: 1, ...extra }), st, ...more });
  const html = c => run('workHubStartButtonHtml(c)', { c });
  const ok = html(hub('stopped', {}, { wakeBase: '/b/own' }));
  assert.ok(ok.includes('data-wk-start="b-own/hub:own"') && ok.includes('hub を起動') && !ok.includes('disabled'));
  assert.ok(html(hub('none', {}, { wakeBase: '/b/own' })).includes('data-wk-start'));
  for (const st of ['working', 'idle', 'ended']) assert.strictEqual(html(hub(st, {}, { wakeBase: '/b/own' })), '', st);
  assert.strictEqual(html(hub('stopped', { requestsUnseen: 0 }, { wakeBase: '/b/own' })), '');
  const away = html(hub('stopped', {}, { wakeBase: null }));
  assert.ok(away.includes('disabled') && away.includes('このサーバーにありません'));
  const noKey = html(hub('stopped', { parent: true, key: null }, { wakeBase: '/b/p' }));
  assert.ok(noKey.includes('disabled') && noKey.includes('キーが分からない'));
  // A sibling of the row button, inside the box of unread requests and not in the buttons beside the row.
  const item = itemHtml(hub('stopped', {}, { wakeBase: '/b/own' }), 'tree');
  assert.ok(outsideRow(item).includes('data-wk-start'));
  assert.match(item, /<span class="wk-inbox-req">[\s\S]*data-wk-start[\s\S]*<\/span>/);
  assert.ok(!/<span class="wk-acts">[^]*?data-wk-start/.test(item.replace(/<span class="wk-inbox-req">[\s\S]*$/, '')));
});

test('a poll that only changes words does not change the shape, and a hub that heads a group is part of it', () => {
  const mk = (cls, head) => [{ key: 'g', kind: 'hub', head, hubs: head ? [head] : [], rows: [], items: [{ row: { key: 't1', cls }, place: 'tree' }] }];
  const h = { key: 'h1', cls: null };
  const shape = tree => JSON.stringify(run('workShape(tree, new Set())', { tree }));
  assert.strictEqual(shape(mk(null, h)), shape(mk('new', { ...h, cls: 'new' })));
  assert.notStrictEqual(shape(mk(null, h)), shape(mk(null, null)));
  assert.notStrictEqual(shape(mk(null, h)), shape(mk(null, { key: 'h2' })));
});

test('the new rows inside a folded group are not in the order 「処理したら次へ」 walks, but the group\'s head is', () => {
  const mk = (id, cls) => ({ key: id, id, cls, st: 'waiting', s: {} });
  const tree = [{ key: 'repo:a', kind: 'repo', items: [
    { key: 'g1', kind: 'hub', head: mk('h1', 'new'), items: [{ row: mk('t1', 'new'), place: 'tree' }] },
    { key: 'g2', kind: 'hub', head: mk('h2', null), items: [{ row: mk('t2', 'new'), place: 'tree' }] },
  ] }];
  const order = folded => plain(run('workNewOrder(tree, folded)', { tree, folded: new Set(folded) }));
  assert.deepStrictEqual(order([]), ['h1', 't1', 't2']);
  assert.deepStrictEqual(order(['g1']), ['h1', 't2']);
  assert.deepStrictEqual(order(['repo:a']), []);
});

test('a parent\'s hub head has no button of its own to the parent: the heading over the terminal opens its detail', () => {
  const node = { key: 'parent:a/#2', kind: 'parent', parent: { key: '#2', number: 2, title: 'Ship it' }, rows: [], items: [], hubs: [], head: chip('p1', true, '#2', 'b-p1') };
  const head = run('workHeadHtml(node, false)', { node });
  assert.ok(!head.includes('data-wk-parent') && !head.includes('account_tree') && !head.includes('wk-row'));
});

// The context's `esc` is a pass-through; the escaping of the strings here is the thing under test, so the page's own is put in for the call.
const realEsc = x => String(x ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const groupsOf = (p, extra = {}) => {
  const was = ctx.esc;
  try { return plain(run('parentDetailGroups(p, args)', { p, args: extra, esc: realEsc })); } finally { ctx.esc = was; }
};
const baseParent = { key: '#2', number: 2, title: 'Ship it', hub: 'b-p1', url: 'https://github.com/acme/a/issues/2', merged: 1, total: 3, stacked: true,
  children: [{ id: 'a', hub: 'b-x', progress: 'merged', title: 'First <1>', branch: 'adj/a' }, { id: 'b', hub: 'b-x', progress: 'working', title: 'Second', on: 'a', base: 'main' }] };

test('a parent\'s detail has the overview, 離れていた間に and the actions, in that order', () => {
  const groups = groupsOf(baseParent);
  assert.deepStrictEqual(groups.map(g => [g.key, g.label, g.icon]), [['overview', '概要', 'info'], ['away', '離れていた間に', 'history'], ['actions', '操作', 'bolt']]);
});

test('the overview links the issue, says how many are merged, and lists every child with its progress, state and branch', () => {
  const [over] = groupsOf(baseParent, { rowOf: c => (c.id === 'b' ? { task: { title: 'Row title' } } : null), stateOf: c => (c.id === 'b' ? 'working' : null) });
  assert.ok(over.html.includes('href="https://github.com/acme/a/issues/2"') && over.html.includes('target="_blank"') && over.html.includes('rel="noopener noreferrer"') && over.html.includes('GitHub で開く'));
  assert.ok(over.html.includes('wk-ov-bar') && over.html.includes('1 マージ · 1 作業中 / 3'));
  assert.strictEqual(over.html.split('<li>').length - 1, 3);
  assert.ok(over.html.includes('First &lt;1&gt;') && !over.html.includes('First <1>'));
  assert.ok(over.html.includes('Row title') && !over.html.includes('>Second<'));
  assert.ok(over.html.includes('<g working>') && over.html.includes('adj/a'));
  assert.ok(over.html.includes('main ←'));
  assert.ok(over.html.indexOf('main ←') < over.html.indexOf('First'));
});

test('a child that comes after siblings says so in the overview, and one that does not says nothing', () => {
  const children = [
    { id: 'api', hub: 'b-x', progress: 'working', title: 'API <v2>' },
    { id: 'screen', hub: 'b-x', progress: 'not-started', title: 'Screen', after: ['api'], afterHub: ['b-x'] },
  ];
  const [over] = groupsOf({ ...baseParent, stacked: false, children });
  assert.strictEqual(over.html.split('「API &lt;v2&gt;」の後').length - 1, 1);
  const [screenLi] = over.html.split('<li>').filter(li => li.includes('Screen'));
  assert.ok(screenLi.includes('の後'));
  const [apiLi] = over.html.split('<li>').filter(li => li.includes('API &lt;v2&gt;'));
  assert.ok(!apiLi.includes('の後'));
  const [plain1] = groupsOf({ ...baseParent, stacked: false, children: [children[0]] });
  assert.ok(!plain1.html.includes('の後'));
});

test('a parent with no children says so, and a parent that is not a stack has no base line', () => {
  const [over] = groupsOf({ ...baseParent, children: [], merged: 0, total: 0, stacked: false });
  assert.ok(over.html.includes('子タスクはまだありません') && !over.html.includes('<li>'));
  const [flat] = groupsOf({ ...baseParent, stacked: false });
  assert.ok(!flat.html.includes('main ←'));
});

test('the away group holds what it is given, or a muted line when there is nothing', () => {
  assert.ok(groupsOf(baseParent, { away: '<ol class="x"></ol>' })[1].html === '<ol class="x"></ol>');
  assert.ok(groupsOf(baseParent)[1].html.includes('離れていた間の動きはありません'));
});

test('「次を着手させる」 is off when the hub\'s board is not served, and 「子タスクを足す」 needs an http URL', () => {
  const on = groupsOf(baseParent, { served: true })[2].html;
  assert.ok(on.includes('data-pd-act="next"') && !on.includes('disabled') && on.includes('adj send --kind next (着手を促す)'));
  assert.ok(on.includes('data-pd-act="add-child"') && on.includes('子タスクを足す'));
  const off = groupsOf(baseParent, { served: false })[2].html;
  assert.ok(off.includes('disabled') && off.includes('title="この hub のボードはこのサーバーにありません"'));
  const noUrl = groupsOf({ ...baseParent, url: 'javascript:alert(1)' })[2].html;
  assert.ok(!noUrl.includes('add-child') && !noUrl.includes('子タスクを足す'));
  assert.ok(!groupsOf({ ...baseParent, url: 'javascript:alert(1)' })[0].html.includes('href='));
});

test('a task on a parent-task hub\'s board is grouped under the parent that hub runs, with or without a parent of its own', () => {
  const repo = { ...repoA, hubs: [{ id: 'own', parent: false, key: 'own', slug: 'b-own' }, { id: 'p1', parent: true, key: '#2', slug: 'b-p1' }, { id: 'p9', parent: true, key: '#9', slug: 'b-p9' }],
    parents: [{ key: '#2', hub: 'b-p1', number: 2 }] };
  const onHub = { ...trow('asked'), repo, hubSlug: 'b-p1' };
  const onOwn = { ...trow('plain'), repo, hubSlug: 'b-own' };
  const named = { ...trow('named', '#2'), repo, hubSlug: 'b-own' };
  // A parent-task hub whose parent the document does not list leaves the task to what it names.
  const orphan = { ...trow('orphan'), repo, hubSlug: 'b-p9' };
  // The hub that runs the parent is running: a parent whose hub is not has no group (#1037).
  const running = new Map([[repo, [chip('p1', true, '#2', 'b-p1')]]]);
  const [repoNode] = plain(run('workTreeByParent(rows, running, [repo])', { rows: [onHub, onOwn, named, orphan], running, repo }));
  const keys = repoNode.items.map(n => [n.key, n.rows.map(r => r.key)]);
  assert.deepStrictEqual(keys, [['none:acme/a', ['orphan', 'plain']], ['parent:acme/a/#2', ['asked', 'named']]]);
});

test('rows of a group keep to the order their tasks were made in, whatever their state or restarts; sessions with no task come last, by key', () => {
  const mk = (key, st, id, startedAt) => ({ key, st, s: { startedAt }, task: id ? { id } : null });
  const rows = [mk('d', 'working', null), mk('c', 'waiting', '20261018T000300Z-c', 1), mk('a', 'working', '20261018T000200Z-a', 99), mk('b', 'permission', '20261018T000100Z-b'), mk('e', 'done', null)];
  const sorted = plain(run('rows.sort(workRowOrder)', { rows }));
  assert.deepStrictEqual(sorted.map(r => r.key), ['b', 'a', 'c', 'd', 'e']);
});

test('what the list as shown counts and reads is the selected organisation\'s (and the repository chosen), not every organisation\'s', () => {
  const entry = (id, nwo) => [id, { cls: 'new', entry: { id, nwo } }];
  const judged = new Map([entry('a1', 'acme/x'), entry('a2', 'acme/y'), entry('b1', 'beta/z'), ['d', { cls: null, entry: { id: 'd', nwo: 'acme/x' } }]]);
  const writes = [];
  const vars = { work: { doc: {} }, workJudge: () => judged, workServerNow: () => 5, workWriteMarks: (nwo, patches) => writes.push([nwo, patches.map(p => p[0])]),
    orgScope: () => ({ current: 'acme', known: new Set(['acme', 'beta']) }), orgInScope: (sc, nwo) => nwo.split('/')[0] === sc.current, workRepoChoice: () => '' };
  Object.assign(ctx, vars);
  assert.strictEqual(run('workNewShown()'), 2);
  run('workReadAll()');
  assert.deepStrictEqual(plain(writes), [['acme/x', ['a1']], ['acme/y', ['a2']]]);
  // With one repository chosen, only its rows.
  ctx.workRepoChoice = () => 'acme/y';
  assert.strictEqual(run('workNewShown()'), 1);
  // Another organisation's new rows alone leave nothing to read in this list.
  ctx.orgScope = () => ({ current: 'zeta', known: new Set(['acme', 'beta', 'zeta']) });
  assert.strictEqual(run('workNewShown()'), 0);
});

test('the organisation follows the address when it moves, and an address cleared on purpose is one too', () => {
  const sets = [];
  const page = { work: { doc: {} }, nav: { board: 'b1', task: 't1' }, currentOrg: () => 'acme', setCurrentOrg: o => sets.push(o), orgOf: nwo => nwo.split('/')[0],
    workSelected: () => ({ repo: { nwo: 'beta/x' } }), isPrRef: x => String(x).startsWith('pr:'), prIdOfRef: x => x.slice(3), othersById: () => null };
  Object.assign(ctx, page);
  ctx.workFollowedAddr = null;
  run('workFollowedAddr = null');
  // No document yet: nothing is recorded, so the next round looks again.
  ctx.work = { doc: null };
  run('workFollowOrg()');
  assert.strictEqual(run('workFollowedAddr'), null);
  ctx.work = { doc: {} };
  run('workFollowOrg()');
  assert.deepStrictEqual(sets, ['beta']);
  // Choosing another organisation cleared the address; going back to the old one follows it again.
  Object.assign(ctx, { nav: { board: 'all', task: null }, workSelected: () => null });
  run('workFollowOrg()');
  assert.strictEqual(run('workFollowedAddr'), 'all/null');
  Object.assign(ctx, { nav: { board: 'b1', task: 't1' }, workSelected: () => ({ repo: { nwo: 'beta/x' } }) });
  run('workFollowOrg()');
  assert.deepStrictEqual(sets, ['beta', 'beta']);
  // An address that does not resolve yet is left unrecorded.
  Object.assign(ctx, { nav: { board: 'b9', task: 't9' }, workSelected: () => null });
  run('workFollowOrg()');
  assert.strictEqual(run('workFollowedAddr'), 'b1/t1');
});

test('a review PR address of another organisation switches the organisation once, and one whose record is not in yet is left unrecorded', () => {
  const sets = [];
  const recs = {};
  Object.assign(ctx, { work: { doc: {} }, nav: { board: 'all', task: 'pr:beta/x#1' }, cur: 'acme', currentOrg: () => ctx.cur, setCurrentOrg: o => { sets.push(o); ctx.cur = o; },
    orgOf: nwo => nwo.split('/')[0], isPrRef: x => String(x).startsWith('pr:'), prIdOfRef: x => x.slice(3), othersById: id => recs[id] || null });
  run('workFollowedAddr = null');
  // The records are not in yet: nothing is recorded, the next read looks again.
  run('workFollowOrg()');
  assert.strictEqual(run('workFollowedAddr'), null);
  assert.deepStrictEqual(sets, []);
  recs['beta/x#1'] = { id: 'beta/x#1', repo: 'beta/x' };
  run('workFollowOrg()');
  assert.deepStrictEqual(sets, ['beta']);
  // The person chooses another organisation while the address stays: not undone.
  ctx.cur = 'acme';
  run('workFollowOrg()');
  assert.deepStrictEqual(sets, ['beta']);
});

/* ── a row's order, and the PR number only once merged (#751) ── */
const plainRow = (extra = {}) => ({ ...hubItem(), isHub: false, id: 'k', key: 'k', st: 'working', task: { pr: 'x', title: 'T' }, data: { now: 1 },
  s: { present: true, agent: 'claude', branch: 'feat/x', agentSession: { activity: 'doing it', subagents: [{ type: 'sub' }] } }, ...extra });
const rowOf = r => itemHtml(r, 'tree').match(/<button type="button" class="wk-row[\s\S]*?<\/button>/)[0];

test('a row that is not merged shows no PR number, and one that is merged shows it with マージ at the end of the meta', () => {
  const open = rowOf(plainRow());
  assert.ok(!open.includes('#12') && !open.includes('マージ'));
  ctx.prRefNumber = () => 12;
  try {
    assert.ok(!rowOf(plainRow()).includes('#12'));
    const merged = rowOf(plainRow({ task: { pr: 'x', title: 'T', prState: 'merged' }, s: { present: true, agent: 'claude', uncommitted: { insertions: 3, deletions: 1 }, agentSession: {} } }));
    assert.ok(merged.includes('<span class="wk-end">#12 マージ</span>') && !merged.includes('+3'));
    const turn = run('workTurnRowHtml(r)', { r: { entry: {}, task: { pr: 'x', title: 'T' }, live: [], data: { now: 1 }, key: 'k', st: 'waiting' } });
    assert.ok(!turn.includes('#12'));
    const mergedTurn = run('workTurnRowHtml(r)', { r: { entry: {}, task: { pr: 'x', title: 'T', prState: 'merged' }, live: [], data: { now: 1 }, key: 'k', st: 'waiting' } });
    assert.ok(mergedTurn.includes('<span class="wk-end">#12 マージ</span>'));
  } finally {
    ctx.prRefNumber = () => null;
  }
});

test('the branch in a row\'s meta is its own span, so that it can be set in monospace', () => {
  const html = rowOf(plainRow({ s: { present: true, agent: 'claude', branch: 'feature/x', agentSession: {} } }));
  assert.ok(html.includes('<span class="wk-branch">feature/x</span>'));
  assert.ok(!html.includes('<span><span class="wk-branch"'));
});

test('an unmerged row has its uncommitted diff at the end of the meta', () => {
  const html = rowOf(plainRow({ s: { present: true, agent: 'claude', branch: 'feat/x', uncommitted: { insertions: 3, deletions: 1 }, agentSession: {} } }));
  assert.ok(/<span class="wk-end"><span class="add">\+3<\/span> <span class="del">-1<\/span><\/span>/.test(html));
});

test('a row reads agent, title, meta, what it runs, then the sub-agents; the hub\'s unread requests are under the row', () => {
  const hub = hubItem({ unseen: 1, requestsUnseen: 1 }, { st: 'working', s: { present: true, agent: 'claude', agentSession: { activity: 'doing it', subagents: [{ type: 'sub' }] } } });
  const html = rowOf(hub);
  const at = x => { const i = html.indexOf(x); assert.ok(i >= 0, x); return i; };
  const order = [at('class="wk-agent"'), at('class="wk-title"'), at('class="wk-meta"'), at('doing it'), at('wk-line tree')];
  assert.deepStrictEqual(order, [...order].sort((a, b) => a - b));
  const whole = itemHtml(hub);
  assert.ok(whole.indexOf('未読の依頼') > whole.indexOf('</button>'));
});

/* ── the rows say what they wait for, and how long they have been idle (#759) ── */
test('the two kinds of waiting have their own icons', () => {
  assert.ok(/waiting: \['hourglass_top'/.test(src) && /permission: \['front_hand'/.test(src));
  const glyphs = vm.runInContext('WORK_GLYPH', ctx);
  assert.strictEqual(glyphs.waiting[0], 'hourglass_top');
  assert.strictEqual(glyphs.permission[0], 'front_hand');
});

test('a gate says what it waits for by its kind, and a row waiting on a decision carries it without an icon', () => {
  const w = kind => run('workGateWait(kind)', { kind });
  assert.strictEqual(w('plan'), '計画の確認を待っています');
  assert.strictEqual(w('diff'), '差分の確認を待っています');
  assert.strictEqual(w('result'), '調査結果の確認を待っています');
  assert.strictEqual(w('nothing'), 'gateの確認を待っています');
  const html = itemHtml({ ...hubItem(), isHub: false, id: 'k', key: 'k', st: 'waiting', s: { present: true, agent: 'claude', waiting: { kind: 'plan' }, agentSession: {} } }, 'tree');
  assert.ok(html.includes('class="wk-row waiting"') && html.includes('<span class="wk-gate" title="who">who</span>') && !html.includes('pending_actions'));
});

test('a row whose agent asks for a permission has the command in the error line', () => {
  const [state, text] = [ctx.agentStateOf, ctx.requestText];
  ctx.agentStateOf = () => 'permission';
  ctx.requestText = () => 'Bash: npm test';
  try {
    const html = itemHtml({ ...hubItem(), isHub: false, id: 'k', key: 'k', st: 'permission', s: { present: true, agent: 'claude', agentSession: { request: { tool: 'Bash' } } } }, 'tree');
    assert.ok(html.includes('class="wk-row permission"') && html.includes('<span class="wk-line ask" title="Bash: npm test">Bash: npm test</span>'));
  } finally {
    ctx.agentStateOf = state;
    ctx.requestText = text;
  }
});

test('an agent is drawn in the colour family of its binary', () => {
  const tone = agent => run('workAgentTone(agent)', { agent });
  assert.deepStrictEqual(['claude', 'codex', 'gemini', 'agy', 'unknown', null].map(tone), ['claude', 'codex', 'gemini', 'gemini', 'other', 'other']);
});

test('a row says how long it has been idle unless it is running', () => {
  const row = st => itemHtml({ ...hubItem(), isHub: false, id: 'k', key: 'k', st, s: { present: true, agent: 'claude', agentSession: { updatedAt: 1 } } }, 'tree');
  assert.ok(!row('working').includes('idle'));
  for (const st of ['idle', 'waiting', 'done']) assert.ok(row(st).includes('idle 0m'), st);
  const label = mins => run('workIdleLabel(mins)', { mins });
  assert.deepStrictEqual([59, 185, 3000].map(label), ['idle 59m', 'idle 3h', 'idle 2d']);
});

test('a hub that is not running says so in words on its row', () => {
  assert.ok(itemHtml({ ...hubItem(), st: 'stopped', word: undefined }, 'tree').includes('動いていない'));
});

test('the repository menu lists the organisation, then each repository, the chosen one checked', () => {
  const html = run('workRepoMenuHtml(["acme/A", "acme/b"], "acme/a")');
  const items = html.match(/<button[\s\S]*?<\/button>/g);
  assert.strictEqual(items.length, 3);
  assert.ok(items[0].includes('data-wk-repo=""') && items[0].includes('すべてのリポジトリ') && items[0].includes('aria-checked="false"'));
  assert.ok(items[1].includes('data-wk-repo="acme/a"') && items[1].includes('aria-checked="true"'));
  assert.strictEqual(run('workRepoLabel([], "")'), 'すべてのリポジトリ');
  assert.strictEqual(run('workRepoLabel(["acme/A"], "acme/a")'), 'acme/A');
});

test('an organisation with nothing in it says how to start', () => {
  const html = run('WORK_EMPTY_HTML');
  assert.ok(html.includes('inbox') && html.includes('この組織にはまだセッションがありません') && html.includes('「依頼する」から始められます'));
});

test('the middle with nothing selected says to pick a session, with the terminal icon', () => {
  const html = run('WORK_MIDDLE_EMPTY_HTML');
  assert.ok(html.includes('>terminal</span>'));
  assert.ok(html.includes('<strong>セッションを選んでください</strong>'));
  assert.ok(html.includes('左の一覧から選ぶと、ここにターミナルが出ます。'));
});

test('the middle of レビュー with nothing selected asks for a PR, says there is none, or claims nothing while the records are not here', () => {
  const some = run("reviewMiddleEmptyHtml('some')");
  assert.ok(some.includes('>rate_review</span>') && some.includes('<strong>PR を選んでください</strong>') && some.includes('左の一覧から選ぶと、ここに AI 下読みが出ます。'));
  const none = run("reviewMiddleEmptyHtml('none')");
  assert.ok(none.includes('>rate_review</span>') && none.includes('<strong>レビューする PR はありません</strong>'));
  assert.ok(none.includes('レビューを頼まれた PR と、同期したリポジトリの PR がここに出ます。'));
  // Before the first document: neither claim.
  const loading = run("reviewMiddleEmptyHtml('loading')");
  assert.ok(loading.includes('<strong>読み込み中…</strong>') && !loading.includes('PR を選んで') && !loading.includes('ありません'));
  const failed = run("reviewMiddleEmptyHtml('failed', 'boom')");
  assert.ok(failed.includes('<strong>読み込めませんでした</strong>') && failed.includes('<span>boom</span>') && !failed.includes('ありません'));
  // An empty list says there is none only after a sync that finished.
  const unsynced = run("reviewMiddleEmptyHtml('unsynced')");
  assert.ok(unsynced.includes('<strong>まだ同期していません</strong>') && !unsynced.includes('ありません'));
  const partial = run("reviewMiddleEmptyHtml('partial')");
  assert.ok(partial.includes('一覧に出ていない PR があるかもしれません') && !partial.includes('ありません。'));
});

test('which empty middle レビュー shows follows what is known of the records and the last sync', () => {
  const kind = (doc, error = null) => run(`reviewMiddleKind(${JSON.stringify(doc)}, ${JSON.stringify(error)})`);
  const at = '20261021T000000Z';
  assert.strictEqual(kind(null), 'loading');
  assert.strictEqual(kind(null, 'boom'), 'failed');
  assert.strictEqual(kind({ records: [{ id: 'a/b#1' }], lastSync: null }), 'some');
  assert.strictEqual(kind({ records: [], lastSync: null }), 'unsynced');
  assert.strictEqual(kind({ records: [], lastSync: { at: '' } }), 'unsynced');
  assert.strictEqual(kind({ records: [], lastSync: { at, complete: false } }), 'partial');
  assert.strictEqual(kind({ records: [], lastSync: { at, complete: true, truncated: true } }), 'partial');
  assert.strictEqual(kind({ records: [], lastSync: { at, complete: true, failed: ['acme'] } }), 'partial');
  assert.strictEqual(kind({ records: [], lastSync: { at, complete: true, error: 'x' } }), 'partial');
  assert.strictEqual(kind({ records: [], lastSync: { at, complete: true } }), 'none');
});

/* ── the first session with a task, and the selection kept per organisation ── */

const leaf = (key, extra = {}) => ({ row: { key, task: { id: key }, ...extra }, place: 'tree' });
const group = (key, items) => ({ key, items });
const firstOf = (tree, folded = []) => run('workFirstTaskRow(tree, folded)', { tree, folded: new Set(folded) })?.key ?? null;

test('the first session with a task is the first row in list order that has a task, a session and is no hub', () => {
  const tree = [group('repo:a', [
    group('none:a', [leaf('hub-row', { isHub: true }), leaf('idle-task', { turn: true }), leaf('bare', { task: null }), leaf('t1'), leaf('t2')]),
    group('parent:a/#2', [leaf('t3')]),
  ])];
  assert.strictEqual(firstOf(tree), 't1');
  assert.strictEqual(firstOf([]), null);
});

test('a merged row is not skipped, and a row of a folded group is left for last', () => {
  const merged = { prState: 'merged', id: 'm' };
  assert.strictEqual(firstOf([leaf('m', { task: merged }), leaf('t1')]), 'm');
  const tree = [group('g1', [leaf('in-folded')]), group('g2', [leaf('in-open')])];
  assert.strictEqual(firstOf(tree, ['g1']), 'in-open');
  // Every group folded: the first row inside them, so the empty middle is not shown over a list that has sessions.
  assert.strictEqual(firstOf(tree, ['g1', 'g2']), 'in-folded');
  // A nested folded group is skipped inside an open one.
  assert.strictEqual(firstOf([group('o', [group('f', [leaf('x')]), leaf('y')])], ['f']), 'y');
});

test('what was selected last reads back only as an address of a board and a task', () => {
  const parse = raw => plain(run('workParseLast(raw)', { raw }));
  assert.deepStrictEqual(parse('{"board":"b","task":"41"}'), { board: 'b', task: '41' });
  assert.deepStrictEqual(parse('{"board":"b","task":"41","extra":1}'), { board: 'b', task: '41' });
  for (const bad of ['', 'x', 'null', '[]', '{"board":"b"}', '{"board":"","task":"1"}', '{"board":1,"task":"1"}']) assert.strictEqual(parse(bad), null, bad);
});

function lastWorld(over = {}) {
  const store = new Map();
  const calls = [];
  const c = vm.createContext({
    ORG_NONE_KEY: '-', localStorage: { getItem: k => (store.has(k) ? store.get(k) : null), setItem: (k, v) => { store.set(k, v); } },
    view: 'work', nav: { board: 'b-1', task: '41' }, pendingGate: null, pendingTask: null,
    isPrRef: x => String(x).startsWith('pr:'), isGateRef: x => String(x).startsWith('gate:'), isParentRef: x => String(x).startsWith('parent:'), parentKeyOfRef: x => x.slice(7),
    orgOf: nwo => (String(nwo).includes('/') ? String(nwo).split('/')[0].toLowerCase() : ''), currentOrg: () => 'acme', orgScope: () => ({}), workRepoChoice: () => '',
    workInShown: () => true, workParentOf: key => (key === '#2' ? { key, repo: { nwo: 'acme/a' } } : null), workParentBoard: () => 'b-p',
    workSelected: () => ({ repo: { nwo: 'Acme/a' } }),
    work: { doc: {}, restore: true, listedByKey: new Map(), hubsByKey: new Map(), firstTask: null },
    selectWorkRow: (r, o) => calls.push(['row', r.key, !!o?.replace]), selectWorkParent: (k, o) => calls.push(['parent', k, !!o?.replace]),
    go: p => calls.push(['go', p.task]),
    ...over,
  });
  vm.runInContext([
    cut(/^const WORK_LAST_PREFIX = [^\n]*;/m), cut(/^const workLastKey = [^\n]*;/m), cut(/^function workParseLast[\s\S]*?^}/m), cut(/^function workLastRead[\s\S]*?^}/m),
    cut(/^function workRemember[\s\S]*?^}/m), cut(/^function workResolveLast[\s\S]*?^}/m), cut(/^function workRestoreSelection[\s\S]*?^}/m), cut(/^function workSelectFirst[\s\S]*?^}/m),
  ].join('\n'), c);
  return { c, store, calls, run: code => vm.runInContext(code, c) };
}

test('the selection is kept for the organisation of its row, only when it changed, and an empty one clears nothing', () => {
  const w = lastWorld();
  w.run('workRemember()');
  assert.deepStrictEqual([...w.store], [['adj.workLast.acme', '{"board":"b-1","task":"41"}']]);
  // The same selection writes nothing.
  w.store.set('adj.workLast.acme', JSON.stringify({ board: 'b-1', task: '41' }));
  let writes = 0;
  const set = w.c.localStorage.setItem;
  w.c.localStorage.setItem = (k, v) => { writes++; set(k, v); };
  w.run('workRemember()');
  assert.strictEqual(writes, 0);
  // Nothing selected, a PR, a bare gate, the board "all" and the other tab leave it as it is.
  for (const nav of [{ board: 'all', task: null }, { board: 'b-1', task: null }, { board: 'b-1', task: 'pr:o/r#1' }, { board: 'b-1', task: 'gate:b-1/g' }, { board: 'all', task: '41' }]) {
    w.c.nav = nav;
    w.run('workRemember()');
  }
  w.c.nav = { board: 'b-1', task: '42', list: 'review' };
  w.run('workRemember()');
  assert.strictEqual(writes, 0);
  assert.strictEqual(w.store.get('adj.workLast.acme'), '{"board":"b-1","task":"41"}');
  // A row of another organisation is kept under that organisation; the owner-less one under the none key.
  w.c.nav.list = 'task';
  w.c.workSelected = () => ({ parent: { repo: { nwo: 'Other/r' } } });
  w.run('workRemember()');
  assert.strictEqual(w.store.get('adj.workLast.other'), '{"board":"b-1","task":"42"}');
  w.c.workSelected = () => ({ repo: { nwo: 'solo' } });
  w.run('workRemember()');
  assert.ok(w.store.has('adj.workLast.-'));
  // A task whose session has ended is not kept either.
  w.c.workSelected = () => ({ repo: { nwo: 'Acme/a' } });
  w.c.work.listedByKey = new Map([['b-1/44', { key: 'b-1/44', turn: true }]]);
  w.c.nav.task = '44';
  w.run('workRemember()');
  assert.ok(![...w.store.values()].some(v => v.includes('"44"')));
  // A selection the document cannot resolve is not kept.
  w.c.workSelected = () => null;
  w.c.nav.task = '43';
  w.run('workRemember()');
  assert.ok(![...w.store.values()].some(v => v.includes('"43"')));
});

test('opening the work view with nothing selected brings back the row selected last, else the first session with a task, else nothing', () => {
  const row = key => ({ key });
  const open = (setup = () => {}) => {
    const w = lastWorld({ nav: { board: 'all', task: null } });
    w.c.work.listedByKey = new Map([['b-1/41', row('b-1/41')]]);
    w.c.work.hubsByKey = new Map([['b-1/hub:own', row('b-1/hub:own')]]);
    w.c.work.firstTask = row('b-1/first');
    setup(w);
    w.run('workRestoreSelection()');
    return w;
  };
  // The remembered row, replacing the empty address so Back is not trapped.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', '{"board":"b-1","task":"41"}')).calls, [['row', 'b-1/41', true]]);
  // A hub is a row to select too.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', '{"board":"b-1","task":"hub:own"}')).calls, [['row', 'b-1/hub:own', true]]);
  // Gone, hidden by the filter or never remembered: the first session with a task.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', '{"board":"b-1","task":"99"}')).calls, [['row', 'b-1/first', true]]);
  assert.deepStrictEqual(open().calls, [['row', 'b-1/first', true]]);
  // Its session ended and only the task is left in the list: gone too.
  assert.deepStrictEqual(open(w => {
    w.store.set('adj.workLast.acme', '{"board":"b-1","task":"41"}');
    w.c.work.listedByKey.set('b-1/41', { key: 'b-1/41', turn: true });
  }).calls, [['row', 'b-1/first', true]]);
  // The memory of another organisation is not this one's.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.other', '{"board":"b-1","task":"41"}')).calls, [['row', 'b-1/first', true]]);
  // No session with a task at all: the empty middle stays.
  assert.deepStrictEqual(open(w => { w.c.work.firstTask = null; }).calls, []);
  // A parent is selected through its own route, when the organisation still has it.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', '{"board":"b-p","task":"parent:#2"}')).calls, [['parent', '#2', true]]);
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', '{"board":"b-p","task":"parent:#9"}')).calls, [['row', 'b-1/first', true]]);
  // The same key on another board is another parent.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', '{"board":"b-q","task":"parent:#2"}')).calls, [['row', 'b-1/first', true]]);
  // A stored value that is no address is none.
  assert.deepStrictEqual(open(w => w.store.set('adj.workLast.acme', 'garbage')).calls, [['row', 'b-1/first', true]]);
});

test('a row the page selected by itself does not replace the one the person selected', () => {
  const first = { key: 'b-1/first', board: 'b-1', ref: 'first' };
  const w = lastWorld({ nav: { board: 'all', task: null } });
  w.store.set('adj.workLast.acme', '{"board":"b-1","task":"41"}');
  w.c.work.firstTask = first;
  // The remembered row is hidden, so the first session is selected; the memory stays.
  w.c.selectWorkRow = r => { w.c.nav = { board: r.board, task: r.ref }; };
  w.run('workRestoreSelection()');
  w.run('workRemember()');
  assert.strictEqual(w.store.get('adj.workLast.acme'), '{"board":"b-1","task":"41"}');
  // So does an organisation switch.
  w.c.nav = { board: 'all', task: null };
  w.run('workSelectFirst()');
  w.run('workRemember()');
  assert.strictEqual(w.store.get('adj.workLast.acme'), '{"board":"b-1","task":"41"}');
  // The person choosing a row is kept again.
  w.c.nav = { board: 'b-1', task: '42' };
  w.run('workRemember()');
  assert.strictEqual(w.store.get('adj.workLast.acme'), '{"board":"b-1","task":"42"}');
  // Leaving the picked row through an address that is not kept (a PR), then choosing it, keeps it.
  w.c.nav = { board: 'all', task: null };
  w.run('workSelectFirst()');
  w.c.nav = { board: 'b-1', task: 'pr:o/r#1' };
  w.run('workRemember()');
  w.c.nav = { board: 'b-1', task: 'first' };
  w.run('workRemember()');
  assert.strictEqual(w.store.get('adj.workLast.acme'), '{"board":"b-1","task":"first"}');
});

test('the restore happens once, waits for the document, and leaves an address, a link in flight and the review list alone', () => {
  const none = { board: 'all', task: null };
  const world = (over, setup = () => {}) => {
    const w = lastWorld({ nav: { ...none }, ...over });
    w.c.work.firstTask = { key: 'b-1/first' };
    setup(w);
    return w;
  };
  // No document yet: nothing is done and the flag stays for the next draw.
  const early = world({}, w => { w.c.work.doc = null; });
  early.run('workRestoreSelection()');
  assert.deepStrictEqual(early.calls, []);
  assert.strictEqual(early.c.work.restore, true);
  // Once: the person who empties the middle afterwards is not sent back.
  const once = world();
  once.run('workRestoreSelection()');
  once.run('workRestoreSelection()');
  assert.strictEqual(once.calls.length, 1);
  assert.strictEqual(once.c.work.restore, false);
  // Nothing asked for: no flag.
  const idle = world({}, w => { w.c.work.restore = false; });
  idle.run('workRestoreSelection()');
  assert.deepStrictEqual(idle.calls, []);
  // An address, an old link still being resolved, and the review list: nothing selected, and the flag is spent.
  for (const [over, setup] of [[{ nav: { board: 'b-1', task: '41' } }], [{ pendingGate: 'b-1/g' }], [{ pendingTask: '41' }], [{ nav: { board: 'all', task: null, list: 'review' } }], [{ view: 'todo' }]]) {
    const w = world(over, setup);
    w.run('workRestoreSelection()');
    assert.deepStrictEqual(w.calls, [], JSON.stringify(over));
  }
});

test('choosing an organisation selects its first session with a task, or empties the middle', () => {
  const w = lastWorld();
  w.c.work.firstTask = { key: 'b-1/first' };
  w.run('workSelectFirst()');
  assert.deepStrictEqual(w.calls, [['row', 'b-1/first', false]]);
  const none = lastWorld();
  none.run('workSelectFirst()');
  assert.deepStrictEqual(none.calls, [['go', null]]);
});

test('the parent a selection opens: its own, or the one a parent-task hub runs, never the repository hub\'s board', () => {
  const pick = sel => { const p = run('workSelectedParent(sel)', { sel }); return p ? p.key : null; };
  const parents = [{ key: '#1', hub: 'b-1' }, { key: '#2', hub: 'b-1' }, { key: '#3', hub: 'b-p' }, { key: '#4', hub: 'b-m', missing: true }];
  const repo = { nwo: 'o/r', parents, hubs: [{ id: 'hub', parent: false, key: null, slug: 'b-1' }, { id: 'hub-3', parent: true, key: '#3', slug: 'b-p' }, { id: 'hub-m', parent: true, key: '#4', slug: 'b-m' }] };
  const hubRow = (id, board) => ({ repo, row: { board, session: { id, kind: 'hub' } }, session: { id, kind: 'hub' } });
  // The repository's own hub runs the board the parents' tasks live on, and is no parent's.
  assert.strictEqual(pick(hubRow('hub', 'b-1')), null);
  assert.strictEqual(pick(hubRow('hub-3', 'b-p')), '#3');
  // A parent-task hub the document does not list, with a key of its own.
  assert.strictEqual(pick({ repo, row: { board: 'b-1', session: { id: 'hub-x', kind: 'hub', key: '#2' } } }), '#2');
  // The address of a parent, and one the document marks missing.
  assert.strictEqual(pick({ parent: { key: '#1', hub: 'b-1', repo } }), '#1');
  assert.strictEqual(pick(hubRow('hub-m', 'b-m')), null);
  // A worker's row has no parent to open here.
  assert.strictEqual(pick({ repo, row: { board: 'b-1', session: { id: 'w', kind: 'worker' } } }), null);
  assert.strictEqual(pick(null), null);
});

/* ── the count beside a parent's bar tells what the bar draws ── */

const kids = (...ps) => ps.map((progress, i) => ({ id: String(i), progress }));

test('the progress text counts the children by what the bar colours, leaves out the states with none, and ends with the total', () => {
  const p = { children: kids(...Array(5).fill('merged'), ...Array(3).fill('done'), ...Array(8).fill('pr'), ...Array(6).fill('working')), total: 42 };
  assert.strictEqual(run('workProgressText(p)', { p }), '5 マージ · 3 完了 · 8 PR · 6 作業中 / 42');
  assert.strictEqual(run('workProgressText(p)', { p: { children: kids('pr', 'pr', 'merged'), total: 3 } }), '1 マージ · 2 PR / 3');
});

test('what the tracker counts and the board does not list is the remainder: it is in the total and is not shown', () => {
  const p = { children: kids('working'), total: 10 };
  assert.strictEqual(run('workProgressText(p)', { p }), '1 作業中 / 10');
  assert.strictEqual(run('workProgressText(p)', { p: { children: kids('working', 'pr', 'pr'), total: 1 } }), '2 PR · 1 作業中 / 3');
});

test('a parent with nothing under way reads 0 of the total, and a child of no or an unknown progress is not started', () => {
  assert.strictEqual(run('workProgressText(p)', { p: { children: kids('not-started', 'weird', undefined), total: 7 } }), '0 / 7');
  assert.strictEqual(run('workProgressText(p)', { p: { total: 4 } }), '0 / 4');
});

test('the server\'s merged count is not what is shown: a child the bar draws as not started is not counted even if it is merged', () => {
  const p = { merged: 5, total: 2, children: [{ id: 'a', progress: 'not-started', merged: true }, { id: 'b', progress: 'working' }] };
  assert.strictEqual(run('workProgressText(p)', { p }), '1 作業中 / 2');
});

test('the progress html has a dot of the bar\'s colour before each state, and the bar\'s label is the text', () => {
  const p = { children: kids('merged', 'working', 'working'), total: 4, stacked: false };
  assert.strictEqual(run('workProgressHtml(p)', { p }), '<i class="wk-dot merged" aria-hidden="true"></i>1 マージ · <i class="wk-dot working" aria-hidden="true"></i>2 作業中 / 4');
  assert.strictEqual(run('workProgressHtml(p)', { p: { children: [], total: 3 } }), '0 / 3');
  const line = run('workParentLine(p)', { p });
  assert.ok(line.includes(`aria-label="${run('workProgressText(p)', { p })}"`));
  assert.ok(line.includes(`<span class="wk-progress-text">${run('workProgressHtml(p)', { p })}</span>`));
});

test('a parent with an unlisted remainder gets one not-started segment scaled to match the tracker total', () => {
  const p = { children: kids('merged', 'working', 'pr'), total: 200 };
  const segs = plain(run('workSegments(p)', { p }));
  assert.strictEqual(segs.length, 4);
  assert.strictEqual(segs[3].cls, 'not-started');
  assert.strictEqual(segs[3].title, '未着手 197 件');
  assert.strictEqual(segs[3].grow, 197);
  const totalWidth = segs.reduce((sum, s) => sum + (s.grow || 1), 0);
  const counts = plain(run('workProgressCounts(p)', { p }));
  assert.strictEqual(totalWidth, counts.total);
  assert.strictEqual(totalWidth, 200);
});

test('a parent whose remainder is one gets no grow above one, and one with none gets no extra segment', () => {
  // A remainder of exactly 1 has grow 1 and no grow above 1.
  const pOne = { children: kids('merged', 'working', 'pr'), total: 4 };
  const segsOne = plain(run('workSegments(p)', { p: pOne }));
  assert.strictEqual(segsOne.length, 4);
  assert.strictEqual(segsOne[3].cls, 'not-started');
  assert.strictEqual(segsOne[3].title, '未着手 1 件');
  assert.strictEqual(segsOne[3].grow, 1);
  assert.ok(segsOne.every(s => !(s.grow > 1)));

  // Total equals children length: no extra segment.
  const pEqual = { children: kids('merged', 'working', 'pr'), total: 3 };
  const segsEqual = plain(run('workSegments(p)', { p: pEqual }));
  assert.strictEqual(segsEqual.length, 3);
  assert.ok(segsEqual.every(s => !s.grow));

  // Total is less than children length: no extra segment.
  const pLess = { children: kids('merged', 'working', 'pr'), total: 2 };
  const segsLess = plain(run('workSegments(p)', { p: pLess }));
  assert.strictEqual(segsLess.length, 3);
  assert.ok(segsLess.every(s => !s.grow));

  // Total is missing: no extra segment.
  const pMissing = { children: kids('merged', 'working', 'pr') };
  const segsMissing = plain(run('workSegments(p)', { p: pMissing }));
  assert.strictEqual(segsMissing.length, 3);
  assert.ok(segsMissing.every(s => !s.grow));
});

test('the bar helper sizes a remainder above one to include its gaps, and labels the bar with the progress text', () => {
  const p200 = { children: kids('merged', 'working', 'pr'), total: 200 };
  const html200 = run('workBarHtml(p)', { p: p200 });
  const matches = html200.match(/style="flex:197 1 min\(calc\(196 \* var\(--wk-gap\)\), calc\(\(100% - 3 \* var\(--wk-gap\)\) \/ 2\)\)"/g);
  assert.strictEqual(matches?.length, 1);
  assert.strictEqual(html200.match(/style=/g)?.length, 1);
  assert.ok(html200.includes(`aria-label="${run('workProgressText(p)', { p: p200 })}"`));

  // A parent with no remainder contains no style attribute.
  const pNone = { children: kids('merged', 'working', 'pr'), total: 3 };
  const htmlNone = run('workBarHtml(p)', { p: pNone });
  assert.ok(!htmlNone.includes('style='));
  assert.ok(htmlNone.includes(`aria-label="${run('workProgressText(p)', { p: pNone })}"`));

  // A parent whose remainder is one contains no style attribute either.
  const pOne = { children: kids('merged', 'working', 'pr'), total: 4 };
  const htmlOne = run('workBarHtml(p)', { p: pOne });
  assert.ok(!htmlOne.includes('style='));

  // A remainder of two has one gap in its basis.
  const pTwo = { children: kids('merged', 'working', 'pr'), total: 5 };
  assert.ok(run('workBarHtml(p)', { p: pTwo }).includes('style="flex:2 1 min(calc(1 * var(--wk-gap)), calc((100% - 3 * var(--wk-gap)) / 2))"'));

  // The cap counts the listed children's gaps, however many there are.
  const pMany = { children: kids(...Array(100).fill('working')), total: 200 };
  const htmlMany = run('workBarHtml(p)', { p: pMany });
  assert.ok(htmlMany.includes('style="flex:100 1 min(calc(99 * var(--wk-gap)), calc((100% - 100 * var(--wk-gap)) / 2))"'));
  assert.strictEqual(htmlMany.match(/style=/g)?.length, 1);

  // A total at or below the listed children draws no remainder, so no style attribute.
  assert.ok(!run('workBarHtml(p)', { p: { children: kids('merged', 'working', 'pr'), total: 2 } }).includes('style='));

  // The row that heads a parent's group draws the same bar.
  assert.ok(run('workParentLine(p)', { p: p200 }).includes(html200));
});

/* ── the unlisted children the tracker has closed ── */

test('the remainder splits into a closed segment and a not-started one, each only when there is something in it', () => {
  const p = { children: kids('merged', 'working'), total: 10, closed: 5 };
  const segs = plain(run('workSegments(p)', { p }));
  assert.strictEqual(segs.length, 4);
  assert.deepStrictEqual([segs[2].cls, segs[2].title, segs[2].grow], ['closed', 'クローズ 5 件', 5]);
  assert.deepStrictEqual([segs[3].cls, segs[3].title, segs[3].grow], ['not-started', '未着手 3 件', 3]);
  assert.strictEqual(segs.reduce((sum, s) => sum + (s.grow || 1), 0), 10);
  // All of the remainder closed: no not-started segment.
  const all = plain(run('workSegments(p)', { p: { ...p, closed: 8 } }));
  assert.deepStrictEqual(all.map(s => s.cls), ['merged', 'working', 'closed']);
});

test('a missing, zero or negative closed is the old bar, and one larger than the remainder is held to it', () => {
  const base = { children: kids('merged', 'working'), total: 10 };
  for (const closed of [undefined, null, 0, -3]) {
    const segs = plain(run('workSegments(p)', { p: { ...base, closed } }));
    assert.deepStrictEqual(segs.map(s => s.cls), ['merged', 'working', 'not-started']);
    assert.strictEqual(segs[2].grow, 8);
  }
  const over = plain(run('workSegments(p)', { p: { ...base, closed: 99 } }));
  assert.deepStrictEqual(over.map(s => s.cls), ['merged', 'working', 'closed']);
  assert.strictEqual(over[2].grow, 8);
  assert.strictEqual(run('workProgressText(p)', { p: { ...base, closed: 99 } }), '1 マージ · 8 クローズ · 1 作業中 / 10');
  // Nothing is unlisted, so nothing can be closed.
  assert.strictEqual(run('workProgressText(p)', { p: { children: kids('pr'), total: 1, closed: 4 } }), '1 PR / 1');
});

test('the progress text and html count the closed ones after the done ones, with a dot of their own colour', () => {
  const p = { children: kids(...Array(30).fill('merged'), ...Array(7).fill('done')), total: 56, closed: 19 };
  assert.strictEqual(run('workProgressText(p)', { p }), '30 マージ · 7 完了 · 19 クローズ / 56');
  assert.ok(run('workProgressHtml(p)', { p }).includes('<i class="wk-dot closed" aria-hidden="true"></i>19 クローズ'));
  assert.strictEqual(plain(run('workProgressCounts(p)', { p })).n.closed, 19);
});

test('with two remainder segments the bar splits the cap between them by grow, and counts every gap', () => {
  const p = { children: kids('merged', 'working', 'pr'), total: 200, closed: 150 };
  const html = run('workBarHtml(p)', { p });
  assert.ok(html.includes('style="flex:150 1 min(calc(149 * var(--wk-gap)), calc((100% - 4 * var(--wk-gap)) / 2 * 150 / 197))"'));
  assert.ok(html.includes('style="flex:47 1 min(calc(46 * var(--wk-gap)), calc((100% - 4 * var(--wk-gap)) / 2 * 47 / 197))"'));
  assert.ok(html.includes('<i class="closed" title="クローズ 150 件"'));
  // A segment of one has no style; the other still takes its share of the cap.
  const one = run('workBarHtml(p)', { p: { children: kids('merged'), total: 12, closed: 1 } });
  assert.strictEqual(one.match(/style=/g)?.length, 1);
  assert.ok(one.includes('style="flex:10 1 min(calc(9 * var(--wk-gap)), calc((100% - 2 * var(--wk-gap)) / 2 * 10 / 11))"'));
});

test('a state chip escapes its text in its title and its body', () => {
  const was = ctx.esc;
  try {
    const html = run('workChipHtml(cls, text)', { cls: 'wk-line ask', text: 'Bash: echo "<a & b>"', esc: realEsc });
    assert.strictEqual(html, '<span class="wk-line ask" title="Bash: echo &quot;&lt;a &amp; b&gt;&quot;">Bash: echo &quot;&lt;a &amp; b&gt;&quot;</span>');
  } finally { ctx.esc = was; }
});

/* ── a parent whose hub is not running has no group (#1037) ── */
const hubsA = [hubInfo('own', false), hubInfo('p1', true, '#2')];
const repoH = { nwo: 'acme/a', carrier: 'b-own', hubs: hubsA, parents: [{ key: '#2', hub: 'b-p1', number: 2, title: 'Parent <two>' }] };
const trowH = (id, parent, repo = repoH) => ({ ...trow(id, parent), repo });
const treeH = (rows, chips, repo = repoH) => plain(run('workTreeByParent(rows, byRepo, repos)', { rows, byRepo: new Map([[repo, chips]]), repos: [repo] }))[0].items;
const stopped = (c, extra = {}) => ({ ...c, s: { present: false }, st: 'stopped', ...extra });

test('a parent whose hub is running keeps its group, headed by the chip', () => {
  const p1 = chip('p1', true, '#2', 'b-p1');
  const [none, parent] = treeH([trowH('t1', '#2'), trowH('t2')], [chip('own', false), p1]);
  assert.strictEqual(parent.kind, 'parent');
  assert.strictEqual(parent.head.id, 'p1');
  assert.deepStrictEqual(parent.items.map(i => [i.row.key, i.of]), [['t1', undefined]]);
  assert.deepStrictEqual(none.items.map(i => i.row.key), ['t2']);
  // A hub the page restarted counts as running until the new process shows, and for no longer than RESTART_MS.
  const gone = { ...p1, s: { present: false } };
  const restart = at => { run('hubRestarting.clear(); hubRestarting.set("p1", { pid: 1, at })', { at }); return treeH([trowH('t1', '#2')], [gone]).map(n => n.kind); };
  try {
    assert.deepStrictEqual(restart(Date.now()), ['parent']);
    assert.deepStrictEqual(restart(Date.now() - run('RESTART_MS', {}) - 1), ['hub']);
  } finally {
    run('hubRestarting.clear()', {});
  }
});

test('a parent whose hub is stopped has no group: its children join the own group, marked with the parent, and its chip is a named row', () => {
  const p1 = stopped(chip('p1', true, '#2', 'b-p1', 1));
  const items = treeH([trowH('t1', '#2'), trowH('t0'), trowH('t3', '#2')], [chip('own', false), p1]);
  assert.deepStrictEqual(items.map(n => n.kind), ['hub']);
  const [none] = items;
  assert.strictEqual(none.key, 'none:acme/a');
  assert.deepStrictEqual(none.items.map(i => [i.row.key, !!i.named, i.of?.key]), [['b-p1/hub:p1', true, undefined], ['t0', false, undefined], ['t1', false, '#2'], ['t3', false, '#2']]);
  assert.strictEqual(none.items[2].of.repo.nwo, 'acme/a');
  assert.deepStrictEqual(none.rows.map(r => r.key), ['t0', 't1', 't3']);
  // With no chip, the children are alone in the group; with no loose rows either, the group still exists for them.
  const alone = treeH([trowH('t1', '#2')], []);
  assert.deepStrictEqual(alone.map(n => [n.kind, n.items.map(i => i.of?.key)]), [['hub', ['#2']]]);
});

test('two parents sharing one running hub slug both stay groups; with it stopped both dissolve', () => {
  const repo = { ...repoH, parents: [{ key: '#2', hub: 'b-p1', number: 2 }, { key: '#5', hub: 'b-p1', number: 5 }] };
  const rows = [trowH('t1', '#2', repo), trowH('t5', '#5', repo)];
  const running = chip('p1', true, '#2', 'b-p1');
  // Only one of the two gets the chip; the other is kept all the same, as the hub is running.
  const keyless = { ...running, hub: { ...running.hub, key: null } };
  assert.deepStrictEqual(treeH(rows, [keyless], repo).map(n => n.kind), ['parent', 'parent']);
  // A chip keyed for one of them judges the hub the same way: #2 is headed by it, #5 by nothing.
  const keyed = treeH(rows, [running], repo);
  assert.deepStrictEqual(keyed.map(n => [n.kind, n.head?.id ?? null]), [['parent', 'p1'], ['parent', null]]);
  assert.deepStrictEqual(treeH(rows, [stopped(running)], repo).map(n => n.kind), ['hub']);
});

test('a parent run by the own hub, a missing parent and one with no parent-task hub are listed in the own group, marked with the parent', () => {
  const repo = { ...repoH, parents: [{ key: '#2', hub: 'b-own', number: 2 }] };
  const [ownRun] = treeH([trowH('t1', '#2', repo)], [stopped(chip('own', false))], repo);
  assert.deepStrictEqual([ownRun.kind, ownRun.items.map(i => i.of?.key)], ['hub', ['#2']]);
  // Even while the repository's own hub runs: it is not a parent-task hub.
  assert.deepStrictEqual(treeH([trowH('t1', '#2', repo)], [chip('own', false)], repo).map(n => [n.kind, n.items.map(i => i.of?.key)]), [['hub', ['#2']]]);
  const missing = treeH([trowH('t9', '#9')], [stopped(chip('p1', true, '#2', 'b-p1'))]);
  assert.deepStrictEqual(missing.map(n => n.kind), ['hub']);
  const mark = missing[0].items.find(i => i.row.key === 't9').of;
  assert.deepStrictEqual([mark.key, mark.missing], ['#9', true]);
  // Even when the carrier is the board of a running parent-task hub: the slug a missing parent falls back to says nothing of who runs it.
  const carried = { ...repoH, carrier: 'b-p1' };
  assert.deepStrictEqual(treeH([trowH('t9', '#9', carried)], [chip('p1', true, '#2', 'b-p1')], carried).map(n => [n.kind, n.items.map(i => i.of?.key ?? i.row.key)]), [['hub', ['b-p1/hub:p1', '#9']]]);
  // A parent with no hub chip at all is not running either.
  assert.deepStrictEqual(treeH([trowH('t1', '#2')], [chip('own', false)]).map(n => [n.kind, n.items.map(i => i.of?.key)]), [['hub', ['#2']]]);
  // A running parent-task hub keeps the group.
  assert.deepStrictEqual(treeH([trowH('t1', '#2')], [chip('own', false), chip('p1', true, '#2', 'b-p1')]).map(n => n.kind), ['hub', 'parent']);
});

test('the row heading a parent group draws the bar and the count on a line of its own, outside the meta; the state word stays in the meta', () => {
  const parent = { key: '#2', number: 2, title: 'Ship it', merged: 1, total: 3, children: [{ id: 'a', progress: 'merged' }], stacked: true };
  const r = { ...hubItem({ id: 'p1', parent: true, key: '#2', slug: 'b-p1', unseen: 0 }), word: '待機中' };
  const html = run('workItemHtml(r, "tree", false, p)', { r, p: parent });
  const [before, metaPart] = html.split('class="wk-meta"');
  const line = before.slice(before.indexOf('<span class="wk-line wk-progress">'));
  assert.ok(line.startsWith('<span class="wk-line wk-progress">') && line.includes('class="wk-bar"') && line.includes('<span class="wk-progress-text">') && line.includes('wk-stack'), before);
  assert.ok(before.indexOf('class="wk-title"') < before.indexOf('wk-progress'));
  assert.ok(metaPart && !metaPart.includes('wk-bar') && !metaPart.includes('wk-progress') && metaPart.includes('待機中'));
  assert.ok(!run('workItemHtml(r, "tree", false)', { r }).includes('wk-progress'));
});

test('a row listed away from its parent says whose it is: the title cut by the stylesheet, the same in the tooltip (no number)', () => {
  const plainEsc = ctx.esc;
  ctx.esc = x => String(x).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
  try {
    const parent = { key: '#2', number: 2, title: 'Parent <two>' };
    const html = run('workItemHtml(r, "tree", false, null, p)', { r: plainRow(), p: parent });
    assert.ok(html.includes('<span class="wk-of" title="親タスク: Parent &lt;two&gt;">親: Parent &lt;two&gt;</span>'));
    assert.ok(!itemHtml(plainRow()).includes('wk-of'));
    const keyOnly = run('workItemHtml(r, "tree", false, null, p)', { r: plainRow(), p: { key: '#7' } });
    assert.ok(keyOnly.includes('title="親タスク: #7">親: #7</span>'));
    // A row that is new (wrapped, with its read button) and a turn row carry it too.
    assert.ok(run('workItemHtml(r, "tree", false, null, p)', { r: plainRow({ cls: 'new' }), p: parent }).includes('wk-of'));
    const turn = { entry: {}, task: { pr: 'x', title: 'T' }, live: [], data: { now: 1 }, key: 'k', st: 'waiting', turn: true };
    assert.ok(run('workItemHtml(r, "tree", false, null, p)', { r: turn, p: parent }).includes('>親: Parent &lt;two&gt;</span>'));
    assert.ok(!run('workItemHtml(r, "tree")', { r: turn }).includes('wk-of'));
  } finally {
    ctx.esc = plainEsc;
  }
});

test('the chips of dissolved parents stay in the order of the repository chips', () => {
  const p2 = stopped(chip('p2', true, '#2', 'b-p2')), p5 = stopped(chip('p5', true, '#5', 'b-p5'));
  const repo = { ...repoH, hubs: [hubInfo('own', false), hubInfo('p2', true, '#2'), hubInfo('p5', true, '#5')], parents: [{ key: '#2', hub: 'b-p2' }, { key: '#5', hub: 'b-p5' }] };
  const [none] = treeH([trowH('t1', '#2', repo)], [chip('own', false), p2, p5], repo);
  assert.deepStrictEqual(none.items.map(i => [i.row.id, !!i.named]), [['p2', true], ['p5', true], ['t1', false]]);
});

test('a picked-up task says so on its row\'s meta line and on the line under the terminal heading\'s title, never in a title', () => {
  const task = extra => ({ id: 't1', title: 'T', ...extra });
  const rowOf = t => ({ ...hubItem({}, { isHub: false, id: 'k', key: 'k', st: 'working' }), task: t, s: { present: true, agent: 'claude', agentSession: {} } });
  // The row's task is the board's WorkTask, which sends `pickedUp: true`, not the record's marker.
  const meta = html => html.split('class="wk-meta"')[1] || '';
  const before = html => html.split('class="wk-meta"')[0];
  const picked = run('workRowHtml(r)', { r: rowOf(task({ pickedUp: true })) });
  assert.ok(meta(picked).includes('拾った') && !before(picked).includes('拾った'), picked);
  assert.ok(!run('workRowHtml(r)', { r: rowOf(task()) }).includes('拾った'));
  // The hub's own row is not a task's.
  assert.ok(!run('workRowHtml(r)', { r: { ...hubItem(), task: task({ pickedUp: true }) } }).includes('拾った'));
  const turn = t => run('workTurnRowHtml(r)', { r: { entry: {}, task: t, live: [], data: { now: 1 }, key: 'k', ref: 'k', st: 'waiting', cls: '' } });
  const pickedTurn = turn(task({ pickedUp: true }));
  assert.ok(meta(pickedTurn).includes('拾った') && !before(pickedTurn).includes('拾った'), pickedTurn);
  assert.ok(!turn(task()).includes('拾った'));
  const head = t => run('workTermTitleHtml(sel, null, "", "")', { sel: { repo: { nwo: 'acme/w', hubs: [] }, row: { session: { branch: 'b' }, task: t } } });
  const withPill = head(task({ pickedUp: true }));
  assert.ok(withPill.picked.includes('拾った') && !withPill.title.includes('拾った'), withPill.picked);
  assert.ok(!head(task()).picked.includes('拾った'));
});

test('a row with a persona draws the avatar in place of the glyph, with the glyph as its badge and the name under it, and not in the agent line', () => {
  const persona = { key: 'builtin:3', name: 'やかん', nameEn: 'yakan', icon: { shape: 'hexagon', color: 'teal' } };
  const rowOf = p => ({ ...hubItem({}, { isHub: false, id: 'k', key: 'k', st: 'working' }), task: { id: 't1', title: 'T' }, persona: p, s: { present: true, agent: 'claude', agentSession: {} } });
  const withIt = run('workRowHtml(r)', { r: rowOf(persona) });
  // The avatar is the first thing in the row, before the text, and holds the icon, the badge (the glyph, which keeps its own label) and the name.
  const [lead, text] = withIt.split('<span class="wk-main">');
  assert.ok(lead.includes('class="wk-ava working"') && lead.includes('wk-ava-ring'), lead);
  assert.ok(lead.includes('<svg class="persona-icon"') && lead.includes('aria-hidden="true"'));
  assert.ok(lead.includes('<g working>'), 'the status glyph is the badge');
  assert.ok(lead.includes('<span class="wk-ava-name">やかん</span>'));
  assert.ok(lead.includes('adjutant が付けた呼び名です'));
  assert.ok(withIt.includes('wk-row working has-ava'));
  // Said once: not again in the agent line, and the title is still the task's alone.
  assert.ok(!text.includes('persona-name') && !text.includes('やかん'), text);
  assert.ok(text.includes('<span class="wk-title">T</span>'));
  // The row stays one button: nothing in it is a control.
  assert.strictEqual((withIt.match(/<button/g) || []).length, 1);
  // A row with none is as it was: the glyph in its place, no avatar, no class.
  const without = run('workRowHtml(r)', { r: rowOf(null) });
  assert.ok(!without.includes('wk-ava') && !without.includes('has-ava') && !without.includes('persona'));
  assert.ok(without.split('<span class="wk-main">')[0].includes('<g working>'));
});

test('a hub row with a persona carries the hub icon glyph as its badge', () => {
  const persona = { key: 'builtin:9', name: 'ちくわ', nameEn: 'chikuwa', icon: { shape: 'circle', color: 'red' } };
  const html = run('workRowHtml(r)', { r: { ...hubItem(), persona } });
  const lead = html.split('<span class="wk-main">')[0];
  assert.ok(lead.includes('wk-ava') && lead.includes('<g ') && lead.includes('hub'), lead);
  assert.ok(lead.includes('ちくわ'));
});

test('a hub row with a persona has a crown and no 担当 tag, a worker row has the tag and no crown, and a row with none has neither', () => {
  const persona = { key: 'builtin:3', name: 'やかん', nameEn: 'yakan', icon: { shape: 'hexagon', color: 'teal' } };
  const hub = p => run('workRowHtml(r)', { r: { ...hubItem(), persona: p } });
  const worker = p => run('workRowHtml(r)', { r: { ...hubItem({}, { isHub: false, id: 'k', key: 'k', st: 'working' }), task: { id: 't1', title: 'T' }, persona: p, s: { present: true, agent: 'claude', agentSession: {} } } });
  const hubHtml = hub(persona);
  assert.ok(hubHtml.includes('<span class="wk-ava-crown" aria-hidden="true"><span class="material-symbols-outlined">crown</span></span>'), hubHtml);
  assert.ok(!hubHtml.includes('wk-ava-tag'));
  const workerHtml = worker(persona);
  assert.ok(workerHtml.includes('<span class="wk-ava-tag">担当</span>'), workerHtml);
  assert.ok(!workerHtml.includes('wk-ava-crown'));
  // The tag comes after the name, inside the avatar, and the crown is inside the ring.
  assert.ok(workerHtml.indexOf('wk-ava-name') < workerHtml.indexOf('wk-ava-tag'));
  assert.ok(hubHtml.indexOf('wk-ava-ring') < hubHtml.indexOf('wk-ava-crown') && hubHtml.indexOf('wk-ava-crown') < hubHtml.indexOf('wk-ava-name'));
  // Neither is a control: a row stays one button.
  for (const html of [hubHtml, workerHtml]) assert.strictEqual((html.match(/<button/g) || []).length, 1);
  // With no persona the rows are as they were.
  for (const html of [hub(null), worker(null)]) assert.ok(!html.includes('wk-ava-crown') && !html.includes('wk-ava-tag') && !html.includes('担当'), html);
});

test('the folded hub chip says the hub\'s name in its label as well as beside it', () => {
  const persona = { key: 'builtin:9', name: 'ちくわ', nameEn: 'chikuwa', icon: { shape: 'circle', color: 'red' } };
  const html = run('workHubChipsHtml([c], "acme/a", true)', { c: { ...chip('own', false), persona } });
  assert.match(html, /aria-label="[^"]*ちくわ[^"]*。開く"/);
  assert.ok(html.includes('persona-name'));
  assert.ok(!run('workHubChipsHtml([c], "acme/a", true)', { c: chip('own', false) }).includes('persona'));
});

test('the terminal heading puts the persona on the line under the title, outside the title that dialogs reuse', () => {
  const persona = { key: 'builtin:9', name: 'ちくわ', nameEn: 'chikuwa', icon: { shape: 'circle', color: 'red' } };
  const sel = { repo: { nwo: 'acme/a' }, row: { task: { id: 't1', title: 'T' }, session: { branch: 'b' }, persona } };
  const html = run('workTermTitleHtml(sel, null, "", "")', { sel });
  assert.ok(!html.title.includes('ちくわ') && html.line.includes('ちくわ'));
  // The icon leads the heading's first row, beside the title.
  assert.ok(html.ava.includes('persona-icon') && !html.title.includes('persona-icon'));
});

test('selecting a parent-task hub carries its persona to the heading, by the row and by the parent', () => {
  const persona = { key: 'builtin:9', name: 'ちくわ', nameEn: 'chikuwa', icon: { shape: 'circle', color: 'red' } };
  const hubSession = { id: 'hub-p1', kind: 'hub', present: true };
  const repo = { nwo: 'acme/a', hubs: [], rows: [], hubSessions: [{ board: 'b-p1', session: hubSession, persona }] };
  const select = (nav, extra = {}) => {
    const sel = {
      HUB_REF: 'hub:', WORK_GATE_REF: 'gate:', SESS_REF: 'sess:', PARENT_REF: 'parent:',
      nav, work: { doc: { repos: [repo] } }, panelSlug: () => 'b-p1', workRepos: () => [repo], workBoardOf: (_r, b) => b,
      isHubRef: x => String(x).startsWith('hub:'), isSessRef: x => String(x).startsWith('sess:'), isParentRef: x => String(x).startsWith('parent:'),
      isGateRef: x => String(x).startsWith('gate:'), sessIdOfRef: x => x.slice(5), workBetter: () => false,
      parentOfRef: () => ({ key: '#2', hub: 'b-p1', repo }), ...extra,
    };
    return plain(run('workSelected()', sel));
  };
  const code = src => src.match(/^function workSelected\(\) \{[\s\S]*?^}/m)[0];
  const my = fs.readFileSync(path.join(__dirname, '..', 'my-work.js'), 'utf8');
  vm.runInContext([code(my), my.match(/^function workParentSession[\s\S]*?^}/m)[0], my.match(/^function workParentPersona[\s\S]*?^}/m)[0]].join('\n'), ctx);
  // Through the hub's own ref: the row built for the selection keeps what the document said of it.
  const byRow = select({ board: 'b-p1', task: 'hub:hub-p1' });
  assert.strictEqual(byRow.row.persona.name, 'ちくわ');
  // Through the parent: the heading's selection carries it as well.
  const byParent = select({ board: 'b-p1', task: 'parent:#2' });
  assert.strictEqual(byParent.persona.name, 'ちくわ');
  const html = run('workTermTitleHtml(sel, null, "", "")', { sel: { ...byParent, parent: { number: 2, title: 'P', key: '#2' } } });
  assert.ok(html.line.includes('persona-name') && !html.title.includes('persona-name'));
});
