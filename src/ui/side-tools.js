/* ── The tool window strip at the right edge of 「いまの仕事」: the pure half (side-tools-view.js draws and wires it) ──
   Every panel that opens to the right of the middle terminal is one icon on a narrow strip at the right edge, as in IntelliJ's tool
   windows: one panel is open at a time, and the strip knows nothing of what a panel holds. This half is the registry's rules, the strip's
   markup and the numbers (widths, the room the terminal keeps, which panel a shortcut digit names). The functions take what the page read
   and return markup or numbers, touching neither the page, `state`, `nav` nor the network, so `src/ui/tests/side-tools.test.js` runs them
   under `node --test`. Loaded after util.js (`esc`); they are called, not read, when the page loads. Everything that goes into markup is
   escaped here.

   A panel is registered with `sideToolsRegister` (side-tools-view.js) as
     { id, icon, label, width: { min, def, max }, mount(host), show(sel), hide(), resize({ width, height, area }), select(sel) }
   where `id` is one of `SIDE_ORDER`, `icon` the name of a Material Symbol and `sel` the selection `sideSel` returns. `show(sel, { focus })`
   is called when the panel opens (`focus`: put the keyboard in it), `hide()` whenever it goes, for whatever reason, `resize` when its width
   has settled (an animation ended) and while the handle drags it (`area` is the work area's width, which a panel that folds its own layout
   to fit reads), and `select(sel)` on every drawing of the middle terminal, for a panel that
   is hidden too, so it can keep a count current: it does nothing heavier than that until `show`. The panel is given back what it tells the
   strip with (`close`, `setBadge(n)`, `requestWide(bool)`, `relayout()`, `setPresent(bool)`) by `sideToolsRegister`. A panel that opens
   several of one kind (an emulator's screens) declares `multi: true` and `widths: { tabs, split }`, a range for each of its two layouts,
   and keeps its own `layout` ('tabs' or 'split') on the registered object, calling `relayout()` after it changes it; the strip only remembers one
   width per layout. A panel that is there only while it holds something (a file's viewer) declares `optional: true`: it starts absent, with
   no button, no digit and no shortcut, and `setPresent(bool)` (also given back) puts its button on the strip or takes it off, which closes
   the panel if it was open. */

/* The strip's own width in px, the room the terminal always keeps beside a panel (`rest`), and the room it keeps while a panel is widened
   (`wideRest`). side-tools.css reads all three as variables (`sideCssVars`), so no number is written twice. */
const SIDE_TOOLS = { strip: 40, rest: 240, wideRest: 360 };

/* The strip's panels from the top, and so the digit of their shortcut. The order is fixed: a panel added later goes at the end (「質問と回答」, 「エミュレータ」, 「レポート」), and 「質問と回答」
   stays the first. There are at most nine, the digits there are. 「Markdown」 is an optional panel (it has a button only while a file is open), as is the pins panel while chatting or managing saved pins. */
const SIDE_ORDER = ['qa', 'emulator', 'reports', 'markdown', 'pins', 'phone'];

/* The two layouts of a panel that opens several of one kind. A panel that does not has the first. */
const SIDE_LAYOUTS = ['tabs', 'split'];

const sideNum = v => typeof v === 'number' && Number.isFinite(v);
const sideBoundsOk = b => !!b && typeof b === 'object' && [b.min, b.def, b.max].every(n => sideNum(n) && n > 0) && b.min <= b.def && b.def <= b.max;

/* Why a registration cannot be taken, or null when it can. A panel that is not well formed is left out (the strip does not guess), and the
   reason is for the console. */
function sideRegistrationProblem(reg) {
  if (!reg || typeof reg !== 'object') return 'not an object';
  if (typeof reg.id !== 'string' || !SIDE_ORDER.includes(reg.id)) return `unknown id ${JSON.stringify(reg.id)}`;
  if (typeof reg.label !== 'string' || !reg.label.trim()) return 'no label';
  if (typeof reg.icon !== 'string' || !reg.icon.trim()) return 'no icon';
  for (const fn of ['mount', 'show', 'hide', 'resize', 'select']) if (typeof reg[fn] !== 'function') return `no ${fn}()`;
  if (reg.optional !== undefined && typeof reg.optional !== 'boolean') return 'optional is true or false';
  if (reg.multi === true) return SIDE_LAYOUTS.every(l => sideBoundsOk(reg.widths?.[l])) ? null : 'widths needs a valid range for each layout';
  return sideBoundsOk(reg.width) ? null : 'width needs a valid { min, def, max }';
}

/* The registrations the strip takes, in the strip's order. A second one with the same id and a malformed one are dropped. */
function sideOrdered(regs) {
  const seen = new Set();
  const ok = (Array.isArray(regs) ? regs : []).filter(r => !sideRegistrationProblem(r) && !seen.has(r.id) && seen.add(r.id));
  return ok.sort((a, b) => SIDE_ORDER.indexOf(a.id) - SIDE_ORDER.indexOf(b.id));
}

/* The layout a panel is in now: the second only for a panel that has more than one and says so. */
const sideLayout = reg => (reg?.multi === true && reg.layout === 'split' ? 'split' : 'tabs');

/* The range of a panel's width in the layout it is in. */
const sideBounds = (reg, layout = sideLayout(reg)) => (reg.multi === true ? reg.widths[SIDE_LAYOUTS.includes(layout) ? layout : 'tabs'] : reg.width);

/* The widest a panel may be when the work area (the width of the view less the strip: the terminal and the panel) is `area` px wide: it
   leaves the terminal its room, and is never less than the least. */
const sideMaxWidth = (bounds, area) => Math.min(bounds.max, Math.max(bounds.min, Math.floor(Number(area) || 0) - SIDE_TOOLS.rest));

/* A width as a panel may have it: a number within its range, and within `max` (what the room allows, never less than the least). Anything
   that is not a number (a string, an object whose conversion would run code) is the default. */
const sideClampWidth = (bounds, w, max = bounds.max) => Math.round(Math.max(bounds.min, Math.min(Math.max(bounds.min, sideNum(max) && max > 0 ? max : bounds.max), sideNum(w) && w > 0 ? w : bounds.def)));

/* Whether a panel of `bounds` is laid over the terminal instead of pushing it: the work area `area` px wide cannot leave the terminal
   its room beside even the least width. A width of 0 is a view not on screen, which says nothing. */
const sideOverlays = (bounds, area) => Number(area) > 0 && Number(area) < bounds.min + SIDE_TOOLS.rest;

/* The widest a handle may drag a panel: the same room, or the whole work area (never past the panel's own widest) where the panel is laid over the terminal. */
const sideDragMax = (bounds, area) => (sideOverlays(bounds, area) ? Math.min(bounds.max, Math.floor(Number(area))) : sideMaxWidth(bounds, area));

/* The width a panel has on screen: what was set within its range, and within the room beside the terminal; laid over it, within the work area. */
function sideEffectiveWidth(bounds, w, area) {
  if (sideOverlays(bounds, area)) return Math.min(sideClampWidth(bounds, w), Math.floor(Number(area)));
  return sideClampWidth(bounds, w, sideMaxWidth(bounds, area));
}

/* Whether widening a panel would make it wider: the room a work area `area` px wide leaves beside a terminal that keeps `wideRest` is
   more than the width it has now. */
const sideWideUseful = (area, width) => (Number(area) || 0) - SIDE_TOOLS.wideRest > (Number(width) || 0) + 1;

/* The widths kept for the panels, `saved` being what the page holds ({ id: px }, or { id: { tabs: px, split: px } } for a panel with two
   layouts). What a panel's saved width is, as it may be had: clamped to its range, the default where there is none. */
function sideCleanWidthOf(reg, raw) {
  if (reg.multi === true) return Object.fromEntries(SIDE_LAYOUTS.map(l => [l, sideClampWidth(reg.widths[l], raw?.[l])]));
  return sideClampWidth(reg.width, raw);
}
function sideWidthOf(reg, saved, layout = sideLayout(reg)) {
  const raw = saved && typeof saved === 'object' ? saved[reg.id] : undefined;
  return reg.multi === true ? sideClampWidth(sideBounds(reg, layout), raw?.[SIDE_LAYOUTS.includes(layout) ? layout : 'tabs']) : sideClampWidth(reg.width, raw);
}

/* `saved` with the width `w` of the panel (in its layout) set, as a new object: the other panels' widths are kept as they are. */
function sideWithWidth(saved, reg, w, layout = sideLayout(reg)) {
  const base = saved && typeof saved === 'object' && !Array.isArray(saved) ? saved : {};
  if (reg.multi !== true) return { ...base, [reg.id]: sideClampWidth(reg.width, w) };
  const own = base[reg.id] && typeof base[reg.id] === 'object' ? base[reg.id] : {};
  const l = SIDE_LAYOUTS.includes(layout) ? layout : 'tabs';
  return { ...base, [reg.id]: { ...own, [l]: sideClampWidth(reg.widths[l], w) } };
}

/* What a panel is told about the selection: the board's slug, the task's slug and id, and the session's id; a session may have no task
   and the selection may be nothing at all. A blank is "none". */
const sideText = v => (typeof v === 'string' && v.trim() ? v : null);
const sideSel = (sel = {}) => ({ board: sideText(sel?.board), slug: typeof sel?.slug === 'string' ? sel.slug : '', task: sideText(sel?.task), session: sideText(sel?.session) });

/* The panels that have a button: `absent` (a Set of ids) are optional panels that are not there now. What is numbered, drawn and offered to
   a shortcut is this list; the registry itself keeps them all. */
const sidePresent = (regs, absent = new Set()) => regs.filter(r => !absent.has(r.id));

/* The digit of a panel's shortcut: its place in `SIDE_ORDER`, 1 for the first. It is fixed: a panel that is absent or not registered leaves its
   digit unused and does not move the digits of the others, so 「Markdown」 is always 4 and a panel added after it is always 5. 0 for an id that
   is not in the order. */
const sideDigit = id => SIDE_ORDER.indexOf(id) + 1;

/* The id of the panel that digit `n` (1 is the first of `SIDE_ORDER`) names, or null: none, a panel that is not registered, or one that is
   absent, for which the digit does nothing. */
function sideIdAt(regs, n, absent = new Set()) {
  if (!Number.isInteger(n) || n < 1) return null;
  const id = SIDE_ORDER[n - 1];
  return id && regs.some(r => r.id === id) && !absent.has(id) ? id : null;
}

/* How a panel's key is named: what a person reads (macOS only: the keys are not there elsewhere), and aria-keyshortcuts. */
const sideKeyText = (n, mac) => (mac && n >= 1 && n <= 9 ? `⌥⌘${n}` : '');
const sideKeyAria = (n, mac) => (mac && n >= 1 && n <= 9 ? `Alt+Meta+${n}` : '');

/* The count on a button: nothing for none (or a number that is not one), and 99+ for a long one. */
const sideBadgeText = n => { const c = Math.floor(Number(n) || 0); return c < 1 ? '' : c > 99 ? '99+' : String(c); };

/* What a button says: the panel's name, then how many there are when there is a count. The tooltip adds the key. */
const sideButtonLabel = (reg, badge) => { const t = sideBadgeText(badge); return t ? `${reg.label}（${t}）` : reg.label; };
const sideButtonTitle = (reg, n, mac) => { const k = sideKeyText(n, mac); return k ? `${reg.label}（${k}）` : reg.label; };

/* The strip's buttons, one for each panel in the order given (`sideOrdered`'s). `openId` is the panel that is open, `badges` the count of
   each by id, `mac` whether the keys are named. `aria-expanded` and the count are kept up to date on the buttons by the page, not by
   drawing this again, so a press does not move the keyboard off the button. */
function sideStripHtml(regs, { openId = null, badges = new Map(), mac = false, absent = new Set() } = {}) {
  return sidePresent(regs, absent).map(reg => {
    const badge = sideBadgeText(badges.get(reg.id));
    const n = sideDigit(reg.id);
    const aria = sideKeyAria(n, mac);
    return `<button type="button" class="side-btn" data-side-btn="${esc(reg.id)}" aria-controls="side-host-${esc(reg.id)}" aria-expanded="${openId === reg.id ? 'true' : 'false'}"`
      + ` aria-label="${esc(sideButtonLabel(reg, badges.get(reg.id)))}" title="${esc(sideButtonTitle(reg, n, mac))}"${aria ? ` aria-keyshortcuts="${aria}"` : ''}>`
      + `<span class="material-symbols-outlined" aria-hidden="true">${esc(reg.icon)}</span>`
      + `<span class="side-badge" aria-hidden="true"${badge ? '' : ' hidden'}>${esc(badge)}</span></button>`;
  }).join('');
}

/* The variables the stylesheet gets from the numbers above. */
const sideCssVars = () => ({ '--side-strip-w': `${SIDE_TOOLS.strip}px`, '--side-rest': `${SIDE_TOOLS.rest}px`, '--side-wide-rest': `${SIDE_TOOLS.wideRest}px` });
