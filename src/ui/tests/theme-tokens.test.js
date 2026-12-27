/* The dark theme is written twice, for the system setting and for the chosen one: both rules declare the same
   values, or choosing dark by hand looks different from following the OS. Read from the CSS as text. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');

const strip = css => css.replace(/\/\*[\s\S]*?\*\//g, '');
const flat = text => text.replace(/\s+/g, ' ').trim();

const bodiesOf = (css, selector) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].filter(m => m[1].trim() === selector).map(m => m[2]);
const declarations = body => new Map(body.split(';').filter(d => d.trim()).map(d => {
  const colon = d.indexOf(':');
  return [flat(d.slice(0, colon)), flat(d.slice(colon + 1))];
}));

const sheets = [
  ['tokens.css', fs.readFileSync(path.join(__dirname, '..', 'tokens.css'), 'utf8')],
  ['the sheets of 「いまの仕事」', require('./my-work-sheets.js')],
];

for (const [label, text] of sheets) {
  test(`${label}: declares the same values for the system dark theme and the chosen one`, () => {
    const css = strip(text);
    const media = (css.match(/@media \(prefers-color-scheme: dark\) \{[\s\S]*?\n\}/g) || []).join('\n');
    const system = bodiesOf(media, ':root:where(:not([data-theme="light"]))');
    const chosen = bodiesOf(css, ':root[data-theme="dark"]');
    assert.strictEqual(system.length, 1, 'one system dark rule, inside the media query');
    assert.strictEqual(chosen.length, 1, 'one chosen dark rule');
    const a = declarations(system[0]);
    const b = declarations(chosen[0]);
    assert.ok(a.size && b.size, 'neither rule is empty');
    const names = [...new Set([...a.keys(), ...b.keys()])];
    const differences = [
      ...names.filter(n => !a.has(n)).map(n => `${n} is missing from the system rule`),
      ...names.filter(n => !b.has(n)).map(n => `${n} is missing from the chosen rule`),
      ...names.filter(n => a.has(n) && b.has(n) && a.get(n) !== b.get(n)).map(n => `${n} differs`),
    ];
    assert.ok(differences.length === 0, differences.join('\n'));
  });
}
