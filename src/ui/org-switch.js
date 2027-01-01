/* ── The organisation switch at the head of the sidebar ────────────────────────────────────────────
   One button (the organisation's avatar, with how many things wait in the others, and its name under it) and a menu of the
   organisations. The menu opens on hover (CSS only), on keyboard focus of the button, and on a tap. On a phone-width
   window in the browser it is a bottom sheet instead (sheet.js), which only a press or an arrow key opens. What it selects is
   `currentOrg()` (org.js); the list in 「いまの仕事」 and the request dialog read that. */

/* Not `wk` (my-work.js): this file is read before it, and binds its listeners as it loads. */
const orgEl = id => document.getElementById(id);
const orgMenuItems = () => [...orgEl('org-menu').querySelectorAll('[role="menuitemradio"]')];
const orgInitial = name => ([...String(name || '')][0] || '?').toUpperCase();
/* Avatars that failed to load: not asked for again when the switch is drawn again. */
const orgBadAvatars = new Set();
/* The menu was closed with the keyboard on the button: focusing it again must not open the menu again, until focus has left. */
let orgDismissed = false;
/* The menu as a bottom sheet; null on a page without the switch. Open or on its way out, it is closed as one even when the window is not phone-width any more. */
let orgSheet = null;

/* The avatar: the initial, with the picture over it when GitHub gave one. A picture that fails is taken off (`orgWatchAvatars`),
   which leaves the initial. */
function orgAvatarHtml(org) {
  const url = orgIcon(org.login)?.avatarUrl;
  const img = url && /^https:\/\//.test(url) && !orgBadAvatars.has(url)
    ? `<img class="org-ava" src="${esc(url)}" referrerpolicy="no-referrer" alt="" data-org-img>` : '';
  return `<span class="org-ava-box"><span class="org-ini" aria-hidden="true">${esc(orgInitial(org.name))}</span>${img}</span>`;
}

/* The `error` listener of each picture, attached after the markup is in (no inline handler); one that failed before the listener was there is found by `complete`. */
function orgWatchAvatars(root) {
  for (const img of root.querySelectorAll('img[data-org-img]')) {
    const drop = () => { orgBadAvatars.add(img.getAttribute('src')); img.remove(); };
    img.addEventListener('error', drop, { once: true });
    if (img.complete && !img.naturalWidth) drop();
  }
}

function renderOrgSwitch() {
  // The selected organisation can change with no event (the document read, a repository unregistered).
  if (typeof syncReviewRail === 'function') syncReviewRail();
  const btn = orgEl('org-btn');
  if (!btn) return;
  const menu = orgEl('org-menu');
  const orgs = multiBoard ? orgList(boards, work.doc) : [];
  if (!orgs.length) {
    // Nothing to choose between (one board served alone, or nothing registered yet): the plain badge.
    closeOrgMenu();
    btn.hidden = true;
    orgEl('org-fallback').hidden = false;
    orgEl('org-items').innerHTML = '';
    btn.dataset.sig = '';
    return;
  }
  const current = currentOrg();
  const now = orgs.find(o => o.login === current) || orgs[0];
  // What the TODO would list after switching, by organisation: the TODO's own gathering, not narrowed.
  const counts = work.doc ? orgWaitCounts(todoMine(() => true), orgs) : new Map();
  const others = [...counts].filter(([login]) => login !== now.login).reduce((n, [, v]) => n + v, 0);
  orgEl('org-fallback').hidden = true;
  btn.hidden = false;
  const app = isAppShell();
  const sig = JSON.stringify([app, now.login, others, orgs.map(o => [o.login, o.name, orgIcon(o.login), counts.get(o.login) || 0]), [...orgBadAvatars]]);
  if (btn.dataset.sig === sig) return;
  btn.dataset.sig = sig;
  const label = `組織: ${now.name}（ほかの組織で待っているもの ${others} 件）${app ? '。⌘1〜⌘9 で切り替え' : ''}`;
  btn.setAttribute('aria-label', label);
  btn.title = label;
  btn.innerHTML = `<span class="org-ava-wrap">${orgAvatarHtml(now)}<span class="rail-badge org-badge${others ? '' : ' zero'}">${others}</span></span>`
    + `<span class="org-n"><span class="org-short">${esc(now.name)}</span><span class="material-symbols-outlined" aria-hidden="true">unfold_more</span></span>`;
  // The menu keeps the keyboard focus through a redraw while it is open. Only the rows are drawn: a sheet keeps its place, its drag and how far it is scrolled.
  const held = menu.contains(document.activeElement) ? document.activeElement.dataset.org : null;
  orgEl('org-items').innerHTML = orgs.map((o, i) => {
    const n = counts.get(o.login) || 0;
    // The shortcut of the first nine (shortcuts.js), only where it exists: the macOS app.
    const key = app && i < 9 ? `<span class="org-key" aria-hidden="true">${orgShortcutText(i + 1)}</span>` : '';
    const keyAttr = app && i < 9 ? ` aria-keyshortcuts="${orgShortcutAria(i + 1)}"` : '';
    const kind = orgIcon(o.login)?.kind === 'user' ? '<span class="org-tag">個人</span>' : '';
    return `<button type="button" class="org-item" role="menuitemradio" aria-checked="${o.login === now.login}" data-org="${esc(o.login)}"${keyAttr} tabindex="-1">${orgAvatarHtml(o)}<span class="org-item-name">${esc(o.name)}${kind}</span><span class="org-item-count${n ? '' : ' zero'}" title="${esc(`待っているもの ${n} 件`)}">${n}</span>${key}<span class="material-symbols-outlined org-check" aria-hidden="true">check</span></button>`;
  }).join('');
  orgWatchAvatars(btn);
  orgWatchAvatars(menu);
  if (held != null) orgMenuItems().find(b => b.dataset.org === held)?.focus({ preventScroll: true });
}

/* Open. The keyboard goes into the menu only when asked: focusing the button opens it without taking the focus away. */
function openOrgMenu({ focus = true, pushHistory = true } = {}) {
  const sheet = !!orgSheet && sheetEnabled();
  if (sheet) orgSheet.open({ pushHistory });
  else {
    orgEl('org-menu').hidden = false;
    orgEl('org-btn').setAttribute('aria-expanded', 'true');
  }
  if (!focus) return;
  const item = orgMenuItems().find(b => b.getAttribute('aria-checked') === 'true') || orgMenuItems()[0];
  // The sheet is still below the window: the browser would scroll the page to it.
  item?.focus({ preventScroll: sheet });
  if (sheet) sheetRevealRow(orgEl('org-items'), item);
}

/* Shut. `refocus` gives the keyboard back to the button, for when the menu was used from the keyboard or chosen from; it also
   keeps the hover from opening the menu again (`.shut`, until the pointer leaves) and the focus from doing so (`orgDismissed`). */
function closeOrgMenu(refocus = false) {
  const menu = orgEl('org-menu');
  if (!menu) return;
  if (orgSheet?.isUp()) return orgSheet.close({ refocus });
  if (refocus) {
    orgDismissed = true;
    orgEl('org-switch').classList.add('shut');
  }
  if (!menu.hidden) {
    menu.hidden = true;
    orgEl('org-btn').setAttribute('aria-expanded', 'false');
  }
  if (refocus) orgEl('org-btn').focus();
}

/* Choose an organisation. In 「いまの仕事」 its first session with a task is selected. Elsewhere a selection in another one is cleared, as nothing of it is in the list any more; so is a PR of 「レビュー」 of another listed organisation. */
function chooseOrg(login) {
  if (orgSheet?.isUp()) return chooseOrgInSheet(login);
  closeOrgMenu(true);
  switchOrg(login);
}

/* The same from the sheet, which has a history entry. When the choice moves the page, `go()` puts the new place in that entry and closes the
   sheet (`orgSheetLeave`), so back goes to the place before. When it does not, the entry goes with the sheet. */
function chooseOrgInSheet(login) {
  if (!orgSheet.isOpen()) return;
  const overCard = !!history.state?.adjTodoDetail;
  orgEl('org-btn').focus({ preventScroll: true });
  switchOrg(login);
  // The TODO's card that was open is not in the new organisation, and its list is shown: the card's own entry would make back do nothing.
  if (orgSheet.isOpen()) orgSheet.close({ steps: overCard && view === 'todo' && !todo.narrowOpen ? 2 : 1 });
}

/* The page moves (`go()`, nav.js) while the sheet is open. `stay` is that the address is the same: the sheet's entry is then taken away,
   and not left to be replaced. Returns whether the sheet was open. */
function orgSheetLeave(stay) {
  if (!orgSheet?.isOpen()) return false;
  orgSheet.close({ pop: stay });
  return true;
}

/* The choice itself, for the menu and for Cmd+1…9 (shortcuts.js). `focusTerm` is that the keyboard was in a session terminal: the terminal of the
   session selected in the new organisation takes it. */
function switchOrg(login, { focusTerm = false } = {}) {
  if (login === currentOrg()) return;
  setCurrentOrg(login);
  if (view === 'work' && nav.list === 'review' && isPrRef(nav.task)) {
    // The choice outranks the PR in the address: its record, if it is not in yet, must not switch back when it comes.
    workFollowedAddr = `${nav.board}/${nav.task}`;
    const id = prIdOfRef(nav.task);
    const rec = othersById(id);
    // An organisation the page does not list stays in every list, so its PR is not cleared. A PR of an organisation that is off
    // has no record, and leaving it clears the PR too, or the middle would stay on the hidden text.
    if (rec ? !todoInScope()(rec.repo) : !othersOn(prefs, orgOf(id)) && orgOf(id) !== currentOrg()) return go({ board: 'all', view: 'work', list: 'review', task: null, pane: 'detail' });
  }
  if (view === 'work' && nav.list !== 'review') return workSelectFirst({ focusTerm });
  // The board in the address is of another organisation: its row is not in the list any more, so leave it for 「すべて」 of this one.
  const open = view === 'board' && nav.board && nav.board !== 'all' ? boards.find(b => b.slug === nav.board) : null;
  if (open && orgOf(open.nwo) !== currentOrg()) return go({ board: 'all', task: null });
  const sel = workSelected();
  const nwo = (sel?.repo || sel?.parent?.repo)?.nwo;
  if (nwo && orgOf(nwo) !== currentOrg()) go({ board: 'all', view: 'work', task: null, pane: 'detail' });
}

orgSheet = sheetAttachMenu({
  menu: orgEl('org-menu'), backdrop: orgEl('org-backdrop'), btn: orgEl('org-btn'), mark: 'adjOrgSheet', scroller: '#org-items',
  reopen: () => {
    if (!sheetEnabled() || orgEl('org-btn').hidden) return false;
    openOrgMenu({ focus: false, pushHistory: false });
    return true;
  },
});
orgEl('org-btn').addEventListener('click', () => { if (orgSheet.isUp() ? !orgSheet.isOpen() : orgEl('org-menu').hidden) openOrgMenu(); else closeOrgMenu(true); });
orgEl('org-btn').addEventListener('focus', () => {
  // Closing the sheet gives the focus back to the button, which must not open it again.
  if (sheetEnabled()) return;
  if (orgEl('org-btn').matches(':focus-visible') && !orgDismissed && orgEl('org-menu').hidden) openOrgMenu({ focus: false });
});
orgEl('org-btn').addEventListener('blur', () => { orgDismissed = false; });
orgEl('org-btn').addEventListener('keydown', e => {
  // Option+↑/↓ are the board's shortcuts (shortcuts.js) where they move between sessions, not the menu's; elsewhere they still open it.
  if (e.altKey && boardMoveKeysOn()) return;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); openOrgMenu({ focus: true }); }
  else if (e.key === 'Escape' && !orgEl('org-menu').hidden) { e.preventDefault(); e.stopPropagation(); closeOrgMenu(true); }
});
orgEl('org-switch').addEventListener('pointerleave', () => orgEl('org-switch').classList.remove('shut'));
document.addEventListener('focusout', e => {
  if (orgEl('org-menu').hidden || orgSheet.isUp()) return;
  // A null target is a redraw or a click on nothing: the pointer handler below has the clicks.
  if (e.relatedTarget && !e.relatedTarget.closest('#org-switch')) closeOrgMenu();
});
orgEl('org-menu').addEventListener('click', e => {
  if (orgSheet.takeClick()) return;
  const b = e.target.closest('[data-org]');
  if (b) chooseOrg(b.dataset.org);
});
orgEl('org-menu').addEventListener('keydown', e => {
  if (e.altKey && boardMoveKeysOn()) return;
  const items = orgMenuItems();
  const at = items.indexOf(document.activeElement);
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeOrgMenu(true); }
  else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1) + items.length) % items.length].focus();
  } else if (e.key === 'Tab') closeOrgMenu();
});
document.addEventListener('pointerdown', e => {
  // The sheet has its backdrop, which closes it when the tap is let go: closed here, the tap would press what is under it.
  if (orgSheet.isUp()) return;
  if (!e.target.closest('#org-menu, #org-btn')) closeOrgMenu();
});

// The window became phone-width or stopped being: the menu that is open is drawn as the other kind, so it closes. The macOS app has one kind.
narrowMedia?.addEventListener?.('change', () => {
  if (isAppShell() || (orgEl('org-menu').hidden && !orgSheet.isUp())) return;
  const held = orgEl('org-menu').contains(document.activeElement);
  if (orgSheet.isUp()) orgSheet.close({ immediate: true });
  else closeOrgMenu();
  if (!held) return;
  orgDismissed = true;
  orgEl('org-btn').focus({ preventScroll: true });
});

// Another organisation was selected (the menu, or the address moved to a row of one): the filter on one repository does not carry over.
onOrgChange(() => {
  prefs.workRepo = '';
  savePrefs();
  renderOrgSwitch();
  renderWorkBadge();
  if (view === 'work') renderWorkList();
});
