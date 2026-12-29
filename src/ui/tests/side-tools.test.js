/* The pure half of the tool window strip (src/ui/side-tools.js), run with `node --test`. The page's scripts share one global scope, so it is
   loaded into one context the way the browser does; the page's half is checked on its source at the end. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({});
vm.runInContext(read('util.js'), ctx, { filename: 'util.js' });
vm.runInContext(read('side-tools.js'), ctx, { filename: 'side-tools.js' });
const S = vm.runInContext(`({ SIDE_TOOLS, SIDE_ORDER, SIDE_LAYOUTS, sideRegistrationProblem, sideOrdered, sideLayout, sideBounds, sideMaxWidth, sideClampWidth,
  sideOverlays, sideDragMax, sideEffectiveWidth, sideWideUseful, sideCleanWidthOf, sideWidthOf, sideWithWidth, sideSel, sideIdAt, sideKeyText, sideKeyAria,
  sideBadgeText, sideButtonLabel, sideButtonTitle, sideStripHtml, sideCssVars, sidePresent, sideDigit })`, ctx);
const plain = v => JSON.parse(JSON.stringify(v));
const evil = '<img src=x onerror=alert(1)>';

const fn = () => {};
const qa = (over = {}) => ({ id: 'qa', icon: 'forum', label: '質問と回答', width: { min: 320, def: 420, max: 900 }, mount: fn, show: fn, hide: fn, resize: fn, select: fn, ...over });
const emu = (over = {}) => ({
  id: 'emulator', icon: 'smartphone', label: 'エミュレータ', multi: true, widths: { tabs: { min: 280, def: 360, max: 600 }, split: { min: 560, def: 700, max: 1000 } },
  mount: fn, show: fn, hide: fn, resize: fn, select: fn, ...over,
});

test('the order is fixed and 「質問と回答」 is the first of it, 「エミュレータ」 the second, 「レポート」 the third, the viewer the fourth', () => {
  assert.strictEqual(S.SIDE_ORDER[0], 'qa');
  assert.strictEqual(S.SIDE_ORDER[1], 'emulator');
  assert.strictEqual(S.SIDE_ORDER[2], 'reports');
  assert.strictEqual(S.SIDE_ORDER[3], 'markdown');
  assert.strictEqual(S.SIDE_ORDER[4], 'pins');
  assert.ok(S.SIDE_ORDER.length <= 9, 'a panel has a digit for its key');
  assert.strictEqual(new Set(S.SIDE_ORDER).size, S.SIDE_ORDER.length);
});

test('a registration needs a known id, a name, an icon, the five calls and a valid range', () => {
  assert.strictEqual(S.sideRegistrationProblem(qa()), null);
  assert.ok(S.sideRegistrationProblem(null));
  assert.match(S.sideRegistrationProblem(qa({ id: 'nope' })), /unknown id/);
  assert.match(S.sideRegistrationProblem(qa({ label: ' ' })), /label/);
  assert.match(S.sideRegistrationProblem(qa({ icon: '' })), /icon/);
  assert.strictEqual(S.sideRegistrationProblem(qa({ optional: true })), null);
  assert.match(S.sideRegistrationProblem(qa({ optional: 'yes' })), /optional/);
  for (const call of ['mount', 'show', 'hide', 'resize', 'select']) assert.match(S.sideRegistrationProblem(qa({ [call]: undefined })), new RegExp(call));
  for (const width of [undefined, { min: 500, def: 400, max: 900 }, { min: 320, def: 420, max: 400 }, { min: 0, def: 420, max: 900 }, { min: 'a', def: 420, max: 900 }, { min: NaN, def: 1, max: 2 }]) {
    assert.ok(S.sideRegistrationProblem(qa({ width })), JSON.stringify(width));
  }
});

test('a panel with several of a kind declares both layouts, each a valid range', () => {
  assert.strictEqual(S.sideRegistrationProblem(emu()), null);
  assert.match(S.sideRegistrationProblem(emu({ widths: { tabs: { min: 280, def: 360, max: 600 } } })), /each layout/);
  assert.match(S.sideRegistrationProblem(emu({ widths: undefined })), /each layout/);
  // `width` alone does not do for a panel that says it is multi.
  assert.match(S.sideRegistrationProblem(emu({ widths: undefined, width: { min: 1, def: 2, max: 3 } })), /each layout/);
});

test('the registrations are put in the strip\'s order, and a malformed or repeated one is left out', () => {
  const a = qa();
  const dup = qa({ label: 'again' });
  assert.deepStrictEqual(plain(S.sideOrdered([qa({ id: 'x' }), a, dup, qa({ mount: null })]).map(r => r.label)), ['質問と回答']);
  assert.deepStrictEqual(plain(S.sideOrdered(undefined)), []);
});

test('the strip\'s order is that of the fixed list, whichever registered first', () => {
  const c = vm.createContext({});
  vm.runInContext(read('util.js'), c);
  vm.runInContext(read('side-tools.js').replace("const SIDE_ORDER = ['qa', 'emulator', 'reports', 'markdown', 'pins', 'phone'];", "const SIDE_ORDER = ['qa', 'emulator', 'reports', 'markdown', 'term', 'emu'];"), c);
  const regs = ['emu', 'qa', 'term'].map(id => ({ ...qa(), id, label: id }));
  assert.deepStrictEqual(plain(vm.runInContext('sideOrdered', c)(regs).map(r => r.id)), ['qa', 'term', 'emu']);
  // The digit is the place in the fixed order, not in the buttons there are: `term` is 5th and `emu` 6th, whichever are registered.
  assert.strictEqual(vm.runInContext('sideIdAt', c)(vm.runInContext('sideOrdered', c)(regs), 6), 'emu');
  assert.strictEqual(vm.runInContext('sideIdAt', c)(vm.runInContext('sideOrdered', c)(regs), 5), 'term');
  assert.strictEqual(vm.runInContext('sideIdAt', c)(vm.runInContext('sideOrdered', c)(regs), 2), null);
});

test('the layout is the second only for a panel that has two and says so', () => {
  assert.strictEqual(S.sideLayout(qa({ layout: 'split' })), 'tabs');
  assert.strictEqual(S.sideLayout(emu()), 'tabs');
  assert.strictEqual(S.sideLayout(emu({ layout: 'split' })), 'split');
  assert.strictEqual(S.sideLayout(emu({ layout: 'what' })), 'tabs');
  assert.strictEqual(S.sideBounds(emu({ layout: 'split' })).def, 700);
  assert.strictEqual(S.sideBounds(emu(), 'split').min, 560);
  assert.strictEqual(S.sideBounds(emu(), 'bogus').def, 360);
  assert.strictEqual(S.sideBounds(qa()).def, 420);
});

test('the width stays within its range and within the room the window leaves, whatever was stored', () => {
  const b = qa().width;
  assert.strictEqual(S.sideClampWidth(b, 500), 500);
  assert.strictEqual(S.sideClampWidth(b, 10), 320);
  assert.strictEqual(S.sideClampWidth(b, 99999), 900);
  assert.strictEqual(S.sideClampWidth(b, 'abc'), 420);
  assert.strictEqual(S.sideClampWidth(b, undefined), 420);
  assert.strictEqual(S.sideClampWidth(b, null), 420);
  assert.strictEqual(S.sideClampWidth(b, 700, 600), 600);
  // The room is never less than the least width.
  assert.strictEqual(S.sideClampWidth(b, 700, 100), 320);
  assert.strictEqual(S.sideMaxWidth(b, 1400), 900);
  assert.strictEqual(S.sideMaxWidth(b, 1000), 760);
  assert.strictEqual(S.sideMaxWidth(b, 560), 320);
  assert.strictEqual(S.sideMaxWidth(b, 300), 320);
  assert.strictEqual(S.sideMaxWidth(b, 0), 320);
  assert.strictEqual(S.sideMaxWidth(b, undefined), 320);
});

test('a panel is laid over the terminal where the work area cannot leave the terminal its room beside the least width', () => {
  const b = qa().width;
  assert.strictEqual(S.sideOverlays(b, 560), false);
  assert.strictEqual(S.sideOverlays(b, 559), true);
  assert.strictEqual(S.sideOverlays(b, 1200), false);
  // A view that is not on screen has no width, which is not "too narrow".
  assert.strictEqual(S.sideOverlays(b, 0), false);
  assert.strictEqual(S.sideOverlays(b, undefined), false);
  // The same work area is room enough for a panel with a smaller least width and not for one with a larger.
  assert.strictEqual(S.sideOverlays({ min: 280, def: 360, max: 600 }, 540), false);
  assert.strictEqual(S.sideOverlays({ min: 560, def: 700, max: 1000 }, 700), true);
});

test('the width a panel has on screen: pushing, it keeps the terminal\'s room; laid over, it keeps within the work area', () => {
  const b = qa().width;
  assert.strictEqual(S.sideEffectiveWidth(b, 420, 1400), 420);
  assert.strictEqual(S.sideEffectiveWidth(b, 900, 800), 560);
  assert.strictEqual(S.sideEffectiveWidth(b, 420, 500), 420);
  assert.strictEqual(S.sideEffectiveWidth(b, 420, 400), 400);
  assert.strictEqual(S.sideEffectiveWidth(b, 420, 300), 300);
  assert.strictEqual(S.sideDragMax(b, 1400), 900);
  assert.strictEqual(S.sideDragMax(b, 500), 500);
  // Laid over, the drag never goes past the panel's own widest.
  assert.strictEqual(S.sideDragMax({ min: 300, def: 300, max: 400 }, 520), 400);
});

test('widening is offered only where it would make the panel wider', () => {
  assert.strictEqual(S.sideWideUseful(1200, 420), true);
  // 600px area: the terminal keeps 360, so a panel of 360 would shrink to 240: no.
  assert.strictEqual(S.sideWideUseful(600, 360), false);
  assert.strictEqual(S.sideWideUseful(780, 420), false);
  assert.strictEqual(S.sideWideUseful(781, 420), false);
  assert.strictEqual(S.sideWideUseful(790, 420), true);
  assert.strictEqual(S.sideWideUseful(0, 0), false);
});

test('a saved width is made to fit the panel\'s range, one for a panel and one for each layout of a panel with two', () => {
  assert.strictEqual(S.sideCleanWidthOf(qa(), 5000), 900);
  assert.strictEqual(S.sideCleanWidthOf(qa(), 'x'), 420);
  assert.deepStrictEqual(plain(S.sideCleanWidthOf(emu(), { tabs: 100, split: 5000 })), { tabs: 280, split: 1000 });
  assert.deepStrictEqual(plain(S.sideCleanWidthOf(emu(), undefined)), { tabs: 360, split: 700 });
  assert.deepStrictEqual(plain(S.sideCleanWidthOf(emu(), 450)), { tabs: 360, split: 700 });
});

test('the width of a panel is read per panel, and per layout for a panel with two', () => {
  assert.strictEqual(S.sideWidthOf(qa(), { qa: 500 }), 500);
  assert.strictEqual(S.sideWidthOf(qa(), { qa: 1 }), 320);
  assert.strictEqual(S.sideWidthOf(qa(), {}), 420);
  assert.strictEqual(S.sideWidthOf(qa(), null), 420);
  assert.strictEqual(S.sideWidthOf(qa(), { other: 800 }), 420);
  const saved = { emulator: { tabs: 400, split: 800 } };
  assert.strictEqual(S.sideWidthOf(emu(), saved), 400);
  assert.strictEqual(S.sideWidthOf(emu({ layout: 'split' }), saved), 800);
  assert.strictEqual(S.sideWidthOf(emu(), saved, 'split'), 800);
  // A width saved for the other layout is not this layout's.
  assert.strictEqual(S.sideWidthOf(emu({ layout: 'split' }), { emulator: { tabs: 400 } }), 700);
});

test('setting a width keeps the others, clamps it, and does not change what it was given', () => {
  const saved = Object.freeze({ other: 123 });
  assert.deepStrictEqual(plain(S.sideWithWidth(saved, qa(), 600)), { other: 123, qa: 600 });
  assert.deepStrictEqual(plain(S.sideWithWidth(saved, qa(), 5)), { other: 123, qa: 320 });
  assert.deepStrictEqual(plain(S.sideWithWidth(undefined, qa(), 600)), { qa: 600 });
  assert.deepStrictEqual(plain(S.sideWithWidth([], qa(), 600)), { qa: 600 });
  const two = S.sideWithWidth({ emulator: { tabs: 400, split: 800 } }, emu({ layout: 'split' }), 5000);
  assert.deepStrictEqual(plain(two), { emulator: { tabs: 400, split: 1000 } });
  assert.deepStrictEqual(plain(S.sideWithWidth({ emulator: 'junk' }, emu(), 300)), { emulator: { tabs: 300 } });
});

test('what a panel is told is selected has no blanks, and may have no task', () => {
  assert.deepStrictEqual(plain(S.sideSel({ board: 'b', slug: 's', task: 't', session: 'x' })), { board: 'b', slug: 's', task: 't', session: 'x' });
  assert.deepStrictEqual(plain(S.sideSel({ board: 'b', session: 'x' })), { board: 'b', slug: '', task: null, session: 'x' });
  assert.deepStrictEqual(plain(S.sideSel({ board: ' ', task: '', session: 4 })), { board: null, slug: '', task: null, session: null });
  assert.deepStrictEqual(plain(S.sideSel()), { board: null, slug: '', task: null, session: null });
  assert.deepStrictEqual(plain(S.sideSel(null)), { board: null, slug: '', task: null, session: null });
});

test('a shortcut digit names the panel at that place in the fixed order, and no digit past the order or of a panel that is not there names one', () => {
  const regs = [{ id: 'qa' }, { id: 'emulator' }];
  assert.strictEqual(S.sideIdAt(regs, 1), 'qa');
  assert.strictEqual(S.sideIdAt(regs, 2), 'emulator');
  // `reports` is the third of the order, and is not registered.
  assert.strictEqual(S.sideIdAt(regs, 3), null);
  assert.strictEqual(S.sideIdAt(regs, 0), null);
  assert.strictEqual(S.sideIdAt(regs, -1), null);
  assert.strictEqual(S.sideIdAt(regs, 1.5), null);
  assert.strictEqual(S.sideIdAt(regs, 99), null);
  assert.strictEqual(S.sideIdAt([], 1), null);
  assert.deepStrictEqual(['qa', 'emulator', 'reports', 'markdown', 'nope'].map(S.sideDigit), [1, 2, 3, 4, 0]);
});

test('the keys are named on macOS only', () => {
  assert.strictEqual(S.sideKeyText(1, true), '⌥⌘1');
  assert.strictEqual(S.sideKeyText(9, true), '⌥⌘9');
  assert.strictEqual(S.sideKeyText(1, false), '');
  assert.strictEqual(S.sideKeyText(10, true), '');
  assert.strictEqual(S.sideKeyAria(2, true), 'Alt+Meta+2');
  assert.strictEqual(S.sideKeyAria(2, false), '');
});

test('the count is nothing for none, and 99+ for a long one', () => {
  for (const n of [0, -3, undefined, null, 'x', NaN]) assert.strictEqual(S.sideBadgeText(n), '', String(n));
  assert.strictEqual(S.sideBadgeText(3), '3');
  assert.strictEqual(S.sideBadgeText(3.9), '3');
  assert.strictEqual(S.sideBadgeText(99), '99');
  assert.strictEqual(S.sideBadgeText(100), '99+');
  assert.strictEqual(S.sideButtonLabel(qa(), 0), '質問と回答');
  assert.strictEqual(S.sideButtonLabel(qa(), 4), '質問と回答（4）');
  assert.strictEqual(S.sideButtonTitle(qa(), 1, true), '質問と回答（⌥⌘1）');
  assert.strictEqual(S.sideButtonTitle(qa(), 1, false), '質問と回答');
});

test('the strip has a button for each panel, its key in the tooltip and aria-keyshortcuts, its state and its count', () => {
  const html = S.sideStripHtml([qa()], { openId: 'qa', badges: new Map([['qa', 3]]), mac: true });
  assert.ok(html.startsWith('<button type="button" class="side-btn"'));
  assert.ok(html.includes('data-side-btn="qa"') && html.includes('aria-controls="side-host-qa"') && html.includes('aria-expanded="true"'));
  assert.ok(html.includes('title="質問と回答（⌥⌘1）"') && html.includes('aria-keyshortcuts="Alt+Meta+1"'));
  assert.ok(html.includes('aria-label="質問と回答（3）"') && html.includes('>forum<') && html.includes('>3</span>'));
  assert.ok(!/side-badge" aria-hidden="true" hidden>/.test(html));
  const closed = S.sideStripHtml([qa()]);
  assert.ok(closed.includes('aria-expanded="false"') && !closed.includes('aria-keyshortcuts') && !closed.includes('⌥⌘'));
  // With no count there is no number, and the badge is there (hidden) for the page to fill in.
  assert.ok(/side-badge" aria-hidden="true" hidden><\/span>/.test(closed));
  assert.strictEqual(S.sideStripHtml([]), '');
});

test('the strip escapes what a registration says', () => {
  const html = S.sideStripHtml([qa({ label: evil, icon: evil })], { mac: true });
  assert.ok(!html.includes('<img'));
  assert.ok(html.includes('&lt;img'));
});

test('the numbers the stylesheet uses come from here, once', () => {
  assert.deepStrictEqual(plain(S.sideCssVars()), { '--side-strip-w': '40px', '--side-rest': '240px', '--side-wide-rest': '360px' });
  const css = read('side-tools.css') + read('qa-side.css');
  for (const n of ['240px', '360px']) assert.ok(!css.includes(`- ${n}`), `${n} is written in the stylesheet`);
  for (const n of ['320px', '420px', '900px']) assert.ok(!css.includes(n), `${n} is written in the stylesheet`);
  assert.ok(css.includes('var(--side-rest)') && css.includes('var(--side-wide-rest)') && css.includes('var(--side-strip-w)'));
});

/* The saved panel and widths live in core.js, which has the page's side effects: only its block is cut out and run. */
const core = read('core.js');
const cut = re => { const m = core.match(re); assert.ok(m, `not found: ${re}`); return m[0]; };
const prefsOf = saved => {
  const c = vm.createContext({});
  vm.runInContext(`const prefs = ${JSON.stringify(saved)};\n${cut(/^prefs\.sidePanel = [\s\S]*?^delete prefs\.qaSideWidth;\n/m)}\nthis.out = prefs;`, c);
  return plain(c.out);
};

test('the saved panel is a string, and the widths are numbers by panel id, whatever the browser held', () => {
  assert.strictEqual(prefsOf({ sidePanel: ' qa ' }).sidePanel, 'qa');
  for (const v of [undefined, null, 3, true, {}]) assert.strictEqual(prefsOf({ sidePanel: v }).sidePanel, '', String(v));
  assert.deepStrictEqual(prefsOf({ sidePanelWidths: { qa: 500, bad: 'x', nan: null, two: { tabs: 300, split: 'x' }, none: { a: 'x' } } }).sidePanelWidths, { qa: 500, two: { tabs: 300 } });
  for (const v of [undefined, null, 5, 'x', [1, 2]]) assert.deepStrictEqual(prefsOf({ sidePanelWidths: v }).sidePanelWidths, {}, String(v));
  // An object that is no layout map, and keys that are no layout, do not get through; nor does a key that would change the prototype.
  assert.deepStrictEqual(prefsOf({ sidePanelWidths: { qa: { toString: 400 }, two: { tabs: 300, toString: 5 } } }).sidePanelWidths, { two: { tabs: 300 } });
  const p = prefsOf(JSON.parse('{"sidePanelWidths":{"__proto__":{"tabs":3},"qa":410}}'));
  assert.deepStrictEqual(p.sidePanelWidths, { qa: 410 });
});

test('the width the answered-questions sidebar had before the strip is its width now, once, and an older one does not win over a newer', () => {
  const p = prefsOf({ qaSideWidth: 555 });
  assert.deepStrictEqual(p.sidePanelWidths, { qa: 555 });
  assert.ok(!('qaSideWidth' in p));
  assert.deepStrictEqual(prefsOf({ qaSideWidth: 555, sidePanelWidths: { qa: 480 } }).sidePanelWidths, { qa: 480 });
  for (const v of [0, null, 'x', '555', undefined, -4, [555], { toString: 500 }, { valueOf: 500 }, true]) assert.deepStrictEqual(prefsOf({ qaSideWidth: v }).sidePanelWidths, {}, JSON.stringify(v));
});

/* The page's half reads the page: what it must keep is checked on the source. */
test('whenever the strip goes away it tells the open panel, in every case the plan names', () => {
  const v = read('side-tools-view.js');
  const on = v.match(/^const sideToolsOn = .*$/m)[0];
  for (const piece of ["view === 'work'", "nav.list !== 'review'", '!boardSideOn()', '!matchMedia(SIDE_NARROW).matches']) assert.ok(on.includes(piece), piece);
  assert.match(v, /matchMedia\(SIDE_NARROW\)\.addEventListener\('change', \(\) => sideToolsSync\(\)\)/);
  assert.match(v, /addEventListener\('pagehide', \(\) => sideToolsShut\(\)\)/);
  assert.match(v, /if \(!on\) return sideToolsShut\(\);/);
  // The panel is told hide in one place, whatever the reason.
  assert.strictEqual(v.split('reg?.hide()').length - 1, 1);
  // The callers do not guess whether the strip has loaded.
  for (const f of ['my-work.js', 'my-work-rows.js', 'my-work-row-html.js', 'work-term-head.js', 'work-term-draw.js', 'task-view.js']) assert.ok(!/typeof (qaSide|sideTools)/.test(read(f)), f);
});

test('the strip adds no Escape meaning of its own: on its handle it only passes the key to the panel', () => {
  const code = read('side-tools-view.js').replace(/\/\*[\s\S]*?\*\//g, '');
  assert.strictEqual(code.split('Escape').length - 1, 2);
  assert.ok(code.includes("host.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape'"));
});

test('a saved width that is not a plain number is the default, and cannot run code', () => {
  const evil = { toString: 400, valueOf: 400 };
  const b = qa().width;
  assert.strictEqual(S.sideClampWidth(b, evil), 420);
  assert.strictEqual(S.sideClampWidth(b, '500'), 420);
  assert.strictEqual(S.sideClampWidth(b, 700, evil), 700);
  assert.strictEqual(S.sideWidthOf(qa(), { qa: evil }), 420);
  assert.deepStrictEqual(plain(S.sideCleanWidthOf(emu(), evil)), { tabs: 360, split: 700 });
});

test('the animations of the width are the ones the sidebar had', () => {
  const v = read('side-tools-view.js');
  assert.ok(v.includes("const SIDE_OPEN = { duration: 300, easing: 'cubic-bezier(.05, .7, .1, 1)' };"));
  assert.ok(v.includes("const SIDE_CLOSE = { duration: 200, easing: 'cubic-bezier(.3, 0, .8, .15)' };"));
});

test('a panel that is absent has no button, and its digit does nothing; the digits of the others never move', () => {
  const regs = [qa(), emu(), qa({ id: 'reports', label: 'レポート', icon: 'description' }), qa({ id: 'markdown', label: 'Markdown', icon: 'article', optional: true })];
  const absent = new Set(['markdown']);
  assert.deepStrictEqual(plain(S.sidePresent(regs, absent).map(r => r.id)), ['qa', 'emulator', 'reports']);
  assert.strictEqual(S.sideIdAt(regs, 4, absent), null);
  assert.strictEqual(S.sideIdAt(regs, 4), 'markdown');
  assert.strictEqual(S.sideIdAt(regs, 3, absent), 'reports');
  const html = S.sideStripHtml(regs, { mac: true, absent });
  assert.ok(!html.includes('data-side-btn="markdown"'));
  assert.strictEqual(html.split('<button').length - 1, 3);
  const withIt = S.sideStripHtml(regs, { mac: true });
  assert.ok(withIt.includes('data-side-btn="markdown"'));
  // The shown key of Markdown is 4, and of the others as ever.
  assert.ok(withIt.includes('Alt+Meta+4'));
  for (const n of [1, 2, 3]) assert.ok(html.includes(`Alt+Meta+${n}`), String(n));
  assert.ok(!html.includes('Alt+Meta+4'));
  // An absent panel in the middle leaves no gap to close: the ones after it keep their digits.
  const mid = new Set(['emulator']);
  assert.strictEqual(S.sideIdAt(regs, 2, mid), null);
  assert.strictEqual(S.sideIdAt(regs, 3, mid), 'reports');
  const midHtml = S.sideStripHtml(regs, { mac: true, absent: mid });
  assert.ok(midHtml.includes('Alt+Meta+3') && !midHtml.includes('Alt+Meta+2'));
  assert.ok(midHtml.includes('⌥⌘3'));
});
