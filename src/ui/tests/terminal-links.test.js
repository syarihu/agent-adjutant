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
  // A long run with no closing parenthesis finishes.
  const started = Date.now();
  found(`https://example.com/${'('.repeat(1) + 'a'.repeat(5000)}`);
  assert.ok(Date.now() - started < 5000);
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
    document: { hidden: false, addEventListener() {}, removeEventListener() {} },
    clearTimeout,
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
/* The first row of the buffer gives no link (it may continue a row that has scrolled away), so the rows the tests mean to read are the second
   and the ones after it, below a blank row. `down` is what the provider is asked for, and `shifted` gives the links back in the test's own
   numbering, the blank row not counted. */
const shifted = links => links && links.map(l => ({ ...l, range: { start: { ...l.range.start, y: l.range.start.y - 1 }, end: { ...l.range.end, y: l.range.end.y - 1 } } }));
const linksOf = (line, onPath = () => {}) => {
  // The one row the test means, with a blank row above it and nothing below.
  const lines = [fakeLine('', line.length), line];
  let got;
  load(true).provider({ cols: line.length, buffer: { active: { getLine: y => lines[y] } } }, onPath).provideLinks(2, l => { got = l; });
  return shifted(got);
};

test('a link covers the cells of its path, 1-based and end included', () => {
  const [link] = linksOf(fakeLine('see docs/a.md now'));
  assert.deepStrictEqual(JSON.parse(JSON.stringify(link.range)), { start: { x: 5, y: 1 }, end: { x: 13, y: 1 } });
  assert.strictEqual(link.text, 'docs/a.md');
  assert.strictEqual(linksOf(fakeLine('nothing here')), undefined);
});

test('a wide character takes two cells, so a path after Japanese text is found in the cells where it is, and its own wide characters are covered whole', () => {
  // 「設計を」 is six cells, then a space: the path starts at the eighth cell.
  const [after] = linksOf(fakeLine('設計を docs/a.md'));
  assert.deepStrictEqual(JSON.parse(JSON.stringify(after.range)), { start: { x: 8, y: 1 }, end: { x: 16, y: 1 } });
  // 設計.md: two wide characters (four cells) and `.md`: seven cells.
  const [own] = linksOf(fakeLine('x 設計.md'));
  assert.deepStrictEqual(JSON.parse(JSON.stringify(own.range)), { start: { x: 3, y: 1 }, end: { x: 9, y: 1 } });
  assert.strictEqual(own.text, '設計.md');
});

test('a link opens only on a click with the platform modifier, and then says the path', () => {
  const said = [];
  const [link] = linksOf(fakeLine('x docs/a.md'), p => said.push(p));
  link.activate(plain, 'docs/a.md');
  link.activate(ctrl, 'docs/a.md');
  assert.deepStrictEqual(said, []);
  link.activate(cmd, 'docs/a.md');
  assert.deepStrictEqual(said, ['docs/a.md']);
  // Off macOS it is Ctrl.
  const off = [];
  let got;
  load(false).provider({ cols: 40, buffer: { active: { getLine: () => fakeLine('x docs/a.md') } } }, p => off.push(p)).provideLinks(2, l => { got = l; });
  got[0].activate(cmd, 'docs/a.md');
  got[0].activate(ctrl, 'docs/a.md');
  assert.deepStrictEqual(off, ['docs/a.md']);
});

test('a line xterm has not got gives no links', () => {
  let called = 'no';
  load(true).provider({ cols: 40, buffer: { active: { getLine: () => undefined } } }, () => {}).provideLinks(9, l => { called = l; });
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
      document: { hidden: false, addEventListener() {}, removeEventListener() {} }, clearTimeout,
    });
    vm.runInContext(`${mount[0]}; this.mount = mountSessionTerminal;`, ctx);
    const onMarkdownPath = () => {};
    ctx.mount({ classList: { add() {}, remove() {} }, textContent: '', clientWidth: 1, clientHeight: 1 }, given ? { sessionId: 's', onMarkdownPath } : { sessionId: 's' });
    await new Promise(r => setImmediate(r));
    assert.strictEqual(providers.length, given ? 1 : 0);
    if (given) assert.strictEqual(providers[0].onPath, onMarkdownPath);
  }
});

/* Buffer rows for the provider: `rows` are `[text, wrapped]`, each 20 cells wide. Returns the links given for 1-based row `y`. */
const linksIn = (rows, y) => {
  const lines = [fakeLine('', 20), ...rows.map(([text, wrapped]) => fakeLine(text, 20, !!wrapped))];
  let got;
  load(true).provider({ cols: 20, buffer: { active: { getLine: i => lines[i] } } }, () => {}).provideLinks(y + 1, l => { got = l; });
  return shifted(got);
};
const rangeOf = link => JSON.parse(JSON.stringify(link.range));

test('a path the terminal wrapped is never a link, from either row; a path whole on one row of a wrapped line is', () => {
  // `docs/design/plan.md` is 19 cells: it starts at cell 5 of a 20-cell row and wraps before `.md`.
  const rows = [['see docs/design/plan', false], ['.md', true]];
  for (const y of [1, 2]) assert.strictEqual(linksIn(rows, y), undefined, `row ${y}`);
  // Whole on one row of a wrapped line: `a/b.md` is in the first row and `x/y.md` in the second.
  const whole = [['x a/b.md  and more', false], ['y x/y.md', true]];
  assert.deepStrictEqual(Array.from(linksIn(whole, 1), l => l.text), ['a/b.md']);
  assert.deepStrictEqual(Array.from(linksIn(whole, 2), l => l.text), ['x/y.md']);
});

test('a path at the first cell of a row is no link, and the same path after something on the row is', () => {
  // It may be the rest of a path whose start has gone from the screen (scrolled away inside a scroll region, repainted by tmux, cut by a resize).
  assert.strictEqual(linksIn([['some words here    ', false], ['README.md', true]], 2), undefined);
  assert.strictEqual(linksIn([['README.md', false]], 1), undefined);
  const links = linksIn([['some words here    ', false], ['- README.md', true]], 2);
  assert.strictEqual(links.length, 1);
  assert.strictEqual(links[0].text, 'README.md');
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 3, y: 2 }, end: { x: 11, y: 2 } });
  assert.strictEqual(linksIn([['some words here    ', false], ['- README.md', true]], 1), undefined);
});

test('Japanese text before a path on one row does not move it: the cells are counted, not the characters', () => {
  // 設計を is six cells and a space, the path then starts at cell 8 of 20.
  const links = linksIn([['設計を docs/a.md', false]], 1);
  assert.strictEqual(links.length, 1);
  assert.strictEqual(links[0].text, 'docs/a.md');
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 8, y: 1 }, end: { x: 16, y: 1 } });
  // The same path broken across rows is no link.
  for (const y of [1, 2]) assert.strictEqual(linksIn([['設計を docs/design/p', false], ['lan.md', true]], y), undefined);
});

test('rows that are not wrapped are separate lines, and a link is given for the row it is on only', () => {
  const rows = [['docs/a', false], ['x b.md', false]];
  assert.strictEqual(linksIn(rows, 1), undefined);
  assert.strictEqual(linksIn(rows, 2)[0].text, 'b.md');
  assert.strictEqual(linksIn([['x', false]], 5), undefined);
});

/* ── the real xterm: the bundled one runs in Node, so the provider is checked against the buffer it really builds ── */
const { Terminal: RealTerminal } = require('../vendor/xterm/xterm.js');
async function realLinks(cols, text, y, { raw = false } = {}) {
  const term = new RealTerminal({ cols, rows: 12, allowProposedApi: true });
  // The text starts on the second row of the buffer (`at` counts from there too), below a blank one: see `shifted`. `raw` writes as it is.
  await new Promise(resolve => term.write(raw ? text : `\r\n${text}`, resolve));
  let got;
  load(true).provider(term, () => {}).provideLinks(raw ? y : y + 1, l => { got = l; });
  term.dispose();
  return raw ? got : shifted(got);
}

test('a path broken across rows is never a link, wherever the break is and whatever stood at it', async () => {
  // At the right margin a tab, a space or nothing leave the same cells, so no join of rows can be trusted. 10 columns: `read docs/` fills the
  // row, and `README.md` is on the next (with a tab, the cursor cannot move on from the last cell).
  for (const text of ['read docs/README.md', 'read docs/\tREADME.md', 'read docs/ README.md']) {
    for (const y of [1, 2]) assert.strictEqual(await realLinks(10, text, y), undefined, `${JSON.stringify(text)} row ${y}`);
  }
  // The same with the cell a wide character left empty: `see docs/` fills 9 cells and 設 does not fit.
  for (const text of ['see docs/設計.md', 'see docs/\t設計.md', 'see docs/ 設計.md']) {
    for (const y of [1, 2]) assert.strictEqual(await realLinks(10, text, y), undefined, `${JSON.stringify(text)} row ${y}`);
  }
  // A plain ASCII path wrapped over a full row: broken, so no link.
  for (const y of [1, 2]) assert.strictEqual(await realLinks(10, 'see docs/a/b.md', y), undefined);
  // A path whole on one row of a wrapped line still links, on its own row: `a/b.md` is on row 1 and `x/y.md` on row 2.
  const wrapped = 'x a/b.md  and x/y.md more';
  assert.deepStrictEqual(await textsOf(10, wrapped, 1), ['a/b.md']);
  assert.deepStrictEqual(await textsOf(10, wrapped, 2), ['x/y.md']);
  assert.deepStrictEqual(await textsOf(10, 'see a/b.md 設計.md', 1), ['a/b.md']);
});

test('the wrap cases, as the real terminal builds them', async () => {
  // A path wrapped over two rows is no link, from either row.
  for (const y of [1, 2]) assert.strictEqual(await realLinks(20, 'see docs/design/plan.md', y), undefined);
  // A row that is full of words and spaces, then a path that starts the next row: in its first cell, so no link; with something before it, a link.
  for (const y of [1, 2]) assert.strictEqual(await realLinks(20, 'some words here     README.md', y), undefined);
  const links = await realLinks(20, 'some words here    - README.md', 2);
  assert.deepStrictEqual(Array.from(links, l => l.text), ['README.md']);
  assert.deepStrictEqual(rangeOf(links[0]), { start: { x: 2, y: 2 }, end: { x: 10, y: 2 } });
  assert.strictEqual(await realLinks(20, 'some words here    - README.md', 1), undefined);
  // A quoted path with a space is two words: no link, wrapped or not.
  for (const y of [1, 2]) assert.strictEqual(await realLinks(20, 'open "docs/release notes.md" now', y), undefined);
  // Japanese text before a wrapped path.
  for (const y of [1, 2]) assert.strictEqual(await realLinks(20, '設計を docs/design/plan.md', y), undefined);
  // Rows that were not wrapped are separate lines.
  assert.strictEqual(await realLinks(20, 'docs/a\r\nb.md', 1), undefined);
});

test('a tab leaves blanks that are spaces: only the one cell a wide character left empty is dropped', async () => {
  // 9 columns: `docs/`, a tab to cell 8, and `設 a.md` that does not fit the one cell left, so it goes to the next row. The tab is not padding: the
  // row above is not possibly split (the cell before its last one is empty), and `docs/設` is not joined.
  const above = await realLinks(9, 'docs/\t設 a.md', 1);
  assert.strictEqual(above, undefined);
  const below = await realLinks(9, 'docs/\t設 a.md', 2);
  assert.deepStrictEqual(Array.from(below ?? [], l => l.text), ['a.md']);
});


test('a whole word is a path, or there is no link: one layer of punctuation around it is taken off', () => {
  for (const text of ['docs/a.md', '(docs/a.md)', '[docs/a.md]', '<docs/a.md>', '`docs/a.md`', '"docs/a.md"', "'docs/a.md'", '"docs/a.md",', 'docs/a.md,',
    'docs/a.md.', 'docs/a.md;', 'docs/a.md:', 'docs/a.md)', 'docs/a.md:12', 'docs/a.md:12:3', 'docs/a.md:12:3:', '(docs/a.md:12).', '(docs/a.md),']) {
    assert.deepStrictEqual(found(text), ['docs/a.md'], text);
  }
  assert.deepStrictEqual(found('see ./docs/a.md and /Users/x/docs/b.md and README.md and UP.MD'), ['./docs/a.md', '/Users/x/docs/b.md', 'README.md', 'UP.MD']);
  assert.deepStrictEqual(found('日本語/設計.md を読んだ'), ['日本語/設計.md']);
  const [m] = load(true).paths('  see (docs/a.md:3), now');
  assert.deepStrictEqual({ start: m.start, end: m.end }, { start: 7, end: 16 });
});

test('a name with an apostrophe inside is a path', () => {
  assert.deepStrictEqual(found("see docs/team's-notes.md"), ["docs/team's-notes.md"]);
  assert.deepStrictEqual(found("'docs/team's-notes.md'"), ["docs/team's-notes.md"]);
});

test('a word that is not all a path gives no link, and never a part of one', () => {
  for (const text of [
    'a.markdown', 'a.md.bak', 'notes.mdx', 'md', '.md', 'dir/.md', './.md',
    'https://x/README.md', 'https://example.org/a.md', 'file:///tmp/a.md', 'ssh://h/a.md',
    '~/docs/a.md', '"docs/a.md', 'docs/a.md"', '(docs/a.md', '[docs/a.md', "'docs/a.md", "docs/a.md'", '`docs/a.md', 'a"b.md', 'a`b.md',
    '"docs/release notes.md"', 'cat "docs/archive.md notes.txt"', '「docs/a.md」と', 'docs/a.mdを',
    "https://example.org/it's/README.md", "https://example.org/'notes.md'/index", "'notes.md",
  ]) {
    assert.deepStrictEqual(found(text), [], text);
  }
  assert.deepStrictEqual(found('see https://x/README.md and docs/a.md'), ['docs/a.md']);
});

test('a candidate is at most 1024 characters', () => {
  assert.deepStrictEqual(found(`${'a'.repeat(1021)}.md`), [`${'a'.repeat(1021)}.md`]);
  assert.deepStrictEqual(found(`${'a'.repeat(1022)}.md`), []);
  assert.deepStrictEqual(found(`${'a/'.repeat(600)}notes.md`), []);
  // The limit is the path's, not the word's: an enclosure and a position around a 1024-character path are fine.
  assert.deepStrictEqual(found(`(${'a'.repeat(1021)}.md:12:3),`), [`${'a'.repeat(1021)}.md`]);
});

test('large input finishes: a 64k line with no path, long runs of colons, quotes and URLs (a smoke test: only a quadratic blow-up fails it)', () => {
  const json = `{${Array.from({ length: 4000 }, (_, i) => `"k${i}":[${i},"v"]`).join(',')}}`;
  assert.ok(json.length > 64000, String(json.length));
  const { paths } = load(true);
  let started = Date.now();
  assert.strictEqual(paths(json).length, 0);
  assert.ok(Date.now() - started < 5000, `json: ${Date.now() - started} ms`);
  started = Date.now();
  assert.strictEqual(paths(`a.md${':1'.repeat(40000)}`).length, 0);
  assert.strictEqual(paths(`${'(a.md:1'.repeat(9000)} x`).length, 0);
  assert.strictEqual(paths('"'.repeat(30000)).length, 0);
  assert.strictEqual(paths('x:1 '.repeat(20000)).length, 0);
  assert.strictEqual(paths('https://x/'.repeat(8000)).length, 0);
  assert.ok(Date.now() - started < 5000, `runs: ${Date.now() - started} ms`);
  started = Date.now();
  assert.strictEqual(paths('docs/a.md '.repeat(8000)).length, 8000);
  assert.ok(Date.now() - started < 5000, `many: ${Date.now() - started} ms`);
});

test('a quote that is not the exact pair around one word gives the whole line no link', () => {
  // The words inside a quoted run, and a quote in the middle of a word.
  for (const text of ['cat "docs/old draft.md notes.md"', "cat 'docs/old draft.md notes.md'", 'cat `docs/old draft.md notes.md`', 'cat "a b.md c" then d/e.md',
    'render --output="docs/old draft.md final.md"', "render --output='docs/old draft.md final.md'", 'render --output=`docs/old draft.md final.md`', 'render --output="x.md"',
    '`cat docs/a.md`', 'cat "a b.md"', '"x y.md" docs/a.md', '"x y.md", docs/a.md', 'open "docs/a.md then b/c.md and d/e.md', '"', '`', "'", "see 'tis docs/a.md",
    "docs/a.md and 'x", "(docs/a.md) x='y z'", "x:'y docs/a.md", 'docs/a.md "']) {
    assert.deepStrictEqual(found(text), [], text);
  }
});

test('the exact pair of a quote around one word, and an apostrophe inside a word, still link', () => {
  assert.deepStrictEqual(found('"docs/a.md"'), ['docs/a.md']);
  assert.deepStrictEqual(found("'docs/a.md'"), ['docs/a.md']);
  assert.deepStrictEqual(found('`docs/a.md`'), ['docs/a.md']);
  assert.deepStrictEqual(found('"docs/a.md",'), ['docs/a.md']);
  assert.deepStrictEqual(found('`docs/a.md`.'), ['docs/a.md']);
  assert.deepStrictEqual(found('`docs/a.md` と `docs/b.md`'), ['docs/a.md', 'docs/b.md']);
  assert.deepStrictEqual(found('"docs/a.md" and team\'s docs/b.md'), ['docs/a.md', 'docs/b.md']);
  assert.deepStrictEqual(found("see docs/team's-notes.md and c/d.md"), ["docs/team's-notes.md", 'c/d.md']);
  assert.deepStrictEqual(found("it's fine: a/b.md"), ['a/b.md']);
  assert.deepStrictEqual(found("don't open it, but docs/a.md is the one"), ['docs/a.md']);
  assert.deepStrictEqual(found("'docs/team's-notes.md'"), ["docs/team's-notes.md"]);
  assert.deepStrictEqual(found('日本語の it\'s と docs/a.md'), ['docs/a.md']);
});

test('a line that goes on past the 20 rows read, above or below, gives no link at all, and a line inside them links', async () => {
  // 10 columns: `prefixdir/` then 100 `d/` then `README.md` is one word of 219 cells over 22 rows: row 22 is read with the top of it cut off.
  assert.strictEqual(await realLinks(10, `prefixdir/${'d/'.repeat(100)}README.md`, 22), undefined);
  // A whole word on a row of such a window is no link either: the text above may have opened a quote.
  assert.strictEqual(await realLinks(10, `${'x '.repeat(150)}in.md ${'x '.repeat(150)}`, 31), undefined);
  // Cut at the bottom: row 1 reads 21 rows, and the line goes on.
  assert.strictEqual(await realLinks(10, `${'d/'.repeat(100)}/README.md/more`, 1), undefined);
  assert.strictEqual(await realLinks(10, `${'x '.repeat(100)}in.md ${'x '.repeat(150)}`, 21), undefined);
  // What lies beyond the window changes how the visible part reads: 24 columns, an apostrophe in row 1 and another far below.
  const far = `cat pre'fix notes.md ${'f '.repeat(260)} suffix'post.md`;
  assert.strictEqual(await realLinks(24, far, 1), undefined);
  // A line that fits in the rows read links as ever: 15 rows, with `in.md` on row 8.
  const fits = await realLinks(10, `${'x '.repeat(35)}- in.md ${'x '.repeat(35)}`, 8);
  assert.deepStrictEqual(Array.from(fits ?? [], l => l.text), ['in.md']);
});

test('wide-character wrap padding at the cut bottom is not a space: the line is not read', async () => {
  // 10 columns: 100 `d/` and `README.md` fill 209 cells, the 210th is the padding left because 設 did not fit and went to row 22, outside the
  // window. The word goes on there (`README.md設計.md`), so what is read is a part of it.
  assert.strictEqual(await realLinks(10, `${'d/'.repeat(100)}README.md設計.md`, 1), undefined);
  assert.strictEqual(await realLinks(10, `${'d/'.repeat(100)}README.md 設計.md`, 1), undefined);
});

test('the real-terminal cases of the round-5 review: an apostrophe in a URL word, a quote with a space, an apostrophe in a name', async () => {
  // 80 columns: a URL of 2000 `a`, then `'notes.md`, is one word over 26 rows; hovering row 26 gives nothing (the web-links addon has the URL).
  assert.strictEqual(await realLinks(80, `https://example.org/${'a'.repeat(2000)}'notes.md`, 26), undefined);
  assert.strictEqual(await realLinks(80, 'cat "docs/archive.md notes.txt"', 1), undefined);
  const named = await realLinks(80, "see docs/team's-notes.md", 1);
  assert.deepStrictEqual(Array.from(named, l => l.text), ["docs/team's-notes.md"]);
  assert.deepStrictEqual(rangeOf(named[0]), { start: { x: 5, y: 1 }, end: { x: 24, y: 1 } });
  assert.strictEqual(await realLinks(80, 'https://x/README.md', 1), undefined);
});

test('the punctuation is taken off in a fixed order, each once: sentence marks, then the enclosure, then one position', () => {
  for (const text of ['docs/a.md,', 'docs/a.md.', 'docs/a.md;', 'docs/a.md)', 'docs/a.md:', '(docs/a.md)', '(docs/a.md).', '(docs/a.md),', '"docs/a.md",', '"docs/a.md".',
    '`docs/a.md`', '`docs/a.md`.', "'docs/a.md'", '[docs/a.md]', '<docs/a.md>', '(docs/a.md:12).', 'docs/a.md:12', 'docs/a.md:12:3', 'docs/a.md:12:3.', 'docs/a.md:12:', '"docs/a.md:12"']) {
    assert.deepStrictEqual(found(text), ['docs/a.md'], text);
  }
  // Inside an enclosure only a position comes off: the comma is part of the name there.
  for (const text of ['"docs/a.md,"', '(docs/a.md.)', '"docs/a.md;"', '`docs/a.md)`']) assert.deepStrictEqual(found(text), [], text);
  // One position, of one or two numbers: not three.
  assert.deepStrictEqual(found('spec.md:12:3'), ['spec.md']);
  assert.deepStrictEqual(found('spec.md:12'), ['spec.md']);
  for (const text of ['spec.md:12:3:4', 'spec.md:1:2:3:4', 'spec.md:x', 'spec.md:12:x']) assert.deepStrictEqual(found(text), [], text);
  // A closer with no opener is a sentence mark; an opener with no closer is no path.
  assert.deepStrictEqual(found('docs/a.md)'), ['docs/a.md']);
  assert.deepStrictEqual(found('(docs/a.md'), []);
  const [m] = load(true).paths('x "docs/a.md:12",');
  assert.deepStrictEqual({ start: m.start, end: m.end }, { start: 3, end: 12 });
});

test('a line with a backslash in it gives no link at all, wherever the backslash is', () => {
  for (const text of ['cat docs/release\\ notes.md', 'cat docs/a\\ b\\ c.md', 'cat docs/a\\ b\\ c.md d/e.md', 'cat dir\\ with\\ spaces/notes.md', 'C:\\docs\\a.md',
    'echo a\\ b.md; cat x/y.md', 'x/y.md \\', '\\ x/y.md', 'cat "docs/a\\" draft.md final.md"', 'cat "docs/old a\\" draft.md final.md"',
    'cat "docs/old a\\" draft.md" final.md', "cat 'docs/old a\\' draft.md final.md'", 'cat "a\\ b.md" x/y.md', 'p/q.md cat "docs/old a\\" draft.md']) {
    assert.deepStrictEqual(found(text), [], text);
  }
  // Without one the same shapes link as before.
  assert.deepStrictEqual(found('docs/a.md docs/b.md'), ['docs/a.md', 'docs/b.md']);
});

/* tmux paints a long line with explicit cursor positions (CSI row;col H), so the rows it splits are not marked wrapped. */
const at = (row, text) => `\x1b[${row + 1};1H${text}`;
/* The texts of the links `realLinks` gives for a row. */
const textsOf = async (cols, text, y, options) => Array.from(await realLinks(cols, text, y, options) ?? [], l => l.text);

// The fixtures below have nothing at the first cell of the row they test (a path there is no link whatever the rows around it are), and no quote
// (a quote makes the line give nothing whatever the rows are): what suppresses the link in each, and only that, is that the row above or below is
// possibly split (`terminalRowFull`). With that function made to answer `() => false` every assertion of "no link" below fails.

test('a row that is full to its last cell may go on in the next: the line on either side of it gives no link', async () => {
  // The last cell holds a printed character.
  const url = `${at(1, 'https://example.org/')}${at(2, 'x README.md')}`;
  assert.deepStrictEqual([await textsOf(20, url, 1), await textsOf(20, url, 2)], [[], []]);
  const path = `${at(1, 'cat ' + 'a/'.repeat(8))}${at(2, 'x README.md')}`;
  assert.deepStrictEqual([await textsOf(20, path, 1), await textsOf(20, path, 2)], [[], []]);
  // A word in the middle of a full row is no exception: the row may go on.
  const middle = `${at(1, 'x docs/a.md and then')}${at(2, 'y')}`;
  assert.deepStrictEqual(await textsOf(20, middle, 1), []);
  // A printed space in the last cell is a printed character: 12 columns, the row ends in two of them.
  const space = `${at(1, 'cat d/a.md  ')}${at(2, 'x draft.md')}`;
  assert.deepStrictEqual([await textsOf(12, space, 1), await textsOf(12, space, 2)], [[], []]);
  // The last cell is the second half of a wide character.
  const second = `${at(1, 'c 設設設設設')}${at(2, 'x draft.md')}`;
  assert.deepStrictEqual([await textsOf(12, second, 1), await textsOf(12, second, 2)], [[], []]);
});

test('a row that ends in an empty cell after a printed character, before a row that starts wide, may go on in it', async () => {
  // 10 columns: `cp q/r.md` leaves the tenth cell empty, and the next row starts with a wide character, which is what a row cut before one looks like.
  const wide = `${at(1, 'cp q/r.md')}${at(2, '設計 x/y.md')}`;
  assert.deepStrictEqual([await textsOf(10, wide, 1), await textsOf(10, wide, 2)], [[], []]);
  // The printed character before the empty cell may be a space: 15 columns, a printed space at column 14.
  const spaced = `${at(1, 'ls  docs/a.md ')}${at(2, '設 x/y.md')}`;
  assert.deepStrictEqual([await textsOf(15, spaced, 1), await textsOf(15, spaced, 2)], [[], []]);
});

test('rows that are not full link as before, whatever the rows around them hold', async () => {
  // A short row, then a row with a prefix.
  assert.deepStrictEqual(await textsOf(20, `${at(1, 'see docs/a.md')}${at(2, 'x README.md')}`, 1), ['docs/a.md']);
  assert.deepStrictEqual(await textsOf(20, `${at(1, 'see docs/a.md')}${at(2, 'x README.md')}`, 2), ['README.md']);
  // A row that ends in an empty cell with nothing before it (a tab's blanks, or no text), above a row that starts wide, is not cut before it.
  assert.deepStrictEqual(await textsOf(20, `${at(1, 'x')}${at(2, '設計 x/y.md')}`, 2), ['x/y.md']);
  assert.deepStrictEqual(await textsOf(10, `${at(1, 'cp q/r.md')}${at(2, 'x y/z.md')}`, 1), ['q/r.md']);
  assert.deepStrictEqual(await textsOf(10, `${at(1, 'cp q/r.md')}${at(2, 'x y/z.md')}`, 2), ['y/z.md']);
  // The row above ends in blanks (a full row two rows up does not matter).
  assert.deepStrictEqual(await textsOf(20, `${at(1, 'full row, 1234567890')}${at(2, 'x')}${at(3, 'x README.md')}`, 3), ['README.md']);
  assert.deepStrictEqual(await textsOf(14, 'see docs/a.md\r\nx draft.md', 1), ['docs/a.md']);
});

test('a path that starts in the first cell of its row is no link, whether its start scrolled away, was repainted by tmux or was cut by a resize', async () => {
  // The alternate screen has no scrollback; 10 columns. `docs/deep/` fills row 1 and `README.md` is on row 2, which tmux did not mark as wrapped.
  const screen = '\x1b[?1049h\x1b[1;1Hdocs/deep/\x1b[2;1HREADME.md';
  assert.strictEqual(await realLinks(10, screen, 2, { raw: true }), undefined);
  // Row 1 scrolls away (a line feed at the bottom row), and `README.md` is the first row of the buffer: still in its first cell, so still nothing.
  assert.strictEqual(await realLinks(10, `${screen}\x1b[12;1H\n`, 1, { raw: true }), undefined);
  // A scroll region under a header row: `docs/deep/` scrolls out of it, and `README.md` comes up under the header, in its first cell.
  const region = '\x1b[?1049h\x1b[1;1Hheader\x1b[2;1Hdocs/deep/\x1b[3;1HREADME.md\x1b[2;12r\x1b[12;1H\n';
  assert.strictEqual(await realLinks(10, region, 2, { raw: true }), undefined);
  // The same path with something before it is a link, at the first row of the buffer or under a header.
  const prefixed = await realLinks(10, '\x1b[?1049h\x1b[1;1H- a/b.md', 1, { raw: true });
  assert.deepStrictEqual(Array.from(prefixed ?? [], l => l.text), ['a/b.md']);
  const under = await realLinks(10, '\x1b[?1049h\x1b[1;1Hheader\x1b[2;1H- a/b.md', 2, { raw: true });
  assert.deepStrictEqual(Array.from(under ?? [], l => l.text), ['a/b.md']);
});

test('the rows are read at the width the terminal has now: what a row kept from before a resize holds past it is not there', async () => {
  // Painted at 30 columns, then made 10 wide (the alternate screen does not reflow). Row 1 is `docs/deep/`, which now fills the row, and holds
  // `hidden.md` past the tenth cell; row 2 is `x draft.md`.
  const term = new RealTerminal({ cols: 30, rows: 12, allowProposedApi: true });
  const ask = async (text, y) => {
    await new Promise(resolve => term.write(text, resolve));
    term.resize(10, 12);
    let got;
    load(true).provider(term, () => {}).provideLinks(y, l => { got = l; });
    return Array.from(got ?? [], l => l.text);
  };
  // The hidden text is not read as a link, and row 1 (full at the width now) makes the line below it give none.
  assert.deepStrictEqual(await ask('\x1b[?1049h\x1b[1;1Hdocs/deep/ hidden.md\x1b[2;1Hx draft.md', 2), []);
  term.dispose();
  // Not full at the width now, the visible rows link and the hidden cells are still not read: `z/hidden.md` starts at column 20, past the tenth.
  const term2 = new RealTerminal({ cols: 30, rows: 12, allowProposedApi: true });
  await new Promise(resolve => term2.write('\x1b[?1049h\x1b[1;1Hcp q/r.md\x1b[1;20Hz/hidden.md\x1b[2;1Hx y/z.md', resolve));
  term2.resize(10, 12);
  let got;
  load(true).provider(term2, () => {}).provideLinks(1, l => { got = l; });
  assert.deepStrictEqual(Array.from(got ?? [], l => l.text), ['q/r.md']);
  term2.dispose();
});

test('words are split at a space or a tab only: a word with any other white space in it gives no link', async () => {
  assert.deepStrictEqual(found('cat docs/設計\u3000メモ.md'), []);
  assert.deepStrictEqual(found('cat docs/a\u00a0b.md'), []);
  assert.deepStrictEqual(found('cat docs/a\u2003b.md x/y.md'), ['x/y.md']);
  assert.deepStrictEqual(found('cat docs/a.md\tx/y.md'), ['docs/a.md', 'x/y.md']);
  // As the real terminal holds it: the ideographic space is a printed (wide) character, and an empty cell is an ASCII space.
  for (const text of ['cat docs/設計\u3000メモ.md', 'cat docs/a\u00a0b.md']) {
    assert.strictEqual(await realLinks(40, text, 1), undefined, JSON.stringify(text));
  }
  const apart = await realLinks(40, 'cat docs/a.md  and docs/b.md', 1);
  assert.deepStrictEqual(Array.from(apart, l => l.text), ['docs/a.md', 'docs/b.md']);
});

test('more than one apostrophe inside words gives the line no link: one shell argument can hold both', () => {
  assert.deepStrictEqual(found("cat docs/pre'fix notes.md suffix'post.md"), []);
  assert.deepStrictEqual(found("don't and can't see docs/a.md"), []);
  assert.deepStrictEqual(found("it's team's docs/a.md"), []);
  // One is fine, and so is the exact pair around a word, which is not counted.
  assert.deepStrictEqual(found("don't see docs/a.md"), ['docs/a.md']);
  assert.deepStrictEqual(found("see docs/team's-notes.md"), ["docs/team's-notes.md"]);
  assert.deepStrictEqual(found("'docs/a.md' and team's docs/b.md"), ['docs/a.md', 'docs/b.md']);
  assert.deepStrictEqual(found("'docs/team's-notes.md'"), ["docs/team's-notes.md"]);
});

