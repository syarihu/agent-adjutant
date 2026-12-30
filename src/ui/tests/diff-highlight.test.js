/* Tests for the shared diff syntax highlighter (src/ui/diff-highlight.js) against the real vendored highlight.min.js.
   Verifies language mapping, separate old/new hunk highlighting, multi-line spans, XSS/BiDi/control-char safety,
   exact text and line-count preservation across all 14 required languages, and graceful fallback on errors/limits. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const UI = path.join(__dirname, '..');
const read = f => fs.readFileSync(path.join(UI, f), 'utf8');

const ctx = vm.createContext({ TextEncoder, TextDecoder, URL });
vm.runInContext(read('util.js'), ctx, { filename: 'util.js' });
vm.runInContext(read('diff-highlight.js'), ctx, { filename: 'diff-highlight.js' });
const hljs = require(path.join(UI, 'vendor', 'highlight', 'highlight.min.js'));

const DH = vm.runInContext(`({
  DIFF_HL_MAX_LINES, DIFF_HL_MAX_CHARS, DIFF_HL_MAX_LINE_CHARS,
  visibleDiffText, diffHighlightLang, diffHighlightWithinLimits, diffHighlightHunk, dhSplitHighlightLines, esc
})`, ctx);

const stripTags = html => html.replace(/<\/?span(?: class="[A-Za-z0-9_ -]+")?>/g, '');
const assertBalancedSpans = html => {
  let depth = 0;
  for (const m of html.matchAll(/<span class="[A-Za-z0-9_ -]+">|<\/span>/g)) {
    depth += m[0] === '</span>' ? -1 : 1;
    assert.ok(depth >= 0, `unbalanced closing span in: ${html}`);
  }
  assert.equal(depth, 0, `unclosed span in: ${html}`);
  // Only <span class="hljs-..."> / <span class="language-..."> and </span> tags are permitted.
  const withoutAllowed = html.replace(/<span class="((?:hljs|language)-[A-Za-z0-9_-]+(?: [A-Za-z0-9_-]+)*)">|<\/span>/g, '');
  assert.ok(!withoutAllowed.includes('<'), `unexpected raw '<' in: ${html}`);
  assert.ok(!withoutAllowed.includes('>'), `unexpected raw '>' in: ${html}`);
};

test('diffHighlightLang maps all 14 required languages by filename and returns null for unknown files', () => {
  const cases = [
    ['src/main.rs', 'rust'],
    ['src/app.js', 'javascript'],
    ['src/app.mjs', 'javascript'],
    ['src/app.cjs', 'javascript'],
    ['src/app.jsx', 'javascript'],
    ['src/app.ts', 'typescript'],
    ['src/app.tsx', 'typescript'],
    ['src/style.css', 'css'],
    ['index.html', 'xml'],
    ['res/layout.xml', 'xml'],
    ['icon.svg', 'xml'],
    ['package.json', 'json'],
    ['Cargo.toml', 'ini'],
    ['config.ini', 'ini'],
    ['.github/workflows/ci.yml', 'yaml'],
    ['compose.yaml', 'yaml'],
    ['README.md', 'markdown'],
    ['scripts/check.sh', 'bash'],
    ['scripts/run.bash', 'bash'],
    ['scripts/env.zsh', 'bash'],
    ['.bashrc', 'bash'],
    ['.env', 'bash'],
    ['app.env', 'bash'],
    ['app/Main.kt', 'kotlin'],
    ['build.gradle.kts', 'kotlin'],
    ['src/Main.java', 'java'],
    ['ios/App.swift', 'swift'],
    ['tools/gen.py', 'python'],
    ['Makefile', null],
    ['notes.txt', null],
    ['data.bin', null],
    ['.gitignore', null],
    ['', null],
  ];
  for (const [file, expected] of cases) {
    assert.equal(DH.diffHighlightLang(file), expected, `file: ${file}`);
  }
});

test('every required language is registered, preserves exact text and line counts, and keeps spans balanced', () => {
  const samples = [
    ['src/a.rs', ['/* multi', '   comment */', 'fn main() {', '    let s = "<script></span>&\\"\\u202e";', '}']],
    ['src/a.js', ['/* block', '   comment */', 'const s = `line 1', 'line 2 <script></span>&"`;']],
    ['src/a.ts', ['interface Foo { bar: string; }', 'const fn = (x: Foo): string => x.bar + "&<>";']],
    ['src/a.css', ['/* c1', '   c2 */', '.btn { color: #005ac1; content: "</span><script>"; }']],
    ['src/a.html', ['<!-- comment', '     line 2 -->', '<div class="x">&amp; <script>alert(1)</script></div>']],
    ['src/a.json', ['{', '  "key": "<script></span>&\\"val\\""', '}']],
    ['Cargo.toml', ['# comment', '[package]', 'name = "agent-adjutant"']],
    ['ci.yml', ['# workflow', 'name: ci', 'run: echo "<script>&</span>"']],
    ['README.md', ['# Heading', 'Some **bold** and `<code>` & text']],
    ['run.sh', ['# shell comment', 'echo "<script></span>&\'$HOME\'"']],
    ['Main.kt', ['/* kt', '   comment */', 'fun greet(name: String) = "hi $name </span>"']],
    ['Main.java', ['// java comment', 'public class Main { String s = "<script>&"; }']],
    ['App.swift', ['/* swift', '   comment */', 'let s = """', 'hello </span> & <script>', '"""']],
    ['app.py', ['"""docstring', 'second line <script></span>&', '"""', 'def f(x): return x + 1']],
  ];

  for (const [file, textLines] of samples) {
    const lang = DH.diffHighlightLang(file);
    assert.ok(lang, `missing lang for ${file}`);
    assert.ok(hljs.getLanguage(lang), `language not registered in highlight.min.js: ${lang}`);
    const hunk = textLines.map(text => ({ kind: 'add', text }));
    const out = DH.diffHighlightHunk(hunk, lang, hljs);
    assert.ok(Array.isArray(out), `failed to highlight ${file}`);
    assert.equal(out.length, textLines.length, `line count mismatch for ${file}`);
    for (let i = 0; i < out.length; i++) {
      assertBalancedSpans(out[i]);
      const expected = DH.esc(DH.visibleDiffText(textLines[i]));
      assert.equal(stripTags(out[i]), expected, `text mismatch in ${file} line ${i}`);
    }
  }
});

test('old and new sides are highlighted independently so removed lines do not perturb added lines', () => {
  const hunk = [
    { kind: 'del', text: '/* unclosed comment on old side' },
    { kind: 'add', text: 'const ok = 42;' },
    { kind: 'ctx', text: 'const after = "hello";' },
  ];
  const out = DH.diffHighlightHunk(hunk, 'javascript', hljs);
  assert.ok(out);
  assert.equal(out.length, 3);
  // The deleted line is highlighted as a comment.
  assert.ok(out[0].includes('hljs-comment'), `del should be comment: ${out[0]}`);
  // The added and context lines must NOT be tainted by the unclosed comment on the old side.
  assert.ok(!out[1].includes('hljs-comment'), `add tainted by old side: ${out[1]}`);
  assert.ok(out[1].includes('hljs-keyword') && out[1].includes('hljs-number'), out[1]);
  assert.ok(!out[2].includes('hljs-comment'), `ctx tainted by old side: ${out[2]}`);
  assert.ok(out[2].includes('hljs-string'), out[2]);
});

test('malicious HTML, entities, control chars, and BiDi marks inside strings and comments are escaped and visible', () => {
  const evil = 'const s = "<script>alert(1)</script></span>&amp;lt;\x07\u202e\u2066"; // <img src=x onerror=1> \u202c';
  const out = DH.diffHighlightHunk([{ kind: 'add', text: evil }], 'javascript', hljs);
  assert.ok(out && out.length === 1);
  assertBalancedSpans(out[0]);
  assert.ok(!out[0].includes('<script>'));
  assert.ok(!out[0].includes('<img'));
  assert.ok(out[0].includes('⟨U+0007⟩'));
  assert.ok(out[0].includes('⟨U+202E⟩'));
  assert.ok(out[0].includes('⟨U+2066⟩'));
  assert.ok(out[0].includes('⟨U+202C⟩'));
  // Double-encoded entity stays literal text, never becomes raw `<`.
  assert.ok(out[0].includes('&amp;amp;lt;'));
  assert.equal(stripTags(out[0]), DH.esc(DH.visibleDiffText(evil)));
});

test('dhSplitHighlightLines rejects unexpected tags and unbalanced closing tags', () => {
  assert.throws(() => DH.dhSplitHighlightLines('<script>alert(1)</script>'));
  assert.throws(() => DH.dhSplitHighlightLines('<span class="hljs-keyword" onclick="x">fn</span>'));
  assert.throws(() => DH.dhSplitHighlightLines('<span class="not-hljs">fn</span>'));
  assert.throws(() => DH.dhSplitHighlightLines('</span>'));
  assert.throws(() => DH.dhSplitHighlightLines('<span class="hljs-keyword"'));
  assert.deepEqual(Array.from(DH.dhSplitHighlightLines('<span class="hljs-keyword">unclosed')), ['<span class="hljs-keyword">unclosed</span>']);
});

test('diffHighlightHunk returns null when engine throws, returns wrong tag, or limits are exceeded', () => {
  const throwing = { getLanguage: () => ({}), highlight: () => { throw new Error('boom'); } };
  assert.equal(DH.diffHighlightHunk([{ kind: 'add', text: 'x' }], 'rust', throwing), null);

  const badTag = { getLanguage: () => ({}), highlight: () => ({ value: '<img src=x onerror=1>' }) };
  assert.equal(DH.diffHighlightHunk([{ kind: 'add', text: 'x' }], 'rust', badTag), null);

  const longLine = 'a'.repeat(DH.DIFF_HL_MAX_LINE_CHARS + 1);
  assert.equal(DH.diffHighlightHunk([{ kind: 'add', text: longLine }], 'rust', hljs), null);

  const tooManyLines = Array.from({ length: DH.DIFF_HL_MAX_LINES + 1 }, () => ({ kind: 'ctx', text: 'x' }));
  assert.equal(DH.diffHighlightHunk(tooManyLines, 'rust', hljs), null);

  assert.equal(DH.diffHighlightHunk([{ kind: 'add', text: 'x' }], 'unknown-lang', hljs), null);
  assert.equal(DH.diffHighlightHunk([{ kind: 'add', text: 'x' }], 'rust', null), null);
});
