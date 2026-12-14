/* The pure half of the emulator panel (src/ui/emulator-side.js), run with `node --test`; the page's half is checked on its source at the end. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder });
for (const f of ['util.js', 'side-tools.js', 'emulator-side.js']) vm.runInContext(read(f), ctx, { filename: f });
const E = vm.runInContext(`({ emCleanAvds, emParseOverview, emPlaceholderId, emTabs, emRenames, emAddItems, emExtras, emStopConfirm, emLaunchError, emEmptyHtml, EM_FAST_POLL_MS, EM_ADD_LABEL, EM_KEYS, EM_EMPTY, EM_POLL_MS, emCanvasSize, emCleanList, emIds, emSameList, emLabels, emFitRect, emBadgeOf, emPointToUnit, emSizeMsg, emTouchMsg, emKeyMsg, emKeyWordOf, emTextMsg, emPasteMsg, emTypedMsg, EM_TYPED_KEYS, EM_TEXT_MAX_BYTES, EM_PASTE_MAX_BYTES,
  emStreamUrl, emParseNote, emCloseText, emCanReconnect, emPaneHtml, emKeyButtonsHtml })`, ctx);
const plain = v => JSON.parse(JSON.stringify(v));
const evil = '<img src=x onerror=alert(1)>';

test('the size asked for is the box in device pixels, whole, and nothing for a box that is not laid out', () => {
  assert.deepStrictEqual(plain(E.emCanvasSize(300.4, 600.6, 2)), { w: 601, h: 1201 });
  assert.deepStrictEqual(plain(E.emCanvasSize(300, 600, 1)), { w: 300, h: 600 });
  assert.deepStrictEqual(plain(E.emCanvasSize(300, 600, 0)), { w: 300, h: 600 }, 'a ratio that is not one is 1');
  assert.deepStrictEqual(plain(E.emCanvasSize(300, 600, NaN)), { w: 300, h: 600 });
  assert.strictEqual(E.emCanvasSize(0, 600, 2), null);
  assert.strictEqual(E.emCanvasSize(0.1, 0.1, 1), null);
  assert.strictEqual(E.emCanvasSize(undefined, 5, 1), null);
});

test('the list is read for its shape only: an id the server could not have made, a repeat and a name that is not text are dealt with', () => {
  const list = E.emCleanList([
    { id: '5554-Pixel_10', name: 'Pixel 10', controllable: true },
    { id: '5554-Pixel_10', name: 'again', controllable: true },
    { id: '../etc', name: 'x', controllable: true },
    { id: 'a b', name: 'x' },
    { id: 7 },
    null,
    { id: 'pid42', name: '  ', controllable: 'yes' },
    { id: 'x'.repeat(65) },
  ]);
  assert.deepStrictEqual(plain(list), [
    { id: '5554-Pixel_10', name: 'Pixel 10', controllable: true, avd: null, kind: 'emulator', reason: '' },
    { id: 'pid42', name: 'pid42', controllable: false, avd: null, kind: 'emulator', reason: '' },
  ]);
  assert.deepStrictEqual(plain(E.emCleanList({ id: 'a' })), []);
  assert.deepStrictEqual(plain(E.emCleanList(undefined)), []);
  assert.deepStrictEqual(plain(E.emIds(list)), ['5554-Pixel_10', 'pid42']);
});

test('two lists are the same when the tabs, names and controllability are', () => {
  const a = [{ id: 'a', name: 'A', controllable: true }];
  assert.strictEqual(E.emSameList(a, [{ id: 'a', name: 'A', controllable: true }]), true);
  assert.strictEqual(E.emSameList(a, [{ id: 'a', name: 'B', controllable: true }]), false);
  assert.strictEqual(E.emSameList(a, [{ id: 'a', name: 'A', controllable: false }]), false);
  assert.strictEqual(E.emSameList(a, []), false);
});

test('two emulators of the same name are told apart by their ids in the tab', () => {
  const labels = E.emLabels([{ id: '5554-P', name: 'Pixel', controllable: true }, { id: '5556-P', name: 'Pixel', controllable: true }, { id: 'x', name: 'Other', controllable: true }]);
  assert.strictEqual(labels.get('5554-P'), 'Pixel（5554-P）');
  assert.strictEqual(labels.get('5556-P'), 'Pixel（5556-P）');
  assert.strictEqual(labels.get('x'), 'Other');
});

test('the picture is fitted in the box with its proportions, centred', () => {
  // A tall picture in a wide box: bars at the sides.
  assert.deepStrictEqual(plain(E.emFitRect(400, 300, 100, 200)), { x: 125, y: 0, w: 150, h: 300 });
  // A wide picture in a tall box: bars over and under.
  assert.deepStrictEqual(plain(E.emFitRect(300, 400, 200, 100)), { x: 0, y: 125, w: 300, h: 150 });
  assert.deepStrictEqual(plain(E.emFitRect(200, 400, 100, 200)), { x: 0, y: 0, w: 200, h: 400 });
  for (const bad of [[0, 1, 1, 1], [1, 1, 0, 1], [-1, 1, 1, 1], [NaN, 1, 1, 1]]) assert.deepStrictEqual(plain(E.emFitRect(...bad)), { x: 0, y: 0, w: 0, h: 0 });
});

test('a pointer is mapped onto the picture, not onto the canvas: the bars beside it are not the screen', () => {
  // The box is at (10, 20) on the page, 400 by 300; a 100 by 200 picture fills x 135..285 of it.
  const rect = { left: 10, top: 20, width: 400, height: 300 };
  const at = (x, y, opts) => E.emPointToUnit(rect, 100, 200, x, y, opts);
  assert.deepStrictEqual(plain(at(10 + 125 + 75, 20 + 150)), { x: 0.5, y: 0.5 });
  assert.deepStrictEqual(plain(at(10 + 125, 20)), { x: 0, y: 0 }, 'the corner is on it');
  assert.deepStrictEqual(plain(at(10 + 275, 20 + 300)), { x: 1, y: 1 });
  assert.strictEqual(at(10 + 100, 20 + 150), null, 'the bar on the left');
  assert.strictEqual(at(10 + 300, 20 + 150), null, 'the bar on the right');
  assert.strictEqual(at(10 + 200, 19), null, 'above the box');
  assert.strictEqual(at(NaN, 5), null);
  // A drag that has left the picture means its nearest point.
  assert.deepStrictEqual(plain(at(0, 1000, { clamp: true })), { x: 0, y: 1 });
  assert.deepStrictEqual(plain(at(10 + 200, -50, { clamp: true })), { x: 0.5, y: 0 });
  // No picture yet is no point.
  assert.strictEqual(E.emPointToUnit(rect, 0, 0, 100, 100), null);
  // A wide picture, bars over and under.
  const wide = { left: 0, top: 0, width: 300, height: 400 };
  assert.deepStrictEqual(plain(E.emPointToUnit(wide, 200, 100, 150, 200)), { x: 0.5, y: 0.5 });
  assert.strictEqual(E.emPointToUnit(wide, 200, 100, 150, 50), null);
});

test('the messages are the ones the server reads, and a bad phase, key or point is not sent', () => {
  assert.deepStrictEqual(plain(JSON.parse(E.emSizeMsg(270.4, 606.6))), { type: 'size', w: 270, h: 607 });
  assert.deepStrictEqual(plain(JSON.parse(E.emSizeMsg(0, -3))), { type: 'size', w: 1, h: 1 });
  assert.deepStrictEqual(plain(JSON.parse(E.emTouchMsg('down', 0.25, 0.5))), { type: 'touch', phase: 'down', x: 0.25, y: 0.5 });
  for (const phase of ['down', 'move', 'up', 'cancel']) assert.ok(E.emTouchMsg(phase, 0, 0));
  assert.deepStrictEqual(plain(JSON.parse(E.emTouchMsg('move', 2, -1))), { type: 'touch', phase: 'move', x: 1, y: 0 }, 'clamped');
  assert.strictEqual(E.emTouchMsg('hover', 0, 0), null);
  assert.strictEqual(E.emTouchMsg('down', NaN, 0), null);
  assert.strictEqual(E.emTouchMsg('down', '0.5', 0), null);
  for (const key of ['back', 'home', 'recents']) assert.deepStrictEqual(plain(JSON.parse(E.emKeyMsg(key))), { type: 'key', key });
  for (const key of ['enter', 'backspace', 'delete', 'tab', 'left', 'right', 'up', 'down']) assert.deepStrictEqual(plain(JSON.parse(E.emKeyMsg(key))), { type: 'key', key });
  for (const key of ['power', 'GoHome', '', undefined, '__proto__', 'toString', 'Enter', 'ArrowLeft', 'paste']) assert.strictEqual(E.emKeyMsg(key), null, String(key));
});

test('a typed key is a word only without ctrl, meta, alt or shift and outside a composition', () => {
  for (const [key, word] of Object.entries({ Enter: 'enter', Backspace: 'backspace', Delete: 'delete', Tab: 'tab', ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down' })) {
    assert.strictEqual(E.emKeyWordOf({ key }), word, key);
    assert.ok(E.emKeyMsg(word), word);
  }
  for (const mod of ['ctrlKey', 'metaKey', 'altKey', 'shiftKey']) assert.strictEqual(E.emKeyWordOf({ key: 'Tab', [mod]: true }), null, mod);
  assert.strictEqual(E.emKeyWordOf({ key: 'Enter', isComposing: true }), null);
  assert.strictEqual(E.emKeyWordOf({ key: 'Enter', keyCode: 229 }), null);
  for (const key of ['a', 'Escape', 'F5', 'Home', '__proto__', 'toString', undefined]) assert.strictEqual(E.emKeyWordOf({ key }), null, String(key));
  assert.strictEqual(E.emKeyWordOf(null), null);
});

test('a text and a paste are messages up to their caps in UTF-8 bytes, and nothing past them or for what is not text', () => {
  assert.strictEqual(E.EM_TEXT_MAX_BYTES, 1024);
  assert.strictEqual(E.EM_PASTE_MAX_BYTES, 65536);
  assert.deepStrictEqual(plain(JSON.parse(E.emTextMsg('a日'))), { type: 'text', text: 'a日' });
  assert.deepStrictEqual(plain(JSON.parse(E.emPasteMsg('a\nb'))), { type: 'paste', text: 'a\nb' });
  // 341 three-byte characters and one ASCII one are 1024 bytes; one more character is over, though it is far fewer than 1024 characters.
  const atText = '日'.repeat(341) + 'a';
  assert.ok(E.emTextMsg(atText));
  assert.strictEqual(E.emTextMsg('日'.repeat(342)), null);
  assert.strictEqual(E.emTextMsg('a'.repeat(1025)), null);
  const atPaste = '日'.repeat(21845) + 'a';
  assert.ok(E.emPasteMsg(atPaste));
  assert.strictEqual(E.emPasteMsg('日'.repeat(21846)), null);
  for (const bad of ['', null, undefined, 5, {}, ['a']]) {
    assert.strictEqual(E.emTextMsg(bad), null);
    assert.strictEqual(E.emPasteMsg(bad), null);
    assert.strictEqual(E.emTypedMsg(bad), null);
  }
  // A text over the text cap goes as a paste; over that too, nothing.
  assert.strictEqual(JSON.parse(E.emTypedMsg('a')).type, 'text');
  assert.strictEqual(JSON.parse(E.emTypedMsg('日'.repeat(342))).type, 'paste');
  assert.strictEqual(E.emTypedMsg('日'.repeat(21846)), null);
});

test('the address is the page\'s own host, ws or wss as the page was, with the id and the token escaped', () => {
  assert.strictEqual(E.emStreamUrl({ protocol: 'http:', host: '127.0.0.1:4577' }, '5554-Pixel_10', { w: 270, h: 606 }, 'tok'),
    'ws://127.0.0.1:4577/api/emulators/screen?id=5554-Pixel_10&w=270&h=606&token=tok');
  assert.match(E.emStreamUrl({ protocol: 'https:', host: 'h' }, 'a', null, 't'), /^wss:\/\/h\/api\/emulators\/screen\?id=a&token=t$/);
  assert.ok(!E.emStreamUrl({ protocol: 'http:', host: 'h' }, 'a&b=c', null, 'x y&z').includes('&b=c'));
  assert.ok(E.emStreamUrl({ protocol: 'http:', host: 'h' }, 'a', null, 'x y&z').endsWith('token=x%20y%26z'));
});

test('the server\'s text messages are read, and anything else is ignored', () => {
  assert.deepStrictEqual(plain(E.emParseNote('{"type":"display","on":false}')), { type: 'display', on: false });
  assert.deepStrictEqual(plain(E.emParseNote('{"type":"display","on":true}')), { type: 'display', on: true });
  assert.deepStrictEqual(plain(E.emParseNote('{"type":"device","w":1080,"h":2424,"rotation":1}')), { type: 'device', w: 1080, h: 2424, rotation: 1 });
  assert.deepStrictEqual(plain(E.emParseNote('{"type":"device","w":1,"h":2}')), { type: 'device', w: 1, h: 2, rotation: 0 });
  for (const other of ['{"type":"display"}', '{"type":"display","on":"no"}', '{"type":"x"}', '[]', 'null', 'nope', '']) assert.strictEqual(E.emParseNote(other), null, other);
});

test('each close code of the server has its own words, and only a missing emulator is not tried again', () => {
  const texts = [4404, 4401, 4503, 4410].map(c => E.emCloseText(c));
  assert.strictEqual(new Set(texts).size, 4);
  assert.match(E.emCloseText(4404), /見つかりません/);
  assert.match(E.emCloseText(4401), /認証/);
  assert.match(E.emCloseText(4503), /接続できない/);
  assert.match(E.emCloseText(4410), /終了/);
  assert.match(E.emCloseText(1006, ''), /接続が切れました/);
  assert.match(E.emCloseText(4500, 'broken'), /broken/);
  assert.match(E.emCloseText(1006, '', false), /接続できませんでした/, 'refused before it opened');
  assert.strictEqual(E.emCanReconnect(4404), false);
  for (const c of [4401, 4503, 4410, 1006]) assert.strictEqual(E.emCanReconnect(c), true);
});

test('a pane has the screen and three named keys, and one that cannot be controlled says why instead', () => {
  const html = E.emPaneHtml({ id: 'a', name: 'Pixel', controllable: true });
  assert.match(html, /<canvas class="emu-canvas" aria-label="Pixelの画面">/);
  for (const [key, label] of [['back', '戻る'], ['home', 'ホーム'], ['recents', '最近のアプリ']]) {
    assert.match(html, new RegExp(`data-emu-key="${key}" aria-label="${label}" title="${label}"`));
  }
  assert.match(html, /role="toolbar"/);
  assert.match(html, /<textarea class="emu-input" rows="1" aria-label="Pixelへのキーボード入力" autocomplete="off" autocorrect="off" autocapitalize="off" spellcheck="false"><\/textarea>/);
  assert.match(html, /class="emu-key-hint" aria-live="polite"/);
  assert.match(html, /data-emu-retry hidden/);
  const off = E.emPaneHtml({ id: 'a', name: 'Pixel', controllable: false });
  assert.ok(!off.includes('<canvas'));
  assert.ok(!off.includes('emu-input'));
  assert.match(off, /操作できません/);
});

test('a name from the list is escaped', () => {
  assert.ok(!E.emPaneHtml({ id: 'a', name: evil, controllable: true }).includes('<img'));
  assert.ok(E.emPaneHtml({ id: 'a', name: '"><b>', controllable: true }).includes('aria-label="&quot;&gt;&lt;b&gt;へのキーボード入力"'));
});

test('the page\'s half keeps to the rules: streams only for visible panes, every connection closed on hide, a finger cancelled first', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /const run = emuSide\.shown && emuSide\.loaded && !document\.hidden && visible\.has\(v\.id\) && v\.entry\.controllable;/);
  assert.match(view, /function emuHide\(\) \{[\s\S]*?for \(const v of emuSide\.views\.values\(\)\) \{\s*emuDisconnect\(v\);/);
  assert.match(view, /function emuDisconnect\(v\) \{\s*emuEndPress\(v, 'cancel'\);/);
  assert.match(view, /id: 'emulator'/);
  assert.match(view, /multi: true/);
  assert.match(view, /fetch\('\/api\/emulators', \{ headers: \{ 'X-Adjutant-Token': TOKEN \} \}\)/);
  assert.match(view, /select = \(\) => \{\};/, 'selecting a task reads nothing');
  assert.match(view, /e\.isPrimary/);
  assert.match(view, /setPointerCapture/);
  const css = read('emulator-side.css');
  assert.match(css, /\.emu-canvas \{[^}]*touch-action: none/);
  assert.ok(E.EM_POLL_MS >= 3000 && E.EM_POLL_MS <= 10000);
});

test('a size is recorded only when it was sent, and a socket that has just opened is asked for the size it has now', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /const emuSend = \(v, msg\) => \{\s*if \(!msg \|\| !v\.ws \|\| v\.ws\.readyState !== WebSocket\.OPEN\) return false;\s*v\.ws\.send\(msg\);\s*return true;/);
  assert.match(view, /if \(emuSend\(v, emSizeMsg\(size\.w, size\.h\)\)\) v\.sentSize = key;/);
  assert.ok(!/v\.sentSize = key;\s*emuSend/.test(view), 'recorded before it was sent');
  assert.match(view, /ws\.onopen = \(\) => \{[\s\S]*?emuSendSize\(v\);/);
});

test('a tab of the browser that is in the background holds no screen, and the visible ones come back with it', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /const run = emuSide\.shown && emuSide\.loaded && !document\.hidden && visible\.has\(v\.id\)/);
  assert.match(view, /document\.addEventListener\('visibilitychange', \(\) => \{\s*if \(!emuSide\.shown\) return;\s*emuSync\(\);\s*if \(!document\.hidden\) emuReadList\(\);/);
});

test('a list read that failed, or is not a list, leaves the tabs and the screens as they are', () => {
  const view = read('emulator-side-view.js');
  const read_ = view.slice(view.indexOf('async function emuReadList()'), view.indexOf('/* ── what the strip tells it'));
  assert.match(read_, /if \(!res\.ok\) throw/);
  assert.match(read_, /if \(!overview\) throw/);
  // The only place the list is applied is after those, and the failure branch applies nothing.
  assert.strictEqual((read_.match(/emuApplyData\(/g) || []).length, 1);
  const failure = read_.slice(read_.indexOf('} catch {'));
  assert.ok(!failure.includes('emuApplyData') && !failure.includes('emuDestroy') && !failure.includes('emuDisconnect'));
});

test('a view that ended as not found opens again when its id is in a later list, and the other ends keep their button', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /v\.state = 'closed';\s*v\.code = e\.code;/);
  assert.match(view, /if \(v\.state === 'closed' && v\.code === 4404\) v\.state = 'idle';/);
  // It is in `emuApplyList`, after the views are reconciled with the list, and before the screens are synced.
  const apply = view.slice(view.indexOf('function emuApplyData'), view.indexOf('async function emuReadList'));
  assert.ok(apply.indexOf("v.code === 4404") > apply.indexOf('emuMakeView') && apply.indexOf("v.code === 4404") < apply.indexOf('emuSync();'));
});

test('a list that comes late does not take the keyboard from where the person has gone', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /emuSide\.focusWas = document\.activeElement;/);
  assert.match(view, /if \(!at \|\| at === document\.body \|\| at === emuSide\.focusWas \|\| emuEl\(\)\.contains\(at\)\)/);
});

const e = (id, avd = null, controllable = true) => ({ id, name: id, controllable, avd, kind: 'emulator', reason: '' });

test('the overview is read for its shape: a body that is not one is no answer, which is not an empty list', () => {
  const o = E.emParseOverview({ emulators: [{ id: '5554-Pixel_9', name: 'Pixel 9', avd: 'Pixel_9', controllable: true }], avds: [{ name: 'Pixel_9', running: true }, { name: 'Tab_1', launching: true }, { name: 'Bad', failed: 'boom' }, { name: 'x y' }, 7], sdk: false });
  assert.deepStrictEqual(plain(o.list.map(x => [x.id, x.avd])), [['5554-Pixel_9', 'Pixel_9']]);
  assert.deepStrictEqual(plain(o.avds), [
    { name: 'Pixel_9', running: true, launching: false, busy: false, failed: null },
    { name: 'Tab_1', running: false, launching: true, busy: true, failed: null },
    { name: 'Bad', running: false, launching: false, busy: false, failed: 'boom' },
  ]);
  assert.strictEqual(o.sdk, false);
  assert.strictEqual(E.emParseOverview({ emulators: [], avds: [] }).sdk, true);
  for (const bad of [[], null, 'x', { avds: [] }, { emulators: 'x' }]) assert.strictEqual(E.emParseOverview(bad), null, JSON.stringify(bad));
});

test('an AVD that is starting or failed is a tab of its own until its emulator is listed', () => {
  const avds = E.emCleanAvds([{ name: 'A', launching: true }, { name: 'B', failed: 'it broke' }, { name: 'C' }, { name: 'D', running: true }]);
  const tabs = plain(E.emTabs([e('5554-D', 'D')], avds));
  assert.deepStrictEqual(tabs.map(t => [t.id, t.kind, t.name]), [['5554-D', 'emulator', '5554-D'], ['launch-A', 'launching', 'A 起動中…'], ['launch-B', 'failed', 'B（起動に失敗）']]);
  assert.strictEqual(tabs[2].reason, 'it broke');
  assert.strictEqual(tabs[1].controllable, false);
  // Once its emulator is in the list, the placeholder is gone (the emulator's tab is there).
  assert.deepStrictEqual(plain(E.emTabs([e('5554-A', 'A')], avds)).map(t => t.id), ['5554-A', 'launch-B']);
  assert.strictEqual(E.emPlaceholderId('A'), 'launch-A');
});

test('a placeholder whose emulator has shown up is renamed to it, and only then', () => {
  const tabs = [e('5554-A', 'A'), e('5556-Z', 'Z')];
  assert.deepStrictEqual(plain(E.emRenames(['launch-A', '5556-Z'], tabs)), [['launch-A', '5554-A']]);
  assert.deepStrictEqual(plain(E.emRenames(['launch-A'], [e('5556-Z', 'Z')])), [], 'not there yet');
  assert.deepStrictEqual(plain(E.emRenames(['launch-A', '5554-A'], tabs)), [], 'its tab is there already');
  assert.deepStrictEqual(plain(E.emRenames(['5554-A'], tabs)), []);
});

test('the add menu lists the AVDs that can be started and says why when there is none', () => {
  const avds = E.emCleanAvds([{ name: 'A' }, { name: 'B', running: true }, { name: 'C', launching: true }, { name: 'D', failed: 'x' }]);
  assert.deepStrictEqual(plain(E.emAddItems(avds, true)), [{ key: 'A', label: 'A', disabled: false }, { key: 'D', label: 'D', disabled: false }]);
  const none = E.emAddItems(E.emCleanAvds([{ name: 'B', running: true }]), true);
  assert.deepStrictEqual(plain(none.map(i => i.disabled)), [true]);
  assert.match(none[0].label, /AVD がありません/);
  const nosdk = E.emAddItems(avds, false);
  assert.match(nosdk[0].label, /SDK/);
  assert.strictEqual(nosdk[0].disabled, true);
  assert.strictEqual(E.EM_ADD_LABEL, 'エミュレータを起動');
});

test('ending an emulator is offered for one that can be controlled, with a question that names it', () => {
  assert.deepStrictEqual(plain(E.emExtras(e('a', null, true))), [{ key: 'stop', label: 'エミュレータを終了' }]);
  assert.deepStrictEqual(plain(E.emExtras(e('a', null, false))), []);
  assert.deepStrictEqual(plain(E.emExtras({ kind: 'launching', controllable: false })), []);
  assert.deepStrictEqual(plain(E.emExtras(undefined)), []);
  assert.match(E.emStopConfirm('Pixel 9'), /「Pixel 9」を終了します/);
});

test('a refused start says why in words, and no-sdk is told from a limit', () => {
  assert.match(E.emLaunchError(404, {}), /見つかりません/);
  assert.match(E.emLaunchError(409, {}), /起動中/);
  assert.match(E.emLaunchError(503, { why: 'no-sdk' }), /SDK/);
  assert.match(E.emLaunchError(503, {}), /上限/);
  assert.match(E.emLaunchError(500, {}), /起動できませんでした/);
});

test('the empty state lists the AVDs with a button each, and says there is no SDK or no AVD', () => {
  const avds = E.emCleanAvds([{ name: 'Pixel_9' }, { name: 'Tab_1', launching: true }]);
  const html = E.emEmptyHtml(avds, true);
  assert.match(html, /動いているエミュレータがありません/);
  assert.match(html, /<button type="button" class="emu-launch" data-emu-launch="Pixel_9" aria-label="Pixel_9を起動">起動<\/button>/);
  assert.ok(!html.includes('data-emu-launch="Tab_1"') && html.includes('起動中…'));
  assert.match(E.emEmptyHtml(avds, false), /SDK/);
  assert.ok(!E.emEmptyHtml(avds, false).includes('data-emu-launch'));
  assert.match(E.emEmptyHtml([], true), /AVD がありません/);
  assert.ok(!E.emEmptyHtml(E.emCleanAvds([{ name: '<img src=x>' }]), true).includes('<img'));
});

test('a placeholder pane says it is starting, or why it failed with a way to close it, escaped', () => {
  assert.match(E.emPaneHtml({ id: 'launch-A', name: 'A', kind: 'launching', controllable: false, avd: 'A' }), /起動しています/);
  const failed = E.emPaneHtml({ id: 'launch-A', name: 'A', kind: 'failed', controllable: false, avd: 'A', reason: '<b>boom</b>\nline 2' });
  assert.match(failed, /起動できませんでした/);
  assert.match(failed, /<button type="button" class="emu-dismiss" data-emu-dismiss="A">閉じる<\/button>/);
  assert.ok(failed.includes('&lt;b&gt;boom') && !failed.includes('<b>boom'));
  assert.ok(!E.emPaneHtml({ id: 'launch-A', name: 'A', kind: 'launching', controllable: false, avd: 'A' }).includes('<canvas'));
});

test('the panel reads the list often while something starts, posts with the token as a header, and asks before ending an emulator', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /emuSide\.avds\.some\(a => a\.launching\) \|\| Date\.now\(\) < emuSide\.fastUntil/);
  assert.ok(E.EM_FAST_POLL_MS < E.EM_POLL_MS);
  assert.match(view, /method: 'POST', headers: \{ 'X-Adjutant-Token': TOKEN, 'Content-Type': 'application\/json' \}/);
  assert.match(view, /if \(!v \|\| !\(await emuAskStop\(v\.entry\.name\)\)\) return;/);
  assert.match(view, /emuSide\.frame\.rename\(from, to\);/);
  // The renamed tab's pane is made before the frame is told, and the old one goes after.
  const apply = view.slice(view.indexOf('function emuApplyData'));
  assert.ok(apply.indexOf('emuMakeView(list.find') < apply.indexOf('frame.rename') && apply.indexOf('frame.rename') < apply.indexOf('emuDestroy(emuSide.views.get(from))'));
});

test('a request that changes something is done once however often it is asked, a failed dismissal keeps the tab, and a launch hands the keyboard to the new tab', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /async function emuOnce\(key, buttons, run\) \{\s*if \(emuBusy\.has\(key\)\) return;/);
  for (const [fn, key] of [['emuLaunch', 'launch:'], ['emuStop', 'stop:'], ['emuDismiss', 'dismiss:']]) {
    assert.match(view, new RegExp(`function ${fn}\\([^)]*\\) \\{[\\s\\S]*?(return|await) emuOnce\\(\`${key}`), fn);
  }
  const dismiss = view.slice(view.indexOf('function emuDismiss'), view.indexOf('async function emuReadList'));
  // The tab is cleared only after a 200; a failure of either kind says so and returns first.
  assert.ok(dismiss.indexOf("status !== 200") < dismiss.indexOf('emuApplyData('));
  assert.strictEqual((dismiss.match(/閉じられませんでした/g) || []).length, 2);
  assert.match(view, /emuSide\.frame\.focusTab\(emPlaceholderId\(name\)\);/);
  assert.match(read('emulator-side.css'), /\.emu-empty \{[^}]*overflow-y: auto/);
});

test('an AVD whose start holds its place is not offered again, even where its start is shown as failed for taking long', () => {
  const avds = E.emCleanAvds([{ name: 'Slow', busy: true, failed: 'did not show up in 5 minutes' }, { name: 'Free' }, { name: 'Broke', failed: 'exit 3' }]);
  assert.strictEqual(avds[0].busy, true);
  assert.deepStrictEqual(plain(E.emAddItems(avds, true).map(i => i.key)), ['Free', 'Broke']);
  const html = E.emEmptyHtml(avds, true);
  assert.ok(!html.includes('data-emu-launch="Slow"') && html.includes('data-emu-launch="Free"') && html.includes('data-emu-launch="Broke"'));
  // Its tab is still the failed one, with the way to close it.
  assert.deepStrictEqual(plain(E.emTabs([], avds).map(t => [t.id, t.kind])), [['launch-Slow', 'failed'], ['launch-Broke', 'failed']]);
});

test('a list asked before a change is not applied, and the new tab is selected and has the keyboard, and dismissing leaves the keyboard somewhere', () => {
  const view = read('emulator-side-view.js');
  // A change bumps the count at its start and its end, and a read whose count has moved is read again rather than applied.
  assert.match(view, /emuSide\.mutations\+\+;\s*for \(const b of buttons\) b\.disabled = true;/);
  assert.match(view, /finally \{\s*emuSide\.mutations\+\+;/);
  assert.match(view, /const asked = emuSide\.mutations;/);
  assert.match(view, /if \(asked !== emuSide\.mutations\) stale = true;\s*else if/);
  assert.match(view, /if \(\(stale \|\| emuSide\.again\) && gen === emuSide\.gen && emuSide\.shown\) \{\s*emuSide\.again = false;\s*return emuReadList\(\);/);
  assert.match(view, /emuSide\.frame\.place\(emPlaceholderId\(name\)\);\s*if \(mine\) emuSide\.frame\.focusTab\(emPlaceholderId\(name\)\);/);
  assert.match(view, /emuSide\.frame\.setIds\(emIds\(list\), emuSide\.frame\.addedOn\(\)\)/);
  const dismiss = view.slice(view.indexOf('function emuDismiss'), view.indexOf('async function emuReadList'));
  assert.match(view, /\.emu-empty:not\(\[hidden\]\) \.emu-launch'\) \|\| emuEl\(\)\.querySelector\('\.st-tab\[tabindex="0"\]'\)/);
});

test('ending an emulator is asked in the page, as closing a worker is, and no file of the panel opens a browser prompt', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /if \(!v \|\| !\(await emuAskStop\(v\.entry\.name\)\)\) return;/);
  assert.match(view, /dialog\.addEventListener\('close', \(\) => resolve\(dialog\.returnValue === 'stop'\), \{ once: true \}\);\s*dialog\.showModal\(\);/);
  const body = read('page-body.html');
  const dialog = body.slice(body.indexOf('<dialog id="emulator-stop-dialog"'));
  const only = dialog.slice(0, dialog.indexOf('</dialog>'));
  // Cancel is the default and the one with the focus; only the button that says so ends it.
  assert.match(only, /value="cancel" class="btn-m3-text" autofocus/);
  assert.match(only, /value="stop" class="btn-m3-danger"/);
  assert.strictEqual((only.match(/value="stop"/g) || []).length, 1);
  for (const f of ['emulator-side.js', 'emulator-side-view.js', 'side-tabs.js', 'side-tabs-view.js', 'side-tools.js', 'side-tools-view.js']) {
    assert.ok(!/(^|[^.\w])(window\.)?(confirm|alert|prompt)\(/m.test(read(f).replace(/\/\*[\s\S]*?\*\//g, '')), `${f} asks with a browser prompt`);
  }
  assert.match(view, /emuSide\.frame\.place\(emPlaceholderId\(name\)\);/);
});

test('whether the keyboard is in the panel is read before the pressed button is disabled, and the stop dialog is named and described', () => {
  const view = read('emulator-side-view.js');
  const dismiss = view.slice(view.indexOf('function emuDismiss'), view.indexOf('async function emuReadList'));
  assert.ok(dismiss.indexOf('const had = emuEl().contains(document.activeElement);') < dismiss.indexOf('return emuOnce('));
  assert.strictEqual((dismiss.match(/const had =/g) || []).length, 1);
  const body = read('page-body.html');
  assert.match(body, /<dialog id="emulator-stop-dialog" aria-labelledby="emulator-stop-title" aria-describedby="emulator-stop-text">/);
  assert.ok(body.includes('id="emulator-stop-title"') && body.includes('id="emulator-stop-text"'));
});

test('the keyboard is not left on what a list apply hides, and a refused start gives it back to the button that asked', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /!at\.isConnected \|\| !!at\.closest\('\[hidden\]'\)/);
  assert.match(view, /if \(had && emuFocusLost\(\)\) emuRefocus\(\);/);
  assert.match(view, /\.emu-empty:not\(\[hidden\]\) \.emu-launch'\) \|\| emuEl\(\)\.querySelector\('\.st-tab\[tabindex="0"\]'\)/);
  // Dismissing hands its own reading (made before the button was disabled) to the apply.
  assert.match(view, /sdk: emuSide\.sdk \}, \{ had \}\);/);
  const launch = view.slice(view.indexOf('async function emuLaunch'), view.indexOf('/* Asked in the page'));
  assert.match(launch, /const from = emuEl\(\)\.contains\(document\.activeElement\) \? document\.activeElement : null;/);
  assert.match(launch, /started = true;/);
  assert.ok(launch.indexOf('await emuOnce(') < launch.indexOf('if (!started && from'), 'the keyboard is given back after the button is enabled again');
});

test('a launch that is answered after the person has gone elsewhere selects the new tab and leaves the keyboard where it is', () => {
  const view = read('emulator-side-view.js');
  const launch = view.slice(view.indexOf('async function emuLaunch'), view.indexOf('/* Asked in the page'));
  assert.match(launch, /mine = !document\.activeElement \|\| document\.activeElement === document\.body \|\| emuEl\(\)\.contains\(document\.activeElement\);/);
  assert.match(launch, /emuSide\.frame\.place\(emPlaceholderId\(name\)\);\s*if \(mine\) emuSide\.frame\.focusTab\(emPlaceholderId\(name\)\);/);
  // `place` itself takes no focus: it only selects.
  assert.ok(!/place:[^\n]*focus/.test(read('side-tabs-view.js')));
});

test('a display that comes back is not touchable until a picture that came after is drawn, and a screen is not opened from what was kept', () => {
  const view = read('emulator-side-view.js');
  const note = view.slice(view.indexOf('function emuOnNote'), view.indexOf('/* The finger is lifted'));
  // Off or on, the old picture is let go of and a decode under way is dropped; the cover says it is loading until a new picture is drawn.
  assert.match(note, /v\.token\+\+;\s*v\.queued = null;\s*v\.bitmap\?\.close\?\.\(\);\s*v\.bitmap = null;/);
  assert.match(note, /v\.off \? EM_DISPLAY_OFF : '画面を読み込み中…'/);
  assert.match(view, /const run = emuSide\.shown && emuSide\.loaded && !document\.hidden && visible\.has\(v\.id\)/);
});

test('focus on a control outside the panel is not lost, and a refused launch has the list read again after it settles', () => {
  const view = read('emulator-side-view.js');
  const lost = view.slice(view.indexOf('function emuFocusLost'), view.indexOf('/* The keyboard goes to what is there now'));
  assert.ok(!lost.includes('emuEl().contains'), 'an outside control counts as lost');
  assert.match(lost, /!at \|\| at === document\.body \|\| !at\.isConnected \|\| !!at\.closest\('\[hidden\]'\)/);
  assert.match(view, /emuSide\.again = true;\s*emuReadList\(\)\.then\(emuSchedule\);\s*return;/);
  assert.match(view, /if \(\(stale \|\| emuSide\.again\) && gen === emuSide\.gen && emuSide\.shown\) \{\s*emuSide\.again = false;/);
});

test('the badge count is the document\'s whole number, and anything else leaves the badge as it is', () => {
  assert.strictEqual(E.emBadgeOf({ runningEmulators: 3 }), 3);
  assert.strictEqual(E.emBadgeOf({ runningEmulators: 0 }), 0);
  for (const doc of [{ runningEmulators: null }, {}, null, undefined, { runningEmulators: -1 }, { runningEmulators: 1.5 }, { runningEmulators: '2' }, { runningEmulators: NaN }]) {
    assert.strictEqual(E.emBadgeOf(doc), null, JSON.stringify(doc));
  }
});

test('the work document writes the icon\'s badge and the panel\'s own listing does not', () => {
  const view = read('emulator-side-view.js');
  assert.match(view, /function emuFollowWork\(doc\) \{\s*const n = emBadgeOf\(doc\);\s*if \(n !== null\) emuStrip\?\.setBadge\(n\);/);
  assert.strictEqual(view.split('.setBadge(').length - 1, 1);
  assert.match(read('my-work.js'), /renderWorkBadge\(\);\s*\/\/[^\n]*\n\s*if \(typeof emuFollowWork === 'function'\) emuFollowWork\(doc\);/);
});
