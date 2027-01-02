/* The board's keyboard shortcuts (src/ui/shortcuts.js), run with `node --test`. Only its pure first half is loaded: which keydown is which
   shortcut, and which row a move goes to. The second half reads the page and is covered by the source checks at the end. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const source = read('shortcuts.js');
const pure = source.split('/* ── drawing and keys ── */')[0];
assert.ok(pure.includes('function workMoveTarget'), 'the marker moved');

const ctx = vm.createContext({});
vm.runInContext(pure, ctx, { filename: 'shortcuts.js' });
const { boardShortcut, workMoveTarget, boardMoveHint } = ctx;
const plain = v => JSON.parse(JSON.stringify(v));

const k = (over = {}) => ({ type: 'keydown', key: '', code: '', metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...over });
const MAC_APP = { mac: true, app: true };

test('Cmd+1..9 is the Nth organisation, in the macOS app only', () => {
  assert.deepStrictEqual(plain(boardShortcut(k({ metaKey: true, key: '1', code: 'Digit1' }), MAC_APP)), { kind: 'org', n: 1, repeat: false });
  assert.strictEqual(boardShortcut(k({ metaKey: true, key: '9', code: 'Digit9' }), MAC_APP).n, 9);
  // A browser tab keeps Cmd+digit for its own tabs; other platforms have no organisation keys.
  assert.strictEqual(boardShortcut(k({ metaKey: true, key: '1', code: 'Digit1' }), { mac: true, app: false }), null);
  assert.strictEqual(boardShortcut(k({ ctrlKey: true, key: '1', code: 'Digit1' }), { mac: false, app: true }), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, key: '1', code: 'Digit1' }), { mac: false, app: true }), null);
});

test('the digit is read from the key code, so a layout that types digits with Shift still has Cmd+1..9', () => {
  // AZERTY: the key of Digit1 types '&' unshifted.
  assert.strictEqual(boardShortcut(k({ metaKey: true, key: '&', code: 'Digit1' }), MAC_APP).n, 1);
  assert.strictEqual(boardShortcut(k({ metaKey: true, key: '1', code: 'Numpad1' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, key: '0', code: 'Digit0' }), MAC_APP), null);
});

test('Cmd+digit with any other modifier is not an organisation key', () => {
  for (const extra of [{ shiftKey: true }, { altKey: true }, { ctrlKey: true }]) {
    assert.notStrictEqual(boardShortcut(k({ metaKey: true, code: 'Digit2', ...extra }), MAC_APP)?.kind, 'org');
  }
  assert.strictEqual(boardShortcut(k({ metaKey: true, shiftKey: true, code: 'Digit2' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, ctrlKey: true, code: 'Digit2' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ code: 'Digit2' }), MAC_APP), null);
});

test('Option+Cmd+1..9 is the Nth panel of the strip, on macOS, in the app or a browser tab', () => {
  for (const app of [true, false]) {
    for (let n = 1; n <= 9; n++) {
      assert.deepStrictEqual(plain(boardShortcut(k({ metaKey: true, altKey: true, key: '¡', code: `Digit${n}` }), { mac: true, app })), { kind: 'side', n, repeat: false });
    }
  }
  // Option types another character on the digit key, so the digit comes from the key code.
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, key: '1', code: 'Numpad1' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, key: '0', code: 'Digit0' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, key: '1' }), MAC_APP), null);
});

test('the strip\'s keys are macOS only, and need exactly Option and Cmd', () => {
  const press = over => boardShortcut(k({ metaKey: true, altKey: true, code: 'Digit1', ...over }), MAC_APP);
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, code: 'Digit1' }), { mac: false, app: true }), null);
  assert.strictEqual(boardShortcut(k({ ctrlKey: true, altKey: true, code: 'Digit1' }), { mac: false, app: false }), null);
  assert.strictEqual(press({ shiftKey: true }), null);
  assert.strictEqual(press({ ctrlKey: true }), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, code: 'Digit1' }), MAC_APP), null);
});

test('the strip\'s keys and the organisation keys are disjoint, and Option+Cmd+arrow is neither', () => {
  for (let n = 1; n <= 9; n++) {
    const org = boardShortcut(k({ metaKey: true, code: `Digit${n}` }), MAC_APP);
    const side = boardShortcut(k({ metaKey: true, altKey: true, code: `Digit${n}` }), MAC_APP);
    assert.deepStrictEqual([org.kind, side.kind], ['org', 'side']);
  }
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, key: 'ArrowDown' }), MAC_APP), null);
});

test('a held strip key is flagged, and an IME conversion or a keyup is not one', () => {
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, code: 'Digit1', repeat: true }), MAC_APP).repeat, true);
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, code: 'Digit1', isComposing: true }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, altKey: true, code: 'Digit1', keyCode: 229 }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ type: 'keyup', metaKey: true, altKey: true, code: 'Digit1' }), MAC_APP), null);
});

test('Option+Up/Down move, Option+Shift+Up/Down move to the unread; Alt is the modifier off macOS', () => {
  for (const mac of [true, false]) {
    const o = { mac, app: false };
    assert.deepStrictEqual(plain(boardShortcut(k({ altKey: true, key: 'ArrowDown' }), o)), { kind: 'move', dir: 1, unread: false, repeat: false });
    assert.deepStrictEqual(plain(boardShortcut(k({ altKey: true, key: 'ArrowUp' }), o)), { kind: 'move', dir: -1, unread: false, repeat: false });
    assert.deepStrictEqual(plain(boardShortcut(k({ altKey: true, shiftKey: true, key: 'ArrowDown' }), o)), { kind: 'move', dir: 1, unread: true, repeat: false });
    assert.deepStrictEqual(plain(boardShortcut(k({ altKey: true, shiftKey: true, key: 'ArrowUp' }), o)), { kind: 'move', dir: -1, unread: true, repeat: false });
  }
});

test('an arrow with another modifier set, or none, is not ours', () => {
  const o = MAC_APP;
  assert.strictEqual(boardShortcut(k({ key: 'ArrowDown' }), o), null);
  assert.strictEqual(boardShortcut(k({ shiftKey: true, key: 'ArrowDown' }), o), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, metaKey: true, key: 'ArrowDown' }), o), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, ctrlKey: true, key: 'ArrowUp' }), o), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, key: 'ArrowLeft' }), o), null);
});

test('keyup and IME conversion are not shortcuts; a held key is flagged', () => {
  assert.strictEqual(boardShortcut(k({ type: 'keyup', altKey: true, key: 'ArrowDown' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ type: 'keyup', metaKey: true, code: 'Digit1' }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, key: 'ArrowDown', isComposing: true }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, key: 'ArrowDown', keyCode: 229 }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ metaKey: true, code: 'Digit1', isComposing: true }), MAC_APP), null);
  assert.strictEqual(boardShortcut(k({ altKey: true, key: 'ArrowDown', repeat: true }), MAC_APP).repeat, true);
});

test('the hint names the keys by platform', () => {
  assert.match(boardMoveHint(true).text, /⌥↑ \/ ⌥↓/);
  assert.match(boardMoveHint(true).text, /⌥⇧↑ \/ ⌥⇧↓/);
  assert.match(boardMoveHint(false).text, /Alt\+↑ \/ Alt\+↓/);
  assert.match(boardMoveHint(false).aria, /Alt\+Shift\+ArrowUp/);
});

/* A list as the page draws it: p = a session row, h = a hub chip or parent heading (not a session), u = an unread row. */
const list = (...cells) => cells.map(c => {
  const [kind, key] = c.split(':');
  return kind === 'h' ? { key: null, target: false, unread: false } : { key, target: true, unread: kind === 'u' };
});

test('a move goes to the next or previous row and stops at the ends', () => {
  const o = list('p:a', 'p:b', 'p:c');
  assert.strictEqual(workMoveTarget(o, 0, 1), 'b');
  assert.strictEqual(workMoveTarget(o, 1, 1), 'c');
  assert.strictEqual(workMoveTarget(o, 2, 1), null);
  assert.strictEqual(workMoveTarget(o, 2, -1), 'b');
  assert.strictEqual(workMoveTarget(o, 0, -1), null);
});

test('with nothing selected, Down goes to the first row and Up to the last', () => {
  const o = list('p:a', 'p:b', 'p:c');
  assert.strictEqual(workMoveTarget(o, -1, 1), 'a');
  assert.strictEqual(workMoveTarget(o, -1, -1), 'c');
  assert.strictEqual(workMoveTarget([], -1, 1), null);
});

test('the selection on a place that is not a session (a hub chip, a parent heading) moves to the row after or before it', () => {
  const o = list('p:a', 'h', 'p:b', 'p:c');
  assert.strictEqual(workMoveTarget(o, 1, 1), 'b');
  assert.strictEqual(workMoveTarget(o, 1, -1), 'a');
  const first = list('h', 'p:a', 'p:b');
  assert.strictEqual(workMoveTarget(first, 0, -1), null);
  assert.strictEqual(workMoveTarget(first, 0, 1), 'a');
});

test('a key drawn twice counts at its first place, and the selected row is never the answer', () => {
  // A band at the top and the tree below both draw x.
  const o = list('p:x', 'p:a', 'p:x', 'p:b');
  assert.strictEqual(workMoveTarget(o, 0, 1), 'a');
  assert.strictEqual(workMoveTarget(o, 2, 1), 'b');
  assert.strictEqual(workMoveTarget(o, 2, -1), 'a');
  assert.strictEqual(workMoveTarget(o, 3, -1), 'a');
  assert.strictEqual(workMoveTarget(list('p:x', 'p:x'), 0, 1), null);
});

test('an unread move goes to the next unread row, wraps, and skips the selected one', () => {
  const o = list('p:a', 'u:b', 'p:c', 'u:d');
  assert.strictEqual(workMoveTarget(o, 0, 1, true, true), 'b');
  assert.strictEqual(workMoveTarget(o, 1, 1, true, true), 'd');
  assert.strictEqual(workMoveTarget(o, 3, 1, true, true), 'b');
  assert.strictEqual(workMoveTarget(o, 1, -1, true, true), 'd');
  assert.strictEqual(workMoveTarget(o, 3, -1, true, true), 'b');
  assert.strictEqual(workMoveTarget(o, -1, 1, true, true), 'b');
  assert.strictEqual(workMoveTarget(o, -1, -1, true, true), 'd');
});

test('an unread move with no unread row, or only the selected one, has no answer', () => {
  assert.strictEqual(workMoveTarget(list('p:a', 'p:b'), 0, 1, true, true), null);
  assert.strictEqual(workMoveTarget(list('p:a', 'u:b', 'p:c'), 1, 1, true, true), null);
  assert.strictEqual(workMoveTarget(list('p:a', 'u:b', 'p:c'), 1, -1, true, true), null);
  // The selection is somewhere else and the one unread row is ahead (or behind) it.
  assert.strictEqual(workMoveTarget(list('p:a', 'u:b', 'p:c'), 2, 1, true, true), 'b');
});

test('without wrap an unread move stops at the ends like a plain one', () => {
  const o = list('u:a', 'p:b', 'u:c');
  assert.strictEqual(workMoveTarget(o, 2, 1, true, false), null);
  assert.strictEqual(workMoveTarget(o, 0, -1, true, false), null);
});

/* The second half reads the page: what it must keep is checked on the source. */
test('the terminal takes the shortcuts on macOS only, ahead of Shift+Enter', () => {
  const t = read('terminal.js');
  const at = t.indexOf("runBoardShortcut(e, { fromTerminal: true })");
  assert.ok(at > 0);
  assert.match(t.slice(t.lastIndexOf('\n', at), at), /IS_MAC &&/);
  assert.ok(at < t.indexOf('shiftEnterKey(e)', at - 400));
});

test('the page handler leaves a key a terminal took, and runs the shortcut otherwise', () => {
  const m = read('main.js');
  const head = m.match(/^[\s\S]*?(?=\nfunction setView)/)[0];
  const run = defaultPrevented => {
    const h = {};
    const calls = [];
    const outside = { closest: () => null, matches: () => false };
    const c = vm.createContext({
      document: { addEventListener: (t, fn) => { h[t] = fn; }, querySelector: () => null, activeElement: outside },
      isPaletteShortcut: () => false, runBoardShortcut: e => { calls.push(e); return true; },
    });
    vm.runInContext(head, c);
    h.keydown({ key: 'ArrowDown', altKey: true, target: outside, defaultPrevented });
    return calls.length;
  };
  assert.strictEqual(run(true), 0);
  assert.strictEqual(run(false), 1);
});

test('the strip\'s key does nothing where the strip is not shown, for a panel there is none of, or on a repeat, and from a terminal leaves the keyboard there', () => {
  assert.match(source, /const id = sideToolsOn\(\) \? sideToolsIdAt\(sc\.n\) : null;\s*if \(!id\) return null;/);
  assert.match(source, /return sc\.repeat \? \(\) => \{\} : \(\) => sideToolsToggle\(id, \{ focus: !fromTerminal \}\);/);
  assert.match(source, /closest\?\.\('\[role="dialog"\]:not\(\[hidden\]\)'\)\) return null;/);
  // It is checked after the dialog and the text field, which every shortcut honours.
  assert.ok(source.indexOf("sc.kind === 'side'") > source.indexOf("boardInTextField(e.target)"));
});

test('the shortcuts are not run for a text field, a dialog or the task panel shown as one', () => {
  assert.match(source, /querySelector\('dialog\[open\]'\) \|\| document\.body\.classList\.contains\('panel-pop'\)/);
  assert.match(source, /boardInTextField\(e\.target\)/);
  assert.match(source, /queueMicrotask\(act\)/);
});

test('the arrow handlers of the menus leave Option+arrow to the shortcuts, and only that', () => {
  const guard = 'if (e.altKey) return;';
  const count = (src, g) => src.split(g).length - 1;
  // The organisation menu is on every view: it gives the keys up only where they move between sessions.
  assert.strictEqual(count(read('org-switch.js'), 'if (e.altKey && boardMoveKeysOn()) return;'), 2);
  assert.strictEqual(count(read('my-work-repo-menu.js'), guard), 2);
  assert.match(read('work-term-view.js'), /if \(!box \|\| \(e\.altKey && boardMoveKeysOn\(\)\)\) return;/);
  // Cmd/Ctrl+arrow behave as before.
  for (const f of ['org-switch.js', 'my-work.js', 'my-work-rows.js', 'my-work-row-html.js', 'work-term-head.js', 'work-term-draw.js', 'my-work-repo-menu.js', 'work-term-view.js']) assert.ok(!read(f).includes('e.altKey || e.metaKey'));
});

test('the one-shot terminal focus expires when the keyboard goes outside a terminal', () => {
  assert.match(source, /addEventListener\('focusin'[\s\S]*?closest\?\.\('\.adj-terminal'\)\) workTerm\.focusFor = null/);
});

test('a slot that has a Markdown path handler gives its terminal one bound to the session and board it was mounted for, and another slot gives none', () => {
  const fn = read('task-panel.js').match(/^function syncTermSlot[\s\S]*?^}/m)[0];
  const mounts = [];
  const c = vm.createContext({
    boardTerminalReady: () => true, sessionInTmux: () => true,
    mountSessionTerminal: (_host, opts) => { mounts.push(opts); return {}; },
    disposeTermSlot: () => {},
  });
  vm.runInContext(fn, c);
  const got = [];
  const slot = extra => ({ host: () => ({}), base: () => '/b/acme', redraw: () => {}, taskId: null, term: null, focus: false, focusFor: null, ...extra });
  c.syncTermSlot(slot({ onMarkdownPath: f => got.push(f) }), 'b/s1', { id: 's1' }, 'term');
  mounts[0].onMarkdownPath('docs/a.md');
  assert.deepStrictEqual(JSON.parse(JSON.stringify(got)), [{ sessionId: 's1', base: '/b/acme', path: 'docs/a.md' }]);
  c.syncTermSlot(slot(), 'b/s1', { id: 's1' }, 'term');
  assert.strictEqual(mounts[1].onMarkdownPath, null);
});

test('the keyboard move asks for the terminal focus when xterm is ready, and a focus moved elsewhere meanwhile cancels it', () => {
  const fn = read('task-panel.js').match(/^function syncTermSlot[\s\S]*?^}/m)[0];
  const mounts = [];
  let coarse = false;
  const c = vm.createContext({
    boardTerminalReady: () => true, sessionInTmux: () => true,
    isCoarsePointer: () => coarse,
    mountSessionTerminal: (_host, opts) => { mounts.push(opts); return {}; },
    disposeTermSlot: () => {},
  });
  vm.runInContext(fn, c);
  const slot = () => ({ host: () => ({}), base: () => '', redraw: () => {}, taskId: null, term: null, focus: false, focusFor: 'b/s1' });
  // Still wanted when xterm is ready: focused, once.
  const a = slot();
  c.syncTermSlot(a, 'b/s1', { id: 's1' }, 'term');
  assert.strictEqual(typeof mounts[0].focus, 'function');
  assert.strictEqual(mounts[0].focus(), true);
  assert.strictEqual(a.focusFor, null);
  // The person put the keyboard elsewhere while it loaded (the focusin listener cleared it): not taken back.
  const b = slot();
  c.syncTermSlot(b, 'b/s1', { id: 's1' }, 'term');
  b.focusFor = null;
  assert.strictEqual(mounts[1].focus(), false);
  // Another session's mount does not get it.
  const d = slot();
  c.syncTermSlot(d, 'b/s2', { id: 's2' }, 'term');
  assert.strictEqual(d.focusFor, null);
  assert.strictEqual(mounts[2].focus(), false);
  // Asked for after the mount (a click sets it once the selection is drawn): still given when xterm is ready, once.
  const e = { ...slot(), focusFor: null };
  c.syncTermSlot(e, 'b/s1', { id: 's1' }, 'term');
  e.focusFor = 'b/s1';
  assert.strictEqual(mounts[3].focus(), true);
  assert.strictEqual(e.focusFor, null);
  assert.strictEqual(mounts[3].focus(), false);
  // The slot's own last word: a dialog or a text field holds the keyboard, so it is not taken, and the wish is spent.
  const f = { ...slot(), mayFocus: () => false };
  c.syncTermSlot(f, 'b/s1', { id: 's1' }, 'term');
  assert.strictEqual(mounts[4].focus(), false);
  assert.strictEqual(f.focusFor, null);
  // A slot that always focuses (the task panel's) focuses on fine pointers and skips on coarse ones.
  const g = { ...slot(), focus: true, focusFor: null };
  c.syncTermSlot(g, 'b/s1', { id: 's1' }, 'term');
  assert.strictEqual(typeof mounts[5].focus, 'function');
  assert.strictEqual(mounts[5].focus(), true);
  coarse = true;
  assert.strictEqual(mounts[5].focus(), false);
});

test('a terminal handle says whether it could focus, so a click on a row whose terminal is still loading leaves it to the mount', () => {
  assert.match(read('terminal.js'), /focus\(\) \{\n\s*if \(!term\) return false;\n\s*term\.focus\(\);\n\s*return true;\n\s*\}/);
});

test('a row chosen with a click or Enter asks for its terminal focus; the arrow keys only select', () => {
  const myWork = read('my-work.js');
  const click = myWork.match(/^wk\('wk-list'\)\.addEventListener\('click'[\s\S]*?^\}\);/m)[0];
  assert.match(click, /work\.hubsByKey\.get\(b\.dataset\.wkHub\);\n\s*return c && workChooseRow\(c\);/);
  assert.match(click, /work\.rowsByKey\.get\(b\.dataset\.wk\);\n\s*return r && workChooseRow\(r\);/);
  // The keyboard's move between rows selects without asking (shortcuts.js), unless it came from the terminal.
  assert.doesNotMatch(source, /workChooseRow/);
  const fn = myWork.match(/^function workChooseRow[\s\S]*?^}/m)[0];
  const may = read('work-term-draw.js').match(/^function workTermMayTakeFocus[\s\S]*?^}/m)[0];
  const run = (workTerm, mayFocus = true, chat = false) => {
    const c = vm.createContext({ work: { autoSeenKey: null }, workCheckVisibleSeen() {}, queueMicrotask() {}, workTerm, selected: [], document: {}, dialogStack: { isOpen: () => !mayFocus } });
    c.selectWorkRow = r => c.selected.push(r);
    c.personaChatTakeFocus = () => chat;
    vm.runInContext(`${may}\n${fn}`, c);
    c.workTermMayTakeFocus = () => mayFocus;
    return c;
  };
  const row = { board: 'b', s: { id: 's1' } };
  // Another session's terminal is up: the wish waits for this one's mount.
  const t1 = { taskId: 'b/s0', term: { focus: () => true }, ended: null, focusFor: null };
  run(t1).workChooseRow(row);
  assert.strictEqual(t1.focusFor, 'b/s1');
  // This session's terminal is up (the row was already selected): focused now, and the wish is spent.
  let focused = 0;
  const t2 = { taskId: 'b/s1', term: { focus: () => { focused++; return true; } }, ended: null, focusFor: null };
  run(t2).workChooseRow(row);
  assert.strictEqual(focused, 1);
  assert.strictEqual(t2.focusFor, null);
  // Its chat is in the terminal's place: that takes the keyboard.
  const t6 = { taskId: 'b/s1', term: { focus: () => { focused++; return true; } }, ended: null, focusFor: null };
  run(t6, true, true).workChooseRow(row);
  assert.strictEqual(focused, 1);
  assert.strictEqual(t6.focusFor, null);
  // Still loading: left to the mount.
  const t3 = { taskId: 'b/s1', term: { focus: () => false }, ended: null, focusFor: null };
  run(t3).workChooseRow(row);
  assert.strictEqual(t3.focusFor, 'b/s1');
  // A dialog is open: not taken now.
  focused = 0;
  const t4 = { taskId: 'b/s1', term: { focus: () => { focused++; return true; } }, ended: null, focusFor: null };
  run(t4, false).workChooseRow(row);
  assert.strictEqual(focused, 0);
  // A row with no session asks for nothing, and is still selected.
  const t5 = { taskId: null, term: null, ended: null, focusFor: null };
  const c5 = run(t5);
  c5.workChooseRow({ board: 'b', s: null });
  assert.strictEqual(t5.focusFor, null);
  assert.strictEqual(c5.selected.length, 1);
});

test('the terminal takes the keyboard only from nothing, the chosen row or a terminal, and never over a dialog', () => {
  const may = read('work-term-draw.js').match(/^function workTermMayTakeFocus[\s\S]*?^}/m)[0];
  const body = { tag: 'body' };
  const c = vm.createContext({ document: { body, activeElement: body }, dialogStack: { isOpen: () => false } });
  vm.runInContext(may, c);
  const el = hit => ({ closest: sel => (hit && sel.split(',').map(x => x.trim()).includes(hit) ? {} : null) });
  assert.strictEqual(c.workTermMayTakeFocus(null, false), true);
  assert.strictEqual(c.workTermMayTakeFocus(body, false), true);
  assert.strictEqual(c.workTermMayTakeFocus(el('#wk-list .wk-row[data-wk]'), false), true);
  assert.strictEqual(c.workTermMayTakeFocus(el('#wk-list [data-wk-hub]'), false), true);
  assert.strictEqual(c.workTermMayTakeFocus(el('.adj-terminal'), false), true);
  // A text field, a menu item, anything else.
  assert.strictEqual(c.workTermMayTakeFocus(el(null), false), false);
  assert.strictEqual(c.workTermMayTakeFocus(body, true), false);
});

test('a terminal mounted with a focus function asks it just before focusing', () => {
  assert.match(read('terminal.js'), /if \(typeof focus === 'function' \? focus\(\) : focus\) term\.focus\(\);/);
});
