/* The persona badge's pure parts (src/ui/persona.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const ctx = vm.createContext({ esc });
vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'persona.js'), 'utf8') + '\nthis.api = { personaAvatarHtml, personaHtml, personaIconHtml, personaName, personaTip, PERSONA_TIP, personaAssigneeHtml, personaHistoryHtml, personaCharacterOf, personaMoreWire, personaMoreClick, personaOpenKeys };', ctx, { filename: 'persona.js' });
const { personaAvatarHtml, personaHtml, personaIconHtml, personaName, personaTip, PERSONA_TIP, personaAssigneeHtml, personaHistoryHtml, personaCharacterOf, personaMoreWire, personaMoreClick, personaOpenKeys } = ctx.api;

const builtin = { key: 'builtin:3', name: 'やかん', nameEn: 'yakan', icon: { shape: 'hexagon', color: 'teal' } };

test('a built-in persona is a name beside an inline shape that no screen reader reads', () => {
  const html = personaHtml(builtin);
  assert.ok(html.includes('<svg') && html.includes('aria-hidden="true"') && html.includes('<polygon'));
  assert.ok(html.includes('<span class="persona-name">やかん</span>'));
  assert.ok(html.includes(`title="${PERSONA_TIP}"`));
  assert.ok(!html.includes('<text') && !html.includes('<circle'), 'no face, no letters');
  assert.ok(!/<(button|a|input)\b/.test(html), 'nothing interactive: it sits inside a row button');
});

test('no persona, or one with no name, draws nothing', () => {
  for (const p of [null, undefined, {}, { name: '' }, { name: '  ' }, { name: 5 }]) assert.equal(personaHtml(p), '');
});

test('a custom persona is an image of the board, with the token an image request cannot send as a header', () => {
  const p = { key: 'file:01.png', name: 'くり', nameEn: 'Kuri', icon: { url: '/api/personas/icon/file:01.png' } };
  const html = personaHtml(p, 'tok en');
  assert.ok(html.includes('<img') && html.includes('aria-hidden="true"') && html.includes('alt=""'));
  assert.ok(html.includes('src="/api/personas/icon/file:01.png?token=tok%20en"'));
  assert.ok(personaIconHtml(p).includes('src="/api/personas/icon/file:01.png"'));
});

test('a url that is not under the icon route is not put in an image', () => {
  for (const url of ['https://evil.test/x.png', '/api/other', '/api/personas/icon/../../x', '/api/personas/icon/a?x=1', 'javascript:alert(1)',
    '/api/personas/icon/file:../x.png', '/api/personas/icon/file:a/b.png', '/api/personas/icon/file:..', '/api/personas/icon/file:.hidden.png', '/api/personas/icon/file:a.png?token=x', '/api/personas/icon/file:', '/api/personas/icon/other:1']) {
    assert.equal(personaIconHtml({ icon: { url } }), '', url);
  }
});

test('a shape or colour this page does not know draws no icon, and inherited names are not shapes', () => {
  assert.equal(personaIconHtml({ icon: { shape: 'star', color: 'red' } }), '');
  assert.equal(personaIconHtml({ icon: { shape: 'circle', color: 'chartreuse' } }), '');
  assert.equal(personaIconHtml({ icon: { shape: 'constructor', color: 'toString' } }), '');
  assert.equal(personaIconHtml({ icon: 'circle' }), '');
  // The name is still shown: a persona with a bad icon has a name.
  assert.ok(personaHtml({ name: 'x', icon: { shape: 'star', color: 'red' } }).includes('persona-name'));
});

test('everything from the server is escaped', () => {
  const html = personaHtml({ name: '<img src=x onerror=alert(1)>', icon: { shape: 'circle', color: 'red' } });
  assert.ok(!html.includes('<img') && html.includes('&lt;img'));
  assert.ok(!personaHtml({ name: 'a', icon: { url: '/api/personas/icon/"><script>' } }).includes('<script'));
});

test('the name and the tip for an aria-label', () => {
  assert.equal(personaName(builtin), 'やかん');
  assert.equal(personaTip(builtin), '（やかん）');
  assert.equal(personaTip(null), '');
});

test('a file name with two dots in it is a name, as the server allows it', () => {
  const p = { name: 'x', icon: { url: '/api/personas/icon/file:acorn..blue.png' } };
  assert.ok(personaIconHtml(p, 't').includes('src="/api/personas/icon/file:acorn..blue.png?token=t"'));
});

test('the avatar holds the icon, the badge and the name, escapes what the server sent, and is nothing without a name', () => {
  const html = personaAvatarHtml({ name: '<b>x</b>', icon: { shape: 'circle', color: 'red' } }, '<i class="badge"></i>', 't', 'idle<');
  assert.ok(html.startsWith('<span class="wk-ava idle&lt;"'));
  assert.ok(html.includes('<svg class="persona-icon"') && html.includes('<i class="badge"></i>'));
  assert.ok(html.includes('&lt;b&gt;x&lt;/b&gt;') && !html.includes('<b>'));
  assert.ok(html.includes(`title="&lt;b&gt;x&lt;/b&gt; — ${PERSONA_TIP}"`), html);
  for (const p of [null, {}, { name: '' }]) assert.equal(personaAvatarHtml(p, '<i></i>'), '');
});

test('the avatar draws the crown and the 担当 tag only when asked', () => {
  const p = { name: 'x', icon: { shape: 'circle', color: 'red' } };
  const plain = personaAvatarHtml(p, '<i></i>', 't', 'idle');
  assert.ok(!plain.includes('wk-ava-crown') && !plain.includes('wk-ava-tag'));
  const crown = personaAvatarHtml(p, '<i></i>', 't', 'idle', true);
  assert.ok(crown.includes('wk-ava-crown') && !crown.includes('wk-ava-tag'));
  assert.ok(crown.indexOf('wk-ava-crown') < crown.indexOf('wk-ava-name'), 'the crown is in the ring, before the name');
  const tag = personaAvatarHtml(p, '<i></i>', 't', 'idle', false, true);
  assert.ok(tag.includes('<span class="wk-ava-tag">担当</span>') && !tag.includes('wk-ava-crown'));
  assert.ok(tag.indexOf('wk-ava-name') < tag.indexOf('wk-ava-tag'), 'the tag is under the name');
  assert.equal(personaAvatarHtml(null, '<i></i>', 't', 'idle', true, true), '');
});

test('the assignee block is the large icon, the name, the owner and the repository, and nothing for a session with no persona', () => {
  for (const p of [null, undefined, {}, { name: ' ' }]) assert.equal(personaAssigneeHtml(p, { nwo: 'acme/widget', character: 'x' }), '');
  const html = personaAssigneeHtml(builtin, { nwo: 'acme/widget' });
  assert.ok(html.includes('担当者') && html.includes('<p class="persona-assignee-name">やかん</p>'));
  assert.ok(html.includes('width="56" height="56"'), 'the large icon');
  assert.ok(html.includes('所属</span> acme') && html.includes('部署</span> widget'));
  assert.ok(html.includes(`title="${PERSONA_TIP}"`));
  assert.ok(!html.includes('persona-more') && !html.includes('persona-character'), 'no character, no button');
});

test('the owner and the repository are split at the first slash and what is missing is left out', () => {
  const only = html => [html.includes('所属'), html.includes('部署')];
  assert.deepEqual(only(personaAssigneeHtml(builtin, { nwo: 'widget' })), [false, true]);
  assert.deepEqual(only(personaAssigneeHtml(builtin, { nwo: '' })), [false, false]);
  assert.ok(personaAssigneeHtml(builtin, { nwo: 'acme/a/b' }).includes('部署</span> a/b'));
  assert.deepEqual(only(personaAssigneeHtml(builtin, { nwo: 'acme/' })), [true, false]);
});

test('everything the server sent is escaped in the assignee block', () => {
  const p = { ...builtin, name: '<b>x</b>' };
  const html = personaAssigneeHtml(p, { nwo: '"><i>/<u>', character: '<script>alert(1)</script>' });
  assert.ok(!/<(b|i|u|script)>/.test(html));
  assert.ok(html.includes('&lt;b&gt;x&lt;/b&gt;') && html.includes('&lt;script&gt;'));
});

test('a character is a clamped paragraph with a hidden button, and an open one is drawn open', () => {
  const closed = personaAssigneeHtml(builtin, { nwo: 'acme/widget', character: '  one\ntwo  ' });
  assert.ok(closed.includes('<p class="persona-character">one\ntwo</p>'));
  assert.ok(/<button type="button" class="persona-more" data-persona-more aria-expanded="false" hidden>もっと見る<\/button>/.test(closed));
  assert.ok(!closed.includes('persona-assignee open'));
  const open = personaAssigneeHtml(builtin, { nwo: 'acme/widget', character: 'one', open: true });
  assert.ok(open.includes('class="persona-assignee open"') && open.includes('aria-expanded="true">閉じる</button>') && !open.includes(' hidden'));
  // Open with no character is nothing to open.
  assert.ok(!personaAssigneeHtml(builtin, { open: true }).includes(' open'));
});

test('the block has none of what the task detail strips from its markup', () => {
  const html = personaAssigneeHtml(builtin, { nwo: 'acme/widget', character: 'x', open: true });
  for (const a of ['data-act', 'data-expand-open', 'data-focus', 'data-pick', 'data-gate', 'data-ide', 'data-open', 'data-record', 'data-judge']) assert.ok(!html.includes(a), a);
  assert.ok(!/\s(id|for|aria-controls|aria-labelledby)=/.test(html));
  assert.ok(!/class="[^"]*\b(decide|pick|gate-comment)\b/.test(html));
});

test('the character is read from the one map it is given and nowhere else', () => {
  const p = { key: 'file:01.png', name: 'くり' };
  assert.equal(personaCharacterOf(p, { other: 'x', 'file:01.png': 'calm' }), 'calm');
  assert.equal(personaCharacterOf(p, { other: 'x' }), '');
  assert.equal(personaCharacterOf(p, null), '');
  assert.equal(personaCharacterOf(p, { 'file:01.png': '  ' }), '');
  assert.equal(personaCharacterOf(p), '');
  assert.equal(personaCharacterOf(null, { a: 'x' }), '');
  assert.equal(personaCharacterOf({ key: '__proto__' }, {}), '');
});

/* The two functions that touch the page, on a stand-in with only what they read. */
function boxFor({ client, scroll, open = false, key = 'detail:b/t1' }) {
  const classes = new Set(open ? ['persona-assignee', 'open'] : ['persona-assignee']);
  const text = { clientHeight: client, scrollHeight: scroll };
  const button = { hidden: !open, textContent: open ? '閉じる' : 'もっと見る', attrs: {}, setAttribute(k, v) { this.attrs[k] = v; } };
  const box = {
    classList: { contains: c => classes.has(c), toggle: (c, on) => { if (on) classes.add(c); else classes.delete(c); } },
    querySelector: sel => sel === '.persona-character' ? text : sel === '[data-persona-more]' ? button : null,
    closest: sel => sel === '.qd-layer' ? { dataset: { qdKey: key } } : null,
  };
  box.parentElement = { querySelectorAll: sel => sel === '.persona-assignee' ? [box] : [] };
  button.closest = sel => sel === '.persona-assignee' ? box : sel === '[data-persona-more]' ? button : null;
  return { box, text, button, root: box.parentElement };
}

test('the button shows only when the text is cut, and a block that measures nothing is left alone', () => {
  const cut = boxFor({ client: 60, scroll: 120 });
  personaMoreWire(cut.root);
  assert.equal(cut.button.hidden, false);
  const fits = boxFor({ client: 60, scroll: 60 });
  personaMoreWire(fits.root);
  assert.equal(fits.button.hidden, true);
  const hiddenLayer = boxFor({ client: 0, scroll: 0 });
  hiddenLayer.button.hidden = false;
  personaMoreWire(hiddenLayer.root);
  assert.equal(hiddenLayer.button.hidden, false, 'not measured under a hidden layer');
  const open = boxFor({ client: 200, scroll: 200, open: true });
  personaMoreWire(open.root);
  assert.equal(open.button.hidden, false, 'an open one keeps its button to close it');
});

test('pressing the button opens and closes the block and keeps the state under the dialog key', () => {
  personaOpenKeys.clear();
  const b = boxFor({ client: 60, scroll: 120 });
  assert.equal(personaMoreClick({ target: { closest: () => null } }), false);
  assert.equal(personaMoreClick({ target: b.button }), true);
  assert.ok(b.box.classList.contains('open') && b.button.attrs['aria-expanded'] === 'true' && b.button.textContent === '閉じる');
  assert.ok(personaOpenKeys.has('detail:b/t1'));
  personaMoreClick({ target: b.button });
  assert.ok(!b.box.classList.contains('open') && b.button.attrs['aria-expanded'] === 'false' && b.button.textContent === 'もっと見る');
  assert.ok(!personaOpenKeys.has('detail:b/t1'));
});

test('a text is watched for a change of size once, and the block is measured again when it changes', () => {
  const watched = [];
  let callback = null;
  ctx.ResizeObserver = function (cb) { callback = cb; this.observe = el => watched.push(el); };
  const b = boxFor({ client: 60, scroll: 60 });
  b.text.closest = sel => sel === '.persona-assignee' ? b.box : null;
  personaMoreWire(b.root);
  personaMoreWire(b.root);
  assert.equal(watched.length, 1, 'not observed twice');
  assert.equal(b.button.hidden, true);
  // The dialog was made narrower: the text no longer fits.
  b.text.scrollHeight = 120;
  callback([{ target: b.text }]);
  assert.equal(b.button.hidden, false);
  delete ctx.ResizeObserver;
});

test('the history button appears only for custom personas when history is enabled, and escapes the key', () => {
  const custom = { key: 'file:01.png', name: 'くり', icon: { url: '/api/personas/icon/file:01.png' } };
  assert.ok(!personaAssigneeHtml(custom, { nwo: 'acme/widget' }).includes('persona-history'));
  assert.ok(!personaAssigneeHtml(builtin, { nwo: 'acme/widget', history: true }).includes('persona-history'));

  const html = personaAssigneeHtml(custom, { nwo: 'acme/widget', history: true });
  assert.ok(html.includes('<button type="button" class="persona-history" data-persona-history="file:01.png"><span class="material-symbols-outlined" aria-hidden="true">history</span>担当したタスク</button>'), html);
  // Uses none of the attributes taskDetailClean strips.
  for (const a of ['data-act', 'data-focus', 'id=', 'for=', 'aria-controls=']) assert.ok(!html.includes(a), a);

  const evil = { key: 'file:a"b<c>.png', name: 'くり', icon: { shape: 'circle', color: 'red' } };
  const escaped = personaAssigneeHtml(evil, { history: true });
  assert.ok(escaped.includes('data-persona-history="file:a&quot;b&lt;c&gt;.png"'), escaped);
  assert.ok(!escaped.includes('<c>'));
});

test('personaHistoryHtml renders empty message, known buttons, unknown plain text, status words and escapes server data', () => {
  assert.equal(personaHistoryHtml([], () => true), '<p class="tp-muted">担当したタスクの記録はまだありません</p>');
  assert.equal(personaHistoryHtml(null, () => true), '<p class="tp-muted">担当したタスクの記録はまだありません</p>');

  const tasks = [
    { id: 't1', slug: 'acme-widget', title: 'Fix <bug>', status: 'done', updatedAt: '20261001T010203Z' },
    { id: 't2', slug: 'other-hub', title: '', status: 'cancelled', updatedAt: '20261002T010203Z' },
    { id: 't3', slug: 'acme-widget', title: 'Active', status: 'dispatched', updatedAt: '20261003T010203Z' },
  ];
  const html = personaHistoryHtml(tasks, t => t.slug === 'acme-widget');
  assert.ok(html.includes('<ul class="persona-history-list">'));
  assert.ok(html.includes('data-persona-history-task="acme-widget/t1">Fix &lt;bug&gt;</button>'), html);
  assert.ok(!html.includes('<bug>'));
  assert.ok(html.includes('<span class="persona-history-status">完了</span>'));
  assert.ok(html.includes('2026-10-01'));
  // Unknown task is plain text (and falls back to id when title is empty).
  assert.ok(!html.includes('data-persona-history-task="other-hub/t2"'));
  assert.ok(html.includes('<span class="persona-history-title">t2</span>'));
  assert.ok(html.includes('<span class="persona-history-status">取り消し</span>'));
  // Non-done/cancelled status is 進行中.
  assert.ok(html.includes('data-persona-history-task="acme-widget/t3">Active</button>'));
  assert.ok(html.includes('<span class="persona-history-status">進行中</span>'));

  // Escapes slug and id in data attribute too.
  const injected = personaHistoryHtml([{ id: 'x"y', slug: 's<1>', title: 'ok', status: 'done', updatedAt: '<b>' }], () => true);
  assert.ok(injected.includes('data-persona-history-task="s&lt;1&gt;/x&quot;y"'), injected);
  assert.ok(!injected.includes('<b>') && injected.includes('&lt;b&gt;'));
});
