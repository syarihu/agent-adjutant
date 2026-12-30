/* Phone-width swipe-right-to-back gesture tests (src/ui/motion.js, src/ui/nav.js).
   Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const uiDir = path.join(__dirname, '..');
const readUi = name => fs.readFileSync(path.join(uiDir, name), 'utf8');

function makeElement(id, { width = 400, scrollWidth = 0, clientWidth = 0, overflowX = 'visible', parent = null, match = () => false, isContentEditable = false } = {}) {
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
    clientWidth: clientWidth || width,
    scrollWidth: scrollWidth || clientWidth || width,
    parentElement: parent,
    isContentEditable,
    _overflowX: overflowX,
    style,
    blurred: 0,
    blur: () => { el.blurred++; },
    contains: node => {
      let cur = node;
      while (cur) {
        if (cur === el) return true;
        cur = cur.parentElement || null;
      }
      return false;
    },
    matches: match,
    closest: sel => {
      let cur = el;
      while (cur) {
        if (cur.matches?.(sel)) return cur;
        cur = cur.parentElement || null;
      }
      return null;
    },
    setAttribute: (k, v) => attrs.set(k, String(v)),
    removeAttribute: k => attrs.delete(k),
    hasAttribute: k => attrs.has(k),
    getAttribute: k => attrs.get(k) ?? null,
    addEventListener: (type, fn) => {
      if (!listeners.has(type)) listeners.set(type, new Set());
      listeners.get(type).add(fn);
    },
    removeEventListener: (type, fn) => {
      listeners.get(type)?.delete(fn);
    },
    dispatch: (type, event = {}) => {
      const ev = {
        target: el,
        defaultPrevented: false,
        preventDefault() { this.defaultPrevented = true; },
        ...event,
      };
      for (const fn of [...(listeners.get(type) || [])]) fn(ev);
      return ev;
    },
    dispatchTransitionEnd: (propertyName = 'transform') => {
      for (const fn of [...(listeners.get('transitionend') || [])]) {
        fn({ target: el, propertyName });
      }
    },
  };
  return el;
}

function makeWorld({ reducedMotion = false, shell = null, width = 400, dialogOpen = false, moreOpen = false, selectionCollapsed = true } = {}) {
  const classes = new Set();
  const sideList = makeElement('side-list', { width });
  const appMain = makeElement('app-main', { width });
  const host = makeElement('wk-term-host', { parent: appMain, match: sel => sel === '[inert]' && (host.hasAttribute('inert') || appMain.hasAttribute('inert')) });
  const timers = [];
  let nextTimerId = 1;
  let now = 1000;
  let activeElement = null;
  let backCalls = 0;
  let goCalls = [];
  let renderWorkTermCalls = 0;
  const windowListeners = new Map();
  const history = {
    state: null,
    back: () => { backCalls++; },
    pushState: (s) => { history.state = s; },
    replaceState: (s) => { history.state = s; },
  };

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
    get activeElement() { return activeElement; },
    getElementById: id => (id === 'side-list' ? sideList : id === 'app-main' ? appMain : id === 'wk-term-host' ? host : null),
  };

  const ctx = vm.createContext({
    document: doc,
    window: {
      addEventListener: (type, fn) => {
        if (!windowListeners.has(type)) windowListeners.set(type, new Set());
        windowListeners.get(type).add(fn);
      },
      removeEventListener: (type, fn) => windowListeners.get(type)?.delete(fn),
    },
    history,
    innerWidth: width,
    performance: { now: () => now },
    getComputedStyle: el => ({ overflowX: el._overflowX || 'visible' }),
    getSelection: () => ({ isCollapsed: selectionCollapsed }),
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
    dialogStack: { isOpen: () => dialogOpen },
    railMoreOpen: () => moreOpen,
    view: 'work',
    nav: { board: 'all', view: 'work', list: 'task', task: 't-1', pane: 'detail', watch: null },
    todo: { narrowOpen: false, sel: 'g-1' },
    renderWorkTerm: () => { renderWorkTermCalls++; },
    mobileBackToList: null,
    syncNarrowPane: null,
    go: patch => { goCalls.push(patch); },
    workTerm: { ended: null, term: { fit: () => {} } },
  });

  // Load motion.js and pull mobileBackToList from nav.js so real history/go branching is tested.
  const navSrc = readUi('nav.js');
  const mobileBackSrc = navSrc.match(/^function mobileBackToList\(\) \{[\s\S]*?\n\}/m)[0];
  vm.runInContext(
    readUi('motion.js') + '\n' + mobileBackSrc +
    '\nthis.api = { narrowSlideSync, narrowSlideSetProgress, narrowSlideFinish, narrowSlideBeginClosing, narrowSlideHoldingEmpty, narrowSwipeAttach, mobileBackToList };',
    ctx,
    { filename: 'motion.js' },
  );
  ctx.mobileBackToList = ctx.api.mobileBackToList;
  ctx.syncNarrowPane = () => {
    const inTodo = ctx.view === 'todo';
    const inWork = ctx.view === 'work';
    const detail = inWork ? !!ctx.nav.task : inTodo ? (!!ctx.todo.narrowOpen && !!ctx.todo.sel) : false;
    const key = (inWork || inTodo) ? `${ctx.view}:${inWork ? ctx.nav.list : ''}` : null;
    ctx.api.narrowSlideSync(key, detail, { narrow: true });
  };
  ctx.api.narrowSwipeAttach();

  const touch = (type, target, points, { dt = 0 } = {}) => {
    now += dt;
    return appMain.dispatch(type, {
      target: target || appMain,
      touches: points.map(([clientX, clientY]) => ({ clientX, clientY })),
    });
  };

  return {
    api: ctx.api,
    ctx,
    classes,
    sideList,
    appMain,
    host,
    history,
    touch,
    setNow: v => { now = v; },
    setActive: el => { activeElement = el; },
    setDialogOpen: v => { dialogOpen = v; },
    setMoreOpen: v => { moreOpen = v; },
    setSelectionCollapsed: v => { selectionCollapsed = v; },
    backCalls: () => backCalls,
    goCalls: () => goCalls,
    renderWorkTermCalls: () => renderWorkTermCalls,
    firePopstate: (state, nextNav) => {
      history.state = state;
      if (ctx.view === 'todo') {
        if (ctx.todo.narrowOpen && !state?.adjTodoDetail) {
          ctx.todo.narrowOpen = false;
          ctx.syncNarrowPane();
        }
        return;
      }
      const prev = { ...ctx.nav };
      Object.assign(ctx.nav, nextNav);
      if (prev.view === 'work' && ctx.nav.view === 'work' && prev.list === ctx.nav.list && !!prev.task && !ctx.nav.task) {
        ctx.api.narrowSlideBeginClosing(`${ctx.nav.view}:${ctx.nav.list}`);
      }
      // Simulate applyNav -> drawWorkTerm holding check -> syncNarrowPane
      if (!ctx.nav.task && ctx.api.narrowSlideHoldingEmpty()) {
        // detail stays mounted
      } else {
        ctx.renderWorkTerm();
      }
      ctx.syncNarrowPane();
    },
  };
}

test('swipe past 30% commits, blurs focused input, holds empty for work, and does not replay exit on delayed popstate', () => {
  for (const list of ['task', 'review']) {
    const w = makeWorld({ width: 400 });
    w.ctx.nav.list = list;
    w.ctx.nav.task = list === 'review' ? 'pr:o/r#1' : 't-1';
    w.history.state = { adjFromList: true };
    w.api.narrowSlideSync(`work:${list}`, false, { narrow: true });
    w.api.narrowSlideSync(`work:${list}`, true, { narrow: true });
    w.appMain.dispatchTransitionEnd('transform');

    const input = makeElement('chat-input', { parent: w.appMain, match: s => s.includes('textarea') });
    w.setActive(input);

    // Drag from x=100 to x=240 (140px = 35% > 30%) slowly
    w.touch('touchstart', w.appMain, [[100, 300]]);
    w.touch('touchmove', w.appMain, [[120, 302]], { dt: 100 });
    assert.strictEqual(w.classes.has('narrow-dragging'), true);
    assert.strictEqual(w.sideList.hasAttribute('inert'), true, 'list stays inert during drag');
    const mv = w.touch('touchmove', w.appMain, [[240, 302]], { dt: 400 });
    assert.strictEqual(mv.defaultPrevented, true);
    assert.strictEqual(w.appMain.style.transform, 'translate3d(35.00%, 0, 0)');

    w.touch('touchend', w.appMain, []);
    assert.strictEqual(input.blurred, 1, 'focused input blurred on commit');
    assert.strictEqual(w.backCalls(), 1, 'uses history.back() when adjFromList is set');
    assert.strictEqual(w.classes.has('narrow-dragging'), false);
    assert.strictEqual(w.classes.has('narrow-sliding'), true);
    assert.strictEqual(w.classes.has('narrow-detail'), false);
    assert.strictEqual(w.appMain.hasAttribute('inert'), true);
    assert.strictEqual(w.sideList.hasAttribute('inert'), false);
    assert.strictEqual(w.api.narrowSlideHoldingEmpty(), true, 'holdEmpty armed before detail flips false');

    // Delayed popstate arrives while pane is sliding out
    w.firePopstate(null, { task: null });
    assert.strictEqual(w.renderWorkTermCalls(), 0, 'detail stays mounted when popstate arrives mid-exit');
    assert.strictEqual(w.classes.has('narrow-sliding'), true, 'exit animation continues without restart');

    w.appMain.dispatchTransitionEnd('transform');
    assert.strictEqual(w.classes.has('narrow-sliding'), false);
    assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);
    assert.strictEqual(w.renderWorkTermCalls(), 1, 'empty state flushed once after exit finishes');
  }
});

test('swipe commit in work without adjFromList falls back to go() and still holds empty', () => {
  const w = makeWorld({ width: 400 });
  w.history.state = null;
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');

  w.touch('touchstart', w.appMain, [[100, 300]]);
  w.touch('touchmove', w.appMain, [[250, 300]], { dt: 200 });
  w.touch('touchend', w.appMain, []);

  assert.strictEqual(w.backCalls(), 0);
  assert.strictEqual(w.goCalls().length, 1);
  assert.deepStrictEqual({ ...w.goCalls()[0] }, { board: 'all', view: 'work', list: 'task', task: null, pane: 'detail' });
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), true);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);

  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);
});

test('swipe commit in TODO uses history.back() and popstate does not replay exit', () => {
  const w = makeWorld({ width: 400 });
  w.ctx.view = 'todo';
  w.ctx.todo = { narrowOpen: true, sel: 'g-1' };
  w.history.state = { adjTodoDetail: true };
  w.api.narrowSlideSync('todo:', false, { narrow: true });
  w.api.narrowSlideSync('todo:', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');

  w.touch('touchstart', w.appMain, [[100, 300]]);
  w.touch('touchmove', w.appMain, [[250, 300]], { dt: 200 });
  w.touch('touchend', w.appMain, []);

  assert.strictEqual(w.backCalls(), 1);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);

  w.firePopstate(null, {});
  assert.strictEqual(w.ctx.todo.narrowOpen, false);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
});

test('quick flick commits under 30% width, while short flick springs back', () => {
  const w = makeWorld({ width: 400 });
  w.history.state = { adjFromList: true };
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');

  // Short flick: 30px (<= 36px) fast -> springs back
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[130, 200]], { dt: 20 });
  w.touch('touchend', w.appMain, []);
  assert.strictEqual(w.backCalls(), 0);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
  w.appMain.dispatchTransitionEnd('transform');

  // Fast flick: 60px (15% < 30%) in 60ms (1.0 px/ms >= 0.45) -> commits
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[160, 200]], { dt: 60 });
  w.touch('touchend', w.appMain, []);
  assert.strictEqual(w.backCalls(), 1);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  w.appMain.dispatchTransitionEnd('transform');

  // Reopen, fast drag 60px, pause >120ms before lifting -> stale velocity ignored, springs back
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[160, 200]], { dt: 40 });
  w.touch('touchend', w.appMain, [], { dt: 200 });
  assert.strictEqual(w.backCalls(), 1, 'paused lift must not trigger flick commit');
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
});

test('spring-back, touchcancel, and second finger leave list inert and do not navigate back', () => {
  const w = makeWorld({ width: 400 });
  w.history.state = { adjFromList: true };
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');

  // Slow drag < 30% -> spring back
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[160, 200]], { dt: 500 });
  w.touch('touchend', w.appMain, []);
  assert.strictEqual(w.backCalls(), 0);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
  w.appMain.dispatchTransitionEnd('transform');

  // touchcancel past 30% -> spring back
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[300, 200]], { dt: 100 });
  w.touch('touchcancel', w.appMain, []);
  assert.strictEqual(w.backCalls(), 0);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
  w.appMain.dispatchTransitionEnd('transform');

  // Second finger during touchmove -> cancel and spring back
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[300, 200]], { dt: 100 });
  w.touch('touchmove', w.appMain, [[300, 200], [320, 240]], { dt: 20 });
  assert.strictEqual(w.backCalls(), 0);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
  w.appMain.dispatchTransitionEnd('transform');

  // Second finger via touchstart -> cancel and spring back
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[260, 200]], { dt: 100 });
  w.touch('touchstart', w.appMain, [[260, 200], [180, 300]], { dt: 20 });
  assert.strictEqual(w.backCalls(), 0);
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
});

test('polling redraw preserves active drag while navigation wins and cancels drag cleanly', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');

  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[200, 200]], { dt: 50 });
  assert.strictEqual(w.classes.has('narrow-dragging'), true);

  // Polling redraw with same key and detail does not cancel the drag
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
  w.touch('touchmove', w.appMain, [[240, 200]], { dt: 50 });
  assert.strictEqual(w.appMain.style.transform, 'translate3d(35.00%, 0, 0)');

  // Navigation closes detail mid-drag -> navigation wins and cancels drag
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.appMain.style.transform, '');

  // Further touchmove events cannot pull the panes back
  w.touch('touchmove', w.appMain, [[180, 200]], { dt: 20 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.appMain.style.transform, '');
  w.touch('touchend', w.appMain, []);
  assert.strictEqual(w.backCalls(), 0);
});

test('edge guard, forms, terminal, horizontal scrollables, selection, vertical scroll, dialogs, and calm modes block swipe', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowSlideSync('work:task', false, { narrow: true });
  w.api.narrowSlideSync('work:task', true, { narrow: true });
  w.appMain.dispatchTransitionEnd('transform');

  // Left 24px edge guard
  w.touch('touchstart', w.appMain, [[23, 200]]);
  w.touch('touchmove', w.appMain, [[200, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Form input
  const input = makeElement('i', { parent: w.appMain, match: s => s.includes('input') });
  w.touch('touchstart', input, [[100, 200]]);
  w.touch('touchmove', input, [[250, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Terminal
  const term = makeElement('t', { parent: w.appMain, match: s => s === '.adj-terminal' });
  w.touch('touchstart', term, [[100, 200]]);
  w.touch('touchmove', term, [[250, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Horizontally scrollable ancestor
  const pre = makeElement('pre', { parent: w.appMain, clientWidth: 300, scrollWidth: 600, overflowX: 'auto' });
  const code = makeElement('code', { parent: pre });
  w.touch('touchstart', code, [[100, 200]]);
  w.touch('touchmove', code, [[250, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Non-collapsed selection
  w.setSelectionCollapsed(false);
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[250, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.setSelectionCollapsed(true);

  // Vertical scroll cancels lock without preventDefault
  w.touch('touchstart', w.appMain, [[100, 200]]);
  const vert = w.touch('touchmove', w.appMain, [[105, 240]], { dt: 50 });
  assert.strictEqual(vert.defaultPrevented, false);
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.touch('touchmove', w.appMain, [[250, 240]], { dt: 50 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Open dialog and more menu block swipe
  w.setDialogOpen(true);
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[250, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.setDialogOpen(false);

  w.setMoreOpen(true);
  w.touch('touchstart', w.appMain, [[100, 200]]);
  w.touch('touchmove', w.appMain, [[250, 200]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.setMoreOpen(false);

  // Reduced motion and macOS app shell block swipe
  const reduced = makeWorld({ reducedMotion: true, width: 400 });
  reduced.api.narrowSlideSync('work:task', true, { narrow: true });
  reduced.touch('touchstart', reduced.appMain, [[100, 200]]);
  reduced.touch('touchmove', reduced.appMain, [[250, 200]], { dt: 100 });
  assert.strictEqual(reduced.classes.has('narrow-dragging'), false);

  const app = makeWorld({ shell: 'app', width: 400 });
  app.api.narrowSlideSync('work:task', true, { narrow: true });
  app.touch('touchstart', app.appMain, [[100, 200]]);
  app.touch('touchmove', app.appMain, [[250, 200]], { dt: 100 });
  assert.strictEqual(app.classes.has('narrow-dragging'), false);

  // Wide viewport blocks swipe
  const wide = makeWorld({ width: 1024 });
  wide.api.narrowSlideSync('work:task', true, { narrow: false });
  wide.touch('touchstart', wide.appMain, [[100, 200]]);
  wide.touch('touchmove', wide.appMain, [[250, 200]], { dt: 100 });
  assert.strictEqual(wide.classes.has('narrow-dragging'), false);

  // Starting right at x=24 is allowed
  w.touch('touchstart', w.appMain, [[24, 200]]);
  w.touch('touchmove', w.appMain, [[100, 200]], { dt: 50 });
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
});
