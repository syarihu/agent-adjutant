/* ── Tabs and a split for a panel of the tool window strip that holds several of one kind: the pure half (side-tabs-view.js draws and wires it) ──
   A panel that opens several screens (the emulators) puts them in tabs, and can show two of them side by side: a tab's menu has 「右に分割」,
   which moves it to a second side on the right, and 「分割を戻す」 puts the tabs back in one row. This is the state of that, apart from the
   panel it is used in, so that another panel with several of a kind can use it. These functions take the state and return a new one (or
   markup, or numbers), touching neither the page nor the network, so `src/ui/tests/side-tabs.test.js` runs them under `node --test`. Loaded
   after side-tools.js (`sideOverlays`) and util.js (`esc`); they are called, not read, when the page loads. Everything that goes into
   markup is escaped here.

   The state is two sides, each with its tabs in order and the one that is selected, and `focus`, the side last used. What the person chose
   and what is on screen are kept apart: the choice is the right side having tabs (`stChosen`); what is shown (`stLayout`) is that only while
   the work area is wide enough for the split's least width, and otherwise the two sides are folded into one row of tabs, with the state of
   both kept, so that the split comes back when there is room. In the folded row the tab shown is the selected one of the side last used. */

/* What the tab menu offers, by action. */
const ST_ACTIONS = { 'split-right': '右に分割', 'move-left': '左に移す', unsplit: '分割を戻す' };
/* What a folded split says. */
const ST_FOLDED_NOTE = '幅が足りないため、タブにまとめています（広げると左右に並びます）';

/* A side: its tabs, and the selected one (the first when it names none of them). */
const stSide = (tabs = [], sel = null) => ({ tabs: [...new Set(tabs)], sel: tabs.includes(sel) ? sel : (tabs[0] ?? null) });
const stNew = () => ({ left: stSide(), right: stSide(), focus: 'left' });

/* The state in order: a side's selection is one of its tabs; nothing on the left with something on the right moves the right over; and with
   nothing on the right the focus is on the left. */
function stNormal(s) {
  let left = stSide(s.left.tabs, s.left.sel);
  let right = stSide(s.right.tabs, s.right.sel);
  let focus = s.focus === 'right' ? 'right' : 'left';
  if (!left.tabs.length && right.tabs.length) { left = right; right = stSide(); focus = 'left'; }
  if (!right.tabs.length) focus = 'left';
  return { left, right, focus };
}

const stSideOf = (s, id) => (s.left.tabs.includes(id) ? 'left' : s.right.tabs.includes(id) ? 'right' : null);
const stAll = s => [...s.left.tabs, ...s.right.tabs];

/* The state with exactly the tabs `ids` (in this order for the ones that are new, which go at the end of the left side, or of the right when asked): the ones that are
   gone are dropped, and the sides and selections are kept for the rest. */
function stSync(s, ids, side = 'left') {
  const want = [...new Set(ids)];
  const known = new Set(stAll(s));
  const added = want.filter(id => !known.has(id));
  // New tabs go to the side the person asked for them on (the one whose add button was used), if it is there.
  const onRight = side === 'right' && s.right.tabs.length > 0;
  return stNormal({
    left: stSide([...s.left.tabs.filter(id => want.includes(id)), ...(onRight ? [] : added)], s.left.sel),
    right: stSide([...s.right.tabs.filter(id => want.includes(id)), ...(onRight ? added : [])], s.right.sel),
    focus: s.focus,
  });
}

/* The tab `id`, which is there already, goes to the side the person used (the right only if there is one) and is the one shown and in use there. The
   left keeps one tab at least: the only tab of the left is not moved, only selected. */
function stPlace(s, id, side) {
  const from = stSideOf(s, id);
  if (!from) return s;
  const to = side === 'right' && s.right.tabs.length ? 'right' : 'left';
  if (from === to || (from === 'left' && s.left.tabs.length < 2)) return stSelect(s, id);
  return stNormal({
    left: stSide(from === 'left' ? s.left.tabs.filter(t => t !== id) : [...s.left.tabs, id], to === 'left' ? id : s.left.sel),
    right: stSide(from === 'right' ? s.right.tabs.filter(t => t !== id) : [...s.right.tabs, id], to === 'right' ? id : s.right.sel),
    focus: to,
  });
}

/* A tab whose id has changed (a screen that was a placeholder for an emulator that was starting and is the emulator now): it keeps its place, its
   side, its selection and the focus. An id that is not a tab, or a new one that is a tab already, changes nothing. */
function stRename(s, from, to) {
  if (from === to || stSideOf(s, from) === null || stSideOf(s, to) !== null) return s;
  const side = tabs => tabs.map(t => (t === from ? to : t));
  return {
    left: { tabs: side(s.left.tabs), sel: s.left.sel === from ? to : s.left.sel },
    right: { tabs: side(s.right.tabs), sel: s.right.sel === from ? to : s.right.sel },
    focus: s.focus,
  };
}

/* Selects the tab `id`, which is the side it is on being used. An id that is no tab changes nothing. */
function stSelect(s, id) {
  const side = stSideOf(s, id);
  return side ? { ...s, [side]: { ...s[side], sel: id }, focus: side } : s;
}

/* Moves the tab `id` one place earlier (`dir` -1) or later (1) in its side. */
function stMove(s, id, dir) {
  const side = stSideOf(s, id);
  if (!side) return s;
  const tabs = [...s[side].tabs];
  const at = tabs.indexOf(id);
  const to = at + (dir < 0 ? -1 : 1);
  if (to < 0 || to >= tabs.length) return s;
  [tabs[at], tabs[to]] = [tabs[to], tabs[at]];
  return { ...s, [side]: { ...s[side], tabs } };
}

/* Closes the tab `id`. The side it was on goes if it was the last, and the right side's tabs move left if the left had no more. */
function stClose(s, id) {
  const side = stSideOf(s, id);
  if (!side) return s;
  return stNormal({ ...s, [side]: stSide(s[side].tabs.filter(t => t !== id), s[side].sel) });
}

/* 「右に分割」: the tab `id` goes to the right side, which is the one shown then. The left keeps at least one tab: the only tab cannot be split off. */
function stSplitRight(s, id) {
  if (stSideOf(s, id) !== 'left' || s.left.tabs.length < 2) return s;
  return stNormal({
    left: stSide(s.left.tabs.filter(t => t !== id), s.left.sel),
    right: stSide([...s.right.tabs, id], id),
    focus: 'right',
  });
}

/* 「左に移す」: the tab `id` of the right side goes to the end of the left, and is the one shown there. */
function stMoveLeft(s, id) {
  if (stSideOf(s, id) !== 'right') return s;
  return stNormal({
    left: stSide([...s.left.tabs, id], id),
    right: stSide(s.right.tabs.filter(t => t !== id), s.right.sel),
    focus: 'left',
  });
}

/* 「分割を戻す」: one row again, the right's tabs after the left's, and the tab last used is the selected one. */
function stUnsplit(s) {
  if (!s.right.tabs.length) return s;
  return stNormal({ left: stSide([...s.left.tabs, ...s.right.tabs], s[s.focus].sel), right: stSide(), focus: 'left' });
}

/* What a menu item does to the tab `id`. An action the tab's menu does not offer changes nothing. */
function stApply(s, id, action) {
  if (!stMenu(s, id).includes(action)) return s;
  // Merged back, the tab whose menu was used is the one shown, whichever side was used last.
  return action === 'split-right' ? stSplitRight(s, id) : action === 'move-left' ? stMoveLeft(s, id) : stSelect(stUnsplit(s), id);
}

/* The two layouts the person's choice and the room decide. */
const stChosen = s => (s.right.tabs.length ? 'split' : 'tabs');
/* Whether the work area `area` px wide can hold the split: the least width of the split's range with the terminal's room beside it. An area of 0
   is a view not on screen, which says nothing, so it holds. */
const stFits = (splitBounds, area) => !sideOverlays(splitBounds, area);
const stLayout = (s, splitBounds, area) => (stChosen(s) === 'split' && stFits(splitBounds, area) ? 'split' : 'tabs');
/* A split the person chose that is folded for lack of room. */
const stFolded = (s, splitBounds, area) => stChosen(s) === 'split' && stLayout(s, splitBounds, area) === 'tabs';

/* The tab menu's items for `id`, as actions: 「右に分割」 for a tab of the left that is not the only one there, 「左に移す」 for one of the right
   and, with a split, 「分割を戻す」. */
function stMenu(s, id) {
  const side = stSideOf(s, id);
  if (!side) return [];
  const items = [];
  if (side === 'left' && s.left.tabs.length >= 2) items.push('split-right');
  if (side === 'right') items.push('move-left');
  if (s.right.tabs.length) items.push('unsplit');
  return items;
}

/* The rows of tabs to draw in `layout`: one with every tab (the left's, then the right's) in tabs, with the tab of the side last used
   selected; two in a split. */
function stRows(s, layout) {
  if (layout === 'split' && s.right.tabs.length) return [{ side: 'left', ...s.left }, { side: 'right', ...s.right }];
  return [{ side: 'left', tabs: stAll(s), sel: s[s.focus].sel }];
}

/* The tabs whose screen is on screen: the selected tab of each row. */
const stVisible = (s, layout) => stRows(s, layout).map(r => r.sel).filter(Boolean);

/* ── markup ── */

const stTabId = (prefix, id) => `${prefix}-tab-${id}`;
const stPaneId = (prefix, id) => `${prefix}-pane-${id}`;

/* One row: a tablist, and the menu button of the selected tab. `labelOf` names a tab, `menuOf` says how many items its menu has (the button
   is left out for none). A tab is the one that takes the keyboard (tabindex 0) when it is selected, and the others are reached by the arrows. */
function stRowHtml(row, { prefix, labelOf, menuOf, tablistLabel = 'タブ', add = '' }) {
  const tabs = row.tabs.map(id => `<button type="button" role="tab" class="st-tab" id="${esc(stTabId(prefix, id))}" data-st-tab="${esc(id)}"`
    + ` aria-selected="${id === row.sel ? 'true' : 'false'}" aria-controls="${esc(stPaneId(prefix, id))}" tabindex="${id === row.sel ? '0' : '-1'}">`
    + `<span class="st-tab-label">${esc(labelOf(id))}</span></button>`).join('');
  const label = row.sel ? labelOf(row.sel) : '';
  const menu = row.sel && menuOf(row.sel) > 0
    ? `<button type="button" class="st-menu-btn" data-st-menu="${esc(row.sel)}" aria-haspopup="menu" aria-expanded="false"`
      + ` aria-label="${esc(label)}のメニュー" title="${esc(label)}のメニュー"><span class="material-symbols-outlined" aria-hidden="true">more_vert</span></button>`
    : '';
  // The way to add one (a button at the end of the row that opens a menu the panel fills): it has the name the panel gave it.
  const plus = add
    ? `<button type="button" class="st-add-btn" data-st-add aria-haspopup="menu" aria-expanded="false" aria-label="${esc(add)}" title="${esc(add)}">`
      + '<span class="material-symbols-outlined" aria-hidden="true">add</span></button>'
    : '';
  return `<div class="st-tablist" role="tablist" aria-label="${esc(tablistLabel)}">${tabs}</div>${menu}${plus}`;
}

/* The menu of the tab `id`: its items as buttons the arrows move between. */
function stMenuHtml(s, id, label, extras = []) {
  const items = stMenu(s, id).map(a => `<button type="button" role="menuitem" class="st-menu-item" data-st-act="${esc(a)}" tabindex="-1">${esc(ST_ACTIONS[a])}</button>`).join('')
    // What the panel adds for its own kind of tab (ending an emulator), after the frame's.
    + extras.map(x => `<button type="button" role="menuitem" class="st-menu-item" data-st-extra="${esc(x.key)}" tabindex="-1">${esc(x.label)}</button>`).join('');
  return `<div class="st-menu" role="menu" aria-label="${esc(label)}のメニュー" data-st-menu-of="${esc(id)}">${items}</div>`;
}

/* The menu of the add button: the items the panel gives, `{ key, label, disabled }`. One that is disabled says why nothing can be chosen and is not
   reached by the keyboard. */
function stAddMenuHtml(items, label) {
  const rows = items.map(x => `<button type="button" role="menuitem" class="st-menu-item" data-st-add-item="${esc(x.key)}" tabindex="-1"${x.disabled ? ' disabled' : ''}>${esc(x.label)}</button>`).join('');
  return `<div class="st-menu st-add-menu" role="menu" aria-label="${esc(label)}">${rows}</div>`;
}

/* The tab to take the keyboard when an arrow, Home or End is pressed on `from`, among `ids`; wraps round at the ends. */
function stNeighbour(ids, from, key) {
  const at = ids.indexOf(from);
  if (at < 0 || !ids.length) return null;
  if (key === 'Home') return ids[0];
  if (key === 'End') return ids[ids.length - 1];
  if (key === 'ArrowRight') return ids[(at + 1) % ids.length];
  if (key === 'ArrowLeft') return ids[(at - 1 + ids.length) % ids.length];
  return null;
}
