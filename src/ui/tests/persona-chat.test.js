/* The pure half of the chat view for sessions with a name (src/ui/persona-chat.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder, TextDecoder });
for (const file of ['util.js', 'persona.js', 'persona-chat.js']) vm.runInContext(read(file), ctx, { filename: file });
const api = vm.runInContext(`({
  personaChatCoarsePointer,
  personaChatEnterKeyHint,
  personaChatPlaceholder,
  personaChatLabel,
  personaChatAsking,
  personaChatComposer,
  personaChatLocalDate,
  personaChatEmptyHeld,
  personaChatMerge,
  personaChatMergeError,
  personaChatPrunePending,
  personaChatIsNotice,
  personaChatNoticeInfo,
  personaChatItems,
  personaChatMe,
  personaChatAgentAvatarHtml,
  personaChatUserAvatarHtml,
  personaChatToolsHtml,
  personaChatNoticeLineHtml,
  personaChatHeadHtml,
  personaChatMessageHtml,
  personaChatTypingHtml,
  personaChatListHtml,
  personaChatNoticeHtml,
  personaChatShellHtml,
  personaExchangeMerge,
  personaChatMergeTimeline,
  personaChatExchangePopHtml,
  personaChatPopPlace,
  personaChatNormalizeSuggestion,
  personaChatSuggestionEligible,
  personaChatAcceptSuggestion,
})`, ctx);
const {
  personaChatCoarsePointer,
  personaChatEnterKeyHint,
  personaChatPlaceholder,
  personaChatLabel,
  personaChatAsking,
  personaChatComposer,
  personaChatLocalDate,
  personaChatMerge,
  personaChatMergeError,
  personaChatPrunePending,
  personaChatIsNotice,
  personaChatNoticeInfo,
  personaChatItems,
  personaChatMe,
  personaChatNoticeLineHtml,
  personaChatHeadHtml,
  personaChatTypingHtml,
  personaChatListHtml,
  personaChatNoticeHtml,
  personaChatShellHtml,
  personaExchangeMerge,
  personaChatMergeTimeline,
  personaChatExchangePopHtml,
  personaChatPopPlace,
} = api;

const persona = { key: 'file:fox', name: 'きつね', icon: { shape: 'hexagon', color: 'teal' } };
const localSec = (y, m, d, hh, mm, ss = 0) => Math.floor(new Date(y, m - 1, d, hh, mm, ss).getTime() / 1000);

test('messages from the same speaker within 5 minutes are grouped under one header; speaker change or >5m gap starts a new header', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'prompt', text: 'first', failed: false },
    { seq: 2, at: t0 + 120, kind: 'prompt', text: 'second within 2m', failed: false },
    { seq: 3, at: t0 + 420, kind: 'prompt', text: 'exact 5m after previous', failed: false },
    { seq: 4, at: t0 + 721, kind: 'prompt', text: 'over 5m gap', failed: false },
    { seq: 5, at: t0 + 730, kind: 'reply', text: 'agent reply', failed: false },
    { seq: 6, at: t0 + 800, kind: 'reply', text: 'agent follow-up', failed: false },
    { seq: 7, at: t0 + 810, kind: 'prompt', text: 'back to user', failed: false },
  ];
  const items = personaChatItems(entries);
  const msgs = items.filter(i => i.type === 'message');
  assert.equal(msgs.length, 7);
  assert.deepEqual(
    msgs.map(m => [m.speaker, m.grouped, m.entry.seq]),
    [
      ['user', false, 1],
      ['user', true, 2],
      ['user', true, 3],
      ['user', false, 4],
      ['agent', false, 5],
      ['agent', true, 6],
      ['user', false, 7],
    ],
  );
  const html = personaChatListHtml({ entries, persona });
  assert.equal((html.match(/class="pc-author">あなた</g) || []).length, 3);
  assert.equal((html.match(/class="pc-author">きつね</g) || []).length, 1);
  assert.ok(html.includes('pc-msg-cont'));
});

test('consecutive tool runs fold into one compact line and do not break agent reply grouping around them', () => {
  const t0 = localSec(2026, 12, 17, 11, 0, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'reply', text: 'checking files', failed: false },
    { seq: 2, at: t0 + 10, kind: 'tool', text: 'Read src/a.js', failed: false },
    { seq: 3, at: t0 + 20, kind: 'tool', text: 'Edit src/a.js', failed: false },
    { seq: 4, at: t0 + 30, kind: 'tool', text: 'Run tests', failed: false },
    { seq: 5, at: t0 + 60, kind: 'reply', text: 'done within 5m', failed: false },
    { seq: 6, at: t0 + 100, kind: 'tool', text: 'Single tool', failed: false },
    { seq: 7, at: t0 + 401, kind: 'reply', text: 'after 5m gap', failed: false },
  ];
  const items = personaChatItems(entries);
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'tools', 'message', 'tools', 'message']);
  assert.equal(items[2].entries.length, 3);
  assert.equal(items[3].grouped, true, 'reply within 5m of previous agent reply stays grouped across tools');
  assert.equal(items[4].entries.length, 1);
  assert.equal(items[5].grouped, false, 'reply over 5m after previous tool run starts a new header');

  const closedHtml = personaChatListHtml({ entries, persona });
  assert.ok(closedHtml.includes('ツール 3 件'));
  assert.ok(closedHtml.includes('Run tests'));
  assert.ok(closedHtml.includes('aria-expanded="false"'));
  assert.ok(closedHtml.includes('Single tool'));
  assert.ok(!closedHtml.includes('ツール 1 件'), 'a single tool renders as one compact line without count button');
  assert.ok(closedHtml.includes('<ul class="pc-tools-list" hidden>'));

  const openHtml = personaChatListHtml({ entries, persona, openTools: new Set([items[2].key]) });
  assert.ok(openHtml.includes('aria-expanded="true"'));
  assert.ok(openHtml.includes('Read src/a.js') && openHtml.includes('Edit src/a.js') && openHtml.includes('Run tests'));
});

test('failed tools and failed replies are marked with text as well as error styling', () => {
  const t0 = localSec(2026, 12, 17, 12, 0, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'tool', text: 'cargo test', failed: true },
    { seq: 2, at: t0 + 5, kind: 'reply', text: 'first reply', failed: false },
    { seq: 3, at: t0 + 10, kind: 'reply', text: 'failed continuation', failed: true },
  ];
  const html = personaChatListHtml({ entries, persona });
  assert.ok(html.includes('pc-tools-failed'));
  assert.ok(html.includes('pc-failed-row'));
  assert.equal((html.match(/class="pc-failed">失敗</g) || []).length, 2);

  const multiTools = [
    { seq: 10, at: t0, kind: 'tool', text: 'step 1', failed: true },
    { seq: 11, at: t0 + 1, kind: 'tool', text: 'step 2', failed: true },
  ];
  const multiHtml = personaChatListHtml({ entries: multiTools, persona });
  assert.ok(multiHtml.includes('ツール 2 件') && multiHtml.includes('失敗 2 件'));
});

test('day separators appear when the local date changes and break grouping across midnight', () => {
  const day1 = localSec(2026, 12, 16, 23, 59, 0);
  const day2 = localSec(2026, 12, 17, 0, 1, 0);
  const entries = [
    { seq: 1, at: day1, kind: 'reply', text: 'late night', failed: false },
    { seq: 2, at: day2, kind: 'reply', text: 'after midnight', failed: false },
  ];
  const items = personaChatItems(entries);
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'day', 'message']);
  assert.equal(items[0].label, '12月16日');
  assert.equal(items[2].label, '12月17日');
  assert.equal(items[1].time, '23:59');
  assert.equal(items[3].time, '00:01');
  assert.equal(items[3].grouped, false, 'date change starts a fresh header even within 5 minutes');
  const html = personaChatListHtml({ entries, persona });
  assert.ok(html.includes('role="separator"><span>12月16日</span>') && html.includes('role="separator"><span>12月17日</span>'));
});

test('unknown entry kinds are ignored without affecting grouping or output', () => {
  const t0 = localSec(2026, 12, 17, 9, 30, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'system', text: 'hidden meta', failed: false },
    { seq: 2, at: t0 + 5, kind: 'reply', text: 'hello', failed: false },
    { seq: 3, at: t0 + 10, kind: 'thinking', text: 'secret', failed: false },
    { seq: 4, at: t0 + 20, kind: 'reply', text: 'world', failed: false },
  ];
  const items = personaChatItems(entries);
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'message']);
  assert.equal(items[2].grouped, true);
  const html = personaChatListHtml({ entries, persona });
  assert.ok(!html.includes('hidden meta') && !html.includes('secret'));
});

test('merge appends rising seqs, ignores old/duplicate seqs, caps entries, resets on last < after or sessionId change, and keeps entries on error', () => {
  const r1 = personaChatMerge(null, {
    sessionId: 'sid-1',
    entries: [{ seq: 2, at: 100, kind: 'prompt', text: 'hi' }, { seq: 5, at: 105, kind: 'reply', text: 'hey' }],
    last: 5,
  }, 0);
  assert.equal(r1.reset, false);
  assert.equal(r1.state.sessionId, 'sid-1');
  assert.equal(r1.state.last, 5);
  assert.deepEqual(r1.state.entries.map(e => e.seq), [2, 5]);

  // Duplicate and older seqs are ignored; newer seqs are appended.
  const r2 = personaChatMerge(r1.state, {
    sessionId: 'sid-1',
    entries: [{ seq: 5, at: 105, kind: 'reply', text: 'dup' }, { seq: 8, at: 110, kind: 'reply', text: 'next' }, { seq: 8, at: 110, kind: 'reply', text: 'dup2' }],
    last: 8,
  }, 5);
  assert.equal(r2.reset, false);
  assert.deepEqual(r2.state.entries.map(e => e.seq), [2, 5, 8]);
  assert.equal(r2.state.last, 8);

  // last < after signals the log started over -> reset and re-read from 0.
  const rRestart = personaChatMerge(r2.state, { sessionId: 'sid-1', entries: [{ seq: 1, at: 200, kind: 'prompt', text: 'new' }], last: 1 }, 8);
  assert.equal(rRestart.reset, true);
  assert.equal(rRestart.state.entries.length, 0);
  assert.equal(rRestart.state.last, 0);

  // Changed sessionId on an incremental poll signals `/clear` -> reset.
  const rClear = personaChatMerge(r2.state, { sessionId: 'sid-2', entries: [{ seq: 10, at: 300, kind: 'prompt', text: 'fresh' }], last: 10 }, 8);
  assert.equal(rClear.reset, true);
  assert.equal(rClear.state.sessionId, null);

  // Reading from 0 with a new sessionId replaces held entries directly without resetting again.
  const rFresh = personaChatMerge(r2.state, { sessionId: 'sid-2', entries: [{ seq: 1, at: 300, kind: 'prompt', text: 'fresh' }], last: 1 }, 0);
  assert.equal(rFresh.reset, false);
  assert.equal(rFresh.state.sessionId, 'sid-2');
  assert.deepEqual(rFresh.state.entries.map(e => e.seq), [1]);

  // Capping keeps the newest maxEntries entries.
  const big = Array.from({ length: 12 }, (_, i) => ({ seq: i + 1, at: 100 + i, kind: 'reply', text: `m${i}` }));
  const rCap = personaChatMerge(null, { sessionId: 'sid-3', entries: big, last: 12 }, 0, { maxEntries: 5 });
  assert.deepEqual(rCap.state.entries.map(e => e.seq), [8, 9, 10, 11, 12]);

  // An error keeps existing entries and last cursor intact.
  const errState = personaChatMergeError(r2.state, 'HTTP 502');
  assert.deepEqual(errState.entries.map(e => e.seq), [2, 5, 8]);
  assert.equal(errState.last, 8);
  assert.equal(errState.error, 'HTTP 502');

  const htmlWithErr = personaChatListHtml({ entries: errState.entries, persona, error: errState.error });
  assert.ok(htmlWithErr.includes('next') && htmlWithErr.includes('会話を読めませんでした: HTTP 502'));

  // An error with no entries does not pretend the conversation is empty.
  const htmlEmptyErr = personaChatListHtml({ entries: [], persona, error: 'HTTP 500' });
  assert.ok(htmlEmptyErr.includes('会話を読めませんでした: HTTP 500') && !htmlEmptyErr.includes('まだ会話がありません'));
});

test('long replies (>16 lines or >1500 chars) are rendered in full without clamping or toggle controls', () => {
  const t0 = localSec(2026, 12, 17, 14, 0, 0);
  const manyLines = Array.from({ length: 40 }, (_, i) => `row-${i + 1}`).join('\n');
  const manyChars = `${'a'.repeat(1600)} tail-marker`;
  const entries = [
    { seq: 42, at: t0, kind: 'reply', text: manyLines, failed: false },
    { seq: 43, at: t0 + 10, kind: 'reply', text: manyChars, failed: false },
  ];

  const html = personaChatListHtml({ entries, persona });
  for (let i = 1; i <= 40; i++) assert.match(html, new RegExp(`row-${i}(?!\\d)`));
  assert.ok(html.includes(manyChars));
  assert.ok(!html.includes('pc-reply-wrap'));
  assert.ok(!html.includes('pc-more-btn'));
  assert.ok(!html.includes('data-pc-more'));
  assert.ok(!html.includes('続きを読む'));
  assert.ok(!html.includes('たたむ'));
});

test('all server-supplied text is escaped across prompts, replies, tool summaries, persona names, errors and notices', () => {
  const xss = '<img src=x onerror=alert(1)>';
  const evilPersona = { key: 'file:x', name: `evil ${xss}`, icon: {} };
  const t0 = localSec(2026, 12, 17, 15, 0, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'prompt', text: `prompt ${xss}`, failed: false },
    { seq: 2, at: t0 + 5, kind: 'tool', text: `tool ${xss}`, failed: false },
    { seq: 3, at: t0 + 10, kind: 'reply', text: `reply ${xss} and **bold**`, failed: false },
  ];
  const listHtml = personaChatListHtml({ entries, persona: evilPersona, error: xss, thinking: true });
  assert.ok(!listHtml.includes('<img'), listHtml);
  assert.ok(listHtml.includes('&lt;img src=x onerror=alert(1)&gt;'));
  assert.ok(listHtml.includes('<b>bold</b>'));

  const shellHtml = personaChatShellHtml({ persona: evilPersona, key: 'b/"x"', id: 'pc' });
  assert.ok(!shellHtml.includes('<img'), shellHtml);
  assert.ok(shellHtml.includes('data-key="b/&quot;x&quot;"'));
  // The way back to the terminal is in the session's heading (work-term.js), not in the shell.
  assert.ok(!shellHtml.includes('data-pc-close'));
  assert.ok(shellHtml.includes('&lt;img src=x onerror=alert(1)&gt; とのチャット"'), 'the region is named after the persona, escaped');
  assert.ok(shellHtml.includes('></textarea>'), 'shell textarea starts empty so redraws never bake drafts into markup');
  assert.ok(!shellHtml.includes('aria-live'), 'list does not use aria-live so poll renders do not re-announce it');
  assert.ok(shellHtml.includes('<div class="sr-only pc-status" role="status"></div>'), 'shell carries one status live region outside the list');
  assert.equal((shellHtml.match(/role="status"/g) || []).length, 1);
  assert.ok(shellHtml.indexOf('class="pc-list"') < shellHtml.indexOf('class="sr-only pc-status"'));

  const noticeHtml = personaChatNoticeHtml(`why ${xss}`);
  assert.ok(!noticeHtml.includes('<img') && noticeHtml.includes('&lt;img') && noticeHtml.includes('ターミナルを開く'));
});

test('only the terminal asking counts as asking; an open gate does not', () => {
  assert.equal(personaChatAsking({}), false);
  assert.equal(personaChatAsking({ permission: false }), false);
  assert.equal(personaChatAsking({ prompt: { id: 'p1' } }), true);
  assert.equal(personaChatAsking({ merged: { a: { ask: 'clean' } } }), true);
  assert.equal(personaChatAsking({ permission: true }), true);
  assert.equal(personaChatAsking({ gates: [{ id: 'g1' }] }), false);
});

test('composer: a gate alone leaves typing and sending open, the terminal asking stops only sending, a disconnected terminal locks both', () => {
  const open = { why: '', lockInput: false };
  assert.deepEqual({ ...personaChatComposer({}) }, open);
  assert.deepEqual({ ...personaChatComposer({ gates: [{ id: 'g1' }] }) }, open);

  const asking = { why: 'ターミナルが答えを待っています。ターミナルで答えるまで送れません（書いておくことはできます）', lockInput: false };
  assert.deepEqual({ ...personaChatComposer({ prompt: { id: 'p1' } }) }, asking);
  assert.deepEqual({ ...personaChatComposer({ merged: { a: { ask: 'clean' } } }) }, asking);
  assert.deepEqual({ ...personaChatComposer({ permission: true, gates: [{ id: 'g1' }] }) }, asking);

  assert.deepEqual(
    { ...personaChatComposer({ sendWhy: 'ターミナルは切れています', prompt: { id: 'p1' }, permission: true }) },
    { why: 'ターミナルは切れています', lockInput: true },
  );
});

test('pending rows appear muted with 送信済み and are acknowledged one-to-one by matching prompts or dropped after 60 s', () => {
  const t0 = localSec(2026, 12, 17, 16, 0, 0);
  const pending = [{ id: 1, text: 'hello\nline 2', at: t0, afterSeq: 1, serverAt: t0 }];

  // Kept when no prompt newer than afterSeq has arrived yet and under 60 s.
  assert.equal(personaChatPrunePending(pending, [{ seq: 1, at: t0 - 5, kind: 'prompt', text: 'hello\nline 2' }], t0 + 59).length, 1);
  // Dropped when a prompt with matching text (after trimming and collapsing whitespace) arrives at seq > afterSeq.
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0, kind: 'prompt', text: 'hello\nline 2' }], t0 + 2).length, 0);
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0 - 300, kind: 'prompt', text: '  hello   line 2 ' }], t0 + 2).length, 0);
  // A prompt with different text does not drop a pending row.
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0 + 3, kind: 'prompt', text: 'other text' }], t0 + 4).length, 1);
  // Dropped after 60 s on the browser's clock even if no matching prompt arrived.
  assert.equal(personaChatPrunePending(pending, [], t0 + 60).length, 0);
  // Non-prompt entries with matching text do not drop a pending prompt.
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0 + 5, kind: 'reply', text: 'hello\nline 2' }], t0 + 10).length, 1);

  // Two rows sent in the same second with only one prompt logged -> one row stays; two prompts drop both.
  const two = [
    { id: 1, text: 'same text', at: t0, afterSeq: 9, serverAt: t0 },
    { id: 2, text: 'same text', at: t0, afterSeq: 9, serverAt: t0 },
  ];
  const oneLogged = personaChatPrunePending(two, [{ seq: 10, at: t0, kind: 'prompt', text: 'same text' }], t0 + 2);
  assert.equal(oneLogged.length, 1);
  assert.equal(oneLogged[0].id, 2);
  const twoLogged = personaChatPrunePending(two, [
    { seq: 10, at: t0, kind: 'prompt', text: 'same text' },
    { seq: 11, at: t0, kind: 'prompt', text: 'same text' },
  ], t0 + 2);
  assert.equal(twoLogged.length, 0);

  // Across calls: a prompt that acknowledged the first row is spent, so a second row with the same text sent a second later stays.
  const acked = new Set();
  const onAck = seq => acked.add(seq);
  const logA = [{ seq: 20, at: t0, kind: 'prompt', text: 'はい' }];
  assert.equal(personaChatPrunePending([{ id: 1, text: 'はい', at: t0, afterSeq: 19, serverAt: t0 }], logA, t0 + 1, { acked, onAck }).length, 0);
  assert.deepEqual([...acked], [20]);
  const second = personaChatPrunePending([{ id: 2, text: 'はい', at: t0 + 1, afterSeq: 19, serverAt: t0 + 1 }], logA, t0 + 1, { acked, onAck });
  assert.equal(second.length, 1, 'the spent prompt does not acknowledge the second row');
  const logB = logA.concat([{ seq: 21, at: t0 + 1, kind: 'prompt', text: 'はい' }]);
  assert.equal(personaChatPrunePending(second, logB, t0 + 2, { acked, onAck }).length, 0);
  assert.deepEqual([...acked], [20, 21]);

  // A prompt the log cut (its first characters and …) acknowledges the long text it was cut from.
  const long = 'x'.repeat(60) + ' tail';
  assert.equal(personaChatPrunePending([{ id: 3, text: long, at: t0, afterSeq: 29, serverAt: t0 }], [{ seq: 30, at: t0, kind: 'prompt', text: 'x'.repeat(60) + '…' }], t0 + 1).length, 0);
  assert.equal(personaChatPrunePending([{ id: 4, text: 'y' + long, at: t0, afterSeq: 30, serverAt: t0 }], [{ seq: 31, at: t0, kind: 'prompt', text: 'x'.repeat(60) + '…' }], t0 + 1).length, 1);

  const html = personaChatListHtml({ entries: [], pending, persona });
  assert.ok(html.includes('pc-pending') && html.includes('送信済み') && html.includes('あなた') && html.includes('hello\nline 2'));
});

test('empty, loading, typing, placeholder, label, and icon-less avatar fallback behave as specified', () => {
  assert.ok(personaChatListHtml({ entries: [], persona, loading: true }).includes('読み込み中'));
  const empty = personaChatListHtml({ entries: [], persona, loading: false });
  assert.ok(empty.includes('まだ会話の記録がありません') && empty.includes('data-pc-open-term'), 'an empty chat says so, with the way to the terminal');
  const unread = personaChatListHtml({ entries: [], persona, error: 'x' });
  assert.ok(unread.includes('会話を読めませんでした: x') && unread.includes('data-pc-open-term'));
  const mailOnly = personaChatListHtml({ persona, exchange: { entries: [{ seq: 1, at: 1, dir: 'toHub', event: 'message', kind: 'done', subject: 's' }] } });
  assert.ok(mailOnly.includes('pc-exchange') && mailOnly.includes('まだ会話の記録がありません'), 'messages with the hub are not the conversation');
  const typingHtml = personaChatListHtml({ entries: [], persona, thinking: true });
  assert.ok(typingHtml.includes('pc-typing') && typingHtml.includes('class="agent-morph-icon"'));
  assert.ok(typingHtml.includes('aria-hidden="true"') && typingHtml.includes('fill="currentColor"'));
  assert.ok(typingHtml.includes('<animate attributeName="d"'), 'the icon morphs when motion is not reduced');
  assert.ok(typingHtml.includes('<span class="pc-typing-status"><span class="sr-only">きつね が</span>考え中…</span>'));
  assert.ok(typingHtml.indexOf('class="pc-typing-status"') < typingHtml.indexOf('class="agent-morph-icon"'), 'the icon follows the status text');
  assert.ok(!personaChatListHtml({ entries: [], persona, thinking: false }).includes('pc-typing'));

  // The icon carries a still outline with no <animate> beside the morphing one, for the CSS to swap in under reduced motion.
  const row = personaChatTypingHtml({ persona });
  assert.ok(/<path class="agent-morph-live"[^>]*><animate /.test(row));
  assert.ok(/<path class="agent-morph-still"[^>]*\/><\/svg>/.test(row));

  assert.ok(personaChatPlaceholder('きつね').includes('きつね'));
  assert.equal(personaChatLabel('きつね', '作業中'), 'きつね とのチャット（作業中）');
  assert.equal(personaChatLabel('きつね'), 'きつね とのチャット');

  // Icon-less persona falls back to the first character of its name.
  const noIcon = personaChatListHtml({ entries: [{ seq: 1, at: localSec(2026, 12, 17, 9, 0, 0), kind: 'reply', text: 'はい', failed: false }], persona: { name: 'やかん', icon: {} } });
  assert.ok(noIcon.includes('class="pc-ava-initial" aria-hidden="true">や<'));

  // Invalid timestamps return empty date strings without throwing.
  assert.deepEqual({ ...personaChatLocalDate(null) }, { dayKey: '', dayLabel: '', time: '' });
  assert.deepEqual({ ...personaChatLocalDate(NaN) }, { dayKey: '', dayLabel: '', time: '' });
});

test('notice entries and legacy notification prompts classify by shape, status and summary while mid-text mentions stay user messages', () => {
  const t0 = localSec(2026, 12, 17, 17, 0, 0);
  const completedTask = '<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>Background command "run\n  tests" completed (exit code 0)</summary>\n</task-notification>';
  const failedTask = '<task-notification>\n<status>failed</status>\n<summary>Build failed</summary>\n</task-notification>';
  const killedTask = '<task-notification>\n<status>killed</status>\n<summary>Stopped by user</summary>\n</task-notification>';
  const unknownStatusTask = '<task-notification>\n<status>paused</status>\n</task-notification>';
  const agentMsg = '<agent-message from="worker-9">\nFinished checking files.\n</agent-message>';
  const bareAgentMsg = '  <agent-message>Report body</agent-message>';
  const genericNotice = 'Custom runtime notice';

  for (const kind of ['notice', 'prompt']) {
    const entries = [
      { seq: 1, at: t0, kind, text: completedTask, failed: false },
      { seq: 2, at: t0 + 1, kind, text: failedTask, failed: false },
      { seq: 3, at: t0 + 2, kind, text: killedTask, failed: false },
      { seq: 4, at: t0 + 3, kind, text: unknownStatusTask, failed: false },
      { seq: 5, at: t0 + 4, kind, text: agentMsg, failed: false },
      { seq: 6, at: t0 + 5, kind, text: bareAgentMsg, failed: false },
    ];
    const notices = personaChatItems(entries).filter(i => i.type === 'notice');
    assert.equal(notices.length, 6, `all six shapes become notice items for kind=${kind}`);
    assert.deepEqual(
      notices.map(n => [n.key, n.label, n.detail, n.failed]),
      [
        ['n:1', 'バックグラウンドタスクが終わりました', 'Background command "run tests" completed (exit code 0)', false],
        ['n:2', 'バックグラウンドタスクが失敗しました', 'Build failed', true],
        ['n:3', 'バックグラウンドタスクが止められました', 'Stopped by user', true],
        ['n:4', 'バックグラウンドタスクの通知', '', false],
        ['n:5', 'サブエージェントの報告が届きました', '', false],
        ['n:6', 'サブエージェントの報告が届きました', '', false],
      ],
    );
  }

  assert.deepEqual({ ...personaChatNoticeInfo(genericNotice) }, { label: '通知', detail: '', failed: false, icon: 'notifications', tone: '' });
  assert.deepEqual(
    { ...personaChatNoticeInfo('<task-notification>\n<summary>Done?</summary>\n</task-notification>') },
    { label: 'バックグラウンドタスクの通知', detail: 'Done?', failed: false, icon: 'notifications', tone: '' },
    'a notice without a status is not taken as finished',
  );
  assert.equal(personaChatNoticeInfo(unknownStatusTask).icon, 'notifications');
  assert.equal(personaChatNoticeInfo(completedTask).icon, 'task_alt');
  assert.equal(personaChatIsNotice({ kind: 'notice', text: genericNotice }), true);
  assert.equal(personaChatIsNotice({ kind: 'prompt', text: completedTask, pending: true }), false);

  // Mid-text mentions and near-miss tags stay regular user messages.
  const stayUser = [
    { seq: 10, at: t0, kind: 'prompt', text: 'Please check <task-notification> handling', failed: false },
    { seq: 11, at: t0 + 5, kind: 'prompt', text: '<agent-messages>plural tag</agent-messages>', failed: false },
    { seq: 12, at: t0 + 10, kind: 'prompt', text: completedTask, failed: false, pending: true },
  ];
  const userItems = personaChatItems(stayUser).filter(i => i.type !== 'day');
  assert.deepEqual(userItems.map(i => [i.type, i.speaker]), [
    ['message', 'user'],
    ['message', 'user'],
    ['message', 'user'],
  ]);
});

test('notices keep agent reply grouping, reset user grouping, split tool runs, and never prune pending prompts', () => {
  const t0 = localSec(2026, 12, 17, 18, 0, 0);
  const taskNotice = '<task-notification>\n<status>completed</status>\n<summary>Tests done</summary>\n</task-notification>';
  const agentNotice = '<agent-message from="a1">\nReport ready\n</agent-message>';

  const entries = [
    { seq: 1, at: t0, kind: 'reply', text: 'starting work', failed: false },
    { seq: 2, at: t0 + 5, kind: 'tool', text: 'Read a.rs', failed: false },
    { seq: 3, at: t0 + 10, kind: 'notice', text: taskNotice, failed: false },
    { seq: 4, at: t0 + 15, kind: 'tool', text: 'Edit a.rs', failed: false },
    { seq: 5, at: t0 + 20, kind: 'reply', text: 'finished work', failed: false },
    { seq: 6, at: t0 + 30, kind: 'prompt', text: 'user first', failed: false },
    { seq: 7, at: t0 + 35, kind: 'notice', text: agentNotice, failed: false },
    { seq: 8, at: t0 + 40, kind: 'prompt', text: 'user second', failed: false },
    { seq: 9, at: t0 + 45, kind: 'unknown_future_kind', text: 'ignored', failed: false },
  ];
  const items = personaChatItems(entries);
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'tools', 'notice', 'tools', 'message', 'message', 'notice', 'message']);
  assert.equal(items[5].grouped, true, 'agent reply after a notice stays grouped');
  assert.equal(items[8].grouped, false, 'user prompt after a notice starts a new header');

  // Neither a notice entry nor a legacy notice prompt acknowledges a pending prompt with matching text.
  const pending = [{ id: 1, text: taskNotice, at: t0, afterSeq: 19, serverAt: t0 }];
  assert.equal(
    personaChatPrunePending(pending, [{ seq: 20, at: t0, kind: 'notice', text: taskNotice }], t0 + 2).length,
    1,
  );
  assert.equal(
    personaChatPrunePending(pending, [{ seq: 21, at: t0, kind: 'prompt', text: taskNotice }], t0 + 2).length,
    1,
  );
});

test('notice HTML renders folded button with data-pc-tools, icon, escaped text, and toggles open state', () => {
  const t0 = localSec(2026, 12, 17, 19, 0, 0);
  const xss = '<img src=x onerror=alert(1)>';
  const taskRaw = `<task-notification>\n<status>failed</status>\n<summary>Job ${xss}</summary>\n</task-notification>`;
  const agentRaw = `<agent-message from="a1">\nReport ${xss}\n</agent-message>`;
  const okRaw = '<task-notification>\n<status>completed</status>\n<summary>All green</summary>\n</task-notification>';

  const entries = [
    { seq: 101, at: t0, kind: 'notice', text: taskRaw, failed: false },
    { seq: 102, at: t0 + 5, kind: 'notice', text: agentRaw, failed: false },
    { seq: 103, at: t0 + 10, kind: 'notice', text: okRaw, failed: false },
  ];
  const items = personaChatItems(entries).filter(i => i.type === 'notice');

  const closedFailed = personaChatNoticeLineHtml(items[0], { open: false });
  assert.ok(closedFailed.includes('pc-row pc-tools pc-notice-row pc-tools-failed'));
  assert.ok(closedFailed.includes('data-pc-tools="n:101"'));
  assert.ok(closedFailed.includes('aria-expanded="false"'));
  assert.ok(closedFailed.includes('>error<'));
  assert.ok(closedFailed.includes('バックグラウンドタスクが失敗しました'));
  assert.ok(closedFailed.includes('<span class="pc-tool-text">Job &lt;img src=x onerror=alert(1)&gt;</span>'));
  assert.ok(closedFailed.includes('<pre class="pc-notice-full" hidden>&lt;task-notification&gt;'));
  assert.ok(!closedFailed.includes('<img'), closedFailed);

  const openFailed = personaChatNoticeLineHtml(items[0], { open: true });
  assert.ok(openFailed.includes('aria-expanded="true"'));
  assert.ok(openFailed.includes('>expand_less<'));
  assert.ok(openFailed.includes('<pre class="pc-notice-full">&lt;task-notification&gt;'));

  const agentHtml = personaChatNoticeLineHtml(items[1], { open: false });
  assert.ok(agentHtml.includes('>smart_toy<'));
  assert.ok(agentHtml.includes('サブエージェントの報告が届きました'));
  assert.ok(!agentHtml.includes('pc-tool-text'), 'agent notice without detail omits pc-tool-text');
  assert.ok(!agentHtml.includes('pc-tools-failed'));
  assert.ok(!agentHtml.includes('<img'), agentHtml);

  const okHtml = personaChatNoticeLineHtml(items[2], { open: false });
  assert.ok(okHtml.includes('>task_alt<'));
  assert.ok(!okHtml.includes('pc-tools-failed'));

  const listClosed = personaChatListHtml({ entries, persona });
  assert.ok(listClosed.includes('data-pc-tools="n:101"') && listClosed.includes('<pre class="pc-notice-full" hidden>'));
  const listOpen = personaChatListHtml({ entries, persona, openTools: new Set(['n:101']) });
  assert.ok(listOpen.includes('data-pc-tools="n:101" aria-expanded="true"'));
});

test('started and resumed notice entries get dedicated labels and icons while unknown notice values fall back to text', () => {
  const t0 = localSec(2026, 12, 17, 19, 30, 0);
  const xss = '<img src=x onerror=alert(1)>';
  const entries = [
    { seq: 1, at: t0, kind: 'notice', notice: 'started', text: `Start prompt ${xss}`, failed: false },
    { seq: 2, at: t0 + 5, kind: 'notice', notice: 'resumed', text: `Resume prompt ${xss}`, failed: false },
    { seq: 3, at: t0 + 10, kind: 'notice', notice: 'future_kind', text: 'Plain notice body', failed: false },
  ];
  const items = personaChatItems(entries).filter(i => i.type === 'notice');
  assert.deepEqual(
    items.map(n => [n.label, n.detail, n.failed, n.icon]),
    [
      ['adjutant がセッションを始めました', '', false, 'play_circle'],
      ['adjutant がセッションを再開しました', '', false, 'replay'],
      ['通知', '', false, 'notifications'],
    ],
  );

  const startedHtml = personaChatNoticeLineHtml(items[0], { open: true });
  assert.ok(startedHtml.includes('>play_circle<'));
  assert.ok(startedHtml.includes('adjutant がセッションを始めました'));
  assert.ok(startedHtml.includes('<pre class="pc-notice-full">Start prompt &lt;img src=x onerror=alert(1)&gt;</pre>'));
  assert.ok(!startedHtml.includes('<img'), startedHtml);

  const resumedHtml = personaChatNoticeLineHtml(items[1], { open: false });
  assert.ok(resumedHtml.includes('>replay<'));
  assert.ok(resumedHtml.includes('adjutant がセッションを再開しました'));
  assert.ok(resumedHtml.includes('<pre class="pc-notice-full" hidden>Resume prompt &lt;img src=x onerror=alert(1)&gt;</pre>'));
});

test('a tool run opens the agent header when no agent group is active and keeps following replies grouped', () => {
  const t0 = localSec(2026, 12, 17, 20, 0, 0);

  // prompt -> tool -> tool -> reply
  const afterPrompt = personaChatItems([
    { seq: 1, at: t0, kind: 'prompt', text: 'Fix this', failed: false },
    { seq: 2, at: t0 + 5, kind: 'tool', text: 'Read a.rs', failed: false },
    { seq: 3, at: t0 + 10, kind: 'tool', text: 'Edit a.rs', failed: false },
    { seq: 4, at: t0 + 20, kind: 'reply', text: 'Done.', failed: false },
  ]).filter(i => i.type !== 'day');
  assert.deepEqual(
    afterPrompt.map(i => i.type === 'message' ? ['message', i.speaker, i.grouped] : [i.type, i.speaker ?? null]),
    [
      ['message', 'user', false],
      ['head', 'agent'],
      ['tools', null],
      ['message', 'agent', true],
    ],
  );
  assert.equal(afterPrompt[1].key, 'h:2');
  assert.equal(afterPrompt[1].time, '20:00');
  assert.equal(afterPrompt[2].entries.length, 2);

  // prompt -> notice -> tool -> reply
  const afterNotice = personaChatItems([
    { seq: 10, at: t0, kind: 'prompt', text: 'Check', failed: false },
    { seq: 11, at: t0 + 2, kind: 'notice', notice: 'started', text: 'Start prompt', failed: false },
    { seq: 12, at: t0 + 5, kind: 'tool', text: 'Read b.rs', failed: false },
    { seq: 13, at: t0 + 10, kind: 'reply', text: 'All set.', failed: false },
  ]).filter(i => i.type !== 'day');
  assert.deepEqual(
    afterNotice.map(i => i.type === 'message' ? ['message', i.speaker, i.grouped] : [i.type]),
    [
      ['message', 'user', false],
      ['notice'],
      ['head'],
      ['tools'],
      ['message', 'agent', true],
    ],
  );

  // reply -> tool -> reply (within gapSec): no head, second reply grouped
  const betweenReplies = personaChatItems([
    { seq: 20, at: t0, kind: 'reply', text: 'Checking', failed: false },
    { seq: 21, at: t0 + 10, kind: 'tool', text: 'Read c.rs', failed: false },
    { seq: 22, at: t0 + 20, kind: 'reply', text: 'Checked', failed: false },
  ]).filter(i => i.type !== 'day');
  assert.deepEqual(
    betweenReplies.map(i => i.type === 'message' ? ['message', i.speaker, i.grouped] : [i.type]),
    [
      ['message', 'agent', false],
      ['tools'],
      ['message', 'agent', true],
    ],
  );

  // reply -> tool (> gapSec later) -> reply: opens a new head before the tool run
  const afterGap = personaChatItems([
    { seq: 30, at: t0, kind: 'reply', text: 'Earlier', failed: false },
    { seq: 31, at: t0 + 301, kind: 'tool', text: 'Read d.rs', failed: false },
    { seq: 32, at: t0 + 310, kind: 'reply', text: 'Later', failed: false },
  ]).filter(i => i.type !== 'day');
  assert.deepEqual(
    afterGap.map(i => i.type === 'message' ? ['message', i.speaker, i.grouped] : [i.type]),
    [
      ['message', 'agent', false],
      ['head'],
      ['tools'],
      ['message', 'agent', true],
    ],
  );

  // Head markup has avatar, escaped name and time, and no pc-content.
  const evilPersona = { key: 'file:x', name: 'fox <img src=x>', icon: {} };
  const headHtml = personaChatHeadHtml(afterPrompt[1], { persona: evilPersona });
  assert.ok(headHtml.includes('pc-row pc-msg pc-msg-head pc-agent pc-head-only'));
  assert.ok(headHtml.includes('class="pc-ava"'));
  assert.ok(headHtml.includes('class="pc-author">fox &lt;img src=x&gt;<'));
  assert.ok(headHtml.includes('<time class="pc-time">20:00</time>'));
  assert.ok(!headHtml.includes('<img'), headHtml);
  assert.ok(!headHtml.includes('pc-content'));
});

test('personaChatMe checks the toggle, login, https avatar URL and bad-avatar set', () => {
  const doc = { me: { login: 'OctoCat', avatarUrl: 'https://avatars.githubusercontent.com/u/1' } };
  assert.equal(personaChatMe(doc, false), null);
  assert.equal(personaChatMe(null, true), null);
  assert.equal(personaChatMe({}, true), null);
  assert.equal(personaChatMe({ me: {} }, true), null);
  assert.equal(personaChatMe({ me: { login: '' } }, true), null);
  assert.equal(personaChatMe({ me: { login: '   ' } }, true), null);

  assert.deepEqual(
    { ...personaChatMe(doc, true) },
    { login: 'OctoCat', avatarUrl: 'https://avatars.githubusercontent.com/u/1' },
  );
  assert.deepEqual(
    { ...personaChatMe({ me: { login: 'OctoCat', avatarUrl: 'http://avatars.githubusercontent.com/u/1' } }, true) },
    { login: 'OctoCat', avatarUrl: null },
  );
  assert.deepEqual(
    { ...personaChatMe({ me: { login: 'OctoCat', avatarUrl: 'javascript:alert(1)' } }, true) },
    { login: 'OctoCat', avatarUrl: null },
  );
  assert.deepEqual(
    { ...personaChatMe(doc, true, new Set(['https://avatars.githubusercontent.com/u/1'])) },
    { login: 'OctoCat', avatarUrl: null },
  );
});

test('personaChatListHtml shows the GitHub login and escaped avatar on user rows only, falling back to あなた and the glyph', () => {
  const t0 = localSec(2026, 12, 17, 21, 0, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'prompt', text: 'hello', failed: false },
    { seq: 2, at: t0 + 10, kind: 'reply', text: 'hi back', failed: false },
  ];

  // With login and https avatar: login replaces あなた, img sits over the person glyph, agent row stays untouched.
  const withAvatar = personaChatListHtml({
    entries,
    persona,
    me: { login: 'OctoCat', avatarUrl: 'https://avatars.githubusercontent.com/u/1?v=4&s=64' },
    thinking: true,
  });
  assert.equal((withAvatar.match(/class="pc-author">OctoCat</g) || []).length, 1);
  assert.equal((withAvatar.match(/class="pc-author">きつね</g) || []).length, 1);
  assert.ok(!withAvatar.includes('>あなた<'));
  assert.ok(withAvatar.includes('>person<'));
  assert.equal(
    (withAvatar.match(/<img class="pc-ava-img" src="https:\/\/avatars\.githubusercontent\.com\/u\/1\?v=4&amp;s=64" referrerpolicy="no-referrer" alt="" data-pc-me-img>/g) || []).length,
    1,
  );
  assert.ok(!withAvatar.includes('onerror='));

  // With login and no avatar: login is shown with the person glyph and no img.
  const withoutAvatar = personaChatListHtml({
    entries,
    persona,
    me: { login: 'OctoCat', avatarUrl: null },
  });
  assert.equal((withoutAvatar.match(/class="pc-author">OctoCat</g) || []).length, 1);
  assert.ok(withoutAvatar.includes('>person<'));
  assert.ok(!withoutAvatar.includes('<img'));

  // Without me: あなた and the person glyph, no img.
  const plain = personaChatListHtml({ entries, persona });
  assert.equal((plain.match(/class="pc-author">あなた</g) || []).length, 1);
  assert.ok(plain.includes('>person<'));
  assert.ok(!plain.includes('<img'));

  // HTML characters in login and URL are escaped.
  const evil = personaChatListHtml({
    entries,
    persona,
    me: { login: 'me<script>"&', avatarUrl: 'https://a/x" onerror="alert(1)' },
  });
  assert.ok(evil.includes('class="pc-author">me&lt;script&gt;&quot;&amp;<'));
  assert.ok(!evil.includes('<script>'));
  assert.ok(evil.includes('src="https://a/x&quot; onerror=&quot;alert(1)"'));
  assert.ok(!evil.includes(' onerror="alert(1)"'));
});

test('a bare http(s) address in a reply or in a message the person sent, the pending one included, is a link that opens outside the board', () => {
  const link = '<a href="https://github.com/o/r/issues/1" target="_blank" rel="noopener noreferrer">https://github.com/o/r/issues/1</a>';
  const msg = (speaker, text, extra = {}) => api.personaChatMessageHtml({ speaker, entry: { text }, time: '10:00', ...extra }, { persona });
  assert.ok(msg('agent', 'filed https://github.com/o/r/issues/1.').includes(`${link}.`));
  assert.ok(msg('user', 'look at https://github.com/o/r/issues/1。').includes(`${link}。`));
  assert.ok(msg('user', 'look at https://github.com/o/r/issues/1', { pending: true }).includes(link));
  assert.ok(msg('agent', '`https://github.com/o/r/issues/1`').includes('<code>https://github.com/o/r/issues/1</code>'));
  const unsafe = msg('user', '<b>https://example.com/"onmouseover="x</b>');
  assert.ok(!unsafe.includes('<b>') && !/href="[^"]*"onmouseover/.test(unsafe), unsafe);
});

test('logged messages including continuations can be pinned, pending messages and tools cannot', () => {
  const entries = [
    { seq: 1, at: 123, kind: 'reply', text: '<b>one</b>' },
    { seq: 2, at: 124, kind: 'reply', text: 'two' },
    { seq: 3, at: 125, kind: 'prompt', text: 'three' },
    { seq: 4, at: 126, kind: 'tool', text: 'Read' },
    { seq: 5, at: 127, kind: 'notice', text: 'notification' },
  ];
  const pins = ctx.personaChatParsePins(JSON.stringify(entries));
  const html = personaChatListHtml({ entries, pins, pending: [{ at: 128, text: 'pending' }] });
  assert.equal(pins.size, 3);
  assert.equal((html.match(/data-pc-pin=/g) || []).length, 3);
  assert.match(html, /data-pc-pin="2" aria-pressed="true"/);
  const pane = ctx.personaChatPinsHtml(pins, entries.slice(1), '<agent>');
  assert.doesNotMatch(pane, /<b>|<agent>|data-pin-jump="1"/);
  assert.match(pane, /&lt;b&gt;one/);
  assert.match(pane, /data-pin-jump="2"/);
  assert.equal((pane.match(/data-pin-remove=/g) || []).length, 3);
  const restarted = [{ ...entries[0], text: 'different' }];
  assert.match(personaChatListHtml({ entries: restarted, pins }), /aria-pressed="false"/);
  assert.doesNotMatch(ctx.personaChatPinsHtml(pins, restarted, 'agent'), /data-pin-jump/);
});

test('pins survive reload beyond the chat limit and ignore damaged stored values', () => {
  const entries = Array.from({ length: 510 }, (_, i) => ({ seq: i + 1, at: 1, kind: 'prompt', text: 'same' }));
  const pins = ctx.personaChatParsePins(JSON.stringify([...entries, entries[0], null, { seq: '"', text: 'bad' }]));
  assert.equal(pins.size, 510);
  assert.equal(ctx.personaChatParsePins('{').size, 0);
});

test('pin edits are scoped to the board and session and a failed write leaves the view unchanged', async () => {
  const store = new Map();
  let failed = false;
  const c = vm.createContext({
    window: { addEventListener() {} }, sideToolsRegister() {}, pcRenderList() {}, pcAnnounce() {},
    note() { failed = true; }, pcShell: { pinKey: 'board/a' },
    localStorage: { getItem: k => store.get(k), setItem: (k, v) => store.set(k, v), removeItem: k => store.delete(k) },
    isCoarsePointer: () => false,
  });
  for (const file of ['persona-chat.js', 'pins-side-view.js']) vm.runInContext(read(file), c);
  const entry = { seq: 1, kind: 'prompt', at: 3, text: 'test' };
  await c.pcChangePin(entry, true);
  assert.equal(c.pcReadPins('board/a').size, 1);
  assert.equal(c.pcReadPins('board/b').size, 0);
  assert.equal(c.pcReadPins('other/a').size, 0);
  c.localStorage.setItem = () => { throw Error('quota'); };
  await c.pcChangePin({ ...entry, seq: 2 }, true);
  assert.ok(failed);
  assert.equal(c.pcShell.pins.size, 1);
  await c.pcChangePin(entry, false);
  assert.equal(store.size, 0);
});

test('a reused board worker cannot expose an earlier conversation while the log catches up', () => {
  const key = ctx.personaChatPinKey;
  const saved = { conversation: 'old' };
  const active = { ...saved, agentSession: { sessionId: 'new' } };
  assert.equal(key('board', null, active), null);
  assert.equal(key('board', 'old', active), null);
  assert.equal(key('board', 'old', {}), null);
  assert.equal(key('board', 'old', { conversation: 'new' }), null);
  assert.notEqual(key('board', 'old', saved), key('board', 'new', active));
  assert.notEqual(key('board', 'old', saved), key('other', 'old', saved));
  assert.equal(key('board', 'new', active), key('board', 'new', { conversation: 'new' }));
  assert.doesNotMatch(personaChatListHtml({ entries: [{ seq: 1, at: 1, kind: 'reply', text: 'old' }], pins: null }), /data-pc-pin/);
});

test('Codex can pin a fresh talk-only conversation without enabling pins for a cached or conflicting id', () => {
  const key = ctx.personaChatPinKey;
  const session = { agent: 'codex' };
  const live = { ...session, agentSession: { sessionId: 'thread' } };
  const expected = JSON.stringify(['board', 'thread']);
  assert.equal(key('board', 'thread', live), expected);
  assert.equal(key('board', 'thread', session, 'thread'), expected);
  assert.equal(key('board', 'thread', session), null);
  assert.equal(key('board', 'old', session, 'thread'), null);
  assert.equal(key('board', 'old', live, 'old'), null);
});

test('other saved conversations stay on their board and a queued removal cannot change the current chat', async () => {
  const old = JSON.stringify(['board', 'after-clear']);
  const current = JSON.stringify(['board', 'original']);
  const store = new Map();
  const pending = [];
  const locks = { request(key, edit) { return new Promise(resolve => pending.push(() => resolve(edit()))); } };
  const c = vm.createContext({
    window: { addEventListener() {}, navigator: { locks } }, sideToolsRegister() {}, pcRenderList() {}, pcAnnounce() {},
    pcShell: { pinKey: old }, localStorage: {
      get length() { return store.size; }, key: i => [...store.keys()][i],
      getItem: k => store.get(k), setItem: (k, v) => store.set(k, v), removeItem: k => store.delete(k),
    },
    isCoarsePointer: () => false,
  });
  for (const file of ['persona-chat.js', 'pins-side-view.js']) vm.runInContext(read(file), c);
  const entry = { seq: 1, at: 2, kind: 'prompt', text: 'old' };
  const add = c.pcChangePin(entry, true);
  assert.equal(store.size, 0);
  pending.shift()();
  await add;
  store.set('adj-chat-pins:["different","thread"]', '[]');
  store.set('adj-chat-pins:{', '[]');
  store.set('unrelated', '[]');
  assert.deepEqual([...c.pcOtherPinKeys('board', current)], [old]);
  assert.deepEqual([...c.pcOtherPinKeys('board', old)], []);
  const remove = c.pcChangePin(entry, false, old);
  c.pcShell = { pinKey: current, pins: new Map() };
  const another = c.pcChangePin({ ...entry, seq: 2 }, true, old);
  pending.shift()();
  pending.shift()();
  await Promise.all([remove, another]);
  assert.equal(c.pcShell.pins.size, 0);
  assert.deepEqual([...c.pcReadPins(old).values()].map(e => e.seq), [2]);
});

test('pinned replies render Markdown and pinned prompts render autolinked plain text, with jump in its own button outside the body', () => {
  const xss = '<img src=x onerror=alert(1)>';
  const reply = [
    `**bold** and ${xss}`,
    '',
    '- item one',
    '- item two',
    '',
    '| col | val |',
    '| --- | --- |',
    '| a | b |',
    '',
    '```js',
    'const x = 1;',
    '```',
    '',
    'see https://example.com/reply',
  ].join('\n');
  const prompt = `**raw** ${xss}\nhttps://example.com/prompt`;
  const t0 = localSec(2026, 12, 24, 10, 30, 0);
  const entries = [
    { seq: 1, at: t0, kind: 'reply', text: reply },
    { seq: 2, at: t0 + 10, kind: 'prompt', text: prompt },
  ];
  const pins = ctx.personaChatParsePins(JSON.stringify(entries));
  const pane = ctx.personaChatPinsHtml(pins, [entries[1]], `fox ${xss}`);

  // Reply (not in entries -> stale) is still formatted as Markdown with no jump button.
  assert.match(pane, /<div class="pc-reply-body body">[\s\S]*<b>bold<\/b>[\s\S]*<ul><li>item one<\/li><li>item two<\/li><\/ul>[\s\S]*<table>[\s\S]*<pre><code class="js">const x = 1;<\/code><\/pre>/);
  assert.ok(pane.includes('<a href="https://example.com/reply" target="_blank" rel="noopener noreferrer">https://example.com/reply</a>'));
  assert.doesNotMatch(pane, /data-pin-jump="1"/);

  // Prompt (in entries -> live) stays plain text with autolinks and has its own jump button.
  assert.match(pane, /<div class="pc-prompt-text">\*\*raw\*\* &lt;img src=x onerror=alert\(1\)&gt;\n<a href="https:\/\/example\.com\/prompt" target="_blank" rel="noopener noreferrer">https:\/\/example\.com\/prompt<\/a><\/div>/);
  assert.match(pane, /<button type="button" class="btn-m3-text pc-pin-jump" data-pin-jump="2" aria-label="会話へ（あなた · 12月24日 10:30）" title="会話で表示">会話へ<\/button>/);

  // Escaping holds for reply, prompt and speaker name (including aria-label on a live reply).
  const liveReplyPane = ctx.personaChatPinsHtml(pins, entries, `fox ${xss}`);
  assert.doesNotMatch(liveReplyPane, /<img/);
  assert.ok(liveReplyPane.includes('&lt;img src=x onerror=alert(1)&gt;'));
  assert.match(liveReplyPane, /aria-label="会話へ（fox &lt;img src=x onerror=alert\(1\)&gt; · 12月24日 10:30）"/);

  // No link or block element sits inside any <button>.
  const buttons = [...liveReplyPane.matchAll(/<button\b[^>]*>([\s\S]*?)<\/button>/g)].map(m => m[1]);
  assert.equal(buttons.length, 4);
  for (const inner of buttons) {
    assert.doesNotMatch(inner, /<(?:a|div|p|ul|ol|table|pre|blockquote)\b/i);
  }
});

test('pcPinsMount jumps only from [data-pin-jump] (never from links in the body) and pcPinsSync restores focus', () => {
  const listeners = {};
  const scrolled = [];
  const focused = [];
  let active = null;
  const makeNode = (tag, attrs = {}, extra = {}) => {
    const el = {
      tagName: tag.toUpperCase(),
      attrs,
      dataset: { ...extra.dataset },
      hasAttribute: name => Object.prototype.hasOwnProperty.call(attrs, name),
      getAttribute: name => attrs[name] ?? null,
      focus: opts => { active = el; focused.push([tag, attrs, opts]); },
      closest: sel => extra.closest?.(sel) ?? null,
      querySelectorAll: sel => extra.querySelectorAll?.(sel) ?? [],
    };
    return el;
  };
  const jumpEl = { dataset: { pinJump: '2' } };
  const msgTarget = {
    focus: () => focused.push(['msg-target']),
    closest: () => ({ scrollIntoView: opts => scrolled.push(opts) }),
  };
  const body = {
    innerHTML: '',
    scrollTop: 0,
    contains: el => !!el && el._inBody,
    replaceChildren() {},
    focus: () => { active = body; focused.push(['body']); },
    querySelector: sel => sel === '.qd-body' ? body : body._qs?.(sel) ?? null,
    querySelectorAll: sel => body._qsa?.(sel) ?? [],
  };
  const host = {
    innerHTML: '',
    classList: { add() {} },
    querySelector: sel => {
      if (sel === '.qd-body') return body;
      if (sel === '.pc-pins-manage') return { hidden: false, textContent: '', addEventListener() {} };
      if (sel === '.pc-pins-select') return { hidden: true, value: '', replaceChildren() {}, addEventListener() {}, focus() {} };
      return null;
    },
    addEventListener: (type, fn) => { listeners[type] = fn; },
  };
  let reg = null;
  const strip = { setPresent() {}, setBadge() {}, close() {} };
  const t0 = localSec(2026, 12, 24, 11, 0, 0);
  const entry = { seq: 2, at: t0, kind: 'reply', text: 'see https://example.com/a and https://example.com/b' };
  const entry2 = { seq: 3, at: t0 + 1, kind: 'prompt', text: 'hi' };
  const c = vm.createContext({
    TextEncoder, TextDecoder,
    CSS: { escape: s => String(s) },
    window: { addEventListener() {} },
    document: { get activeElement() { return active; } },
    sideToolsRegister: def => { reg = def; return strip; },
    wk: () => ({ classList: { contains: () => false } }),
    pcEl: () => ({ querySelector: () => msgTarget }),
    pcCacheGet: () => ({ entries: [entry, entry2] }),
    pcShell: { board: 'b', key: 'k', pinKey: 'pk', name: 'きつね', pins: new Map() },
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'pins-side-view.js']) vm.runInContext(read(file), c);
  c.pcShell.pins = c.personaChatParsePins(JSON.stringify([entry]));
  reg.mount(host);
  reg.show({ board: 'b' });

  // Clicking a link inside the formatted body must not trigger jump.
  const linkEl = { tagName: 'A', getAttribute: () => 'https://example.com/a' };
  listeners.click({ target: { closest: sel => sel === 'a' ? linkEl : sel === '.pc-pin-text' ? {} : null } });
  assert.equal(scrolled.length, 0);

  // Clicking the jump button scrolls to the message.
  listeners.click({ target: { closest: sel => sel === '[data-pin-jump]' ? jumpEl : null } });
  assert.deepEqual(scrolled, [{ block: 'start' }]);

  // Focus restoration: jump button, remove button, and link inside .pc-pin-text.
  const id0 = vm.runInContext('personaChatPinId', ctx)(entry);
  const makePinFocus = (tag, attrs, linkIdx = -1) => {
    const item = { dataset: { pinIndex: '0' } };
    const links = [
      { getAttribute: () => 'https://example.com/a' },
      { getAttribute: () => 'https://example.com/b' },
    ];
    const el = {
      _inBody: true,
      tagName: tag.toUpperCase(),
      hasAttribute: name => Object.prototype.hasOwnProperty.call(attrs, name),
      getAttribute: name => attrs[name] ?? null,
      closest: sel => sel === '.pc-pin-item' ? item : sel === '.pc-pin-text' ? { querySelectorAll: () => links } : null,
    };
    if (linkIdx >= 0) links[linkIdx] = el;
    return el;
  };
  const restoredLink = makeNode('a', { href: 'https://example.com/b' });
  const restoredJump = makeNode('button', { 'data-pin-jump': '2' });
  const restoredRemove = makeNode('button', { 'data-pin-remove': '0' });
  body._qs = sel => sel === '[data-pin-index="0"] [data-pin-jump]' ? restoredJump
    : sel === '[data-pin-index="0"] [data-pin-remove]' ? restoredRemove : null;
  body._qsa = sel => sel === '[data-pin-index="0"] .pc-pin-text a' ? [makeNode('a', { href: 'https://example.com/a' }), restoredLink] : [];

  // Re-render with an extra pin added so the HTML changes while preserving id0 at index 0.
  c.pcShell.pins = c.personaChatParsePins(JSON.stringify([entry, entry2]));
  active = makePinFocus('button', { 'data-pin-jump': '2' });
  c.pcPinsSync();
  assert.equal(active, restoredJump);

  // Focus on remove button stays on remove button.
  c.pcShell.pins = c.personaChatParsePins(JSON.stringify([entry]));
  active = makePinFocus('button', { 'data-pin-remove': '0' });
  c.pcPinsSync();
  assert.equal(active, restoredRemove);

  // Focus on the second link stays on the second link.
  c.pcShell.pins = c.personaChatParsePins(JSON.stringify([entry, entry2]));
  active = makePinFocus('a', { href: 'https://example.com/b' }, 1);
  c.pcPinsSync();
  assert.equal(active, restoredLink);

  // When the focused pin is removed, focus falls back to side.body.
  c.pcShell.pins = c.personaChatParsePins(JSON.stringify([entry2]));
  active = makePinFocus('button', { 'data-pin-jump': '2' });
  assert.equal(vm.runInContext('pcPinsSide.ids[0]', c), id0);
  c.pcPinsSync();
  assert.equal(active, body);
});

test('pin buttons centre their icons and reuse the shared glass tokens without altering .m3-icon-button', () => {
  const strip = text => text.replace(/\/\*[\s\S]*?\*\//g, '');
  const chatCss = strip(read('persona-chat.css'));
  const boardCss = strip(read('board.css'));
  const workCss = strip(read('my-work-row-html.css'));
  const ruleOf = (css, selector) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)]
    .find(m => m[1].replace(/\s+/g, ' ').trim() === selector)?.[2] || '';

  const base = ruleOf(chatCss, '.pc-msg .pc-pin, .pc-pin-head > [data-pin-remove]');
  assert.match(base, /width:\s*28px/);
  assert.match(base, /height:\s*28px/);
  assert.match(base, /padding:\s*0/);
  assert.match(base, /justify-content:\s*center/);
  assert.match(base, /border-color:\s*var\(--wk-g-edge\)/);
  assert.match(base, /background:\s*var\(--wk-g-kid\)/);
  assert.doesNotMatch(base, /surface-container-lowest/);

  const icon = ruleOf(chatCss, '.pc-pin .material-symbols-outlined, .pc-pin-head > [data-pin-remove] .material-symbols-outlined');
  assert.match(icon, /font-size:\s*18px/);

  assert.match(
    ruleOf(chatCss, '.pc-msg .pc-pin:hover, .pc-pin-head > [data-pin-remove]:hover'),
    /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) var\(--wk-g-hover\), var\(--wk-g-kid\)\)/,
  );
  assert.match(
    ruleOf(chatCss, '.pc-msg .pc-pin:active, .pc-pin-head > [data-pin-remove]:active'),
    /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) calc\(var\(--wk-g-hover\) \* 2\), var\(--wk-g-kid\)\)/,
  );

  const pressed = ruleOf(chatCss, '.pc-msg .pc-pin[aria-pressed="true"]');
  assert.match(pressed, /color:\s*var\(--md-sys-color-on-secondary-container\)/);
  assert.match(pressed, /border-color:\s*var\(--wk-g-sel-edge\)/);
  assert.match(pressed, /background:\s*var\(--wk-g-sel\)/);
  assert.match(
    ruleOf(chatCss, '.pc-msg .pc-pin[aria-pressed="true"]:hover'),
    /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) var\(--wk-g-hover\), var\(--wk-g-sel\)\)/,
  );
  assert.match(
    ruleOf(chatCss, '.pc-msg .pc-pin[aria-pressed="true"]:active'),
    /background:\s*color-mix\(in srgb, var\(--wk-g-ink\) calc\(var\(--wk-g-hover\) \* 2\), var\(--wk-g-sel\)\)/,
  );

  assert.match(chatCss, /\.pc-msg:not\(:hover\):not\(:focus-within\)\s+\.pc-pin\[aria-pressed="false"\]\s*\{\s*opacity:\s*0;\s*\}/);
  assert.match(workCss, /(?:^|\n):root\s*\{[^}]*--wk-g-kid:/);
  assert.match(workCss, /(?:^|\n):root\s*\{[^}]*--wk-g-sel:/);

  const pinText = ruleOf(chatCss, '.pc-pin-text');
  assert.doesNotMatch(pinText, /white-space:\s*pre-wrap/);
  assert.match(pinText, /min-width:\s*0/);
  assert.match(pinText, /max-width:\s*100%/);
  assert.match(ruleOf(chatCss, '.pc-pin-jump:hover'), /background:\s*var\(--wk-hover\)/);
  assert.match(ruleOf(chatCss, '.pc-pin-jump:focus-visible'), /outline:\s*2px solid var\(--md-sys-color-primary\)/);

  const shared = ruleOf(boardCss, '.m3-icon-button');
  assert.match(shared, /background:\s*var\(--md-sys-color-surface-container-lowest\)/);
  assert.doesNotMatch(shared, /justify-content:/);
});

const worker = { key: 'builtin:2', name: 'すずり', icon: { shape: 'circle', color: 'red' } };
const mailed = (seq, at, extra = {}) => ({
  seq, at, dir: 'toHub', event: 'message', kind: 'done', subject: 'subject', worker: 'task:s/t1', task: 't1', worktree: '/w/wt-a', ...extra,
});

test('the exchange is put in time order beside the conversation, which comes first on the same second', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const talk = [
    { seq: 900, at: t0, kind: 'reply', text: 'one' },
    { seq: 901, at: t0 + 20, kind: 'reply', text: 'two' },
  ];
  // A hand-over is dated before the tab opened, so its `at` can be older than an earlier `seq`.
  const merged = personaChatMergeTimeline(talk, [mailed(1, t0 + 20), mailed(2, t0 + 10), mailed(3, t0 + 30)]);
  assert.deepEqual(merged.map(e => e.x ? `x${e.x.seq}` : `t${e.seq}`), ['t900', 'x2', 't901', 'x1', 'x3']);
});

test('an exchange entry of a way or kind this version does not know is not drawn', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const merged = personaChatMergeTimeline([], [mailed(1, t0, { dir: 'other' }), mailed(2, t0, { event: 'other' }), mailed(3, t0)]);
  assert.deepEqual(merged.map(e => e.x.seq), [3]);
});

test('an exchange entry closes a tool run, ends a speaker group and starts a new day', () => {
  const t0 = localSec(2026, 12, 16, 23, 59, 0);
  const talk = [
    { seq: 1, at: t0, kind: 'reply', text: 'a' },
    { seq: 2, at: t0 + 1, kind: 'tool', text: 'Read' },
    { seq: 3, at: t0 + 3, kind: 'tool', text: 'Edit' },
    { seq: 4, at: t0 + 4, kind: 'reply', text: 'b' },
  ];
  const items = personaChatItems(personaChatMergeTimeline(talk, [mailed(5, t0 + 2), mailed(6, t0 + 120)]));
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'tools', 'exchange', 'head', 'tools', 'message', 'day', 'exchange']);
  assert.equal(items[6].grouped, true, 'the header opened after the exchange carries on');
  assert.equal(items[3].key, 'x:5');
});

test('an exchange bubble holds only a mention of the receiver and the line, all of it escaped', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const exchange = {
    hub: 'hub:s',
    personas: { 'hub:s': persona, 'task:s/t1': worker },
    tasks: { 'task:s/t1': 'Fix the list' },
    entries: [mailed(1, t0, { line: '<b>**done**</b> https://example.com', body: '<script>x</script>' })],
  };
  const html = personaChatListHtml({ persona, exchange });
  assert.ok(html.includes('class="pc-author">すずり<'));
  assert.ok(html.includes('<div class="pc-x-bubble">'
    + '<button type="button" class="pc-x-mention" data-pc-mention="x:1" aria-haspopup="dialog" aria-expanded="false"'
    + ' aria-label="すずり から @きつね 宛てのメッセージの全文を開く">@きつね</button>'
    + '<div class="pc-x-line">&lt;b&gt;**done**&lt;/b&gt; https://example.com</div></div>'));
  // The kind, the task, the subject and the body are the popover's.
  for (const gone of ['完了', 'Fix the list', 'subject', 'script', '全文</span>', '→']) assert.ok(!html.includes(gone), gone);
  assert.ok(!html.includes('<a ') && !html.includes('data-pc-pin') && !html.includes('data-pc-tools'));
});

test('a message with no line shows its subject in the bubble, and one with no body still has its mention', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const exchange = { hub: 'hub:s', personas: {}, entries: [mailed(1, t0, { subject: '<i>sub</i>' })] };
  const html = personaChatListHtml({ persona, exchange });
  assert.ok(html.includes('<div class="pc-x-line">&lt;i&gt;sub&lt;/i&gt;</div>'));
  assert.ok(html.includes('data-pc-mention="x:1"'));
});

test('the popover holds the kind, the task, the subject and the full message, escaped', () => {
  const exchange = {
    hub: 'hub:s',
    personas: { 'hub:s': persona, 'task:s/t1': worker },
    tasks: { 'task:s/t1': 'Fix "the" list' },
  };
  const x = mailed(1, 0, { line: 'ok', subject: '<b>sub</b>', body: '<script>x</script>\n**y** https://example.com' });
  const { label, html } = personaChatExchangePopHtml(x, exchange, (slug, id) => slug === 's' && id === 't1');
  assert.equal(label, 'すずり から きつね へのメッセージ');
  assert.ok(html.includes('<span class="pc-x-pop-kind">完了</span>'));
  assert.ok(html.includes('<button type="button" class="pc-x-pop-task" data-pc-x-task="s/t1">Fix &quot;the&quot; list</button>'));
  assert.ok(html.includes('<div class="pc-x-pop-subject">&lt;b&gt;sub&lt;/b&gt;</div>'));
  assert.ok(html.includes('<div class="pc-x-pop-body">&lt;script&gt;x&lt;/script&gt;\n**y** https://example.com</div>'));
  assert.ok(!html.includes('<a ') && !html.includes('<script>'));
  // A task that cannot be opened from here is only named.
  const plain = personaChatExchangePopHtml(x, exchange, () => false).html;
  assert.ok(plain.includes('<span class="pc-x-pop-task">Fix &quot;the&quot; list</span>') && !plain.includes('data-pc-x-task'));
});

test('the popover names the kind in words, and never shows one it has no word for', () => {
  const kindOf = kind => personaChatExchangePopHtml(mailed(1, 0, { kind }), { hub: 'hub:s', personas: {} }).html;
  const labelled = word => `<span class="pc-x-pop-kind">${word}</span>`;
  assert.ok(kindOf('needs-user').includes(labelled('確認待ち')));
  assert.ok(kindOf('draft-cleanup').includes(labelled('片付けの依頼')));
  for (const kind of ['some-new-kind', 'constructor', undefined]) {
    const html = kindOf(kind);
    assert.ok(html.includes(labelled('連絡')), String(kind));
    if (kind) assert.ok(!html.includes(kind), kind);
  }
});

test('the popover leaves out a subject that says nothing more, and what it does not have', () => {
  const exchange = { hub: 'hub:s', personas: {}, tasks: { 'task:s/t1': 'Fix it' } };
  const pop = extra => personaChatExchangePopHtml(mailed(1, 0, extra), exchange, () => true).html;
  assert.ok(!pop({ dir: 'toWorker', event: 'handover', subject: 'Fix it' }).includes('pc-x-pop-subject'));
  assert.ok(!pop({ dir: 'toWorker', event: 'phase', subject: 'plan', line: 'go' }).includes('pc-x-pop-subject'));
  assert.ok(pop({}).includes('pc-x-pop-subject'));
  assert.ok(!pop({}).includes('pc-x-pop-body'));
  const none = pop({ worker: undefined });
  assert.ok(!none.includes('pc-x-pop-task') && none.includes('pc-x-pop-kind'));
});

test('a worker view of its own draws both ways alike, with the task to open', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const exchange = {
    owner: 'task:s/t1',
    hub: 'hub:s',
    personas: { 'hub:s': persona, 'task:s/t1': worker },
    tasks: { 'task:s/t1': 'Fix it' },
    entries: [mailed(1, t0), mailed(2, t0 + 1, { dir: 'toWorker', kind: undefined, subject: '[question] which?' })],
  };
  const html = personaChatListHtml({ persona: worker, exchange });
  assert.ok(html.includes('pc-x-to-hub') && html.includes('>@きつね</button>'));
  assert.ok(html.includes('pc-x-to-worker') && html.includes('>@すずり</button>'));
  for (const x of exchange.entries) {
    assert.ok(personaChatExchangePopHtml(x, exchange, () => true).html.includes('data-pc-x-task="s/t1"'));
  }
});

test('the popover goes below its mention, else to the side with more room, and stays in the pane', () => {
  const pane = { width: 600, height: 500 };
  const at = (top, extra = {}) => personaChatPopPlace({ pane, anchor: { left: 50, top, bottom: top + 20 }, width: 420, height: 200, ...extra });
  const place = p => ({ ...p });
  assert.deepEqual(place(at(40)), { left: 50, top: 64, maxHeight: 428 });
  assert.deepEqual(place(at(400)), { left: 50, top: 196, maxHeight: 388 });
  // Too long for both: the roomier side, scrolling within it.
  assert.deepEqual(place(at(300, { height: 900 })), { left: 50, top: 8, maxHeight: 288 });
  assert.deepEqual(place(at(100, { height: 900 })), { left: 50, top: 124, maxHeight: 368 });
  // A narrow pane moves it left, down to the margin.
  assert.equal(at(40, { pane: { width: 440, height: 500 } }).left, 12);
  assert.equal(at(40, { pane: { width: 300, height: 500 } }).left, 8);
  // A pane too short for either side is used whole.
  assert.deepEqual(place(at(60, { pane: { width: 600, height: 160 } })), { left: 50, top: 8, maxHeight: 144 });
  // A mention scrolled out of the pane counts as being at its edge.
  assert.deepEqual(place(at(-300)), { left: 50, top: 8, maxHeight: 484 });
  assert.deepEqual(place(at(900)), { left: 50, top: 292, maxHeight: 484 });
});

test('a side with no card is called by its worktree, and the recorded card wins', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const exchange = {
    hub: 'hub:s',
    personas: {},
    entries: [mailed(1, t0, { dir: 'toWorker', event: 'phase', subject: 'plan', line: 'go' })],
  };
  const html = personaChatListHtml({ persona, exchange });
  assert.ok(html.includes('>ハブ<') && html.includes('>@wt-a</button>'));
  assert.ok(personaChatExchangePopHtml(exchange.entries[0], exchange).html.includes('>着手<'));
  exchange.personas['task:s/t1'] = persona;
  exchange.cards = { 'builtin:2': worker };
  exchange.entries[0].workerPersona = 'builtin:2';
  assert.ok(personaChatListHtml({ persona, exchange }).includes('>@すずり</button>'));
});

test('a failed read of the exchange has its own line and hides nothing', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const html = personaChatListHtml({
    persona,
    entries: [{ seq: 1, at: t0, kind: 'reply', text: 'still here' }],
    exchange: { entries: [], personas: {}, hub: '', error: 'boom' },
  });
  assert.ok(html.includes('still here') && html.includes('やり取りを読めませんでした: boom'));
});

test('exchange answers append by seq, replace the names, and start over when the log did', () => {
  const first = personaExchangeMerge(null, { entries: [mailed(3, 10)], last: 3, hub: 'hub:s', personas: {} }, 0);
  const next = personaExchangeMerge(first.state, { entries: [mailed(3, 10), mailed(4, 11)], last: 4, hub: 'hub:s', personas: { 'hub:s': persona } }, 3);
  assert.deepEqual(next.state.entries.map(e => e.seq), [3, 4]);
  assert.equal(next.state.personas['hub:s'], persona);
  assert.equal(personaExchangeMerge(next.state, { entries: [], last: 0 }, 4).reset, true);
});

test('a bubble keeps the name it was written under when its owner is given another persona', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const answer = (entries, owner) => ({
    entries, last: 1, hub: 'hub:s', personas: { 'task:s/t1': owner }, cards: { 'builtin:2': worker }, tasks: {},
  });
  const first = personaExchangeMerge(null, answer([mailed(1, t0, { workerPersona: 'builtin:2' })], worker), 0);
  const second = personaExchangeMerge(first.state, answer([], persona), 1);
  assert.equal(second.reset, false);
  const html = personaChatListHtml({ persona, exchange: second.state });
  assert.ok(html.includes('class="pc-author">すずり<'));
  // An entry with no recorded persona goes by its owner's card.
  const unrecorded = { ...second.state, entries: [mailed(1, t0)] };
  assert.ok(personaChatListHtml({ persona, exchange: unrecorded }).includes('class="pc-author">きつね<'));
});

test('two tasks in one row: an answer for other work starts over, and so does one that would land on nothing', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const of = (entries, owner, last) => ({ entries, owner, last, hub: 'hub:s', personas: {}, cards: {}, tasks: {} });
  const first = personaExchangeMerge(null, of([mailed(1, t0)], 'task:s/t1', 1), 0);
  // The log is the hub's, so `last` only went up.
  assert.equal(personaExchangeMerge(first.state, of([mailed(2, t0)], 'task:s/t2', 2), 1).reset, true);
  const again = personaExchangeMerge(null, of([mailed(2, t0, { worker: 'task:s/t2' })], 'task:s/t2', 2), 0);
  assert.deepEqual(again.state.entries.map(e => e.seq), [2]);
  // What was held was dropped while the request was out.
  assert.equal(personaExchangeMerge(undefined, of([mailed(3, t0)], 'task:s/t2', 3), 2).reset, true);
});

test('a pending prompt takes its place in time and keeps it once the log has the prompt', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const exchange = { hub: 'hub:s', personas: {}, entries: [mailed(1, t0 - 5, { subject: 'older' }), mailed(2, t0 + 1, { subject: 'newer' })] };
  const order = html => ['older', 'my words', 'newer'].map(w => html.indexOf(w));
  const rising = at => at.every((v, i) => v >= 0 && (i === 0 || v > at[i - 1]));
  const row = { id: 1, text: 'my words', at: t0 + 300, afterSeq: 6, serverAt: t0 };
  assert.ok(rising(order(personaChatListHtml({ persona, pending: [row], exchange }))));
  const logged = [{ seq: 7, at: t0 + 30, kind: 'prompt', text: 'my words' }];
  const sentAt = new Map();
  assert.deepEqual(personaChatPrunePending([row], logged, t0 + 331, { onAck: (seq, at) => sentAt.set(seq, at) }), []);
  assert.equal(sentAt.get(7), t0);
  assert.ok(rising(order(personaChatListHtml({ persona, entries: logged, exchange, sentAt }))));
});

test('a sent prompt is placed by when it was sent, pending or logged, and the rest stays in log order', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const exchange = { hub: 'hub:s', personas: {}, entries: [mailed(1, t0 + 15, { subject: 'worker said' })] };
  const order = html => ['my words', 'worker said', 'ran a tool'].map(w => html.indexOf(w));
  const rising = at => at.every((v, i) => v >= 0 && (i === 0 || v > at[i - 1]));
  const tool = { seq: 6, at: t0 + 20, kind: 'tool', text: 'ran a tool' };
  const row = { id: 1, text: 'my words', at: t0 - 300, afterSeq: 6, serverAt: t0 + 10 };
  assert.ok(rising(order(personaChatListHtml({ persona, entries: [tool], pending: [row], exchange }))));
  const entries = [tool, { seq: 7, at: t0 + 30, kind: 'prompt', text: 'my words' }];
  assert.ok(rising(order(personaChatListHtml({ persona, entries, exchange, sentAt: new Map([[7, t0 + 10]]) }))));
  // An earlier turn's text logged late keeps its place in the log.
  const late = [{ seq: 1, at: t0 + 40, kind: 'reply', text: 'first logged' }, { seq: 2, at: t0, kind: 'reply', text: 'older text' }];
  const html = personaChatListHtml({ persona, entries: late });
  assert.ok(html.indexOf('first logged') < html.indexOf('older text'));
});

test('pending matching and placement ignore skewed browser clocks', () => {
  const serverT0 = localSec(2026, 12, 17, 12, 0, 0);
  const exchange = {
    hub: 'hub:s',
    personas: {},
    entries: [mailed(1, serverT0 - 5, { subject: 'before send' }), mailed(2, serverT0 + 5, { subject: 'after send' })],
  };
  const oldPrompt = { seq: 10, at: serverT0 - 10, kind: 'prompt', text: 'ping' };
  const newPrompt = { seq: 11, at: serverT0, kind: 'prompt', text: 'ping' };
  const queuedPrompt = { seq: 12, at: serverT0 + 35, kind: 'prompt', text: 'later' };

  for (const skew of [3, 300, -3, -300]) {
    const browserT0 = serverT0 + skew;
    const row = { id: 1, text: 'ping', at: browserT0, afterSeq: 10, serverAt: serverT0 };
    // An older prompt with the same text before the send never matches, even when the browser clock is behind.
    assert.equal(personaChatPrunePending([row], [oldPrompt], browserT0 + 1).length, 1, `skew ${skew}`);
    // The new prompt matches immediately, even when the browser clock is ahead by seconds or minutes.
    const sentAt = new Map();
    assert.equal(personaChatPrunePending([row], [oldPrompt, newPrompt], browserT0 + 1, {
      onAck: (seq, at) => { if (at != null) sentAt.set(seq, at); },
    }).length, 0, `skew ${skew}`);
    assert.equal(sentAt.get(11), serverT0, `skew ${skew}`);
    // Placed in server time between 'before send' and 'after send' both pending and logged, while the old prompt stays before 'before send'.
    for (const html of [
      personaChatListHtml({ persona, entries: [oldPrompt], pending: [row], exchange }),
      personaChatListHtml({ persona, entries: [oldPrompt, newPrompt], exchange, sentAt }),
    ]) {
      const firstPing = html.indexOf('ping');
      const before = html.indexOf('before send');
      const secondPing = html.indexOf('ping', firstPing + 1);
      const after = html.indexOf('after send');
      assert.ok(firstPing >= 0 && firstPing < before && before < secondPing && secondPing < after,
        `skew ${skew}: ${[firstPing, before, secondPing, after]}`);
    }
    // Queued prompt logged later stays placed at serverT0 (before 'after send').
    const queuedRow = { id: 2, text: 'later', at: browserT0, afterSeq: 11, serverAt: serverT0 };
    const queuedSentAt = new Map();
    assert.equal(personaChatPrunePending([queuedRow], [queuedPrompt], browserT0 + 35, {
      onAck: (seq, at) => { if (at != null) queuedSentAt.set(seq, at); },
    }).length, 0, `skew ${skew}`);
    assert.equal(queuedSentAt.get(12), serverT0, `skew ${skew}`);
    const queuedHtml = personaChatListHtml({ persona, entries: [queuedPrompt], exchange, sentAt: queuedSentAt });
    const qIdx = ['before send', 'later', 'after send'].map(w => queuedHtml.indexOf(w));
    assert.ok(qIdx[0] >= 0 && qIdx[0] < qIdx[1] && qIdx[1] < qIdx[2], `queued skew ${skew}: ${qIdx}`);
    // The 60 s TTL still runs on the browser's own clock.
    assert.equal(personaChatPrunePending([row], [], browserT0 + 59).length, 1, `ttl keep skew ${skew}`);
    assert.equal(personaChatPrunePending([row], [], browserT0 + 60).length, 0, `ttl drop skew ${skew}`);
  }
});

test('a pending row sent before the log is known stays at the end until server time arrives and matches safely', () => {
  const serverT0 = localSec(2026, 12, 17, 12, 0, 0);
  const old = { seq: 1, at: serverT0 - 60, kind: 'prompt', text: 'はい' };
  const fresh = { seq: 2, at: serverT0, kind: 'prompt', text: 'はい' };
  const rowUnknown = { id: 1, text: 'はい', at: serverT0 - 600, afterSeq: null, serverAt: null };
  // Before server time is known, it does not match anything and is placed at the end without using the browser clock.
  assert.equal(personaChatPrunePending([rowUnknown], [old, fresh], serverT0 - 599).length, 1);
  const unknownHtml = personaChatListHtml({
    persona,
    entries: [{ seq: 1, at: serverT0 - 60, kind: 'reply', text: 'earlier reply' }],
    pending: [rowUnknown],
  });
  assert.ok(unknownHtml.indexOf('earlier reply') < unknownHtml.indexOf('はい'));
  // Once server time is known, an old prompt still does not match, while a prompt at or after send time does.
  const rowKnown = { ...rowUnknown, serverAt: serverT0 };
  assert.equal(personaChatPrunePending([rowKnown], [old], serverT0 - 599).length, 1);
  const sentAt = new Map();
  assert.equal(personaChatPrunePending([rowKnown], [old, fresh], serverT0 - 599, {
    onAck: (seq, at) => { if (at != null) sentAt.set(seq, at); },
  }).length, 0);
  assert.equal(sentAt.get(2), serverT0);
});

test('pcFetch learns server clock offset, backfills unknown pending rows, and resets pending cursor on /clear', async () => {
  const serverT0 = localSec(2026, 12, 17, 12, 0, 0);
  // Simulate a browser clock 3 minutes ahead of the server.
  const fakeDate = class extends Date {
    constructor(...args) { super(...args); }
    static now() { return (serverT0 + 180) * 1000; }
  };
  const answers = [];
  const view = vm.createContext({
    TextEncoder, TextDecoder, Date: fakeDate, setTimeout, clearTimeout,
    prefs: {}, wk: () => null, document: { querySelector: () => null }, enc: encodeURIComponent,
    api: () => new Promise(resolve => answers.push(resolve)),
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) vm.runInContext(read(file), view, { filename: file });
  // Push a pending row before any /talk response has landed (afterSeq: null, serverAt: null).
  vm.runInContext(`
    pcPending.set('b/s1', [{ id: 1, text: 'hello', at: ${serverT0 + 180}, afterSeq: null, serverAt: null }]);
    pcFetch('b/s1', 's1', 0);
  `, view);
  answers.shift()({ sessionId: 'old', entries: [], last: 10, now: serverT0 });
  await new Promise(resolve => setImmediate(resolve));
  const afterLoad = vm.runInContext("({ offset: pcClockOffsetSec, serverAt: pcPending.get('b/s1')[0].serverAt })", view);
  assert.equal(afterLoad.offset, -180);
  assert.equal(afterLoad.serverAt, serverT0);

  // Now simulate /clear: sessionId changes and seq restarts at 1.
  vm.runInContext(`
    pcAcked.set('b/s1', new Set([1, 2]));
    pcSentAt.set('b/s1', new Map([[1, ${serverT0 - 10}]]));
    pcPending.set('b/s1', [{ id: 2, text: 'after clear', at: ${serverT0 + 180}, afterSeq: 10, serverAt: ${serverT0} }]);
    pcFetch('b/s1', 's1', 10);
  `, view);
  answers.shift()({ sessionId: 'new', entries: [{ seq: 1, at: serverT0 + 1, kind: 'prompt', text: 'after clear' }], last: 1, now: serverT0 + 1 });
  await new Promise(resolve => setImmediate(resolve));
  const afterReset = vm.runInContext("({ acked: [...(pcAcked.get('b/s1') || [])], sentAt: [...(pcSentAt.get('b/s1') || [])], afterSeq: pcPending.get('b/s1')[0].afterSeq })", view);
  assert.deepEqual(afterReset.acked, []);
  assert.deepEqual(afterReset.sentAt, []);
  assert.equal(afterReset.afterSeq, 0);
});

test('an incremental answer keeps the names and titles that held entries still use, and drops the others', () => {
  const t0 = localSec(2026, 12, 17, 10, 0, 0);
  const answer = (entries, last, extra) => ({ entries, last, hub: 'hub:s', personas: {}, cards: {}, tasks: {}, ...extra });
  const first = personaExchangeMerge(null, answer([mailed(1, t0, { workerPersona: 'builtin:2' })], 1, {
    personas: { 'task:s/t1': worker }, cards: { 'builtin:2': worker }, tasks: { 'task:s/t1': 'Old title' },
  }), 0);
  // The server has trimmed the first entry, so its answer no longer names it.
  const next = personaExchangeMerge(first.state, answer([], 1, { cards: { 'builtin:9': persona } }), 1);
  assert.deepEqual(Object.keys(next.state.cards), ['builtin:2']);
  assert.equal(next.state.personas['task:s/t1'], worker);
  assert.equal(next.state.tasks['task:s/t1'], 'Old title');
  const renamed = personaExchangeMerge(next.state, answer([], 1, { tasks: { 'task:s/t1': 'New title' } }), 1);
  assert.equal(renamed.state.tasks['task:s/t1'], 'New title');
  // Once the page drops the entry too, nothing is kept for it.
  const pushed = personaExchangeMerge(renamed.state, answer([mailed(2, t0, { worker: 'task:s/t2' })], 2), 1, { maxEntries: 1 });
  assert.deepEqual([pushed.state.cards, pushed.state.personas, pushed.state.tasks].map(Object.keys), [[], [], []]);
});

test('a prompt sent before midnight and logged after it is shown on the day it was sent', () => {
  const sent = localSec(2026, 12, 17, 23, 59, 0);
  const exchange = { hub: 'hub:s', personas: {}, entries: [mailed(1, sent + 120)] };
  const logged = { seq: 7, at: sent + 360, kind: 'prompt', text: 'late night words' };
  const entries = [logged, { seq: 8, at: sent + 420, kind: 'reply', text: 'morning' }];
  const items = personaChatItems(personaChatMergeTimeline([{ ...logged, orderAt: sent }, entries[1]], exchange.entries));
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'day', 'exchange', 'message']);
  assert.deepEqual([items[0].label, items[1].time, items[2].label], ['12月17日', '23:59', '12月18日']);
  assert.equal(items[1].entry.at, sent + 360);
  const html = personaChatListHtml({ persona, entries, exchange, sentAt: new Map([[7, sent]]) });
  assert.equal((html.match(/class="pc-day"/g) || []).length, 2);
  assert.ok(html.indexOf('12月17日') < html.indexOf('late night words') && html.indexOf('late night words') < html.indexOf('12月18日'));
});

test('an exchange answer for a key that was evicted leaves nothing behind', async () => {
  const answers = [];
  const view = vm.createContext({
    TextEncoder, TextDecoder, setTimeout, clearTimeout,
    prefs: {}, wk: () => null, document: { querySelector: () => null }, enc: encodeURIComponent,
    api: () => new Promise(resolve => answers.push(resolve)),
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) vm.runInContext(read(file), view, { filename: file });
  const held = () => vm.runInContext('[...pcExchange.keys()]', view);
  const answer = { entries: [], last: 0, personas: {} };
  vm.runInContext("pcCachePut('b/kept', {}); pcExchangeFetch('b/kept', 'kept'); pcCachePut('b/gone', {}); pcExchangeFetch('b/gone', 'gone');", view);
  vm.runInContext("pcCache.delete('b/gone');", view);
  answers.forEach(resolve => resolve(answer));
  await new Promise(resolve => setImmediate(resolve));
  assert.deepEqual([...held()], ['b/kept']);
});

/* The popover's wiring (persona-chat-view.js), over stand-ins for the few elements it reads. */
function popoverView() {
  const listeners = { root: {}, document: {} };
  const timers = [];
  const calls = { opened: [], notes: [] };
  const found = { task: { id: 't1' } };
  let active = null;
  let mentions = [];
  // Not spread into one object: that would copy what an `innerHTML` accessor reads, not the accessor.
  const element = (extra = {}) => Object.defineProperties({
    attrs: {}, style: {}, dataset: {}, scrollTop: 0,
    setAttribute(k, v) { this.attrs[k] = v; },
    getBoundingClientRect: () => ({ left: 0, top: 0, bottom: 20 }),
    focus(options) { active = this; this.focusedWith = options; },
    scrollIntoView(options) { this.revealed = options; },
    contains(node) { return node === this; },
  }, Object.getOwnPropertyDescriptors(extra));
  const taskButton = element({ dataset: { pcXTask: 's/t1' } });
  let popHtml = '';
  let writes = 0;
  const pop = element({
    hidden: true, offsetWidth: 300, offsetHeight: 100, clientHeight: 98, scrollHeight: 98,
    get innerHTML() { return popHtml; },
    set innerHTML(v) { popHtml = v; writes++; this.scrollTop = 0; },
    contains: node => node === pop || node === taskButton,
    querySelector: () => taskButton,
  });
  let listHtml = '';
  const list = element({
    scrollHeight: 1000, clientHeight: 200,
    get innerHTML() { return listHtml; },
    set innerHTML(v) {
      listHtml = v;
      mentions = [...v.matchAll(/data-pc-mention="([^"]+)"/g)].map(m => element({ dataset: { pcMention: m[1] }, closest() { return this; } }));
    },
    contains: node => node === list || mentions.includes(node),
    querySelector: sel => mentions.find(m => sel === `[data-pc-mention="${m.dataset.pcMention}"]`) || null,
    querySelectorAll: () => [],
  });
  const body = element({ clientWidth: 600, clientHeight: 500 });
  const jump = element({ hidden: true });
  const parts = { '.pc-list': list, '.pc-x-pop': pop, '.pc-body': body, '[data-pc-jump]': jump };
  const root = element({
    querySelector: sel => parts[sel] || null,
    querySelectorAll: sel => (sel === '[data-pc-mention]' ? mentions : []),
    addEventListener: (type, fn) => { listeners.root[type] = fn; },
  });
  const view = vm.createContext({
    TextEncoder, TextDecoder, CSS: { escape: v => String(v) },
    setTimeout: fn => timers.push(fn), clearTimeout() {},
    prefs: {}, TOKEN: '', work: { doc: null },
    wk: id => (id === 'wk-term-chat' ? root : null),
    document: { get activeElement() { return active; }, body: {}, addEventListener: (type, fn) => { listeners.document[type] = fn; } },
    state: {}, pcPinsSync() {},
    withPanelState: fn => fn(),
    findPersonaHistoryTask: () => found.task,
    openTaskDetail: (task, opener) => calls.opened.push({ task, opener }),
    note: (...args) => calls.notes.push(args),
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) vm.runInContext(read(file), view, { filename: file });
  const run = code => vm.runInContext(code, view);
  run("pcShell = { key: 'b/k', board: 'b', listHtml: null, stickBottom: true, hasNew: false, pop: null, popHtml: null, press: null };"
    + "pcAvail = { s: null, persona: null }; pcCachePut('b/k', { entries: [], loaded: true });");
  const exchange = {
    hub: 'hub:s', personas: {}, tasks: { 'task:s/t1': 'Fix it' },
    entries: [mailed(1, localSec(2026, 12, 17, 10, 0, 0), { body: 'long' })],
  };
  run('pcExchange').set('b/k', exchange);
  const target = (attr, node) => ({ closest: sel => (sel === attr ? node : null) });
  run('pcRenderList()');
  return {
    run, pop, list, jump, taskButton, found, calls, exchange,
    writes: () => writes,
    active: () => active,
    focusOn: node => { active = node; },
    mention: () => mentions[0],
    open: () => run('pcShell.pop'),
    settle: () => timers.splice(0).forEach(fn => fn()),
    press: () => listeners.root.click({ target: target('[data-pc-mention]', mentions[0]) }),
    clickOn: node => listeners.root.click({ target: target('', node) }),
    pressTask: () => listeners.root.click({ target: target('[data-pc-x-task]', taskButton) }),
    pointerDown: node => listeners.document.pointerdown({ target: node }),
    pointerUp: () => listeners.document.pointerup({}),
    focusOut: (from, to) => listeners.root.focusout({ target: from, relatedTarget: to }),
    escape: () => listeners.root.keydown({ key: 'Escape', preventDefault() {}, stopPropagation() {} }),
  };
}

test('pressing the mention opens the popover, and pressing it again or Escape closes it and gives the focus back', () => {
  const v = popoverView();
  v.press();
  assert.equal(v.open(), 'x:1');
  assert.equal(v.pop.hidden, false);
  assert.equal(v.active(), v.pop);
  assert.equal(v.mention().attrs['aria-expanded'], 'true');
  assert.equal(v.pop.attrs['aria-label'], 'wt-a から ハブ へのメッセージ');
  assert.ok(v.pop.innerHTML.includes('long'));
  for (const close of [v.press, v.escape]) {
    if (!v.open()) v.press();
    close();
    assert.equal(v.open(), null);
    assert.equal(v.pop.hidden, true);
    assert.equal(v.active(), v.mention());
    assert.equal(v.mention().attrs['aria-expanded'], 'false');
  }
});

test('the focus going to the list on the way to the click on the mention does not close the popover before it', () => {
  const v = popoverView();
  v.press();
  v.pointerDown(v.mention());
  v.focusOut(v.pop, v.list);
  assert.equal(v.open(), 'x:1');
  v.pointerUp();
  v.press();
  assert.equal(v.open(), null);
  assert.equal(v.active(), v.mention());
  // Without the press, focus leaving the popover closes it and stays where it went.
  v.press();
  v.focusOn(v.list);
  v.focusOut(v.pop, v.list);
  assert.equal(v.open(), null);
  assert.equal(v.active(), v.list);
});

test('a press outside closes the popover, and the focus goes back to the mention only when the press took it nowhere', () => {
  const v = popoverView();
  v.press();
  v.pointerDown(v.pop);
  assert.equal(v.open(), 'x:1');
  const click = focus => {
    v.pointerDown({ closest: () => null });
    v.focusOn(focus);
    v.pointerUp();
    v.settle();
  };
  click(null);
  assert.equal(v.open(), null);
  assert.equal(v.active(), v.mention());
  // Also when the focus was on the open mention itself.
  v.press();
  v.focusOn(v.mention());
  click(null);
  assert.equal(v.active(), v.mention());
  // A control that took the focus keeps it.
  const control = {};
  v.press();
  click(control);
  assert.equal(v.active(), control);
});

test('a press on the text of a message, which focuses the list, gives the focus back to the mention without scrolling', () => {
  const v = popoverView();
  v.press();
  v.mention().getBoundingClientRect = () => ({ left: 0, top: -60, bottom: -40 });
  v.pointerDown({ closest: () => null });
  v.focusOn(v.list);
  v.pointerUp();
  v.settle();
  assert.equal(v.active(), v.mention());
  assert.equal(v.mention().focusedWith.preventScroll, true);
  assert.equal(v.mention().revealed, undefined);
});

test('a slow tap outside, which focuses the list long after the pointer went down, still gives the focus back', () => {
  const v = popoverView();
  v.press();
  v.pointerDown({ closest: () => null });
  assert.equal(v.open(), null);
  v.settle();
  v.pointerUp();
  v.focusOn(v.list);
  v.settle();
  assert.equal(v.active(), v.mention());
});

test('a press on the open mention dragged off it closes the popover once released', () => {
  const v = popoverView();
  const drag = focus => {
    v.press();
    v.pointerDown(v.mention());
    v.focusOn(focus);
    v.focusOut(v.pop, focus);
    assert.equal(v.open(), 'x:1');
    v.pointerUp();
    // A press released on another element clicks what the two are both in.
    v.clickOn(v.list);
    v.settle();
  };
  drag(v.list);
  assert.equal(v.open(), null);
  assert.equal(v.active(), v.mention());
  const control = {};
  drag(control);
  assert.equal(v.open(), null);
  assert.equal(v.active(), control);
  // With the focus still on the mention, it stays open.
  v.press();
  v.pointerDown(v.mention());
  v.focusOn(v.mention());
  v.pointerUp();
  v.settle();
  assert.equal(v.open(), 'x:1');
});

test('the popover and its mention are left as one: focus moving between them keeps it open, and going elsewhere closes it', () => {
  const v = popoverView();
  v.press();
  v.focusOut(v.pop, v.mention());
  v.focusOut(v.mention(), v.pop);
  // A redraw removes the focused mention and names nowhere.
  v.focusOut(v.mention(), null);
  assert.equal(v.open(), 'x:1');
  v.focusOn(v.jump);
  v.focusOut(v.mention(), v.jump);
  assert.equal(v.open(), null);
  assert.equal(v.active(), v.jump);
});

test('the popover stays open over a redraw, keeping its scroll, and the list holds still under it', () => {
  const v = popoverView();
  v.press();
  v.pop.scrollTop = 40;
  const writes = v.writes();
  // An unchanged poll.
  v.run('pcRenderList()');
  assert.equal(v.writes(), writes);
  assert.equal(v.pop.scrollTop, 40);
  // A new message: the list is drawn again, the mention is a new element.
  v.list.scrollTop = 800;
  const before = v.mention();
  v.exchange.entries.push(mailed(2, localSec(2026, 12, 17, 10, 1, 0)));
  v.run('pcRenderList({ grew: true })');
  assert.notEqual(v.mention(), before);
  assert.equal(v.open(), 'x:1');
  assert.equal(v.mention().attrs['aria-expanded'], 'true');
  assert.equal(v.pop.scrollTop, 40);
  v.list.scrollTop = 100;
  v.list.scrollHeight = 1200;
  v.exchange.entries.push(mailed(3, localSec(2026, 12, 17, 10, 2, 0)));
  v.run('pcRenderList({ grew: true })');
  assert.equal(v.list.scrollTop, 100);
  assert.equal(v.jump.hidden, false);
});

test('a popover whose message is gone closes, and hands the focus it held to the list', () => {
  const v = popoverView();
  v.press();
  v.exchange.entries.length = 0;
  v.run('pcRenderList()');
  assert.equal(v.open(), null);
  assert.equal(v.pop.hidden, true);
  assert.equal(v.active(), v.list);
});

test('the task button opens the detail of the task, which gives the focus back to the mention drawn by then', () => {
  const v = popoverView();
  v.press();
  v.pressTask();
  assert.equal(v.open(), null);
  const [{ task, opener }] = v.calls.opened;
  assert.equal(task, v.found.task);
  v.exchange.entries.push(mailed(2, localSec(2026, 12, 17, 10, 1, 0)));
  v.run('pcRenderList({ grew: true })');
  v.focusOn(null);
  assert.equal(opener.isConnected, true);
  opener.focus();
  assert.equal(v.active(), v.mention());
  // A task gone since the popover was drawn says so and leaves the popover as it is.
  v.press();
  v.found.task = null;
  v.pressTask();
  assert.equal(v.open(), 'x:1');
  assert.equal(v.calls.opened.length, 1);
  assert.equal(v.calls.notes.length, 1);
});

test('closing onto a mention scrolled out of the list scrolls it into view, also when it already holds the focus', () => {
  const v = popoverView();
  v.list.getBoundingClientRect = () => ({ left: 0, top: 0, bottom: 200 });
  for (const close of [v.escape, v.press, v.pressTask]) {
    for (const [top, out] of [[40, false], [-60, true], [400, true]]) {
      v.press();
      v.mention().getBoundingClientRect = () => ({ left: 0, top, bottom: top + 20 });
      v.mention().revealed = undefined;
      v.focusOn(v.mention());
      close();
      assert.equal(v.active(), v.mention());
      assert.equal(v.mention().revealed?.block, out ? 'nearest' : undefined, `top ${top}`);
    }
  }
});

test('the dialog of a task, closing, reveals a mention that is out of view by then', () => {
  const v = popoverView();
  v.list.getBoundingClientRect = () => ({ left: 0, top: 0, bottom: 200 });
  v.press();
  v.pressTask();
  const [{ opener }] = v.calls.opened;
  assert.equal(v.mention().revealed, undefined);
  v.mention().getBoundingClientRect = () => ({ left: 0, top: 400, bottom: 420 });
  opener.focus();
  assert.equal(v.active(), v.mention());
  assert.equal(v.mention().revealed?.block, 'nearest');
});

/* `pcExchangeFetch` of the view, with each `api` call held until the test answers it. */
function exchangeFetcher() {
  const calls = [];
  const renders = [];
  const c = vm.createContext({
    setTimeout, clearTimeout, enc: encodeURIComponent,
    document: { querySelector: () => null, addEventListener: () => {} },
    wk: () => null,
    api: url => new Promise((resolve, reject) => calls.push({ url, resolve, reject })),
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) vm.runInContext(read(file), c);
  vm.runInContext('pcRenderList = opts => noteRender(opts)', Object.assign(c, { noteRender: opts => renders.push(opts) }));
  const run = code => vm.runInContext(code, c);
  const tick = () => new Promise(resolve => setImmediate(resolve));
  return { calls, renders, run, tick };
}

const exchangeAnswer = (seqs, owner) => ({ entries: seqs.map(seq => ({ seq, at: seq })), last: seqs.at(-1), owner });

async function heldExchange() {
  const f = exchangeFetcher();
  f.run(`pcShell = { key: 'k' }; pcCache.set('k', {}); pcExchangeFetch('k', 's')`);
  f.calls[0].resolve(exchangeAnswer([1, 2], 'a'));
  await f.tick();
  // Another owner: what is held does not follow on.
  f.run(`pcExchangeFetch('k', 's')`);
  f.calls[1].resolve(exchangeAnswer([2], 'b'));
  await f.tick();
  return f;
}
const heldSeqs = f => [...f.run(`pcExchange.get('k').entries.map(e => e.seq)`)];

test('an exchange that is read again from the start stays on screen until the answer lands', async () => {
  const f = await heldExchange();
  assert.deepEqual(f.calls.map(c => c.url.split('after=')[1]), ['0', '2', '0']);
  assert.deepEqual(heldSeqs(f), [1, 2]);
  assert.equal(f.renders.length, 1, 'nothing is drawn for the reset itself');
  f.calls[2].resolve(exchangeAnswer([1, 2], 'b'));
  await f.tick();
  assert.equal(f.renders.at(-1).grew, false, 'a refill is not a new message');
  assert.equal(f.calls.length, 3, 'a read from the start never asks for another');
});

test('a failed read from the start drops what no longer follows on, and a risen last counts as growth', async () => {
  const f = await heldExchange();
  f.calls[2].reject(new Error('boom'));
  await f.tick();
  assert.deepEqual(heldSeqs(f), []);
  assert.equal(f.run(`pcExchange.get('k').error`), 'boom');
  f.run(`pcExchangeFetch('k', 's')`);
  assert.ok(f.calls[3].url.endsWith('after=0'), 'the next poll reads from the start');
  f.calls[3].resolve(exchangeAnswer([2], 'b'));
  await f.tick();

  const risen = await heldExchange();
  risen.calls[2].resolve(exchangeAnswer([2, 3], 'b'));
  await risen.tick();
  assert.deepEqual(heldSeqs(risen), [2, 3]);
  assert.equal(risen.renders.at(-1).grew, true);
});

test('a key dropped while the exchange is read from the start leaves nothing behind', async () => {
  const f = await heldExchange();
  f.run(`pcCache.delete('k'); pcExchange.delete('k')`);
  f.calls[2].resolve(exchangeAnswer([2], 'b'));
  await f.tick();
  assert.equal(f.run(`pcExchange.has('k') || pcExInFlight.has('k')`), false);
});

test('an exchange answer from another hub\'s log starts over', () => {
  const held = personaExchangeMerge(null, { ...exchangeAnswer([1, 2], 'worker:a'), hub: 'hub:one' }).state;
  assert.equal(personaExchangeMerge(held, { ...exchangeAnswer([3], 'worker:a'), hub: 'hub:two' }, 2).reset, true);
  assert.equal(personaExchangeMerge(held, { ...exchangeAnswer([3], 'worker:a'), hub: 'hub:one' }, 2).reset, false);
});

test('an exchange of another hub is taken off the screen before it is read from the start', async () => {
  const f = exchangeFetcher();
  f.run(`pcShell = { key: 'k' }; pcCache.set('k', {}); pcExchangeFetch('k', 's')`);
  f.calls[0].resolve({ ...exchangeAnswer([1, 2], 'a'), hub: 'hub:one' });
  await f.tick();
  f.run(`pcExchangeFetch('k', 's')`);
  f.calls[1].resolve({ ...exchangeAnswer([3], 'a'), hub: 'hub:two' });
  await f.tick();
  assert.deepEqual(heldSeqs(f), []);
  assert.ok(f.calls[2].url.endsWith('after=0'));
  f.calls[2].resolve({ ...exchangeAnswer([1, 3], 'a'), hub: 'hub:two' });
  await f.tick();
  assert.deepEqual(heldSeqs(f), [1, 3]);
});

/* The class list of each folded line in `html`, in order. */
const toolRowClasses = html => [...html.matchAll(/<div class="(pc-row pc-tools[^"]*)"[^>]*>/g)].map(m => m[1].split(' '));
const toneClasses = classes => classes.filter(c => c.startsWith('pc-tone-'));

test('each kind of folded line carries its tone class, other notices none, and a failure only the failed mark', () => {
  const t0 = localSec(2026, 12, 17, 20, 0, 0);
  const task = status => `<task-notification>\n<status>${status}</status>\n</task-notification>`;
  const rowsOf = entries => toolRowClasses(personaChatListHtml({ entries, persona }));
  const toneOf = entry => rowsOf([{ seq: 1, at: t0, failed: false, ...entry }]).map(toneClasses);

  assert.deepEqual(toneOf({ kind: 'tool', text: 'Read a' }), [['pc-tone-tool']]);
  assert.deepEqual(rowsOf([
    { seq: 1, at: t0, kind: 'tool', text: 'Read a', failed: false },
    { seq: 2, at: t0 + 1, kind: 'tool', text: 'Edit a', failed: false },
  ]).map(toneClasses), [['pc-tone-tool']]);
  assert.deepEqual(toneOf({ kind: 'notice', text: task('completed') }), [['pc-tone-task']]);
  assert.deepEqual(toneOf({ kind: 'notice', text: '<agent-message from="a">x</agent-message>' }), [['pc-tone-agent']]);
  for (const entry of [
    { kind: 'notice', notice: 'started', text: 'go' },
    { kind: 'notice', notice: 'resumed', text: 'go' },
    { kind: 'notice', text: task('paused') },
    { kind: 'notice', text: 'Custom runtime notice' },
  ]) assert.deepEqual(toneOf(entry), [[]], JSON.stringify(entry));

  const failedRows = [
    ...rowsOf([{ seq: 1, at: t0, kind: 'tool', text: 'x', failed: true }]),
    ...rowsOf([
      { seq: 1, at: t0, kind: 'tool', text: 'x', failed: false },
      { seq: 2, at: t0 + 1, kind: 'tool', text: 'y', failed: true },
    ]),
    ...rowsOf([{ seq: 1, at: t0, kind: 'notice', text: task('failed'), failed: false }]),
    ...rowsOf([{ seq: 1, at: t0, kind: 'notice', text: task('killed'), failed: false }]),
  ];
  assert.equal(failedRows.length, 4);
  for (const classes of failedRows) {
    assert.ok(classes.includes('pc-tools-failed'), classes.join(' '));
    assert.deepEqual(toneClasses(classes), []);
  }

  const unknown = personaChatNoticeLineHtml({ key: 'n:1', entry: { text: '' }, failed: false, tone: 'x" onclick="y' });
  assert.deepEqual(toolRowClasses(unknown).map(toneClasses), [[]], 'only the known tones become a class');
});

const stripCssComments = css => css.replace(/\/\*[\s\S]*?\*\//g, '');
const cssRules = css => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)]
  .map(m => ({ selector: m[1].replace(/\s+/g, ' ').trim(), body: m[2] }));

test('the app swaps only the fill under the folded lines, so their tint stays', () => {
  const rules = cssRules(stripCssComments(read('app-shell.css')));
  for (const r of rules) {
    if (/\.pc-tools-(line|btn)/.test(r.selector)) assert.doesNotMatch(r.body, /background/, r.selector);
  }
  const chat = rules.find(r => r.selector === '[data-shell="app"] .wk-term-chat');
  assert.match(chat.body, /--pc-line-fill:\s*var\(--app-veil\);/);
  assert.match(chat.body, /--pc-line-fill-hover:\s*linear-gradient\(var\(--app-veil\) 0 0\), var\(--app-veil\);/);
});

test('the text of a tinted line keeps its contrast, in a browser and over the translucent app window', () => {
  const tokens = stripCssComments(read('tokens.css'));
  const chatCss = stripCssComments(read('persona-chat.css'));
  const shellCss = stripCssComments(read('app-shell.css'));

  const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16));
  const mix = (top, alpha, under) => top.map((v, i) => v * alpha + under[i] * (1 - alpha));
  const luminance = color => color
    .map(v => v / 255)
    .map(v => v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)
    .reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
  const contrast = (a, b) => {
    const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
    return (hi + 0.05) / (lo + 0.05);
  };

  const tint = Number(chatCss.match(/--pc-tint:\s*color-mix\(in srgb, var\(--pc-tone\) ([\d.]+)%/)[1]) / 100;
  const veil = Number(shellCss.match(/--app-veil:\s*color-mix\(in srgb, var\(--md-sys-color-on-surface\) ([\d.]+)%/)[1]) / 100;
  const toneTokens = [...chatCss.matchAll(/--pc-tone-(\w+):\s*var\((--md-sys-color-[\w-]+)\)/g)].map(m => [m[1], m[2]]);
  assert.deepEqual(toneTokens.map(t => t[0]), ['tool', 'task', 'agent', 'failed']);

  for (const theme of ['light', 'dark']) {
    const block = cssRules(tokens).find(r => r.selector === `:root[data-theme="${theme}"]`).body;
    const color = name => rgb(block.match(new RegExp(`${name}:\\s*(#[0-9a-fA-F]{6})\\b`))[1]);
    const surface = color('--md-sys-color-surface');
    const ink = color('--md-sys-color-on-surface');
    const onVeils = (base, count) => count ? onVeils(mix(ink, veil, base), count - 1) : base;

    for (const [tone, token] of toneTokens) {
      const hue = color(token);
      const text = color(tone === 'failed' ? token : '--md-sys-color-on-surface-variant');
      const tinted = fill => mix(hue, tint, fill);
      const at = `${theme} ${tone}`;

      for (const [where, fill] of [
        ['browser', color('--md-sys-color-surface-container-low')],
        ['browser hover', color('--md-sys-color-surface-container')],
        ['app', onVeils(surface, 1)],
        ['app hover', onVeils(surface, 2)],
      ]) {
        const ratio = contrast(text, tinted(fill));
        assert.ok(ratio >= 4.5, `${at}, ${where}: ${ratio.toFixed(2)}`);
      }

      // What is behind a translucent window is unknown, so the tint is held against the same line without it.
      // 0.3 is the least the app's opacity slider takes.
      for (const alpha of [0.3, 0.8]) {
        for (const behind of [[0, 0, 0], [255, 255, 255]]) {
          for (const veils of [1, 2]) {
            const fill = onVeils(mix(surface, alpha, behind), veils);
            const kept = contrast(text, tinted(fill)) / contrast(text, fill);
            assert.ok(kept >= 0.85, `${at}, ${veils} veil(s) at ${alpha} over ${behind}: ${kept.toFixed(3)}`);
          }
        }
      }
    }
  }
});

test('composer placeholder, enterkeyhint, and Enter key follow pointer: coarse dynamically', async () => {
  assert.equal(personaChatEnterKeyHint(false), 'send');
  assert.equal(personaChatEnterKeyHint(true), 'enter');
  assert.equal(personaChatPlaceholder('きつね', false), 'きつね にメッセージを送る… (Enter で送信 / Shift+Enter で改行)');
  assert.equal(personaChatPlaceholder('きつね', true), 'きつね にメッセージを送る… (Enter で改行 / 送信ボタンで送信)');

  // Shell HTML uses the current matchMedia('(pointer: coarse)') value.
  for (const coarse of [false, true]) {
    const c = vm.createContext({
      TextEncoder, TextDecoder,
      matchMedia: query => ({ matches: coarse && query === '(pointer: coarse)' }),
    });
    for (const file of ['util.js', 'persona.js', 'persona-chat.js']) vm.runInContext(read(file), c, { filename: file });
    const html = vm.runInContext("personaChatShellHtml({ persona: { name: 'きつね', icon: {} }, key: 'b/s', id: 'pc' })", c);
    assert.ok(html.includes(`enterkeyhint="${coarse ? 'enter' : 'send'}"`), `coarse=${coarse}: ${html}`);
    assert.ok(html.includes(`placeholder="${coarse ? 'きつね にメッセージを送る… (Enter で改行 / 送信ボタンで送信)' : 'きつね にメッセージを送る… (Enter で送信 / Shift+Enter で改行)'}"`), `coarse=${coarse}`);
  }

  // View wiring: keydown reads pointer: coarse on each press, IME guards still hold, and media changes update the textarea.
  let coarse = false;
  let onMediaChange = null;
  let sends = 0;
  const media = {
    get matches() { return coarse; },
    addEventListener(type, fn) { if (type === 'change') onMediaChange = fn; },
  };
  const attrs = {};
  const box = {
    value: 'hello',
    disabled: false,
    placeholder: '',
    isConnected: true,
    matches: sel => sel === '.pc-input',
    getAttribute: k => (k in attrs ? attrs[k] : null),
    setAttribute: (k, v) => { attrs[k] = v; },
  };
  const sendBtn = { disabled: false, title: '送る' };
  const listeners = {};
  const root = {
    querySelector: sel => (sel === '.pc-input' ? box : sel === '[data-pc-send]' ? sendBtn : null),
    addEventListener: (type, fn) => { listeners[type] = fn; },
  };
  const view = vm.createContext({
    TextEncoder, TextDecoder, setTimeout, clearTimeout,
    matchMedia: query => (query === '(pointer: coarse)' ? media : { matches: false, addEventListener() {} }),
    prefs: {}, wk: id => (id === 'wk-term-chat' ? root : null),
    document: { addEventListener() {} },
    workSending: false,
    workSendBody: v => v,
    workSendCore: async () => { sends++; return { went: true, entered: true }; },
    workSendDrafts: new Map(),
    note() {},
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) vm.runInContext(read(file), view, { filename: file });
  vm.runInContext("pcShell = { key: 'b/s', board: 'b', sessionId: 's', draftKey: 'b/s', name: 'きつね' }; pcSyncComposerHint(); pcSyncSend = () => {}; pcRenderList = () => {};", view);

  assert.equal(box.placeholder, 'きつね にメッセージを送る… (Enter で送信 / Shift+Enter で改行)');
  assert.equal(box.getAttribute('enterkeyhint'), 'send');

  const press = (over = {}) => {
    const e = {
      key: 'Enter', shiftKey: false, altKey: false, isComposing: false, keyCode: 13,
      target: box, prevented: false,
      preventDefault() { this.prevented = true; },
      stopPropagation() {},
      ...over,
    };
    listeners.keydown(e);
    return e;
  };

  // Fine pointer: plain Enter prevents default and sends; Shift+Enter, Alt+Enter, and IME Enter do not.
  assert.equal(press().prevented, true);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(sends, 1);

  assert.equal(press({ shiftKey: true }).prevented, false);
  assert.equal(press({ altKey: true }).prevented, false);
  assert.equal(press({ isComposing: true }).prevented, false);
  assert.equal(press({ keyCode: 229 }).prevented, false);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(sends, 1);

  // Switch to coarse pointer live: Enter is no longer prevented or sent, and the change listener updates hints.
  coarse = true;
  assert.equal(press().prevented, false);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(sends, 1);

  assert.equal(typeof onMediaChange, 'function');
  onMediaChange();
  assert.equal(box.placeholder, 'きつね にメッセージを送る… (Enter で改行 / 送信ボタンで送信)');
  assert.equal(box.getAttribute('enterkeyhint'), 'enter');

  // Switch back to fine pointer: Enter sends again and hints revert.
  coarse = false;
  onMediaChange();
  assert.equal(box.placeholder, 'きつね にメッセージを送る… (Enter で送信 / Shift+Enter で改行)');
  assert.equal(box.getAttribute('enterkeyhint'), 'send');
  assert.equal(press().prevented, true);
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(sends, 2);
});

test('prompt suggestion helpers only allow empty idle Claude sessions and never accept during IME composition', () => {
  assert.equal(api.personaChatNormalizeSuggestion('  Run cargo test  '), 'Run cargo test');
  assert.equal(api.personaChatNormalizeSuggestion(''), '');
  assert.equal(api.personaChatNormalizeSuggestion(null), '');
  assert.equal(api.personaChatNormalizeSuggestion('bad\0text'), '');

  assert.equal(api.personaChatSuggestionEligible({ agent: 'claude', present: true, state: 'done', why: '', draft: '' }), true);
  assert.equal(api.personaChatSuggestionEligible({ agent: 'agy', present: true, state: 'done', why: '', draft: '' }), false);
  assert.equal(api.personaChatSuggestionEligible({ agent: 'claude', present: false, state: 'done', why: '', draft: '' }), false);
  assert.equal(api.personaChatSuggestionEligible({ agent: 'claude', present: true, state: 'working', why: '', draft: '' }), false);
  assert.equal(api.personaChatSuggestionEligible({ agent: 'claude', present: true, state: 'permission', why: '', draft: '' }), false);
  assert.equal(api.personaChatSuggestionEligible({ agent: 'claude', present: true, state: 'done', why: 'blocked', draft: '' }), false);
  assert.equal(api.personaChatSuggestionEligible({ agent: 'claude', present: true, state: 'done', why: '', draft: 'draft' }), false);

  assert.equal(api.personaChatAcceptSuggestion('', 'Add a test', { composing: false }), 'Add a test');
  assert.equal(api.personaChatAcceptSuggestion('existing draft', 'Add a test', { composing: false }), null);
  assert.equal(api.personaChatAcceptSuggestion('', 'Add a test', { composing: true }), null);
  assert.equal(api.personaChatAcceptSuggestion('', '', { composing: false }), null);

  const shell = personaChatShellHtml({ persona, key: 'b/w', id: 'pc' });
  assert.ok(shell.includes('data-pc-suggest'), 'shell includes touch suggestion button');
  assert.ok(shell.includes('class="pc-suggest" data-pc-suggest hidden>'), 'suggestion button starts hidden');
});

test('in-flight suggestion response is dropped after pcInvalidateSuggestion and Tab respects IME composition', async () => {
  const listeners = {};
  const attrs = {};
  let resolveApi;
  const label = { textContent: '' };
  const btn = {
    hidden: true,
    title: '',
    setAttribute(k, v) { attrs[k] = v; },
    removeAttribute(k) { delete attrs[k]; },
    querySelector: sel => (sel === '.pc-suggest-text' ? label : null),
  };
  const box = {
    value: '',
    disabled: false,
    placeholder: '',
    sel: null,
    matches: sel => sel === '.pc-input',
    focus() {},
    setSelectionRange(a, b) { this.sel = [a, b]; },
    getAttribute: k => attrs[k] || null,
    setAttribute(k, v) { attrs[k] = v; },
    classList: { toggle() {} },
  };
  const root = {
    addEventListener(type, fn) { listeners[type] = fn; },
    querySelector: sel => (sel === '.pc-input' ? box : sel === '[data-pc-suggest]' ? btn : null),
  };
  const view = vm.createContext({
    TextEncoder, TextDecoder, setTimeout, clearTimeout,
    prefs: { sessionChat: true },
    work: { doc: {} },
    workTerm: { board: 'b', sessionId: 'w1', term: {} },
    workSendDrafts: new Map(),
    workSending: false,
    workSendWhy: () => '',
    workAskEl: () => null,
    state: {},
    restingState: () => 'done',
    wk: id => (id === 'wk-term-chat' ? root : null),
    document: { hidden: false, addEventListener() {} },
    enc: encodeURIComponent,
    matchMedia: () => ({ matches: false }),
    api: () => new Promise(resolve => { resolveApi = resolve; }),
  });
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'persona-chat-view.js']) {
    vm.runInContext(read(file), view, { filename: file });
  }
  vm.runInContext(`
    pcShell = { key: 'b/w1', sessionId: 'w1', draftKey: 'b/w1', name: 'きつね', suggestion: '', suggestionReq: 0, suggestionInFlight: false };
    pcAvail = { s: { agent: 'claude', present: true, agentSession: { status: 'done' } }, prompt: null, merged: null, permission: false };
    pcSuggestionFetch();
  `, view);
  assert.equal(typeof resolveApi, 'function');

  // Sending/typing invalidates the in-flight request so its late response is ignored.
  vm.runInContext('pcInvalidateSuggestion(pcShell);', view);
  resolveApi({ suggestion: 'stale suggestion' });
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(vm.runInContext('pcShell.suggestion', view), '');

  // Tab accepts only when not composing and composer is empty.
  vm.runInContext("pcSetSuggestion('Add a test');", view);
  const pressTab = (over = {}) => {
    const e = {
      key: 'Tab', shiftKey: false, ctrlKey: false, altKey: false, metaKey: false,
      isComposing: false, keyCode: 9, target: box, prevented: false,
      preventDefault() { this.prevented = true; },
      ...over,
    };
    listeners.keydown(e);
    return e;
  };
  assert.equal(pressTab({ isComposing: true }).prevented, false);
  assert.equal(box.value, '');
  assert.equal(pressTab().prevented, true);
  assert.equal(box.value, 'Add a test');
  assert.equal(vm.runInContext('pcShell.suggestion', view), '');
  // With no suggestion left, Tab is not intercepted.
  assert.equal(pressTab().prevented, false);
});

test('unread divider renders once before the first unseen message and tags rows with seen attributes', () => {
  const entries = [
    { seq: 1, at: 1000, kind: 'prompt', text: 'old prompt' },
    { seq: 2, at: 1010, kind: 'reply', text: 'old reply' },
    { seq: 3, at: 1020, kind: 'tool', text: 'Bash: test' },
    { seq: 4, at: 1025, kind: 'reply', text: 'new reply' },
  ];
  const html = personaChatListHtml({ entries, persona, unreadLine: { kind: 'talk', seq: 3 } });
  const dividerAt = html.indexOf('data-pc-unread');
  assert.ok(dividerAt > -1, 'unread divider should be rendered');
  assert.ok(html.indexOf('old reply') < dividerAt, 'old reply precedes divider');
  assert.ok(dividerAt < html.indexOf('Bash: test'), 'divider precedes first unseen tool');
  assert.equal((html.match(/data-pc-unread/g) || []).length, 1, 'divider appears only once');
  assert.ok(html.includes('data-pc-seen-talk="1"'), 'talk rows carry data-pc-seen-talk');
  assert.ok(html.includes('data-pc-seen-talk="3"'), 'tool row carries data-pc-seen-talk');
  assert.ok(html.includes('data-pc-seen-talk="4"'), 'reply row carries data-pc-seen-talk');
});

test('personaChatFirstUnreadKey ignores everything when no cursor exists and finds talk or exchange entries otherwise', () => {
  const c = vm.createContext({});
  for (const file of ['util.js', 'persona.js', 'persona-chat.js', 'my-work-seen.js']) {
    vm.runInContext(fs.readFileSync(path.join(__dirname, '..', file), 'utf8'), c, { filename: file });
  }
  const combined = [
    { seq: 1, at: 100, kind: 'prompt', text: 'a' },
    { kind: 'exchange', at: 105, x: { seq: 7, at: 105 } },
    { seq: 2, at: 110, kind: 'reply', text: 'b' },
  ];
  assert.equal(c.personaChatFirstUnreadKey(combined, null, 't1'), null);
  assert.deepEqual(JSON.parse(JSON.stringify(c.personaChatFirstUnreadKey(combined, { at: 100, talkId: 't1', seq: 1, exAt: 100 }, 't1'))),
    { kind: 'exchange', seq: 7 });
  assert.deepEqual(JSON.parse(JSON.stringify(c.personaChatFirstUnreadKey(combined, { at: 100, talkId: 't1', seq: 1, exAt: 105, exSeq: 7 }, 't1'))),
    { kind: 'talk', seq: 2 });
});

test('reopening a cached chat waits for fresh /talk and /exchange before resolving unreadLine or marking read, and never marks read on failure', async () => {
  const flush = () => new Promise(r => setImmediate(r));
  let markReads = 0;
  let savedCursor = null;
  let talkHandlers = [];
  let exHandlers = [];
  const makeEl = (tag = 'div') => ({
    tagName: tag.toUpperCase(),
    dataset: {},
    style: {},
    hidden: false,
    disabled: false,
    value: '',
    innerHTML: '',
    scrollTop: 0,
    scrollHeight: 400,
    clientHeight: 400,
    attributes: new Map(),
    classList: { toggle() {}, add() {}, remove() {}, contains: () => false },
    setAttribute(k, v) { this.attributes.set(k, v); },
    getAttribute(k) { return this.attributes.get(k) ?? null; },
    removeAttribute(k) { this.attributes.delete(k); },
    toggleAttribute() {},
    hasAttribute: () => false,
    closest: () => null,
    contains: () => false,
    focus() {},
    addEventListener() {},
    querySelector: () => null,
    querySelectorAll: () => [],
    getBoundingClientRect: () => ({ top: 0, bottom: 400, left: 0, right: 400, height: 400, width: 400 }),
  });
  const listeners = {};
  const listEl = makeEl('div');
  const pcNode = makeEl('section');
  pcNode.dataset.key = 'b/s1';
  const root = makeEl('div');
  root.addEventListener = (type, fn) => { listeners[type] = fn; };
  root.querySelector = sel => {
    if (sel === '.pc') return pcNode;
    if (sel === '.pc-list') return listEl;
    if (sel === '.pc-input') return makeEl('textarea');
    if (sel === '[data-pc-send]') return makeEl('button');
    if (sel === '[data-pc-unread]') return makeEl('div');
    return null;
  };
  const ctx = vm.createContext({
    console, setTimeout, clearTimeout, URL, Map, Set, Date, Math, JSON, Number, String, Boolean, Array, Object,
    Promise, Error,
    TOKEN: '',
    prefs: { sessionChat: true, sessionOpensIn: 'chat', personaChatGithub: false },
    work: { doc: { now: 200 }, open: { nwo: 'acme/r', id: 'b/t1', nav: 'b/t1', at: 200 } },
    workTerm: { board: 'b', sessionId: 's1', term: { fit() {}, focus() {} }, ended: null },
    workSendDrafts: new Map(),
    workSending: false,
    workSendWhy: () => '',
    workAskEl: () => null,
    workServerNow: () => 200,
    workSurfaceVisible: () => true,
    workChatSeenOfOpen: () => savedCursor,
    workWriteChatSeen: (_nwo, patches) => {
      for (const [, p] of patches) {
        savedCursor = ctx.workChatSeenMerge(savedCursor ? { 'b/t1': savedCursor } : {}, 'b/t1', p)['b/t1'];
      }
    },
    workMarkOpenRead: () => { markReads++; },
    state: { now: 200 },
    stateNow: () => ({ now: 200 }),
    restingState: () => 'done',
    sessionState: () => 'done',
    STATE_LABEL: { done: '待機中' },
    isCoarsePointer: () => false,
    personaChatCoarsePointer: () => false,
    pcReadPins: () => new Map(),
    pcPinsSync: () => {},
    enc: encodeURIComponent,
    wk: id => (id === 'wk-term-chat' ? root : null),
    document: { hidden: false, visibilityState: 'visible', activeElement: null, addEventListener() {}, querySelector: () => null },
    CSS: { escape: s => s },
    api: url => new Promise((resolve, reject) => {
      if (url.includes('/talk')) talkHandlers.push({ resolve, reject });
      else if (url.includes('/exchange')) exHandlers.push({ resolve, reject });
      else resolve({});
    }),
  });
  for (const file of ['util.js', 'persona.js', 'my-work-seen.js', 'persona-chat.js', 'persona-chat-view.js']) {
    vm.runInContext(fs.readFileSync(path.join(__dirname, '..', file), 'utf8'), ctx, { filename: file });
  }
  const openChat = () => ctx.drawPersonaChat({
    sel: { row: { persona: { key: 'k', name: 'きつね' } } },
    s: { id: 's1', present: true, agentSession: { status: 'done', updatedAt: 190 } },
  });

  // 1. First visit: resolves only once BOTH /talk and /exchange finish.
  openChat();
  assert.equal(vm.runInContext('pcShell.unreadResolved', ctx), false);
  assert.equal(markReads, 0);
  talkHandlers.shift().resolve({ sessionId: 'talk-1', last: 1, entries: [{ seq: 1, at: 100, kind: 'reply', text: 'first' }], now: 100 });
  await flush();
  assert.equal(vm.runInContext('pcShell.unreadResolved', ctx), false);
  assert.equal(markReads, 0);
  exHandlers.shift().resolve({ entries: [], last: 0, personas: {}, cards: {}, tasks: {}, hub: '', owner: '' });
  await flush();
  assert.equal(vm.runInContext('pcShell.unreadResolved', ctx), true);
  assert.equal(markReads, 1);

  // 2. Leave, a new message arrives on the server, reopen: cached message stays visible at the bottom,
  //    must NOT resolve unreadLine or mark read before fresh /talk + /exchange land!
  vm.runInContext('pcUnmountShell()', ctx);
  openChat();
  assert.equal(listEl.scrollTop, listEl.scrollHeight, 'cached reopen lands at bottom immediately while waiting');
  assert.equal(vm.runInContext('pcShell.unreadResolved', ctx), false);
  assert.equal(vm.runInContext('pcShell.unreadLine', ctx), null);
  assert.equal(markReads, 1, 'cached render must not mark read before fresh fetch');
  talkHandlers.shift().resolve({ sessionId: 'talk-1', last: 2, entries: [{ seq: 2, at: 150, kind: 'reply', text: 'second' }], now: 150 });
  exHandlers.shift().resolve({ entries: [], last: 0, personas: {}, cards: {}, tasks: {}, hub: '', owner: '' });
  await flush();
  assert.equal(vm.runInContext('pcShell.unreadResolved', ctx), true);
  assert.deepEqual(JSON.parse(JSON.stringify(vm.runInContext('pcShell.unreadLine', ctx))), { kind: 'talk', seq: 2 });

  // 3. Reopen and user scrolls while waiting: scroll position is preserved when fetch resolves,
  //    flag resets afterward so scrolling back to bottom sticks on new messages and forceScroll works.
  vm.runInContext('pcUnmountShell()', ctx);
  openChat();
  listEl.scrollHeight = 800;
  listEl.scrollTop = 800;
  vm.runInContext('pcShell.autoTop = 800;', ctx);
  listEl.scrollTop = 120;
  listEl.matches = sel => sel === '.pc-list';
  listeners.scroll?.({ target: listEl });
  assert.equal(vm.runInContext('pcShell.userScrolledWhileWaiting', ctx), true);
  talkHandlers.shift().resolve({ sessionId: 'talk-1', last: 3, entries: [{ seq: 3, at: 180, kind: 'reply', text: 'third' }], now: 180 });
  exHandlers.shift().resolve({ entries: [], last: 0, personas: {}, cards: {}, tasks: {}, hub: '', owner: '' });
  await flush();
  assert.equal(vm.runInContext('pcShell.userScrolledWhileWaiting', ctx), false, 'flag resets after initial settle');
  assert.equal(listEl.scrollTop, 120, 'user scroll while waiting is preserved after fetch settles');
  // Scroll back to bottom: next new message sticks to bottom.
  listEl.scrollTop = listEl.scrollHeight - listEl.clientHeight;
  listeners.scroll?.({ target: listEl });
  listEl.scrollHeight = 950;
  vm.runInContext("pcCacheGet('b/s1').entries.push({ seq: 31, at: 185, kind: 'reply', text: 'three-one' }); pcRenderList({ forceScroll: false, grew: true });", ctx);
  assert.equal(listEl.scrollTop, 950, 'new message sticks to bottom after returning to bottom');
  // Force scroll (user send) while waiting still scrolls to bottom and clears flag.
  vm.runInContext('pcUnmountShell()', ctx);
  openChat();
  listEl.scrollHeight = 800;
  listEl.scrollTop = 100;
  vm.runInContext('pcShell.autoTop = 800; pcShell.userScrolledWhileWaiting = true;', ctx);
  vm.runInContext('pcRenderList({ forceScroll: true })', ctx);
  assert.equal(listEl.scrollTop, 800, 'forceScroll still scrolls to bottom even while waiting');
  assert.equal(vm.runInContext('pcShell.userScrolledWhileWaiting', ctx), false);
  // pcKeepBottomOnResize updates autoTop so height changes are not mistaken for user scroll.
  vm.runInContext('pcUnmountShell()', ctx);
  openChat();
  listEl.scrollHeight = 600;
  vm.runInContext('pcKeepBottomOnResize()', ctx);
  assert.equal(vm.runInContext('pcShell.autoTop', ctx), 600);
  listeners.scroll?.({ target: listEl });
  assert.equal(vm.runInContext('pcShell.userScrolledWhileWaiting', ctx), false, 'resize scroll is not treated as user scroll');
  talkHandlers.shift().resolve({ sessionId: 'talk-1', last: 4, entries: [{ seq: 4, at: 190, kind: 'reply', text: 'fourth' }], now: 190 });
  exHandlers.shift().resolve({ entries: [], last: 0, personas: {}, cards: {}, tasks: {}, hub: '', owner: '' });
  await flush();
  assert.equal(vm.runInContext('pcShell.unreadScrolled', ctx), true);
  assert.equal(vm.runInContext('pcShell.userScrolledWhileWaiting', ctx), false);

  // 4. Reopen when fetch fails: stays at bottom, must NOT mark read or resolve unreadLine.
  vm.runInContext('pcUnmountShell()', ctx);
  const readsBeforeFail = markReads;
  openChat();
  talkHandlers.shift().reject(new Error('network error'));
  exHandlers.shift().resolve({ entries: [], last: 0, personas: {}, cards: {}, tasks: {}, hub: '', owner: '' });
  await flush();
  assert.equal(listEl.scrollTop, listEl.scrollHeight, 'failed fetch stays at bottom');
  assert.equal(vm.runInContext('pcShell.unreadResolved', ctx), false);
  assert.equal(vm.runInContext('pcShell.visitFetchFailed', ctx), true);
  assert.equal(markReads, readsBeforeFail, 'failed fetch must not mark read');
  vm.runInContext('pcUnmountShell()', ctx);
});
