/* Pressing いまの仕事 in the bottom rail on a phone-width window (src/ui/main.js, src/ui/nav.js). Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const mainSrc = read('main.js');
const navSrc = read('nav.js');

const cut = (src, re) => {
  const m = src.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};

function makeHarness({ view = 'work', list = 'task', task = null, narrow = true, historyState = null } = {}) {
  const calls = [];
  const ctx = vm.createContext({
    view,
    nav: { board: 'all', view, list, task, pane: 'detail' },
    history: {
      state: historyState,
      back: () => calls.push(['back']),
    },
    isNarrowViewport: () => narrow,
    go: patch => calls.push(['go', JSON.parse(JSON.stringify(patch))]),
    syncNarrowPane: () => calls.push(['syncNarrowPane']),
    openForm: () => {},
    openReviewList: () => {},
    todoOpen: () => {},
    watchOpen: () => {},
    openWatchDialog: () => {},
    prefs: { railHidden: false },
    applyLayout: () => {},
    openSettings: () => {},
    requestNotifyFromDialog: () => {},
    openPalette: () => {},
    openTaskPanel: () => {},
    HUB_REF: 'hub:',
    pageHub: () => null,
    closeHandoverDialog: () => {},
    nudgeHub: () => {},
  });
  vm.runInContext([
    cut(navSrc, /^function mobileBackToList\(\) \{[\s\S]*?\n\}/m),
    cut(mainSrc, /^function openWorkList\(\) \{[\s\S]*?\n\}/m),
    cut(mainSrc, /^const ACTIONS = \{[\s\S]*?\n\};/m),
  ].join('\n'), ctx);
  return {
    calls,
    pressWork: () => vm.runInContext('ACTIONS.work()', ctx),
  };
}

test('on a phone with a session open from the list, pressing いまの仕事 goes back in history like the back button', () => {
  const h = makeHarness({ view: 'work', list: 'task', task: 't1', narrow: true, historyState: { adjFromList: true } });
  h.pressWork();
  assert.deepStrictEqual(h.calls, [['back']]);
});

test('on a phone with a session opened directly (no adjFromList), pressing いまの仕事 navigates to the list', () => {
  const h = makeHarness({ view: 'work', list: 'task', task: 't1', narrow: true, historyState: null });
  h.pressWork();
  assert.deepStrictEqual(h.calls, [['go', { board: 'all', view: 'work', list: 'task', task: null, pane: 'detail' }]]);
});

test('on a phone with the list already shown, pressing いまの仕事 does nothing', () => {
  const h = makeHarness({ view: 'work', list: 'task', task: null, narrow: true, historyState: { adjFromList: true } });
  h.pressWork();
  assert.deepStrictEqual(h.calls, []);
});

test('on a wide window with a session open, pressing いまの仕事 does nothing', () => {
  const h = makeHarness({ view: 'work', list: 'task', task: 't1', narrow: false, historyState: { adjFromList: true } });
  h.pressWork();
  assert.deepStrictEqual(h.calls, []);
});

test('from another view or from レビュー, pressing いまの仕事 navigates to the work list', () => {
  for (const init of [
    { view: 'todo', list: 'task', task: null, narrow: true },
    { view: 'board', list: 'task', task: 't1', narrow: true },
    { view: 'work', list: 'review', task: 'pr:a/b#1', narrow: true },
    { view: 'work', list: 'review', task: 'pr:a/b#1', narrow: false },
  ]) {
    const h = makeHarness(init);
    h.pressWork();
    assert.deepStrictEqual(h.calls, [['go', { board: 'all', view: 'work', list: 'task', task: null, pane: 'detail' }]]);
  }
});
