/* Phone-width swipe-left-to-forward gesture tests (src/ui/motion.js, src/ui/nav.js, src/ui/todo-view.js).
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
  const children = [];
  const style = {
    transform: '',
    setProperty: (k, v) => styleProps.set(k, v),
    removeProperty: k => styleProps.delete(k),
    getPropertyValue: k => styleProps.get(k) || '',
  };
  const el = {
    id,
    className: '',
    innerHTML: '',
    offsetWidth: 0,
    clientWidth: clientWidth || width,
    scrollWidth: scrollWidth || clientWidth || width,
    parentElement: parent,
    children,
    isContentEditable,
    _overflowX: overflowX,
    style,
    blurred: 0,
    blur: () => { el.blurred++; },
    querySelectorAll: () => [],
    querySelector: () => null,
    cloneNode: () => {
      const cloned = makeElement(el.id, { width });
      cloned.className = el.className;
      cloned.innerHTML = el.innerHTML;
      cloned._scrollTop = el.scrollTop || 0;
      cloned.scrollTop = el.scrollTop || 0;
      return cloned;
    },
    getBoundingClientRect: () => ({ left: 0, right: width, top: 0, bottom: 800, width, height: 800 }),
    appendChild: child => {
      if (child.parentElement) {
        const idx = child.parentElement.children.indexOf(child);
        if (idx >= 0) child.parentElement.children.splice(idx, 1);
      }
      child.parentElement = el;
      children.push(child);
      return child;
    },
    remove: () => {
      if (el.parentElement) {
        const idx = el.parentElement.children.indexOf(el);
        if (idx >= 0) el.parentElement.children.splice(idx, 1);
        el.parentElement = null;
      }
    },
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
    addEventListener: (type, fn, opts) => {
      const capture = typeof opts === 'boolean' ? opts : !!opts?.capture;
      const key = capture ? `${type}:capture` : type;
      if (!listeners.has(key)) listeners.set(key, new Set());
      listeners.get(key).add(fn);
    },
    removeEventListener: (type, fn, opts) => {
      const capture = typeof opts === 'boolean' ? opts : !!opts?.capture;
      const key = capture ? `${type}:capture` : type;
      listeners.get(key)?.delete(fn);
    },
    dispatch: (type, event = {}) => {
      const ev = {
        target: el,
        defaultPrevented: false,
        propagationStopped: false,
        preventDefault() { this.defaultPrevented = true; },
        stopPropagation() { this.propagationStopped = true; },
        ...event,
      };
      for (const fn of [...(listeners.get(`${type}:capture`) || [])]) fn(ev);
      if (!ev.propagationStopped) {
        for (const fn of [...(listeners.get(type) || [])]) fn(ev);
      }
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

function findById(root, id) {
  if (!root) return null;
  if (root.id === id) return root;
  for (const ch of root.children || []) {
    const found = findById(ch, id);
    if (found) return found;
  }
  return null;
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
  const orgListeners = [];
  const historyStack = [{ state: null, url: '/?view=work' }];
  let historyIndex = 0;

  const openLog = [];
  const readMarkLog = [];
  const terminalConnectLog = [];

  const history = {
    get state() { return historyStack[historyIndex].state; },
    get length() { return historyStack.length; },
    get index() { return historyIndex; },
    pushState: (s, _t, u) => {
      historyStack.splice(historyIndex + 1);
      historyStack.push({ state: s, url: u || historyStack[historyIndex].url });
      historyIndex = historyStack.length - 1;
    },
    replaceState: (s, _t, u) => {
      historyStack[historyIndex] = { state: s, url: u || historyStack[historyIndex].url };
    },
    back: () => {
      if (historyIndex > 0) {
        historyIndex--;
        firePopstate(historyStack[historyIndex].state, historyStack[historyIndex].url);
      }
    },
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
    createElement: tag => makeElement('', { width }),
    getElementById: id => {
      if (id === 'side-list') return sideList;
      if (id === 'app-main') return appMain;
      if (id === 'wk-term-host') return host;
      return findById(appMain, id) || findById(sideList, id);
    },
  };

  const nav = { board: 'all', view: 'work', list: 'task', task: null, pane: 'detail', watch: null };
  const work = {
    doc: { now: 100 },
    listedByKey: new Map([
      ['b1/t-1', { board: 'b1', ref: 't-1', key: 'b1/t-1', task: { id: 't-1', title: 'Task <One>' }, repo: { nwo: 'o/r' } }],
    ]),
    hubsByKey: new Map(),
  };
  const others = {
    doc: { now: 100, records: [{ id: 'o/r#12', number: 12, title: 'Fix PR', repo: 'o/r', author: 'alice' }] },
  };
  const todo = { narrowOpen: false, sel: 'b1/g-1', keys: ['b1/g-1'] };

  const ctx = vm.createContext({
    document: doc,
    window: { addEventListener: () => {}, removeEventListener: () => {} },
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
    onOrgChange: fn => orgListeners.push(fn),
    view: 'work',
    nav,
    work,
    others,
    todo,
    isPrRef: ref => typeof ref === 'string' && ref.startsWith('pr:'),
    prIdOfRef: ref => ref.slice(3),
    isGateRef: ref => typeof ref === 'string' && ref.startsWith('gate:'),
    isParentRef: ref => typeof ref === 'string' && ref.startsWith('parent:'),
    parentKeyOfRef: ref => ref.slice(7),
    workParentOf: () => null,
    workParentBoard: () => null,
    workInShown: () => true,
    orgScope: () => null,
    workRepoChoice: () => null,
    othersHiddenBy: () => undefined,
    othersById: id => others.doc?.records?.find(r => r.id === id) || null,
    othersInOrg: () => others.doc?.records || [],
    todoAnsweredHas: () => false,
    todoGateOf: key => (key === 'b1/g-1' ? { title: 'Approve plan?', _slug: 'b1' } : null),
    todoAnsweredFind: () => null,
    selectWorkRow: r => {
      openLog.push({ kind: 'row', key: r.key });
      readMarkLog.push(r.key);
      terminalConnectLog.push(r.key);
      ctx.nav.board = r.board;
      ctx.nav.view = 'work';
      ctx.nav.list = 'task';
      ctx.nav.task = r.ref;
      ctx.history.pushState({ adjFromList: true }, '', `/b/${r.board}/?view=work&task=${r.ref}`);
      ctx.api.recordNarrowLast();
      ctx.syncNarrowPane();
    },
    selectWorkParent: key => {
      openLog.push({ kind: 'parent', key });
    },
    othersSelect: rec => {
      openLog.push({ kind: 'pr', id: rec.id });
      ctx.nav.board = 'all';
      ctx.nav.view = 'work';
      ctx.nav.list = 'review';
      ctx.nav.task = `pr:${rec.id}`;
      ctx.history.pushState({ adjFromList: true }, '', `/?view=review&task=pr:${rec.id}`);
      ctx.api.recordNarrowLast();
      ctx.syncNarrowPane();
    },
    todoSelect: key => {
      openLog.push({ kind: 'todo', key });
      readMarkLog.push(key);
      ctx.todo.sel = key;
      ctx.todo.narrowOpen = true;
      ctx.api.narrowLastRemember('todo:', { kind: 'todo', key });
      ctx.history.pushState({ adjTodoDetail: true }, '', '/?view=todo');
      ctx.syncNarrowPane();
    },
    syncNarrowPane: null,
    mobileBackToList: null,
    workTerm: { ended: null, term: { fit: () => {} } },
  });

  const navSrc = readUi('nav.js');
  const mobileBackSrc = navSrc.match(/^function mobileBackToList\(\) \{[\s\S]*?\n\}/m)[0];
  const recordLastSrc = navSrc.match(/^function recordNarrowLast\(\) \{[\s\S]*?\n\}/m)[0];
  const previewHtmlSrc = navSrc.match(/^function narrowPreviewHtml\([\s\S]*?\n\}/m)[0];
  const forwardTargetSrc = navSrc.match(/^function narrowForwardTarget\([\s\S]*?\n\}/m)[0];

  ctx.go = patch => {
    Object.assign(ctx.nav, patch);
    if (patch.task === null) ctx.history.replaceState(null, '', '/?view=work');
    ctx.api.recordNarrowLast();
    ctx.syncNarrowPane();
  };

  vm.runInContext(
    readUi('motion.js') + '\n' + mobileBackSrc + '\n' + recordLastSrc + '\n' + previewHtmlSrc + '\n' + forwardTargetSrc +
    '\nthis.api = { narrowSlideSync, narrowSlideSetProgress, narrowSlideFinish, narrowSlideBeginClosing, narrowSlideHoldingEmpty, narrowSwipeAttach, narrowLastRemember, narrowLastGet, narrowLastForget, narrowLastClear, narrowSnapshotCapture, narrowSnapshotGet, narrowPreviewClear, mobileBackToList, recordNarrowLast, narrowPreviewHtml, narrowForwardTarget };',
    ctx,
    { filename: 'motion.js' },
  );
  ctx.mobileBackToList = ctx.api.mobileBackToList;
  ctx.recordNarrowLast = ctx.api.recordNarrowLast;
  ctx.narrowForwardTarget = ctx.api.narrowForwardTarget;
  ctx.narrowLastRemember = ctx.api.narrowLastRemember;
  ctx.narrowLastGet = ctx.api.narrowLastGet;
  ctx.narrowLastForget = ctx.api.narrowLastForget;
  ctx.narrowLastClear = ctx.api.narrowLastClear;
  ctx.onOrgChange(() => ctx.api.narrowLastClear());

  ctx.syncNarrowPane = () => {
    const inTodo = ctx.view === 'todo';
    const inWork = ctx.view === 'work';
    const detail = inWork ? !!ctx.nav.task : inTodo ? (!!ctx.todo.narrowOpen && !!ctx.todo.sel) : false;
    const key = (inWork || inTodo) ? `${ctx.view}:${inWork ? ctx.nav.list : ''}` : null;
    ctx.api.narrowSlideSync(key, detail, { narrow: true });
  };

  function firePopstate(state, url) {
    if (ctx.view === 'todo') {
      ctx.todo.narrowOpen = !!state?.adjTodoDetail && !!ctx.todo.sel;
      ctx.syncNarrowPane();
      return;
    }
    const taskMatch = /[?&]task=([^&]+)/.exec(url || '');
    ctx.nav.task = taskMatch ? decodeURIComponent(taskMatch[1]) : null;
    ctx.nav.list = (url || '').includes('view=review') ? 'review' : 'task';
    ctx.nav.board = /^\/b\/([^/]+)/.exec(url || '')?.[1] || 'all';
    ctx.syncNarrowPane();
  }

  ctx.api.narrowSwipeAttach();

  const touchList = (type, target, points, { dt = 0 } = {}) => {
    now += dt;
    return sideList.dispatch(type, {
      target: target || sideList,
      touches: points.map(([clientX, clientY]) => ({ clientX, clientY })),
    });
  };
  const touchMain = (type, target, points, { dt = 0 } = {}) => {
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
    history,
    historyStack,
    openLog,
    readMarkLog,
    terminalConnectLog,
    touchList,
    touchMain,
    setNow: v => { now = v; },
    setDialogOpen: v => { dialogOpen = v; },
    setMoreOpen: v => { moreOpen = v; },
    setSelectionCollapsed: v => { selectionCollapsed = v; },
    triggerOrgChange: () => orgListeners.forEach(fn => fn()),
    syncNarrowPane: () => ctx.syncNarrowPane(),
    previewEl: () => findById(appMain, 'narrow-preview'),
  };
}

test('swipe left past 30% on work:task shows escaped inert preview, commits via open(), clears preview, and suppresses click', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  // Drag left from x=300 to x=150 (150px = 37.5% > 30%) slowly
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[280, 302]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
  const pv = w.previewEl();
  assert.ok(pv, 'preview layer mounted once drag locks');
  assert.strictEqual(pv.hasAttribute('inert'), true);
  assert.strictEqual(pv.getAttribute('aria-hidden'), 'true');
  assert.match(pv.innerHTML, /Task &lt;One&gt;/, 'preview HTML is escaped');

  const mv = w.touchList('touchmove', w.sideList, [[150, 302]], { dt: 400 });
  assert.strictEqual(mv.defaultPrevented, true);
  assert.strictEqual(w.appMain.style.transform, 'translate3d(62.50%, 0, 0)');
  assert.strictEqual(w.openLog.length, 0, 'does not open during drag');
  assert.strictEqual(w.readMarkLog.length, 0, 'does not mark read during drag');
  assert.strictEqual(w.terminalConnectLog.length, 0, 'does not connect terminal during drag');

  w.touchList('touchend', w.sideList, []);
  assert.strictEqual(w.openLog.length, 1);
  assert.deepStrictEqual(w.openLog[0], { kind: 'row', key: 'b1/t-1' });
  assert.strictEqual(w.previewEl(), null, 'preview removed synchronously after commit open()');
  assert.strictEqual(w.classes.has('narrow-detail'), true);
  assert.strictEqual(w.sideList.hasAttribute('inert'), true);
  assert.strictEqual(w.appMain.hasAttribute('inert'), false);
  assert.strictEqual(w.history.state.adjFromList, true);

  // Follow-up click right after touchend is suppressed
  const clickEv = w.sideList.dispatch('click', {});
  assert.strictEqual(clickEv.defaultPrevented, true);
  assert.strictEqual(clickEv.propagationStopped, true);

  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
});

test('spring-back leaves no address, history, read mark, terminal connect, or holdEmpty, and clears preview after slide-out', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();
  const initialLen = w.history.length;

  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[230, 300]], { dt: 400 }); // 70px = 17.5% < 30%, slow
  assert.ok(w.previewEl());
  w.touchList('touchend', w.sideList, []);

  assert.strictEqual(w.openLog.length, 0);
  assert.strictEqual(w.readMarkLog.length, 0);
  assert.strictEqual(w.terminalConnectLog.length, 0);
  assert.strictEqual(w.ctx.nav.task, null);
  assert.strictEqual(w.history.length, initialLen);
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  assert.ok(w.previewEl(), 'preview stays visible while sliding back out');

  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.classes.has('narrow-sliding'), false);
  assert.strictEqual(w.previewEl(), null, 'preview cleared once slide-out ends');
  assert.strictEqual(w.sideList.hasAttribute('inert'), false);
  assert.strictEqual(w.appMain.hasAttribute('inert'), true);
});

test('quick flick commits under 30% width, while short flick springs back', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  // Short flick (30px <= 36px min)
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[270, 300]], { dt: 20 });
  w.touchList('touchend', w.sideList, []);
  assert.strictEqual(w.openLog.length, 0);
  w.appMain.dispatchTransitionEnd('transform');

  // Fast flick (80px = 20% in 40ms -> 2.0 px/ms)
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[220, 300]], { dt: 40 });
  w.touchList('touchend', w.sideList, []);
  assert.strictEqual(w.openLog.length, 1);
});

test('repeated swipe-forward and back across work:task, work:review, and todo: keeps history length unchanged', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.api.narrowLastRemember('work:review', { kind: 'pr', id: 'o/r#12', task: 'pr:o/r#12' });
  w.api.narrowLastRemember('todo:', { kind: 'todo', key: 'b1/g-1' });

  for (const [view, list, expectedKind] of [['work', 'task', 'row'], ['work', 'review', 'pr'], ['todo', 'task', 'todo']]) {
    w.ctx.view = view;
    w.ctx.nav.view = view;
    w.ctx.nav.list = list;
    w.ctx.nav.task = null;
    w.ctx.todo.narrowOpen = false;
    w.history.replaceState(null, '', view === 'todo' ? '/?view=todo' : list === 'review' ? '/?view=review' : '/?view=work');
    w.syncNarrowPane();
    const baseIndex = w.history.index;

    for (let i = 0; i < 3; i++) {
      w.touchList('touchstart', w.sideList, [[300, 300]]);
      w.touchList('touchmove', w.sideList, [[120, 300]], { dt: 100 });
      w.touchList('touchend', w.sideList, []);
      w.appMain.dispatchTransitionEnd('transform');
      assert.strictEqual(w.openLog[w.openLog.length - 1].kind, expectedKind);
      assert.strictEqual(w.history.index, baseIndex + 1, `${view}:${list} round ${i} pushes exactly 1 entry`);
      assert.strictEqual(w.history.length, baseIndex + 2, `${view}:${list} round ${i} keeps history length constant`);

      w.api.mobileBackToList();
      w.appMain.dispatchTransitionEnd('transform');
      assert.strictEqual(w.history.index, baseIndex, `${view}:${list} round ${i} returns to list index`);
    }
  }
});

test('polling redraw mid-drag preserves active drag and preview; navigation mid-drag cancels and clears preview', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[200, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
  assert.ok(w.previewEl());

  // Polling redraw with detail still false
  w.syncNarrowPane();
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
  assert.ok(w.previewEl());
  assert.strictEqual(w.appMain.style.transform, 'translate3d(75.00%, 0, 0)');

  // Navigation to another view cancels drag and removes preview
  w.api.narrowSlideSync('todo:', false, { narrow: true });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.previewEl(), null);
});

test('item leaving the list or org change forgets remembered item and blocks swipe', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  // Item leaves the list
  w.ctx.work.listedByKey.delete('b1/t-1');
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[120, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  assert.strictEqual(w.api.narrowLastGet('work:task'), null);

  // Org change forgets all lists
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.api.narrowLastRemember('work:review', { kind: 'pr', id: 'o/r#12', task: 'pr:o/r#12' });
  w.api.narrowLastRemember('todo:', { kind: 'todo', key: 'b1/g-1' });
  w.triggerOrgChange();
  assert.strictEqual(w.api.narrowLastGet('work:task'), null);
  assert.strictEqual(w.api.narrowLastGet('work:review'), null);
  assert.strictEqual(w.api.narrowLastGet('todo:'), null);
});

test('item leaving list mid-drag causes spring-back without opening', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[120, 300]], { dt: 100 });
  assert.ok(w.previewEl());

  // Removed before release
  w.ctx.work.listedByKey.delete('b1/t-1');
  w.touchList('touchend', w.sideList, []);
  assert.strictEqual(w.openLog.length, 0);
  assert.strictEqual(w.classes.has('narrow-detail'), false);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.previewEl(), null);
});

test('right-edge guard, vertical scroll, forms, horizontal scrollables, selection, dialogs, and calm modes block forward swipe', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  // Right-edge guard (within 24px of 400)
  w.touchList('touchstart', w.sideList, [[380, 300]]);
  w.touchList('touchmove', w.sideList, [[200, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Vertical scroll cancels before lock and leaves click working
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[296, 340]], { dt: 100 });
  w.touchList('touchend', w.sideList, []);
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  const tapEv = w.sideList.dispatch('click', {});
  assert.strictEqual(tapEv.defaultPrevented, false);

  // Form input
  const input = makeElement('f', { parent: w.sideList, match: s => s.includes('input') });
  w.touchList('touchstart', input, [[300, 300]]);
  w.touchList('touchmove', input, [[120, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Horizontal scrollable
  const hs = makeElement('hs', { parent: w.sideList, width: 200, scrollWidth: 600, overflowX: 'auto' });
  w.touchList('touchstart', hs, [[300, 300]]);
  w.touchList('touchmove', hs, [[120, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);

  // Selection
  w.setSelectionCollapsed(false);
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[120, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.setSelectionCollapsed(true);

  // Dialog open
  w.setDialogOpen(true);
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[120, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.setDialogOpen(false);

  // More sheet open
  w.setMoreOpen(true);
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[120, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), false);
  w.setMoreOpen(false);

  // Reduced motion
  const rm = makeWorld({ width: 400, reducedMotion: true });
  rm.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  rm.syncNarrowPane();
  rm.touchList('touchstart', rm.sideList, [[300, 300]]);
  rm.touchList('touchmove', rm.sideList, [[120, 300]], { dt: 100 });
  assert.strictEqual(rm.classes.has('narrow-dragging'), false);

  // macOS app shell
  const app = makeWorld({ width: 400, shell: 'app' });
  app.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  app.syncNarrowPane();
  app.touchList('touchstart', app.sideList, [[300, 300]]);
  app.touchList('touchmove', app.sideList, [[120, 300]], { dt: 100 });
  assert.strictEqual(app.classes.has('narrow-dragging'), false);
});

test('touchcancel and second finger cancel forward drag and spring back cleanly', () => {
  const w = makeWorld({ width: 400 });
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();

  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[200, 300]], { dt: 100 });
  assert.ok(w.previewEl());
  w.touchList('touchcancel', w.sideList, []);
  assert.strictEqual(w.openLog.length, 0);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.previewEl(), null);

  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[200, 300]], { dt: 100 });
  w.touchList('touchmove', w.sideList, [[190, 300], [100, 400]], { dt: 50 });
  assert.strictEqual(w.openLog.length, 0);
  assert.strictEqual(w.classes.has('narrow-sliding'), true);
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.previewEl(), null);
});

test('detached touchstart target still finishes forward open, forward spring-back, forward cancel, and back swipe', () => {
  // Helper to dispatch directly on a child (even after removing it from DOM, matching W3C Touch Events).
  const sendTo = (w, el, type, points, dt = 0) => {
    w.setNow(1000 + dt);
    el.dispatch(type, {
      target: el,
      touches: points.map(([clientX, clientY]) => ({ clientX, clientY })),
    });
  };

  // Forward commit after row detached by list redraw
  {
    const w = makeWorld({ width: 400 });
    w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
    w.syncNarrowPane();
    const row = makeElement('row-1', { parent: w.sideList, width: 400 });
    w.sideList.appendChild(row);
    // Initial touchstart bubbles to #side-list, which binds move/end/cancel directly on `row`.
    w.touchList('touchstart', row, [[300, 300]]);
    row.remove();
    sendTo(w, row, 'touchmove', [[120, 300]], 100);
    assert.strictEqual(w.classes.has('narrow-dragging'), true);
    sendTo(w, row, 'touchend', [], 120);
    assert.strictEqual(w.openLog.length, 1);
    assert.strictEqual(w.classes.has('narrow-detail'), true);
    assert.strictEqual(w.classes.has('narrow-dragging'), false);
  }

  // Forward spring-back after row detached
  {
    const w = makeWorld({ width: 400 });
    w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
    w.syncNarrowPane();
    const row = makeElement('row-2', { parent: w.sideList, width: 400 });
    w.sideList.appendChild(row);
    w.touchList('touchstart', row, [[300, 300]]);
    row.remove();
    sendTo(w, row, 'touchmove', [[240, 300]], 400);
    sendTo(w, row, 'touchend', [], 500);
    assert.strictEqual(w.openLog.length, 0);
    assert.strictEqual(w.classes.has('narrow-dragging'), false);
    assert.strictEqual(w.classes.has('narrow-sliding'), true);
    w.appMain.dispatchTransitionEnd('transform');
    assert.strictEqual(w.classes.has('narrow-sliding'), false);
    assert.strictEqual(w.previewEl(), null);
  }

  // Forward touchcancel after row detached
  {
    const w = makeWorld({ width: 400 });
    w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
    w.syncNarrowPane();
    const row = makeElement('row-3', { parent: w.sideList, width: 400 });
    w.sideList.appendChild(row);
    w.touchList('touchstart', row, [[300, 300]]);
    row.remove();
    sendTo(w, row, 'touchmove', [[200, 300]], 100);
    sendTo(w, row, 'touchcancel', [], 120);
    assert.strictEqual(w.openLog.length, 0);
    assert.strictEqual(w.classes.has('narrow-sliding'), true);
    w.appMain.dispatchTransitionEnd('transform');
    assert.strictEqual(w.previewEl(), null);
  }

  // Right-swipe back commit after chat message node detached by pcRenderList()
  {
    const w = makeWorld({ width: 400 });
    w.ctx.nav.task = 't-1';
    w.ctx.nav.board = 'b1';
    w.history.pushState({ adjFromList: true }, '', '/b/b1/?view=work&task=t-1');
    w.syncNarrowPane();
    w.appMain.dispatchTransitionEnd('transform');
    const msg = makeElement('msg-1', { parent: w.appMain, width: 400 });
    w.appMain.appendChild(msg);
    w.touchMain('touchstart', msg, [[100, 300]]);
    msg.remove();
    sendTo(w, msg, 'touchmove', [[280, 300]], 100);
    assert.strictEqual(w.classes.has('narrow-dragging'), true);
    sendTo(w, msg, 'touchend', [], 120);
    assert.strictEqual(w.classes.has('narrow-dragging'), false);
    assert.strictEqual(w.classes.has('narrow-detail'), false);
    assert.strictEqual(w.ctx.nav.task, null);
  }
});

test('todo keeps live card without #narrow-preview when todo.card.key matches, and fallback preview has no hint text', () => {
  const w = makeWorld({ width: 400 });
  w.ctx.view = 'todo';
  w.ctx.nav.view = 'todo';
  w.ctx.todo.card = { key: 'b1/g-1' };
  w.api.narrowLastRemember('todo:', { kind: 'todo', key: 'b1/g-1' });
  w.syncNarrowPane();

  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[200, 300]], { dt: 100 });
  assert.strictEqual(w.classes.has('narrow-dragging'), true);
  assert.strictEqual(w.previewEl(), null, 'live #todo-card is shown directly without overlay');
  w.touchList('touchend', w.sideList, []);
  w.appMain.dispatchTransitionEnd('transform');

  // Mismatched todo.card.key falls back to clean title-only header + empty body (no hint)
  w.ctx.todo.narrowOpen = false;
  w.ctx.todo.card = { key: 'b1/other' };
  w.syncNarrowPane();
  const pv = w.api.narrowForwardTarget('todo:').preview();
  assert.match(pv, /Approve plan\?/);
  assert.doesNotMatch(pv, /離すと/);
});

test('work snapshot is captured on narrowSlideFlushEmpty, cleared on item change/forget/org change, and strips ids', () => {
  const w = makeWorld({ width: 400 });
  const wkTerm = makeElement('wk-term', { width: 400 });
  wkTerm.className = 'wk-term';
  wkTerm.innerHTML = '<div id="child">Real detail</div>';
  wkTerm.querySelector = sel => null; // no canvas
  const scroller = { scrollTop: 120 };
  wkTerm.querySelectorAll = sel => (sel.includes('.pc-list') ? [scroller] : []);
  w.appMain.appendChild(wkTerm);

  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.api.narrowSnapshotCapture('work:task');
  const snap = w.api.narrowSnapshotGet('work:task', 'b1/t-1');
  assert.ok(snap, 'snapshot captured');
  assert.strictEqual(snap.node.hasAttribute('id'), false, 'id stripped from clone root');
  assert.strictEqual(snap.node.hasAttribute('inert'), true);
  assert.strictEqual(snap.node.getAttribute('aria-hidden'), 'true');

  // Changing remembered item clears previous snapshot
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-2', pane: 'detail' });
  assert.strictEqual(w.api.narrowSnapshotGet('work:task', 'b1/t-1'), null);

  // Recapture then forget clears snapshot
  w.api.narrowSnapshotCapture('work:task');
  assert.ok(w.api.narrowSnapshotGet('work:task', 'b1/t-2'));
  w.api.narrowLastForget('work:task');
  assert.strictEqual(w.api.narrowSnapshotGet('work:task', 'b1/t-2'), null);

  // Recapture then org change clears snapshot
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.api.narrowSnapshotCapture('work:task');
  w.triggerOrgChange();
  assert.strictEqual(w.api.narrowSnapshotGet('work:task', 'b1/t-1'), null);
});

test('workLeave defers clearPersonaChat until exit slide finishes, captures .pc-list scrollTop, and strips display:none nodes', () => {
  const w = makeWorld({ width: 400 });
  let clearChatCalls = 0;
  let renderTermCalls = 0;
  let marks = [];
  const wkTerm = makeElement('wk-term', { width: 400 });
  wkTerm.className = 'wk-term';
  const hiddenRow = makeElement('wk-mid-row', { width: 400 });
  hiddenRow.removed = false;
  hiddenRow.remove = () => { hiddenRow.removed = true; };
  const visibleChat = makeElement('pc-list', { width: 400, match: s => s.includes('.pc-list') });
  visibleChat.className = 'pc-list';
  visibleChat.scrollTop = 240;
  const srcAll = [hiddenRow, visibleChat];
  const dstHidden = makeElement('wk-mid-row', { width: 400 });
  dstHidden.removed = false;
  dstHidden.remove = () => { dstHidden.removed = true; };
  const dstChat = makeElement('pc-list', { width: 400 });
  dstChat.className = 'pc-list';
  dstChat.scrollTop = 0;
  wkTerm.querySelectorAll = sel => {
    if (sel === '*') return srcAll;
    if (sel.includes('.pc-list')) return [visibleChat];
    return [];
  };
  wkTerm.cloneNode = () => {
    const c = makeElement('wk-term', { width: 400 });
    c.className = 'wk-term';
    c.querySelectorAll = sel => {
      if (sel === '*') return [dstHidden, dstChat];
      if (sel.includes('.pc-list')) return [dstChat];
      return [];
    };
    return c;
  };
  w.appMain.appendChild(wkTerm);

  const prevGetComputedStyle = w.ctx.getComputedStyle;
  w.ctx.getComputedStyle = el => (el === hiddenRow ? { display: 'none', overflowX: 'visible' } : prevGetComputedStyle(el));
  w.ctx.clearPersonaChat = () => { clearChatCalls++; };
  w.ctx.renderWorkTerm = () => { renderTermCalls++; };
  w.ctx.closeOwnReadDialog = () => {};
  w.ctx.work.open = { nwo: 'o/r', id: 'b1/t-1', nav: 'b1/t-1', at: 100 };
  w.ctx.workServerNow = () => 120;
  w.ctx.workWriteMarks = (nwo, patches) => marks.push([nwo, patches]);

  const workLeaveSrc = readUi('my-work.js').match(/^function workLeave\(\) \{[\s\S]*?\n\}/m)[0];
  vm.runInContext(workLeaveSrc, w.ctx, { filename: 'my-work.js' });

  // Open detail and begin sliding back to list
  w.ctx.nav.task = 't-1';
  w.ctx.nav.board = 'b1';
  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.syncNarrowPane();
  w.appMain.dispatchTransitionEnd('transform');

  assert.strictEqual(w.api.narrowSlideBeginClosing('work:task'), true);
  w.ctx.nav.task = null;
  w.ctx.workLeave();

  // work.open and left mark updated immediately; chat stays mounted while sliding out
  assert.strictEqual(w.ctx.work.open, null);
  assert.strictEqual(JSON.stringify(marks), JSON.stringify([['o/r', [['b1/t-1', { left: 120 }]]]]));
  assert.strictEqual(clearChatCalls, 0, 'clearPersonaChat deferred during exit slide');

  // Slide finishes -> snapshot captured with scrollTop and hidden row removed, THEN clearPersonaChat runs
  w.api.narrowSlideFinish(false);
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(clearChatCalls, 1, 'clearPersonaChat flushed after exit slide');
  assert.strictEqual(renderTermCalls, 1, 'renderWorkTerm flushed after exit slide');
  const snap = w.api.narrowSnapshotGet('work:task', 'b1/t-1');
  assert.ok(snap);
  assert.strictEqual(dstHidden.removed, true, 'display:none element (#wk-mid-row) removed from clone');
  assert.strictEqual(dstChat.getAttribute('data-narrow-scroll-top'), '240');

  // Opening another item while holdEmpty is true cancels deferred empty flush
  w.ctx.nav.task = 't-1';
  w.syncNarrowPane();
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(w.api.narrowSlideBeginClosing('work:task'), true);
  w.ctx.nav.task = 't-2';
  w.syncNarrowPane();
  assert.strictEqual(w.api.narrowSlideHoldingEmpty(), false);
  w.appMain.dispatchTransitionEnd('transform');
  assert.strictEqual(renderTermCalls, 1, 'no stale empty renderWorkTerm when another item opens');
});

test('hidden empty .wk-term-ask before .pc-list does not shift .pc-list scrollTop in preview snapshot', () => {
  const w = makeWorld({ width: 400 });
  const wkTerm = makeElement('wk-term', { width: 400 });
  wkTerm.className = 'wk-term';

  const ask = makeElement('wk-term-ask', { width: 400, match: s => s.includes('.wk-term-ask') });
  ask.className = 'wk-term-ask';
  ask.scrollTop = 0;

  const chat = makeElement('pc-list', { width: 400, match: s => s.includes('.pc-list') });
  chat.className = 'pc-list';
  chat.scrollTop = 320;

  const dstAsk = makeElement('wk-term-ask', { width: 400, match: s => s.includes('.wk-term-ask') });
  dstAsk.className = 'wk-term-ask';
  dstAsk.removed = false;
  dstAsk.remove = () => { dstAsk.removed = true; };

  const dstChat = makeElement('pc-list', { width: 400, match: s => s.includes('.pc-list') });
  dstChat.className = 'pc-list';
  dstChat.scrollTop = 0;

  wkTerm.querySelectorAll = sel => (sel === '*' ? [ask, chat] : []);
  wkTerm.cloneNode = () => {
    const c = makeElement('wk-term', { width: 400 });
    c.className = 'wk-term';
    c.querySelectorAll = sel => {
      if (sel === '*') return [dstAsk, dstChat];
      if (sel === '[data-narrow-scroll-top]') return [dstChat].filter(n => n.hasAttribute('data-narrow-scroll-top'));
      return [];
    };
    c.cloneNode = () => c;
    return c;
  };
  w.appMain.appendChild(wkTerm);

  const prevGetComputedStyle = w.ctx.getComputedStyle;
  w.ctx.getComputedStyle = el => (el === ask ? { display: 'none', overflowX: 'visible' } : prevGetComputedStyle(el));

  w.api.narrowLastRemember('work:task', { kind: 'row', board: 'b1', task: 't-1', pane: 'detail' });
  w.api.narrowSnapshotCapture('work:task');
  assert.strictEqual(dstAsk.removed, true, 'empty .wk-term-ask removed');
  assert.strictEqual(dstChat.getAttribute('data-narrow-scroll-top'), '320');

  w.syncNarrowPane();
  w.touchList('touchstart', w.sideList, [[300, 300]]);
  w.touchList('touchmove', w.sideList, [[200, 300]], { dt: 100 });
  assert.strictEqual(dstChat.scrollTop, 320, '.pc-list keeps its exact scrollTop even when .wk-term-ask is hidden');
  assert.strictEqual(dstChat.hasAttribute('data-narrow-scroll-top'), false, 'temporary scroll attribute cleaned up');
});
