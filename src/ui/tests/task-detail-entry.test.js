/* Where a task is read: the task detail dialog, not the old tabbed panel (issue #979). A record's chip, a card of a board served
   alone, a gate asked for from the board and an address that names a task all open the dialog, at the group the thing belongs to;
   the panel stays for what only it can do on a board served alone. Run with `node --test src/ui/tests/task-detail-entry.test.js`. */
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
const plain = x => JSON.parse(JSON.stringify(x));

const board = read('board.js');
const cards = read('cards.js');
const panel = read('task-panel.js');
const detail = read('task-detail-view.js');

const taskTab = read('task-view.js');
const SHARED = [
  cut(taskTab, /^const TAB_OF_KIND = [^\n]*;/m),
  cut(panel, /^const paneOfTab = [^\n]*;/m),
  cut(panel, /^const tabOfPane = [^\n]*;/m),
  cut(panel, /^const paneOfGate = [^\n]*;/m),
  cut(detail, /^const detailSectionOfPane = [^\n]*;/m),
].join('\n');

function context(extra = {}) {
  const calls = [];
  const ctx = {
    calls,
    multiBoard: false,
    view: 'board',
    nav: { board: null, view: 'agent', task: null, pane: 'detail' },
    state: { tasks: [], hubTasks: [] },
    stateNow: () => ctx.state,
    selectedTaskId: null,
    dialogFor: null,
    dialogReturn: null,
    document: { body: {}, activeElement: null },
    onBoard: (slug, fn) => { calls.push(['onBoard', slug]); return fn(); },
    humanColOf: t => t.humanCol || null,
    openTaskPanel: (id, pane) => calls.push(['openTaskPanel', id, pane]),
    openTaskDetail: (t, el, section, id) => calls.push(['openTaskDetail', t.id, el, section, id]),
    openTask: (...a) => calls.push(['openTask', ...a]),
    refreshPanelOther: force => calls.push(['refreshPanelOther', force]),
    go: (patch, opts) => calls.push(['go', patch, opts]),
    setNav: patch => { calls.push(['setNav', patch]); Object.assign(ctx.nav, patch); },
    hideTaskPanelState: () => { calls.push(['hide']); ctx.selectedTaskId = null; },
    panelOwnerSlug: () => null,
    WORK_GATE_REF: 'gate:',
    ...extra,
  };
  vm.createContext(ctx);
  vm.runInContext(SHARED, ctx);
  return ctx;
}

/* ── a record's chip ── */

function recordContext(extra = {}) {
  const ctx = context({
    recordById: id => ctx.records.find(r => r.id === id),
    records: [
      { id: 'p1', kind: 'plan', task: 't1' },
      { id: 'd1', kind: 'diff', task: 't1' },
      { id: 'v1', kind: 'verify', task: 't1' },
      { id: 'n1', kind: 'note', task: 't1' },
      { id: 'x1', kind: 'diff', task: '' },
    ],
    goToGate: id => ctx.calls.push(['goToGate', id]),
    isUnread: r => !ctx.seen.has(r._slug ? `${r._slug}/${r.id}` : r.id),
    markSeen: ref => ctx.seen.add(ref),
    document: { querySelectorAll: () => ctx.chips, body: {}, activeElement: null },
    gateRef: g => g._slug ? `${g._slug}/${g.id}` : g.id,
    seen: new Set(),
    chips: [],
    ...extra,
  });
  ctx.state.tasks = [{ id: 't1' }];
  vm.runInContext([
    cut(board, /^const openTaskDetailAt = [^\n]*;/m),
    cut(board, /^function showRecordRead\(ref\) \{[\s\S]*?\n\}/m),
    cut(board, /^function markChipSeen\(task, rec\) \{[\s\S]*?\n\}/m),
    cut(board, /^function openHubRecord\(card, slug, recordId, el\) \{[\s\S]*?\n\}/m),
    cut(board, /^function openRecord\(id, el\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { openRecord, openHubRecord, markChipSeen, showRecordRead });',
  ].join('\n'), ctx);
  return ctx;
}

test('a record chip opens the detail at the group of its kind, and not the panel', () => {
  const ctx = recordContext();
  const chip = { chip: true };
  for (const [id, section] of [['p1', 'over'], ['d1', 'change'], ['v1', 'change'], ['n1', 'log']]) {
    ctx.calls.length = 0;
    ctx.openRecord(id, chip);
    assert.deepStrictEqual(plain(ctx.calls), [['openTaskDetail', 't1', chip, section, id]], id);
  }
});

test('a record whose task is not on the board is read as its gate', () => {
  const ctx = recordContext();
  ctx.openRecord('x1', null);
  ctx.openRecord('gone', null);
  assert.deepStrictEqual(plain(ctx.calls), [['goToGate', 'x1'], ['goToGate', 'gone']]);
});

test('a chip on a hub\'s card opens the detail tagged with that hub, then reads its state', () => {
  const ctx = recordContext({ multiBoard: true });
  const card = { id: 'c1', ownerHub: { slug: 'hub1' }, records: [{ id: 'r1', kind: 'verify' }] };
  const seen = [];
  ctx.openTaskDetail = (t, el, section, id) => seen.push([t, el, section, id]);
  ctx.openHubRecord(card, 'hub1', 'r1', 'chip');
  assert.strictEqual(seen.length, 1);
  assert.deepStrictEqual(plain(seen[0]), [{ ...card, _slug: 'hub1', _base: '/b/hub1' }, 'chip', 'change', 'r1']);
  // The record is read by the ref its chip was unread by: the card's own board, if it says one, else the bare id.
  assert.deepStrictEqual([...ctx.seen], ['r1']);
  assert.deepStrictEqual(plain(ctx.calls), [['refreshPanelOther', true]]);
  // A record the card no longer lists opens at 経過; no card opens nothing.
  seen.length = 0;
  ctx.openHubRecord(card, 'hub1', 'gone', 'chip');
  assert.strictEqual(seen[0][2], 'log');
  ctx.calls.length = 0;
  ctx.openHubRecord(null, 'hub1', 'r1', 'chip');
  assert.deepStrictEqual(plain(ctx.calls), []);
});

/* ── a card of a board served alone ── */

function cardContext(extra = {}) {
  const ctx = context(extra);
  vm.runInContext([
    "var panelOwnerPick = null;",
    cut(cards, /^function openCardTask\(task, el\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { openCardTask });',
  ].join('\n'), ctx);
  return ctx;
}

test('on a board served alone a card with nothing to answer opens the detail', () => {
  const ctx = cardContext();
  ctx.state.tasks = [{ id: 't1', status: 'backlog' }];
  ctx.openCardTask({ id: 't1', status: 'backlog' }, 'btn');
  assert.deepStrictEqual(plain(ctx.calls), [['onBoard', null], ['openTaskDetail', 't1', 'btn', null, null]]);
});

test('on a board served alone a card with a worker or a question waiting keeps the panel', () => {
  const ctx = cardContext();
  ctx.openCardTask({ id: 't1', status: 'dispatched' }, 'btn');
  ctx.openCardTask({ id: 't2', status: 'backlog', humanCol: 'review' }, 'btn');
  assert.deepStrictEqual(plain(ctx.calls.filter(c => c[0] !== 'onBoard')), [['openTaskPanel', 't1', null], ['openTaskPanel', 't2', null]]);
});

/* ── a gate asked for from the board ── */

function gateContext(extra = {}) {
  const ctx = context(extra);
  vm.runInContext([
    cut(board, /^function goToGate\(gateId, slug = null\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { goToGate });',
  ].join('\n'), ctx);
  return ctx;
}

test('on a resident server a gate asked for from a board lands in 「いまの仕事」, not over the board', () => {
  const ctx = gateContext({ multiBoard: true, nav: { board: 'a', view: 'agent', task: null, pane: 'detail' } });
  ctx.goToGate('g1');
  ctx.goToGate('g2', 'b');
  assert.deepStrictEqual(plain(ctx.calls), [
    ['go', { board: 'a', view: 'work', task: 'gate:a/g1', pane: 'detail' }, { replace: false }],
    ['go', { board: 'b', view: 'work', task: 'gate:b/g2', pane: 'detail' }, { replace: false }],
  ]);
});

test('on a board served alone a gate asked for still opens in the panel, where it is answered', () => {
  const ctx = gateContext();
  ctx.goToGate('g1');
  assert.deepStrictEqual(plain(ctx.calls), [['onBoard', null], ['openTaskPanel', 'gate:g1', null]]);
});

/* ── an address that names a task ── */

function addressContext(extra = {}) {
  const ctx = context(extra);
  vm.runInContext([
    cut(panel, /^let taskPanelOpenFor = null;/m).replace('let ', 'var '),
    cut(panel, /^function panelYieldsToDetail\(task, keep\) \{[\s\S]*?\n\}/m),
    cut(panel, /^function openDetailInPlaceOfPanel\(task, gateId = null\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { panelYieldsToDetail, openDetailInPlaceOfPanel });',
  ].join('\n'), ctx);
  return ctx;
}

test('?task=X&pane=review in the board view opens the detail at 変更 and clears the address and the selection', () => {
  const ctx = addressContext({ multiBoard: true, nav: { board: 'a', view: 'agent', task: 't1', pane: 'review' }, selectedTaskId: 't1' });
  const task = { id: 't1', status: 'pr' };
  assert.ok(ctx.panelYieldsToDetail(task, false));
  ctx.openDetailInPlaceOfPanel(task);
  assert.deepStrictEqual(plain(ctx.calls), [
    ['openTaskDetail', 't1', null, 'change', null],
    ['setNav', { task: null, pane: 'detail' }],
    ['hide'],
  ]);
  assert.strictEqual(ctx.selectedTaskId, null);
  assert.strictEqual(ctx.nav.task, null);
  // No history entry: `go` is what makes one.
  assert.ok(!ctx.calls.some(c => c[0] === 'go'));
});

test('each pane lands on its group, and the terminal pane on 概要', () => {
  const sections = {};
  for (const pane of ['detail', 'review', 'check', 'history', 'term']) {
    const ctx = addressContext({ multiBoard: true, nav: { board: 'a', view: 'agent', task: 't1', pane }, selectedTaskId: 't1' });
    ctx.openDetailInPlaceOfPanel({ id: 't1' });
    sections[pane] = ctx.calls[0][3];
  }
  assert.deepStrictEqual(sections, { detail: 'over', review: 'change', check: 'change', history: 'log', term: 'over' });
});

test('a hub\'s task is tagged with its board and that board\'s state is read', () => {
  const ctx = addressContext({
    multiBoard: true, nav: { board: 'a', view: 'agent', task: 't1', pane: 'detail' }, selectedTaskId: 't1',
    panelOwnerSlug: () => 'hub1',
  });
  const seen = [];
  ctx.openTaskDetail = t => seen.push(t);
  ctx.openDetailInPlaceOfPanel({ id: 't1' });
  assert.deepStrictEqual(plain(seen), [{ id: 't1', _slug: 'hub1', _base: '/b/hub1' }]);
  assert.ok(ctx.calls.some(c => c[0] === 'refreshPanelOther'));
});

test('on a resident server the panel never stays for a task', () => {
  const ctx = addressContext({ multiBoard: true, nav: { board: 'a', view: 'agent', task: 't1', pane: 'term' }, selectedTaskId: 't1' });
  assert.ok(ctx.panelYieldsToDetail({ id: 't1', status: 'dispatched' }, true));
});

test('on a board served alone the panel stays for the terminal, a waiting gate, a worker, a question and a panel that is open', () => {
  const at = pane => addressContext({ nav: { board: null, view: 'agent', task: 't1', pane }, selectedTaskId: 't1' });
  assert.ok(!at('term').panelYieldsToDetail({ id: 't1', status: 'backlog' }, false));
  assert.ok(!at('review').panelYieldsToDetail({ id: 't1', status: 'backlog' }, true));
  assert.ok(!at('review').panelYieldsToDetail({ id: 't1', status: 'dispatched' }, false));
  assert.ok(!at('review').panelYieldsToDetail({ id: 't1', status: 'backlog', humanCol: 'review' }, false));
  const open = at('review');
  open.taskPanelOpenFor = 't1';
  assert.ok(!open.panelYieldsToDetail({ id: 't1', status: 'backlog' }, false));
  // Nothing to answer, no worker: the detail.
  assert.ok(at('review').panelYieldsToDetail({ id: 't1', status: 'backlog' }, false));
});

/* ── the dialog opened at a group ── */

function dialogContext(extra = {}) {
  const scrolled = [];
  const group = key => ({ dataset: { tdGroup: key }, scrollIntoView: o => scrolled.push([key, o.behavior]), focus: () => {} });
  const body = { querySelectorAll: () => ['over', 'change', 'log', 'info'].map(group) };
  const layer = { hidden: false, dataset: { qdKey: 'detail:a/t1' }, querySelector: () => body, querySelectorAll: () => [] };
  const stack = new Set();
  const ctx = context({
    scrolled, layer, stack, withText: t => t,
    window: { matchMedia: () => ({ matches: false }) },
    tocPinned: new Map(),
    nav: { board: 'a', view: 'agent', task: null, pane: 'detail' },
    dialogStack: {
      has: k => stack.has(k), isOpen: () => stack.size > 0, closeAll: () => stack.clear(),
      push: l => stack.add(l.key), layerEl: () => layer,
    },
    tocWire: () => {},
    personaMoreWire: () => {},
    loadTaskDetailDiff: () => {},
    tocRedraw: (l, info, parts) => ctx.redrawn.push(parts),
    redrawn: [],
    taskDetailParts: (t, pick) => ({ head: 'h', body: JSON.stringify(pick) }),
    tocMark: () => {},
    gatesOf: t => t.gates || [],
    liveRecordOf: (t, g) => g,
    isUnread: r => !r.seen,
    markSeen: ref => ctx.marked.push(ref),
    gateRef: g => g.id,
    marked: [],
    showRecordRead: ref => ctx.shown.push(ref),
    shown: [],
    render: () => ctx.calls.push(['render']),
    setTimeout: fn => fn(),
    ...extra,
  });
  vm.runInContext([
    'var taskDetail = null;',
    cut(detail, /^function tocGoTo\(layer, key, smooth = true\) \{[\s\S]*?\n\}/m),
    cut(detail, /^function taskDetailSeen\(task, section\) \{[\s\S]*?\n\}/m),
    cut(detail, /^function openTaskDetail\(task, opener, section = null, recordId = null\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { openTaskDetail });',
  ].join('\n'), ctx);
  // The panel's own `openTaskDetail` stub of context() is replaced by the real one above.
  return ctx;
}

test('the dialog opened at a group scrolls there without animation, and again when it is open already', () => {
  const ctx = dialogContext();
  const task = { id: 't1' };
  ctx.openTaskDetail(task, null, 'change');
  assert.deepStrictEqual(plain(ctx.scrolled), [['change', 'auto']]);
  ctx.openTaskDetail(task, null, 'log');
  assert.deepStrictEqual(plain(ctx.scrolled), [['change', 'auto'], ['log', 'smooth']]);
  ctx.openTaskDetail(task, null);
  assert.strictEqual(ctx.scrolled.length, 2, 'no section: the dialog is left where it is');
  assert.strictEqual(ctx.tocPinned.get('detail:a/t1'), 'log');
});

test('reduced motion scrolls an open dialog without animation', () => {
  const ctx = dialogContext({ window: { matchMedia: () => ({ matches: true }) } });
  ctx.openTaskDetail({ id: 't1' }, null, 'over');
  ctx.openTaskDetail({ id: 't1' }, null, 'log');
  assert.deepStrictEqual(plain(ctx.scrolled), [['over', 'auto'], ['log', 'auto']]);
});

test('the records of the group shown are read, those of the other groups are not', () => {
  const ctx = dialogContext();
  const task = {
    id: 't1',
    gates: [
      { id: 'a', kind: 'plan', wait: false }, { id: 'b', kind: 'diff', wait: false }, { id: 'c', kind: 'verify', wait: false },
      { id: 'd', kind: 'note', wait: false }, { id: 'e', kind: 'diff', wait: false, seen: true }, { id: 'f', kind: 'diff' },
    ],
  };
  ctx.openTaskDetail(task, null, 'change');
  assert.deepStrictEqual(plain(ctx.marked), ['b', 'c']);
  ctx.marked.length = 0;
  ctx.openTaskDetail(task, null, 'over');
  assert.deepStrictEqual(plain(ctx.marked), ['a']);
  ctx.marked.length = 0;
  ctx.openTaskDetail(task, null, 'log');
  assert.deepStrictEqual(plain(ctx.marked), ['d']);
});

test('a chip is marked read by the ref of its card, before any move', () => {
  const ctx = recordContext();
  ctx.markChipSeen({ id: 'c1', _slug: 'repo' }, { id: 'r9', kind: 'diff' });
  ctx.markChipSeen({ id: 'c1' }, { id: 'r8', kind: 'diff' });
  assert.deepStrictEqual([...ctx.seen], ['repo/r9', 'r8']);
});

test('a selection the address does not name is not opened as a dialog', () => {
  // 「いまの仕事」 had task t1 selected; the move to the board names no task.
  const ctx = addressContext({ multiBoard: true, nav: { board: 'a', view: 'agent', task: null, pane: 'detail' }, selectedTaskId: 't1' });
  assert.ok(!ctx.panelYieldsToDetail({ id: 't1' }, false));
  ctx.nav.task = 't1';
  assert.ok(ctx.panelYieldsToDetail({ id: 't1' }, false));
});

test('a gate asked for is the record shown in its group', () => {
  const ctx = addressContext({ multiBoard: true, nav: { board: 'a', view: 'agent', task: 't1', pane: 'review' }, selectedTaskId: 't1' });
  ctx.openDetailInPlaceOfPanel({ id: 't1' }, 'g7');
  assert.deepStrictEqual(plain(ctx.calls[0]), ['openTaskDetail', 't1', null, 'change', 'g7']);
});

test('the record of a chip is the one shown in its group, kept in the dialog and changed by another press', () => {
  const ctx = dialogContext();
  const task = { id: 't1', gates: [{ id: 'd1', kind: 'diff', wait: false }, { id: 'd2', kind: 'diff', wait: false }, { id: 'p1', kind: 'plan', wait: false }] };
  ctx.openTaskDetail(task, null, 'change', 'd1');
  assert.deepStrictEqual(plain(vm.runInContext('taskDetail.pick', ctx)), { review: 'd1' });
  assert.strictEqual(ctx.redrawn.length, 0);
  ctx.openTaskDetail(task, null, 'change', 'd2');
  assert.deepStrictEqual(plain(vm.runInContext('taskDetail.pick', ctx)), { review: 'd2' });
  assert.deepStrictEqual(plain(ctx.redrawn).map(x => x.body), [JSON.stringify({ review: 'd2' })]);
  ctx.openTaskDetail(task, null, 'over', 'p1');
  assert.deepStrictEqual(plain(vm.runInContext('taskDetail.pick', ctx)), { review: 'd2', overview: 'p1' });
});

test('a dialog opened with no group reads 概要', () => {
  const ctx = dialogContext();
  ctx.openTaskDetail({ id: 't1', gates: [{ id: 'a', kind: 'plan', wait: false }, { id: 'b', kind: 'diff', wait: false }] }, null);
  assert.deepStrictEqual(plain(ctx.marked), ['a']);
  assert.strictEqual(ctx.scrolled.length, 0);
});

test('a pressed chip loses its unread look in place and the board is not drawn again', () => {
  const chip = (ref, unread) => {
    const dot = { removed: false, remove() { this.removed = true; } };
    return { dataset: { ref }, title: unread ? '未読 — クリックして記録を開く' : 'クリックして記録を開く', dot, querySelector: () => dot };
  };
  const a = chip('repo/r9', true), b = chip('repo/other', true);
  const ctx = recordContext({ chips: [a, b], render: () => ctx.calls.push(['render']) });
  ctx.markChipSeen({ id: 'c1', _slug: 'repo' }, { id: 'r9', kind: 'diff' });
  assert.ok(a.dot.removed);
  assert.strictEqual(a.title, 'クリックして記録を開く');
  assert.ok(!b.dot.removed);
  assert.strictEqual(b.title, '未読 — クリックして記録を開く');
  assert.ok(!ctx.calls.some(c => c[0] === 'render'));
});

test('the records of a group read by the dialog drop their chips\' unread look, without a draw', () => {
  const ctx = dialogContext();
  ctx.openTaskDetail({ id: 't1', gates: [{ id: 'a', kind: 'plan', wait: false }, { id: 'b', kind: 'diff', wait: false }] }, null, 'change');
  assert.deepStrictEqual(plain(ctx.shown), ['b']);
  assert.ok(!ctx.calls.some(c => c[0] === 'render'));
});

test('a plan record that was picked is shown as it is; the task\'s own plan is the default', () => {
  const ctx = vm.createContext({ planApprovalOf: () => ['approved', '承認済み', 'good'] });
  vm.runInContext(cut(detail, /^function detailPlanOf\(task, gate, all, picked = false\) \{[\s\S]*?\n\}/m) + '\nglobalThis.detailPlanOf = detailPlanOf;', ctx);
  const task = { plan: { gate: 'g1', problem: 'P', goal: 'G', steps: [] } };
  const other = { id: 'g0', kind: 'plan', title: 'old' };
  assert.strictEqual(ctx.detailPlanOf(task, other, [], true), other);
  assert.strictEqual(ctx.detailPlanOf(task, other, [], false).problem, 'P');
  // The gate that wrote the task's plan says the same thing: drawn once, from the plan.
  assert.strictEqual(ctx.detailPlanOf(task, { id: 'g1', kind: 'plan' }, [], true).problem, 'P');
  assert.strictEqual(ctx.detailPlanOf({}, other, [], false), other);
});

test('landing a gate keeps what it asked for, for the draw that comes after the address was rewritten', () => {
  const g = { id: 'g1', task: 't1', wait: true };
  const ctx = context({
    gateOfPanelRef: () => g, taskOfGate: () => ({ id: 't1' }), isWaiting: () => true,
    panelPickOf: () => ({}), panelScrolledFor: 'x',
  });
  vm.runInContext([
    'var panelLanded = null;',
    cut(panel, /^function landGateRef\(ref\) \{[\s\S]*?\n\}/m),
    'Object.assign(globalThis, { landGateRef });',
  ].join('\n'), ctx);
  const landed = ctx.landGateRef('gate:g1');
  assert.strictEqual(landed.id, 't1');
  assert.deepStrictEqual(plain(vm.runInContext('panelLanded', ctx)), { id: 't1', gate: 'g1', keep: true });
  g.wait = false;
  ctx.landGateRef('gate:g1');
  assert.strictEqual(vm.runInContext('panelLanded.keep', ctx), false);
});
