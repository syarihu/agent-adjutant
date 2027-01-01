/* The settings screen (#settings-dialog): opened by the rail's 「設定」, Cmd+, (Ctrl+, off macOS) and the app's menu. The first half is
   pure (the shortcut, which section to show, where the focus goes back to); the second half draws the tabs and takes the keys. What each
   setting does when changed is where it always was (actions.js, app-appearance.js). */

const SETTINGS_SECTIONS = ['general', 'notify', 'agents', 'personas', 'reviews', 'window'];

/* Whether a keydown is the settings' shortcut: Cmd+, on macOS, Ctrl+, elsewhere, exact modifiers, no IME conversion open. 「、」 is what
   the same key types in Japanese input. */
function isSettingsShortcut(e, mac = IS_MAC) {
  if (e.type && e.type !== 'keydown') return false;
  if (e.isComposing || e.keyCode === 229) return false;
  const mod = mac ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
  return !!mod && !e.altKey && !e.shiftKey && (e.key === ',' || e.key === '、');
}

/* How the shortcut is named on this platform: the text a person reads, and the value of aria-keyshortcuts. */
function settingsShortcutHint(mac = IS_MAC) {
  return mac ? { text: '⌘,', aria: 'Meta+,' } : { text: 'Ctrl+,', aria: 'Control+,' };
}

/* The sections there are here. A board served alone has no /api/personas and no review requests; only the app has a window of its own. */
function settingsAvailable({ multi, app }) {
  return SETTINGS_SECTIONS.filter(s => (s === 'personas' || s === 'reviews' ? multi : s === 'window' ? app : true));
}

/* The section to show: the one asked for, else the one viewed last; one that is not there (or not known) is 全般. */
function settingsSection(wanted, last, available) {
  const id = wanted || last || 'general';
  return available.includes(id) ? id : 'general';
}

/* The section an arrow, Home or End moves to from `current` among the tabs shown, or null for another key. */
function settingsTabStep(key, current, available) {
  const n = available.length, i = available.indexOf(current);
  if (key === 'Home') return available[0];
  if (key === 'End') return available[n - 1];
  if (key === 'ArrowDown' || key === 'ArrowRight') return available[(i + 1) % n];
  if (key === 'ArrowUp' || key === 'ArrowLeft') return available[(i - 1 + n) % n];
  return null;
}

/* What gets the focus when the settings close: what had it before, while it can still take it; else the dialog still open beneath; else
   the rail's button. */
function settingsReturnTarget(opener, beneath, fallback, usable) {
  if (opener && usable(opener)) return opener;
  return beneath || fallback;
}

/* What an Escape keydown is to the open settings: null when it is not theirs, 'ime' when a conversion takes it, 'close'. It is theirs from
   inside them, or from nowhere (`page`: what had the focus may be gone). Taken here, it reaches nothing else: the page's other handlers
   would close what is open beneath. */
function settingsEscape(e, dlg, page) {
  if (e.key !== 'Escape' || !dlg.open) return null;
  if (!page.includes(e.target) && !dlg.contains(e.target)) return null;
  e.stopPropagation();
  if (e.isComposing || e.keyCode === 229) return 'ime';
  e.preventDefault();
  return 'close';
}

/* ── drawing and keys ── */

const settingsUi = { last: null, opener: null, beneath: null, composing: null, imeEscape: false };
/* How much lower the window gets at least when the software keyboard comes up. */
const SETTINGS_KEYBOARD_MIN_PX = 100;
const settingsEl = id => document.getElementById(id);

const settingsShown = () => settingsAvailable({ multi: multiBoard, app: !settingsEl('display-app').hidden });

/* `isRead`: what the section shows was read just now (a swipe does as it comes into view). */
function showSettingsSection(wanted, isRead = false) {
  settingsSwipeClear();
  const available = settingsShown();
  const id = settingsSection(wanted, settingsUi.last, available);
  const changed = id !== settingsUi.last;
  settingsUi.last = id;
  for (const s of SETTINGS_SECTIONS) {
    const tab = settingsEl(`settings-tab-${s}`);
    tab.hidden = !available.includes(s);
    tab.setAttribute('aria-selected', String(s === id));
    tab.tabIndex = s === id ? 0 : -1;
    settingsEl(`settings-panel-${s}`).hidden = s !== id;
  }
  // The panels share one scrolling box: a section starts at its top.
  if (changed) settingsEl('settings-dialog').querySelector('.settings-panels').scrollTop = 0;
  if (!isRead) readSettingsSection(id);
}

/* What is kept outside the page (the permission, the machine's persona switch) may have changed since: read as its section is shown. */
function readSettingsSection(id) {
  if (id === 'notify') drawNotifyDialog();
  if (id === 'agents') drawAgentsSetting();
  if (id === 'personas') drawPersonasSetting();
}

const focusSettingsTab = () => settingsEl(`settings-tab-${settingsUi.last}`).focus();

function drawSettings() {
  for (const radio of document.querySelectorAll('input[name="settings-theme"]')) radio.checked = radio.value === (prefs.theme || 'system');
  const appNameInput = settingsEl('settings-app-name');
  if (appNameInput && document.activeElement !== appNameInput) appNameInput.value = prefs.appName || '';
  drawDisplayDialog();
  drawNotifyDialog();
}

/* Open the settings, on `section` when one is given. Already open, they stay as they are but for that: the same key press may arrive from
   the page and from the app's menu. */
function openSettings(section) {
  const dlg = settingsEl('settings-dialog');
  if (dlg.open) {
    // With no section asked for, the control the person is on keeps the focus.
    if (section) showSettingsSection(section);
    if (section || !dlg.contains(document.activeElement)) focusSettingsTab();
    return;
  }
  settingsUi.opener = document.activeElement;
  settingsUi.beneath = settingsUi.opener?.closest?.('dialog[open]') || [...document.querySelectorAll('dialog[open]')].pop() || null;
  drawSettings();
  dlg.showModal();
  showSettingsSection(section);
  focusSettingsTab();
}

/* The page has learned whether it serves several boards (boot, main.js). Settings opened before that lack the sections that depend on it. */
function settingsBoardsKnown() {
  if (settingsEl('settings-dialog').open) showSettingsSection();
}

/* What may take the focus inside a dialog that is still open beneath. */
const SETTINGS_FOCUSABLE = 'button, a[href], input, select, textarea, summary, iframe, [tabindex], [contenteditable="true"]';
/* Whether the element takes the focus, found by giving it: which ones do (a report's frame, a box that scrolls) is the browser's to say. */
function settingsTakesFocus(el) {
  if (el === document.body) return false;
  if (document.activeElement !== el) el.focus?.();
  return document.activeElement === el;
}

function returnSettingsFocus() {
  const beneath = settingsUi.beneath?.open ? settingsUi.beneath : [...document.querySelectorAll('dialog[open]')].pop() || null;
  const fallback = (typeof isNarrowViewport === 'function' && isNarrowViewport() && settingsEl('nav-more')) || settingsEl('btn-settings');
  const target = settingsReturnTarget(settingsUi.opener, beneath, fallback, settingsTakesFocus);
  settingsUi.opener = settingsUi.beneath = null;
  if (target !== beneath) return target?.focus();
  // The browser may have put the focus back inside it already.
  if (beneath.contains(document.activeElement)) return;
  ([...beneath.querySelectorAll(SETTINGS_FOCUSABLE)].find(settingsTakesFocus) || beneath).focus();
}

{
  const dlg = settingsEl('settings-dialog'), btn = settingsEl('btn-settings'), hint = settingsShortcutHint();
  btn.title = `設定 (${hint.text})`;
  btn.setAttribute('aria-label', btn.title);
  btn.setAttribute('aria-keyshortcuts', hint.aria);

  // On the window and in the capture phase, ahead of every other handler: the shortcut works, and types nothing, in a session terminal,
  // in a text field and over an open dialog.
  window.addEventListener('keydown', e => {
    if (isSettingsShortcut(e)) {
      e.preventDefault();
      e.stopPropagation();
      openSettings();
      return;
    }
    const escape = settingsEscape(e, dlg, [document.body, document.documentElement]);
    if (escape === 'close') dlg.close();
    // The key is left to the IME, and only the `cancel` it may raise is stopped (as dialog-stack.js does).
    if (escape === 'ime') { settingsUi.imeEscape = true; setTimeout(() => { settingsUi.imeEscape = false; }); }
  }, true);
  dlg.addEventListener('cancel', e => {
    if (!settingsUi.imeEscape) return;
    settingsUi.imeEscape = false;
    e.preventDefault();
  });
  // `close` comes after the call that closed it: not when the settings were opened again since.
  dlg.addEventListener('close', () => {
    if (dlg.open) return;
    settingsSwipeClear();
    dlg.classList.remove('is-typing');
    returnSettingsFocus();
  });
  // A click on the backdrop is a click on the dialog itself. The press must have been there too: a drag of the opacity slider that is let
  // go outside is not one.
  let pressed = null;
  dlg.addEventListener('pointerdown', e => { pressed = e.target; });
  // As a sheet on a phone, the tap outside is the sheet's (sheet.js).
  dlg.addEventListener('click', e => { if (e.target === dlg && pressed === dlg && !sheetOn(dlg)) dlg.close(); });
  // The software keyboard is told by a window that got lower since the field took the focus, and only as the window changes: a press takes
  // the focus from the field before it is let go, and a sheet that shrank then would leave what is pressed somewhere else.
  const typesIn = el => !!el?.matches?.('#settings-dialog input[type="text"]');
  let heightBefore = 0;
  dlg.addEventListener('focusin', e => { if (typesIn(e.target) && !dlg.classList.contains('is-typing')) heightBefore = innerHeight; });
  window.addEventListener('resize', () => {
    dlg.classList.toggle('is-typing', dlg.open && typesIn(document.activeElement) && innerHeight < heightBefore - SETTINGS_KEYBOARD_MIN_PX);
  });
  sheetAttachDialog(dlg, () => dlg.close(), settingsSwipe);

  const tablist = dlg.querySelector('[role="tablist"]');
  tablist.addEventListener('click', e => {
    const tab = e.target.closest('[data-settings-tab]');
    if (!tab) return;
    showSettingsSection(tab.dataset.settingsTab);
    // WebKit does not focus a button that is clicked, and the arrows are heard on the tabs.
    focusSettingsTab();
  });
  tablist.addEventListener('keydown', e => {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const next = settingsTabStep(e.key, settingsUi.last, settingsShown());
    if (!next) return;
    e.preventDefault();
    showSettingsSection(next);
    focusSettingsTab();
  });
  // The tabs are a row in a narrow window (settings.css).
  const narrow = window.matchMedia?.('(max-width: 720px)');
  const orient = () => tablist.setAttribute('aria-orientation', narrow.matches ? 'horizontal' : 'vertical');
  if (narrow) { orient(); narrow.addEventListener?.('change', orient); }

  for (const radio of document.querySelectorAll('input[name="settings-theme"]')) {
    radio.addEventListener('change', () => {
      if (!radio.checked) return;
      const theme = cleanTheme(radio.value);
      if (theme) prefs.theme = theme; else delete prefs.theme;
      savePrefs();
      applyTheme();
    });
  }

  const appNameInput = settingsEl('settings-app-name');
  if (appNameInput) {
    const saveAppName = (syncInput = false) => {
      const prev = cleanAppName(prefs.appName);
      const name = cleanAppName(appNameInput.value);
      if (name) {
        prefs.appName = name;
        if (name !== prev) delete prefs.appNameSource;
      } else {
        delete prefs.appName;
        delete prefs.appNameSource;
      }
      if (syncInput && appNameInput.value !== (name || '')) appNameInput.value = name || '';
      savePrefs();
      applyAppName();
    };
    appNameInput.addEventListener('input', () => {
      if (settingsUi.composing === appNameInput) return;
      saveAppName(false);
    });
    appNameInput.addEventListener('change', () => saveAppName(true));
    appNameInput.addEventListener('compositionend', () => saveAppName(false));
  }

  // For the app's menu item (app/src-tauri/src/main.rs). A menu choice must not open a dialog in the middle of an IME conversion.
  window.addEventListener('compositionstart', e => { settingsUi.composing = e.target; }, true);
  window.addEventListener('compositionend', () => { settingsUi.composing = null; }, true);
  window.__adjOpenSettings = () => {
    // A field that went away mid-conversion sends no `compositionend`: only the one that still has the focus counts.
    if (settingsUi.composing?.isConnected && settingsUi.composing === document.activeElement) return;
    openSettings();
  };
}
