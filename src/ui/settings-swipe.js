/* ── The swipe between the settings' sections, while they are a sheet on a phone-width browser ─────────────────────────────────────
   When a touch is one, and whether letting go changes the section, is `sheetAttachDrag`'s to say (sheet.js); this is what is seen. The
   section beside is laid next to the one shown and both follow the finger. Letting go changes the section at once, as its tab does, and
   the two slide the rest of the way after it, so nothing waits for the animation. */

/* `id` is the section beside (null at either end), `panel` its panel, `step` the side it is on, `dx` where the content is
   and `read` the sections read during this touch. */
let settingsSwiped = null;

const settingsPanelsBox = () => settingsEl('settings-dialog').querySelector('.settings-panels');

/* The section `step` away from `current` among those shown, or null past either end. */
function settingsNeighbour(current, step, available) {
  return available[available.indexOf(current) + step] ?? null;
}

/* Lays `panel` over the box, with its top where the box's content starts when it is scrolled to `top`. */
function settingsLayBeside(panel, box, top) {
  const pad = getComputedStyle(box);
  panel.classList.add('is-beside');
  panel.inert = true;
  panel.style.top = `${parseFloat(pad.paddingTop) + top}px`;
  panel.style.left = pad.paddingLeft;
  panel.style.right = pad.paddingRight;
}

function settingsLiftBeside(panel) {
  panel.classList.remove('is-beside');
  panel.inert = false;
  panel.style.top = panel.style.left = panel.style.right = panel.style.transform = '';
}

const settingsSlide = (panel, x) => { panel.style.transform = `translate3d(${x.toFixed(1)}px, 0, 0)`; };

/* Leaves only the section shown, at rest. Safe to call at any time. */
function settingsSwipeClear() {
  const s = settingsSwiped;
  if (!s) return;
  settingsSwiped = null;
  clearTimeout(s.timer);
  s.box.classList.remove('is-swiping', 'is-settling');
  s.shown.style.transform = '';
  if (s.panel) settingsLiftBeside(s.panel);
}

function settingsSwipeMove(dx) {
  if (settingsSwiped?.timer) settingsSwipeClear();
  const step = dx < 0 ? 1 : -1;
  if (settingsSwiped?.step !== step) {
    const read = settingsSwiped?.read || new Set();
    settingsSwipeClear();
    const box = settingsPanelsBox();
    const id = settingsNeighbour(settingsUi.last, step, settingsShown());
    const panel = id && settingsEl(`settings-panel-${id}`);
    box.classList.add('is-swiping');
    settingsSwiped = { box, id, panel, step, shown: settingsEl(`settings-panel-${settingsUi.last}`), width: box.clientWidth, dx: 0, read, timer: 0 };
    if (panel) {
      settingsLayBeside(panel, box, box.scrollTop);
      if (!read.has(id)) readSettingsSection(id);
      read.add(id);
    }
  }
  const s = settingsSwiped;
  // Past either end it gives a little, as the sheet does when it is pulled up.
  s.dx = s.panel ? dx : Math.sign(dx) * Math.min(SHEET_UP_MAX_PX, Math.abs(dx) * SHEET_UP_RESIST);
  settingsSlide(s.shown, s.dx);
  if (s.panel) settingsSlide(s.panel, s.dx + step * s.width);
}

/* Slides `s` to its rest from where it is now, then clears it. */
function settingsSwipeSettle(s, shownTo, besideTo) {
  // Read, so that the places set so far are what the transition starts from.
  void s.box.offsetWidth;
  s.box.classList.add('is-settling');
  settingsSlide(s.shown, shownTo);
  if (s.panel) settingsSlide(s.panel, besideTo);
  s.timer = setTimeout(settingsSwipeClear, NARROW_SLIDE_MS + 60);
}

function settingsSwipeEnd(step) {
  const s = settingsSwiped;
  if (!s) return;
  if (!step || step !== s.step || !s.panel) return settingsSwipeSettle(s, 0, s.step * s.width);
  const { box, id, shown: old, width, dx } = s;
  const scrolled = box.scrollTop;
  showSettingsSection(id, true);
  // The two change places: the new section is the box's own content now, and the old one is beside it until it is out of sight.
  const shown = settingsEl(`settings-panel-${settingsUi.last}`);
  settingsSwiped = { box, id: null, panel: old, step: -step, shown, width, dx, timer: 0 };
  box.classList.add('is-swiping');
  settingsLayBeside(old, box, -scrolled);
  settingsSlide(shown, dx + step * width);
  settingsSlide(old, dx);
  settingsSwipeSettle(settingsSwiped, 0, -step * width);
  // The focus goes where a tap on the row puts it, so a screen reader says which tab is selected.
  const tab = settingsEl(`settings-tab-${settingsUi.last}`);
  tab.focus({ preventScroll: true });
  tab.scrollIntoView({ block: 'nearest', inline: 'center', behavior: 'smooth' });
}

/* What is moved sideways itself: a slider, and the caret of the text field being typed in. */
const SETTINGS_OWN_SIDEWAYS = 'input[type="range"], :is(input:not([type="checkbox"], [type="radio"]), textarea, [contenteditable="true"]):focus';

const settingsSwipe = {
  // In the content only, off the edges the system's back gesture starts from, and not in a box that scrolls sideways itself or a page
  // that is zoomed in.
  takes(e) {
    const box = e.target.closest?.('.settings-panels');
    const x = e.touches[0].clientX;
    if (!box || e.target.closest(SETTINGS_OWN_SIDEWAYS) || (window.visualViewport?.scale || 1) > 1.01) return false;
    if (x < NARROW_SWIPE_EDGE_GUARD_PX || x > innerWidth - NARROW_SWIPE_EDGE_GUARD_PX) return false;
    return !narrowSwipeHasHorizontalScroll(e.target, box);
  },
  onMove: settingsSwipeMove,
  onEnd: settingsSwipeEnd,
  onDrop: settingsSwipeClear,
};
