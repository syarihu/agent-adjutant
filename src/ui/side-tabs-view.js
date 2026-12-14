/* ── Tabs and a split for a panel that holds several of one kind: the page's half (side-tabs.js has the state and the markup) ──
   `sideTabsCreate(host, options)` fills `host` with a row of tabs over the screens of the panel (its "panes", which the panel makes and
   owns) and, when the person has split, a second side to its right with a row of its own. It knows nothing of what a pane holds: the panel
   gives the labels and the panes, tells it the tabs there are (`setIds`) and the width of the work area (`setArea`, which folds a split to
   tabs where there is no room), and is told through `onChange({ layout, visible, ids, folded })` which panes are on screen and in which
   layout whenever either changes. The tabs are a tablist (the arrows, Home and End move between them, and Alt with an arrow moves one), and
   each has a pane named by `aria-controls` / `aria-labelledby`. The menu of the selected tab (「右に分割」, 「左に移す」, 「分割を戻す」) opens from a
   button in its row, or from the context menu key on a tab, and is a menu the arrows move through, closed by Escape (which is then not the
   panel's), a press outside and Tab. Loaded after side-tabs.js. */

function sideTabsCreate(host, { prefix, labelOf, paneOf, splitBounds, tablistLabel = 'タブ', onChange = () => {}, add = null, extras = () => [], onExtra = () => {} }) {
  let st = stNew();
  let area = 0;
  let layout = 'tabs';
  let menu = null;
  // The side whose add button was used last, which what is added by it goes to.
  let addSide = 'left';
  host.classList.add('st-frame');
  host.innerHTML = '<div class="st-note" role="status" hidden></div><div class="st-sides">'
    + '<div class="st-side" data-st-side="left"><div class="st-row"></div><div class="st-panes"></div></div>'
    + '<div class="st-side" data-st-side="right" hidden><div class="st-row"></div><div class="st-panes"></div></div></div>';
  const sidesEl = host.querySelector('.st-sides');
  const noteEl = host.querySelector('.st-note');
  const sideEl = side => host.querySelector(`.st-side[data-st-side="${side}"]`);
  const menuOf = id => stMenu(st, id).length + extras(id).length;
  const tabEl = id => host.querySelector(`[data-st-tab="${CSS.escape(id)}"]`);

  function closeMenu({ focus = false } = {}) {
    if (!menu) return;
    const { el, btn, off } = menu;
    menu = null;
    off();
    el.remove();
    btn?.setAttribute('aria-expanded', 'false');
    if (focus) btn?.focus({ preventScroll: true });
  }

  function paint() {
    closeMenu();
    const active = document.activeElement;
    const keep = host.contains(active) ? { tab: active.dataset?.stTab || null, menu: active.classList?.contains('st-menu-btn') ? active.closest('.st-side')?.dataset.stSide : null, add: active.classList?.contains('st-add-btn') ? active.closest('.st-side')?.dataset.stSide : null } : null;
    const rows = stRows(st, layout);
    const visible = stVisible(st, layout);
    sidesEl.dataset.layout = layout;
    for (const side of ['left', 'right']) {
      const el = sideEl(side);
      const row = rows.find(r => r.side === side);
      el.hidden = !row;
      // A side that is not shown (the right one while the split is folded) holds no tabs and no menu button, so nothing in it can be found or take the keyboard.
      el.querySelector('.st-row').innerHTML = row ? stRowHtml(row, { prefix, labelOf, menuOf, tablistLabel, add: add ? add.label : '' }) : '';
    }
    // A pane is in the side its tab is in; the ones that are not on screen wait in the left, hidden, with the markup they had.
    for (const id of stAll(st)) {
      const pane = paneOf(id);
      if (!pane) continue;
      const row = rows.find(r => r.tabs.includes(id)) || rows[0];
      const target = sideEl(row.side).querySelector('.st-panes');
      pane.classList.add('st-pane');
      pane.id = stPaneId(prefix, id);
      pane.setAttribute('role', 'tabpanel');
      pane.setAttribute('aria-labelledby', stTabId(prefix, id));
      if (pane.parentNode !== target) target.appendChild(pane);
      pane.hidden = !visible.includes(id);
    }
    noteEl.hidden = !stFolded(st, splitBounds, area);
    noteEl.textContent = noteEl.hidden ? '' : ST_FOLDED_NOTE;
    if (keep?.tab && tabEl(keep.tab)) tabEl(keep.tab).focus({ preventScroll: true });
    else if (keep?.add) {
      // The add button of the side it was in, if that is on screen, else of one that is.
      const own = sideEl(keep.add);
      ((!own.hidden && own.querySelector('.st-add-btn')) || host.querySelector('.st-side:not([hidden]) .st-add-btn'))?.focus({ preventScroll: true });
    } else if (keep?.menu) {
      // The button of the side it was in if that is on screen, else the one that is, else the selected tab: never an element that is hidden.
      const own = sideEl(keep.menu);
      const target = (!own.hidden && own.querySelector('.st-menu-btn')) || host.querySelector('.st-side:not([hidden]) .st-menu-btn') || host.querySelector('.st-side:not([hidden]) .st-tab[tabindex="0"]');
      target?.focus({ preventScroll: true });
    } else if (keep && active !== document.activeElement && active.isConnected && !active.closest('[hidden]')) {
      // Something in a pane (an emulator screen's text area) that was moved to the other side, and is still on screen: moving it let go of the keyboard.
      active.focus({ preventScroll: true });
    }
  }

  const info = () => ({ layout, visible: stVisible(st, layout), ids: stAll(st), folded: stFolded(st, splitBounds, area) });

  /* The state is replaced: the new layout is worked out, and everything is drawn and told. */
  function set(next) {
    st = next;
    layout = stLayout(st, splitBounds, area);
    paint();
    onChange(info());
  }

  function openMenu(id, btn) {
    if (!btn || !menuOf(id)) return closeMenu();
    openMenuHtml(id, btn, stMenuHtml(st, id, labelOf(id), extras(id)));
  }

  /* The menu is shown under the row of `btn`, the first item takes the keyboard, and it closes on a press outside, Escape and Tab. */
  function openMenuHtml(id, btn, html) {
    closeMenu();
    const row = btn.closest('.st-row');
    row.insertAdjacentHTML('beforeend', html);
    const el = row.lastElementChild;
    const outside = e => { if (!el.contains(e.target) && !btn.contains(e.target)) closeMenu(); };
    document.addEventListener('pointerdown', outside, true);
    menu = { id, el, btn, off: () => document.removeEventListener('pointerdown', outside, true) };
    btn.setAttribute('aria-expanded', 'true');
    el.querySelector('[role="menuitem"]:not([disabled])')?.focus({ preventScroll: true });
  }

  host.addEventListener('click', e => {
    const tab = e.target.closest('[data-st-tab]');
    if (tab) return set(stSelect(st, tab.dataset.stTab));
    const btn = e.target.closest('[data-st-menu]');
    if (btn) return menu && menu.btn === btn ? closeMenu({ focus: true }) : openMenu(btn.dataset.stMenu, btn);
    const plus = e.target.closest('[data-st-add]');
    if (plus) addSide = plus.closest('.st-side')?.dataset.stSide || 'left';
    if (plus && add) return menu && menu.btn === plus ? closeMenu({ focus: true }) : openMenuHtml(null, plus, stAddMenuHtml(add.items(), add.label));
    const pick = e.target.closest('[data-st-add-item]');
    if (pick && menu && !pick.disabled) {
      const owner = menu.btn;
      closeMenu();
      owner?.focus({ preventScroll: true });
      return add?.onPick(pick.dataset.stAddItem);
    }
    const extra = e.target.closest('[data-st-extra]');
    if (extra && menu) {
      const id = menu.id;
      closeMenu({ focus: true });
      return onExtra(extra.dataset.stExtra, id);
    }
    const act = e.target.closest('[data-st-act]');
    if (act && menu) {
      const id = menu.id;
      closeMenu();
      set(stApply(st, id, act.dataset.stAct));
      tabEl(id)?.focus({ preventScroll: true });
    }
  });

  host.addEventListener('contextmenu', e => {
    const tab = e.target.closest('[data-st-tab]');
    if (!tab) return;
    e.preventDefault();
    const id = tab.dataset.stTab;
    if (stSelect(st, id) !== st) set(stSelect(st, id));
    // The menu button is the one in the row the tab is in (the select above may have drawn the rows again).
    openMenu(id, tabEl(id)?.closest('.st-row')?.querySelector('.st-menu-btn'));
  });

  host.addEventListener('keydown', e => {
    if (e.isComposing || e.keyCode === 229) return;
    // The menu is open and the keyboard is in it or on the button that opened it (where every item may be disabled, it stays there).
    if (menu && (menu.el.contains(e.target) || menu.btn?.contains(e.target))) {
      const items = [...menu.el.querySelectorAll('[role="menuitem"]:not([disabled])')];
      const at = items.indexOf(document.activeElement);
      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); return closeMenu({ focus: true }); }
      if (e.key === 'Tab') return closeMenu();
      if (!items.length) return;
      const to = e.key === 'ArrowDown' ? items[(at + 1) % items.length] : e.key === 'ArrowUp' ? items[at < 0 ? items.length - 1 : (at - 1 + items.length) % items.length]
        : e.key === 'Home' ? items[0] : e.key === 'End' ? items[items.length - 1] : null;
      if (to) { e.preventDefault(); to.focus({ preventScroll: true }); }
      return;
    }
    const tab = e.target.closest?.('[data-st-tab]');
    if (!tab) return;
    const id = tab.dataset.stTab;
    if (e.altKey && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
      e.preventDefault();
      set(stMove(st, id, e.key === 'ArrowLeft' ? -1 : 1));
      return tabEl(id)?.focus({ preventScroll: true });
    }
    const ids = [...tab.closest('.st-tablist').querySelectorAll('[data-st-tab]')].map(t => t.dataset.stTab);
    const to = stNeighbour(ids, id, e.key);
    if (to == null) return;
    e.preventDefault();
    set(stSelect(st, to));
    tabEl(to)?.focus({ preventScroll: true });
  });

  return {
    /* The tabs there are now (the panel's list, in its order for the new ones). Drawn and told only when they changed. */
    setIds(ids, side = 'left') {
      const next = stSync(st, ids, side);
      if (JSON.stringify(next) !== JSON.stringify(st)) set(next);
    },
    /* Draws again with `labelOf` and the panes as they are now (a name changed), keeping the state. */
    refresh() {
      paint();
    },
    /* The work area's width: a split folds to tabs where it does not fit, and comes back when it does. */
    setArea(width) {
      area = Number(width) || 0;
      const next = stLayout(st, splitBounds, area);
      if (next === layout) {
        noteEl.hidden = !stFolded(st, splitBounds, area);
        noteEl.textContent = noteEl.hidden ? '' : ST_FOLDED_NOTE;
        return;
      }
      layout = next;
      paint();
      onChange(info());
    },
    select: id => set(stSelect(st, id)),
    /* A tab that is there already goes to the side whose add button was used last, and is selected. */
    place: id => set(stPlace(st, id, addSide)),
    /* The side whose add button was used last. */
    addedOn: () => addSide,
    /* A tab whose id has changed keeps its place and its selection. The pane of the new id has to be there (`paneOf`). */
    rename(from, to) {
      const next = stRename(st, from, to);
      if (next === st) return;
      // A tab that has the keyboard keeps it under its new id.
      const had = host.contains(document.activeElement) && document.activeElement.dataset?.stTab === from;
      set(next);
      if (had) tabEl(to)?.focus({ preventScroll: true });
    },
    info,
    state: () => st,
    focusTab: id => tabEl(id)?.focus({ preventScroll: true }),
    closeMenu,
  };
}
