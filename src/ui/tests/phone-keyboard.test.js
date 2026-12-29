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
  const match = src.match(/const scheduleFit = \(\) => \{[\s\S]*?\n  \};/);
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
