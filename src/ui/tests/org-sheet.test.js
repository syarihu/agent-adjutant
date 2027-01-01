/* The organisation switch as a bottom sheet on phone-width windows (src/ui/org-switch.js, sheet.js, nav.js). Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');

function makeEl(id, doc) {
  const classes = new Set(), attrs = new Map(), on = {};
  return {
    id, hidden: id === 'org-menu' || id === 'org-backdrop' || id === 'nav-more-menu', style: {}, dataset: {}, innerHTML: '', offsetHeight: 280, offsetWidth: 390, scrollTop: 0,
    classList: { add: (...n) => n.forEach(c => classes.add(c)), remove: (...n) => n.forEach(c => classes.delete(c)), contains: c => classes.has(c) },
    setAttribute: (k, v) => attrs.set(k, String(v)), getAttribute: k => attrs.get(k) ?? null,
    addEventListener: (type, fn) => (on[type] ||= []).push(fn), removeEventListener: (type, fn) => { on[type] = (on[type] || []).filter(f => f !== fn); },
    fire: (type, ev = {}) => { for (const f of on[type] || []) f({ preventDefault() {}, stopPropagation() {}, ...ev }); },
    focus() { doc.activeElement = this; this.fire('focus'); }, matches: () => true, contains: el => !!el?.inMenu && id === 'org-menu',
    querySelectorAll: () => [], getBoundingClientRect: () => ({ top: 0, bottom: 0 }),
  };
}

/* The page with the switch and a second menu in 「その他」's place. `history.back()` is told later, by `deliver()`, as a browser does. */
function setup({ narrow = true, shell = '' } = {}) {
  const els = {}, docOn = {}, media = [];
  const doc = {
    activeElement: null, documentElement: { dataset: shell ? { shell } : {} }, body: { classList: { contains: () => false } },
    getElementById: id => (els[id] ||= makeEl(id, doc)), querySelector: () => null,
    addEventListener: (type, fn) => (docOn[type] ||= []).push(fn),
  };
  const entries = [{ state: null, url: '/' }];
  let at = 0, due = 0;
  const history = {
    get state() { return entries[at].state; },
    pushState(state, _t, url) { entries.splice(at + 1); entries.push({ state, url }); at++; },
    replaceState(state, _t, url) { entries[at] = { state, url }; },
    back() { due++; }, go(n) { due -= n; },
  };
  const w = { narrow };
  const ctx = vm.createContext({
    document: doc, history, location: { href: '/' }, isNarrowViewport: () => w.narrow, isAppShell: () => shell === 'app',
    matchMedia: () => ({ matches: false }), performance: { now: () => 0 }, setTimeout: () => 1, clearTimeout: () => {},
    narrowMedia: { addEventListener: (_t, fn) => media.push(fn) }, onOrgChange: () => {}, boardMoveKeysOn: () => false,
    view: 'work', nav: { list: 'task' }, todo: { narrowOpen: false }, cur: 'acme', currentOrg: () => ctx.cur, setCurrentOrg: l => { ctx.cur = l; },
    workSelectFirst: () => ctx.onSelect?.(),
  });
  for (const f of ['motion.js', 'sheet.js', 'org-switch.js']) vm.runInContext(read(f), ctx);
  const ev = code => vm.runInContext(code, ctx);
  ctx.otherMenu = doc.getElementById('nav-more-menu');
  ctx.otherBtn = doc.getElementById('nav-more');
  ev("var other = sheetAttachMenu({ menu: otherMenu, backdrop: null, btn: otherBtn, mark: 'adjRailMore', scroller: '#x', reopen: () => { other.open({ pushHistory: false }); return true; } })");
  return {
    ctx, ev, els, doc, w, history, entries, media, due: () => due, at: () => at,
    isOpen: () => ev('orgSheet.isOpen()'),
    deliver(same = true) { at -= due; due = 0; return ctx.sheetPopstate(history.state, same); },
  };
}

test('the sheet opens with one history entry, and closing takes it away', () => {
  const t = setup();
  t.els['org-btn'].fire('click');
  assert.ok(t.isOpen());
  assert.strictEqual(t.history.state.adjOrgSheet, true);
  assert.strictEqual(t.els['org-btn'].getAttribute('aria-expanded'), 'true');
  assert.strictEqual(t.els['org-backdrop'].hidden, false);
  t.els['org-backdrop'].fire('click');
  assert.ok(!t.isOpen());
  assert.strictEqual(t.due(), 1);
  assert.strictEqual(t.doc.activeElement, t.els['org-btn']);
  assert.ok(!t.isOpen(), 'the focus given back does not open it again');
  assert.strictEqual(t.deliver(), false);
  assert.strictEqual(t.at(), 0);
});

test('focus does not open the sheet, and does open the menu of a wide window', () => {
  const t = setup();
  t.els['org-btn'].focus();
  assert.ok(!t.isOpen() && t.els['org-menu'].hidden);
  const wide = setup({ narrow: false });
  wide.els['org-btn'].focus();
  assert.strictEqual(wide.els['org-menu'].hidden, false);
  assert.ok(!wide.isOpen());
  assert.strictEqual(wide.entries.length, 1);
});

test('the macOS app keeps the popup at phone width', () => {
  const t = setup({ shell: 'app' });
  t.els['org-btn'].fire('click');
  assert.strictEqual(t.els['org-menu'].hidden, false);
  assert.ok(!t.isOpen());
  assert.strictEqual(t.entries.length, 1);
});

test('back closes the sheet and nothing else; forward opens it', () => {
  const t = setup();
  t.ctx.openOrgMenu();
  t.history.back();
  assert.strictEqual(t.deliver(), true);
  assert.ok(!t.isOpen());
  assert.strictEqual(t.due(), 0, 'no second back');
  t.history.go(1);
  assert.strictEqual(t.deliver(), true);
  assert.ok(t.isOpen());
  assert.strictEqual(t.entries.length, 2);
});

test('opening the other menu closes this one, and they share the entry', () => {
  const t = setup();
  t.ctx.openOrgMenu();
  t.ev('other.open()');
  assert.ok(!t.isOpen() && t.ev('other.isOpen()'));
  assert.strictEqual(t.due(), 1);
  assert.strictEqual(t.deliver(), true);
  assert.ok(t.ev('other.isOpen()'));
  assert.deepStrictEqual({ ...t.history.state }, { adjRailMore: true });
  assert.strictEqual(t.entries.length, 2);
});

test('choosing takes the entry away when the page stays, and leaves it to go() when it moves', () => {
  const t = setup();
  t.ctx.openOrgMenu();
  t.ctx.chooseOrg('acme');
  assert.ok(!t.isOpen());
  assert.strictEqual(t.due(), 1, 'the current one only closes');
  t.deliver();

  t.ctx.openOrgMenu();
  t.ctx.onSelect = () => { assert.strictEqual(t.ctx.orgSheetLeave(false), true); t.history.replaceState({ adjFromList: true }, '', '/b/x'); };
  t.ctx.chooseOrg('globex');
  assert.strictEqual(t.ctx.cur, 'globex');
  assert.ok(!t.isOpen());
  assert.strictEqual(t.due(), 0);
  assert.strictEqual(t.entries.length, 2);
});

test('a TODO card that goes with its organisation takes its own entry along', () => {
  const t = setup();
  t.history.pushState({ adjTodoDetail: true }, '', '/');
  t.ctx.view = 'todo';
  t.ctx.todo.narrowOpen = true;
  t.ctx.workSelected = () => null;
  t.ctx.setCurrentOrg = l => { t.ctx.cur = l; t.ctx.todo.narrowOpen = false; };
  t.ctx.openOrgMenu();
  t.ctx.chooseOrg('globex');
  assert.strictEqual(t.due(), 2);
  assert.strictEqual(t.deliver(), false);
  assert.strictEqual(t.at(), 0);
});

test('crossing 720px closes what is open', () => {
  const t = setup();
  t.ctx.openOrgMenu();
  t.w.narrow = false;
  t.media.forEach(fn => fn());
  assert.ok(!t.isOpen() && t.els['org-menu'].hidden);
  assert.strictEqual(t.due(), 1);
});

test('go() gives the sheet entry to the place moved to, opened from the list', () => {
  const src = /^function go\([\s\S]*?^}/m.exec(read('nav.js'))[0];
  const run = (state, left, task = 'T-1') => {
    const calls = [];
    const c = vm.createContext({
      pendingGate: null, boardJob: null, pendingOwnRead: null, nav: { board: 'all', view: 'work', list: 'task', task: null, pane: 'detail' },
      isSessRef: () => false, isPrRef: () => false, backToWorkList() {}, switchBoard() {}, leaveWork() {}, applyNav() {}, onlyPanelMoved() {}, recordNarrowLast() {}, syncNarrowPane() {}, askWorkOnMove() {},
      urlOf: () => `/?task=${c.nav.task}`, location: { pathname: '/', search: '?task=null' }, orgSheetLeave: stay => { calls.push(['leave', stay]); return left; },
      history: { state, pushState: s => calls.push(['push', s && { ...s }]), replaceState: s => calls.push(['replace', s && { ...s }]) },
    });
    vm.runInContext(src, c);
    c.go({ task });
    return calls;
  };
  assert.deepStrictEqual(run({ adjOrgSheet: true }, true), [['leave', false], ['replace', { adjFromList: true }]]);
  assert.deepStrictEqual(run(null, false), [['leave', false], ['push', { adjFromList: true }]]);
  assert.deepStrictEqual(run({ adjOrgSheet: true }, true, null), [['leave', true]], 'the same address: the entry goes with the sheet');
});

test('opening shows the selected row, above or below what the list is scrolled to', () => {
  const t = setup();
  const box = { scrollTop: 200, scrollHeight: 900, clientHeight: 300, getBoundingClientRect: () => ({ top: 100, bottom: 400 }) };
  const row = (top, bottom) => ({ getBoundingClientRect: () => ({ top, bottom }) });
  t.ctx.sheetRevealRow(box, row(-60, -12));
  assert.strictEqual(box.scrollTop, 40);
  t.ctx.sheetRevealRow(box, row(420, 468));
  assert.strictEqual(box.scrollTop, 108);
  t.ctx.sheetRevealRow(box, row(150, 198));
  assert.strictEqual(box.scrollTop, 108);
});

test('the rows are in a box of their own, which only the sheet lays out', () => {
  assert.match(read('page-body.html'), /id="org-menu" role="menu"[\s\S]*?class="org-items" id="org-items"/);
  const css = read('org-switch.css');
  assert.match(css, /^\.org-items \{ display: contents; \}/m);
  assert.match(css, /:root:not\(\[data-shell="app"\]\) \.org-switch:not\(\.shut\):hover > \.org-menu\[hidden\] \{ display: none; \}/);
});
