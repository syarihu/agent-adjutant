const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder });
vm.runInContext(read('util.js'), ctx, { filename: 'util.js' });
vm.runInContext(read('qr.js'), ctx, { filename: 'qr.js' });
const Q = vm.runInContext('({ qrMatrix, qrSvg, qrPickVersion })', ctx);

test('encodes adb pairing payload and board URL into valid QR matrices', () => {
  const pair = Q.qrMatrix('WIFI:T:ADB;S:adjutant-12345678;P:0123456789abcdef;;');
  assert.ok(pair);
  assert.strictEqual(pair.size, 17 + pair.version * 4);
  // Finder pattern corners must be dark
  assert.strictEqual(pair.modules[0][0], 1);
  assert.strictEqual(pair.modules[0][6], 1);
  assert.strictEqual(pair.modules[6][0], 1);
  assert.strictEqual(pair.modules[6][6], 1);
  // Dark module at (size - 8, 8)
  assert.strictEqual(pair.modules[pair.size - 8][8], 1);

  const url = Q.qrMatrix('http://127.0.0.1:4577/?token=' + 'a'.repeat(48));
  assert.ok(url);
  assert.strictEqual(url.size, 17 + url.version * 4);
  assert.strictEqual(url.modules[url.size - 8][8], 1);
});

test('places edge alignment patterns on versions 7–10 even where they cross timing patterns', () => {
  // 140 bytes requires version 8 under EC level M; edge alignment centers lie at (6, 24) and (24, 6).
  const mat = Q.qrMatrix('a'.repeat(140));
  assert.ok(mat);
  assert.ok(mat.version >= 7 && mat.version <= 10);
  const centers = { 7: 22, 8: 24, 9: 26, 10: 28 };
  const c = centers[mat.version];
  // Check the 5x5 alignment pattern centered at (6, c): center dark, ring at distance 1 light, outer ring dark.
  for (const [cr, cc] of [[6, c], [c, 6]]) {
    assert.strictEqual(mat.modules[cr][cc], 1);
    assert.strictEqual(mat.modules[cr - 1][cc], 0);
    assert.strictEqual(mat.modules[cr + 1][cc], 0);
    assert.strictEqual(mat.modules[cr - 2][cc], 1);
    assert.strictEqual(mat.modules[cr + 2][cc], 1);
  }
});

test('renders crisp SVG with white quiet zone and escapes aria-label', () => {
  const svg = Q.qrSvg('http://127.0.0.1:4577/?token=abc', { label: 'URL "<x>"' });
  assert.match(svg, /^<svg class="qr-svg" viewBox="0 0 \d+ \d+" role="img" aria-label="URL &quot;&lt;x&gt;&quot;"/);
  assert.ok(svg.includes('fill="#fff"'));
  assert.ok(svg.includes('fill="#111"'));
  assert.ok(svg.endsWith('</svg>'));
});

test('returns null/empty for oversized payloads', () => {
  const tooLong = 'x'.repeat(300);
  assert.strictEqual(Q.qrMatrix(tooLong), null);
  assert.strictEqual(Q.qrSvg(tooLong), '');
});
