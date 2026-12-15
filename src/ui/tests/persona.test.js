/* The persona badge's pure parts (src/ui/persona.js), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const ctx = vm.createContext({ esc });
vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'persona.js'), 'utf8') + '\nthis.api = { personaAvatarHtml, personaHtml, personaIconHtml, personaName, personaTip, PERSONA_TIP };', ctx, { filename: 'persona.js' });
const { personaAvatarHtml, personaHtml, personaIconHtml, personaName, personaTip, PERSONA_TIP } = ctx.api;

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
