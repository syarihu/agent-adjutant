/* ── The overflow menu behind 「その他」 on phone-width windows (≤ 720px) ─────────────────────────────
   Desktop keeps every rail button directly in #nav-rail. Below 720px, レビュー, 工程, 見張り and 設定 move behind #nav-more
   so the bottom rail stays roomy. Hidden desktop entries stay hidden here too, and #rail-more hides if none remain. */

const RAIL_MORE_VIEW_IDS = ['nav-review', 'nav-boards', 'nav-watch'];
const railMoreEl = id => document.getElementById(id);
const railMoreOpen = () => {
  const menu = railMoreEl('nav-more-menu');
  return !!menu && !menu.hidden;
};
const railMoreItems = () => [...(railMoreEl('nav-more-menu')?.querySelectorAll('[role="menuitem"]') || [])].filter(b => !b.hidden);

/* Whether a desktop rail entry is hidden now (by its `hidden` attribute or single-board CSS). */
function railMoreEntryHidden(id) {
  const el = railMoreEl(id);
  if (!el || el.hidden) return true;
  if (document.body.classList.contains('single-board') && (id === 'nav-review' || id === 'nav-watch')) return true;
  return false;
}

function mirrorRailBadge(src, dst, hide) {
  if (!dst) return;
  if (hide || !src) {
    dst.textContent = '0';
    dst.classList.add('zero');
    return;
  }
  dst.textContent = src.textContent;
  dst.classList.toggle('zero', src.classList.contains('zero'));
}

function mirrorRailDot(src, dst, hide) {
  if (!dst) return;
  dst.hidden = hide || !src || src.hidden;
}

/* Keep the 「その他」 button, its badge/dot, and its menu items in step with the rail entries. */
function syncRailMore() {
  const wrap = railMoreEl('rail-more');
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  if (!wrap || !btn || !menu) return;

  let visibleCount = 0;
  let active = false;
  for (const item of menu.querySelectorAll('[data-more-for]')) {
    const id = item.dataset.moreFor;
    const hide = railMoreEntryHidden(id);
    item.hidden = hide;
    if (!hide) visibleCount++;
    const current = !hide && RAIL_MORE_VIEW_IDS.includes(id) && railMoreEl(id)?.getAttribute('aria-current') === 'page';
    if (current) {
      item.setAttribute('aria-current', 'page');
      active = true;
    } else {
      item.removeAttribute('aria-current');
    }
  }

  const reviewHidden = railMoreEntryHidden('nav-review');
  const reviewBadge = railMoreEl('review-count');
  const reviewDot = railMoreEl('ov-stale-dot');
  mirrorRailBadge(reviewBadge, railMoreEl('nav-more-count'), reviewHidden);
  mirrorRailBadge(reviewBadge, railMoreEl('nav-more-review-count'), reviewHidden);
  mirrorRailDot(reviewDot, railMoreEl('nav-more-stale-dot'), reviewHidden);
  mirrorRailDot(reviewDot, railMoreEl('nav-more-review-stale-dot'), reviewHidden);

  if (active) btn.setAttribute('aria-current', 'page');
  else btn.removeAttribute('aria-current');

  const parts = [];
  const n = reviewHidden ? 0 : (Number(reviewBadge?.textContent) || 0);
  if (n > 0) parts.push(`レビュー待ち ${n} 件`);
  if (!reviewHidden && reviewDot && !reviewDot.hidden) parts.push('同期が古くなっています');
  const label = parts.length ? `その他（${parts.join('・')}）` : 'その他';
  btn.title = label;
  btn.setAttribute('aria-label', label);

  wrap.hidden = visibleCount === 0;
  if (wrap.hidden && railMoreOpen()) closeRailMore({ refocus: false, pop: true });
}

function openRailMore({ focus = true, fromEnd = false, pushHistory = true } = {}) {
  syncRailMore();
  const wrap = railMoreEl('rail-more');
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  if (!wrap || wrap.hidden || !btn || !menu || !menu.hidden) return;
  menu.hidden = false;
  btn.setAttribute('aria-expanded', 'true');
  if (pushHistory && typeof isNarrowViewport === 'function' && isNarrowViewport() && !history.state?.adjRailMore) {
    history.pushState({ ...(history.state || {}), adjRailMore: true }, '', location.href);
  }
  if (focus) {
    const items = railMoreItems();
    const target = fromEnd
      ? items[items.length - 1]
      : (items.find(b => b.getAttribute('aria-current') === 'page') || items[0]);
    target?.focus();
  }
}

function closeRailMore({ refocus = false, pop = true } = {}) {
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  if (!btn || !menu || menu.hidden) return;
  menu.hidden = true;
  btn.setAttribute('aria-expanded', 'false');
  if (refocus) btn.focus();
  if (pop && history.state?.adjRailMore) history.back();
}

function railMoreIsSameView(action) {
  if (typeof view === 'undefined' || typeof nav === 'undefined') return false;
  if (action === 'work') return view === 'work' && nav.list === 'task';
  if (action === 'todo') return view === 'todo';
  if (action === 'review') return view === 'work' && nav.list === 'review';
  if (action === 'boards') return view === 'board' && nav.view !== 'watch';
  if (action === 'watch') {
    if (typeof multiBoard !== 'undefined' && !multiBoard) return true;
    const chosen = typeof watchChosen === 'function' ? !!watchChosen() : !!nav.watch;
    return view === 'board' && nav.view === 'watch' && !chosen;
  }
  return false;
}

const RAIL_MORE_NAV_ACTIONS = new Set(['work', 'todo', 'review', 'boards', 'watch']);

{
  const btn = railMoreEl('nav-more');
  const menu = railMoreEl('nav-more-menu');
  if (btn && menu) {
    btn.addEventListener('click', () => {
      if (railMoreOpen()) closeRailMore({ refocus: true, pop: true });
      else openRailMore({ focus: true });
    });
    btn.addEventListener('keydown', e => {
      // Option+↑/↓ belong to the board's session shortcuts (shortcuts.js) where active.
      if (e.altKey && typeof boardMoveKeysOn === 'function' && boardMoveKeysOn()) return;
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        openRailMore({ focus: true, fromEnd: false });
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        openRailMore({ focus: true, fromEnd: true });
      }
    });
    // Capture so settings opens with focus already back on #nav-more, and navigation replaces the menu history entry cleanly.
    menu.addEventListener('click', e => {
      const item = e.target.closest?.('[role="menuitem"]');
      if (!item || item.hidden) return;
      const action = item.dataset.action;
      if (action === 'settings') {
        closeRailMore({ refocus: true, pop: true });
      } else {
        const same = railMoreIsSameView(action);
        closeRailMore({ refocus: same, pop: same });
      }
    }, true);
    menu.addEventListener('keydown', e => {
      if (e.altKey && typeof boardMoveKeysOn === 'function' && boardMoveKeysOn()) return;
      const items = railMoreItems();
      if (!items.length) return;
      const idx = items.indexOf(document.activeElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        items[(idx + 1 + items.length) % items.length].focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        items[(idx - 1 + items.length) % items.length].focus();
      } else if (e.key === 'Home') {
        e.preventDefault();
        items[0].focus();
      } else if (e.key === 'End') {
        e.preventDefault();
        items[items.length - 1].focus();
      } else if (e.key === 'Tab') {
        closeRailMore({ refocus: false, pop: true });
      }
    });
    const cleanupOrphanMenuHistory = () => {
      setTimeout(() => {
        if (!railMoreOpen() && history.state?.adjRailMore) history.back();
      }, 0);
    };
    document.addEventListener('pointerdown', e => {
      if (!railMoreOpen() || e.target.closest?.('#rail-more')) return;
      const action = e.target.closest?.('[data-action]')?.dataset?.action;
      // Avoid racing an async history.back() against a sibling rail button's go(), which replaces { adjRailMore: true }.
      const willNavigate = !!action && RAIL_MORE_NAV_ACTIONS.has(action) && !railMoreIsSameView(action);
      closeRailMore({ refocus: false, pop: !willNavigate });
      // If the press is cancelled (e.g. dragged off before click), pop the orphaned menu history entry.
      if (willNavigate) {
        document.addEventListener('pointerup', cleanupOrphanMenuHistory, { once: true });
        document.addEventListener('pointercancel', cleanupOrphanMenuHistory, { once: true });
      }
    });
    document.addEventListener('keydown', e => {
      if (!railMoreOpen() || e.key !== 'Escape') return;
      if (e.isComposing || e.keyCode === 229) return;
      if (document.activeElement?.closest?.('.adj-terminal')) return;
      if (document.querySelector('dialog[open]')) return;
      e.preventDefault();
      e.stopPropagation();
      closeRailMore({ refocus: true, pop: true });
    });
  }
}
