/* The page as src/transport/board_http/assets.rs joins it, run with `node --test`. `node --check` reads one file at a time,
   but the scripts share one scope, so two files declaring the same `const` break the whole page. The joined text is only
   compiled, never run. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const UI = path.join(__dirname, '..');

/* The names in the UI_HTML block, in order. Any other kind of entry is refused, because the text built here would then no
   longer be the page's. */
function listedNames(rust) {
  const block = rust.match(/const UI_HTML\b[^\n]*=\s*concat!\(([\s\S]*?)\n\s*\);/);
  if (!block) throw new Error('assets.rs: no `const UI_HTML ... concat!( ... );` block');
  const names = [];
  for (const line of block[1].split('\n').map(l => l.trim())) {
    if (!line || line.startsWith('//')) continue;
    const entry = line.match(/^include_str!\("\.\.\/\.\.\/ui\/([^"/\\]+)"\),?\s*(\/\/.*)?$/);
    if (!entry) throw new Error(`assets.rs: cannot read this UI_HTML entry: ${line}`);
    names.push(entry[1]);
  }
  if (!names.length) throw new Error('assets.rs: the UI_HTML block is empty');
  return names;
}

/* Compiles [name, text] pairs joined as concat! joins them: with nothing between. The prefixes are compiled only after a
   failure, to name the file at which the text stops compiling. */
function compileJoined(parts) {
  const compile = n => new vm.Script(parts.slice(0, n).map(([, text]) => text).join(''));
  try {
    compile(parts.length);
  } catch (whole) {
    for (let n = 1; n <= parts.length; n++) {
      try {
        compile(n);
      } catch (e) {
        const also = e.message === whole.message ? '' : ` (the whole page: ${whole.message})`;
        throw new SyntaxError(`the joined scripts stop compiling at ${parts[n - 1][0]}: ${e.message}${also}`);
      }
    }
  }
}

function compareLists(listed, present) {
  return {
    unlisted: present.filter(n => !listed.includes(n)),
    absent: listed.filter(n => !present.includes(n)),
    duplicated: [...new Set(listed.filter((n, i) => listed.indexOf(n) !== i))],
  };
}

const listed = () => listedNames(fs.readFileSync(path.join(UI, '..', 'transport', 'board_http', 'assets.rs'), 'utf8'));
const clean = { unlisted: [], absent: [], duplicated: [] };

test('the scripts compile as the one script the page makes of them', () => {
  const scripts = listed().filter(n => n.endsWith('.js'));
  compileJoined(scripts.map(n => [n, fs.readFileSync(path.join(UI, n), 'utf8')]));
});

test('the scripts are one run between the body and the end of the page', () => {
  const names = listed();
  const body = names.indexOf('page-body.html'), end = names.indexOf('page-end.html');
  assert.ok(body >= 0 && end > body, 'assets.rs: page-body.html must come before page-end.html');
  const between = names.slice(body + 1, end);
  assert.deepStrictEqual(between, names.filter(n => n.endsWith('.js')));
});

test('assets.rs lists every page file in src/ui, each once', () => {
  const present = fs.readdirSync(UI).filter(n => /\.(js|css|html)$/.test(n));
  assert.deepStrictEqual(compareLists(listed(), present), clean);
});

test('a const declared by two files is reported at the second', () => {
  const parts = [['a.js', 'const x = 1;\n'], ['b.js', 'const x = 2;\n'], ['c.js', 'const y = 3;\n']];
  assert.throws(() => compileJoined(parts), { name: 'SyntaxError', message: /at b\.js: .*'x' has already been declared/ });
});

test('files are joined with nothing between them', () => {
  const parts = [['a.js', 'let x = 1'], ['b.js', 'let y = 2']];
  for (const part of parts) compileJoined([part]);
  assert.throws(() => compileJoined(parts), { name: 'SyntaxError', message: /at b\.js: / });
});

test('an unlisted, an absent and a twice listed file are each named', () => {
  assert.deepStrictEqual(compareLists(['a.js', 'b.js'], ['a.js', 'b.js', 'c.js']), { ...clean, unlisted: ['c.js'] });
  assert.deepStrictEqual(compareLists(['a.js', 'b.js'], ['a.js']), { ...clean, absent: ['b.js'] });
  assert.deepStrictEqual(compareLists(['a.js', 'a.js'], ['a.js']), { ...clean, duplicated: ['a.js'] });
});

test('only the UI_HTML block is read, and an entry that is not a file is refused', () => {
  const block = (name, ...lines) => `const ${name}: &str = concat!(\n${lines.map(l => `    ${l}\n`).join('')});\n`;
  const file = n => `include_str!("../../ui/${n}"),`;
  assert.deepStrictEqual(listedNames(block('UI_HTML', file('a.js'), '// why', '', `${file('b.js')} // after a.js`) + block('OTHER', file('c.js'))),
    ['a.js', 'b.js']);
  assert.throws(() => listedNames(block('UI_HTML', file('a.js'), '"\\n",')), /cannot read this UI_HTML entry: "\\n"/);
  assert.throws(() => listedNames(block('OTHER', file('a.js'))), /no `const UI_HTML/);
  assert.throws(() => listedNames(block('UI_HTML', '// nothing')), /block is empty/);
  assert.throws(() => listedNames(block('UI_HTML') + block('OTHER', file('c.js'))), /block is empty/);
});
