/* The pure half of the tabs and split frame (src/ui/side-tabs.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({});
for (const f of ['util.js', 'side-tools.js', 'side-tabs.js']) vm.runInContext(read(f), ctx, { filename: f });
const T = vm.runInContext(`({ SIDE_TOOLS, ST_ACTIONS, stNew, stSync, stSelect, stMove, stClose, stSplitRight, stMoveLeft, stUnsplit, stApply, stChosen, stFits, stLayout,
  stFolded, stMenu, stRename, stPlace, stAddMenuHtml, stRows, stVisible, stSideOf, stRowHtml, stMenuHtml, stNeighbour, stTabId, stPaneId })`, ctx);
const plain = v => JSON.parse(JSON.stringify(v));
const evil = '<img src=x onerror=alert(1)>';

const SPLIT = { min: 560, def: 700, max: 1000 };
const three = () => T.stSync(T.stNew(), ['a', 'b', 'c']);
const shape = s => plain({ l: s.left.tabs, ls: s.left.sel, r: s.right.tabs, rs: s.right.sel, f: s.focus });

test('the tabs follow the list: new ones at the end, gone ones dropped, the order and the selection kept', () => {
  let s = three();
  assert.deepStrictEqual(shape(s), { l: ['a', 'b', 'c'], ls: 'a', r: [], rs: null, f: 'left' });
  s = T.stSelect(T.stMove(s, 'a', 1), 'b');
  assert.deepStrictEqual(shape(T.stSync(s, ['a', 'b', 'c', 'd'])).l, ['b', 'a', 'c', 'd']);
  const gone = T.stSync(s, ['a', 'c']);
  assert.deepStrictEqual(shape(gone).l, ['a', 'c']);
  assert.strictEqual(gone.left.sel, 'a', 'the selected tab went: the first is');
  assert.deepStrictEqual(shape(T.stSync(s, [])).l, []);
  assert.strictEqual(T.stSync(s, []).left.sel, null);
  assert.deepStrictEqual(shape(T.stSync(T.stNew(), ['a', 'a', 'b'])).l, ['a', 'b'], 'an id is one tab');
});

test('select changes the side in use, and an id that is no tab changes nothing', () => {
  const s = T.stSplitRight(three(), 'c');
  assert.strictEqual(s.focus, 'right');
  const back = T.stSelect(s, 'b');
  assert.deepStrictEqual([back.focus, back.left.sel, back.right.sel], ['left', 'b', 'c']);
  assert.strictEqual(T.stSelect(s, 'zzz'), s);
});

test('tabs move one place within their side and stop at the ends', () => {
  const s = three();
  assert.deepStrictEqual(shape(T.stMove(s, 'b', -1)).l, ['b', 'a', 'c']);
  assert.deepStrictEqual(shape(T.stMove(s, 'b', 1)).l, ['a', 'c', 'b']);
  assert.strictEqual(T.stMove(s, 'a', -1), s);
  assert.strictEqual(T.stMove(s, 'c', 1), s);
  assert.strictEqual(T.stMove(s, 'x', 1), s);
});

test('「右に分割」 moves a tab to a new right side and shows it; the only tab cannot be split off', () => {
  const s = T.stSplitRight(three(), 'b');
  assert.deepStrictEqual(shape(s), { l: ['a', 'c'], ls: 'a', r: ['b'], rs: 'b', f: 'right' });
  assert.strictEqual(T.stChosen(s), 'split');
  // Another tab joins the right side after the first.
  assert.deepStrictEqual(shape(T.stSplitRight(s, 'c')), { l: ['a'], ls: 'a', r: ['b', 'c'], rs: 'c', f: 'right' });
  // The last tab of the left stays.
  const lone = T.stSplitRight(T.stSync(T.stNew(), ['a']), 'a');
  assert.deepStrictEqual(shape(lone).l, ['a']);
  assert.strictEqual(T.stChosen(lone), 'tabs');
  const two = T.stSplitRight(T.stSplitRight(three(), 'c'), 'b');
  assert.strictEqual(T.stSplitRight(two, 'a'), two, 'the left keeps one');
  // A tab that is on the right already.
  assert.strictEqual(T.stSplitRight(s, 'b'), s);
});

test('「左に移す」 and 「分割を戻す」 put tabs back, and the last tab leaving a side removes the side', () => {
  const s = T.stSplitRight(three(), 'c');
  const moved = T.stMoveLeft(s, 'c');
  assert.deepStrictEqual(shape(moved), { l: ['a', 'b', 'c'], ls: 'c', r: [], rs: null, f: 'left' });
  assert.strictEqual(T.stChosen(moved), 'tabs');
  const wide = T.stSplitRight(s, 'b');
  assert.deepStrictEqual(shape(T.stMoveLeft(wide, 'b')), { l: ['a', 'b'], ls: 'b', r: ['c'], rs: 'c', f: 'left' });
  // The tab last used is the selected one after the sides are merged.
  const un = T.stUnsplit(T.stSelect(wide, 'c'));
  assert.deepStrictEqual(shape(un), { l: ['a', 'c', 'b'], ls: 'c', r: [], rs: null, f: 'left' });
  assert.strictEqual(T.stUnsplit(three()).left.tabs.length, 3);
});

test('closing the last tab of a side merges back, and the right moves over if the left is empty', () => {
  const s = T.stSplitRight(three(), 'c');
  assert.deepStrictEqual(shape(T.stClose(s, 'c')), { l: ['a', 'b'], ls: 'a', r: [], rs: null, f: 'left' });
  const sync = T.stSync(s, ['a', 'b']);
  assert.strictEqual(T.stChosen(sync), 'tabs', 'its tab went from the list');
  const lone = T.stSplitRight(T.stSync(T.stNew(), ['a', 'b']), 'b');
  const gone = T.stClose(T.stClose(lone, 'a'), 'zzz');
  assert.deepStrictEqual(shape(gone), { l: ['b'], ls: 'b', r: [], rs: null, f: 'left' });
});

test('the menu offers what fits the tab', () => {
  const s = three();
  assert.deepStrictEqual(plain(T.stMenu(s, 'a')), ['split-right']);
  assert.deepStrictEqual(plain(T.stMenu(T.stSync(T.stNew()), ['a']), 'a'), [], 'one tab has nothing to split');
  const sp = T.stSplitRight(s, 'c');
  assert.deepStrictEqual(plain(T.stMenu(sp, 'a')), ['split-right', 'unsplit']);
  assert.deepStrictEqual(plain(T.stMenu(sp, 'c')), ['move-left', 'unsplit']);
  const one = T.stSplitRight(T.stSync(T.stNew(), ['a', 'b']), 'b');
  assert.deepStrictEqual(plain(T.stMenu(one, 'a')), ['unsplit'], 'the left keeps its only tab');
  assert.deepStrictEqual(plain(T.stMenu(s, 'zzz')), []);
  assert.strictEqual(T.stApply(s, 'a', 'unsplit'), s, 'an action the menu does not offer does nothing');
  assert.deepStrictEqual(shape(T.stApply(s, 'b', 'split-right')).r, ['b']);
});

test('the split is what the person chose, folded to tabs while the work area cannot hold its least width', () => {
  const s = T.stSplitRight(three(), 'c');
  // The least width plus the room the terminal keeps beside it.
  const need = SPLIT.min + T.SIDE_TOOLS.rest;
  assert.strictEqual(T.stFits(SPLIT, need), true);
  assert.strictEqual(T.stFits(SPLIT, need - 1), false);
  assert.strictEqual(T.stFits(SPLIT, 0), true, 'a view that is not on screen says nothing');
  assert.strictEqual(T.stLayout(s, SPLIT, need), 'split');
  assert.strictEqual(T.stLayout(s, SPLIT, need - 1), 'tabs');
  assert.strictEqual(T.stFolded(s, SPLIT, need - 1), true);
  assert.strictEqual(T.stFolded(s, SPLIT, need), false);
  assert.strictEqual(T.stFolded(three(), SPLIT, 100), false, 'tabs that were chosen are not folded');
  assert.strictEqual(T.stLayout(three(), SPLIT, 5000), 'tabs');
  // The state is kept while it is folded, and the split is there again when there is room.
  assert.strictEqual(T.stChosen(s), 'split');
});

test('the rows and the visible tabs: two in a split; one with every tab when folded, showing the side last used', () => {
  const s = T.stSelect(T.stSplitRight(three(), 'c'), 'b');
  assert.deepStrictEqual(plain(T.stRows(s, 'split')), [{ side: 'left', tabs: ['a', 'b'], sel: 'b' }, { side: 'right', tabs: ['c'], sel: 'c' }]);
  assert.deepStrictEqual(plain(T.stVisible(s, 'split')), ['b', 'c']);
  assert.deepStrictEqual(plain(T.stRows(s, 'tabs')), [{ side: 'left', tabs: ['a', 'b', 'c'], sel: 'b' }]);
  assert.deepStrictEqual(plain(T.stVisible(s, 'tabs')), ['b']);
  const right = T.stSelect(s, 'c');
  assert.deepStrictEqual(plain(T.stVisible(right, 'tabs')), ['c'], 'the side last used');
  assert.deepStrictEqual(plain(T.stVisible(T.stNew(), 'tabs')), []);
  assert.deepStrictEqual(plain(T.stRows(three(), 'split')).length, 1, 'no right side, one row');
  assert.strictEqual(T.stSideOf(s, 'c'), 'right');
  assert.strictEqual(T.stSideOf(s, 'q'), null);
});

test('the row markup is a tablist of tabs that say which is selected and what they control', () => {
  const row = { side: 'left', tabs: ['a', 'b'], sel: 'b' };
  const html = T.stRowHtml(row, { prefix: 'emu', labelOf: id => `Pixel ${id}`, menuOf: () => 1, tablistLabel: 'エミュレータ' });
  assert.match(html, /role="tablist" aria-label="エミュレータ"/);
  assert.strictEqual((html.match(/role="tab"/g) || []).length, 2);
  assert.match(html, /id="emu-tab-a"[^>]*aria-selected="false"[^>]*aria-controls="emu-pane-a"[^>]*tabindex="-1"/);
  assert.match(html, /id="emu-tab-b"[^>]*aria-selected="true"[^>]*aria-controls="emu-pane-b"[^>]*tabindex="0"/);
  // The menu button is a button, names the selected tab and says it opens a menu.
  assert.match(html, /<button type="button" class="st-menu-btn" data-st-menu="b" aria-haspopup="menu" aria-expanded="false" aria-label="Pixel bのメニュー"/);
  assert.ok(!T.stRowHtml(row, { prefix: 'emu', labelOf: id => id, menuOf: () => 0 }).includes('st-menu-btn'), 'no items, no button');
  assert.strictEqual(T.stTabId('emu', 'a'), 'emu-tab-a');
  assert.strictEqual(T.stPaneId('emu', 'a'), 'emu-pane-a');
});

test('the menu markup has the items of the tab as menuitems', () => {
  const s = T.stSplitRight(three(), 'c');
  const html = T.stMenuHtml(s, 'a', 'Pixel A');
  assert.match(html, /role="menu" aria-label="Pixel Aのメニュー"/);
  assert.match(html, /role="menuitem"[^>]*data-st-act="split-right"[^>]*>右に分割</);
  assert.match(html, /data-st-act="unsplit"[^>]*>分割を戻す</);
  assert.ok(!html.includes('move-left'));
  assert.match(T.stMenuHtml(s, 'c', 'C'), /data-st-act="move-left"[^>]*>左に移す</);
});

test('the arrows move between tabs and wrap; Home and End go to the ends', () => {
  const ids = ['a', 'b', 'c'];
  assert.strictEqual(T.stNeighbour(ids, 'a', 'ArrowRight'), 'b');
  assert.strictEqual(T.stNeighbour(ids, 'c', 'ArrowRight'), 'a');
  assert.strictEqual(T.stNeighbour(ids, 'a', 'ArrowLeft'), 'c');
  assert.strictEqual(T.stNeighbour(ids, 'b', 'Home'), 'a');
  assert.strictEqual(T.stNeighbour(ids, 'b', 'End'), 'c');
  assert.strictEqual(T.stNeighbour(ids, 'b', 'Enter'), null);
  assert.strictEqual(T.stNeighbour(ids, 'zzz', 'Home'), null);
  assert.strictEqual(T.stNeighbour([], 'a', 'Home'), null);
});

test('everything that comes from a label or an id is escaped', () => {
  const row = { side: 'left', tabs: [evil], sel: evil };
  const html = T.stRowHtml(row, { prefix: 'p', labelOf: () => evil, menuOf: () => 1 });
  assert.ok(!html.includes('<img'), html);
  assert.ok(html.includes('&lt;img'));
  const s = T.stSync(T.stNew(), [evil, 'b']);
  assert.ok(!T.stMenuHtml(s, evil, evil).includes('<img'));
});

test('a side that is not shown is emptied, and the keyboard is only put back on an element that is on screen', () => {
  const view = read('side-tabs-view.js');
  // The right side's row is cleared while the split is folded, so no tab or menu button is left in it to be found.
  assert.match(view, /el\.querySelector\('\.st-row'\)\.innerHTML = row \? stRowHtml\(row, \{[^}]*\}\) : '';/);
  // The menu button's focus goes to a side that is shown, never to one that is hidden.
  const menu = view.slice(view.indexOf('else if (keep?.menu) {'));
  assert.match(menu, /!own\.hidden && own\.querySelector\('\.st-menu-btn'\)/);
  assert.match(menu, /\.st-side:not\(\[hidden\]\) \.st-menu-btn/);
  assert.ok(!/sideEl\(keep\.menu\)\.querySelector\('\.st-menu-btn'\) \|\|/.test(view));
});

test('「分割を戻す」 from a tab\'s menu leaves that tab the one shown, whichever side was used last', () => {
  // B is on the right and was used last; the menu of A, on the left, merges the sides.
  const s = T.stSplitRight(three(), 'b');
  assert.strictEqual(s.focus, 'right');
  const merged = T.stApply(s, 'a', 'unsplit');
  assert.deepStrictEqual(shape(merged), { l: ['a', 'c', 'b'], ls: 'a', r: [], rs: null, f: 'left' });
  assert.deepStrictEqual(plain(T.stVisible(merged, 'tabs')), ['a']);
  // The other way round: the menu of B on the right, while the left was used last.
  const back = T.stSelect(s, 'c');
  assert.deepStrictEqual(plain(T.stVisible(T.stApply(back, 'b', 'unsplit'), 'tabs')), ['b']);
  // The pure merge on its own still keeps the tab last used.
  assert.strictEqual(T.stUnsplit(s).left.sel, 'b');
});

test('a tab that is renamed keeps its place, its side, its selection and the focus', () => {
  const s = T.stSelect(T.stSplitRight(three(), 'c'), 'b');
  const r = T.stRename(s, 'b', 'bb');
  assert.deepStrictEqual(shape(r), { l: ['a', 'bb'], ls: 'bb', r: ['c'], rs: 'c', f: 'left' });
  const right = T.stRename(s, 'c', 'cc');
  assert.deepStrictEqual(shape(right), { l: ['a', 'b'], ls: 'b', r: ['cc'], rs: 'cc', f: 'left' });
  // Not a tab, the same id, or an id that is a tab already: nothing changes.
  for (const [from, to] of [['zzz', 'x'], ['a', 'a'], ['a', 'b']]) assert.strictEqual(T.stRename(s, from, to), s);
  // After it, the list that has the new id and not the old one changes nothing else.
  assert.deepStrictEqual(shape(T.stSync(r, ['a', 'bb', 'c'])), shape(r));
});

test('the add button is a button with the name the panel gave, and the menu has the panel\'s items with the disabled one left out of the keys', () => {
  const row = { side: 'left', tabs: ['a'], sel: 'a' };
  const html = T.stRowHtml(row, { prefix: 'p', labelOf: id => id, menuOf: () => 0, add: 'エミュレータを起動' });
  assert.match(html, /<button type="button" class="st-add-btn" data-st-add aria-haspopup="menu" aria-expanded="false" aria-label="エミュレータを起動" title="エミュレータを起動">/);
  assert.ok(!T.stRowHtml(row, { prefix: 'p', labelOf: id => id, menuOf: () => 0 }).includes('st-add-btn'));
  const menu = T.stAddMenuHtml([{ key: 'A', label: 'A' }, { key: '', label: 'none <b>', disabled: true }], 'エミュレータを起動');
  assert.match(menu, /role="menu" aria-label="エミュレータを起動"/);
  assert.match(menu, /data-st-add-item="A" tabindex="-1">A</);
  assert.match(menu, /data-st-add-item="" tabindex="-1" disabled>none &lt;b&gt;</);
});

test('the tab menu has what the panel adds after its own items, escaped', () => {
  const s = T.stSplitRight(three(), 'c');
  const html = T.stMenuHtml(s, 'a', 'A', [{ key: 'stop', label: 'エミュレータを終了' }, { key: '<x>', label: '<img>' }]);
  assert.match(html, /data-st-act="split-right"[^>]*>右に分割<[\s\S]*data-st-extra="stop"[^>]*>エミュレータを終了</);
  assert.ok(!html.includes('<img>') && !html.includes('"<x>"'));
});

test('an open menu takes Escape and Tab from the button that opened it too, and the keyboard follows a renamed tab and the add button across a redraw', () => {
  const view = read('side-tabs-view.js');
  assert.match(view, /if \(menu && \(menu\.el\.contains\(e\.target\) \|\| menu\.btn\?\.contains\(e\.target\)\)\) \{/);
  // Escape and Tab are handled before the arrows, which a menu with every item disabled has none to move to.
  const keys = view.slice(view.indexOf("if (menu && (menu.el.contains"));
  assert.ok(keys.indexOf("e.key === 'Escape'") < keys.indexOf('if (!items.length) return;'));
  assert.ok(keys.indexOf("e.key === 'Tab'") < keys.indexOf('if (!items.length) return;'));
  assert.match(view, /add: active\.classList\?\.contains\('st-add-btn'\)/);
  assert.match(view, /else if \(keep\?\.add\) \{/);
  assert.match(view, /document\.activeElement\.dataset\?\.stTab === from;\s*set\(next\);\s*if \(had\) tabEl\(to\)\?\.focus/);
});

test('new tabs go to the side the add button was used on, if that side is there', () => {
  const split = T.stSplitRight(three(), 'c');
  assert.deepStrictEqual(shape(T.stSync(split, ['a', 'b', 'c', 'd'], 'right')).r, ['c', 'd']);
  assert.deepStrictEqual(shape(T.stSync(split, ['a', 'b', 'c', 'd'], 'left')).l, ['a', 'b', 'd']);
  assert.deepStrictEqual(shape(T.stSync(split, ['a', 'b', 'c', 'd'])).l, ['a', 'b', 'd']);
  // No right side: it is the left.
  assert.deepStrictEqual(shape(T.stSync(three(), ['a', 'b', 'c', 'd'], 'right')).l, ['a', 'b', 'c', 'd']);
  // Selecting the new one makes it the shown tab of its side and the side in use.
  const added = T.stSelect(T.stSync(split, ['a', 'b', 'c', 'd'], 'right'), 'd');
  assert.deepStrictEqual([added.focus, added.right.sel], ['right', 'd']);
});

test('a tab that is there already goes to the side that was used, is selected and has the side', () => {
  // `launch-A` is on the left; the right side's add button is used to start it again.
  const s = T.stSplitRight(T.stSync(T.stNew(), ['launch-A', 'b', 'c']), 'c');
  const moved = T.stPlace(s, 'launch-A', 'right');
  assert.deepStrictEqual(shape(moved), { l: ['b'], ls: 'b', r: ['c', 'launch-A'], rs: 'launch-A', f: 'right' });
  // And back, from the left's button.
  assert.deepStrictEqual(shape(T.stPlace(moved, 'launch-A', 'left')), { l: ['b', 'launch-A'], ls: 'launch-A', r: ['c'], rs: 'c', f: 'left' });
  // Already there: only selected, and the side is the one in use.
  assert.deepStrictEqual(shape(T.stPlace(s, 'b', 'left')), { l: ['launch-A', 'b'], ls: 'b', r: ['c'], rs: 'c', f: 'left' });
  // No right side: the left.
  assert.deepStrictEqual(shape(T.stPlace(three(), 'c', 'right')).l, ['a', 'b', 'c']);
  // The only tab of the left, started again from the right's button: it goes right, the left is empty and the sides merge, with it selected and in use.
  const lone = T.stSplitRight(T.stSync(T.stNew(), ['x', 'y']), 'y');
  assert.deepStrictEqual(shape(T.stPlace(lone, 'x', 'right')), { l: ['y', 'x'], ls: 'x', r: [], rs: null, f: 'left' });
  assert.deepStrictEqual(plain(T.stVisible(T.stPlace(lone, 'x', 'right'), 'tabs')), ['x']);
  assert.strictEqual(T.stPlace(s, 'zzz', 'right'), s);
});
