/* The swipe between the settings' sections (src/ui/settings-swipe.js), run with `node --test`. The gesture itself is in sheet.test.js. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');

function setup(available = ['general', 'notify', 'reviews']) {
  const els = {}, reads = [], timers = [];
  const el = id => (els[id] ||= (() => {
    const classes = new Set();
    return {
      id, classes, inert: false, scrollTop: 0, clientWidth: 400, offsetWidth: 400, focused: 0, scrolled: 0,
      style: { top: '', left: '', right: '', transform: '' },
      classList: { add: (...c) => c.forEach(x => classes.add(x)), remove: (...c) => c.forEach(x => classes.delete(x)) },
      focus() { this.focused++; }, scrollIntoView() { this.scrolled++; },
      querySelector: () => el('box'),
    };
  })());
  const ctx = vm.createContext({
    SHEET_UP_RESIST: 0.25, SHEET_UP_MAX_PX: 44, NARROW_SLIDE_MS: 280, NARROW_SWIPE_EDGE_GUARD_PX: 24, innerWidth: 400, window: { visualViewport: { scale: 1 } },
    settingsEl: el, settingsShown: () => available, settingsUi: { last: available[0] },
    getComputedStyle: () => ({ paddingTop: '20px', paddingLeft: '24px', paddingRight: '24px' }),
    narrowSwipeHasHorizontalScroll: target => !!target.wide,
    readSettingsSection: id => reads.push(id),
    setTimeout: fn => timers.push(fn), clearTimeout() {},
  });
  vm.runInContext(read('settings-swipe.js'), ctx);
  ctx.showSettingsSection = (id, isRead) => {
    ctx.settingsSwipeClear();
    if (!isRead) reads.push(id);
    ctx.settingsUi.last = id;
    el('box').scrollTop = 0;
  };
  const panel = id => el(`settings-panel-${id}`);
  const atRest = () => ['box', ...available.map(s => `settings-panel-${s}`)].every(id => !el(id).classes.size && !el(id).style.transform && !el(id).style.top && !el(id).inert);
  return { ctx, el, panel, reads, atRest, settle: () => timers.pop()(), last: () => ctx.settingsUi.last };
}

test('the neighbour follows the finger beside the section shown, and letting go there changes the section', () => {
  const t = setup();
  t.el('box').scrollTop = 70;
  t.ctx.settingsSwipeMove(-150);
  assert.strictEqual(t.panel('general').style.transform, 'translate3d(-150.0px, 0, 0)');
  assert.strictEqual(t.panel('notify').style.transform, 'translate3d(250.0px, 0, 0)');
  assert.strictEqual(t.panel('notify').style.top, '90px', 'its top is where the box is scrolled to');
  assert.ok(t.panel('notify').inert);
  t.ctx.settingsSwipeEnd(1);
  assert.strictEqual(t.last(), 'notify');
  assert.strictEqual(t.panel('general').style.top, '-50px', 'the old one stays where it was seen');
  assert.ok(t.panel('general').inert && !t.panel('notify').inert);
  assert.strictEqual(t.panel('general').style.transform, 'translate3d(-400.0px, 0, 0)');
  const tab = t.el('settings-tab-notify');
  assert.ok(tab.focused === 1 && tab.scrolled === 1);
  assert.deepStrictEqual(t.reads, ['notify'], 'read once, as it comes into view');
  t.settle();
  assert.ok(t.atRest());
});

test('a short swipe springs back to the same section and its scroll position', () => {
  const t = setup();
  t.el('box').scrollTop = 70;
  t.ctx.settingsSwipeMove(-60);
  t.ctx.settingsSwipeEnd(0);
  assert.strictEqual(t.panel('general').style.transform, 'translate3d(0.0px, 0, 0)');
  assert.strictEqual(t.panel('notify').style.transform, 'translate3d(400.0px, 0, 0)');
  t.settle();
  assert.ok(t.atRest() && t.last() === 'general' && t.el('box').scrollTop === 70);
});

test('either end gives a little and does not wrap', () => {
  const t = setup();
  t.ctx.settingsSwipeMove(300);
  assert.strictEqual(t.panel('general').style.transform, 'translate3d(44.0px, 0, 0)');
  t.ctx.settingsSwipeEnd(-1);
  assert.strictEqual(t.last(), 'general');
  t.settle();
  t.ctx.settingsUi.last = 'reviews';
  t.ctx.settingsSwipeMove(-300);
  t.ctx.settingsSwipeEnd(1);
  assert.strictEqual(t.last(), 'reviews');
  t.settle();
  assert.ok(t.atRest());
});

test('a finger that turns back brings the other neighbour, and a new swipe ends the slide under way', () => {
  const t = setup();
  t.ctx.settingsUi.last = 'notify';
  t.ctx.settingsSwipeMove(-50);
  t.ctx.settingsSwipeMove(50);
  t.ctx.settingsSwipeMove(-50);
  t.ctx.settingsSwipeMove(50);
  assert.deepStrictEqual(t.reads, ['reviews', 'general'], 'each read once in a touch');
  assert.ok(!t.panel('reviews').classes.size && t.panel('general').classes.has('is-beside'));
  t.ctx.settingsSwipeEnd(-1);
  t.ctx.settingsSwipeMove(-20);
  assert.ok(!t.el('box').classes.has('is-settling'));
  assert.strictEqual(t.panel('general').style.transform, 'translate3d(-20.0px, 0, 0)');
  t.ctx.settingsSwipeClear();
  assert.ok(t.atRest());
});

test('a swipe starts in the content, off the edges and not in a box that scrolls sideways', () => {
  const t = setup();
  const takes = (x, target = {}) => vm.runInContext('settingsSwipe', t.ctx).takes({ target: { closest: sel => (sel === '.settings-panels' ? t.el('box') : null), ...target }, touches: [{ clientX: x }] });
  assert.ok(takes(200));
  assert.ok(!takes(10) && !takes(390));
  assert.ok(!takes(200, { wide: true }));
  assert.ok(!takes(200, { closest: () => null }));
  assert.ok(!takes(200, { closest: () => t.el('box') }), 'the field being typed in or a slider');
  t.ctx.window.visualViewport.scale = 1.5;
  assert.ok(!takes(200), 'zoomed in');
});
