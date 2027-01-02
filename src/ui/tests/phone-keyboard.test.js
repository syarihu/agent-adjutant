/* Phone on-screen keyboard handling: viewport meta, keeping the hidden terminal's size, keeping the chat scrolled to the end, and
   keeping the request dialog's input within the viewport height. Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const uiDir = path.join(__dirname, '..');
const readUi = name => fs.readFileSync(path.join(uiDir, name), 'utf8');

test('viewport meta enables interactive-widget=resizes-content', () => {
  const head = readUi('page-head.html');
  assert.match(head, /<meta\s+name="viewport"\s+content="[^"]*\binteractive-widget=resizes-content\b[^"]*"/);
});

test('request dialog input height is bounded by the viewport height', () => {
  const css = readUi('request-dialog.css');
  assert.match(css, /\.req-input:focus,\s*\.req-input:not\(:placeholder-shown\)\s*\{\s*height:\s*min\(220px,\s*40vh\)/);
});

test('terminal scheduleFit skips fitting while the container is inert and fits once inert is removed', () => {
  const src = readUi('terminal.js');
  const match = src.match(/const fittable = [\s\S]*?const scheduleFit = \(\) => \{[\s\S]*?\n  \};/);
  assert.ok(match, 'scheduleFit not found in terminal.js');

  let fits = 0;
  let inert = true;
  const frames = [];
  const ctx = vm.createContext({
    frame: 0,
    disposed: false,
    fit: { fit: () => { fits++; } },
    container: {
      clientWidth: 400,
      clientHeight: 300,
      hasAttribute: name => name === 'inert' && inert,
    },
    requestAnimationFrame: fn => { frames.push(fn); return frames.length; },
  });
  vm.runInContext(`${match[0]}\nthis.scheduleFit = scheduleFit;`, ctx);
  const runFrames = () => { while (frames.length) frames.shift()(); };

  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 0, 'must not fit while inert');

  inert = false;
  ctx.scheduleFit();
  runFrames();
  assert.strictEqual(fits, 1, 'must fit once inert is cleared');
});

test('pcSetInert toggles inert on the hidden terminal elements and refits when leaving inert', () => {
  const src = readUi('persona-chat-view.js');
  const match = src.match(/function pcSetInert\(on\) \{[\s\S]*?\n\}/);
  assert.ok(match, 'pcSetInert not found in persona-chat-view.js');

  const attrs = new Map();
  let fits = 0;
  const workTerm = { ended: null, term: { fit: () => { fits++; } } };
  const ctx = vm.createContext({
    wk: id => ({
      hasAttribute: name => attrs.get(`${id}:${name}`) === true,
      toggleAttribute: (name, on) => attrs.set(`${id}:${name}`, on),
    }),
    workTerm,
  });
  vm.runInContext(match[0], ctx);

  ctx.pcSetInert(false);
  assert.strictEqual(fits, 0, 'clearing inert when already not inert must not refit');

  ctx.pcSetInert(true);
  assert.strictEqual(attrs.get('wk-term-host:inert'), true);
  assert.strictEqual(attrs.get('wk-term-fabs:inert'), true);
  assert.strictEqual(attrs.get('wk-term-persona:inert'), true);
  assert.strictEqual(fits, 0, 'entering inert must not refit');

  workTerm.ended = 1000;
  ctx.pcSetInert(false);
  assert.strictEqual(attrs.get('wk-term-host:inert'), false);
  assert.strictEqual(fits, 0, 'ended terminal must not refit');

  ctx.pcSetInert(true);
  workTerm.ended = null;
  ctx.pcSetInert(false);
  assert.strictEqual(fits, 1, 'leaving inert must refit live terminal');
});

test('pcKeepBottomOnResize keeps the end in view only when reading at the end without a popover', () => {
  const src = readUi('persona-chat-view.js');
  const match = src.match(/function pcKeepBottomOnResize\(\) \{[\s\S]*?\n\}/);
  assert.ok(match, 'pcKeepBottomOnResize not found in persona-chat-view.js');

  const list = { scrollTop: 120, scrollHeight: 900 };
  const ctx = vm.createContext({
    pcShell: { stickBottom: true, pop: null },
    pcEl: () => ({ querySelector: sel => (sel === '.pc-list' ? list : null) }),
  });
  vm.runInContext(match[0], ctx);

  ctx.pcKeepBottomOnResize();
  assert.strictEqual(list.scrollTop, 900, 'scrolls to bottom when stickBottom is true');

  list.scrollTop = 200;
  ctx.pcShell.stickBottom = false;
  ctx.pcKeepBottomOnResize();
  assert.strictEqual(list.scrollTop, 200, 'keeps reading place when scrolled up');

  ctx.pcShell.stickBottom = true;
  ctx.pcShell.pop = 'x:1';
  ctx.pcKeepBottomOnResize();
  assert.strictEqual(list.scrollTop, 200, 'holds still while a mention popover is open');
});

test('isCoarsePointer reads matchMedia("(pointer: coarse)") and personaChatCoarsePointer reuses it', () => {
  const utilSrc = readUi('util.js');
  const chatSrc = readUi('persona-chat.js');
  assert.match(chatSrc, /const personaChatCoarsePointer = isCoarsePointer;/);
  const helper = utilSrc.match(/^const isCoarsePointer = [^\n]+;/m);
  assert.ok(helper, 'isCoarsePointer not found in util.js');

  for (const coarse of [false, true]) {
    const ctx = vm.createContext({
      matchMedia: q => ({ matches: coarse && q === '(pointer: coarse)' }),
    });
    vm.runInContext(`${helper[0]}\nthis.isCoarsePointer = isCoarsePointer;`, ctx);
    assert.strictEqual(ctx.isCoarsePointer(), coarse);
  }
  const noMedia = vm.createContext({});
  vm.runInContext(`${helper[0]}\nthis.isCoarsePointer = isCoarsePointer;`, noMedia);
  assert.strictEqual(noMedia.isCoarsePointer(), false);
});

test('terminal host elements have tabindex="-1" so coarse-pointer focus can land without opening a keyboard', () => {
  const body = readUi('page-body.html');
  assert.match(body, /<div class="tp-term-host" id="tp-term-host" tabindex="-1"><\/div>/);
  assert.match(body, /<div class="tp-term-host" id="wk-term-host" tabindex="-1"><\/div>/);
  assert.match(body, /<div class="tp-term-ph" id="tp-term-ph" tabindex="-1" hidden><\/div>/);
  assert.match(body, /<div class="tp-term-ph" id="wk-term-ph" tabindex="-1"><\/div>/);
});

test('pcMountOrUpdate focuses .pc-list instead of .pc-input on coarse pointers', () => {
  const src = readUi('persona-chat-view.js');
  const match = src.match(/function pcMountOrUpdate\([\s\S]*?\n\}/);
  assert.ok(match, 'pcMountOrUpdate not found in persona-chat-view.js');
  const take = src.match(/function personaChatTakeFocus\([\s\S]*?\n\}/);
  assert.ok(take, 'personaChatTakeFocus not found in persona-chat-view.js');

  const run = (coarse, { press = true, active = { tagName: 'BODY' }, workTerm = {} } = {}) => {
    const focused = [];
    const box = { disabled: false, value: '', focus: opts => focused.push(['input', opts]), getAttribute: () => null, setAttribute() {}, classList: { toggle() {} } };
    const list = { focus: opts => focused.push(['list', opts]) };
    const pc = {
      dataset: { key: 'b/s1' },
      getAttribute: () => '',
      setAttribute() {},
      querySelector: sel => (sel === '.pc-input' ? box : sel === '.pc-list' ? list : null),
    };
    const root = {
      innerHTML: '',
      querySelector: sel => (sel === '.pc' ? pc : sel === '.pc-input' ? box : sel === '.pc-list' ? list : null),
    };
    const ctx = vm.createContext({
      PC_ID: 'pc',
      pcAvail: { key: 'b/s1', board: 'b', sessionId: 's1', s: { present: true }, persona: { name: 'きつね' }, name: 'きつね' },
      pcShell: null,
      pcPollGen: 0,
      workTerm,
      pcShownKey: null,
      document: { activeElement: active },
      pcEl: () => root,
      wk: id => (id === 'wk-term-chat' ? root : null),
      isCoarsePointer: () => coarse,
      pcStopPoll() {},
      personaChatShellHtml: () => '',
      workSendDrafts: new Map(),
      pcSetInert() {},
      stateNow: () => ({}),
      STATE_LABEL: {},
      sessionState: () => 'done',
      restingState: () => 'done',
      personaChatLabel: n => n,
      pcSyncComposerHint() {},
      workSending: false,
      pcSyncSend() {},
      personaChatSuggestionEligible: () => false,
      pcCurrentWhy: () => '',
      pcInvalidateSuggestion() {},
      pcSetSuggestion() {},
      pcSyncTopPad() {},
      pcSkillSync() {},
      pcSkillMaxHeight() {},
      pcRenderList() {},
      pcPollNow() {},
    });
    vm.runInContext(`${match[0]}\n${take[0]}`, ctx);
    ctx.pcMountOrUpdate({ fromSelection: true, focusComposer: press });
    return focused;
  };

  assert.deepStrictEqual(JSON.parse(JSON.stringify(run(false))), [['input', { preventScroll: true }]]);
  assert.deepStrictEqual(JSON.parse(JSON.stringify(run(true))), [['list', { preventScroll: true }]]);
  // A selection leaves the keyboard on the row, unless the row was chosen and so asked for the terminal's (`focusFor`).
  const row = { tagName: 'BUTTON' };
  assert.deepStrictEqual(run(false, { press: false, active: row }), []);
  const asked = { focusFor: 'b/s1', mayFocus: () => true };
  assert.strictEqual(run(false, { press: false, active: row, workTerm: asked })[0][0], 'input');
  assert.strictEqual(asked.focusFor, null);
  assert.deepStrictEqual(run(false, { press: false, active: row, workTerm: { focusFor: 'b/s1', mayFocus: () => false } }), []);
});

test('personaChatClose focuses #wk-term-host instead of calling terminal.focus() on coarse pointers', () => {
  const src = readUi('persona-chat-view.js');
  const match = src.match(/function personaChatClose\(\) \{[\s\S]*?\n\}/);
  assert.ok(match, 'personaChatClose not found in persona-chat-view.js');

  const run = coarse => {
    const focused = [];
    const ctx = vm.createContext({
      pcShell: { key: 'b/s1' },
      pcClosedKey: null,
      pcUnmountShell() {},
      pcRedrawHead() {},
      pcSwitchMotion() {},
      workTerm: { ended: null, term: { focus: () => focused.push('term') } },
      wk: id => (id === 'wk-term-host' ? { focus: opts => focused.push(['host', opts]) } : null),
      isCoarsePointer: () => coarse,
    });
    vm.runInContext(match[0], ctx);
    ctx.personaChatClose();
    return focused;
  };

  assert.deepStrictEqual(JSON.parse(JSON.stringify(run(false))), ['term']);
  assert.deepStrictEqual(JSON.parse(JSON.stringify(run(true))), [['host', { preventScroll: true }]]);
});

test('workTermMayTakeFocus and workChooseRow do not focus or queue late focus on coarse pointers', () => {
  const may = readUi('work-term-draw.js').match(/^function workTermMayTakeFocus[\s\S]*?^}/m)[0];
  const choose = readUi('my-work.js').match(/^function workChooseRow[\s\S]*?^}/m)[0];
  const body = { tag: 'BODY' };

  const cMay = vm.createContext({
    document: { body, activeElement: body },
    dialogStack: { isOpen: () => false },
    isCoarsePointer: () => true,
  });
  vm.runInContext(may, cMay);
  assert.strictEqual(cMay.workTermMayTakeFocus(body, false), false);
  assert.strictEqual(cMay.workTermMayTakeFocus(body, false, false), true);

  for (const chatOpen of [false, true]) {
    const focused = [];
    const workTerm = { taskId: 'b/s1', term: { focus: () => { focused.push('term'); return true; } }, ended: null, focusFor: 'b/s1' };
    const cChoose = vm.createContext({
      work: { autoSeenKey: null },
      workCheckVisibleSeen() {},
      queueMicrotask() {},
      workTerm,
      selectWorkRow() {},
      isCoarsePointer: () => true,
      document: { querySelector: sel => (chatOpen && sel === '#wk-term-chat .pc' ? {} : null) },
      wk: id => (id === 'wk-term-host' ? { focus: opts => focused.push(['host', opts]) } : id === 'wk-term-ph' ? { hidden: true } : null),
    });
    vm.runInContext(choose, cChoose);
    cChoose.workChooseRow({ board: 'b', s: { id: 's1' } });
    assert.strictEqual(workTerm.focusFor, null);
    assert.deepStrictEqual(JSON.parse(JSON.stringify(focused)), chatOpen ? [] : [['host', { preventScroll: true }]]);
  }

  // When the placeholder covers the terminal host, focus lands on a visible placeholder control (or the placeholder itself).
  for (const hasBtn of [true, false]) {
    const focused = [];
    const btn = { focus: opts => focused.push(['ph-btn', opts]) };
    const ph = { hidden: false, querySelector: sel => (hasBtn && sel === 'button:not(:disabled)' ? btn : null), focus: opts => focused.push(['ph', opts]) };
    const workTerm = { taskId: null, term: null, ended: null, focusFor: 'b/s1' };
    const cChoose = vm.createContext({
      work: { autoSeenKey: null },
      workCheckVisibleSeen() {},
      queueMicrotask() {},
      workTerm,
      selectWorkRow() {},
      isCoarsePointer: () => true,
      document: { querySelector: () => null },
      wk: id => (id === 'wk-term-ph' ? ph : id === 'wk-term-host' ? { focus: opts => focused.push(['host', opts]) } : null),
    });
    vm.runInContext(choose, cChoose);
    cChoose.workChooseRow({ board: 'b', s: { id: 's1' } });
    assert.strictEqual(workTerm.focusFor, null);
    assert.deepStrictEqual(JSON.parse(JSON.stringify(focused)), [[hasBtn ? 'ph-btn' : 'ph', { preventScroll: true }]]);
  }
});

test('drawTaskPanelNow reveal branch and workTermAskClick check action avoid focusing the terminal on coarse pointers', () => {
  const panelSrc = readUi('task-panel.js');
  assert.match(panelSrc, /if \(reveal && panelTerm\.term\) \{[\s\S]*?if \(isCoarsePointer\(\)\) tp\('tp-term-host'\)\?\.focus\(\{ preventScroll: true \}\);\s*else panelTerm\.term\.focus\(\);/);
  const viewSrc = readUi('work-term-view.js');
  assert.match(viewSrc, /if \(b\.dataset\.wkAskAct === 'check'\) \{[\s\S]*?if \(!isCoarsePointer\(\)\) return workTerm\.term\?\.focus\(\);[\s\S]*?wk\('wk-term-ph'\)/);
});
