/* The pure half of the experimental chat view for persona sessions (src/ui/persona-chat.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder, TextDecoder });
for (const file of ['util.js', 'persona.js', 'persona-chat.js']) vm.runInContext(read(file), ctx, { filename: file });
const api = vm.runInContext(`({
  personaChatPlaceholder,
  personaChatLabel,
  personaChatAsking,
  personaChatSendWhy,
  personaChatIsLong,
  personaChatLocalDate,
  personaChatEmptyHeld,
  personaChatMerge,
  personaChatMergeError,
  personaChatPrunePending,
  personaChatItems,
  personaChatAgentAvatarHtml,
  personaChatToolsHtml,
  personaChatMessageHtml,
  personaChatTypingHtml,
  personaChatListHtml,
  personaChatNoticeHtml,
  personaChatShellHtml,
})`, ctx);
const {
  personaChatPlaceholder,
  personaChatLabel,
  personaChatAsking,
  personaChatSendWhy,
  personaChatIsLong,
  personaChatLocalDate,
  personaChatMerge,
  personaChatMergeError,
  personaChatPrunePending,
  personaChatItems,
  personaChatListHtml,
  personaChatNoticeHtml,
  personaChatShellHtml,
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
    { seq: 7, at: t0 + 400, kind: 'reply', text: 'after 5m gap', failed: false },
  ];
  const items = personaChatItems(entries);
  assert.deepEqual(items.map(i => i.type), ['day', 'message', 'tools', 'message', 'tools', 'message']);
  assert.equal(items[2].entries.length, 3);
  assert.equal(items[3].grouped, true, 'reply within 5m of previous agent reply stays grouped across tools');
  assert.equal(items[4].entries.length, 1);
  assert.equal(items[5].grouped, false, 'reply over 5m after previous agent reply starts a new header');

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

test('long replies (>16 lines or >1500 chars) are detected, clamped, and preserve expanded state', () => {
  assert.equal(personaChatIsLong('a'.repeat(1500)), false);
  assert.equal(personaChatIsLong('a'.repeat(1501)), true);
  assert.equal(personaChatIsLong(Array(16).fill('line').join('\n')), false);
  assert.equal(personaChatIsLong(Array(17).fill('line').join('\n')), true);

  const t0 = localSec(2026, 12, 17, 14, 0, 0);
  const longText = Array(20).fill('row').join('\n');
  const entries = [{ seq: 42, at: t0, kind: 'reply', text: longText, failed: false }];

  const clamped = personaChatListHtml({ entries, persona });
  assert.ok(clamped.includes('pc-reply-wrap clamped'));
  assert.ok(clamped.includes('data-pc-more="42"') && clamped.includes('aria-expanded="false"') && clamped.includes('>続きを読む<'));

  const expanded = personaChatListHtml({ entries, persona, expanded: new Set(['42']) });
  assert.ok(expanded.includes('pc-reply-wrap expanded'));
  assert.ok(expanded.includes('data-pc-more="42"') && expanded.includes('aria-expanded="true"') && expanded.includes('>たたむ<'));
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
  assert.ok(shellHtml.includes('aria-label="ターミナルに戻る"'));
  assert.ok(shellHtml.includes('></textarea>'), 'shell textarea starts empty so redraws never bake drafts into markup');
  assert.ok(!shellHtml.includes('aria-live'), 'list does not use aria-live so poll renders do not re-announce it');
  assert.ok(shellHtml.includes('<div class="sr-only pc-status" role="status"></div>'), 'shell carries one status live region outside the list');
  assert.equal((shellHtml.match(/role="status"/g) || []).length, 1);
  assert.ok(shellHtml.indexOf('class="pc-list"') < shellHtml.indexOf('class="sr-only pc-status"'));

  const noticeHtml = personaChatNoticeHtml(`why ${xss}`);
  assert.ok(!noticeHtml.includes('<img') && noticeHtml.includes('&lt;img') && noticeHtml.includes('ターミナルを開く'));
});

test('asking rule disables sending on prompt, merged ask, gates, or permission wait, and disconnected terminal takes precedence', () => {
  assert.equal(personaChatAsking({}), false);
  assert.equal(personaChatAsking({ gates: [], permission: false }), false);
  assert.equal(personaChatAsking({ prompt: { id: 'p1' } }), true);
  assert.equal(personaChatAsking({ merged: { a: { ask: 'clean' } } }), true);
  assert.equal(personaChatAsking({ gates: [{ id: 'g1' }] }), true);
  assert.equal(personaChatAsking({ permission: true }), true);

  assert.equal(personaChatSendWhy({}), '');
  assert.equal(personaChatSendWhy({ permission: false }), '');
  assert.equal(personaChatSendWhy({ gates: [{ id: 'g1' }] }), 'ターミナルで確認を待っています。ターミナルで答えてください');
  assert.equal(personaChatSendWhy({ permission: true }), 'ターミナルで確認を待っています。ターミナルで答えてください');
  assert.equal(
    personaChatSendWhy({ sendWhy: 'ターミナルは切れています', gates: [{ id: 'g1' }], permission: true }),
    'ターミナルは切れています',
  );
});

test('pending rows appear muted with 送信済み and are acknowledged one-to-one by matching prompts or dropped after 60 s', () => {
  const t0 = localSec(2026, 12, 17, 16, 0, 0);
  const pending = [{ id: 1, text: 'hello\nline 2', at: t0 }];

  // Kept when no matching prompt has arrived yet and under 60 s.
  assert.equal(personaChatPrunePending(pending, [{ seq: 1, at: t0 - 5, kind: 'prompt', text: 'hello\nline 2' }], t0 + 59).length, 1);
  // Dropped when a prompt with matching text (after trimming and collapsing whitespace) arrives at >= at - 1.
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0, kind: 'prompt', text: 'hello\nline 2' }], t0 + 2).length, 0);
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0 - 1, kind: 'prompt', text: '  hello   line 2 ' }], t0 + 2).length, 0);
  // A prompt with different text does not drop a pending row.
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0 + 3, kind: 'prompt', text: 'other text' }], t0 + 4).length, 1);
  // Dropped after 60 s even if no matching prompt arrived.
  assert.equal(personaChatPrunePending(pending, [], t0 + 60).length, 0);
  // Non-prompt entries with matching text do not drop a pending prompt.
  assert.equal(personaChatPrunePending(pending, [{ seq: 2, at: t0 + 5, kind: 'reply', text: 'hello\nline 2' }], t0 + 10).length, 1);

  // Two rows sent in the same second with only one prompt logged -> one row stays; two prompts drop both.
  const two = [{ id: 1, text: 'same text', at: t0 }, { id: 2, text: 'same text', at: t0 }];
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
  assert.equal(personaChatPrunePending([{ id: 1, text: 'はい', at: t0 }], logA, t0 + 1, { acked, onAck }).length, 0);
  assert.deepEqual([...acked], [20]);
  const second = personaChatPrunePending([{ id: 2, text: 'はい', at: t0 + 1 }], logA, t0 + 1, { acked, onAck });
  assert.equal(second.length, 1, 'the spent prompt does not acknowledge the second row');
  const logB = logA.concat([{ seq: 21, at: t0 + 1, kind: 'prompt', text: 'はい' }]);
  assert.equal(personaChatPrunePending(second, logB, t0 + 2, { acked, onAck }).length, 0);
  assert.deepEqual([...acked], [20, 21]);

  // A prompt the log cut (its first characters and …) acknowledges the long text it was cut from.
  const long = 'x'.repeat(60) + ' tail';
  assert.equal(personaChatPrunePending([{ id: 3, text: long, at: t0 }], [{ seq: 30, at: t0, kind: 'prompt', text: 'x'.repeat(60) + '…' }], t0 + 1).length, 0);
  assert.equal(personaChatPrunePending([{ id: 4, text: 'y' + long, at: t0 }], [{ seq: 31, at: t0, kind: 'prompt', text: 'x'.repeat(60) + '…' }], t0 + 1).length, 1);

  const html = personaChatListHtml({ entries: [], pending, persona });
  assert.ok(html.includes('pc-pending') && html.includes('送信済み') && html.includes('あなた') && html.includes('hello\nline 2'));
});

test('empty, loading, typing, placeholder, label, and icon-less avatar fallback behave as specified', () => {
  assert.ok(personaChatListHtml({ entries: [], persona, loading: true }).includes('読み込み中'));
  assert.ok(personaChatListHtml({ entries: [], persona, loading: false }).includes('まだ会話がありません'));
  const typingHtml = personaChatListHtml({ entries: [], persona, thinking: true });
  assert.ok(typingHtml.includes('pc-typing') && (typingHtml.match(/<i><\/i>/g) || []).length === 3);

  assert.ok(personaChatPlaceholder('きつね').includes('きつね'));
  assert.equal(personaChatLabel('きつね', '作業中'), 'きつね とのチャット（作業中）');
  assert.equal(personaChatLabel('きつね'), 'きつね とのチャット');

  // Icon-less persona falls back to the first character of its name.
  const noIcon = personaChatShellHtml({ persona: { name: 'やかん', icon: {} }, key: 'k' });
  assert.ok(noIcon.includes('class="pc-ava-initial" aria-hidden="true">や<'));

  // Invalid timestamps return empty date strings without throwing.
  assert.deepEqual({ ...personaChatLocalDate(null) }, { dayKey: '', dayLabel: '', time: '' });
  assert.deepEqual({ ...personaChatLocalDate(NaN) }, { dayKey: '', dayLabel: '', time: '' });
});
