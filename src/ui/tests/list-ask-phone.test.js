/* 「依頼する」 at the lower right of the list on a phone-width window (src/ui/my-work.css), run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const read = name => fs.readFileSync(path.join(__dirname, '..', name), 'utf8');
/* The sheet without comments, split into what is inside its phone-width blocks and what is not. */
function split(name) {
  let rest = read(name).replace(/\/\*[\s\S]*?\*\//g, '');
  let phone = '';
  for (let at; (at = rest.indexOf('@media (max-width: 720px)')) >= 0;) {
    let end = rest.indexOf('{', at);
    for (let depth = 1; depth; ) { end++; if (rest[end] === '{') depth++; else if (rest[end] === '}') depth--; }
    phone += rest.slice(at, end + 1);
    rest = rest.slice(0, at) + rest.slice(end + 1);
  }
  return { phone, rest };
}

test('the button floats only on a phone-width window, and only in 「いまの仕事」 and the TODO', () => {
  const { phone, rest } = split('my-work.css');
  assert.doesNotMatch(rest, /list-fab|#wk-req-btn/);
  const rules = phone.match(/[^{}]*(?:#list-ask|#wk-req-btn)[^{}]*\{/g);
  assert.ok(rules.length >= 3);
  for (const r of rules) assert.match(r, /^\s*body:is\(\.view-work, \.view-todo\) /);
});

test('hiding the button in 「レビュー」 still works: the phone rule sets no display', () => {
  const rule = split('my-work.css').phone.match(/#list-ask \{([^}]*)\}/)[1];
  assert.doesNotMatch(rule, /display/);
});

test('there is one button, and its text stays its accessible name', () => {
  const html = read('page-body.html');
  assert.strictEqual(html.match(/id="wk-req-btn"/g).length, 1);
  assert.match(html, /<span class="wk-req-lbl">依頼する<\/span>/);
  assert.doesNotMatch(split('my-work.css').phone.match(/\.wk-req-lbl \{([^}]*)\}/)[1], /display|visibility/);
});

test('the empty list says where the button is only on a phone-width window', () => {
  const { phone, rest } = split('my-work-row-html.css');
  assert.match(rest, /\.wk-empty-where \{ display: none; \}/);
  assert.match(phone, /\.wk-empty-where \{ display: inline; \}/);
});
