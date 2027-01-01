/* Phone bottom rail overflow menu behind 「その他」 (src/ui/rail-more.js, page-body.html, shell.css). Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const uiDir = path.join(__dirname, '..');
const readUi = name => fs.readFileSync(path.join(uiDir, name), 'utf8');

function makeClassList(initial = []) {
  const set = new Set(initial);
  return {
    add: (...names) => names.forEach(n => set.add(n)),
    remove: (...names) => names.forEach(n => set.delete(n)),
    contains: n => set.has(n),
    toggle: (n, force) => {
      const on = force === undefined ? !set.has(n) : !!force;
      if (on) set.add(n); else set.delete(n);
      return on;
    },
  };
}

function makeEl(id, { hidden = false, classes = [], attrs = {}, text = '', dataset = {} } = {}) {
  const listeners = new Map();
  const attrMap = new Map(Object.entries(attrs));
  return {
    id,
    hidden,
    textContent: text,
    title: '',
    style: {},
    offsetHeight: 280,
    offsetWidth: 412,
    scrollTop: 0,
    scrollHeight: 200,
    clientHeight: 200,
    dataset: { ...dataset },
    classList: makeClassList(classes),
    setAttribute: (k, v) => attrMap.set(k, String(v)),
    getAttribute: k => (attrMap.has(k) ? attrMap.get(k) : null),
    removeAttribute: k => attrMap.delete(k),
    addEventListener: (type, fn, opts) => {
      const list = listeners.get(type) || [];
      list.push({ fn, capture: opts === true || !!opts?.capture });
      listeners.set(type, list);
    },
    removeEventListener: (type, fn) => {
      const list = listeners.get(type) || [];
      listeners.set(type, list.filter(l => l.fn !== fn));
    },
    dispatch: (type, ev, { capture = false } = {}) => {
      for (const l of listeners.get(type) || []) {
        if (l.capture === capture) l.fn(ev);
      }
    },
    focus() { this._doc.activeElement = this; },
    closest: () => null,
    querySelectorAll: () => [],
  };
}

function setupRailMore({ singleBoard = false, narrow = true, view = 'work', list = 'task', navView = 'work', shell = '', reducedMotion = false, autoPop = true } = {}) {
  const navReview = makeEl('nav-review');
  const navBoards = makeEl('nav-boards');
  const navWatch = makeEl('nav-watch');
  const btnSettings = makeEl('btn-settings');
  const reviewCount = makeEl('review-count', { classes: ['zero'], text: '0' });
  const staleDot = makeEl('ov-stale-dot', { hidden: true });

  const itemReview = makeEl('item-review', { dataset: { moreFor: 'nav-review', action: 'review' } });
  const itemBoards = makeEl('item-boards', { dataset: { moreFor: 'nav-boards', action: 'boards' } });
  const itemWatch = makeEl('item-watch', { dataset: { moreFor: 'nav-watch', action: 'watch' } });
  const itemSettings = makeEl('item-settings', { dataset: { moreFor: 'btn-settings', action: 'settings' } });
  const items = [itemReview, itemBoards, itemWatch, itemSettings];

  const moreCount = makeEl('nav-more-count', { classes: ['zero'], text: '0' });
  const moreReviewCount = makeEl('nav-more-review-count', { classes: ['zero'], text: '0' });
  const moreStale = makeEl('nav-more-stale-dot', { hidden: true });
  const moreReviewStale = makeEl('nav-more-review-stale-dot', { hidden: true });
  const moreBtn = makeEl('nav-more', { attrs: { 'aria-expanded': 'false' } });
  const backdrop = makeEl('nav-more-backdrop', { hidden: true });
  const handle = makeEl('nav-more-handle');
  const itemsBox = makeEl('nav-more-items');
  const menu = makeEl('nav-more-menu', { hidden: true });
  const wrap = makeEl('rail-more');

  menu.querySelectorAll = sel => {
    if (sel === '[data-more-for]') return items;
    if (sel === '[role="menuitem"]') return items;
    return [];
  };

  const byId = {
    'nav-review': navReview,
    'nav-boards': navBoards,
    'nav-watch': navWatch,
    'btn-settings': btnSettings,
    'review-count': reviewCount,
    'ov-stale-dot': staleDot,
    'nav-more-count': moreCount,
    'nav-more-review-count': moreReviewCount,
    'nav-more-stale-dot': moreStale,
    'nav-more-review-stale-dot': moreReviewStale,
    'nav-more': moreBtn,
    'nav-more-backdrop': backdrop,
    'nav-more-handle': handle,
    'nav-more-items': itemsBox,
    'nav-more-menu': menu,
    'rail-more': wrap,
  };

  const docListeners = new Map();
  let dialogOpen = false;
  const doc = {
    activeElement: null,
    documentElement: { dataset: shell ? { shell } : {} },
    body: { classList: makeClassList(singleBoard ? ['single-board'] : []) },
    getElementById: id => byId[id] || null,
    querySelector: sel => (sel === 'dialog[open]' && dialogOpen ? {} : null),
    addEventListener: (type, fn) => {
      const list = docListeners.get(type) || [];
      list.push(fn);
      docListeners.set(type, list);
    },
    dispatch: (type, ev) => {
      for (const fn of docListeners.get(type) || []) fn(ev);
    },
  };
  for (const el of [...Object.values(byId), ...items]) el._doc = doc;

  const historyStack = [{ state: null, url: '/' }];
  let histIdx = 0;
  let backCalls = 0;
  let ctx = null;
  const history = {
    get state() { return historyStack[histIdx].state; },
    pushState(state, _title, url) {
      historyStack.splice(histIdx + 1);
      historyStack.push({ state, url });
      histIdx = historyStack.length - 1;
    },
    replaceState(state, _title, url) {
      historyStack[histIdx] = { state, url };
    },
    back() {
      backCalls++;
      if (histIdx > 0) histIdx--;
      if (autoPop && ctx?.railMoreConsumePopstate) ctx.railMoreConsumePopstate(historyStack[histIdx].state, true);
    },
  };

  let nowMs = 1000;
  ctx = vm.createContext({
    document: doc,
    history,
    location: { href: 'http://localhost/' },
    isNarrowViewport: () => narrow,
    matchMedia: q => ({ matches: q === '(prefers-reduced-motion: reduce)' && reducedMotion }),
    performance: { now: () => nowMs },
    setTimeout,
    clearTimeout,
    view,
    nav: { list, view: navView },
  });
  vm.runInContext(readUi('motion.js'), ctx);
  vm.runInContext(readUi('sheet.js'), ctx);
  vm.runInContext(readUi('rail-more.js'), ctx);

  return {
    ctx, doc, byId, items, history, historyStack,
    isOpen: () => vm.runInContext('railMoreOpen()', ctx),
    advanceTime: ms => { nowMs += ms; },
    setDialogOpen: v => { dialogOpen = v; },
    getBackCalls: () => backCalls,
    touchEvent: (x, y, { count = 1, fromHandle = false, inItems = true } = {}) => {
      let prevented = false, stopped = false;
      const touches = Array.from({ length: count }, () => ({ clientX: x, clientY: y }));
      return {
        touches,
        target: {
          closest: sel => {
            if (fromHandle && sel === '#nav-more-handle') return handle;
            if (inItems && sel === '#nav-more-items') return itemsBox;
            return null;
          },
        },
        preventDefault: () => { prevented = true; },
        stopPropagation: () => { stopped = true; },
        get prevented() { return prevented; },
        get stopped() { return stopped; },
      };
    },
    finishTransition: () => {
      menu.dispatch('transitionend', { target: menu, propertyName: 'transform' });
    },
    keyEvent: (key, extra = {}) => {
      let prevented = false, stopped = false;
      return {
        key,
        isComposing: false,
        keyCode: 0,
        preventDefault: () => { prevented = true; },
        stopPropagation: () => { stopped = true; },
        get prevented() { return prevented; },
        get stopped() { return stopped; },
        ...extra,
      };
    },
  };
}

test('markup keeps desktop rail buttons and adds the hidden-on-desktop その他 overflow menu', () => {
  const html = readUi('page-body.html');
  assert.ok(html.includes('id="rail-more"'));
  assert.ok(html.includes('id="nav-more"'));
  assert.ok(html.includes('aria-haspopup="menu"'));
  assert.ok(html.includes('aria-expanded="false"'));
  assert.ok(html.includes('aria-controls="nav-more-menu"'));
  assert.ok(html.includes('id="nav-more-menu"'));
  for (const id of ['nav-review', 'nav-boards', 'nav-watch', 'btn-settings']) {
    assert.ok(html.includes(`data-more-for="${id}"`), id);
  }
  const css = readUi('shell.css');
  assert.match(css, /\.rail-more \{ display: none; \}/);
  const phoneBlock = css.match(/@media \(max-width: 720px\) \{\n([\s\S]*?)\n\}/);
  assert.ok(phoneBlock, 'phone media block');
  assert.match(phoneBlock[1], /#nav-review, #nav-boards, #nav-watch, #btn-settings \{ display: none; \}/);
  assert.match(phoneBlock[1], /\.rail-more-item \{[\s\S]*?min-height: 44px;/);
  assert.match(phoneBlock[1], /bottom: calc\(100% \+ 10px\);/);
  // Browser phone bottom sheet rules + safe-area inset + dark mode scrim + reduced-motion disable.
  assert.ok(html.includes('id="nav-more-backdrop"'));
  assert.ok(html.includes('id="nav-more-handle"'));
  assert.ok(html.includes('id="nav-more-items"'));
  assert.match(phoneBlock[1], /:root:not\(\[data-shell="app"\]\) \.rail-more-backdrop \{[\s\S]*?pointer-events: none;/);
  assert.match(phoneBlock[1], /:root:not\(\[data-shell="app"\]\) \.rail-more-backdrop\.is-open \{ opacity: 1; pointer-events: auto; \}/);
  assert.match(phoneBlock[1], /:root:not\(\[data-shell="app"\]\) \.rail-more-menu \{[\s\S]*?env\(safe-area-inset-bottom, 0px\)/);
  assert.match(phoneBlock[1], /:root:not\(\[data-shell="app"\]\) \.rail-more-item \{[\s\S]*?min-height: 48px;/);
  assert.match(css, /@media \(max-width: 720px\) and \(prefers-reduced-motion: reduce\) \{[\s\S]*?\.rail-more-menu\.is-animating/);
});

test('syncRailMore mirrors review badge, stale dot, and active aria-current onto その他', () => {
  const t = setupRailMore();
  t.byId['review-count'].textContent = '3';
  t.byId['review-count'].classList.remove('zero');
  t.byId['ov-stale-dot'].hidden = false;
  t.byId['nav-review'].setAttribute('aria-current', 'page');

  t.ctx.syncRailMore();

  assert.strictEqual(t.byId['nav-more-count'].textContent, '3');
  assert.strictEqual(t.byId['nav-more-count'].classList.contains('zero'), false);
  assert.strictEqual(t.byId['nav-more-review-count'].textContent, '3');
  assert.strictEqual(t.byId['nav-more-stale-dot'].hidden, false);
  assert.strictEqual(t.byId['nav-more-review-stale-dot'].hidden, false);
  assert.strictEqual(t.byId['nav-more'].getAttribute('aria-current'), 'page');
  assert.strictEqual(t.items[0].getAttribute('aria-current'), 'page');
  assert.match(t.byId['nav-more'].getAttribute('aria-label'), /レビュー待ち 3 件/);
  assert.match(t.byId['nav-more'].getAttribute('aria-label'), /同期が古くなっています/);
});

test('hidden entries stay hidden and #rail-more hides when no entry remains', () => {
  const t = setupRailMore({ singleBoard: true });
  t.byId['review-count'].textContent = '5';
  t.byId['review-count'].classList.remove('zero');
  t.byId['ov-stale-dot'].hidden = false;
  t.ctx.syncRailMore();

  // single-board hides review and watch, keeps boards and settings.
  assert.strictEqual(t.items[0].hidden, true);
  assert.strictEqual(t.items[1].hidden, false);
  assert.strictEqual(t.items[2].hidden, true);
  assert.strictEqual(t.items[3].hidden, false);
  assert.strictEqual(t.byId['rail-more'].hidden, false);
  assert.strictEqual(t.byId['nav-more-count'].textContent, '0');
  assert.strictEqual(t.byId['nav-more-stale-dot'].hidden, true);

  // Hide the remaining entries too: #rail-more disappears.
  t.byId['nav-boards'].hidden = true;
  t.byId['btn-settings'].hidden = true;
  t.ctx.syncRailMore();
  assert.strictEqual(t.byId['rail-more'].hidden, true);
});

test('openRailMore pushes history, sets aria-expanded, and Escape/outside press/keyboard close cleanly', () => {
  const t = setupRailMore();
  t.ctx.openRailMore();

  assert.strictEqual(t.byId['nav-more-menu'].hidden, false);
  assert.strictEqual(t.byId['nav-more'].getAttribute('aria-expanded'), 'true');
  assert.strictEqual(t.history.state?.adjRailMore, true);
  assert.strictEqual(t.doc.activeElement, t.items[0]);

  // ArrowDown wraps around visible items.
  t.byId['nav-more-menu'].dispatch('keydown', t.keyEvent('ArrowDown'));
  assert.strictEqual(t.doc.activeElement, t.items[1]);
  t.byId['nav-more-menu'].dispatch('keydown', t.keyEvent('End'));
  assert.strictEqual(t.doc.activeElement, t.items[3]);
  t.byId['nav-more-menu'].dispatch('keydown', t.keyEvent('ArrowDown'));
  assert.strictEqual(t.doc.activeElement, t.items[0]);

  // IME Escape is ignored.
  const ime = t.keyEvent('Escape', { isComposing: true });
  t.doc.dispatch('keydown', ime);
  assert.strictEqual(t.byId['nav-more-menu'].hidden, false);

  // Regular Escape closes, restores focus, and pops history.
  const esc = t.keyEvent('Escape');
  t.doc.dispatch('keydown', esc);
  assert.strictEqual(esc.prevented, true);
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.byId['nav-more-menu'].classList.contains('is-open'), false);
  assert.strictEqual(t.byId['nav-more-backdrop'].classList.contains('is-open'), false);
  t.finishTransition();
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.byId['nav-more-backdrop'].hidden, true);
  assert.strictEqual(t.byId['nav-more'].getAttribute('aria-expanded'), 'false');
  assert.strictEqual(t.doc.activeElement, t.byId['nav-more']);
  assert.strictEqual(t.getBackCalls(), 1);

  // Outside pointerdown closes too.
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', { target: { closest: () => null } });
  assert.strictEqual(t.isOpen(), false);
  t.finishTransition();
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 2);
});

test('choosing settings refocuses #nav-more before the click bubbles, and choosing another view lets go() replace history', () => {
  const t = setupRailMore({ view: 'work', list: 'task', navView: 'work' });
  t.ctx.openRailMore();
  t.byId['nav-more-menu'].dispatch('click', {
    target: { closest: () => t.items[3] },
  }, { capture: true });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.doc.activeElement, t.byId['nav-more']);
  assert.strictEqual(t.getBackCalls(), 1);
  t.finishTransition();
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);

  // Navigating to 工程 does not call history.back() so go() can replace { adjRailMore: true }.
  t.ctx.openRailMore();
  t.byId['nav-more-menu'].dispatch('click', {
    target: { closest: () => t.items[1] },
  }, { capture: true });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 1);
  assert.strictEqual(t.history.state?.adjRailMore, true);
  t.finishTransition();
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
});

test('choosing 見張り while a watch is selected and pressing a sibling nav button do not race history.back()', () => {
  const t = setupRailMore({ view: 'board', list: 'task', navView: 'watch' });
  t.ctx.nav.watch = 'org/repo';
  t.ctx.openRailMore();
  t.byId['nav-more-menu'].dispatch('click', {
    target: { closest: () => t.items[2] },
  }, { capture: true });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 0, 'watchOpen() navigates when a watch is selected');
  t.finishTransition();

  // Pressing a sibling nav button that navigates (TODO) skips history.back() so go() replaces { adjRailMore: true }.
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'todo' } } : null) },
  });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 0);
  t.finishTransition();

  // Pressing a sibling nav button that stays on the current view (watch with no watch selected) pops normally.
  t.ctx.nav.watch = null;
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'watch' } } : null) },
  });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 1);
  t.finishTransition();
});

test('touch order pointerdown -> pointerup -> timer -> click on a sibling nav button never calls history.back()', async () => {
  const t = setupRailMore({ view: 'work', list: 'task', navView: 'work' });
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'todo' } } : null) },
  });
  t.doc.dispatch('pointerup', {});
  await new Promise(r => setTimeout(r, 10));
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 0, 'timer after pointerup must not pop history before touch click');
  assert.strictEqual(t.history.state?.adjRailMore, true, 'history marker stays for go() to replace on click');
});

test('pressing いまの仕事 while その他 is open avoids racing go() on a direct session and pops on adjFromList', () => {
  const t = setupRailMore({ view: 'work', list: 'task', navView: 'work' });
  const pressWork = () => t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'work' } } : null) },
  });

  // Direct session (no adjFromList): skip history.back() so mobileBackToList() -> go() replaces { adjRailMore: true }.
  t.ctx.nav.task = 't1';
  t.history.replaceState(null, '', '/?view=work&task=t1');
  t.ctx.openRailMore();
  pressWork();
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 0);
  assert.strictEqual(t.history.state?.adjRailMore, true);
  t.finishTransition();

  // Session opened from the list (adjFromList: true): pop the menu entry normally so mobileBackToList() pops adjFromList.
  t.history.replaceState({ adjFromList: true }, '', '/?view=work&task=t1');
  t.ctx.openRailMore();
  pressWork();
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 1);
  t.finishTransition();

  // List already shown (no nav.task): pop the menu entry normally.
  t.ctx.nav.task = null;
  t.history.replaceState(null, '', '/?view=work');
  t.ctx.openRailMore();
  pressWork();
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.getBackCalls(), 2);
});

test('bottom sheet drag follows finger, fades backdrop, resists upward pull, and closes on threshold or flick', () => {
  const t = setupRailMore();
  const menu = t.byId['nav-more-menu'];
  const backdrop = t.byId['nav-more-backdrop'];
  t.ctx.openRailMore();
  t.finishTransition();

  // Upward pull applies gentle resistance and keeps backdrop at full opacity.
  const s1 = t.touchEvent(200, 700);
  menu.dispatch('touchstart', s1);
  assert.strictEqual(s1.stopped, true);
  t.advanceTime(16);
  const m1 = t.touchEvent(200, 620);
  menu.dispatch('touchmove', m1);
  assert.strictEqual(m1.prevented, true);
  assert.strictEqual(menu.style.transform, 'translate3d(0, -20.0px, 0)');
  assert.strictEqual(backdrop.style.opacity, '1.000');

  // Release without downward offset springs back open.
  menu.dispatch('touchend', t.touchEvent(200, 620));
  assert.strictEqual(t.isOpen(), true);
  assert.strictEqual(menu.style.transform, '');
  assert.strictEqual(menu.classList.contains('is-open'), true);
  assert.strictEqual(t.getBackCalls(), 0);
  t.finishTransition();

  // Slow small downward drag (< 30% of 280px = 84px) springs back open.
  menu.dispatch('touchstart', t.touchEvent(200, 700));
  t.advanceTime(200);
  menu.dispatch('touchmove', t.touchEvent(200, 750));
  assert.strictEqual(menu.style.transform, 'translate3d(0, 50.0px, 0)');
  assert.strictEqual(backdrop.style.opacity, (1 - 50 / 280).toFixed(3));
  menu.dispatch('touchend', t.touchEvent(200, 750));
  assert.strictEqual(t.isOpen(), true);
  assert.strictEqual(t.getBackCalls(), 0);
  t.finishTransition();

  // Fast downward flick (> 36px, >= 0.45 px/ms) closes even below 30% threshold.
  menu.dispatch('touchstart', t.touchEvent(200, 700));
  t.advanceTime(50);
  menu.dispatch('touchmove', t.touchEvent(200, 745)); // 45px in 50ms = 0.9 px/ms
  menu.dispatch('touchend', t.touchEvent(200, 745));
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(menu.classList.contains('is-open'), false);
  assert.strictEqual(backdrop.classList.contains('is-open'), false);
  assert.strictEqual(t.getBackCalls(), 1);
  t.finishTransition();
  assert.strictEqual(menu.hidden, true);
  assert.strictEqual(backdrop.hidden, true);
});

test('scrollable sheet items scroll normally until scrollTop is 0, while handle drags still close', () => {
  const t = setupRailMore();
  const menu = t.byId['nav-more-menu'];
  const itemsBox = t.byId['nav-more-items'];
  itemsBox.scrollHeight = 500;
  itemsBox.clientHeight = 200;
  itemsBox.scrollTop = 40;
  t.ctx.openRailMore();
  t.finishTransition();

  // Dragging down inside scrolled content does not hijack scroll.
  menu.dispatch('touchstart', t.touchEvent(200, 700));
  t.advanceTime(20);
  const mv = t.touchEvent(200, 760);
  menu.dispatch('touchmove', mv);
  assert.strictEqual(mv.prevented, false);
  assert.strictEqual(menu.classList.contains('is-dragging'), false);

  // Dragging down from the handle still closes even when scrolled.
  menu.dispatch('touchstart', t.touchEvent(200, 620, { fromHandle: true, inItems: false }));
  t.advanceTime(40);
  const mh = t.touchEvent(200, 740, { fromHandle: true, inItems: false });
  menu.dispatch('touchmove', mh);
  assert.strictEqual(mh.prevented, true);
  assert.strictEqual(menu.classList.contains('is-dragging'), true);
  menu.dispatch('touchend', t.touchEvent(200, 740, { fromHandle: true, inItems: false }));
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.doc.activeElement, t.byId['nav-more']);
  t.finishTransition();
  assert.strictEqual(menu.hidden, true);

  // Dragging down on the sheet title (outside #nav-more-items) also closes when scrolled.
  t.ctx.openRailMore();
  t.finishTransition();
  menu.dispatch('touchstart', t.touchEvent(200, 650, { inItems: false }));
  t.advanceTime(40);
  const mt = t.touchEvent(200, 780, { inItems: false });
  menu.dispatch('touchmove', mt);
  assert.strictEqual(mt.prevented, true);
  assert.strictEqual(menu.classList.contains('is-dragging'), true);
  menu.dispatch('touchend', t.touchEvent(200, 780, { inItems: false }));
  assert.strictEqual(t.isOpen(), false);
  t.finishTransition();
  assert.strictEqual(menu.hidden, true);

  // From scrollTop === 0, dragging down inside content closes the sheet.
  itemsBox.scrollTop = 0;
  t.ctx.openRailMore();
  t.finishTransition();
  menu.dispatch('touchstart', t.touchEvent(200, 700));
  t.advanceTime(40);
  menu.dispatch('touchmove', t.touchEvent(200, 820));
  menu.dispatch('touchend', t.touchEvent(200, 820));
  assert.strictEqual(t.isOpen(), false);
  t.finishTransition();
  assert.strictEqual(menu.hidden, true);
});

test('openRailMore reveals the focused item inside #nav-more-items without scrolling the page', () => {
  const t = setupRailMore();
  const itemsBox = t.byId['nav-more-items'];
  itemsBox.scrollHeight = 400;
  itemsBox.clientHeight = 120;
  itemsBox.scrollTop = 0;
  itemsBox.getBoundingClientRect = () => ({ top: 100, bottom: 220 });
  t.items[3].getBoundingClientRect = () => ({ top: 240, bottom: 288 });

  t.ctx.openRailMore({ focus: true, fromEnd: true });
  assert.strictEqual(t.doc.activeElement, t.items[3]);
  assert.strictEqual(itemsBox.scrollTop, 68);
  t.finishTransition();
  t.ctx.closeRailMore({ refocus: true, pop: true });

  // Reopening with a current item clipped above scrollTop scrolls it back up into view.
  t.items[0].setAttribute('aria-current', 'page');
  itemsBox.scrollTop = 80;
  t.items[0].getBoundingClientRect = () => ({ top: 60, bottom: 108 });
  t.ctx.openRailMore({ focus: true, fromEnd: false });
  assert.strictEqual(t.doc.activeElement, t.items[0]);
  assert.strictEqual(itemsBox.scrollTop, 40);
});

test('rapid reopen before stale popstate keeps sheet open and restores adjRailMore history entry', () => {
  const t = setupRailMore({ autoPop: false });
  t.ctx.openRailMore();
  t.finishTransition();
  assert.strictEqual(t.history.state?.adjRailMore, true);

  // Close calls history.back(); simulate async popstate not yet delivered.
  t.byId['nav-more-backdrop'].dispatch('click', { preventDefault: () => {} });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(t.doc.activeElement, t.byId['nav-more']);
  assert.strictEqual(t.getBackCalls(), 1);

  // Reopen before the stale popstate arrives.
  t.ctx.openRailMore();
  assert.strictEqual(t.isOpen(), true);

  // Stale popstate arrives with state=null: consumed, sheet stays open, and adjRailMore is re-pushed.
  const consumed = t.ctx.railMoreConsumePopstate(null, true);
  assert.strictEqual(consumed, true);
  assert.strictEqual(t.isOpen(), true);
  assert.strictEqual(t.history.state?.adjRailMore, true);

  // A subsequent real popstate closes the sheet normally.
  assert.strictEqual(t.ctx.railMoreConsumePopstate(null, true), false);
});

test('rapid reopen mid-close, backdrop click, immediate resize close, macOS app, and reduced motion stay consistent', () => {
  const t = setupRailMore();
  const menu = t.byId['nav-more-menu'];
  const backdrop = t.byId['nav-more-backdrop'];

  // Open, close via backdrop click, then reopen before transitionend.
  t.ctx.openRailMore();
  t.finishTransition();
  backdrop.dispatch('click', { preventDefault: () => {} });
  assert.strictEqual(t.isOpen(), false);
  assert.strictEqual(menu.classList.contains('is-closing'), true);
  assert.strictEqual(backdrop.classList.contains('is-open'), false);
  assert.strictEqual(t.getBackCalls(), 1);
  t.ctx.openRailMore();
  assert.strictEqual(t.isOpen(), true);
  assert.strictEqual(menu.classList.contains('is-closing'), false);
  assert.strictEqual(menu.classList.contains('is-open'), true);
  assert.strictEqual(backdrop.classList.contains('is-open'), true);

  // Resize past 720px uses immediate: true and leaves nothing hidden or animating.
  t.ctx.closeRailMore({ refocus: false, pop: true, immediate: true });
  assert.strictEqual(menu.hidden, true);
  assert.strictEqual(backdrop.hidden, true);
  assert.strictEqual(menu.classList.contains('is-animating'), false);
  assert.strictEqual(menu.classList.contains('is-open'), false);

  // macOS app shell keeps instant popup with no backdrop.
  const app = setupRailMore({ shell: 'app' });
  app.ctx.openRailMore();
  assert.strictEqual(app.byId['nav-more-menu'].hidden, false);
  assert.strictEqual(app.byId['nav-more-backdrop'].hidden, true);
  assert.strictEqual(app.byId['nav-more-menu'].classList.contains('is-animating'), false);
  app.ctx.closeRailMore({ refocus: true, pop: true });
  assert.strictEqual(app.byId['nav-more-menu'].hidden, true);

  // Reduced motion closes instantly without waiting for transitions.
  const calm = setupRailMore({ reducedMotion: true });
  calm.ctx.openRailMore();
  assert.strictEqual(calm.byId['nav-more-menu'].hidden, false);
  assert.strictEqual(calm.byId['nav-more-backdrop'].hidden, false);
  assert.strictEqual(calm.byId['nav-more-menu'].classList.contains('is-animating'), false);
  calm.ctx.closeRailMore({ refocus: true, pop: true });
  assert.strictEqual(calm.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(calm.byId['nav-more-backdrop'].hidden, true);
});
