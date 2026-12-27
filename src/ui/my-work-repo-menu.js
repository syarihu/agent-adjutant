/* ── いまの仕事: the repository menu over the list ──
   Which repository the list is narrowed to, and the menu that chooses it. Loaded after my-work.js: it calls `wk` as it loads, and
   here its `document` listeners stay registered before those of the files that follow. */

/* The repository the list is narrowed to (nwo, lowercase), or '' for all of the organisation's: the saved one only while it is a repository of the organisation. */
function workRepoChoice() {
  const org = orgList(boards, work.doc).find(o => o.login === currentOrg());
  return prefs.workRepo && org?.repos.some(r => r.toLowerCase() === prefs.workRepo) ? prefs.workRepo : '';
}

/* The items of the repository menu: the whole organisation, then each repository, the chosen one checked. Pure, for the tests. */
function workRepoMenuHtml(repos, choice) {
  const item = (value, label) => `<button type="button" class="wk-repo-item" role="menuitemradio" aria-checked="${value === choice}" data-wk-repo="${esc(value)}" tabindex="-1"><span class="wk-repo-item-name">${esc(label)}</span><span class="material-symbols-outlined wk-repo-check" aria-hidden="true">check</span></button>`;
  return item('', 'すべてのリポジトリ') + repos.map(r => item(r.toLowerCase(), r)).join('');
}
const workRepoLabel = (repos, choice) => repos.find(r => r.toLowerCase() === choice) || 'すべてのリポジトリ';

/* The button says the repository chosen; the menu is drawn again only when its items change, so a poll does not close or refocus it. */
function renderWorkRepoFilter() {
  const btn = wk('wk-repo-btn'), menu = wk('wk-repo-menu');
  if (!btn || !menu) return;
  const org = orgList(boards, work.doc).find(o => o.login === currentOrg());
  const repos = org ? org.repos : [];
  const choice = workRepoChoice();
  const name = workRepoLabel(repos, choice);
  wk('wk-repo-name').textContent = name;
  btn.setAttribute('aria-label', `リポジトリ: ${name}`);
  btn.title = `リポジトリ: ${name}`;
  const sig = JSON.stringify([repos, choice]);
  if (menu.dataset.sig === sig) return;
  menu.dataset.sig = sig;
  const held = menu.contains(document.activeElement) ? document.activeElement.dataset.wkRepo : null;
  menu.innerHTML = workRepoMenuHtml(repos, choice);
  if (held != null) workRepoItems().find(b => b.dataset.wkRepo === held)?.focus({ preventScroll: true });
}

const workRepoItems = () => [...wk('wk-repo-menu').querySelectorAll('[role="menuitemradio"]')];
let workRepoDismissed = false;

/* Open, as the organisation menu does: the keyboard goes into it only when asked. */
function openWorkRepoMenu({ focus = true } = {}) {
  wk('wk-repo-menu').hidden = false;
  wk('wk-repo-btn').setAttribute('aria-expanded', 'true');
  if (focus) (workRepoItems().find(b => b.getAttribute('aria-checked') === 'true') || workRepoItems()[0])?.focus();
}

/* Shut. `refocus` gives the keyboard back to the button and keeps the hover (`.shut`, until the pointer leaves) and the focus from opening it again. */
function closeWorkRepoMenu(refocus = false) {
  const menu = wk('wk-repo-menu');
  if (!menu) return;
  if (refocus) {
    workRepoDismissed = true;
    wk('wk-repo-filter').classList.add('shut');
  }
  if (!menu.hidden) {
    menu.hidden = true;
    wk('wk-repo-btn').setAttribute('aria-expanded', 'false');
  }
  if (refocus) wk('wk-repo-btn').focus();
}

function chooseWorkRepo(value) {
  closeWorkRepoMenu(true);
  if (value === workRepoChoice()) return;
  prefs.workRepo = value;
  savePrefs();
  renderWorkBadge();
  renderWorkList();
}

wk('wk-repo-btn').addEventListener('click', () => { if (wk('wk-repo-menu').hidden) openWorkRepoMenu(); else closeWorkRepoMenu(true); });
wk('wk-repo-btn').addEventListener('focus', () => {
  if (wk('wk-repo-btn').matches(':focus-visible') && !workRepoDismissed && wk('wk-repo-menu').hidden) openWorkRepoMenu({ focus: false });
});
wk('wk-repo-btn').addEventListener('blur', () => { workRepoDismissed = false; });
wk('wk-repo-btn').addEventListener('keydown', e => {
  // Option+↑/↓ are the board's shortcuts (shortcuts.js), not the menu's.
  if (e.altKey) return;
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); openWorkRepoMenu({ focus: true }); }
  else if (e.key === 'Escape' && !wk('wk-repo-menu').hidden) { e.preventDefault(); e.stopPropagation(); closeWorkRepoMenu(true); }
});
wk('wk-repo-filter').addEventListener('pointerleave', () => wk('wk-repo-filter').classList.remove('shut'));
document.addEventListener('focusout', e => {
  if (wk('wk-repo-menu').hidden) return;
  // A null target is a redraw or a click on nothing: the pointer handler below has the clicks.
  if (e.relatedTarget && !e.relatedTarget.closest('#wk-repo-filter')) closeWorkRepoMenu();
});
wk('wk-repo-menu').addEventListener('click', e => {
  const b = e.target.closest('[data-wk-repo]');
  if (b) chooseWorkRepo(b.dataset.wkRepo);
});
wk('wk-repo-menu').addEventListener('keydown', e => {
  if (e.altKey) return;
  const items = workRepoItems();
  const at = items.indexOf(document.activeElement);
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeWorkRepoMenu(true); }
  else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    e.preventDefault();
    items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1) + items.length) % items.length].focus();
  } else if (e.key === 'Tab') closeWorkRepoMenu();
});
document.addEventListener('pointerdown', e => {
  if (!e.target.closest('#wk-repo-menu, #wk-repo-btn')) closeWorkRepoMenu();
});
