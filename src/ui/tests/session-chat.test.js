/* Which sessions open in the chat, and what they open in (persona-chat-view.js, the prefs in core.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');

/* The chat view with its drawing left out: what is under test is which view a session is in (`mode`: 'chat', 'term' with the switch
   to the chat, '' with none). */
function world(prefs = {}) {
  const el = { querySelector: () => null, addEventListener() {}, toggleAttribute() {}, hasAttribute: () => false, style: {}, innerHTML: '' };
  const ctx = vm.createContext({
    TextEncoder, TextDecoder, setTimeout, clearTimeout, TOKEN: '',
    prefs: { sessionChat: true, sessionOpensIn: 'chat', ...prefs },
    workTerm: { board: 'b', sessionId: 's1', term: { fit() {}, focus() {} }, ended: null },
    work: { doc: {} },
    wk: id => (id === 'wk-term-chat' ? el : null),
    workAskEl: () => null,
    state: {}, stateNow: () => ({ now: 1 }), restingState: () => 'done',
    isCoarsePointer: () => false,
    document: { addEventListener() {}, querySelector: () => null },
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) vm.runInContext(read(file), ctx, { filename: file });
  vm.runInContext(`pcMountOrUpdate = () => { pcShell = { key: pcAvail.key }; pcShownKey = pcAvail.key; return true; };
    pcUnmountShell = () => { pcShell = null; };`, ctx);
  const sel = { row: { persona: { key: 'builtin:1', name: 'すずり' } } };
  const own = { id: 's1', agent: 'claude', present: true };
  return {
    ctx,
    draw: ({ id = 's1', persona = sel.row.persona, ...s } = {}) => {
      ctx.workTerm.sessionId = id;
      ctx.drawPersonaChat({ sel: { row: { persona } }, s: { ...own, id, ...s } });
      return ctx.personaChatHeadMode();
    },
    mode: () => ctx.personaChatHeadMode(),
  };
}

test('a session with a name opens in the chat, with no character anywhere', () => {
  const w = world();
  assert.equal(w.draw(), 'chat');
  assert.equal(world({ sessionChat: false }).draw(), '');
  assert.equal(world().draw({ persona: null }), '');
});

test('with the terminal chosen a session opens in it, the switch goes to the chat, and that holds until another is selected', () => {
  const w = world({ sessionOpensIn: 'term' });
  assert.equal(w.draw(), 'term');
  assert.equal(w.ctx.personaChatOpen(), true);
  assert.equal(w.draw(), 'chat', 'a redraw leaves the switch as it was made');
  assert.equal(w.draw({ id: 's2' }), 'term');
  assert.equal(w.draw(), 'term', 'and coming back is a selection again');
});

test('changing what a session opens in does not switch the one on screen', () => {
  const w = world();
  assert.equal(w.draw(), 'chat');
  w.ctx.prefs.sessionOpensIn = 'term';
  assert.equal(w.draw(), 'chat');
  assert.equal(w.draw({ id: 's2' }), 'term');
  w.ctx.prefs.sessionOpensIn = 'chat';
  assert.equal(w.draw({ id: 's2' }), 'term');
});

test('a session on screen in the terminal is not taken to the chat when it gets a name', () => {
  const w = world();
  assert.equal(w.draw({ persona: null }), '');
  assert.equal(w.draw(), 'term', 'only the switch appears');
  assert.equal(w.draw({ id: 's2' }), 'chat');
});

test('nothing is decided before the session is known, and a chat that was shown comes back after its name was away', () => {
  const w = world();
  w.ctx.drawPersonaChat({ sel: null, s: { id: 's1', agent: 'claude', present: true } });
  w.ctx.drawPersonaChat({ sel: { row: {} }, s: null });
  assert.equal(w.draw(), 'chat');
  assert.equal(w.draw({ persona: null }), '');
  assert.equal(w.draw(), 'chat');
});

test('a session whose conversation the board cannot read stays in the terminal until its hooks report one', () => {
  const w = world();
  assert.equal(w.draw({ agent: 'my-wrapper' }), '');
  assert.equal(w.ctx.personaChatCouldOpen({ row: { persona: { name: 'すずり' } } }, { agent: 'my-wrapper' }), false);
  assert.equal(w.draw({ id: 's2', agent: 'my-wrapper', agentSession: { sessionId: 'x' } }), 'chat');
  for (const [i, agent] of ['codex', 'agy'].entries()) assert.equal(w.draw({ id: `k${i}`, agent }), 'chat');
});

test('a press to answer in the terminal opens the session there, for that selection only', () => {
  const w = world();
  w.ctx.personaChatAnswerInTerm('b/s2');
  assert.equal(w.draw({ id: 's2' }), 'term');
  assert.equal(w.draw(), 'chat');
  assert.equal(w.draw({ id: 's2' }), 'chat');
});

test('a Claude Code session that has reported nothing is not sent to, and the draft stays open', () => {
  const { personaChatStarting, personaChatComposer } = world().ctx;
  assert.equal(personaChatStarting({ present: true, agent: 'claude' }), true);
  assert.equal(personaChatStarting({ present: true, agent: 'claude', agentSession: { status: 'idle' } }), false);
  assert.equal(personaChatStarting({ present: true, agent: 'codex' }), false, 'Codex may report only at its first prompt');
  const at = personaChatComposer({ starting: true });
  assert.ok(at.why && !at.lockInput);
});

test('an answer that names no conversation keeps the one that is held', () => {
  const { personaChatMerge, personaChatListHtml } = world().ctx;
  const entries = [{ seq: 4, at: 1, kind: 'reply', text: 'x' }];
  const held = { sessionId: 'a', entries, last: 4, error: 'e', loading: false, loaded: true };
  for (const after of [0, 4]) {
    const { reset, state } = personaChatMerge(held, { sessionId: '', entries: [], last: 0 }, after);
    assert.equal(reset, false);
    assert.deepEqual([state.sessionId, state.last, state.entries.length, state.error], ['a', 4, 1, null]);
    // It may be an earlier session's: the list says that this one has nothing yet.
    assert.ok(personaChatListHtml({ entries: state.entries, unnamed: state.unnamed }).includes('まだ会話の記録がありません'));
    assert.equal(personaChatMerge(state, { sessionId: 'a', entries: [], last: 4 }, 4).state.unnamed, undefined);
  }
});

test('「ターミナルで答える」 over the chat leaves it for the terminal', () => {
  const body = read('work-term-draw.js').match(/function focusWorkTerm\(\) \{[\s\S]*?\n\}/)[0];
  for (const [mode, want] of [['chat', 'close'], ['term', 'focus'], ['', 'focus']]) {
    const did = [];
    const ctx = vm.createContext({ personaChatHeadMode: () => mode, personaChatClose: () => did.push('close'), workTerm: { term: { focus: () => did.push('focus') } }, note() {} });
    vm.runInContext(`${body}; focusWorkTerm()`, ctx);
    assert.deepEqual(did, [want]);
  }
});

test('the old stored switch is not read, whatever it says, and the new ones are kept', () => {
  const src = read('core.js');
  const lines = src.match(/^delete prefs\.personaChat;\nprefs\.sessionChat = .*\nprefs\.sessionOpensIn = .*$/m);
  assert.ok(lines, 'the settings are not read in core.js');
  const load = stored => {
    const ctx = vm.createContext({ prefs: { ...stored } });
    vm.runInContext(lines[0], ctx);
    return { ...ctx.prefs };
  };
  const fresh = { sessionChat: true, sessionOpensIn: 'chat' };
  assert.deepEqual(load({}), fresh);
  assert.deepEqual(load({ personaChat: false }), fresh);
  assert.deepEqual(load({ personaChat: true }), fresh);
  assert.deepEqual(load({ personaChat: false, sessionChat: false, sessionOpensIn: 'term' }), { sessionChat: false, sessionOpensIn: 'term' });
  assert.equal(load({ sessionOpensIn: 'elsewhere' }).sessionOpensIn, 'chat');
});
