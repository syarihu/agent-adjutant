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
const P = vm.runInContext('({ phoneCleanOverview, phoneStateLabel, phoneBoardUrl, phoneErrorText, phoneDisconnectStatus, phoneAutoOffStatus, phoneBodyHtml })', ctx);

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
  assert.match(portInUse, /"serverPort": 4578/);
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
  assert.match(html, /スマホが見つかりませんでした（タイムアウト）/);
  assert.match(html, /QRコードでペアリング/);
});

test('renders auto-reconnect state and offline saved entries with escaping', () => {
  const cleaned = P.phoneCleanOverview({
    adbAvailable: true,
    port: 4577,
    devices: [
      { serial: '192.168.1.5:5555', state: 'device', model: 'Pixel 9', wireless: true, reversed: true, reverseState: 'ours', autoReconnect: true, autoReconnectId: 'R5CT1' },
      { serial: '192.168.1.6:5555', state: 'device', model: 'Pixel 8', wireless: true, reversed: false, reverseState: 'none', autoReconnect: false },
    ],
    autoReconnectDevices: [
      { serialno: 'R5CT1', model: 'Pixel 9', enabledAt: 1000 },
      { serialno: 'OFF<1>', model: 'Gone <b>Phone</b>', enabledAt: 1001 },
    ],
    pairing: null,
  });
  const html = P.phoneBodyHtml(cleaned);
  assert.ok(html.includes('自動でつなぎ直す中'));
  assert.ok(html.includes('data-ph-auto-off="192.168.1.5:5555"'));
  assert.ok(html.includes('data-ph-auto-id="R5CT1"'));
  assert.ok(html.includes('data-ph-auto-on="192.168.1.6:5555"'));
  assert.ok(html.includes('Gone &lt;b&gt;Phone&lt;/b&gt;'));
  assert.ok(html.includes('data-ph-auto-off-id="OFF&lt;1&gt;"'));
  assert.match(P.phoneErrorText(409, { why: 'no-device-id' }), /識別子/);
});

test('reports persistence warnings when disconnect or auto-off could not save', () => {
  assert.strictEqual(P.phoneDisconnectStatus({ ok: true, persisted: true, serialKnown: true }), '切断しました');
  assert.match(
    P.phoneDisconnectStatus({ ok: true, persisted: false, serialKnown: true }),
    /切断しましたが、設定を保存できませんでした/
  );
  assert.match(
    P.phoneDisconnectStatus({ ok: true, persisted: true, serialKnown: false }),
    /自動でつなぎ直しません/
  );
  assert.strictEqual(
    P.phoneAutoOffStatus({ ok: true, persisted: true, serialKnown: true }),
    '自動でつなぎ直す設定をオフにしました'
  );
  assert.match(
    P.phoneAutoOffStatus({ ok: true, persisted: false, serialKnown: true }),
    /自動再接続をオフにしましたが、設定を保存できませんでした/
  );
});

test('renders distinct pairing outcomes, troubleshooting checks, manual commands, and escapes detail', () => {
  const connecting = P.phoneBodyHtml(
    {
      adbAvailable: true,
      port: 4577,
      devices: [],
      pairing: { status: 'waiting', name: 'adjutant-1234', reason: 'connecting', qrPayload: 'should-hide', expiresAt: 1060 },
    },
    { pairingQr: { name: 'adjutant-1234', qrPayload: 'should-hide', expiresAt: 1060 }, nowSec: 1000 }
  );
  assert.doesNotMatch(connecting, /<svg class="qr-svg"/);
  assert.match(connecting, /接続を確認しています/);
  assert.match(connecting, /キャンセル/);

  const discoveryFailed = P.phoneBodyHtml({
    adbAvailable: true,
    port: 4577,
    devices: [],
    pairing: { status: 'failed', name: 'adjutant-1234', reason: 'discovery-failed', detail: 'No route to host <x>', expiresAt: 1000 },
  });
  assert.match(discoveryFailed, /adb でスマホを探せませんでした/);
  assert.ok(discoveryFailed.includes('No route to host &lt;x&gt;'));
  assert.match(discoveryFailed, /同じ Wi-Fi/);
  assert.match(discoveryFailed, /VPN やファイアウォール/);
  assert.match(discoveryFailed, /ローカルネットワーク/);
  assert.match(discoveryFailed, /adb pair/);
  assert.match(discoveryFailed, /adb connect/);

  const pairTimeout = P.phoneBodyHtml({
    adbAvailable: true,
    port: 4577,
    devices: [],
    pairing: { status: 'expired', name: 'adjutant-1234', reason: 'pair-timeout', expiresAt: 1000 },
  });
  assert.match(pairTimeout, /スマホは見つかりましたが、ペアリングがタイムアウトしました/);

  const pairedNotConn = P.phoneBodyHtml({
    adbAvailable: true,
    port: 4577,
    devices: [],
    pairing: {
      status: 'paired',
      name: 'adjutant-1234',
      reason: 'paired-not-connected',
      message: 'could not identify the paired device uniquely',
      expiresAt: 1000,
    },
  });
  assert.match(pairedNotConn, /ペアリングは完了しましたが、スマホに接続できませんでした/);
  assert.match(pairedNotConn, /一意に特定できなかった/);

  const connected = P.phoneBodyHtml({
    adbAvailable: true,
    port: 4577,
    devices: [],
    pairing: { status: 'paired', name: 'adjutant-1234', reason: 'connected', expiresAt: 1000 },
  });
  assert.match(connected, /ペアリングと接続が完了しました/);

  assert.match(P.phoneErrorText(503, { why: 'adb-server-stopped' }), /adb start-server/);

  const waitingOpen = P.phoneBodyHtml(
    {
      adbAvailable: true,
      port: 4577,
      devices: [],
      pairing: { status: 'waiting', name: 'adjutant-1234', qrPayload: 'WIFI:T:ADB;S:adjutant-1234;P:pw;;', expiresAt: 1060 },
    },
    { nowSec: 1000, manualOpen: true }
  );
  assert.match(waitingOpen, /<details class="ph-manual" open>/);
  assert.match(waitingOpen, /data-ph-manual-summary=""/);
});

test('phoneCleanOverview sanitizes appName and suggestedAppName', () => {
  const cleaned = P.phoneCleanOverview({
    adbAvailable: true,
    port: 4577,
    appName: '  adj Home\nMac  ',
    suggestedAppName: '  adj Laptop\t  ',
    devices: [],
    pairing: null,
  });
  assert.strictEqual(cleaned.appName, 'adj HomeMac');
  assert.strictEqual(cleaned.suggestedAppName, 'adj Laptop');

  const blank = P.phoneCleanOverview({
    adbAvailable: true,
    port: 4577,
    appName: '   ',
    suggestedAppName: 42,
    devices: [],
    pairing: null,
  });
  assert.strictEqual(blank.appName, null);
  assert.strictEqual(blank.suggestedAppName, null);
});

test('phoneBoardUrl appends sanitized name only when non-empty and not adj', () => {
  assert.strictEqual(
    P.phoneBoardUrl(4577, 'tok123', 'adj Home Mac'),
    'http://127.0.0.1:4577/#token=tok123&name=adj%20Home%20Mac'
  );
  assert.strictEqual(
    P.phoneBoardUrl(4577, 'tok123', 'adj'),
    'http://127.0.0.1:4577/#token=tok123'
  );
  assert.strictEqual(
    P.phoneBoardUrl(4577, 'tok123', '   '),
    'http://127.0.0.1:4577/#token=tok123'
  );
});

test('phoneBodyHtml falls back to token-only QR when named URL exceeds QR encoder capacity', () => {
  const token = 'a'.repeat(48);
  const longName = 'あ'.repeat(20);
  const html = P.phoneBodyHtml(
    { adbAvailable: true, port: 4577, devices: [], pairing: null },
    {
      showUrlQr: true,
      boardUrl: P.phoneBoardUrl(4577, token, longName),
      fallbackBoardUrl: P.phoneBoardUrl(4577, token),
    }
  );
  assert.match(html, /<svg class="qr-svg"/);
  assert.match(html, /アプリ名が長いため、QR コードからは名前を省略しました/);
});
