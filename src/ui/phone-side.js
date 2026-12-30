/* ── The Android phone connection panel: the pure half (phone-side-view.js draws and wires it) ──
   Registered as the 「スマホ」 panel at the end of `SIDE_ORDER` (desktop width only; side-tools
   already hides the strip at 720px and below). All server data is escaped here. */

const PHONE_POLL_MS = 3000;
const PHONE_FAST_POLL_MS = 1000;

const PHONE_NO_ADB = 'adb が見つかりません。PATH または ANDROID_HOME/platform-tools に adb を入れてください。';
const PHONE_SCOPE_WARN = '接続すると、このスマホからボード全体（ターミナル操作を含む）を操作できます。';
const PHONE_EMPTY = '接続されているスマホがありません。';
const PHONE_EMPTY_HINT = 'USB 接続するか、上の「QRコードでペアリング」からワイヤレスデバッグで接続してください。';
const PHONE_LIST_FAILED = 'スマホの一覧を読めませんでした。';

function phoneCleanAppName(v) {
  if (typeof cleanAppName === 'function') return cleanAppName(v) || null;
  if (typeof v !== 'string') return null;
  const cleaned = [...v.replace(/[\u0000-\u001f\u007f-\u009f]/g, '').trim()].slice(0, 64).join('').trim();
  return cleaned || null;
}

function phoneCleanOverview(body) {
  if (!body || typeof body !== 'object' || typeof body.adbAvailable !== 'boolean') return null;
  const port = Number.isInteger(body.port) && body.port > 0 && body.port <= 65535 ? body.port : 0;
  const devices = Array.isArray(body.devices)
    ? body.devices
        .filter(d => d && typeof d.serial === 'string' && d.serial.length > 0 && typeof d.state === 'string')
        .map(d => ({
          serial: d.serial,
          state: d.state,
          model: typeof d.model === 'string' && d.model.trim() ? d.model.trim() : null,
          wireless: d.wireless === true,
          reversed: d.reversed === true ? true : d.reversed === false ? false : null,
          reverseState: typeof d.reverseState === 'string' ? d.reverseState : (d.reversed === true ? 'ours' : d.reversed === false ? 'none' : 'unknown'),
          autoReconnect: d.autoReconnect === true,
          autoReconnectId: typeof d.autoReconnectId === 'string' && d.autoReconnectId ? d.autoReconnectId : null,
        }))
    : [];
  const autoReconnectDevices = Array.isArray(body.autoReconnectDevices)
    ? body.autoReconnectDevices
        .filter(a => a && typeof a.serialno === 'string' && a.serialno.length > 0)
        .map(a => ({
          serialno: a.serialno,
          model: typeof a.model === 'string' && a.model.trim() ? a.model.trim() : null,
          enabledAt: Number.isFinite(a.enabledAt) ? a.enabledAt : 0,
        }))
    : [];
  const p = body.pairing && typeof body.pairing === 'object' ? body.pairing : null;
  const pairing = p && typeof p.status === 'string'
    ? {
        status: p.status,
        name: typeof p.name === 'string' ? p.name : '',
        qrPayload: p.status === 'waiting' && p.reason !== 'connecting' && typeof p.qrPayload === 'string' ? p.qrPayload : null,
        reason: typeof p.reason === 'string' && p.reason ? p.reason : null,
        detail: typeof p.detail === 'string' && p.detail ? p.detail : null,
        message: typeof p.message === 'string' && p.message ? p.message : null,
        expiresAt: Number.isFinite(p.expiresAt) ? p.expiresAt : 0,
      }
    : null;
  return {
    adbAvailable: body.adbAvailable,
    port,
    appName: phoneCleanAppName(body.appName),
    suggestedAppName: phoneCleanAppName(body.suggestedAppName),
    devices,
    autoReconnectDevices,
    pairing,
    error: typeof body.error === 'string' && body.error ? body.error : null,
  };
}

function phoneStateLabel(state) {
  if (state === 'device') return '接続中';
  if (state === 'unauthorized') return '未承認（スマホで確認してください）';
  if (state === 'offline') return 'オフライン';
  return state;
}

function phoneBoardUrl(port, token, appName = '') {
  if (!Number.isInteger(port) || port <= 0 || typeof token !== 'string' || !token) return '';
  const base = `http://127.0.0.1:${port}/#token=${encodeURIComponent(token)}`;
  const clean = phoneCleanAppName(appName);
  return clean && clean !== 'adj' ? `${base}&name=${encodeURIComponent(clean)}` : base;
}

function phoneErrorText(status, body) {
  if (status === 503 && body?.why === 'adb-server-stopped') {
    return 'adb サーバーが起動していません。このパネルからは起動しないため、ターミナルで adb start-server を実行してからやり直してください。';
  }
  if (status === 503) return PHONE_NO_ADB;
  if (status === 404) return 'そのスマホは接続されていません。';
  if (status === 409 && body?.why === 'port-in-use') {
    const port = Number.isInteger(body.port) ? body.port : 4577;
    const suggested = Number.isInteger(body.suggestedPort) ? body.suggestedPort : port + 1;
    return `スマホ側のポート ${port} は別の PC が使っているため上書きしませんでした。config.json に "serverPort": ${suggested} を追加して、adj server restart を実行してください（今回だけ変えるなら adj server restart --port ${suggested}）。`;
  }
  if (status === 409 && body?.why === 'no-device-id') {
    return 'このスマホの識別子を取得できなかったため、自動でつなぎ直す設定を有効にできませんでした。';
  }
  if (status === 409) return 'スマホ側で USB / ワイヤレスデバッグを許可してください。';
  if (status === 400) return 'リクエストの内容が正しくありません。';
  return (body && typeof body.error === 'string' && body.error) ? `失敗しました: ${body.error}` : '操作に失敗しました。';
}

function phoneDisconnectStatus(body) {
  if (body?.persisted === false) {
    return '切断しましたが、設定を保存できませんでした。サーバーを再起動すると、自動つなぎ直しが戻ることがあります。';
  }
  if (body?.serialKnown === false) {
    return '切断しました（識別番号を読めなかったため、この接続は自動でつなぎ直しません）。';
  }
  return '切断しました';
}

function phoneAutoOffStatus(body) {
  if (body?.persisted === false) {
    return '自動再接続をオフにしましたが、設定を保存できませんでした。サーバーを再起動すると、自動つなぎ直しが戻ることがあります。';
  }
  if (body?.serialKnown === false) {
    return '識別番号を読めなかったため、この接続は自動でつなぎ直しません。';
  }
  return '自動でつなぎ直す設定をオフにしました';
}

function phonePairingChecksHtml() {
  return `<div class="ph-troubleshoot">`
    + `<p class="ph-troubleshoot-title">確認すること</p>`
    + `<ul class="ph-check-list">`
    + `<li>PC とスマホが同じ Wi-Fi に接続されているか</li>`
    + `<li>VPN やファイアウォールが通信を遮断していないか</li>`
    + `<li>macOS の場合、システム設定 → プライバシーとセキュリティ → ローカルネットワーク で、adb を起動したアプリの許可を確認する（変更後は adb サーバーの手動再起動が必要）</li>`
    + `<li>このパネルからは adb サーバーを起動・再起動しないため、必要ならターミナルで <code>adb kill-server</code> と <code>adb start-server</code> を実行する</li>`
    + `</ul>`
    + `</div>`;
}

function phoneManualPairingHtml(open = false) {
  return `<details class="ph-manual"${open ? ' open' : ''}>`
    + `<summary data-ph-manual-summary="">コードで手動ペアリング</summary>`
    + `<p class="ph-empty-hint">スマホの「ワイヤレスデバッグ」→「ペア設定コードによるデバイスのペア設定」で IP・ポート・コードを確認し、ターミナルで実行してください。</p>`
    + `<pre class="ph-cmd"><code>adb pair &lt;IP&gt;:&lt;ペア設定ポート&gt; &lt;コード&gt;\nadb connect &lt;IP&gt;:&lt;接続ポート&gt;</code></pre>`
    + `<p class="ph-empty-hint">接続ポートは「ワイヤレスデバッグ」画面の「IP アドレスとポート」に表示されます。接続できたら下の一覧に現れます。</p>`
    + `</details>`;
}

function phonePairedNotConnectedHint(message) {
  if (message === 'could not identify the paired device uniquely') {
    return 'ペアリングしたスマホを一意に特定できなかったため、安全のため自動接続しませんでした。';
  }
  if (message === 'connect service not found before timeout') {
    return 'スマホの接続サービスが見つかりませんでした。';
  }
  if (message === 'adb connect timed out') {
    return 'adb connect がタイムアウトしました。';
  }
  if (message === 'adb connect failed') {
    return 'adb connect に失敗しました。';
  }
  if (message === 'paired device did not appear in adb devices') {
    return '接続後にスマホが一覧に表示されませんでした。';
  }
  if (message === 'could not check mdns services') {
    return '接続サービスを検索できませんでした。';
  }
  if (message === 'could not query adb devices') {
    return 'スマホの一覧を確認できませんでした。';
  }
  return '';
}

function phonePairingHtml(pairing, busy, nowSec, pairingQr = null, manualOpen = null) {
  const expired = pairing?.status === 'waiting' && pairing.expiresAt > 0 && pairing.expiresAt <= nowSec;
  if (pairing && pairing.status === 'waiting' && pairing.reason === 'connecting' && !expired) {
    const left = pairing.expiresAt > nowSec ? Math.max(0, Math.round(pairing.expiresAt - nowSec)) : 0;
    return `<div class="ph-pair-active">`
      + `<p class="ph-pair-status ph-ok" role="status">ペアリングできました。スマホへの接続を確認しています…</p>`
      + `<p class="ph-pair-meta">接続待機中${left > 0 ? `（残り約 ${left} 秒）` : ''}</p>`
      + `<button type="button" class="ph-btn" data-ph-pair-cancel${busy ? ' disabled' : ''}>キャンセル</button>`
      + `</div>`;
  }
  const qrPayload = !expired && pairing?.status === 'waiting' && pairingQr?.name === pairing.name && (!(pairingQr.expiresAt > 0) || pairingQr.expiresAt > nowSec)
    ? pairingQr.qrPayload
    : (!expired && pairing?.status === 'waiting' ? pairing.qrPayload : null);
  if (pairing && pairing.status === 'waiting' && qrPayload) {
    const left = pairing.expiresAt > nowSec ? Math.max(0, Math.round(pairing.expiresAt - nowSec)) : 0;
    const svg = typeof qrSvg === 'function' ? qrSvg(qrPayload, { label: 'ワイヤレスデバッグのペアリング用QRコード' }) : '';
    return `<div class="ph-pair-active">`
      + `<p class="ph-pair-hint">スマホの「開発者向けオプション」→「ワイヤレスデバッグ」→「QRコードでデバイスをペア設定」で読み取ってください。</p>`
      + `<div class="ph-qr-box">${svg}</div>`
      + `<p class="ph-pair-meta">待機中${left > 0 ? `（残り約 ${left} 秒）` : ''}・1回限りのランダムパスワード</p>`
      + `<button type="button" class="ph-btn" data-ph-pair-cancel${busy ? ' disabled' : ''}>キャンセル</button>`
      + `</div>`
      + phoneManualPairingHtml(manualOpen === true);
  }
  const detailSuffix = pairing?.detail ? `（${esc(pairing.detail)}）` : '';
  let note = '';
  let showHelp = false;
  if (pairing?.status === 'paired' && pairing.reason === 'paired-not-connected') {
    const hint = phonePairedNotConnectedHint(pairing.message);
    note = `<p class="ph-pair-status ph-err" role="alert">ペアリングは完了しましたが、スマホに接続できませんでした${detailSuffix}。${hint ? ` ${esc(hint)}` : ''}</p>`;
    showHelp = true;
  } else if (pairing?.status === 'paired' && pairing.reason === 'connected') {
    note = '<p class="ph-pair-status ph-ok" role="status">ペアリングと接続が完了しました。下の一覧から開いてください。</p>';
  } else if (pairing?.status === 'paired') {
    note = '<p class="ph-pair-status ph-ok" role="status">ペアリングが完了しました。下の一覧から開いてください。</p>';
  } else if (pairing?.status === 'expired' && pairing.reason === 'pair-timeout') {
    note = `<p class="ph-pair-status ph-err" role="alert">スマホは見つかりましたが、ペアリングがタイムアウトしました${detailSuffix}。</p>`;
    showHelp = true;
  } else if (pairing?.status === 'expired' || expired) {
    note = '<p class="ph-pair-status" role="status">スマホが見つかりませんでした（タイムアウト）。やり直してください。</p>';
    showHelp = true;
  } else if (pairing?.status === 'failed' && pairing.reason === 'discovery-failed') {
    note = `<p class="ph-pair-status ph-err" role="alert">adb でスマホを探せませんでした${detailSuffix}。</p>`;
    showHelp = true;
  } else if (pairing?.status === 'failed' && pairing.reason === 'pair-failed') {
    note = `<p class="ph-pair-status ph-err" role="alert">スマホは見つかりましたが、ペアリングに失敗しました${detailSuffix}。</p>`;
    showHelp = true;
  } else if (pairing?.status === 'failed') {
    const fallback = pairing.detail || pairing.message;
    note = `<p class="ph-pair-status ph-err" role="alert">ペアリングに失敗しました${fallback ? `（${esc(fallback)}）` : ''}。</p>`;
    showHelp = true;
  }
  return `${note}`
    + `<button type="button" class="ph-btn ph-btn-primary" data-ph-pair-start${busy ? ' disabled' : ''}>QRコードでペアリング</button>`
    + (showHelp ? phonePairingChecksHtml() : '')
    + phoneManualPairingHtml(manualOpen === null ? showHelp : manualOpen);
}

function phoneDevicesHtml(devices, busy, autoReconnectDevices = []) {
  const connectedIds = new Set(devices.map(d => d.autoReconnectId).filter(Boolean));
  const offlineAuto = autoReconnectDevices.filter(a => !connectedIds.has(a.serialno));
  if (!devices.length && !offlineAuto.length) {
    return `<p class="ph-empty">${esc(PHONE_EMPTY)}</p><p class="ph-empty-hint">${esc(PHONE_EMPTY_HINT)}</p>`;
  }
  const connectedHtml = devices.map(d => {
    const title = d.model || d.serial;
    const ready = d.state === 'device';
    const rs = d.reverseState || (d.reversed === true ? 'ours' : d.reversed === false ? 'none' : 'unknown');
    const autoOn = d.autoReconnect === true;
    const tags = [
      { label: d.wireless ? 'ワイヤレス' : 'USB', on: false },
      { label: phoneStateLabel(d.state), on: false },
    ];
    if (rs === 'ours') tags.push({ label: '転送中', on: false });
    else if (rs === 'other') tags.push({ label: '別の PC が使用中', on: false });
    else if (rs === 'unverified') tags.push({ label: 'ポート使用中（未確認）', on: false });
    else if (rs === 'unknown') tags.push({ label: '転送状態不明', on: false });
    if (autoOn) tags.push({ label: '自動でつなぎ直す中', on: true });
    const connectLabel = rs === 'ours' ? '開き直す' : 'このスマホで開く';
    const showDisconnect = rs === 'ours' || rs === 'unverified' || autoOn;
    const autoBtn = autoOn
      ? `<button type="button" class="ph-btn ph-btn-on" data-ph-auto-off="${esc(d.serial)}"${d.autoReconnectId ? ` data-ph-auto-id="${esc(d.autoReconnectId)}"` : ''} aria-pressed="true"${busy ? ' disabled' : ''}>自動再接続をオフ</button>`
      : `<button type="button" class="ph-btn" data-ph-auto-on="${esc(d.serial)}" aria-pressed="false"${!ready || busy ? ' disabled' : ''}>自動でつなぎ直す</button>`;
    return `<li class="ph-device">`
      + `<div class="ph-device-info">`
      + `<div class="ph-device-name">${esc(title)}</div>`
      + (d.model ? `<div class="ph-device-serial">${esc(d.serial)}</div>` : '')
      + `<div class="ph-device-tags">${tags.map(t => `<span class="ph-tag${t.on ? ' ph-tag-on' : ''}">${esc(t.label)}</span>`).join('')}</div>`
      + `</div>`
      + `<div class="ph-device-actions">`
      + `<button type="button" class="ph-btn ph-btn-primary" data-ph-connect="${esc(d.serial)}"${!ready || busy ? ' disabled' : ''}>${connectLabel}</button>`
      + autoBtn
      + (showDisconnect ? `<button type="button" class="ph-btn" data-ph-disconnect="${esc(d.serial)}"${!ready || busy ? ' disabled' : ''}>切断</button>` : '')
      + `</div>`
      + `</li>`;
  }).join('');
  const offlineHtml = offlineAuto.map(a => {
    const title = a.model || a.serialno;
    return `<li class="ph-device ph-device-saved">`
      + `<div class="ph-device-info">`
      + `<div class="ph-device-name">${esc(title)}</div>`
      + (a.model ? `<div class="ph-device-serial">${esc(a.serialno)}</div>` : '')
      + `<div class="ph-device-tags"><span class="ph-tag">未接続</span><span class="ph-tag ph-tag-on">自動でつなぎ直す中</span></div>`
      + `</div>`
      + `<div class="ph-device-actions">`
      + `<button type="button" class="ph-btn" data-ph-auto-off-id="${esc(a.serialno)}"${busy ? ' disabled' : ''}>切断</button>`
      + `</div>`
      + `</li>`;
  }).join('');
  return `<ul class="ph-devices">${connectedHtml}${offlineHtml}</ul>`;
}

function phoneBodyHtml(data, { showUrlQr = false, boardUrl = '', fallbackBoardUrl = '', busy = false, nowSec = Math.floor(Date.now() / 1000), pairingQr = null, manualOpen = null } = {}) {
  const warn = `<p class="ph-warn" role="note">${esc(PHONE_SCOPE_WARN)}</p>`;
  if (!data) {
    return `${warn}<p class="ph-empty">読み込み中…</p>`;
  }
  if (!data.adbAvailable) {
    return `${warn}<div class="ph-no-adb" role="status"><p>${esc(PHONE_NO_ADB)}</p></div>`;
  }
  let urlQrSvg = '';
  let nameOmittedFromQr = false;
  if (showUrlQr && boardUrl && typeof qrSvg === 'function') {
    urlQrSvg = qrSvg(boardUrl, { label: 'ボードのアドレス用QRコード' });
    if (!urlQrSvg && fallbackBoardUrl && fallbackBoardUrl !== boardUrl) {
      urlQrSvg = qrSvg(fallbackBoardUrl, { label: 'ボードのアドレス用QRコード' });
      if (urlQrSvg) nameOmittedFromQr = true;
    }
  }
  return `${warn}`
    + `<section class="ph-sec"><h3 class="ph-sec-title">ペアリング</h3>${phonePairingHtml(data.pairing, busy, nowSec, pairingQr, manualOpen)}</section>`
    + `<section class="ph-sec"><h3 class="ph-sec-title">接続中のスマホ</h3>`
    + (data.error ? `<p class="ph-err" role="alert">${esc(data.error)}</p>` : '')
    + `${phoneDevicesHtml(data.devices, busy, data.autoReconnectDevices || [])}</section>`
    + `<section class="ph-sec"><h3 class="ph-sec-title">ボードの URL（QRコード）</h3>`
    + `<button type="button" class="ph-btn" data-ph-url-toggle aria-expanded="${showUrlQr ? 'true' : 'false'}">${showUrlQr ? 'QRコードを隠す' : 'QRコードを表示'}</button>`
    + (showUrlQr ? `<div class="ph-url-qr"><div class="ph-qr-box">${urlQrSvg}</div>${nameOmittedFromQr ? '<p class="ph-empty-hint">アプリ名が長いため、QR コードからは名前を省略しました。</p>' : ''}<p class="ph-empty-hint">このコードにはトークンが含まれます。他の人に共有しないでください。スマホで開くには先に上のボタンでポート転送を有効にしてください。</p></div>` : '')
    + `</section>`;
}
