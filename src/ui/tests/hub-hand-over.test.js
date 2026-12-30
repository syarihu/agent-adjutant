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
  cut('question-card.js', /^const qcIcon = [^\n]*;/m),
  cut('work-term.js', /^function workHubHandOverHtml[\s\S]*?^}/m),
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

test('the hub heading offers 「引き継いでリセット」 at >=70% only when ready, and shares the rule with detail and row tooltip', () => {
  const draw = (percent, h = hub(), present = true) => {
    ctx.s = { present, agentSession: { contextPercent: percent } };
    return of('workHubHandOverHtml(h, s)', h);
  };
  // Threshold: 69% vs 70%, missing figure, stopped hub.
  assert.strictEqual(draw(69), '');
  assert.strictEqual(draw(null), '');
  assert.strictEqual(draw(undefined), '');
  assert.strictEqual(draw(90, hub(), false), '');

  // Ready at 70%: renders the heading button.
  const ready = draw(70);
  assert.ok(ready.includes('data-wk-term-act="hand-over"') && ready.includes('wk-hand-over-suggest') && ready.includes('引き継いでリセット'), ready);

  // Refused (canRequest false): hidden in heading (still shown disabled in detail).
  assert.strictEqual(draw(80, hub({ canRequest: false, why: 'no session' })), '');
  assert.ok(of('hubHandOverSuggestOf(h, s)', hub({ canRequest: false, why: 'no session' })).disabled);
  assert.strictEqual(of('hubHandOverSuggestOf(h, s, { onlyReady: true })', hub({ canRequest: false, why: 'no session' })), null);

  // Busy (in-flight request): hidden by the shared rule, and kept aria-disabled in the heading so polls do not drop focus or jump.
  ctx.sessBusy.add('hub-hand-over-own-hub');
  try {
    assert.strictEqual(of('hubHandOverSuggestOf(h, s, { onlyReady: true })', hub()), null);
    const busyHtml = draw(80);
    assert.ok(busyHtml.includes('data-wk-term-act="hand-over"') && busyHtml.includes('aria-disabled="true"') && !busyHtml.includes(' disabled'), busyHtml);
    const busyCancel = draw(80, hub({ pending: true }));
    assert.ok(busyCancel.includes('data-wk-term-act="hand-over-cancel"') && busyCancel.includes('aria-disabled="true"') && !busyCancel.includes(' disabled'), busyCancel);
  } finally {
    ctx.sessBusy.delete('hub-hand-over-own-hub');
  }

  // Request waiting: pill + cancel, never the suggest button.
  const waiting = draw(85, hub({ pending: true }));
  assert.ok(waiting.includes('引き継ぎ待ち') && waiting.includes('data-wk-term-act="hand-over-cancel"') && !waiting.includes('data-wk-term-act="hand-over"'), waiting);

  // Hub being stopped: pill only, no cancel and no suggest button.
  const stopping = draw(85, hub({ pending: true, written: true, stopping: true }));
  assert.ok(stopping.includes('まもなくリセット') && !stopping.includes('<button'), stopping);

  // Move to another agent waiting: agent-named pill + cancel, no suggest button.
  const moving = draw(85, hub({ pending: true, nextAgent: 'codex' }));
  assert.ok(moving.includes('codex に引き継ぎ待ち') && moving.includes('data-wk-term-act="hand-over-cancel"') && !moving.includes('data-wk-term-act="hand-over"'), moving);

  // Board that says nothing about handOver.
  assert.strictEqual(draw(85, { id: 'hub', slug: 'own', state: { present: true } }), '');

  // Row tooltip uses hubOnly so it stays available when no board is selected (state lacks hubStart.available).
  const prevHubStart = ctx.state.hubStart;
  ctx.state.hubStart = undefined;
  try {
    ctx.s = { present: true, agentSession: { contextPercent: 80 } };
    assert.ok(of('hubHandOverSuggestOf(h, s, { onlyReady: true, hubOnly: true })', hub()));
    assert.strictEqual(of('hubHandOverSuggestOf(h, s, { onlyReady: true, hubOnly: true })', hub({ canRequest: false })), null);
    assert.strictEqual(of('hubHandOverSuggestOf(h, s, { onlyReady: true, hubOnly: true })', hub({ pending: true })), null);
    assert.strictEqual(of('hubHandOverSuggestOf(h, s, { onlyReady: true })', hub()), null);
  } finally {
    ctx.state.hubStart = prevHubStart;
  }

  // Shared helper is used by all three surfaces, and both callers in work-term-head.js pass the hub session.
  const headSrc = read('work-term-head.js');
  assert.strictEqual((headSrc.match(/workHubHandOverHtml\(hub, hs\)/g) || []).length, 2);
  assert.ok(read('my-work-row-html.js').includes('hubHandOverSuggestOf(r.hub, s, { onlyReady: true, hubOnly: true })'));
  assert.ok(read('task-panel.js').includes('hubHandOverSuggestOf(h, s)'));
});

test('focus chain falls back from hand-over to cancel to hubinfo (and back) without dropping focus', () => {
  const drawSrc = read('work-term-draw.js');
  const focusCtx = vm.createContext({});
  vm.runInContext([
    cut('work-term-draw.js', /^const HAND_OVER_FOCUS_CHAIN = [\s\S]*?^};/m),
    cut('work-term-draw.js', /^function focusFirstEnabled[\s\S]*?^}/m),
  ].join('\n'), focusCtx);
  const pickFocus = (from, available) => {
    const focused = [];
    focusCtx.root = {
      querySelector(sel) {
        const hit = available.find(a => sel.startsWith(`[data-wk-term-act="${a}"]`));
        return hit ? { focus: () => focused.push(hit) } : null;
      },
    };
    focusCtx.from = from;
    vm.runInContext('focusFirstEnabled(root, HAND_OVER_FOCUS_CHAIN[from])', focusCtx);
    return focused[0] || null;
  };
  assert.strictEqual(pickFocus('hand-over', ['hand-over', 'hubinfo']), 'hand-over');
  assert.strictEqual(pickFocus('hand-over', ['hand-over-cancel', 'hubinfo']), 'hand-over-cancel');
  assert.strictEqual(pickFocus('hand-over-cancel', ['hand-over', 'hubinfo']), 'hand-over');
  assert.strictEqual(pickFocus('hand-over-cancel', ['hubinfo']), 'hubinfo');
  assert.ok(drawSrc.includes("window.addEventListener('blur', releaseWorkHeadPress);"));
  const viewSrc = read('work-term-view.js');
  assert.ok(viewSrc.includes("if (inMore && act !== 'hand-over' && act !== 'hand-over-cancel') closeWorkMore(false);"));
  assert.ok(viewSrc.includes("b.setAttribute('aria-disabled', 'true');"));
  assert.ok(viewSrc.includes("b.removeAttribute('aria-disabled');"));
  assert.ok(viewSrc.includes("b.getAttribute('aria-disabled') === 'true'"));
});
