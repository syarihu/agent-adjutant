/* The motion the stylesheets name: every motion token they use is one tokens.css defines, and the ring a jump leaves on a
   card holds still under reduced motion. Read from the CSS as text. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const dir = path.join(__dirname, '..');
const sheets = fs.readdirSync(dir).filter(f => f.endsWith('.css')).map(f => [f, fs.readFileSync(path.join(dir, f), 'utf8')]);
const read = f => sheets.find(([name]) => name === f)[1];
const reduced = css => css.match(/@media \(prefers-reduced-motion: reduce\) \{[\s\S]*?\n\}|@media \(prefers-reduced-motion: reduce\) \{[^\n]*\}/g)?.join('\n') || '';

test('every motion token a stylesheet uses is defined in tokens.css', () => {
  const tokens = read('tokens.css');
  const defined = new Set([...tokens.matchAll(/(--md-(?:sys-)?motion-[\w-]+)\s*:/g)].map(m => m[1]));
  for (const [f, css] of sheets) {
    for (const [, name] of css.matchAll(/var\((--md-(?:sys-)?motion-[\w-]+)/g)) {
      assert.ok(defined.has(name), `${f} uses ${name}, which tokens.css does not define`);
    }
  }
});

test('under reduced motion the jump ring holds still and still ends by itself', () => {
  const css = read('board.css');
  // jump() never removes the class, so the ring has to be an animation that ends, held at its first frame.
  assert.match(reduced(css), /\.flash\s*\{\s*animation:\s*flash-still\s+[\d.]+s\s+step-end;/);
  const still = css.match(/@keyframes flash-still \{([\s\S]*?)\n\}/)[1];
  assert.match(still, /from\s*\{[^}]*box-shadow:\s*0 0 0 3px var\(--md-sys-color-primary\)/);
});

test('the radio labels and the pick buttons do not fade under reduced motion', () => {
  assert.match(reduced(read('console-and-dialog.css')), /\.radios label\s*\{\s*transition:\s*none;/);
  assert.match(reduced(read('review.css')), /\.m3-btn-pick, \.choice \.pick\s*\{\s*transition:\s*none;/);
});
