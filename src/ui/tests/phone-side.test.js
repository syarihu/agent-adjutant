const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const ctx = vm.createContext({ TextEncoder });
vm.runInContext(read('util.js'), ctx, { filename: 'util.js' });
vm.runInContext(read('qr.js'), ctx, { filename: 'qr.js' });
vm.runInContext(read('phone-side.js'), ctx, { filename: 'phone-side.js' });
const P = vm.runInContext('({ phoneCleanOverview, phoneStateLabel, phoneBoardUrl, phoneErrorText, phoneBodyHtml })', ctx);

test('cleans overview and drops qrPayload unless waiting', () => {
  const waiting = P.phoneCleanOverview({
    adbAvailable: true,
    port: 4577,
    devices: [{ serial: '192.168.1.5:5555', state: 'device', model: 'Pixel 8', wireless: true, reversed: false }],
    pairing: { status: 'waiting', name: 'adjutant-abcd1234', qrPayload: 'WIFI:T:ADB;S:adjutant-abcd1234;P:pw;;', expiresAt: 1000 },
  });
  assert.strictEqual(waiting.adbAvailable, true);
  assert.strictEqual(waiting.pairing.qrPayload, 'WIFI:T:ADB;S:adjutant-abcd1234;P:pw;;');

  const paired = P.phoneCleanOverview({
    adbAvailable: true,
    port: 4577,
    devices: [],
    pairing: { status: 'paired', name: 'adjutant-abcd1234', qrPayload: 'should-be-dropped', expiresAt: 1000 },
  });
  assert.strictEqual(paired.pairing.qrPayload, null);
  assert.strictEqual(P.phoneCleanOverview(null), null);
});

test('shows adb missing guidance and scope warning', () => {
  const html = P.phoneBodyHtml({ adbAvailable: false, port: 4577, devices: [], pairing: null });
  assert.match(html, /ターミナル操作を含む/);
  assert.match(html, /adb が見つかりません/);
});

test('escapes device fields and renders connect/disconnect buttons by reverse state', () => {
  const html = P.phoneBodyHtml({
    adbAvailable: true,
    port: 4577,
    devices: [
      { serial: 's<1>', state: 'device', model: 'Pixel <b>9</b>', wireless: true, reversed: false, reverseState: 'none' },
      { serial: 's2', state: 'device', model: null, wireless: false, reversed: true, reverseState: 'ours' },
      { serial: 's3', state: 'unauthorized', model: 'Phone', wireless: false, reversed: false, reverseState: 'none' },
      { serial: 's4', state: 'device', model: 'Unknown', wireless: true, reversed: null, reverseState: 'unknown' },
      { serial: 's5', state: 'device', model: 'OtherPC', wireless: true, reversed: false, reverseState: 'other' },
      { serial: 's6', state: 'device', model: 'Restarted', wireless: true, reversed: null, reverseState: 'unverified' },
    ],
    pairing: null,
  });
  assert.ok(html.includes('Pixel &lt;b&gt;9&lt;/b&gt;'));
  assert.ok(html.includes('data-ph-connect="s&lt;1&gt;"'));
  assert.ok(html.includes('このスマホで開く'));
  assert.ok(html.includes('開き直す'));
  assert.ok(html.includes('data-ph-disconnect="s2"'));
  assert.ok(!html.includes('data-ph-disconnect="s&lt;1&gt;"'));
  assert.ok(!html.includes('data-ph-disconnect="s5"'));
  assert.ok(html.includes('data-ph-disconnect="s6"'));
  assert.ok(html.includes('未承認'));
  assert.ok(html.includes('転送状態不明'));
  assert.ok(html.includes('別の PC が使用中'));
  assert.ok(html.includes('ポート使用中（未確認）'));
});

test('renders pairing QR SVG and board URL QR SVG when requested', () => {
  const html = P.phoneBodyHtml(
    {
      adbAvailable: true,
      port: 4577,
      devices: [],
      pairing: { status: 'waiting', name: 'adjutant-1234', qrPayload: 'WIFI:T:ADB;S:adjutant-1234;P:0123456789abcdef;;', expiresAt: 1060 },
    },
    { showUrlQr: true, boardUrl: P.phoneBoardUrl(4577, 'tok123'), nowSec: 1000 }
  );
  assert.match(html, /<svg class="qr-svg"/);
  assert.match(html, /残り約 60 秒/);
  assert.match(html, /キャンセル/);
  assert.match(html, /トークンが含まれます/);
  assert.strictEqual(P.phoneBoardUrl(4577, 'a b'), 'http://127.0.0.1:4577/#token=a%20b');
});

test('formats HTTP errors cleanly', () => {
  assert.match(P.phoneErrorText(503, {}), /adb が見つかりません/);
  assert.match(P.phoneErrorText(404, {}), /接続されていません/);
  assert.match(P.phoneErrorText(409, {}), /デバッグを許可/);
  const portInUse = P.phoneErrorText(409, { why: 'port-in-use', port: 4577, suggestedPort: 4578 });
  assert.match(portInUse, /別の PC/);
  assert.match(portInUse, /adj server restart --port 4578/);
});

test('expires waiting pairing QR independently of overview reads', () => {
  const html = P.phoneBodyHtml(
    {
      adbAvailable: true,
      port: 4577,
      devices: [],
      pairing: { status: 'waiting', name: 'adjutant-1234', qrPayload: null, expiresAt: 1000 },
    },
    { pairingQr: { name: 'adjutant-1234', qrPayload: 'WIFI:T:ADB;S:adjutant-1234;P:0123456789abcdef;;', expiresAt: 1000 }, nowSec: 1000 }
  );
  assert.doesNotMatch(html, /<svg class="qr-svg"/);
  assert.match(html, /タイムアウトしました/);
  assert.match(html, /QRコードでペアリング/);
});
