/* The pure half of the persona that talks over the middle terminal (src/ui/persona-talk.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder, TextDecoder });
for (const file of ['util.js', 'persona.js', 'persona-talk.js']) vm.runInContext(read(file), ctx, { filename: file });
const api = vm.runInContext('({ personaTalkPlaceholder, personaTalkMsgId, personaTalkIsNew, personaTalkNextId, personaTalkInlineHtml, personaTalkBarLineHtml, personaTalkDotsHtml, personaTalkMsgHtml, personaTalkMsgMoreHtml, personaTalkWholeMatches, personaTalkShownText, personaTalkUnreadAfter, personaTalkBadgeText, personaTalkDismissed, personaTalkLabel, personaTalkBarLabel, personaTalkShellHtml })', ctx);
const { personaTalkPlaceholder, personaTalkMsgId, personaTalkIsNew, personaTalkNextId, personaTalkInlineHtml, personaTalkBarLineHtml, personaTalkDotsHtml, personaTalkMsgHtml, personaTalkMsgMoreHtml, personaTalkWholeMatches, personaTalkShownText, personaTalkUnreadAfter, personaTalkBadgeText, personaTalkDismissed, personaTalkLabel, personaTalkBarLabel, personaTalkShellHtml } = api;

const persona = { key: 'builtin:3', name: 'やかん', icon: { shape: 'hexagon', color: 'teal' } };

test('the bar line is the first line with something in it, escaped, with inline code as chips and no link', () => {
  assert.equal(personaTalkInlineHtml('\n\n  hello `npm test` now\nsecond'), 'hello <code>npm test</code> now');
  const evil = personaTalkInlineHtml('<img src=x onerror=alert(1)> & `<b>` "q"');
  assert.ok(!evil.includes('<img') && !evil.includes('<b>'), evil);
  assert.ok(evil.includes('&lt;img') && evil.includes('&amp;') && evil.includes('<code>&lt;b&gt;</code>') && evil.includes('&quot;q&quot;'));
  const link = personaTalkInlineHtml('see [the docs](https://example.com) and https://example.com');
  assert.ok(!link.includes('<a') && !link.includes('href'), link);
  assert.equal(personaTalkInlineHtml('## Heading **bold**'), 'Heading bold');
  assert.equal(personaTalkInlineHtml('- item'), 'item');
  assert.equal(personaTalkInlineHtml('```js\nconst a = 1;\nmore'), '<code>const a = 1;</code>', 'a leading fence is skipped, its first code line is one chip');
  assert.equal(personaTalkInlineHtml('```md\n# Set up the environment\n**x**'), '<code># Set up the environment</code>', 'no marker is stripped inside a fence');
  assert.equal(personaTalkInlineHtml('```\n**x** <b>'), '<code>**x** &lt;b&gt;</code>');
  assert.equal(personaTalkInlineHtml('**run `x` now**'), 'run <code>x</code> now');
  assert.equal(personaTalkInlineHtml('a **b `c` d** and **e'), 'a b <code>c</code> d and **e');
  assert.equal(personaTalkInlineHtml('**`x`**'), '<code>x</code>');
  assert.equal(personaTalkInlineHtml('**run `x`'), '**run <code>x</code>', 'a lone ** stays');
  assert.equal(personaTalkInlineHtml('~~~\n\n  x < y'), '<code>x &lt; y</code>');
  assert.equal(personaTalkInlineHtml('```js\n```'), '', 'nothing but a fence');
  assert.ok(personaTalkInlineHtml('```inline``` text\nnext').includes('text'), 'a one-line triple backtick is not a fence');
  assert.equal(personaTalkInlineHtml('`count`>0 and `n`- 1'), '<code>count</code>&gt;0 and <code>n</code>- 1', 'markers only at the start of the line');
  assert.equal(personaTalkInlineHtml('> `x` is **set**'), '<code>x</code> is set');
  assert.equal(personaTalkInlineHtml('call __init__ and __main__'), 'call __init__ and __main__', 'underscores are kept');
  assert.equal(personaTalkInlineHtml('a ** b'), 'a ** b', 'a lone ** is kept');
  assert.equal(personaTalkInlineHtml('**x** and ** y'), 'x and ** y');
  assert.equal(personaTalkInlineHtml('`**` is `__x__`'), '<code>**</code> is <code>__x__</code>');
  assert.equal(personaTalkInlineHtml(''), '');
  assert.equal(personaTalkInlineHtml(null), '');
});

test('the bar line is one line of text or a note; the dots are their own element, outside it', () => {
  assert.ok(!personaTalkBarLineHtml({ text: 'old reply', thinking: true }).includes('pt-dots'));
  assert.equal(personaTalkBarLineHtml({ thinking: true }), '');
  assert.equal((personaTalkDotsHtml(true).match(/<i><\/i>/g) || []).length, 3);
  assert.ok(personaTalkDotsHtml(true).includes('aria-hidden="true"'));
  assert.equal(personaTalkDotsHtml(false), '');
  assert.ok(personaTalkBarLineHtml({}).includes('まだ何も話していません'));
  assert.ok(personaTalkBarLineHtml({ unknown: 'why <x>' }).includes('why &lt;x&gt;'));
  for (const text of ['a\nb', '# h\n\n- l', 'x'.repeat(5000)]) assert.ok(!/<(p|div|ul|h\d)\b/.test(personaTalkBarLineHtml({ text })));
  const shell = personaTalkShellHtml({ persona });
  assert.ok(shell.indexOf('class="pt-line"') < shell.indexOf('class="pt-bar-dots"'), 'the dots follow the line, outside it');
  assert.ok(/<span class="pt-line"><\/span><span class="pt-bar-dots">/.test(shell));
});

test('the panel message is escaped Markdown with the note above; the dots and the reason are a separate part', () => {
  const html = personaTalkMsgHtml({ text: '<img src=x onerror=alert(1)> & **b** `c`' });
  assert.ok(!html.includes('<img'), html);
  assert.ok(html.includes('class="body"') && html.includes('&lt;img') && html.includes('<b>b</b>') && html.includes('<code>c</code>'));
  const noted = personaTalkMsgHtml({ text: 'hello', note: 'note <y>' });
  assert.ok(noted.indexOf('note &lt;y&gt;') < noted.indexOf('hello') && !noted.includes('<y>') && !noted.includes('role="status"'));
  assert.ok(!personaTalkMsgHtml({ text: 'x', unknown: 'u', thinking: true }).match(/pt-dots|>u</), 'only the text and the note are in it');
  assert.equal(personaTalkMsgHtml({}), '');
  const more = personaTalkMsgMoreHtml({ text: 'old reply', thinking: true, unknown: 'state <x>' });
  assert.ok(more.indexOf('state &lt;x&gt;') < more.indexOf('pt-dots') && !more.includes('<x>') && !more.includes('old reply'));
  const alone = personaTalkMsgMoreHtml({ thinking: true });
  assert.equal((alone.match(/<i><\/i>/g) || []).length, 3);
  assert.ok(alone.includes('aria-hidden="true"') && !alone.includes('<p') && !alone.includes('まだ何も'));
  assert.ok(personaTalkMsgMoreHtml({}).includes('まだ何も話していません'));
  assert.ok(personaTalkMsgMoreHtml({ unknown: 'エージェントの報告: <weird>' }).includes('エージェントの報告: &lt;weird&gt;'));
  assert.equal(personaTalkMsgMoreHtml({ text: 'x' }), '');
});

test('a whole text is taken only when it begins with the cut text, less the trailing ellipsis and whitespace', () => {
  assert.equal(personaTalkWholeMatches('hello wor…', 'hello world, and more'), true);
  assert.equal(personaTalkWholeMatches('hello wor…  \n', 'hello world'), true);
  assert.equal(personaTalkWholeMatches('hello wor  …', 'hello world'), true);
  assert.equal(personaTalkWholeMatches('hello world', 'hello world'), true);
  assert.equal(personaTalkWholeMatches('hello wor…', 'goodbye world'), false, 'the same time, other words');
  assert.equal(personaTalkWholeMatches('hello', ''), false);
  assert.equal(personaTalkWholeMatches('hello', null), false);
  assert.equal(personaTalkWholeMatches('hello', { text: 'hello' }), false);
  assert.equal(personaTalkWholeMatches('', 'anything'), true);
});

test('what the panel shows of the message: the whole once it is here, the cut one and a line otherwise', () => {
  const cut = 'cut text…', key = 'b/s|1|9:1';
  const whole = { key, data: { text: 'the whole text', whole: true }, loading: false, error: null };
  assert.deepEqual({ ...personaTalkShownText(cut, whole, key) }, { text: 'the whole text', note: '' });
  const partial = personaTalkShownText(cut, { ...whole, data: { text: 'kept part', whole: false } }, key);
  assert.equal(partial.text, 'kept part');
  assert.ok(partial.note.includes('全文は残っていない') && partial.note.includes('1000'));
  const loading = personaTalkShownText(cut, { key, data: null, loading: true, error: null }, key);
  assert.deepEqual({ ...loading }, { text: cut, note: '全文を読み込んでいます…' });
  const failed = personaTalkShownText(cut, { key, data: null, loading: false, error: 'HTTP 500' }, key);
  assert.equal(failed.text, cut);
  assert.ok(failed.note.includes('全文を読み込めませんでした: HTTP 500'));
  // A whole text that is here stays whatever a new request or a failure says after it.
  for (const extra of [{ loading: true }, { error: 'HTTP 500' }, { stale: true }]) {
    assert.deepEqual({ ...personaTalkShownText(cut, { ...whole, ...extra }, key) }, { text: 'the whole text', note: '' });
  }
  // An entry for another message, no entry, or an empty answer says nothing, and the cut text stays.
  for (const entry of [{ ...whole, key: 'other' }, null, undefined, { key, data: null, loading: false, error: null }]) {
    assert.deepEqual({ ...personaTalkShownText(cut, entry, key) }, { text: cut, note: '' });
  }
  // A poll that draws again with the same entry gives the same whole text, never the cut one.
  assert.equal(personaTalkShownText(cut, whole, key).text, personaTalkShownText(cut, whole, key).text);
  assert.equal(personaTalkShownText(cut, whole, '').text, cut, 'no message key: nothing to match');
});

test('the shell: the bar, the show button, the panel with its buttons and box, one status line, nothing from the server unescaped', () => {
  const evil = { ...persona, name: '<b>"x"</b>' };
  const html = personaTalkShellHtml({ persona: evil, key: 'b/s"1', id: 'pt' });
  assert.ok(!html.includes('<b>'), 'the name is escaped');
  assert.ok(html.includes('data-key="b/s&quot;1"'));
  assert.ok(/<button type="button" class="pt-bar" data-pt-bar aria-expanded="false" aria-controls="pt-panel"/.test(html));
  assert.ok(html.includes('<section class="pt-panel" id="pt-panel" role="region"'));
  assert.ok(html.indexOf('class="pt-bar"') < html.indexOf('class="pt-panel"'), 'the bar is first, so Tab goes from it into the panel');
  assert.ok(html.includes('クリックで展開') && html.includes('expand_less') && html.includes('class="pt-badge" hidden'));
  assert.ok(/aria-label="たたむ"[^>]*><span class="material-symbols-outlined" aria-hidden="true">expand_more/.test(html));
  assert.ok(/data-pt-close aria-label="閉じる"[^>]*><span class="material-symbols-outlined" aria-hidden="true">close/.test(html));
  assert.ok(html.includes('data-pt-show hidden'));
  assert.ok(!html.includes('全文を読む') && !html.includes('wk-send-text'));
  assert.ok(html.includes('<div class="pt-msg-area" tabindex="-1">'), 'a click on the message keeps the keyboard in the panel');
  assert.ok(html.includes('<label class="sr-only" for="pt-text">') && html.includes('<textarea class="pt-send-text" id="pt-text"'));
  assert.equal((html.match(/role="status"/g) || []).length, 1);
  assert.ok(html.includes('送ったら Enter も押す') && html.includes('⌘ / Ctrl + Enter で送る'));
  assert.ok(html.includes('data-pt-send="paste">入れるだけ</button>'));
  assert.ok(/class="btn-m3-tonal"[^>]*data-pt-send="paste"/.test(html) && /class="btn-m3-primary pt-send-go" data-pt-send="send"><span class="material-symbols-outlined" aria-hidden="true">send<\/span>送る<\/button>/.test(html));
  // The textarea is empty and holds no draft: the view sets it, so the markup never carries what was typed.
  assert.ok(html.includes('></textarea>'));
});

test('the placeholder names the persona; a collapsed shell hides and inerts the panel, an open one the bar', () => {
  assert.equal(personaTalkPlaceholder('やかん'), 'やかん に伝えること… (⌘+Enter で送信)');
  const shut = personaTalkShellHtml({ persona, key: 'k' });
  assert.ok(shut.includes('placeholder="やかん に伝えること… (⌘+Enter で送信)"'));
  assert.ok(/class="pt-panel"[^>]* hidden inert>/.test(shut) && !/class="pt-bar"[^>]*inert/.test(shut));
  assert.ok(shut.includes('やかん を表示'));
  const open = personaTalkShellHtml({ persona, key: 'k', open: true });
  assert.ok(/class="pt-bar"[^>]*aria-expanded="true"[^>]*inert/.test(open) && !/class="pt-panel"[^>]* hidden/.test(open));
  assert.notEqual(personaTalkPlaceholder('a'), personaTalkPlaceholder('b'));
});

test('a persona with no drawable icon still has a bar and a panel with a glyph', () => {
  const html = personaTalkShellHtml({ persona: { name: 'x', icon: {} } });
  assert.equal((html.match(/>chat</g) || []).length, 2);
});

test('the names: the icon-less label, and the bar says who, the state, the unread count and the head of the message', () => {
  assert.equal(personaTalkLabel('やかん', 'こんにちは\n  世界'), 'やかん: こんにちは 世界');
  assert.equal(personaTalkLabel('やかん', ''), 'やかん');
  assert.equal(personaTalkLabel('やかん', 'あ'.repeat(200)), `やかん: ${'あ'.repeat(80)}…`);
  assert.equal(personaTalkBarLabel({ name: 'やかん', state: '作業中', unread: 2, text: 'こんにちは' }), 'やかん、作業中、未読 2 件: こんにちは');
  assert.equal(personaTalkBarLabel({ name: 'やかん' }), 'やかん');
  assert.equal(personaTalkBarLabel({ name: 'やかん', state: '待機中', text: 'a\nb' }), 'やかん、待機中: a b');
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
});

test('two replies in the same second have different keys; the same one does not', () => {
  const m = (at, text) => personaTalkMsgId({ sessionId: 's1', lastMessageAt: at, lastMessage: text });
  assert.notEqual(m(100, 'first'), m(100, 'second'));
  assert.equal(personaTalkIsNew(m(100, 'first'), m(100, 'second')), true);
  assert.equal(m(100, 'same'), m(100, 'same'));
  assert.equal(personaTalkIsNew(m(100, 'same'), m(100, 'same')), false);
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

test('the unread count grows while the panel is shut, is cleared by opening, and the badge is capped', () => {
  assert.equal(personaTalkUnreadAfter(0, true, false), 1);
  assert.equal(personaTalkUnreadAfter(1, true, false), 2);
  assert.equal(personaTalkUnreadAfter(2, false, false), 2, 'a poll with nothing new keeps it');
  assert.equal(personaTalkUnreadAfter(2, true, true), 0, 'an open panel has seen it');
  assert.equal(personaTalkUnreadAfter(3, false, true), 0);
  assert.equal(personaTalkBadgeText(0), '');
  assert.equal(personaTalkBadgeText(7), '7');
  assert.equal(personaTalkBadgeText(99), '99');
  assert.equal(personaTalkBadgeText(100), '99+');
});

test('× puts the bar away until a message with another key comes', () => {
  const m = (at, text) => personaTalkMsgId({ sessionId: 's1', lastMessageAt: at, lastMessage: text });
  const at = m(100, 'first');
  assert.equal(personaTalkDismissed(null, at), false, 'never closed');
  assert.equal(personaTalkDismissed(at, at), true, 'the same message');
  assert.equal(personaTalkDismissed(at, m(160, 'second')), false, 'the next message brings it back');
  assert.equal(personaTalkDismissed(at, m(100, 'second')), false, 'also in the same second');
  assert.equal(personaTalkDismissed('', ''), true, 'closed while there was no message, still none');
  assert.equal(personaTalkDismissed(at, null), true, 'an unreadable ledger is not a new message');
  assert.equal(personaTalkDismissed('', null), true);
  assert.equal(personaTalkDismissed('', at), false);
  assert.equal(personaTalkDismissed(at, ''), true, 'a restarted agent that has not spoken yet is not a new message');
  assert.equal(personaTalkDismissed('', at), false, 'the first message after none');
});
