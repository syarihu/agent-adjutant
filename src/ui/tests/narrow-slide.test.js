/* Phone-width list/detail slide transitions (src/ui/motion.js, src/ui/shell.css, src/ui/core.js, src/ui/terminal.js).
   Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const uiDir = path.join(__dirname, '..');
const readUi = name => fs.readFileSync(path.join(uiDir, name), 'utf8');

function makeElement(id) {
  const attrs = new Map();
  const listeners = new Map();
  const styleProps = new Map();
  const style = {
    transform: '',
    setProperty: (k, v) => styleProps.set(k, v),
    removeProperty: k => styleProps.delete(k),
    getPropertyValue: k => styleProps.get(k) || '',
  };
  const el = {
    id,
    offsetWidth: 0,
    style,
    _attrs: attrs,
    _listeners: listeners,
    setAttribute: (k, v) => attrs.set(k, String(v)),
    removeAttribute: k => attrs.delete(k),
    hasAttribute: k => attrs.has(k),
    getAttribute: k => attrs.get(k) ?? null,
    closest: sel => (sel === '[inert]' && attrs.has('inert') ? el : null),
    addEventListener: (type, fn) => {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener: (type, fn) => {
      listeners.get(type)?.delete(fn);
    },
    dispatchTransitionEnd: (propertyName = 'transform') => {
      for (const fn of [...(listeners.get('transitionend') || [])]) {
        fn({ target: el, propertyName });
      }
    },
  };
  return el;
}

function makeWorld({ reducedMotion = false, shell = null, withWorkTerm = true } = {}) {
  const classes = new Set();
  const sideList = makeElement('side-list');
  const appMain = makeElement('app-main');
  const host = makeElement('wk-term-host');
  host.closest = sel => (sel === '[inert]' && (host.hasAttribute('inert') || appMain.hasAttribute('inert')) ? appMain : null);
  const timers = [];
  let nextTimerId = 1;
  let fitCount = 0;
  let renderWorkTermCalls = 0;

  const body = {
    classList: {
      add: (...cs) => cs.forEach(c => classes.add(c)),
      remove: (...cs) => cs.forEach(c => classes.delete(c)),
      contains: c => classes.has(c),
      toggle: (c, force) => {
        const on = force === undefined ? !classes.has(c) : !!force;
        if (on) classes.add(c);
        else classes.delete(c);
        return on;
      },
    },
  };

  const doc = {
    documentElement: { dataset: shell ? { shell } : {} },
    body,
    getElementById: id => (id === 'side-list' ? sideList : id === 'app-main' ? appMain : id === 'wk-term-host' ? host : null),
  };

  const ctx = vm.createContext({
    document: doc,
    nav: { task: 't-1', view: 'work', list: 'task' },
    renderWorkTerm: () => { renderWorkTermCalls++; },
    matchMedia: q => ({ matches: reducedMotion && q === '(prefers-reduced-motion: reduce)' }),
    setTimeout: (fn, ms) => {
      const id = nextTimerId++;
      timers.push({ id, fn, ms, live: true });
      return id;
    },
    clearTimeout: id => {
      const t = timers.find(x => x.id === id);
      if (t) t.live = false;
    },
    workTerm: withWorkTerm ? { ended: null, term: { fit: () => { fitCount++; } } } : undefined,
  });

  vm.runInContext(
    readUi('motion.js') + '\nthis.api = { NARROW_SLIDE_MS, narrowSlideSync, narrowSlideSetProgress, narrowSlideFinish, narrowSlideClear, narrowSlideMarkResize, narrowSlideBeginClosing, narrowSlideHoldingEmpty };',
    ctx,
    { filename: 'motion.js' },
  );

  return {
    api: ctx.api,
    nav: ctx.nav,
    classes,
    sideList,
    appMain,
    host,
    timers,
    liveTimers: () => timers.filter(t => t.live),
    flushTimers: () => {
      for (const t of [...timers]) {
        if (t.live) {
          t.live = false;
          t.fn();
        }
      }
    },
    fitCount: () => fitCount,
    renderWorkTermCalls: () => renderWorkTermCalls,
  };
}

test('shell.css layers both panes on phone widths for browsers while keeping macOS app display:none', () => {
  const css = readUi('shell.css');
  assert.match(css, /:root\[data-shell="app"\] body:is\(\.view-work, \.view-todo\):not\(\.narrow-detail\):not\(\.empty-guide-on\) #app-main \{ display: none; \}/);
  assert.match(css, /:root\[data-shell="app"\] body:is\(\.view-work, \.view-todo\)\.narrow-detail #side-list \{ display: none; \}/);
  assert.match(css, /--narrow-slide-dur:\s*280ms;/);
  assert.match(css, /--narrow-slide-ease:\s*cubic-bezier\(0\.2,\s*0,\s*0,\s*1\);/);
  assert.match(css, /transition:\s*transform var\(--narrow-slide-dur\) var\(--narrow-slide-ease\);/);
  assert.match(css, /transition:\s*opacity var\(--narrow-slide-dur\) var\(--narrow-slide-ease\);/);
  assert.match(css, /@media \(max-width:\s*720px\) and \(prefers-reduced-motion:\s*reduce\)/);
  assert.match(css, /--narrow-detail-shadow:\s*-8px 0 28px rgba\(0,\s*0,\s*0,\s*0\.50\);/);
});

test('initial load on list sets inert/aria-hidden on #app-main without sliding', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), true);
  assert.strictEqual(w.appMain.getAttribute('aria-hidden'), 'true');
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);
  assert.strictEqual(w.sideList.hasAttribute('aria-hidden'), false);
});

test('opening and closing detail within the same key animates and toggles inert/aria-hidden', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', false, { narrow: true });

  // Open detail
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
  assert.strictEqual(w.sideList.getAttribute('aria-hidden'), 'true');
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
  assert.strictEqual(w.appMain.hasAttribute('aria-hidden'), false);
  assert.strictEqual(w.liveTimers().length, 1);

  // Polling redraw mid-animation keeps sliding class and timer intact
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.liveTimers().length, 1);

  // transitionend completes open
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.liveTimers().length, 0);

  // Close detail
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), true);
  assert.strictEqual(w.appMain.getAttribute('aria-hidden'), 'true');
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);
  assert.strictEqual(w.sideList.hasAttribute('aria-hidden'), false);

  // Fallback timer completes close even if transitionend never fires
  w.flushTimers();
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
});

test('switching between views or work/review lists settles immediately without sliding', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.api.narrowSlideSync('todo:', false, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);

  w.api.narrowSlideSync('work:review', true, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  w.api.narrowSlideSync('work:review', false, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
});

test('rapid back during slide-in cancels the previous timer and ends cleanly on list', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('todo:', false, { narrow: true });
  w.api.narrowSlideSync('todo:', true, { narrow: true });
  assert.strictEqual(w.liveTimers().length, 1);

  w.api.narrowSlideSync('todo:', false, { narrow: true });
  assert.strictEqual(w.liveTimers().length, 1, 'previous timer cancelled');
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);

  w.flushTimers();
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
});

test('leaving narrow mode clears slide classes, inline styles, and inert/aria-hidden', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.api.narrowSlideSetProgress(0.5);
  assert.strictEqual(w.classes.has('narrow-dragging'), true);

  w.api.narrowSlideSync('work:task', true, { narrow: false });
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.appMain.style.transform, '');
  assert.strictEqual(w.sideList.style.transform, '');
  assert.strictEqual(w.sideList.style.getPropertyValue('--narrow-scrim'), '');
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
});

test('reduced motion and macOS app shell skip slide animations', () => {
  const reduced = makeWorld({ reducedMotion: true });
  reduced.api.narrowSlideSync('work:task', false, { narrow: true });
  reduced.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(reduced.classes.has('narrow-sliding'), false);
  assert.strictEqual(reduced.classes.has('narrow-detail'), true);
  assert.strictEqual(reduced.sideList.hasAttribute('inert'), true);

  const app = makeWorld({ shell: 'app' });
  app.api.narrowSlideSync('work:task', false, { narrow: true });
  app.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(app.classes.has('narrow-sliding'), false);
  assert.strictEqual(app.classes.has('narrow-detail'), true);
  assert.strictEqual(app.sideList.hasAttribute('inert'), false);
  assert.strictEqual(app.appMain.hasAttribute('inert'), false);
});

test('narrowSlideSetProgress and narrowSlideFinish hand back from drag cleanly', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.api.narrowSlideSetProgress(0.4);
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.appMain.style.transform, 'translate3d(60.00%, 0, 0)');
  assert.strictEqual(w.sideList.style.transform, 'translate3d(-10.40%, 0, 0)');
  assert.strictEqual(w.sideList.style.getPropertyValue('--narrow-scrim'), '0.064');

  // Clamping out-of-range progress
  w.api.narrowSlideSetProgress(1.5);
  assert.strictEqual(w.appMain.style.transform, 'translate3d(0.00%, 0, 0)');
  w.api.narrowSlideSetProgress(-0.2);
  assert.strictEqual(w.appMain.style.transform, 'translate3d(100.00%, 0, 0)');

  // Finish back to list
  w.api.narrowSlideFinish(false);
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.appMain.style.transform, '');
  assert.strictEqual(w.sideList.style.transform, '');
  assert.strictEqual(w.sideList.style.getPropertyValue('--narrow-scrim'), '');

  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
});

test('pending terminal resize flushes only after slide-in finishes', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.fitCount(), 0, 'normal open without pending resize must not fit');

  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');
  w.api.narrowSlideMarkResize();

  w.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(w.fitCount(), 0, 'must not fit while sliding');
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.fitCount(), 1, 'must fit once slide finishes');
});

test('terminal scheduleFit skips fitting when an ancestor is inert', () => {
  const src = readUi('terminal.js');
  const match = src.match(/const fittable = [\s\S]*?const scheduleFit = \(\) => \{[\s\S]*?\n  \};/);
  assert.ok(match, 'scheduleFit not found in terminal.js');

  let fits = 0;
  let ancestorInert = true;
  const frames = [];
  const ctx = vm.createContext({
    frame: 0,
    disposed: false,
    fit: { fit: () => { fits++; } },
    container: {
      clientWidth: 400,
      clientHeight: 300,
      hasAttribute: () => false,
      closest: sel => (sel === '[inert]' && ancestorInert ? {} : null),
    },
    requestAnimationFrame: fn => { frames.push(fn); return frames.length; },
  });
  vm.runInContext(`${match[0]}\nthis.scheduleFit = scheduleFit;`, ctx);
  const runFrames = () => { while (frames.length) frames.shift()(); };

  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 0, 'must not fit while an ancestor is inert');

  ancestorInert = false;
  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 1, 'must fit once ancestor inert is removed');
});

test('narrowSlideSetProgress and narrowSlideFinish ignore calls when slide mode is inactive', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', true, { narrow: false });
  w.api.narrowSlideSetProgress(0.5);
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.appMain.style.transform, '');

  w.api.narrowSlideFinish(false);
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
});

test('terminal scheduleFit skips fitting and marks resize pending while narrow-sliding or narrow-dragging', () => {
  const src = readUi('terminal.js');
  const match = src.match(/const fittable = [\s\S]*?const scheduleFit = \(\) => \{[\s\S]*?\n  \};/);
  assert.ok(match, 'scheduleFit not found in terminal.js');

  let fits = 0;
  let marked = 0;
  const classes = new Set(['narrow-sliding']);
  const frames = [];
  const ctx = vm.createContext({
    frame: 0,
    disposed: false,
    fit: { fit: () => { fits++; } },
    narrowSlideMarkResize: () => { marked++; },
    document: { body: { classList: { contains: c => classes.has(c) } } },
    container: {
      clientWidth: 400,
      clientHeight: 300,
      hasAttribute: () => false,
      closest: () => null,
    },
    requestAnimationFrame: fn => { frames.push(fn); return frames.length; },
  });
  vm.runInContext(`${match[0]}\nthis.scheduleFit = scheduleFit;`, ctx);
  const runFrames = () => { while (frames.length) frames.shift()(); };

  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 0, 'must not fit during narrow-sliding');
  assert.strictEqual(marked, 1, 'must mark resize pending during narrow-sliding');

  classes.clear();
  classes.add('narrow-dragging');
  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 0, 'must not fit during narrow-dragging');
  assert.strictEqual(marked, 2, 'must mark resize pending during narrow-dragging');

  classes.clear();
  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 1, 'must fit once slide/drag ends');
});

test('returning from detail in work/review holds empty state until slide-out finishes', () => {
  for (const key of ['work:task', 'work:review']) {
    const w = makeWorld();
    w.api.narrowSlideSync(key, false, { narrow: true });
    w.api.narrowSlideSync(key, true, { narrow: true });
    w.appMain.dispatchTransitionEnd('transform');

    // Simulate nav.js order: beginClosing -> applyNav (drawWorkTerm sees nav.task === null) -> syncNarrowPane
    w.nav.task = null;
    assert.strictEqual(w.api.narrowSlideBeginClosing(key), true);
    assert.strictEqual(w.api.narrowSlideHoldingEmpty(), true, 'detail stays mounted during applyNav');

    w.api.narrowSlideSync(key, false, { narrow: true });
    assert.strictEqual(w.api.narrowSlideHoldingEmpty(), true, 'detail stays mounted while sliding out');
    assert.strictEqual(w.renderWorkTermCalls(), 0, 'must not flush empty state mid-slide');

    w.appMain.dispatchTransitionEnd('transform');
    assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false, 'hold released after slide finishes');
    assert.strictEqual(w.renderWorkTermCalls(), 1, 'empty state flushed once after slide finishes');
  }
});

test('opening another item mid-slide cancels held empty flush and reduced-motion/app/wide never hold', () => {
  const w = makeWorld();
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.nav.task = null;
  assert.strictEqual(w.api.narrowSlideBeginClosing('work:task'), true);
  w.api.narrowSlideSync('work:task', false, { narrow: true });

  // Open another item mid-slide
  w.nav.task = 't-2';
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);
  assert.strictEqual(w.renderWorkTermCalls(), 0, 'must not flush empty state when another item is open');

  // Rotating wide while closing flushes immediately
  w.nav.task = null;
  assert.strictEqual(w.api.narrowSlideBeginClosing('work:task'), true);
  w.api.narrowSlideSync('work:task', false, { narrow: false });
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);
  assert.strictEqual(w.renderWorkTermCalls(), 1, 'leaving narrow mode flushes empty state immediately');

  // Reduced motion, macOS app, and wide viewport never hold
  const reduced = makeWorld({ reducedMotion: true });
  reduced.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(reduced.api.narrowSlideBeginClosing('work:task'), false);

  const app = makeWorld({ shell: 'app' });
  app.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(app.api.narrowSlideBeginClosing('work:task'), false);

  const wide = makeWorld();
  wide.api.narrowSlideSync('work:task', true, { narrow: false });
  assert.strictEqual(wide.api.narrowSlideBeginClosing('work:task'), false);
});

test('drawWorkTerm returns early while narrowSlideHoldingEmpty is true and clears once released', () => {
  const src = readUi('work-term-draw.js');
  const match = src.match(/function drawWorkTerm\(\) \{[\s\S]*?\n  if \(isPrRef\(nav\.task\)\)/);
  assert.ok(match, 'drawWorkTerm top section not found');
  assert.match(match[0], /if \(!nav\.task && typeof narrowSlideHoldingEmpty === 'function' && narrowSlideHoldingEmpty\(\)\) return;/);
});

test('egDraw calls syncNarrowPane when empty-guide-on changes so #app-main inert stays in sync', () => {
  const src = readUi('empty-guide.js');
  const match = src.match(/function egDraw\(\) \{[\s\S]*?\n\}/);
  assert.ok(match, 'egDraw not found in empty-guide.js');

  let syncCalls = 0;
  let shown = false;
  const classes = new Set();
  const box = { hidden: true, innerHTML: '' };
  const ctx = vm.createContext({
    document: {
      getElementById: id => (id === 'empty-guide' ? box : null),
      body: {
        classList: {
          contains: c => classes.has(c),
          toggle: (c, on) => {
            if (on) classes.add(c);
            else classes.delete(c);
            return on;
          },
        },
      },
    },
    egShown: () => shown,
    egRendered: null,
    egHtml: () => '<p>guide</p>',
    egSteps: () => [],
    scData: null,
    sideToolsSync: () => {},
    syncNarrowPane: () => { syncCalls++; },
  });
  vm.runInContext(match[0], ctx);

  // Initially false -> no change, no sync call
  ctx.egDraw();
  assert.strictEqual(syncCalls, 0);

  // Appears later after boards load -> syncs narrow pane
  shown = true;
  ctx.egDraw();
  assert.strictEqual(classes.has('empty-guide-on'), true);
  assert.strictEqual(syncCalls, 1);

  // Polling redraw while still shown -> no redundant sync call
  ctx.egDraw();
  assert.strictEqual(syncCalls, 1);

  // Disappears when first board arrives -> syncs narrow pane again
  shown = false;
  ctx.egDraw();
  assert.strictEqual(classes.has('empty-guide-on'), false);
  assert.strictEqual(syncCalls, 2);
});
