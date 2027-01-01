/* The settings screen (src/ui/settings.js) and the theme (src/ui/core.js, page-head.html), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const src = read('settings.js');
const core = read('core.js');
const cut = (text, re) => { const m = text.match(re); assert.ok(m, `not found: ${re}`); return m[0]; };

/* The pure half: everything before the drawing. */
const pure = vm.createContext({ IS_MAC: false });
vm.runInContext(src.slice(0, src.indexOf('/* ── drawing and keys ── */')), pure);
const run = code => vm.runInContext(code, pure);
const plain = v => JSON.parse(JSON.stringify(v));

const key = (over = {}) => ({ type: 'keydown', key: ',', metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, isComposing: false, keyCode: 188, ...over });

test('the shortcut is Cmd+, on macOS and Ctrl+, elsewhere, with no other modifier', () => {
  assert.ok(pure.isSettingsShortcut(key({ metaKey: true }), true));
  assert.ok(pure.isSettingsShortcut(key({ ctrlKey: true }), false));
  assert.ok(pure.isSettingsShortcut(key({ ctrlKey: true, key: '、' }), false));
  assert.ok(!pure.isSettingsShortcut(key({ ctrlKey: true }), true));
  assert.ok(!pure.isSettingsShortcut(key({ metaKey: true }), false));
  for (const extra of [{ altKey: true }, { shiftKey: true }, { ctrlKey: true }]) assert.ok(!pure.isSettingsShortcut(key({ metaKey: true, ...extra }), true));
  assert.ok(!pure.isSettingsShortcut(key(), false));
  assert.ok(!pure.isSettingsShortcut(key({ ctrlKey: true, key: '.' }), false));
});

test('the shortcut is a keydown outside an IME conversion', () => {
  assert.ok(!pure.isSettingsShortcut(key({ ctrlKey: true, type: 'keyup' }), false));
  assert.ok(!pure.isSettingsShortcut(key({ ctrlKey: true, isComposing: true }), false));
  assert.ok(!pure.isSettingsShortcut(key({ ctrlKey: true, keyCode: 229 }), false));
});

test('a board served alone has no personas or reviews, and only the app has a window', () => {
  assert.deepStrictEqual(plain(pure.settingsAvailable({ multi: false, app: false })), ['general', 'notify', 'agents']);
  assert.deepStrictEqual(plain(pure.settingsAvailable({ multi: true, app: false })), ['general', 'notify', 'agents', 'personas', 'reviews']);
  assert.deepStrictEqual(plain(pure.settingsAvailable({ multi: true, app: true })), ['general', 'notify', 'agents', 'personas', 'reviews', 'window']);
});

test('the section asked for wins over the one viewed last, and one that is not there is 全般', () => {
  const all = ['general', 'notify', 'personas', 'reviews'];
  assert.strictEqual(pure.settingsSection(undefined, null, all), 'general');
  assert.strictEqual(pure.settingsSection(undefined, 'notify', all), 'notify');
  assert.strictEqual(pure.settingsSection('reviews', 'notify', all), 'reviews');
  assert.strictEqual(pure.settingsSection('window', 'notify', all), 'general');
  assert.strictEqual(pure.settingsSection('nope', 'notify', all), 'general');
  assert.strictEqual(pure.settingsSection(undefined, 'window', all), 'general');
});

test('arrows, Home and End move over the tabs shown', () => {
  const two = ['general', 'notify'];
  assert.strictEqual(pure.settingsTabStep('ArrowDown', 'notify', two), 'general');
  assert.strictEqual(pure.settingsTabStep('ArrowLeft', 'general', two), 'notify');
  assert.strictEqual(pure.settingsTabStep('Home', 'notify', two), 'general');
  assert.strictEqual(pure.settingsTabStep('End', 'general', two), 'notify');
  assert.strictEqual(pure.settingsTabStep('a', 'general', two), null);
});

test('the focus goes back to the opener, else the dialog beneath, else the rail button', () => {
  const usable = el => el.ok;
  const opener = { ok: true }, gone = { ok: false }, beneath = {}, button = {};
  assert.strictEqual(pure.settingsReturnTarget(opener, beneath, button, usable), opener);
  assert.strictEqual(pure.settingsReturnTarget(gone, beneath, button, usable), beneath);
  assert.strictEqual(pure.settingsReturnTarget(gone, null, button, usable), button);
  assert.strictEqual(pure.settingsReturnTarget(null, null, button, usable), button);
});

test('whether an element can take the focus back is found by giving it, whatever kind of element it is', () => {
  const doc = { body: {}, activeElement: null };
  const ctx = vm.createContext({ document: doc });
  vm.runInContext(cut(src, /^function settingsTakesFocus[\s\S]*?^}/m), ctx);
  const taking = { focus() { doc.activeElement = this; } };
  assert.strictEqual(ctx.settingsTakesFocus(taking), true);
  assert.strictEqual(ctx.settingsTakesFocus({ focus() {} }), false, 'gone, hidden, disabled or inert');
  assert.strictEqual(ctx.settingsTakesFocus(doc.body), false);
  // Already back where it was: it is not given again.
  assert.strictEqual(ctx.settingsTakesFocus(Object.assign(taking, { focus: () => assert.fail('focused again') })), true);
});

test('Escape in the settings reaches nothing else and closes them, and an IME keeps its own', () => {
  const inside = {}, body = {}, other = {};
  const dlg = { open: true, contains: t => t === inside };
  const press = (over, open = true) => {
    const taken = { stopped: 0, prevented: 0 };
    const e = { key: 'Escape', target: inside, keyCode: 27, stopPropagation: () => taken.stopped++, preventDefault: () => taken.prevented++, ...over };
    return [pure.settingsEscape(e, { ...dlg, open }, [body]), taken.stopped, taken.prevented];
  };
  assert.deepStrictEqual(press({}), ['close', 1, 1]);
  assert.deepStrictEqual(press({ target: body }), ['close', 1, 1]);
  assert.deepStrictEqual(press({ isComposing: true }), ['ime', 1, 0]);
  assert.deepStrictEqual(press({ keyCode: 229 }), ['ime', 1, 0]);
  assert.deepStrictEqual(press({ target: other }), [null, 0, 0]);
  assert.deepStrictEqual(press({}, false), [null, 0, 0]);
  assert.deepStrictEqual(press({ key: 'a' }), [null, 0, 0]);
});

test('opening what is already open keeps the first focus target and the section', () => {
  const tabs = {}, reads = [];
  const el = id => (tabs[id] ||= { id, hidden: false, setAttribute() {}, focus() { doc.activeElement = this; }, querySelector: () => ({}) });
  const dlg = Object.assign(el('settings-dialog'), { open: false, showModal() { this.open = true; }, contains: () => false });
  el('display-app').hidden = true;
  const opener = { closest: () => null };
  const doc = { activeElement: opener, getElementById: el, querySelectorAll: () => [] };
  const ctx = vm.createContext({ document: doc, multiBoard: true, prefs: {}, settingsSwipeClear() {}, drawDisplayDialog() {}, drawNotifyDialog: () => reads.push('notify'), drawPersonasSetting: () => reads.push('personas'), drawAgentsSetting: () => reads.push('agents') });
  const part = re => cut(src, re);
  vm.runInContext([
    part(/^const SETTINGS_SECTIONS = .*$/m), part(/^function settingsAvailable[\s\S]*?^}/m), part(/^function settingsSection\([\s\S]*?^}/m),
    part(/^const settingsUi = .*$/m), part(/^const settingsEl = .*$/m), part(/^const settingsShown = .*$/m),
    part(/^function showSettingsSection[\s\S]*?^}/m), part(/^function readSettingsSection[\s\S]*?^}/m), part(/^const focusSettingsTab = .*$/m), part(/^function drawSettings[\s\S]*?^}/m),
    part(/^function openSettings[\s\S]*?^}/m),
  ].join('\n'), ctx);
  const state = () => vm.runInContext('[settingsUi.last, settingsUi.opener]', ctx);
  ctx.openSettings('notify');
  assert.strictEqual(dlg.open, true);
  ctx.openSettings();
  assert.strictEqual(state()[0], 'notify');
  assert.strictEqual(state()[1], opener);
  ctx.openSettings('reviews');
  assert.strictEqual(state()[0], 'reviews');
  assert.strictEqual(state()[1], opener);
  // A control inside them has the focus: opening again leaves it there.
  const radio = { id: 'radio' };
  dlg.contains = x => x === radio;
  doc.activeElement = radio;
  ctx.openSettings();
  assert.strictEqual(doc.activeElement, radio);
  // What is kept outside the page is read again each time its section is shown.
  reads.length = 0;
  ctx.openSettings('personas');
  ctx.openSettings('notify');
  ctx.openSettings('personas');
  ctx.openSettings('agents');
  assert.deepStrictEqual(reads, ['personas', 'notify', 'personas', 'agents']);
});

test('settings opened before the page knows it serves several boards get the missing sections once it does', () => {
  let shown = 0;
  const dlg = { open: true };
  const ctx = vm.createContext({ settingsEl: () => dlg, showSettingsSection: () => { shown++; } });
  vm.runInContext(cut(src, /^function settingsBoardsKnown[\s\S]*?^}/m), ctx);
  ctx.settingsBoardsKnown();
  assert.strictEqual(shown, 1);
  dlg.open = false;
  ctx.settingsBoardsKnown();
  assert.strictEqual(shown, 1);
  assert.match(read('main.js'), /await resolveAuthAndBoards\(urlToken\);\n  if \(!ok\) return;\n[\s\S]*?  settingsBoardsKnown\(\);/);
});

test('without the Notification API the settings say so and nothing throws', () => {
  const actions = read('actions.js');
  const els = {};
  const parkEl = id => (els[id] ||= { textContent: '', hidden: false, checked: false, disabled: false });
  const prefs = { useReviews: true, notify: { waiting: true, done: false, failed: false, review: false } };
  const btn = { title: '', getAttribute: () => '設定 (⌘,)' };
  const ctx = vm.createContext({ window: {}, reviewsOffNames: () => [], parkEl, prefs, document: { getElementById: () => btn } });
  vm.runInContext([cut(actions, /^const NOTIFY_BOXES = .*$/m), cut(actions, /^function drawNotifyDialog[\s\S]*?^}/m), cut(core, /^function updateNotifyButton[\s\S]*?^}/m)].join('\n'), ctx);
  ctx.drawNotifyDialog();
  ctx.updateNotifyButton();
  assert.match(els['notify-permission-text'].textContent, /対応していません/);
  assert.strictEqual(els['notify-permission-btn'].hidden, true);
  for (const id of ['notify-waiting', 'notify-done', 'notify-failed', 'notify-review']) assert.strictEqual(els[id].disabled, true);
  assert.strictEqual(btn.title, '設定 (⌘,)');
});

test('a text button hidden in the settings is not shown by the display its class sets', () => {
  assert.match(read('settings.css'), /\.settings-panel \.btn-m3-text\[hidden\] \{ display: none; \}/);
});

test('the sheet grows for the keyboard on a resize, never on the focus, and goes back once the keyboard is gone', () => {
  assert.doesNotMatch(read('sheet.css'), /#settings-dialog[^{]*:focus/);
  const part = cut(src, /^  const typesIn = [\s\S]*?(?=^  sheetAttachDialog\(dlg,)/m);
  const on = {}, classes = new Set();
  const field = { matches: () => true }, button = { matches: () => false };
  const ctx = vm.createContext({
    SETTINGS_KEYBOARD_MIN_PX: 100, innerHeight: 568, document: { activeElement: field },
    dlg: { open: true, addEventListener: (type, fn) => { on[type] = fn; }, classList: { contains: c => classes.has(c), toggle: (c, want) => { if (want) classes.add(c); else classes.delete(c); } } },
    window: { addEventListener: (type, fn) => { on[type] = fn; } },
  });
  vm.runInContext(part, ctx);
  const resize = h => { ctx.innerHeight = h; on.resize(); return classes.has('is-typing'); };
  on.focusin({ target: field });
  assert.ok(!classes.size, 'the focus alone');
  assert.ok(resize(300));
  ctx.document.activeElement = button;
  assert.ok(classes.has('is-typing'), 'a press that took the focus');
  ctx.document.activeElement = field;
  on.focusin({ target: field });
  assert.ok(resize(290), 'the field taken again with the keyboard up');
  assert.ok(!resize(568), 'the keyboard gone, the focus still there');
  resize(300);
  ctx.document.activeElement = button;
  assert.ok(!resize(310));
});

test('only light and dark are kept as a theme; anything else follows the system', () => {
  const ctx = vm.createContext({});
  vm.runInContext(cut(core, /^const cleanTheme = .*$/m), ctx);
  const clean = v => vm.runInContext(`cleanTheme(${JSON.stringify(v)})`, ctx);
  assert.strictEqual(clean('light'), 'light');
  assert.strictEqual(clean('dark'), 'dark');
  for (const v of ['system', 'Dark', '', 1, null]) assert.strictEqual(clean(v), undefined);
});

test('cleanAppName trims, removes control chars, caps at 64 chars, and rejects blanks', () => {
  const ctx = vm.createContext({});
  vm.runInContext([
    cut(core, /^const MAX_APP_NAME_CHARS = .*$/m),
    cut(core, /^const cleanAppName = [\s\S]*?^};/m),
  ].join('\n'), ctx);
  const clean = v => vm.runInContext(`cleanAppName(${JSON.stringify(v)})`, ctx);
  assert.strictEqual(clean('  Home Mac  '), 'Home Mac');
  assert.strictEqual(clean('Work\n\tMac'), 'WorkMac');
  assert.strictEqual(clean('   \n  '), undefined);
  assert.strictEqual(clean(''), undefined);
  assert.strictEqual(clean(null), undefined);
  assert.strictEqual(clean('a'.repeat(100)).length, 64);
});

test('the head script applies the saved theme and app name from the same key core.js writes', () => {
  const storageKey = cut(core, /^const PREF_KEY = .*$/m).match(/'([^']+)'/)[1];
  const script = read('page-head.html').match(/<script>([\s\S]*?)<\/script>/)[1];
  const apply = (stored, location = { hash: '', search: '' }, osDark = false) => {
    const dataset = {};
    let manifestHref = '/manifest.webmanifest';
    const manifest = { setAttribute(k, v) { if (k === 'href') manifestHref = v; } };
    vm.runInContext(script, vm.createContext({
      location,
      URLSearchParams,
      matchMedia: q => ({ matches: q === '(prefers-color-scheme: dark)' && osDark }),
      localStorage: { getItem: k => (k === storageKey ? stored : null) },
      document: { documentElement: { dataset }, getElementById: id => (id === 'app-manifest' ? manifest : null) },
    }));
    return { theme: dataset.theme, manifestHref };
  };
  assert.deepStrictEqual(apply('{"theme":"dark","appName":"Home Mac"}'), {
    theme: 'dark',
    manifestHref: '/manifest.webmanifest?name=Home%20Mac&theme=dark',
  });
  assert.deepStrictEqual(apply('{"theme":"dark"}'), {
    theme: 'dark',
    manifestHref: '/manifest.webmanifest?theme=dark',
  });
  assert.deepStrictEqual(apply('{"theme":"light","appName":"adj"}', undefined, true), {
    theme: 'light',
    manifestHref: '/manifest.webmanifest',
  });
  assert.deepStrictEqual(apply('{}', undefined, true), {
    theme: undefined,
    manifestHref: '/manifest.webmanifest?theme=dark',
  });
  assert.deepStrictEqual(apply('{"appName":"Home Mac"}', undefined, true), {
    theme: undefined,
    manifestHref: '/manifest.webmanifest?name=Home%20Mac&theme=dark',
  });
  assert.deepStrictEqual(apply('{"theme":"blue"}', undefined, true), {
    theme: undefined,
    manifestHref: '/manifest.webmanifest?theme=dark',
  });
  // URL-received name (with appNameSource: 'url') is replaced by a new URL name before first paint.
  assert.deepStrictEqual(
    apply('{"appName":"adj Home","appNameSource":"url"}', { hash: '#token=t&name=adj%20Office', search: '' }),
    { theme: undefined, manifestHref: '/manifest.webmanifest?name=adj%20Office' }
  );
  // URL-received name is kept when the URL omits &name= (e.g. PC cleared name or plain link).
  assert.deepStrictEqual(
    apply('{"appName":"adj Home","appNameSource":"url"}', { hash: '#token=t', search: '' }),
    { theme: undefined, manifestHref: '/manifest.webmanifest?name=adj%20Home' }
  );
  // Legacy / phone-typed name (no appNameSource) wins over a new URL name before first paint.
  assert.deepStrictEqual(
    apply('{"appName":"My Phone"}', { hash: '#token=t&name=adj%20Office', search: '' }),
    { theme: undefined, manifestHref: '/manifest.webmanifest?name=My%20Phone' }
  );
  // Corrupt localStorage still falls back to URL #name= before first paint.
  assert.deepStrictEqual(
    apply('not json', { hash: '#token=t&name=adj%20Fallback', search: '' }),
    { theme: undefined, manifestHref: '/manifest.webmanifest?name=adj%20Fallback' }
  );
  for (const stored of [null, '{}', '{"theme":"blue"}', '{"appName":"   "}', 'not json', 'null']) {
    assert.deepStrictEqual(apply(stored), { theme: undefined, manifestHref: '/manifest.webmanifest' });
  }
});

test('applyTheme and system color scheme changes keep the manifest link in sync with prefs', () => {
  const dataset = {};
  let manifestHref = '/manifest.webmanifest';
  let osChangeListener = null;
  const media = {
    matches: false,
    addEventListener(type, fn) { if (type === 'change') osChangeListener = fn; },
  };
  const prefs = {};
  const ctx = {
    prefs,
    matchMedia: q => (q === '(prefers-color-scheme: dark)' ? media : { matches: false }),
    document: {
      documentElement: { dataset },
      getElementById: id => (id === 'app-manifest' ? { setAttribute(k, v) { if (k === 'href') manifestHref = v; } } : null),
    },
  };
  vm.createContext(ctx);
  vm.runInContext([
    cut(core, /^const MAX_APP_NAME_CHARS = .*$/m),
    cut(core, /^const cleanAppName = [\s\S]*?^};/m),
    cut(core, /^const colorSchemeMedia = .*$/m),
    cut(core, /^const isEffectiveDarkTheme = .*$/m),
    cut(core, /^function applyTheme\(\) \{[\s\S]*?^\}/m),
    cut(core, /^if \(colorSchemeMedia\?\.addEventListener\)[\s\S]*?^\}\);/m),
    cut(core, /^function applyAppName\(\) \{[\s\S]*?^\}/m),
  ].join('\n'), ctx);

  // Following system: OS dark -> ?theme=dark
  media.matches = true;
  osChangeListener();
  assert.strictEqual(manifestHref, '/manifest.webmanifest?theme=dark');

  // With custom app name + OS dark
  prefs.appName = 'Home Mac';
  ctx.applyAppName();
  assert.strictEqual(manifestHref, '/manifest.webmanifest?name=Home%20Mac&theme=dark');

  // Explicit light overrides OS dark
  prefs.theme = 'light';
  ctx.applyTheme();
  assert.strictEqual(dataset.theme, 'light');
  assert.strictEqual(manifestHref, '/manifest.webmanifest?name=Home%20Mac');

  // OS changes while light is chosen keep light manifest
  media.matches = false;
  osChangeListener();
  assert.strictEqual(manifestHref, '/manifest.webmanifest?name=Home%20Mac');
  media.matches = true;
  osChangeListener();
  assert.strictEqual(manifestHref, '/manifest.webmanifest?name=Home%20Mac');

  // Explicit dark overrides OS light
  media.matches = false;
  prefs.theme = 'dark';
  ctx.applyTheme();
  assert.strictEqual(dataset.theme, 'dark');
  assert.strictEqual(manifestHref, '/manifest.webmanifest?name=Home%20Mac&theme=dark');

  // Back to system with OS light clears theme param
  delete prefs.theme;
  ctx.applyTheme();
  assert.strictEqual(dataset.theme, undefined);
  assert.strictEqual(manifestHref, '/manifest.webmanifest?name=Home%20Mac');
});

test('editing or clearing the app name in settings clears appNameSource; opening settings without editing keeps it', () => {
  const settingsSrc = read('settings.js');
  const blockMatch = settingsSrc.match(/const appNameInput = settingsEl\('settings-app-name'\);\n  if \(appNameInput\) \{[\s\S]*?appNameInput\.addEventListener\('compositionend',[^\n]*\n  \}/);
  assert.ok(blockMatch, 'missing appNameInput wiring in settings.js');
  const listeners = {};
  const input = {
    value: 'adj Home',
    addEventListener(type, fn) { listeners[type] = fn; },
  };
  const prefs = { appName: 'adj Home', appNameSource: 'url' };
  let applied = 0;
  let saved = 0;
  const ctx = {
    prefs,
    settingsUi: { composing: null },
    settingsEl: id => (id === 'settings-app-name' ? input : null),
    savePrefs: () => { saved++; },
    applyAppName: () => { applied++; },
    MAX_APP_NAME_CHARS: 64,
  };
  vm.createContext(ctx);
  vm.runInContext(`${cut(core, /^const cleanAppName = [\s\S]*?^};/m)}\n${blockMatch[0]}`, ctx);

  // Opening settings without editing does not fire input/change/compositionend -> marker stays.
  assert.strictEqual(prefs.appNameSource, 'url');
  assert.strictEqual(saved, 0);

  // No-op compositionend with unchanged value keeps the marker.
  listeners.compositionend();
  assert.strictEqual(prefs.appNameSource, 'url');

  // Editing the name clears appNameSource so the phone's name wins over future PC names.
  input.value = 'My Phone';
  listeners.input();
  assert.strictEqual(prefs.appName, 'My Phone');
  assert.strictEqual(prefs.appNameSource, undefined);
  assert.ok(applied >= 1);

  // Clearing the input removes both appName and appNameSource so a future PC name is accepted.
  prefs.appName = 'adj Home';
  prefs.appNameSource = 'url';
  input.value = '   ';
  listeners.change();
  assert.strictEqual(prefs.appName, undefined);
  assert.strictEqual(prefs.appNameSource, undefined);
});
