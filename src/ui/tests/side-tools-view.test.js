/* The page's half of the tool window strip (src/ui/side-tools-view.js), run with `node --test` against a small stand-in for the page: the
   lifecycle of a panel (shown, hidden, told the selection and its size), which is where the page's half can go wrong without anyone seeing. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const plain = v => JSON.parse(JSON.stringify(v));

function fakeEl(id = '') {
  const listeners = {};
  const el = {
    id, hidden: false, inert: false, dataset: {}, style: { setProperty() {} }, children: [], attrs: {}, textContent: '', innerHTML: '',
    classes: new Set(), offsetWidth: 0, clientWidth: 0, clientHeight: 0, nodes: {},
    classList: { toggle: (c, on) => { if (on === undefined ? !el.classes.has(c) : on) el.classes.add(c); else el.classes.delete(c); }, remove: c => el.classes.delete(c), contains: c => el.classes.has(c), add: c => el.classes.add(c) },
    setAttribute(k, v) { el.attrs[k] = String(v); }, getAttribute: k => el.attrs[k] ?? null,
    addEventListener(t, fn) { (listeners[t] ||= []).push(fn); }, fire(t, e) { (listeners[t] || []).forEach(fn => fn(e)); },
    dispatchEvent(e) { el.dispatched = [...(el.dispatched || []), e]; return true; },
    appendChild(c) { el.children.push(c); }, remove() {}, contains: () => false,
    querySelector: sel => (el.nodes[sel] ||= fakeEl(sel)), querySelectorAll: () => [],
    getBoundingClientRect: () => ({ right: 0, left: 0, width: 0 }),
    focus() {},
  };
  return el;
}

function page({ narrow = false } = {}) {
  const els = {};
  const wk = id => (els[id] ||= fakeEl(id));
  const anims = [];
  const media = { matches: narrow, listeners: [], addEventListener(_, fn) { media.listeners.push(fn); } };
  const bodyClasses = new Set();
  const calls = [];
  const c = vm.createContext({
    console: { error: (...a) => calls.push(['error', ...a]) }, CSS: { escape: s => s }, IS_MAC: true, KeyboardEvent: class { constructor(t, o) { this.type = t; Object.assign(this, o); } },
    view: 'work', nav: { list: 'task', board: 'b', task: null }, withPanelState: fn => fn(), workSelected: () => null, isTaskRef: () => false, isSessRef: () => false, taskById: () => null, boardSideOn: () => false, workTermOn: () => true, workTerm: {}, prefs: { sidePanel: '', sidePanelWidths: {} }, savePrefs: () => {},
    matchMedia: () => media, addEventListener: () => {}, wk, bindWidthHandle: () => {},
    document: { body: { style: { setProperty() {} }, classList: { contains: k => bodyClasses.has(k), add: k => bodyClasses.add(k), remove: k => bodyClasses.delete(k) } }, createElement: () => fakeEl(), activeElement: null },
    motionAnimate: () => { const a = { cancel() { a.cancelled = true; a.oncancel?.(); }, finish() { a.onfinish?.(); } }; anims.push(a); return a; },
  });
  vm.runInContext(read('util.js'), c);
  vm.runInContext(read('side-tools.js'), c);
  vm.runInContext(read('side-tools-view.js'), c);
  wk('work-view').clientWidth = 1440;
  wk('work-view').clientHeight = 800;
  wk('side-col').offsetWidth = 420;
  const hooks = { shown: 0, hidden: 0, selects: [], resizes: [], badge: null };
  const api = vm.runInContext(`sideToolsRegister({ id: 'qa', icon: 'forum', label: 'Q', width: { min: 320, def: 420, max: 900 },
    mount() {}, show() { hooks.shown++; }, hide() { hooks.hidden++; }, resize(r) { hooks.resizes.push(r); }, select(s) { hooks.selects.push(s); } })`, Object.assign(c, { hooks }));
  return { c, wk, anims, media, bodyClasses, hooks, api, run: code => vm.runInContext(code, c), calls };
}

test('a close in flight is not cut short by the panel asking to leave the widened state', () => {
  const p = page();
  p.run('sideToolsSync()');
  p.run("sideToolsOpen('qa', { animate: false })");
  assert.strictEqual(p.run('sideTools.shownId'), 'qa');
  assert.strictEqual(p.api.requestWide(true, { animate: false }), true);
  p.run('sideToolsClose()');
  const closing = p.anims.at(-1);
  // Another task is selected while the column closes: the panel resets its list and says it is not wide.
  assert.strictEqual(p.api.requestWide(false, { animate: false }), false);
  assert.ok(!closing.cancelled, 'the closing animation was stopped');
  closing.finish();
  assert.strictEqual(p.run('sideTools.shownId'), null);
  assert.strictEqual(p.wk('side-col').hidden, true);
  assert.strictEqual(p.hooks.hidden, 1);
});

test('the selection given while the strip was away is delivered when it comes back', () => {
  const p = page({ narrow: true });
  p.run("sideToolsSync({ board: 'b', task: 'T-2' })");
  assert.strictEqual(p.hooks.selects.length, 0);
  p.media.matches = false;
  p.media.listeners.forEach(fn => fn());
  assert.deepStrictEqual(plain(p.hooks.selects.at(-1)), { board: 'b', slug: '', task: 'T-2', session: null });
});

test('with the first-run guide up the strip is not on, an open panel is told hide, and it opens again when the guide goes', () => {
  const p = page();
  p.run('sideToolsSync()');
  p.run("sideToolsOpen('qa', { animate: false })");
  p.bodyClasses.add('empty-guide-on');
  assert.strictEqual(p.run('sideToolsOn()'), false);
  assert.strictEqual(p.run("sideToolsToggle('qa')"), false);
  p.run('sideToolsSync()');
  assert.strictEqual(p.hooks.hidden, 1);
  assert.strictEqual(p.wk('side-strip').hidden, true);
  p.bodyClasses.delete('empty-guide-on');
  p.run('sideToolsSync()');
  assert.strictEqual(p.run('sideTools.shownId'), 'qa');
  assert.ok(read('empty-guide.js').includes("toggle('empty-guide-on', on);\n  // The work view is hidden under the guide: the tool window strip goes with it, and comes back with it.\n  sideToolsSync();"));
});

test('the handle\'s range is never upside down where the work area is narrower than the panel\'s least width', () => {
  const p = page();
  p.run('sideToolsSync()');
  p.run("sideToolsOpen('qa', { animate: false })");
  p.wk('work-view').clientWidth = 340;
  assert.deepStrictEqual(plain(p.run("sideHandleRange(sideRegOf('qa'))")), [300, 300]);
  p.wk('work-view').clientWidth = 1440;
  assert.deepStrictEqual(plain(p.run("sideHandleRange(sideRegOf('qa'))")), [320, 900]);
});

test('Escape on the handle is passed to the shown panel\'s host, and only then', () => {
  const p = page();
  p.run('sideToolsSync()');
  const handle = p.wk('side-resize');
  const press = () => { const e = { key: 'Escape', isComposing: false, preventDefault() { e.prevented = true; }, stopPropagation() {} }; handle.fire('keydown', e); return e; };
  assert.ok(!press().prevented, 'nothing is shown');
  p.run("sideToolsOpen('qa', { animate: false })");
  assert.ok(press().prevented);
  assert.strictEqual(p.run("sideTools.hosts.get('qa')").dispatched.at(-1).key, 'Escape');
  const ime = { key: 'Escape', isComposing: true, preventDefault() { throw new Error('taken'); }, stopPropagation() {} };
  handle.fire('keydown', ime);
});

test('the panel is told its size when only the height changed', () => {
  const p = page();
  p.run('sideToolsSync()');
  p.run("sideToolsOpen('qa', { animate: false })");
  p.run('sideOnArea()');
  const n = p.hooks.resizes.length;
  p.run('sideOnArea()');
  assert.strictEqual(p.hooks.resizes.length, n, 'nothing changed');
  p.wk('work-view').clientHeight = 500;
  p.run('sideOnArea()');
  assert.strictEqual(p.hooks.resizes.length, n + 1);
});

test('a restored panel is shown the selection there is now, not the one kept from before', () => {
  const p = page();
  p.c.prefs.sidePanel = 'qa';
  p.c.isTaskRef = () => true;
  p.c.nav.task = 'T-9';
  p.run("sideTools.sel = sideSel({ board: 'b', task: 'T-1' })");
  const shows = [];
  p.run("sideTools.regs[0].show = (sel) => { hooks.showSel = sel; }");
  p.run('sideToolsSync()');
  assert.strictEqual(p.run('sideTools.shownId'), 'qa');
  assert.strictEqual(p.hooks.showSel.task, 'T-9');
  void shows;
});

test('a panel that closes itself while it is being shown is not animated open over its close', () => {
  const p = page();
  p.run('sideToolsSync()');
  p.run("sideTools.regs[0].show = () => { sideToolsClose(); }");
  assert.strictEqual(p.run("sideToolsOpen('qa')"), false);
  const anims = p.anims.length;
  assert.strictEqual(p.run('sideTools.open'), null);
  // Only the close's animation exists, and it is the current one: finishing it hides the column.
  p.anims.at(-1).finish();
  assert.strictEqual(p.wk('side-col').hidden, true);
  assert.strictEqual(p.run('sideTools.shownId'), null);
  assert.ok(p.anims.length >= anims);
});

test('the session of a worktree with no process reaches the panels', () => {
  const my = read('my-work.js');
  assert.ok(my.includes('sideToolsSync(sideSelOf(task, ds || free));'));
  assert.match(read('side-tools-view.js'), /isSessRef\(nav\.task\) \? sessOfRef\(nav\.task\) : null/);
});

/* A panel with two layouts, registered beside the first: the column takes the width of whichever it says it is in. */
function multiPage() {
  const p = page();
  const props = {};
  p.c.document.body.style.setProperty = (k, v) => { props[k] = v; if (k === '--side-w') p.wk('side-col').offsetWidth = parseInt(v, 10); };
  p.c.emuHooks = { resizes: [] };
  const api = p.run(`globalThis.emuReg = { id: 'emulator', icon: 'smartphone', label: 'E', multi: true,
    widths: { tabs: { min: 280, def: 360, max: 600 }, split: { min: 560, def: 700, max: 1000 } },
    mount() {}, show() {}, hide() {}, resize(r) { emuHooks.resizes.push(r); }, select() {} };
    sideToolsRegister(emuReg)`);
  return { ...p, api, props };
}

test('relayout applies the width of the layout the panel is in now, from where the column is, and tells it the area', () => {
  const p = multiPage();
  p.run('sideToolsSync()');
  p.run("sideToolsOpen('emulator', { animate: false })");
  assert.strictEqual(p.props['--side-w'], '360px');
  const animations = p.anims.length;
  p.run("emuReg.layout = 'split'");
  p.api.relayout();
  assert.strictEqual(p.props['--side-w'], '700px');
  assert.strictEqual(p.anims.length, animations + 1, 'the width moves rather than jumps');
  p.anims.at(-1).finish();
  assert.deepStrictEqual(plain(p.c.emuHooks.resizes.at(-1)), { width: 700, height: 0, area: 1400 });
  // Without motion, the width is the new one at once and the panel hears of it.
  p.run("emuReg.layout = 'tabs'");
  p.api.relayout({ animate: false });
  assert.strictEqual(p.props['--side-w'], '360px');
  assert.strictEqual(p.c.emuHooks.resizes.at(-1).width, 360);
});

test('relayout is for the panel that is shown, and does nothing for a column that is closing', () => {
  const p = multiPage();
  p.run('sideToolsSync()');
  const before = p.anims.length;
  p.api.relayout();
  assert.strictEqual(p.anims.length, before, 'nothing is shown');
  p.run("sideToolsOpen('qa', { animate: false })");
  p.api.relayout();
  assert.strictEqual(p.anims.length, before, 'another panel is shown');
  p.run("sideToolsOpen('emulator', { animate: false })");
  p.run('sideToolsClose()');
  const closing = p.anims.at(-1);
  p.run("emuReg.layout = 'split'");
  p.api.relayout();
  assert.ok(!closing.cancelled, 'the close was cut short');
});

test('every panel is told the work area\'s width with its size', () => {
  const p = multiPage();
  p.run('sideToolsSync()');
  p.run("sideToolsOpen('emulator', { animate: false })");
  p.wk('work-view').clientWidth = 900;
  p.run('sideOnArea()');
  assert.strictEqual(p.c.emuHooks.resizes.at(-1).area, 860);
});
