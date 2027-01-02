/* Review requests on or off per organisation: the prefs (my-work-others.js) and what follows them. Run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const cut = (file, re) => { const m = read(file).match(re); assert.ok(m, `${file}: ${re}`); return m[0]; };
const fnOf = (file, name) => cut(file, new RegExp(`^(?:async )?function ${name}\\([\\s\\S]*?^}`, 'm'));
const constOf = (file, name) => cut(file, new RegExp(`^const ${name} = [^\\n]*;`, 'm'));
const plain = v => JSON.parse(JSON.stringify(v));

/* The page's own helpers, with `current` as the selected organisation and `acme` and `beta` registered. */
function page(prefs, vars = {}) {
  const ctx = vm.createContext({
    prefs, current: 'acme', boards: [], work: { doc: {} }, currentOrg: () => ctx.current,
    orgList: () => [{ login: 'acme', name: 'Acme' }, { login: 'beta', name: 'Beta' }, { login: '', name: 'オーナーなし' }],
    ...vars,
  });
  vm.runInContext([read('util.js'), constOf('org.js', 'orgOf'), read('my-work-seen.js'), read('my-work-others.js'), constOf('core.js', 'cleanReviewsOff')].join('\n'), ctx);
  return ctx;
}
const run = (ctx, expr) => vm.runInContext(expr, ctx);
const viewFns = (ctx, names) => run(ctx, names.map(n => fnOf('my-work-others-view.js', n)).join('\n'));

test('the saved list is cleaned: lower-case logins without repeats, anything else empty', () => {
  const ctx = page({});
  const clean = v => plain(run(ctx, `cleanReviewsOff(${JSON.stringify(v)})`));
  assert.deepStrictEqual(clean(['Acme', 'acme', '', 3, 'beta']), ['acme', 'beta']);
  for (const v of [null, 'acme', { a: 1 }, true]) assert.deepStrictEqual(clean(v), []);
});

test('the old switch reads as every box checked or unchecked, and toggles keep the rows as they were shown', () => {
  const ctx = page({});
  const on = (p, l) => run(ctx, `othersOn(${JSON.stringify(p)}, ${JSON.stringify(l)})`);
  const toggle = (p, rows, login, checked) => plain(run(ctx, `othersToggled(${JSON.stringify(p)}, ${JSON.stringify(rows)}, ${JSON.stringify(login)}, ${checked})`));
  const rows = ['acme', 'beta'];
  for (const l of [...rows, '', null]) {
    assert.strictEqual(on({ useReviews: true }, l), true);
    assert.strictEqual(on({ useReviews: false }, l), false);
  }
  // From the old switch off, checking one row leaves the other off.
  assert.deepStrictEqual(toggle({ useReviews: false, reviewsOff: [] }, rows, 'acme', true), { useReviews: true, reviewsOff: ['beta'] });
  const one = toggle({ useReviews: true, reviewsOff: [] }, rows, 'beta', false);
  assert.deepStrictEqual(one, { useReviews: true, reviewsOff: ['beta'] });
  assert.strictEqual(on(one, 'beta'), false);
  assert.strictEqual(on(one, ''), true);
  // An organisation added later is on, unless every one is off.
  assert.strictEqual(on(one, 'gamma'), true);
  const none = toggle(one, rows, 'acme', false);
  assert.deepStrictEqual(none, { useReviews: false, reviewsOff: [] });
  assert.strictEqual(on(none, 'gamma'), false);
  // An older page reads `useReviews` and keeps the other key: off and on again there, the choice is back.
  assert.strictEqual(on({ ...one, useReviews: false }, 'acme'), false);
  assert.deepStrictEqual([on({ ...one, useReviews: true }, 'acme'), on({ ...one, useReviews: true }, 'beta')], [true, false]);
  // With no row, the box is the switch.
  assert.deepStrictEqual(toggle({ useReviews: true, reviewsOff: ['gone'] }, [], '', false), { useReviews: false, reviewsOff: ['gone'] });
});

test('a login that has no row now survives every row going off and coming on again', () => {
  const ctx = page({});
  const toggle = (p, login, checked) => plain(run(ctx, `othersToggled(${JSON.stringify(p)}, ['acme'], '${login}', ${checked})`));
  const off = toggle({ useReviews: true, reviewsOff: ['gone'] }, 'acme', false);
  assert.deepStrictEqual(off, { useReviews: false, reviewsOff: ['gone'] });
  assert.deepStrictEqual(toggle(off, 'acme', true), { useReviews: true, reviewsOff: ['gone'] });
});

test('the settings show one box per registered organisation, or the old single switch', () => {
  const ctx = page({});
  const html = (rows, p, known = true) => run(ctx, `othersSettingsHtml(othersRows(${JSON.stringify(rows)}), ${JSON.stringify(p)}, ${known})`);
  const acme = { login: 'acme', name: 'A<cme' }, beta = { login: 'beta', name: 'Beta' }, none = { login: '', name: 'オーナーなし' };
  const two = html([acme, beta, none], { useReviews: true, reviewsOff: ['beta'] });
  assert.strictEqual(two.match(/type="checkbox"/g).length, 2);
  assert.ok(two.includes('A&lt;cme') && !two.includes('オーナーなし') && !two.includes('disabled'));
  assert.match(two, /data-review-org="acme"[^>]* checked/);
  assert.doesNotMatch(two, /data-review-org="beta"[^>]* checked/);
  for (const rows of [[acme, none], [none]]) {
    const one = html(rows, { useReviews: true });
    assert.strictEqual(one.match(/type="checkbox"/g).length, 1);
    assert.ok(one.includes('レビュー依頼を使う') && one.includes(' checked'));
  }
  assert.ok(html([acme, beta], { useReviews: true }, false).includes('disabled'));
});

test('the settings are drawn again only when they change, and the focused box keeps the keyboard', () => {
  let draws = 0, focused = null;
  const box = {
    dataset: {}, set innerHTML(v) { draws++; }, contains: el => el === document.activeElement,
    querySelector: sel => ({ focus: () => { focused = sel; } }),
  };
  const document = { activeElement: { dataset: { reviewOrg: 'beta' } } };
  const ctx = page({ useReviews: true, reviewsOff: [] }, { document, CSS: { escape: x => x }, parkEl: () => box, boardsLoaded: true });
  run(ctx, fnOf('actions.js', 'drawReviewsSetting'));
  run(ctx, 'drawReviewsSetting(); drawReviewsSetting()');
  assert.strictEqual(draws, 1);
  assert.strictEqual(focused, '[data-review-org="beta"]');
  ctx.prefs.reviewsOff = ['beta'];
  run(ctx, 'drawReviewsSetting()');
  assert.strictEqual(draws, 2);
});

const records = [{ id: 'acme/x#1', repo: 'Acme/x', state: 'requested' }, { id: 'beta/y#2', repo: 'beta/y', state: 'requested' }, { id: 'ghost/z#3', repo: 'ghost/z', state: 'requested' }];
const inOrg = prefs => {
  const ctx = page(prefs, { othersRecords: () => records, todoInScope: () => () => true });
  run(ctx, constOf('my-work-others-view.js', 'othersInOrg'));
  return plain(run(ctx, 'othersInOrg()')).map(r => r.id);
};

test('records of an organisation that is off are left out, an unregistered login still in the list included', () => {
  assert.deepStrictEqual(inOrg({ useReviews: true, reviewsOff: [] }), ['acme/x#1', 'beta/y#2', 'ghost/z#3']);
  assert.deepStrictEqual(inOrg({ useReviews: true, reviewsOff: ['beta', 'ghost'] }), ['acme/x#1']);
});

test('the rail count is hidden for a selected organisation that is off, and counts only the ones on elsewhere', () => {
  const badge = { textContent: '', classList: { add() {}, toggle() {} } };
  const ctx = page({ useReviews: true, reviewsOff: ['beta'] }, {
    document: { getElementById: () => badge }, othersRecords: () => records, todoInScope: () => () => true,
    others: { doc: null }, motionForget() {},
  });
  run(ctx, constOf('my-work-others-view.js', 'othersInOrg'));
  viewFns(ctx, ['renderOthersCount']);
  run(ctx, 'renderOthersCount()');
  assert.strictEqual(badge.textContent, 2);
  ctx.current = 'beta';
  run(ctx, 'renderOthersCount()');
  assert.strictEqual(badge.textContent, '0');
});

test('what hides 「レビュー」 is the selected organisation first, then the PR\'s own', () => {
  const ctx = page({ useReviews: true, reviewsOff: ['beta'] });
  run(ctx, 'var othersRecords = () => []; var othersReceivedInOrg = () => othersReceivedRows(othersRecords());');
  run(ctx, constOf('my-work-others-view.js', 'othersById').replace('const ', 'var '));
  viewFns(ctx, ['othersHiddenBy']);
  assert.strictEqual(run(ctx, 'othersHiddenBy()'), undefined);
  assert.strictEqual(run(ctx, "othersHiddenBy('acme/x#1')"), undefined);
  assert.strictEqual(run(ctx, "othersHiddenBy('beta/y#2')"), 'beta');
  ctx.current = 'beta';
  assert.strictEqual(run(ctx, "othersHiddenBy('acme/x#1')"), 'beta');
  ctx.current = null;
  ctx.prefs.useReviews = false;
  assert.strictEqual(run(ctx, 'othersHiddenBy()'), null);
  run(ctx, 'othersRecords = () => [{ id: "beta/y#2" }];');
  assert.strictEqual(run(ctx, "othersById('beta/y#2')"), null);
  ctx.prefs.useReviews = true;
  assert.strictEqual(run(ctx, "othersById('beta/y#2')"), null);
  ctx.prefs.reviewsOff = [];
  assert.strictEqual(run(ctx, "othersById('beta/y#2').id"), 'beta/y#2');
  // A PR a watch received is no request: it is reached, and its list shown, with the requests off.
  ctx.prefs.reviewsOff = ['beta'];
  ctx.current = 'beta';
  run(ctx, 'othersRecords = () => [{ id: "beta/y#2", received: {} }];');
  assert.strictEqual(run(ctx, "othersById('beta/y#2').id"), 'beta/y#2');
  assert.strictEqual(run(ctx, 'othersHiddenBy()'), undefined);
  assert.strictEqual(run(ctx, "othersHiddenBy('beta/y#2')"), undefined);
});

test('a notification is about the organisations that are on only, and its click selects one of them', () => {
  const rung = [], selected = [];
  class Notification { constructor(title) { rung.push(title); } }
  Notification.permission = 'granted';
  const ctx = page({ useReviews: true, reviewsOff: ['beta'], notify: {} }, {
    window: { Notification, focus() {} }, Notification, notifyEffective: () => ({ review: true }),
    notifyReviewContent: (arrived) => arrived.length ? { title: arrived.join(), body: '' } : null,
    setCurrentOrg: l => { selected.push(l); }, go() {},
  });
  viewFns(ctx, ['openReviewNotified', 'ringReviewRequests']);
  run(ctx, "ringReviewRequests({ arrived: ['beta/y#2'], records: [] })");
  assert.deepStrictEqual(rung, []);
  run(ctx, "ringReviewRequests({ arrived: ['beta/y#2', 'acme/x#1'], records: [] })");
  assert.deepStrictEqual(rung, ['acme/x#1']);
  // The selected organisation is on: it stays.
  run(ctx, "openReviewNotified(null, ['acme/x#1'])");
  assert.deepStrictEqual(selected, []);
  ctx.current = 'beta';
  ctx.prefs.reviewsOff = ['beta'];
  run(ctx, "openReviewNotified(null, ['ghost/z#3', 'acme/x#1'])");
  run(ctx, 'openReviewNotified(null)');
  assert.deepStrictEqual(selected, ['acme', 'acme']);
});

test('a sync sends the organisations that are off, and none is run with every one off', async () => {
  const calls = [];
  const ctx = page({ useReviews: true, reviewsOff: ['beta'] }, {
    multiBoard: true, others: { syncing: false }, view: 'board', setTimeout() {},
    boardApi: async (base, url, options) => { calls.push([url, options.body]); return null; },
    renderOthersList() {}, refreshOthers: async () => {},
  });
  viewFns(ctx, ['syncOthers']);
  await run(ctx, 'syncOthers()');
  assert.deepStrictEqual(calls, [['/api/others/sync', '{"skipOwners":["beta"]}']]);
  ctx.prefs.useReviews = false;
  await run(ctx, 'syncOthers()');
  assert.strictEqual(calls.length, 1);
});

test('leaving an organisation that is off clears its open PR', () => {
  const gone = [];
  const ctx = page({ useReviews: true, reviewsOff: ['acme'] }, {
    setCurrentOrg: l => { ctx.current = l; }, go: a => { gone.push(a); }, othersById: () => null,
    isPrRef: x => String(x).startsWith('pr:'), prIdOfRef: x => x.slice(3), view: 'work', nav: { board: 'all', list: 'review', task: 'pr:acme/x#1' },
  });
  run(ctx, 'var workFollowedAddr = null;\n' + fnOf('org-switch.js', 'switchOrg'));
  run(ctx, "switchOrg('beta')");
  assert.deepStrictEqual(plain(gone), [{ board: 'all', view: 'work', list: 'review', task: null, pane: 'detail' }]);
});

test('a sync that left the selected organisation out is told apart from one that found nothing', () => {
  const at = '20261001T000000Z';
  const skippedSync = { at, owners: ['acme'], skipped: ['beta'] };
  const ctx = page({ useReviews: true, reviewsOff: [] });
  const skipped = (ls, l) => run(ctx, `othersSkipped(${JSON.stringify(ls)}, ${JSON.stringify(l)})`);
  assert.strictEqual(skipped(skippedSync, 'beta'), true);
  assert.strictEqual(skipped(skippedSync, 'acme'), false);
  assert.strictEqual(skipped(skippedSync, null), false);
  assert.strictEqual(skipped({ at }, 'beta'), false);
  // An older binary keeps `skipped` and rewrites `owners`: searched since.
  assert.strictEqual(skipped({ at, owners: ['acme', 'beta'], skipped: ['beta'] }, 'beta'), false);

  run(ctx, [read('work-term-head.js'), fnOf('my-work-others-view.js', 'othersNotes')].join('\n') + 'var others = { syncError: null };');
  const doc = JSON.stringify({ records: [], lastSync: { ...skippedSync, complete: true } });
  assert.strictEqual(run(ctx, `reviewMiddleKind(${doc}, null, true)`), 'skipped');
  assert.ok(!run(ctx, "reviewMiddleEmptyHtml('skipped')").includes('ありません'));
  assert.ok(run(ctx, `othersNotes(${JSON.stringify(skippedSync)}, true).some(n => n.text.includes('対象にしていません'))`));
});

test('the list and the stale dot say that the sync left the selected organisation out', () => {
  const at = '20261001T000000Z';
  const dot = { hidden: null };
  const doc = { now: 0, records: [], lastSync: { at, owners: ['acme'], skipped: ['beta'], complete: true } };
  const ctx = page({ useReviews: true, reviewsOff: [] }, {
    others: { doc, error: null, syncError: null }, wk: () => dot, othersNowEst: () => 0, othersInOrg: () => [], othersMarks: () => ({}),
    othersHiddenBy: () => undefined, othersHubHtml: () => '', othersSyncButtonHtml: () => '', workReadAllButtonHtml: () => '',
  });
  viewFns(ctx, ['renderOthersStaleDot', 'othersNotes', 'othersListHtml']);
  const at_ = login => { ctx.current = login; run(ctx, 'renderOthersStaleDot()'); return [dot.hidden, run(ctx, 'othersListHtml()')]; };
  const [hidden, list] = at_('beta');
  assert.strictEqual(hidden, false);
  assert.ok(list.includes('対象にしていません') && !list.includes('PR はありません'));
  const [otherHidden, other] = at_('acme');
  assert.strictEqual(otherHidden, true);
  assert.ok(other.includes('PR はありません') && !other.includes('対象にしていません'));
});

test('the notification settings name the organisations that are off, only while some other is on', () => {
  const els = {};
  const parkEl = id => (els[id] ||= { textContent: '', hidden: false, checked: false, disabled: false });
  const ctx = page({ useReviews: true, reviewsOff: ['beta'], notify: {} }, { window: {}, parkEl });
  run(ctx, [constOf('actions.js', 'NOTIFY_BOXES'), fnOf('actions.js', 'drawNotifyDialog'), constOf('actions.js', 'reviewsOffNames')].join('\n'));
  const shown = prefs => { Object.assign(ctx.prefs, prefs); run(ctx, 'drawNotifyDialog()'); return !els['notify-review-some-off'].hidden; };
  assert.strictEqual(shown({}), true);
  assert.ok(els['notify-review-off-names'].textContent.startsWith('Beta のレビュー依頼'));
  assert.strictEqual(shown({ reviewsOff: [] }), false);
  // Every one off: the note of the switch says it, not this one.
  assert.strictEqual(shown({ useReviews: false, reviewsOff: ['beta'] }), false);
});

test('the hidden text names no organisation for a repository with no owner', () => {
  const ctx = page({ useReviews: false, reviewsOff: [] });
  run(ctx, constOf('my-work-others-view.js', 'othersHiddenFor'));
  assert.ok(run(ctx, "othersHiddenFor('beta')").includes('Beta の'));
  assert.ok(!run(ctx, "othersHiddenFor('')").includes('オーナーなし'));
});
