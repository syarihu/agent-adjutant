/* Bottom sheets on phone-width windows (src/ui/sheet.js, sheet.css) and the dialog stack's part in them, run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const readUi = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');

function makeEl(over = {}) {
  const listeners = [];
  const classes = new Set(over.classes || []);
  const props = new Map();
  const el = {
    open: true, offsetHeight: 400, scrollTop: 0, scrollHeight: 100, clientHeight: 100, parentElement: null, overflowY: 'visible',
    style: { transform: '', setProperty: (k, v) => props.set(k, v), removeProperty: k => props.delete(k) },
    props,
    classList: {
      add: c => classes.add(c), remove: c => classes.delete(c), contains: c => classes.has(c),
      toggle: (c, on) => { if (on) classes.add(c); else classes.delete(c); },
    },
    closest: () => null,
    contains: () => true,
    removeEventListener: (type, fn) => { const i = listeners.findIndex(l => l.type === type && l.fn === fn); if (i >= 0) listeners.splice(i, 1); },
    getBoundingClientRect: () => ({ left: 0, right: 390, top: 400, bottom: 800 }),
    addEventListener: (type, fn, opts) => listeners.push({ type, fn, capture: opts === true }),
    fire(type, e = {}) {
      const ev = { type, target: el, prevented: false, stopped: false, preventDefault() { this.prevented = true; }, stopPropagation() { this.stopped = true; }, ...e };
      for (const capture of [true, false]) for (const l of listeners) if (l.type === type && l.capture === capture && !(ev.stopped && !capture)) l.fn(ev);
      return ev;
    },
    ...over,
  };
  return el;
}

function setup({ narrow = true, shell = '', reduced = false, scale = 1, side } = {}) {
  const env = { now: 1000, narrow, selection: false };
  const win = {};
  const ctx = vm.createContext({
    document: { documentElement: { dataset: shell ? { shell } : {} }, activeElement: null },
    isNarrowViewport: () => env.narrow,
    matchMedia: () => ({ matches: reduced }),
    performance: { now: () => env.now },
    getComputedStyle: el => ({ overflowY: el.overflowY }),
    getSelection: () => ({ isCollapsed: !env.selection }),
    window: { visualViewport: { scale }, addEventListener: (t, fn) => { win[t] = fn; } },
    setTimeout, clearTimeout,
  });
  vm.runInContext(readUi('motion.js'), ctx);
  vm.runInContext(readUi('sheet.js'), ctx);
  const dlg = makeEl({ classes: ['sheet-dialog'] });
  let closes = 0;
  ctx.sheetAttachDialog(dlg, () => { closes++; dlg.open = false; }, side);
  const inside = (over = {}) => makeEl({ parentElement: dlg, ...over });
  const touch = (type, target, x, y, count = 1, over = {}) => {
    env.now += 30;
    return dlg.fire(type, { target, touches: Array.from({ length: count }, () => ({ clientX: x, clientY: y })), ...over });
  };
  /* A slow pull from `target`, let go at `dy`. */
  const pull = (target, dy, { dx = 0, up = true, over } = {}) => {
    touch('touchstart', target, 100, 500);
    for (let i = 1; i <= 10; i++) touch('touchmove', target, 100 + dx * i / 10, 500 + dy * i / 10, 1, over);
    if (up) { env.now += 200; touch('touchend', target, 0, 0, 0); }
  };
  return { ctx, env, dlg, inside, touch, pull, resize: () => win.resize(), closes: () => closes, dragging: () => dlg.classList.contains('is-dragging') };
}

test('a pull past the threshold closes, a short one springs back, and neither leaves its place behind', () => {
  const t = setup();
  t.pull(t.inside(), 60, { up: false });
  assert.ok(t.dragging());
  assert.strictEqual(t.dlg.style.transform, 'translate3d(0, 60.0px, 0)');
  assert.strictEqual(t.dlg.props.get('--sheet-dim'), '0.850');
  t.env.now += 200;
  t.touch('touchend', null, 0, 0, 0);
  assert.strictEqual(t.closes(), 0);
  assert.ok(!t.dragging() && t.dlg.style.transform === '' && !t.dlg.props.size);
  t.pull(t.inside(), 200);
  assert.strictEqual(t.closes(), 1);
  assert.ok(!t.dragging() && t.dlg.style.transform === '');
});

test('the content scrolls unless it is at its top; the heading drags all the same', () => {
  const t = setup();
  const body = t.inside({ overflowY: 'auto', scrollHeight: 900, scrollTop: 40 });
  const text = makeEl({ parentElement: body });
  t.pull(text, 200);
  assert.strictEqual(t.closes(), 0, 'scrolled');
  body.scrollTop = 0;
  t.pull(text, -200, { up: false });
  assert.ok(!t.dragging(), 'up is a scroll');
  t.pull(text, 200);
  assert.strictEqual(t.closes(), 1, 'from the top');
});

test('a field, a selection, a sideways swipe, two fingers, a zoomed page and a scroll under way do not drag', () => {
  const t = setup();
  t.pull(t.inside({ closest: sel => (sel.includes('textarea') ? {} : null) }), 200);
  t.pull(t.inside(), 60, { dx: 200 });
  t.pull(t.inside(), 200, { over: { cancelable: false } });
  t.env.selection = true;
  t.pull(t.inside(), 200);
  assert.strictEqual(t.closes(), 0);
  t.pull(t.inside(), 60, { up: false });
  assert.ok(!t.dragging());
  t.env.selection = false;
  t.pull(t.inside(), 200, { up: false });
  t.touch('touchstart', t.inside(), 100, 700, 2);
  assert.ok(!t.dragging(), 'a second finger ends the drag');
  t.touch('touchend', null, 0, 0, 0);
  assert.strictEqual(t.closes(), 0);
  const zoomed = setup({ scale: 1.5 });
  zoomed.pull(zoomed.inside(), 200);
  assert.strictEqual(zoomed.closes(), 0);
  // The handle and the heading are no text: a selection elsewhere does not hold them.
  t.env.selection = true;
  t.pull(t.inside({ closest: sel => (sel.includes('.sheet-handle') ? {} : null) }), 200);
  assert.strictEqual(t.closes(), 1);
});

const sideLog = (takes = true) => {
  const log = [];
  return { log, takes: () => takes, onMove: dx => log.push(dx), onEnd: step => log.push(`end ${step}`), onDrop: () => log.push('drop') };
};

test('a touch is the sheet\'s drag or the swipe sideways, from where it starts to move until it is let go', () => {
  const side = sideLog();
  const t = setup({ side });
  t.pull(t.inside(), 60, { dx: -200 });
  assert.strictEqual(side.log.at(-1), 'end 1');
  assert.ok(!t.closes() && t.dlg.style.transform === '');
  t.pull(t.inside(), 20, { dx: 200 });
  assert.strictEqual(side.log.at(-1), 'end -1');
  t.pull(t.inside(), 0, { dx: -60 });
  assert.strictEqual(side.log.at(-1), 'end 0', 'short');
  // Starts down, then goes sideways; and the other way round.
  side.log.length = 0;
  t.touch('touchstart', t.inside(), 100, 500);
  for (const [x, y] of [[100, 520], [0, 530], [-100, 530]]) t.touch('touchmove', t.inside(), x, y);
  assert.ok(t.dragging() && !side.log.length);
  t.touch('touchstart', t.inside(), 100, 500);
  for (const [x, y] of [[80, 500], [80, 700]]) t.touch('touchmove', t.inside(), x, y);
  assert.ok(!t.dragging() && side.log.length === 2);
  t.touch('touchstart', t.inside(), 100, 700, 2);
  assert.strictEqual(side.log.at(-1), 'end 0', 'a second finger');
});

test('a swipe is not taken from a selection, a scroll under way or where `takes` says no, and a close drops it', () => {
  const side = sideLog();
  const t = setup({ side });
  t.pull(t.inside(), 0, { dx: -200, over: { cancelable: false } });
  t.env.selection = true;
  t.pull(t.inside(), 0, { dx: -200 });
  const not = sideLog(false), u = setup({ side: not });
  u.pull(u.inside(), 0, { dx: -200 });
  const calm = sideLog(), r = setup({ side: calm, reduced: true });
  r.pull(r.inside(), 0, { dx: -200 });
  assert.deepStrictEqual([side.log, not.log, calm.log], [[], [], []]);
  t.env.selection = false;
  t.pull(t.inside(), 0, { dx: -100, up: false });
  t.dlg.open = false;
  t.dlg.fire('close');
  assert.strictEqual(side.log.at(-1), 'drop');
});

test('from a select, which does not move the sheet, `takes` alone decides on the swipe', () => {
  const side = sideLog();
  const t = setup({ side });
  const select = t.inside({ closest: sel => (sel.includes('select') ? {} : null) });
  t.pull(select, 200);
  assert.ok(!t.closes() && !side.log.length);
  t.pull(select, 0, { dx: -200 });
  assert.strictEqual(side.log.at(-1), 'end 1');
});

test('nothing drags in a wide window, in the app, with reduced motion, or when the dialog is not a sheet', () => {
  for (const opts of [{ narrow: false }, { shell: 'app' }, { reduced: true }]) {
    const t = setup(opts);
    t.pull(t.inside(), 200);
    assert.strictEqual(t.closes(), 0, JSON.stringify(opts));
  }
  const t = setup();
  t.dlg.classList.remove('sheet-dialog');
  t.pull(t.inside(), 200);
  t.dlg.fire('pointerdown', { clientX: 100, clientY: 50 });
  t.dlg.fire('click', { clientX: 100, clientY: 50 });
  assert.strictEqual(t.closes(), 0);
});

test('a window that widens, or a dialog that closes, under the finger leaves the dialog clean', () => {
  const wide = setup();
  wide.pull(wide.inside(), 60, { up: false });
  wide.env.narrow = false;
  wide.resize();
  assert.ok(!wide.dragging() && wide.dlg.style.transform === '');
  const gone = setup();
  gone.pull(gone.inside(), 60, { up: false });
  gone.dlg.open = false;
  gone.dlg.fire('close');
  assert.ok(!gone.dragging() && gone.dlg.style.transform === '');
});

test('a redraw that takes away what the finger is on does not leave the sheet half down', () => {
  const t = setup();
  const line = t.inside();
  t.pull(line, 60, { up: false });
  t.dlg.contains = el => el !== line;
  const on = (type, y, n) => { t.env.now += 30; line.fire(type, { target: line, touches: Array.from({ length: n }, () => ({ clientX: 100, clientY: y })) }); };
  on('touchmove', 620, 1);
  assert.strictEqual(t.dlg.style.transform, 'translate3d(0, 120.0px, 0)');
  on('touchmove', 720, 1);
  on('touchend', 0, 0);
  assert.strictEqual(t.closes(), 1);
  assert.ok(!t.dragging());
});

test('a tap outside closes only when pressed and let go there, with the sheet at rest', () => {
  const t = setup();
  const out = { clientX: 100, clientY: 50 }, within = { clientX: 100, clientY: 500 };
  const tap = (down, up) => { t.dlg.fire('pointerdown', down); t.dlg.fire('click', up); };
  tap(within, out);
  tap(out, within);
  tap({ ...out, target: t.inside() }, out);
  t.dlg.getAnimations = () => [{ transitionProperty: 'transform' }];
  tap(out, out);
  assert.strictEqual(t.closes(), 0);
  t.dlg.getAnimations = () => [];
  tap(out, out);
  assert.strictEqual(t.closes(), 1);
});

test('the click a drag leaves behind presses nothing, and the next one counts', () => {
  const t = setup();
  const button = t.inside();
  t.pull(button, 40);
  assert.ok(t.dlg.fire('click', { target: button }).stopped);
  assert.ok(!t.dlg.fire('click', { target: button }).stopped);
});

test('the dialog stack: a layer says whether the dialog is a sheet, and is told it goes while what it drew is there', () => {
  const src = readUi('dialog-stack.js');
  const inOrder = (text, first, second, why) => {
    for (const call of [first, second]) assert.ok(text.includes(call), `not found: ${call}`);
    assert.ok(text.indexOf(first) < text.indexOf(second), why);
  };
  const push = src.slice(src.indexOf('  function push(layer)'));
  inOrder(push, 'applySheet()', 'showModal()', 'a sheet before it opens, or its way in would not play');
  const pop = src.slice(src.indexOf('  function pop()'), src.indexOf('  /* The saved width'));
  inOrder(pop, 'layer.onClose?.(layer)', '.remove()', 'the draft is read from the layer');
  assert.match(readUi('request-dialog.js'), /key: 'request'[^\n]*sheet: true/);
});

test('sheet.css is for phone-width browsers only, and the page marks its dialogs', () => {
  const css = readUi('sheet.css').replace(/\/\*[\s\S]*?\*\//g, '');
  assert.match(css, /\.sheet-dialog \{\s*flex-direction: column;/, 'the way out keeps the column that the dialogs set only while open');
  for (const at of css.match(/^@media[^{]*/gm)) assert.match(at, /max-width: 720px/);
  for (const line of css.split('\n').filter(l => /sheet-dialog/.test(l))) assert.match(line, /^\s*:root:not\(\[data-shell="app"\]\)/, line);
  assert.doesNotMatch(css, /^[^@\s}]/m, 'no rule outside a media query');
  const html = readUi('page-body.html');
  assert.match(html, /id="settings-dialog" class="sheet-dialog"[^>]*>\s*<div class="sheet-handle" aria-hidden="true">/);
  assert.match(html, /id="question-dialog" class="qd"><div class="sheet-handle" aria-hidden="true">/);
  assert.match(readUi('motion.js'), /NARROW_SLIDE_MS = 280;/);
  assert.match(readUi('shell.css'), /--sheet-dur: 280ms;/);
});
