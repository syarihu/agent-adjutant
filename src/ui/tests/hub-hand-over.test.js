/* 「引き継いでリセット」: the button, the pill, what is posted, the suggestion at a nearly full context and the hub counting as
   turning over between the stop and the start, run with `node --test`. The functions are cut out of the page's own sources. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
const cut = (name, re) => {
  const m = read(name).match(re);
  assert.ok(m, `not found in ${name}: ${re}`);
  return m[0];
};

const posts = [];
const notices = [];
let answer = { requested: true, woken: true, why: null };
const ctx = vm.createContext({
  state: { hubs: [], hubStart: { available: true } }, BASE: '/b/own', HUB_STARTING_MS: 15000, sessBusy: new Set(), hubKeyStartedAt: {}, repoHubStartedAt: null,
  sessView: { starts: [] }, panelTerm: {}, workTerm: {},
  hubBaseOf: () => '/b/own', stateNow: () => ctx.state, enc: encodeURIComponent,
  note: (...a) => notices.push(a), showSessNotice: text => notices.push([text]), refresh: async () => {}, refreshWork() {},
  boardApi: async (base, p, o) => { posts.push([base, p, o.method]); return answer; },
  sessAct: async (key, label, fn) => {
    if (ctx.sessBusy.has(key)) return;
    ctx.sessBusy.add(key);
    try { await fn(); } finally { ctx.sessBusy.delete(key); }
  },
});
vm.runInContext(read('util.js'), ctx);
vm.runInContext([
  cut('sessions-start.js', /^const hubResetting = [^\n]*;/m),
  cut('sessions-start.js', /^const hubMoving = [^\n]*;/m),
  cut('sessions-start.js', /^const hubMovingKey = [^\n]*;/m),
  cut('sessions-start.js', /^const RESTART_MS = [^\n]*;/m),
  cut('sessions-start.js', /^const hubRestarting = [^\n]*;/m),
  cut('sessions-start.js', /^function restartPending[\s\S]*?^}/m),
  cut('sessions-start.js', /^const hubRestartPending = [^\n]*;/m),
  cut('sessions-start.js', /^const hubTurnover = [\s\S]*?: '';/m),
  cut('sessions-start.js', /^const hubWaitWhy = [^\n]*;/m),
  cut('sessions-start.js', /^const handOverTurning = [^\n]*;/m),
  cut('sessions-start.js', /^function hubStartingNow[\s\S]*?^}/m),
  cut('session-actions.js', /^const hubStartWhy = [\s\S]*?: '';/m),
  cut('session-actions.js', /^function hubStartRefusal[\s\S]*?^}/m),
  cut('session-actions.js', /^const hubRunWhy = [^\n]*;/m),
  cut('session-actions.js', /^const HAND_OVER_LABEL[\s\S]*?(?=^function sessionButtons)/m),
  cut('my-work-row-html.js', /^const CONTEXT_WARN_PERCENT = [^\n]*;/m),
  cut('task-panel.js', /^const handOverPanelButtonHtml = [^\n]*;/m),
  cut('task-panel.js', /^function handOverSuggestionHtml[\s\S]*?^}/m),
  cut('task-panel.js', /^const HAND_OVER_FAILURES = [\s\S]*?^};/m),
  cut('task-panel.js', /^function handOverFailureHtml[\s\S]*?^}/m),
  cut('sessions-start.js', /^function clearHubStarting[\s\S]*?^}/m),
  cut('core.js', /^function takeNewHubs[\s\S]*?^}/m),
].join('\n'), ctx);
const run = code => vm.runInContext(code, ctx);

const hub = (handOver = {}, extra = {}) => ({
  id: 'hub', slug: 'own', name: 'adjutant-acme-widget', parent: false, state: { present: true },
  handOver: { canRequest: true, why: null, pending: false, written: false, stopping: false, wakeNote: null, unread: null, ...handOver }, ...extra,
});
const of = (expr, h) => { ctx.h = h; return run(expr); };

test('the button is offered, or disabled with why it cannot be asked for', () => {
  const ok = of('hubHandOverButtonOf(h)', hub());
  assert.strictEqual(ok.label, '引き継いでリセット');
  assert.strictEqual(ok.disabled, false);
  assert.strictEqual(ok.title, 'hub が引き継ぎメモを書いてから、新しい会話で起動し直します');
  const refused = of('hubHandOverButtonOf(h)', hub({ canRequest: false, why: 'the hub has no agent session in the ledger' }));
  assert.deepStrictEqual([refused.disabled, refused.title], [true, 'the hub has no agent session in the ledger']);
  // What the page already words for the reset is worded the same way.
  const down = of('hubHandOverButtonOf(h)', hub({ canRequest: false, why: 'the hub is not running' }, { state: { present: false } }));
  assert.strictEqual(down.title, 'hub が止まっています');
  assert.strictEqual(of('hubHandOverButtonOf(h)', { id: 'hub', state: {} }), null, 'a board that says nothing of it');
});

test('one press posts once to the hub\'s own board, with no dialog, and says why it was not woken', async () => {
  posts.length = 0;
  notices.length = 0;
  answer = { requested: true, woken: false, why: 'a question is open' };
  ctx.h = hub();
  await run('Promise.all([hubHandOver(h, "/b/own"), hubHandOver(h, "/b/own")])');
  assert.deepStrictEqual(posts, [['/b/own', '/api/hubs/hub/hand-over', 'POST']]);
  const said = notices.at(-1)[0];
  assert.ok(said.includes('書き終わると新しい会話で起動し直します') && said.includes('a question is open'), said);
  posts.length = 0;
  await run('hubHandOverCancel(h, "/b/own")');
  assert.deepStrictEqual(posts, [['/b/own', '/api/hubs/hub/hand-over-cancel', 'POST']]);
});

test('a waiting request has its pill and can be taken back until the hub is being stopped', () => {
  assert.strictEqual(of('hubHandOverPillHtml(h)', hub()), '');
  const waiting = of('hubHandOverPillHtml(h)', hub({ pending: true, wakeNote: '<busy>' }));
  assert.ok(waiting.includes('引き継ぎ待ち') && waiting.includes('&lt;busy&gt;'), waiting);
  const written = of('hubHandOverPillHtml(h)', hub({ pending: true, written: true }));
  assert.ok(written.includes('まもなくリセット'), written);
  assert.strictEqual(of('hubHandOverCancelOf(h)', hub({ pending: true, written: true })).label, '取りやめる');
  assert.strictEqual(of('hubHandOverCancelOf(h)', hub({ pending: true, written: true, stopping: true })), null);
  assert.strictEqual(of('hubHandOverButtonOf(h)', hub({ pending: true })).disabled, true);
});

test('between the stop and the start the hub counts as turning over, from the board\'s state alone', () => {
  const down = hub({ pending: true, stopping: true }, { state: { present: false } });
  assert.strictEqual(of('hubStartingNow(h)', down), true);
  assert.strictEqual(of('hubTurnover(h)', down), 'hub を引き継いでリセットしています');
  assert.strictEqual(of('hubStartingNow(h)', hub({}, { state: { present: false } })), false);
  // The request ends when the window opens, before the new hub registers: the board says it is coming up, so a page
  // that never saw `stopping`, or was reloaded, offers no start either.
  const opening = hub({ starting: true }, { state: { present: false } });
  assert.strictEqual(of('hubStartingNow(h)', opening), true);
  assert.strictEqual(of('hubTurnover(h)', opening), 'hub を引き継いでリセットしています');
});

test('a nearly full context is suggested the hand-over beside its figure, and not below it or while one waits', () => {
  const at = (percent, h = hub(), present = true) => {
    ctx.s = { present, agentSession: { contextPercent: percent } };
    return of('handOverSuggestionHtml(h, s)', h);
  };
  assert.strictEqual(at(69), '');
  assert.strictEqual(at(undefined), '');
  assert.strictEqual(at(90, hub(), false), '');
  assert.strictEqual(at(90, hub({ pending: true })), '');
  const html = at(70);
  assert.ok(html.includes('data-tp-hub="hand-over"') && html.includes('おすすめ'), html);
  assert.ok(at(70, hub({ canRequest: false, why: 'x' })).includes(' disabled'));
});

test('the row of いまの仕事 has the pill and the cancel beside its button, and the suggestion only in its tooltip', () => {
  const row = vm.createContext({
    esc: x => String(x), hubHandOverPillHtml: h => (h.handOver?.pending ? '<pill>' : ''), hubHandOverCancelOf: ctx.hubHandOverCancelOf && (h => of('hubHandOverCancelOf(h)', h)),
  });
  vm.runInContext(cut('my-work-row-html.js', /^function workHandOverHtml[\s\S]*?^}/m), row);
  const draw = (h, wakeBase = '/b/own') => { row.c = { key: 'k', hub: h, wakeBase }; return vm.runInContext('workHandOverHtml(c)', row); };
  assert.strictEqual(draw(hub()), '');
  assert.ok(draw(hub({ pending: true })).includes('data-wk-hand-over-cancel="k"'));
  assert.ok(draw(hub({ pending: true }), null).includes(' disabled'));
  assert.ok(!draw(hub({ pending: true, stopping: true })).includes('<button'));
  const source = read('my-work-row-html.js');
  // No button is put inside the row's own.
  assert.ok(source.includes('title="${esc(sessionTip(s, st, data) + suggest)}"'));
  assert.ok(source.includes('workHandOverHtml(r) + workRequestsHtml(r)'));
});

test('a new hub process reconnects its terminal, whether or not a poll saw it gone', () => {
  const up = pid => hub({}, { state: { present: true, pid } });
  const down = hub({ stopping: true }, { state: { present: false } });
  const polls = (...states) => {
    ctx.panelTerm = { sessionId: 'hub' };
    ctx.workTerm = { sessionId: 'another' };
    for (let i = 1; i < states.length; i++) {
      ctx.before = states[i - 1];
      ctx.next = states[i];
      run('takeNewHubs(before, next)');
    }
    assert.ok(!ctx.workTerm.reconnect);
    return !!ctx.panelTerm.reconnect;
  };
  assert.strictEqual(polls([up(1)], [down], [up(2)]), true);
  // The stop and the start both between two polls.
  assert.strictEqual(polls([up(1)], [up(2)]), true);
  assert.strictEqual(polls([up(1)], [up(1)]), false);
  // The first state of a page is no replacement.
  assert.strictEqual(polls([], [up(1)]), false);
});

test('a request that came to nothing is said in the hub\'s 詳細, with what to do next', () => {
  ctx.when = at => `W(${at})`;
  assert.strictEqual(of('handOverFailureHtml(h)', hub()), '');
  for (const why of ['not-written', 'not-stopped', 'hub-gone', 'other-session', 'start-failed', 'a-newer-word']) {
    const html = of('handOverFailureHtml(h)', hub({ lastFailure: { at: 'x', why } }));
    assert.ok(html.includes('前回の引き継いでリセット（W(x)）') && !html.includes('undefined'), `${why}: ${html}`);
  }
  // The command is the server's, shown as it is and escaped; the page builds none.
  const failed = command => of('handOverFailureHtml(h)', hub({ lastFailure: { at: 'x', why: 'start-failed', command } }, { parent: true, key: '#123' }));
  assert.ok(failed("adj hub --new --repo acme/widget --hub='<1>'").includes('`adj hub --new --repo acme/widget --hub=&#39;&lt;1&gt;&#39;`'));
  const none = failed(null);
  assert.ok(none.includes('「hub を起動」') && !none.includes('adj hub'), none);
  assert.ok(read('task-panel.js').includes('${handOverFailureHtml(h)}'));
});
