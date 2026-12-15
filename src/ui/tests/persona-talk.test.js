/* The pure half of the persona that talks over the middle terminal (src/ui/persona-talk.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder, TextDecoder });
for (const file of ['util.js', 'persona.js', 'persona-talk.js']) vm.runInContext(read(file), ctx, { filename: file });
const api = vm.runInContext('({ personaTalkIconTitle, personaTalkPlaceholder, personaTalkMsgId, personaTalkIsNew, personaTalkNextId, personaTalkMsgHtml, personaTalkLabel, personaTalkShellHtml, personaTalkPlace, PT_GAP })', ctx);
const { personaTalkIconTitle, personaTalkPlaceholder, personaTalkMsgId, personaTalkIsNew, personaTalkNextId, personaTalkMsgHtml, personaTalkLabel, personaTalkShellHtml, personaTalkPlace } = api;

const persona = { key: 'builtin:3', name: 'やかん', icon: { shape: 'hexagon', color: 'teal' } };

test('the message is escaped and shown as plain text', () => {
  const html = personaTalkMsgHtml({ text: '<img src=x onerror=alert(1)> & "q"' });
  assert.ok(!html.includes('<img'), html);
  assert.ok(html.includes('&lt;img') && html.includes('&amp;') && html.includes('&quot;q&quot;'));
});

test('thinking is three dots that a screen reader does not read, under the message when there is one', () => {
  const alone = personaTalkMsgHtml({ thinking: true });
  assert.equal((alone.match(/<i><\/i>/g) || []).length, 3);
  assert.ok(alone.includes('aria-hidden="true"') && !alone.includes('<p') && !alone.includes('まだ何も'));
  const under = personaTalkMsgHtml({ text: 'old reply', thinking: true });
  assert.ok(under.includes('old reply') && under.includes('pt-clamp'));
  assert.ok(under.indexOf('old reply') < under.indexOf('pt-dots'), 'the dots are under the message');
});

test('no message and an unknown state each say so', () => {
  assert.ok(personaTalkMsgHtml({}).includes('まだ何も話していません'));
  const html = personaTalkMsgHtml({ unknown: 'エージェントの報告: <weird>' });
  assert.ok(html.includes('エージェントの報告: &lt;weird&gt;') && !html.includes('pt-clamp'));
});

test('a message the board supplied is shown with the unknown note beside it, not replaced by it', () => {
  const html = personaTalkMsgHtml({ text: 'hello <b>', unknown: 'state <x>' });
  assert.ok(html.includes('pt-clamp') && html.includes('hello &lt;b&gt;'));
  assert.ok(html.includes('pt-small') && html.includes('state &lt;x&gt;'));
  assert.ok(!html.includes('<b>') && !html.includes('<x>'));
});

test('the message is always marked for the stylesheet to clamp, whatever its length', () => {
  for (const text of ['short', 'あ'.repeat(200), 'a\nb\nc\nd\ne']) assert.ok(personaTalkMsgHtml({ text }).includes('pt-clamp'));
});

test('the icon is named "<name>: <the head of the message>"', () => {
  assert.equal(personaTalkLabel('やかん', 'こんにちは\n  世界'), 'やかん: こんにちは 世界');
  assert.equal(personaTalkLabel('やかん', ''), 'やかん');
  const long = personaTalkLabel('やかん', 'あ'.repeat(200));
  assert.equal(long, `やかん: ${'あ'.repeat(80)}…`);
});

test('the shell: an icon button tied to the bubble, a labelled box, one status line, and nothing from the server unescaped', () => {
  const evil = { ...persona, name: '<b>"x"</b>' };
  const html = personaTalkShellHtml({ persona: evil, key: 'b/s"1', id: 'pt' });
  assert.ok(!html.includes('<b>'), 'the name is escaped');
  assert.ok(html.includes('data-key="b/s&quot;1"'));
  assert.ok(/<button type="button" class="pt-icon"[^>]*aria-expanded="true"[^>]*aria-controls="pt-bubble"/.test(html));
  assert.ok(html.includes('<section class="pt-bubble" id="pt-bubble" role="region"'));
  assert.ok(html.indexOf('class="pt-icon"') < html.indexOf('class="pt-bubble"'), 'the icon is first, so Tab goes from it into the bubble');
  assert.ok(!html.includes('wk-send-text'), 'the dialog\'s textarea rules are not the bubble\'s');
  assert.ok(html.includes('<label class="pt-send-label" for="pt-text">') && html.includes('<textarea class="pt-send-text" id="pt-text"'));
  assert.equal((html.match(/role="status"/g) || []).length, 1);
  assert.ok(html.includes('data-pt-send="paste"') && html.includes('data-pt-send="send"') && html.includes('⌘ / Ctrl + Enter'));
  // The textarea is empty and holds no draft: the view sets it, so the markup never carries what was typed.
  assert.ok(html.includes('></textarea>'));
});

test('a shut bubble is hidden and the icon says so; a persona with no drawable icon still has a button', () => {
  const html = personaTalkShellHtml({ persona: { name: 'x', icon: {} }, open: false });
  assert.ok(html.includes('aria-expanded="false"') && /class="pt-bubble"[^>]* hidden>/.test(html));
  assert.ok(html.includes('material-symbols-outlined'));
});

test('the place keeps the icon inside the stage', () => {
  const stage = { w: 800, h: 500 };
  const box = { iw: 48, ih: 48, bw: 0, bh: 0 };
  const dflt = personaTalkPlace({ right: 20, bottom: 12 }, stage, box);
  assert.deepEqual([dflt.right, dflt.bottom, dflt.below], [20, 12, false]);
  const far = personaTalkPlace({ right: 5000, bottom: -30 }, stage, box);
  assert.equal(far.right, 752);
  assert.equal(far.bottom, 0);
  const small = personaTalkPlace({ right: 700, bottom: 400 }, { w: 300, h: 200 }, box);
  assert.deepEqual([small.right, small.bottom], [252, 152]);
  const bad = personaTalkPlace({ right: NaN }, stage, box);
  assert.deepEqual([bad.right, bad.bottom], [20, 12]);
  assert.deepEqual([personaTalkPlace(null, stage, box).right, personaTalkPlace(undefined, stage, undefined).bottom], [20, 12]);
});

test('the bubble flips to the side that has room', () => {
  const stage = { w: 800, h: 500 };
  const box = { iw: 48, ih: 48, bw: 380, bh: 200 };
  assert.equal(personaTalkPlace({ right: 20, bottom: 12 }, stage, box).below, false);
  // Icon near the top: no room above for a 210 px bubble, plenty below.
  assert.equal(personaTalkPlace({ right: 20, bottom: 440 }, stage, box).below, true);
  assert.equal(personaTalkPlace({ right: 20, bottom: 100 }, stage, box).below, false);
  // Room for it in neither: it opens to the side that has more.
  assert.equal(personaTalkPlace({ right: 20, bottom: 120 }, { w: 800, h: 300 }, box).below, false);
  assert.equal(personaTalkPlace({ right: 20, bottom: 130 }, { w: 800, h: 300 }, box).below, true);
  // The icon stays where it was saved, whichever way the bubble goes.
  const flipped = personaTalkPlace({ right: 20, bottom: 440 }, stage, box);
  assert.deepEqual([flipped.right, flipped.bottom, flipped.below], [20, 440, true]);
  const left = personaTalkPlace({ right: 740, bottom: 12 }, stage, box);
  assert.deepEqual([left.right, left.bottom], [740, 12]);
  // A shut bubble never flips.
  const shut = personaTalkPlace({ right: 740, bottom: 460 }, stage, { iw: 48, ih: 48, bw: 0, bh: 0 });
  assert.equal(shut.below, false);
});

test('the whole bubble stays inside the stage, and its height is the room on its side', () => {
  const inside = (stage, box, pos) => {
    const at = personaTalkPlace(pos, stage, box);
    const left = stage.w - at.bubbleRight - box.bw;
    assert.ok(left >= 0 && at.bubbleRight >= 0, `horizontal: ${JSON.stringify(at)}`);
    assert.ok(at.tail >= 14 && at.tail <= Math.max(14, box.bw - 24));
    return at;
  };
  // The icon at the left edge: the bubble's right edge would be at the icon's, outside; it is moved right to the stage's left edge.
  const edge = inside({ w: 800, h: 500 }, { iw: 48, ih: 48, bw: 380, bh: 200 }, { right: 740, bottom: 12 });
  assert.equal(edge.bubbleRight, 420);
  // Centred in a 500x300 stage with a 380x210 bubble: it fits across, and its height is what is above the icon less the gap.
  const mid = inside({ w: 500, h: 300 }, { iw: 48, ih: 48, bw: 380, bh: 210 }, { right: 226, bottom: 126 });
  assert.equal(mid.bubbleRight, 120);
  assert.equal(mid.below, false);
  assert.equal(mid.bubbleMax, 300 - 126 - 48 - 10);
  // The tail points at the icon's middle (x = 500 - 226 - 24 = 250; the bubble's left edge is 0).
  assert.equal(mid.tail, 245);
  // Below the icon, the room is what is under it.
  const low = inside({ w: 500, h: 300 }, { iw: 48, ih: 48, bw: 380, bh: 210 }, { right: 20, bottom: 126 + 20 });
  assert.equal(low.below, true);
  assert.equal(low.bubbleMax, 146 - 10);
  // A shut bubble leaves nothing to limit beyond the room.
  assert.equal(personaTalkPlace({ right: 20, bottom: 12 }, { w: 500, h: 300 }, { iw: 48, ih: 48, bw: 0, bh: 0 }).below, false);
});

test('the name-dependent attributes come from one place, so a rename can be put in without drawing the shell again', () => {
  const html = personaTalkShellHtml({ persona, key: 'k' });
  assert.ok(html.includes(`title="${personaTalkIconTitle('やかん')}"`));
  assert.ok(html.includes(`placeholder="${personaTalkPlaceholder('やかん')}"`));
  assert.notEqual(personaTalkIconTitle('a'), personaTalkIconTitle('b'));
  assert.notEqual(personaTalkPlaceholder('a'), personaTalkPlaceholder('b'));
});

test('a new message is one that differs from what the shell drew, and never on its first draw', () => {
  const m = (at, text = 'hi', sessionId = 's1') => personaTalkMsgId({ sessionId, lastMessageAt: at, lastMessage: text });
  assert.equal(personaTalkMsgId(null), '');
  assert.equal(personaTalkMsgId({ sessionId: 's1', lastMessageAt: 100 }), '');
  assert.equal(personaTalkMsgId({ sessionId: 's1', error: 'x' }), '');
  const a = m(100), b = m(160), c = m(100, 'hi', 's2');
  assert.equal(personaTalkIsNew(null, a), false, 'the first draw');
  assert.equal(personaTalkIsNew(a, a), false, 'the same message');
  assert.equal(personaTalkIsNew(a, b), true);
  assert.equal(personaTalkIsNew(a, c), true, 'another agent session in the same terminal');
  assert.equal(personaTalkIsNew(a, ''), false, 'a message that went away is not one that came');
  assert.equal(personaTalkIsNew('', a), true, 'the first message after none');
  // Two replies in the same second differ by their text.
  assert.equal(personaTalkIsNew(m(100, 'first'), m(100, 'second')), true);
  assert.equal(personaTalkIsNew(m(100, 'same'), m(100, 'same')), false);
});

test('the icon says there is something new while it is unread', () => {
  assert.notEqual(personaTalkIconTitle('x', true), personaTalkIconTitle('x'));
  assert.ok(personaTalkIconTitle('x', true).includes('新しいメッセージ'));
});

test('the first reply after a readable read with no message is new; a failed read keeps the baseline', () => {
  const reply = { sessionId: 's1', lastMessageAt: 100, lastMessage: 'hello' };
  // No agent row yet, or a row with no message: the baseline is none, so the reply that follows is new.
  for (const a of [undefined, null, { sessionId: 's1', status: 'running' }]) {
    const base = personaTalkNextId(null, a);
    assert.equal(base, '');
    assert.equal(personaTalkIsNew(base, personaTalkMsgId(reply)), true);
  }
  // A read error says nothing: what was remembered stays, and the same message is not new afterwards.
  const known = personaTalkMsgId(reply);
  assert.equal(personaTalkNextId(known, { error: 'unreadable' }), known);
  assert.equal(personaTalkIsNew(personaTalkNextId(known, { error: 'unreadable' }), known), false);
  assert.equal(personaTalkNextId(null, { error: 'unreadable' }), null, 'nothing known stays nothing known');
});
