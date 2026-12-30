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

function setupRailMore({ singleBoard = false, narrow = true, view = 'work', list = 'task', navView = 'work' } = {}) {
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
    'nav-more-menu': menu,
    'rail-more': wrap,
  };

  const docListeners = new Map();
  let dialogOpen = false;
  const doc = {
    activeElement: null,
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
    },
  };

  const ctx = vm.createContext({
    document: doc,
    history,
    location: { href: 'http://localhost/' },
    isNarrowViewport: () => narrow,
    view,
    nav: { list, view: navView },
  });
  vm.runInContext(readUi('rail-more.js'), ctx);

  return {
    ctx, doc, byId, items, history, historyStack,
    setDialogOpen: v => { dialogOpen = v; },
    getBackCalls: () => backCalls,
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
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.byId['nav-more'].getAttribute('aria-expanded'), 'false');
  assert.strictEqual(t.doc.activeElement, t.byId['nav-more']);
  assert.strictEqual(t.getBackCalls(), 1);

  // Outside pointerdown closes too.
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', { target: { closest: () => null } });
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 2);
});

test('choosing settings refocuses #nav-more before the click bubbles, and choosing another view lets go() replace history', () => {
  const t = setupRailMore({ view: 'work', list: 'task', navView: 'work' });
  t.ctx.openRailMore();
  t.byId['nav-more-menu'].dispatch('click', {
    target: { closest: () => t.items[3] },
  }, { capture: true });
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.doc.activeElement, t.byId['nav-more']);
  assert.strictEqual(t.getBackCalls(), 1);

  // Navigating to 工程 does not call history.back() so go() can replace { adjRailMore: true }.
  t.ctx.openRailMore();
  t.byId['nav-more-menu'].dispatch('click', {
    target: { closest: () => t.items[1] },
  }, { capture: true });
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 1);
  assert.strictEqual(t.history.state?.adjRailMore, true);
});

test('choosing 見張り while a watch is selected and pressing a sibling nav button do not race history.back()', () => {
  const t = setupRailMore({ view: 'board', list: 'task', navView: 'watch' });
  t.ctx.nav.watch = 'org/repo';
  t.ctx.openRailMore();
  t.byId['nav-more-menu'].dispatch('click', {
    target: { closest: () => t.items[2] },
  }, { capture: true });
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 0, 'watchOpen() navigates when a watch is selected');

  // Pressing a sibling nav button that navigates (TODO) skips history.back() so go() replaces { adjRailMore: true }.
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'todo' } } : null) },
  });
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 0);

  // Pressing a sibling nav button that stays on the current view (watch with no watch selected) pops normally.
  t.ctx.nav.watch = null;
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'watch' } } : null) },
  });
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 1);
});

test('touch order pointerdown -> pointerup -> timer -> click on a sibling nav button never calls history.back()', async () => {
  const t = setupRailMore({ view: 'work', list: 'task', navView: 'work' });
  t.ctx.openRailMore();
  t.doc.dispatch('pointerdown', {
    target: { closest: sel => (sel === '[data-action]' ? { dataset: { action: 'todo' } } : null) },
  });
  t.doc.dispatch('pointerup', {});
  await new Promise(r => setTimeout(r, 10));
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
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
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 0);
  assert.strictEqual(t.history.state?.adjRailMore, true);

  // Session opened from the list (adjFromList: true): pop the menu entry normally so mobileBackToList() pops adjFromList.
  t.history.replaceState({ adjFromList: true }, '', '/?view=work&task=t1');
  t.ctx.openRailMore();
  pressWork();
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 1);

  // List already shown (no nav.task): pop the menu entry normally.
  t.ctx.nav.task = null;
  t.history.replaceState(null, '', '/?view=work');
  t.ctx.openRailMore();
  pressWork();
  assert.strictEqual(t.byId['nav-more-menu'].hidden, true);
  assert.strictEqual(t.getBackCalls(), 2);
});
