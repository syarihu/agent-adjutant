/* Keys that move around the board without the pointer, as Slack's do: Cmd+1…9 switch the organisation, Option+↑/↓ move between the
   sessions of 「いまの仕事」, and Option+Shift+↑/↓ between the unread ones; Option+Cmd+1…9 open and close the Nth panel of the tool window
   strip at the right edge of 「いまの仕事」 (macOS only). The first half is pure (which keys, and which row is next); the second half applies
   the rules of where they work and does the action. */

/* Which board shortcut a keydown is, or null. Exact modifiers: Cmd+Shift+1 or Option+Cmd+↑ are not ours. No IME conversion open, no
   key held down does not act again (it would churn terminals and history): `repeat` says so, and the caller takes the key without
   acting, so that the repeats do not reach a terminal as escape sequences. `mac` is whether the modifier is Option (Alt elsewhere); the organisation
   keys exist only in the macOS app (`app`): in a browser tab Cmd+1…9 are the browser's own tab switch, which the page leaves alone.
   The digit is read from `e.code`, so a layout that types the digits with Shift (AZERTY) still has Cmd+1…9. The strip's keys are Option+Cmd+digit
   (the same `e.code`), which is no other key's: the organisations' are Cmd+digit alone. They are for macOS only (`mac`), in the app and in a browser
   tab alike; elsewhere there is no key for the strip. */
function boardShortcut(e, { mac = IS_MAC, app = isAppShell() } = {}) {
  if (e.type && e.type !== 'keydown') return null;
  if (e.isComposing || e.keyCode === 229) return null;
  const repeat = !!e.repeat;
  if (mac && app && e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey) {
    const n = /^Digit([1-9])$/.exec(String(e.code ?? ''))?.[1];
    if (n) return { kind: 'org', n: Number(n), repeat };
  }
  if (mac && e.metaKey && e.altKey && !e.ctrlKey && !e.shiftKey) {
    const n = /^Digit([1-9])$/.exec(String(e.code ?? ''))?.[1];
    if (n) return { kind: 'side', n: Number(n), repeat };
  }
  if (e.altKey && !e.metaKey && !e.ctrlKey && (e.key === 'ArrowUp' || e.key === 'ArrowDown')) {
    return { kind: 'move', dir: e.key === 'ArrowDown' ? 1 : -1, unread: !!e.shiftKey, repeat };
  }
  return null;
}

/* The row a move goes to. `order` is what the list draws, in order: { key, target, unread } for each place a row, a hub chip or a
   parent heading is, `key` null for the ones that are not sessions and `target` false for them; `at` is the index of the place the
   selection is marked on (-1 for none). A key drawn twice (a band and the tree) counts at its first place, and the row the selection
   is on is never the answer. Down goes to the first target after `at`, Up to the last one before it; with nothing marked, to the first
   (Down) or the last (Up). When there is none past the end, `wrap` goes round to the other end, else the answer is null (stay).
   `unread` narrows the targets to the unread rows. Returns the key, or null. */
function workMoveTarget(order, at, dir, unread = false, wrap = false) {
  const current = at >= 0 ? order[at]?.key ?? null : null;
  const seen = new Set();
  const targets = [];
  order.forEach((p, i) => {
    if (!p.target || p.key == null || seen.has(p.key)) return;
    seen.add(p.key);
    if (p.key !== current && (!unread || p.unread)) targets.push({ key: p.key, i });
  });
  if (!targets.length) return null;
  const found = at < 0 ? targets[dir > 0 ? 0 : targets.length - 1]
    : dir > 0 ? targets.find(t => t.i > at) : [...targets].reverse().find(t => t.i < at);
  if (found) return found.key;
  if (!wrap) return null;
  return (dir > 0 ? targets[0] : targets[targets.length - 1]).key;
}

/* How the keys are named on this platform: what a person reads, and aria-keyshortcuts. */
function boardMoveHint(mac = IS_MAC) {
  const text = mac ? '⌥↑ / ⌥↓ で前後のセッション、⌥⇧↑ / ⌥⇧↓ で前後の未読'
    : 'Alt+↑ / Alt+↓ で前後のセッション、Alt+Shift+↑ / Alt+Shift+↓ で前後の未読';
  return { text, aria: 'Alt+ArrowUp Alt+ArrowDown Alt+Shift+ArrowUp Alt+Shift+ArrowDown' };
}
const orgShortcutText = n => `⌘${n}`;
const orgShortcutAria = n => `Meta+${n}`;

/* ── drawing and keys ── */

/* The text fields, where Option+↑/↓ move the caret and Cmd+digit may be typed into: not ours there. A checkbox or a button has no caret.
   The terminal's own text area (xterm's helper) is the terminal, which has its own rule, and so has the emulator's (`.emu-input`, which
   only receives what is typed at the screen and has no caret to move), so ⌥⌘1–9 and ⌥↑/↓ work while the screen has the keyboard. */
function boardInTextField(el) {
  if (!el || el.closest?.('.adj-terminal, .emu-input')) return false;
  if (el.isContentEditable) return true;
  const tag = String(el.tagName || '').toLowerCase();
  if (tag === 'textarea' || tag === 'select') return true;
  return tag === 'input' && !/^(button|checkbox|radio|submit|reset|range|image|file|color)$/i.test(el.type || 'text');
}

/* The action a keydown asks for, or null when it is not ours here or there is nothing to do: the key is then left to whoever
   would have had it. `fromTerminal` is that the key came through a session terminal, which keeps the keyboard afterwards. */
function planBoardShortcut(e, { fromTerminal = false } = {}) {
  const sc = boardShortcut(e);
  if (!sc) return null;
  // A modal dialog has the keyboard, and a text field has its own use of these keys.
  // The task panel shown as a dialog (a scrim over the page, `body.panel-pop`) counts as one.
  if (document.querySelector('dialog[open]') || document.body.classList.contains('panel-pop')) return null;
  if (!fromTerminal && boardInTextField(e.target)) return null;
  if (sc.kind === 'org') {
    const orgs = multiBoard ? orgList(boards, work.doc) : [];
    const org = orgs[sc.n - 1];
    if (!org || org.login === currentOrg()) return null;
    return () => {
      // The menu may be open (hover or focus): it is shut without taking the keyboard to the button.
      // A menu item that had the keyboard is about to go: the keyboard goes back to the button, as when the menu is chosen from.
      const held = document.getElementById('org-menu')?.contains(document.activeElement);
      closeOrgMenu(held);
      // A menu the pointer holds open (CSS hover) is shut too, until the pointer leaves, as the menu's own choice does. Only while the
      // pointer is on it: `.shut` is cleared by leaving, so set elsewhere it would keep the menu from opening on the next hover.
      // (closeOrgMenu(true) sets it whatever the pointer does, so it is put right here both ways.)
      const sw = document.getElementById('org-switch');
      sw?.classList.toggle('shut', sw.matches(':hover'));
      switchOrg(org.login, { focusTerm: fromTerminal });
    };
  }
  if (sc.kind === 'side') {
    // Only where the strip is: elsewhere the key is not taken, and the panel it names is not opened behind another view.
    const id = sideToolsOn() ? sideToolsIdAt(sc.n) : null;
    if (!id) return null;
    // A popover that is a dialog by role (the TODO's, a stack's) has the keyboard as a native dialog does: the key is not taken from it.
    if (document.activeElement?.closest?.('[role="dialog"]:not([hidden])')) return null;
    // A held key takes the key but toggles once. From a terminal the keyboard stays in it: the panel opens beside it.
    return sc.repeat ? () => {} : () => sideToolsToggle(id, { focus: !fromTerminal });
  }
  // Only 「いまの仕事」: elsewhere the keys keep their meaning (scrolling the page).
  if (!boardMoveKeysOn()) return null;
  // A held key takes the key but moves once.
  // From a row's button the keyboard follows the selection, so that Enter acts on what is selected.
  const fromRow = !fromTerminal && !!e.target?.closest?.('#wk-groups .wk-row[data-wk]');
  return sc.repeat ? () => {} : () => workMove(sc, fromTerminal, fromRow);
}

/* Whether Option+↑/↓ move between sessions here: in 「いまの仕事」 only. The menus that use plain arrows (organisations, repositories, the
   terminal heading's ⋯) leave Option+arrows to the board where this holds. */
const boardMoveKeysOn = () => view === 'work' && nav.list !== 'review';

/* Move the selection of 「いまの仕事」 to the previous or next row (or unread row), as a click on it would. */
function workMove(sc, fromTerminal, fromRow = false) {
  const root = document.getElementById('wk-groups');
  if (!root) return;
  // A folded group's rows stay in the page, inert, while the fold closes: they are not in the list any more.
  const places = [...root.querySelectorAll('.wk-row[data-wk], [data-wk-hub], [data-wk-parent]')].filter(el => !el.closest('[inert]'));
  const order = places.map(el => {
    const r = el.matches('.wk-row[data-wk]') ? work.rowsByKey.get(el.dataset.wk) : null;
    return { key: r ? r.key : null, target: !!r, unread: !!r && r.cls === 'new' };
  });
  const at = places.findIndex(el => el.getAttribute('aria-current') === 'true');
  const key = workMoveTarget(order, at, sc.dir, sc.unread, sc.unread);
  if (key == null) {
    // Past the end of a plain move is the end: nothing to say. No other unread row is a thing to say, as the badge may still count rows the list does not show.
    if (sc.unread) note('一覧に表示中のほかの未読はありません');
    return;
  }
  const row = work.rowsByKey.get(key);
  if (!row) return;
  // The terminal that had the keyboard hands it to the next session's, once, when it is mounted.
  if (fromTerminal && row.s?.id) workTerm.focusFor = `${row.board}/${row.s.id}`;
  selectWorkRow(row);
  // Looked up now: selecting may have drawn the list again.
  const el = document.getElementById('wk-groups')?.querySelector(`.wk-row[data-wk="${CSS.escape(key)}"]`);
  if (fromRow) el?.focus({ preventScroll: true });
  if (!el) return;
  el.scrollIntoView({ block: 'nearest' });
  // The repository heading sticks over the top of the list: a row scrolled up to the top would be under it.
  // The repository's group: a row may be inside a hub's or a parent's group nested in it.
  const head = el.closest('#wk-groups > .wk-group')?.querySelector(':scope > .wk-head.repo');
  const scroll = el.closest('.wk-list-scroll');
  if (head && scroll) {
    const under = head.getBoundingClientRect().bottom - el.getBoundingClientRect().top;
    if (under > 0) scroll.scrollTop -= under;
  }
}

/* Run the shortcut a keydown is, if it is one: the key is taken (preventDefault) only when there is something to do. From a terminal the
   action runs after the key has been dispatched, as selecting disposes the terminal that is dispatching it. Returns whether it was taken. */
function runBoardShortcut(e, { fromTerminal = false } = {}) {
  const act = planBoardShortcut(e, { fromTerminal });
  if (!act) return false;
  e.preventDefault();
  if (fromTerminal) queueMicrotask(act); else act();
  return true;
}

// The list says which keys move through it (a tooltip on its scrolling part; rows and headings with their own tooltips keep theirs).
(() => {
  const hint = boardMoveHint();
  const list = document.getElementById('wk-list');
  const scroll = document.getElementById('wk-task-scroll');
  if (list) list.setAttribute('aria-keyshortcuts', hint.aria);
  if (scroll) scroll.title = hint.text;
})();

/* The one-shot focus of a move that came from a terminal is for the next session's terminal only while the keyboard has gone nowhere else:
   a mount that comes late (the session is restarting) must not take it from a control the person has moved to since. The move itself
   fires no such event: the terminal that had the keyboard is disposed, which blurs without a focusin, and the new terminal's own text area is inside `.adj-terminal`. */
document.addEventListener('focusin', e => {
  if (workTerm.focusFor && !e.target.closest?.('.adj-terminal')) workTerm.focusFor = null;
});
