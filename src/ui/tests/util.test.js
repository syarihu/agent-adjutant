/* The Markdown the board draws (md) and the plain text it reduces to for one-line places (mdPlain), in
   src/ui/util.js, run with `node --test`. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const ctx = vm.createContext({});
vm.runInContext(fs.readFileSync(path.join(__dirname, '..', 'util.js'), 'utf8'), ctx, { filename: 'util.js' });
const { md, mdPlain } = ctx;

test('md escapes markup in text, code and tables', () => {
  for (const src of ['<script>alert(1)</script>', '`<img src=x onerror=alert(1)>`', '```\n<script>x</script>\n```',
    '| a |\n|---|\n| <img onerror=x> |']) {
    const html = md(src);
    assert.ok(!/<script|<img/.test(html), html);
    assert.ok(html.includes('&lt;'), html);
  }
});

test('a table cell keeps an escaped pipe, in a code span too, as GitHub does', () => {
  const t = md('| Command | Description |\n|---|---|\n| `adj hub [--resume\\|--new]` | a \\| b |');
  assert.ok(t.includes('<td><code>adj hub [--resume|--new]</code></td>'), t);
  assert.ok(t.includes('<td>a | b</td>'), t);
  assert.strictEqual((t.match(/<td>/g) || []).length, 2, t);
  assert.strictEqual(mdPlain('| x \\| y | z |'), 'x | y · z');
});

test('an indented fence is a code block inside its list item, and a numbered list started again keeps its number', () => {
  const t = md('1. **one**:\n   ```bash\n   adj server start\n     indented\n   ```\n   after\n\npara\n\n2. two');
  assert.ok(t.includes('<li><b>one</b>:<pre><code class="bash">adj server start\n  indented</code></pre>'), t);
  assert.ok(!t.includes('```'), t);
  assert.ok(t.includes('<ol start="2"><li>two'), t);
  assert.strictEqual(md('1. a\n2. b'), '<ol><li>a</li><li>b</li></ol>');
  assert.ok(md('  ```\n  x\n  ```').includes('<pre><code class="">x</code></pre>'));
  assert.ok(md('\t```\n\tx\n\t```').includes('<pre><code class="">x</code></pre>'));
  assert.ok(md('1000000000000000000000. big').startsWith('<ol><li>big'));
  // A fence line with a language inside a block does not close it, and what follows the real closer is drawn again.
  assert.ok(md('```md\n```js\n**literal**\n```\n# After').includes('<pre><code class="md">```js\n**literal**</code></pre><h3>After</h3>'), md('```md\n```js\n**literal**\n```\n# After'));
  // An inline code span at the start of an indented line is not a fence.
  assert.ok(md('- Example\n  ```foo```\n# Next').includes('<h3>Next</h3>'));
  assert.ok(mdPlain('  ```foo```').includes('foo'));
  // Four-backtick fences hold their text as code.
  assert.ok(md('  ````md\n  ```\n  **literal**\n  ````\n# After').includes('<pre><code class="md">```\n**literal**</code></pre><h3>After</h3>'), md('  ````md\n  ```\n  **literal**\n  ````\n# After'));
  assert.strictEqual(mdPlain('````md\n```\n**literal**\n````\n**after**'), '\n```\n**literal**\n\nafter');
  assert.ok(md('````\n**x**\n````').includes('<pre><code class="">**x**</code></pre>'), md('````\n**x**\n````'));
  assert.strictEqual(mdPlain('````\n**x**\n````'), '\n**x**\n');
  // Only spaces and tabs indent a closer: a non-breaking space before backticks is code.
  assert.ok(md('```text\nA\n\u00a0```\n**B**\n```').includes('A\n\u00a0```\n**B**</code></pre>'));
  // A tab inside a flush-left fence stays a tab.
  assert.ok(md('```make\nall:\n\t@echo ok\n```').includes('all:\n\t@echo ok'));
  // Tabs and spaces in code lines are counted as columns.
  assert.ok(md('\t```py\n    first()\n\tsecond()\n\t```').includes('first()\nsecond()'));
  assert.ok(md('````\nx\n````\n# After').includes('<h3>After</h3>'));
  // A fence left open at the end is drawn inside its item.
  assert.strictEqual(md('1. Run\n   ```sh\n   go'), '<ol><li>Run<pre><code class="sh">go</code></pre></li></ol>');
  assert.deepStrictEqual(mdPlain('- a\n  ```md\n  ```js\n  **literal**\n  ```\n**after**').split('\n'), ['a', '', '  ```js', '  **literal**', '', 'after']);
});

test('md draws the markers it reads', () => {
  assert.ok(md('**x**').includes('<b>x</b>'));
  assert.ok(md('`c`').includes('<code>c</code>'));
  assert.ok(md('- a').includes('<ul><li>a</li></ul>'));
  assert.ok(md('# h').includes('<h3>h</h3>'));
  const t = md('| a | b |\n|---|---|\n| 1 | 2 |');
  assert.ok(t.includes('<table>') && t.includes('<th>a</th>') && t.includes('<td>2</td>'), t);
});

test('md nests a list under the item it is indented under', () => {
  assert.strictEqual(md('- a\n  - b\n    1. c\n- d'), '<ul><li>a<ul><li>b<ol><li>c</li></ol></li></ul></li><li>d</li></ul>');
  // Back out to the list an item is still nested in, not to a new one at its depth.
  assert.strictEqual(md('- a\n   - b\n  - c\n- d'), '<ul><li>a<ul><li>b</li><li>c</li></ul></li><li>d</li></ul>');
  // An item nests by the indent of the item above it, not of the first item of its list.
  assert.strictEqual(md('- a\n   - b\n  - c\n    - d'), '<ul><li>a<ul><li>b</li><li>c<ul><li>d</li></ul></li></ul></li></ul>');
  // A tab is four columns.
  assert.strictEqual(md('- a\n\t- b'), '<ul><li>a<ul><li>b</li></ul></li></ul>');
  // One column of indent is not a nested list, and the other kind at the same depth starts a list of its own.
  assert.strictEqual(md('- a\n - b'), '<ul><li>a</li><li>b</li></ul>');
  assert.strictEqual(md('1. a\n- b'), '<ol><li>a</li></ol><ul><li>b</li></ul>');
});

test('md keeps a list open across a blank line before its next item, and closes it before anything else', () => {
  assert.strictEqual(md('- a\n\n  - b'), '<ul><li>a<ul><li>b</li></ul></li></ul>');
  assert.strictEqual(md('- a\n\npara'), '<ul><li>a</li></ul><p>para</p>');
});

test('mdPlain drops inline and line markers', () => {
  assert.strictEqual(mdPlain('## Title'), 'Title');
  assert.strictEqual(mdPlain('a **b** *c* ~~d~~ `e`'), 'a b c d e');
  assert.strictEqual(mdPlain('- a\n* b\n  + c'), 'a\nb\n  c');
  assert.strictEqual(mdPlain('> quoted'), 'quoted');
  assert.strictEqual(mdPlain('see [the docs](https://example.com/x)'), 'see the docs');
  assert.strictEqual(mdPlain('**Fix `foo` now**'), 'Fix foo now');
  assert.strictEqual(mdPlain('**`x`** done'), 'x done');
  assert.strictEqual(mdPlain('[`a`](https://example.com/x)'), 'a');
});

test('mdPlain blanks what only frames something and keeps what is inside', () => {
  assert.strictEqual(mdPlain('```js\nconst **a** = 1;\n```'), '\nconst **a** = 1;\n');
  assert.strictEqual(mdPlain('---\n***\n___'), '\n\n');
  assert.strictEqual(mdPlain('| a | b |\n|:--|--:|\n| 1 | 2 |'), 'a · b\n\n1 · 2');
});

test('mdPlain leaves what md does not read', () => {
  assert.strictEqual(mdPlain('snake_case and __init__'), 'snake_case and __init__');
  assert.strictEqual(mdPlain('1. first'), '1. first');
  assert.strictEqual(mdPlain(undefined), '');
  assert.strictEqual(mdPlain('`**kept**`'), '**kept**');
  assert.strictEqual(mdPlain('a \u00000\u0000 b \u00009\u0000 `x`'), 'a 0 b 9 x');
});

test('md with labelItems splits a `label: text` item and leaves other items alone', () => {
  const on = { labelItems: true };
  const item = (label, desc) => `<li class="qc-li-label-item"><span class="qc-li-label">${label}</span><span class="qc-li-desc">${desc}</span>`;
  assert.strictEqual(md('- Cache: keeps results', on), `<ul>${item('Cache', 'keeps results')}</li></ul>`);
  // Off by default: the same source is a plain item.
  assert.strictEqual(md('- Cache: keeps results'), '<ul><li>Cache: keeps results</li></ul>');
  assert.strictEqual(md('1. 原因：キャッシュが無い', on), `<ol>${item('原因', 'キャッシュが無い')}</li></ol>`);
  // The bold markers only mark the label, which is drawn bold anyway.
  assert.strictEqual(md('- **Cache**: keeps results', on), `<ul>${item('Cache', 'keeps results')}</li></ul>`);
  assert.strictEqual(md('- **Cache:** keeps results', on), `<ul>${item('Cache', 'keeps results')}</li></ul>`);
  assert.strictEqual(md('- **Cache** keeps results', on), `<ul>${item('Cache', 'keeps results')}</li></ul>`);
  // Not a label: a URL, a code span, a sentence, a label too long, a colon with nothing after it, a bold item with nothing after it.
  for (const src of ['- http://example.com/a', '- `a`: b', '- It was slow. Then: it broke', `- ${'x'.repeat(41)}: y`, '- Cache:', '- **Cache**', '- see [a](https://x.y): z']) {
    assert.ok(!md(src, on).includes('qc-li-label'), src);
  }
  // A `*` in a plain label is emphasis that is not closed in it; an underscore in an identifier is not.
  for (const src of ['- **Risk: data loss**', '- *Risk*: data loss', '- ~~Risk: data loss~~', '- **src/x.js:64** the parser', '- **Risk: data loss** occurs on retry']) assert.ok(!md(src, on).includes('qc-li-label'), src);
  assert.strictEqual(md('- snake_case: x', on), `<ul>${item('snake_case', 'x')}</li></ul>`);
  // The closing `**` must be followed by a colon or a space, and something must follow: `**API**s` is a bold word, `**Cache**:` is bold text.
  for (const src of ['- **API**s remain compatible', '- **Cache**:', '- **Cache**: : x', '- Done. Next: go', '- Done! Next: go']) {
    assert.ok(!md(src, on).includes('qc-li-label'), src);
  }
  // A `.` inside a word is not a sentence end, and the length is counted on the text as written.
  assert.strictEqual(md('- Node.js: serves the board', on), `<ul>${item('Node.js', 'serves the board')}</li></ul>`);
  const amp = 'A&B '.repeat(9).trim();
  assert.ok(amp.length <= 40 && amp.length + 4 * 8 > 40);
  assert.ok(md(`- ${amp}: x`, on).includes('qc-li-label-item'));
  // A nested list stays inside the item that has a label.
  assert.strictEqual(md('- A: b\n  - c: d\n- e', on), `<ul>${item('A', 'b')}<ul>${item('c', 'd')}</li></ul></li><li>e</li></ul>`);
});

test('md with labelItems escapes the label and the description', () => {
  const html = md('- <img src=x onerror=1>: <script>x</script>', { labelItems: true });
  assert.ok(html.includes('qc-li-label') && html.includes('&lt;img') && html.includes('&lt;script&gt;'), html);
  assert.ok(!/<img|<script/.test(html), html);
});

test('large input finishes: a 1 MiB list with a blank line between its items, and a long run of blank lines (a smoke test: only a quadratic blow-up fails it)', () => {
  const list = `${'- item of the list\n\n'.repeat(55000)}`;
  assert.ok(list.length > 1000000, String(list.length));
  let started = Date.now();
  const html = md(list);
  assert.ok(Date.now() - started < 5000, `list: ${Date.now() - started} ms`);
  assert.strictEqual(html.split('<li>').length - 1, 55000);
  assert.strictEqual(html.split('<ul>').length - 1, 1, 'one list: a blank line between items does not end it');
  started = Date.now();
  md(`- a\n${'\n'.repeat(300000)}- b\n${'\n'.repeat(300000)}tail`);
  assert.ok(Date.now() - started < 5000, `blank lines: ${Date.now() - started} ms`);
  // The look-ahead still decides as it did: a list goes on past a blank line only when an item follows.
  assert.strictEqual(md('- a\n\n- b'), '<ul><li>a</li><li>b</li></ul>');
  assert.strictEqual(md('- a\n\n\n\ntext'), '<ul><li>a</li></ul><p>text</p>');
});

test('md draws a link as before, and large input of unmatched brackets finishes (a smoke test: only a quadratic blow-up fails it)', () => {
  assert.strictEqual(md('[a](https://x.example/p?q=1)'), '<p><a href="https://x.example/p?q=1" target="_blank" rel="noopener noreferrer">a</a></p>');
  assert.ok(md('see [docs](https://a.example) and [more](http://b.example/c)').includes('>docs</a>'));
  // Relative links and images stay text.
  assert.ok(!md('[a](docs/a.md)').includes('<a '));
  assert.ok(md('![alt](https://x.example/i.png)').includes('!<a '));
  for (const [name, line] of [['[', '['.repeat(1 << 20)], ['[a](', '[a]('.repeat(1 << 18)], ['[a](https://', '[a](https://'.repeat(90000)], ['[a [b', '[a [b'.repeat(200000)]]) {
    const started = Date.now();
    md(line);
    assert.ok(Date.now() - started < 5000, `${name}: ${Date.now() - started} ms`);
  }
  // The other inline marks over a long line.
  for (const mark of ['**a', '*a', '~~a', '`a', '**', '`']) {
    const started = Date.now();
    md(mark.repeat(1 << 19));
    assert.ok(Date.now() - started < 5000, `${mark}: ${Date.now() - started} ms`);
  }
});

test('a link of any length is a link: a 4096-character address, and a query with many ampersands', () => {
  const long = `https://x.example/${'a'.repeat(4096)}`;
  assert.ok(md(`[long](${long})`).includes(`href="${long}"`));
  const query = `https://x.example/p?${Array.from({ length: 500 }, (_, i) => `k${i}=v`).join('&')}`;
  assert.ok(md(`[q](${query})`).includes('>q</a>'));
  assert.ok(md(`[${'t'.repeat(5000)}](https://x.example/)`).includes('</a>'));
  // The same output as the matcher the board had before the length limits, for ordinary and long links alike.
  const before = /\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g;
  for (const text of ['[a](https://x.example/p)', `[b](${long}) and [c](http://y.example/?a=1&amp;b=2)`, 'no link here', '[a](docs/a.md) [b](https://z.example)']) {
    const href = t => [...t.matchAll(before)].map(m => m[2]);
    const got = [...md(text).matchAll(/href="([^"]+)"/g)].map(m => m[1]);
    // md escapes before it matches, so the old matcher is run over the escaped text.
    assert.deepStrictEqual(got, href(vm.runInContext('esc', ctx)(text)), text);
  }
});

/* The matcher the board had before the link code was made linear: `mdLinks` has to do exactly what this does. */
const originalLinks = text => text.replace(/\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');

test('mdLinks does what the original link matcher did, for fixed tricky cases and for thousands of random strings', () => {
  const { mdLinks } = ctx;
  for (const text of ['[local](http://[::1]:8080/readme.md)', '[v6](https://[2001:db8::1]/)', 'a[]=1&state[]=open and [x](http://y.example)', '[a [b](https://x.example)]',
    '[[a](https://x.example)](https://y.example)', '[a](https://)', '[a](http://)', '[](https://x.example)', '[a]( https://x.example)', '[a](https://x.example/ b)', '[a](https://x.example/a b)',
    '[a](https://x.example/a)b)', '[a](https://x.example)[b](http://y.example)', '[a](https://[)', '[a](https://[])', '[a](ftp://x.example)', '[a](HTTPS://x.example)', '[a]\n(https://x.example)',
    '[a](https://x.example/\u00a0y)', '[a](https://x.example/\u3000y)', '[ [ [a](https://x.example) ] ] (https://z)', `[long](https://x.example/${'p'.repeat(5000)}) [t${'t'.repeat(5000)}](http://y.example/)`,
    'no brackets', '', '[', ']', '[]', '[](', '[a](https:/x)', '[a](http:///x)']) {
    assert.strictEqual(mdLinks(text), originalLinks(text), JSON.stringify(text.slice(0, 80)));
  }
  // A small deterministic generator: noise over the characters that matter, and pieces that are links (or nearly) built from valid parts.
  const alphabet = ['[', ']', '(', ')', 'h', 't', 'p', 's', ':', '/', 'a', ' ', '&', '[', ']', '(', ')', 'http://', 'https://', '\n', '\u00a0'];
  const labels = ['a', 'docs', 'a b', 'x[y', 'a [b', '日本語', '&amp;', 'q?'];
  const urls = ['x.example', 'x.example/p?q=1&amp;r=2', '[::1]:8080/readme.md', 'a/b(c', 'x.example/a b', 'y.example/#f', ''];
  // mulberry32: a generator whose low bits are as good as its high ones (the one it replaces cycled through a few hundred strings).
  let seed = 12345;
  const next = n => {
    seed = (seed + 0x6d2b79f5) | 0;
    let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return Math.floor((((t ^ (t >>> 14)) >>> 0) / 4294967296) * n);
  };
  const piece = () => {
    if (next(3) > 0) return alphabet[next(alphabet.length)];
    const link = `[${labels[next(labels.length)]}](${['http://', 'https://', 'ftp://', ''][next(4)]}${urls[next(urls.length)]})`;
    // Cut or broken sometimes, so that a near miss is as likely as a match.
    return next(4) === 0 ? link.slice(0, 1 + next(link.length)) : link;
  };
  const seen = new Set();
  let linked = 0;
  let plain = 0;
  for (let round = 0; round < 6000; round++) {
    let text = '';
    for (let k = next(14); k > 0; k--) text += piece();
    const want = originalLinks(text);
    assert.strictEqual(mdLinks(text), want, JSON.stringify(text));
    seen.add(text);
    if (want !== text) linked++;
    else plain++;
  }
  // The corpus is varied, and both outcomes (a link, and no link) are well represented, so the equality above means something.
  assert.ok(seen.size > 4000, `${seen.size} distinct strings`);
  assert.ok(linked > 1000, `${linked} strings with a link`);
  assert.ok(plain > 1000, `${plain} strings without one`);
});

test('a link with a bracketed host, state[]=open in a line and nested brackets are drawn as they always were', () => {
  assert.ok(md('[local](http://[::1]:8080/readme.md)').includes('href="http://[::1]:8080/readme.md"'));
  assert.ok(!md('state[]=open and a[1]').includes('<a '));
  assert.ok(md('[a [b](https://x.example)').includes('>a [b</a>'));
  for (const text of ['[x](https://)', '[x](http://)']) assert.ok(!md(text).includes('<a '), text);
  const long = `[a](https://[::1]/${'p'.repeat(5000)})`;
  assert.ok(md(long).includes('<a '));
  for (const line of ['[a](https://['.repeat(80000), '[a](http://[::1'.repeat(70000), '[::1]('.repeat(170000), '['.repeat(1 << 20), '[a](https://'.repeat(90000)]) {
    const started = Date.now();
    md(line);
    assert.ok(Date.now() - started < 5000, `${line.slice(0, 12)}: ${Date.now() - started} ms`);
  }
});

test('md with autolink makes a bare http(s) address a link that opens outside the board, and md without it does not', () => {
  const a = url => `<a href="${url}" target="_blank" rel="noopener noreferrer">${url}</a>`;
  assert.strictEqual(md('see https://github.com/o/r/pull/12', { autolink: true }), `<p>see ${a('https://github.com/o/r/pull/12')}</p>`);
  assert.strictEqual(md('see https://github.com/o/r/pull/12'), '<p>see https://github.com/o/r/pull/12</p>');
  assert.ok(md('- http://localhost:8080/x?a=1&b=2', { autolink: true }).includes(a('http://localhost:8080/x?a=1&amp;b=2')));
});

test('autolink leaves out the punctuation that ends a sentence after an address', () => {
  const { mdAutoLinks } = ctx;
  const a = url => `<a href="${url}" target="_blank" rel="noopener noreferrer">${url}</a>`;
  const u = 'https://example.com/a';
  for (const tail of ['.', ',', ':', ';', '!', '?', ')', '。', '、', '）', '」', '』', '】']) {
    assert.strictEqual(mdAutoLinks(`${u}${tail} next`), `${a(u)}${tail} next`, tail);
  }
  assert.strictEqual(mdAutoLinks(`(${u}).`), `(${a(u)}).`);
  assert.strictEqual(mdAutoLinks(`${u}を見て`), `${a(u)}を見て`);
  assert.strictEqual(mdAutoLinks('https://en.wikipedia.org/wiki/Foo_(bar)'), a('https://en.wikipedia.org/wiki/Foo_(bar)'));
  assert.strictEqual(mdAutoLinks(`&quot;${u}&quot;`), `&quot;${a(u)}&quot;`);
});

test('autolink keeps an address in a code span, a code block or a link already made from [text](url) as it is', () => {
  const a = url => `<a href="${url}" target="_blank" rel="noopener noreferrer">${url}</a>`;
  assert.strictEqual(md('run `curl https://example.com/x`', { autolink: true }), '<p>run <code>curl https://example.com/x</code></p>');
  assert.strictEqual(md('```\nhttps://example.com/x\n```', { autolink: true }), '<pre><code class="">https://example.com/x</code></pre>');
  assert.strictEqual(md('[PR](https://example.com/p/1) and https://example.com/p/2', { autolink: true }),
    `<p><a href="https://example.com/p/1" target="_blank" rel="noopener noreferrer">PR</a> and ${a('https://example.com/p/2')}</p>`);
  assert.strictEqual(md('[https://example.com/p/1](https://example.com/p/1)', { autolink: true }),
    '<p><a href="https://example.com/p/1" target="_blank" rel="noopener noreferrer">https://example.com/p/1</a></p>');
});

test('autolink makes only http and https links', () => {
  const { mdAutoLinks } = ctx;
  for (const s of ['ftp://example.com/x', 'javascript:alert(1)', 'file:///etc/passwd', 'mailto:a@example.com', 'xhttps://example.com',
    'https://', 'https://.', 'data:text/html,https']) {
    assert.strictEqual(mdAutoLinks(s), s, s);
  }
});

test('autolink keeps the ; of an address ending in &, and a long run of ) after an address takes time in proportion to its length', () => {
  const { mdAutoLinks } = ctx;
  const esc = vm.runInContext('esc', ctx);
  assert.strictEqual(mdAutoLinks(esc('https://x.com/?a=1&')), '<a href="https://x.com/?a=1&amp;" target="_blank" rel="noopener noreferrer">https://x.com/?a=1&amp;</a>');
  assert.strictEqual(mdAutoLinks(esc('https://x.com/?a=1&.')), '<a href="https://x.com/?a=1&amp;" target="_blank" rel="noopener noreferrer">https://x.com/?a=1&amp;</a>.');
  for (const tail of [')', ']', '.', ').']) {
    const started = Date.now();
    const out = mdAutoLinks(`https://a${tail.repeat(200000)}`);
    assert.ok(out.startsWith('<a href="https://a"'), out.slice(0, 40));
    assert.ok(Date.now() - started < 2000, `${tail}: ${Date.now() - started} ms`);
  }
});
