/* Links in the terminal (`terminalLinkOpens` and `openTerminalLink` in src/ui/terminal.js, and
   how `mountSessionTerminal` hands them to xterm), run with `node --test`. A link opens only on a
   click with the platform's modifier, only for http and https, and in a tab of its own. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const src = fs.readFileSync(path.join(__dirname, '..', 'terminal.js'), 'utf8');
const fns = src.match(/function terminalLinkOpens[\s\S]*?\nfunction openTerminalLink[\s\S]*?\n\}\n/);
assert.ok(fns, 'terminalLinkOpens / openTerminalLink not found in terminal.js');
const urlBlock = src.match(/^const TERMINAL_URL = .*;$/m);
assert.ok(urlBlock, 'TERMINAL_URL not found in terminal.js');
const TERMINAL_URL = vm.runInContext(`${urlBlock[0]}; TERMINAL_URL`, vm.createContext({}));
const mdBlock = src.match(/\/\* A path to a Markdown file in what the terminal shows[\s\S]*?(?=\nfunction terminalLinkOpens)/);
assert.ok(mdBlock, 'the Markdown path matcher not found in terminal.js');
const mount = src.match(/function mountSessionTerminal[\s\S]*?\n\}\n(?=\n\/\* A terminal is offered)/);
assert.ok(mount, 'mountSessionTerminal not found in terminal.js');

const load = (mac) => {
  const opened = [];
  const ctx = vm.createContext({ IS_MAC: mac, URL, window: { open: (...a) => { opened.push(a); } } });
  vm.runInContext(`${fns[0]}; ${mdBlock[0]}; this.opens = terminalLinkOpens; this.open = openTerminalLink; this.paths = terminalMarkdownPaths; this.provider = terminalMarkdownProvider;`, ctx);
  return { opens: ctx.opens, open: ctx.open, opened, paths: ctx.paths, provider: ctx.provider };
};
const cmd = { metaKey: true, ctrlKey: false };
const ctrl = { metaKey: false, ctrlKey: true };
const plain = { metaKey: false, ctrlKey: false };
const url = 'https://github.com/o/r/pull/1';

test('on macOS a link opens with Cmd+click, and not with a plain click or Ctrl+click', () => {
  const { opens } = load(true);
  assert.strictEqual(opens(cmd, url), true);
  assert.strictEqual(opens(plain, url), false);
  assert.strictEqual(opens(ctrl, url), false);
});

test('off macOS a link opens with Ctrl+click, and not with a plain click or Meta+click', () => {
  const { opens } = load(false);
  assert.strictEqual(opens(ctrl, url), true);
  assert.strictEqual(opens(plain, url), false);
  assert.strictEqual(opens(cmd, url), false);
});

test('only http and https open', () => {
  const { opens } = load(true);
  assert.strictEqual(opens(cmd, 'http://localhost:8080/b/x'), true);
  assert.strictEqual(opens(cmd, url), true);
  for (const uri of ['javascript:alert(1)', 'file:///etc/passwd', 'mailto:a@example.com', 'not a url', '', undefined]) {
    assert.strictEqual(opens(cmd, uri), false, String(uri));
  }
});

test('a link is opened in a tab of its own with no opener, and only when the click allows it', () => {
  const { open, opened } = load(true);
  open(plain, url);
  open(cmd, 'javascript:alert(1)');
  assert.deepStrictEqual(opened, []);
  // xterm's OSC 8 handler passes its range third: it is not read as the platform.
  open(cmd, url, { start: { x: 1, y: 1 }, end: { x: 2, y: 1 } });
  assert.deepStrictEqual(opened, [[url, '_blank', 'noopener,noreferrer']]);
});

test('a URL keeps one balanced pair of parentheses, and drops what only ends the sentence around it', () => {
  const found = text => (text.match(TERMINAL_URL) || [])[0];
  assert.strictEqual(found('see https://en.wikipedia.org/wiki/Rust_(programming_language) here'),
    'https://en.wikipedia.org/wiki/Rust_(programming_language)');
  assert.strictEqual(found('https://example.com/a_(b)_c'), 'https://example.com/a_(b)_c');
  assert.strictEqual(found('(see https://example.com/a)'), 'https://example.com/a');
  assert.strictEqual(found('[PR](https://github.com/o/r/pull/1)'), 'https://github.com/o/r/pull/1');
  assert.strictEqual(found('at https://example.com/a.'), 'https://example.com/a');
  assert.strictEqual(found('"https://example.com/q?x=1"'), 'https://example.com/q?x=1');
  // A long run with no closing parenthesis is matched in linear time.
  const started = Date.now();
  found(`https://example.com/${'('.repeat(1) + 'a'.repeat(5000)}`);
  assert.ok(Date.now() - started < 200);
});

test('the terminal hands both plain URLs and OSC 8 links to the same opener', async () => {
  let options = null;
  const providers = [];
  const addons = [];
  const calls = [];
  class FakeTerminal {
    constructor(o) { options = o; this.cols = 80; this.rows = 24; this.unicode = {}; }
    loadAddon(a) { addons.push(a); }
    open() {}
    onData() {}
    onBinary() {}
    onResize() {}
    attachCustomKeyEventHandler() {}
    registerLinkProvider(p) { providers.push(p); }
    focus() {}
    write() {}
    dispose() {}
  }
  class WebLinks { constructor(handler, options) { this.handler = handler; this.options = options; } }
  const ctx = vm.createContext({
    loadXterm: () => Promise.resolve(),
    Terminal: FakeTerminal,
    appShellTerminalOptions: () => ({}),
    IS_MAC: true,
    FitAddon: { FitAddon: class { fit() {} } },
    Unicode11Addon: { Unicode11Addon: class {} },
    WebLinksAddon: { WebLinksAddon: WebLinks },
    TERMINAL_URL,
    openTerminalLink: (...a) => calls.push(a),
    WebSocket: class { static OPEN = 1; send() {} close() {} },
    ResizeObserver: class { observe() {} disconnect() {} },
    TextEncoder,
    requestAnimationFrame: () => 1,
    cancelAnimationFrame() {},
    location: { protocol: 'http:', host: 'x' },
    TOKEN: 't',
    BASE: '',
    JSON,
    encodeURIComponent,
  });
  vm.runInContext(`${mount[0]}; this.mount = mountSessionTerminal;`, ctx);
  ctx.mount({ classList: { add() {}, remove() {} }, textContent: '', clientWidth: 1, clientHeight: 1 }, { sessionId: 's' });
  await new Promise(r => setImmediate(r));
  assert.strictEqual(options.linkHandler.allowNonHttpProtocols, false);
  options.linkHandler.activate(cmd, url, { start: { x: 1, y: 1 }, end: { x: 2, y: 1 } });
  const web = addons.find(a => a instanceof WebLinks);
  assert.ok(web, 'the web-links addon is loaded');
  assert.strictEqual(web.options.urlRegex, TERMINAL_URL);
  web.handler(cmd, url);
  assert.deepStrictEqual(calls.map(c => c.slice(0, 2)), [[cmd, url], [cmd, url]]);
});

const found = text => Array.from(load(true).paths(text), m => m.path);

test('a Markdown path is found bare, with ./, absolute, with a position after it, and in quotes, backticks and brackets', () => {
  assert.deepStrictEqual(found('see README.md for it'), ['README.md']);
  assert.deepStrictEqual(found('docs/design/plan.md'), ['docs/design/plan.md']);
  assert.deepStrictEqual(found('wrote ./docs/a.md now'), ['./docs/a.md']);
  assert.deepStrictEqual(found('at /Users/x/repo/docs/a.md'), ['/Users/x/repo/docs/a.md']);
  assert.deepStrictEqual(found('docs/a.md:12'), ['docs/a.md']);
  assert.deepStrictEqual(found('docs/a.md:12:5: note'), ['docs/a.md']);
  assert.deepStrictEqual(found('"docs/a.md" and \'b.md\' and `c.md`'), ['docs/a.md', 'b.md', 'c.md']);
  assert.deepStrictEqual(found('[plan](docs/a.md) (see docs/b.md) <c.md> [d.md]'), ['docs/a.md', 'docs/b.md', 'c.md', 'd.md']);
  assert.deepStrictEqual(found('日本語/設計.md を読んだ'), ['日本語/設計.md']);
  assert.deepStrictEqual(found('「docs/a.md」と、docs/b.md。'), ['docs/a.md', 'docs/b.md']);
  assert.deepStrictEqual(found('UP.MD'), ['UP.MD']);
});

test('what a sentence puts after a path is not part of it', () => {
  assert.deepStrictEqual(found('Edit docs/a.md.'), ['docs/a.md']);
  assert.deepStrictEqual(found('docs/a.md, docs/b.md; docs/c.md: done!'), ['docs/a.md', 'docs/b.md', 'docs/c.md']);
  assert.deepStrictEqual(found('docs/a.md:12.'), ['docs/a.md']);
  assert.deepStrictEqual(found('(docs/a.md)'), ['docs/a.md']);
});

test('what is not a Markdown path is left alone: other extensions, a bare .md, and URLs, which are the web-links addon\'s', () => {
  assert.deepStrictEqual(found('a.markdown a.md.bak notes.mdx md .md dir/.md'), []);
  assert.deepStrictEqual(found('https://example.com/docs/a.md'), []);
  assert.deepStrictEqual(found('file:///tmp/a.md and ssh://h/a.md'), []);
  assert.deepStrictEqual(found('https://example.com/a.md docs/b.md'), ['docs/b.md']);
  assert.deepStrictEqual(found(''), []);
});

test('the offsets of a match are into the text, end excluded', () => {
  const [m] = load(true).paths('  see docs/a.md:3 now');
  assert.deepStrictEqual({ ...m }, { start: 6, end: 15, path: 'docs/a.md' });
});

/* A buffer line as xterm gives it: a cell has its characters and width (0 for the second half of a wide one). */
function fakeLine(text, cols = 40, isWrapped = false) {
  const cells = [];
  for (const ch of text) {
    const wide = /[\u3000-\u9fff\uff00-\uffef]/.test(ch);
    cells.push({ getChars: () => ch, getWidth: () => (wide ? 2 : 1) });
    if (wide) cells.push({ getChars: () => '', getWidth: () => 0 });
  }
  while (cells.length < cols) cells.push({ getChars: () => '', getWidth: () => 1 });
  return { length: cols, isWrapped, getCell: x => cells[x] };
}
const linksOf = (line, onPath = () => {}) => {
  const lines = [fakeLine('x'), line];
  let got;
  load(true).provider({ buffer: { active: { getLine: y => lines[y] } } }, onPath).provideLinks(2, l => { got = l; });
  return got;
};

test('a link covers the cells of its path, 1-based and end included', () => {
  const [link] = linksOf(fakeLine('see docs/a.md now'));
  assert.deepStrictEqual(JSON.parse(JSON.stringify(link.range)), { start: { x: 5, y: 2 }, end: { x: 13, y: 2 } });
  assert.strictEqual(link.text, 'docs/a.md');
  assert.strictEqual(linksOf(fakeLine('nothing here')), undefined);
});

test('a wide character takes two cells, so a path after Japanese text is found in the cells where it is, and its own wide characters are covered whole', () => {
  // 「設計を」 is six cells, then a space: the path starts at the eighth cell.
  const [after] = linksOf(fakeLine('設計を docs/a.md'));
  assert.deepStrictEqual(JSON.parse(JSON.stringify(after.range)), { start: { x: 8, y: 2 }, end: { x: 16, y: 2 } });
  // 設計.md: two wide characters (four cells) and `.md`: seven cells.
  const [own] = linksOf(fakeLine('x 設計.md'));
  assert.deepStrictEqual(JSON.parse(JSON.stringify(own.range)), { start: { x: 3, y: 2 }, end: { x: 9, y: 2 } });
  assert.strictEqual(own.text, '設計.md');
});

test('a link opens only on a click with the platform modifier, and then says the path', () => {
  const said = [];
  const [link] = linksOf(fakeLine('docs/a.md'), p => said.push(p));
  link.activate(plain, 'docs/a.md');
  link.activate(ctrl, 'docs/a.md');
  assert.deepStrictEqual(said, []);
  link.activate(cmd, 'docs/a.md');
  assert.deepStrictEqual(said, ['docs/a.md']);
  // Off macOS it is Ctrl.
  const off = [];
  let got;
  load(false).provider({ buffer: { active: { getLine: () => fakeLine('docs/a.md') } } }, p => off.push(p)).provideLinks(1, l => { got = l; });
  got[0].activate(cmd, 'docs/a.md');
  got[0].activate(ctrl, 'docs/a.md');
  assert.deepStrictEqual(off, ['docs/a.md']);
});

test('a line xterm has not got gives no links', () => {
  let called = 'no';
  load(true).provider({ buffer: { active: { getLine: () => undefined } } }, () => {}).provideLinks(9, l => { called = l; });
  assert.strictEqual(called, undefined);
});

test('the terminal registers the Markdown link provider only when it is given what to call', async () => {
  for (const given of [false, true]) {
    const providers = [];
    class FakeTerminal {
      constructor() { this.cols = 80; this.rows = 24; this.unicode = {}; }
      loadAddon() {}
      open() {}
      onData() {}
      onBinary() {}
      onResize() {}
      attachCustomKeyEventHandler() {}
      registerLinkProvider(p) { providers.push(p); }
      focus() {}
      write() {}
      dispose() {}
    }
    const ctx = vm.createContext({
      loadXterm: () => Promise.resolve(), Terminal: FakeTerminal, appShellTerminalOptions: () => ({}), IS_MAC: true,
      FitAddon: { FitAddon: class { fit() {} } }, Unicode11Addon: { Unicode11Addon: class {} }, WebLinksAddon: { WebLinksAddon: class {} },
      TERMINAL_URL, terminalMarkdownProvider: (term, onPath) => ({ term, onPath }), openTerminalLink() {},
      WebSocket: class { static OPEN = 1; send() {} close() {} }, ResizeObserver: class { observe() {} disconnect() {} }, TextEncoder,
      requestAnimationFrame: () => 1, cancelAnimationFrame() {}, location: { protocol: 'http:', host: 'x' }, TOKEN: 't', BASE: '', JSON, encodeURIComponent,
    });
    vm.runInContext(`${mount[0]}; this.mount = mountSessionTerminal;`, ctx);
    const onMarkdownPath = () => {};
    ctx.mount({ classList: { add() {}, remove() {} }, textContent: '', clientWidth: 1, clientHeight: 1 }, given ? { sessionId: 's', onMarkdownPath } : { sessionId: 's' });
    await new Promise(r => setImmediate(r));
    assert.strictEqual(providers.length, given ? 1 : 0);
    if (given) assert.strictEqual(providers[0].onPath, onMarkdownPath);
  }
});

test('a quoted path may hold spaces, in double, single or backtick quotes', () => {
  assert.deepStrictEqual(found('open "docs/release notes.md" now'), ['docs/release notes.md']);
  assert.deepStrictEqual(found("open 'docs/release notes.md' now"), ['docs/release notes.md']);
  assert.deepStrictEqual(found('open `docs/release notes.md` now'), ['docs/release notes.md']);
  // The words inside are not offered again, and a plain one beside it still is.
  assert.deepStrictEqual(found('"a b.md" and c.md'), ['a b.md', 'c.md']);
  assert.deepStrictEqual(found('"x.md" "y z.md"'), ['x.md', 'y z.md']);
  const [m] = load(true).paths('go "my notes.md"');
  assert.deepStrictEqual({ start: m.start, end: m.end }, { start: 4, end: 15 });
});

test('a quote left open, or a quoted run that is not a Markdown path, falls back to the words in it', () => {
  assert.deepStrictEqual(found('"docs/release notes.md'), ['notes.md']);
  assert.deepStrictEqual(found('say "hello world" then docs/a.md'), ['docs/a.md']);
  assert.deepStrictEqual(found("it's docs/a.md and 'b.md'"), ['docs/a.md', 'b.md']);
  assert.deepStrictEqual(found('" a b.md"'), ['b.md']);
  assert.deepStrictEqual(found('"https://example.com/a b.md"'), []);
});

/* Buffer rows for the provider: `rows` are `[text, wrapped]`, each 20 cells wide. Returns the links given for 1-based row `y`. */
const linksIn = (rows, y) => {
  const lines = rows.map(([text, wrapped]) => fakeLine(text, 20, !!wrapped));
  let got;
  load(true).provider({ buffer: { active: { getLine: i => lines[i] } } }, () => {}).provideLinks(y, l => { got = l; });
  return got;
};
const rangeOf = link => JSON.parse(JSON.stringify(link.range));

test('a path the terminal wrapped is one link whose range runs over both rows, offered from either row', () => {
  // `docs/design/plan.md` is 19 cells: it starts at cell 5 of a 20-cell row and wraps before `.md`.
  const rows = [['see docs/design/plan', false], ['.md', true]];
  for (const y of [1, 2]) {
    const links = linksIn(rows, y);
    assert.strictEqual(links.length, 1, `row ${y}`);
    assert.strictEqual(links[0].text, 'docs/design/plan.md');
    assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 5, y: 1 }, end: { x: 3, y: 2 } });
  }
});

test('a row that ends in a space, then a path at the first cell of a wrapped row, is a link of its own', () => {
  const links = linksIn([['some words here    ', false], ['README.md', true]], 2);
  assert.strictEqual(links.length, 1);
  assert.strictEqual(links[0].text, 'README.md');
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 1, y: 2 }, end: { x: 9, y: 2 } });
  assert.strictEqual(linksIn([['some words here    ', false], ['README.md', true]], 1), undefined);
});

test('a quoted path with a space that the wrap cut in the middle of a word is the one whole path, and no fragment', () => {
  const rows = [['open "docs/release n', false], ['otes.md" now', true]];
  for (const y of [1, 2]) {
    const links = linksIn(rows, y);
    assert.strictEqual(links.length, 1, `row ${y}`);
    assert.strictEqual(links[0].text, 'docs/release notes.md');
  }
});

test('Japanese text before a wrapped path does not move it: the cells are counted, not the characters', () => {
  // 設計を is six cells and a space, the path then starts at cell 8 of 20 and wraps after its first letter of `plan`.
  const links = linksIn([['設計を docs/design/p', false], ['lan.md', true]], 2);
  assert.strictEqual(links.length, 1);
  assert.strictEqual(links[0].text, 'docs/design/plan.md');
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 8, y: 1 }, end: { x: 6, y: 2 } });
});

test('rows that are not wrapped are separate lines, and a link is given for the row it is on only', () => {
  const rows = [['docs/a', false], ['b.md', false]];
  assert.strictEqual(linksIn(rows, 1), undefined);
  assert.strictEqual(linksIn(rows, 2)[0].text, 'b.md');
  assert.strictEqual(linksIn([['x', false]], 5), undefined);
});

test('the tail of a URL the web-links addon stops inside is not offered as a path', () => {
  assert.deepStrictEqual(found("https://example.org/it's/README.md"), []);
  assert.deepStrictEqual(found("(see https://example.org/it's/README.md) and docs/a.md"), ['docs/a.md']);
  assert.deepStrictEqual(found('https://example.org/a b/README.md'), ['b/README.md']);
  // A URL in a wrapped logical line is a word with `://` all the same.
  assert.strictEqual(linksIn([['https://ex.org/it_ab', false], ["'s/README.md", true]], 2), undefined);
});

/* ── the real xterm: the bundled one runs in Node, so the provider is checked against the buffer it really builds ── */
const { Terminal: RealTerminal } = require('../vendor/xterm/xterm.js');
async function realLinks(cols, text, y) {
  const term = new RealTerminal({ cols, rows: 12, allowProposedApi: true });
  await new Promise(resolve => term.write(text, resolve));
  let got;
  load(true).provider(term, () => {}).provideLinks(y, l => { got = l; });
  term.dispose();
  return got;
}

test('a wide character that did not fit leaves an empty cell at the row\'s end, which is not a space in the path', async () => {
  // 10 columns: `see docs/` fills 9 cells and 設 (two cells) does not fit, so the row ends in one empty cell and 設計.md goes to the next row.
  for (const y of [1, 2]) {
    const links = await realLinks(10, 'see docs/設計.md', y);
    assert.strictEqual(links.length, 1, `row ${y}`);
    assert.strictEqual(links[0].text, 'docs/設計.md');
    assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 5, y: 1 }, end: { x: 7, y: 2 } });
  }
  // A real space at the end of a row is a space: the path does not run on through it.
  const spaced = await realLinks(10, 'see docs/  設計.md', 2);
  assert.ok(!spaced || spaced.every(l => l.text !== 'docs/設計.md'));
});

test('the wrap cases, as the real terminal builds them', async () => {
  let links = await realLinks(20, 'see docs/design/plan.md', 2);
  assert.strictEqual(links.length, 1);
  assert.strictEqual(links[0].text, 'docs/design/plan.md');
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 5, y: 1 }, end: { x: 3, y: 2 } });
  // A row that is full of words and spaces, then a path that starts the next row.
  links = await realLinks(20, 'some words here     README.md', 2);
  assert.deepStrictEqual(Array.from(links, l => l.text), ['README.md']);
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 1, y: 2 }, end: { x: 9, y: 2 } });
  assert.strictEqual(await realLinks(20, 'some words here     README.md', 1), undefined);
  // A quoted path with a space, cut in the middle of a word.
  for (const y of [1, 2]) {
    links = await realLinks(20, 'open "docs/release notes.md" now', y);
    assert.deepStrictEqual(Array.from(links, l => l.text), ['docs/release notes.md']);
  }
  // Japanese text before a wrapped path.
  links = await realLinks(20, '設計を docs/design/plan.md', 2);
  assert.strictEqual(links[0].text, 'docs/design/plan.md');
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 8, y: 1 }, end: { x: 6, y: 2 } });
  // Rows that were not wrapped are separate lines.
  assert.strictEqual(await realLinks(20, 'docs/a\r\nb.md', 1), undefined);
});

test('a quoted run inside a URL is not offered either', () => {
  assert.deepStrictEqual(found("https://example.org/'notes.md'/index"), []);
  assert.deepStrictEqual(found('see https://example.org/"a b.md"/x and "c d.md"'), ['c d.md']);
  assert.deepStrictEqual(found('https://example.org/`n.md`'), []);
});

test('the matcher is linear: a long line with no path, or with a long run of colons, takes no noticeable time', () => {
  const json = `{${Array.from({ length: 4000 }, (_, i) => `"k${i}":[${i},"v"]`).join(',')}}`;
  assert.ok(json.length > 64000, String(json.length));
  const { paths } = load(true);
  let started = Date.now();
  assert.strictEqual(paths(json).length, 0);
  assert.ok(Date.now() - started < 200, `json: ${Date.now() - started} ms`);
  started = Date.now();
  assert.strictEqual(paths(`a.md${':1'.repeat(40000)}`).length, 0);
  assert.strictEqual(paths('"'.repeat(30000)).length, 0);
  assert.strictEqual(paths("'x ".repeat(20000)).length, 0);
  assert.strictEqual(paths('https://x/'.repeat(8000)).length, 0);
  assert.ok(Date.now() - started < 400, `runs: ${Date.now() - started} ms`);
  // Many paths are found in time, each once.
  started = Date.now();
  assert.strictEqual(paths('docs/a.md '.repeat(8000)).length, 8000);
  assert.ok(Date.now() - started < 400, `many: ${Date.now() - started} ms`);
});

test('where the rows read are not the whole line, nothing near the cut edge is offered: no link is better than one to another file', async () => {
  // 10 columns: `prefixdir/` then 100 `d/` then `README.md` is 219 cells over 22 rows, and row 22 is read with the top of the line cut off.
  const long = `prefixdir/${'d/'.repeat(100)}README.md`;
  assert.strictEqual(await realLinks(10, long, 22), undefined);
  // The same line that fits the window is one path, and the link is the whole of it.
  const fits = await realLinks(10, `prefixdir/${'d/'.repeat(10)}README.md`, 1);
  assert.strictEqual(fits.length, 1);
  assert.strictEqual(fits[0].text, `prefixdir/${'d/'.repeat(10)}README.md`);
  // The bottom edge is the same: row 1 reads 21 rows, the last of them ends exactly at `README.md`, and the line goes on (`/more`).
  const tail = `${'d/'.repeat(100)}/README.md/more`;
  assert.strictEqual(await realLinks(10, tail, 1), undefined);
  // Not clipped, the same run is the path it is (`README.md/more` is not one).
  assert.strictEqual(await realLinks(10, `${'d/'.repeat(10)}/README.md`, 1).then(l => l.length), 1);
});

test('a tab leaves blanks that are spaces: only the one cell a wide character left empty is dropped', async () => {
  // 9 columns: `docs/`, a tab to cell 8, and 設計.md that does not fit the one cell left, so it goes to the next row.
  for (const y of [1, 2]) {
    const links = await realLinks(9, 'docs/\t設計.md', y);
    assert.deepStrictEqual(Array.from(links ?? [], l => l.text), y === 2 ? ['設計.md'] : [], `row ${y}`);
  }
  // The padding case still joins, which the tab case must not be mistaken for.
  assert.strictEqual((await realLinks(10, 'see docs/設計.md', 2))[0].text, 'docs/設計.md');
});

test('a quoted path too long to be one offers nothing in it, and neither does a bare run that long', () => {
  const long = `${'a/'.repeat(600)}notes.md`;
  const { paths } = load(true);
  assert.deepStrictEqual(Array.from(paths(`"${long}"`), m => m.path), []);
  assert.deepStrictEqual(Array.from(paths(`"${'word '.repeat(300)}notes.md"`), m => m.path), []);
  assert.deepStrictEqual(Array.from(paths(`'${long}'`), m => m.path), []);
  assert.deepStrictEqual(Array.from(paths(long), m => m.path), []);
  assert.deepStrictEqual(Array.from(paths(`${'x'.repeat(2000)}.md`), m => m.path), []);
  // Just inside the limit is still a path.
  const fits = `${'a'.repeat(1000)}.md`;
  assert.deepStrictEqual(Array.from(paths(fits), m => m.path), [fits]);
});
