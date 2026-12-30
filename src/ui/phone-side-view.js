/* ── The Android phone connection panel: the page's half (phone-side.js has the pure half) ──
   Registers as the 「スマホ」 panel in the tool window strip (`side-tools-view.js`). */

const phoneSide = { host: null, data: null, shown: false, gen: 0, fetching: -1, timer: 0, busy: false, showUrlQr: false, pairingQr: null, manualOpen: null, lastHtml: '', lastHtmlKey: '', appNameDraft: null, appNameComposing: false, appNameDraftRev: 0 };
let phoneStrip = null;

const phoneReg = {
  id: 'phone', icon: 'phonelink', label: 'スマホ',
  width: { min: 300, def: 380, max: 520 },
};

const phoneEl = () => phoneSide.host;

function phoneStatus(text) {
  const el = phoneEl()?.querySelector('.ph-status');
  if (el) el.textContent = text;
}

function phoneFocusKeyOf(body) {
  const focused = document.activeElement;
  if (!body || !focused || !body.contains(focused)) return null;
  return ['data-ph-app-name-save', 'data-ph-app-name-suggest', 'data-ph-connect', 'data-ph-disconnect', 'data-ph-auto-on', 'data-ph-auto-off', 'data-ph-auto-off-id', 'data-ph-pair-start', 'data-ph-pair-cancel', 'data-ph-url-toggle', 'data-ph-manual-summary']
    .map(attr => (focused.hasAttribute(attr) ? [attr, focused.getAttribute(attr)] : null))
    .find(Boolean) || null;
}

function phoneRestoreFocus(body, focusKey) {
  if (!body || !focusKey) return;
  const [attr, val] = focusKey;
  const match = [...body.querySelectorAll(`[${attr}]`)].find(el => el.getAttribute(attr) === val);
  if (match && !match.disabled) match.focus({ preventScroll: true });
}

function phoneSyncAppName() {
  const host = phoneEl();
  if (!host) return;
  const sec = host.querySelector('.ph-app-name-sec');
  if (!sec) return;
  const show = Boolean(phoneSide.data && phoneSide.data.adbAvailable);
  sec.hidden = !show;
  if (!show) return;
  const input = host.querySelector('#ph-app-name');
  if (input && phoneSide.appNameDraft === null && document.activeElement !== input && !phoneSide.appNameComposing) {
    input.value = phoneSide.data.appName || '';
  }
  const saveBtn = host.querySelector('[data-ph-app-name-save]');
  if (saveBtn) saveBtn.disabled = phoneSide.busy;
  const suggestWrap = host.querySelector('.ph-app-name-suggest');
  const suggestBtn = host.querySelector('[data-ph-app-name-suggest]');
  const suggested = phoneSide.data.suggestedAppName || '';
  if (suggestWrap && suggestBtn) {
    suggestWrap.hidden = !suggested;
    if (suggested) {
      suggestBtn.textContent = `「${suggested}」を使う`;
      suggestBtn.disabled = phoneSide.busy;
    }
  }
}

function phoneSaveAppName(rawValue) {
  const submitRev = phoneSide.appNameDraftRev;
  return phoneAct('アプリ名を保存中…', async () => {
    try {
      const { status, body } = await phonePost('/api/phone/app-name', { appName: rawValue });
      if (status !== 200) {
        phoneStatus(phoneErrorText(status, body));
      } else {
        const saved = phoneCleanAppName(body?.appName);
        if (phoneSide.data) phoneSide.data.appName = saved;
        if (phoneSide.appNameDraftRev === submitRev && !phoneSide.appNameComposing) {
          phoneSide.appNameDraft = null;
          const input = phoneEl()?.querySelector('#ph-app-name');
          if (input) input.value = saved || '';
        }
        phoneStatus(saved ? 'アプリ名を保存しました' : 'アプリ名を既定（adj）に戻しました');
      }
    } catch {
      phoneStatus('アプリ名を保存できませんでした。');
    }
  });
}

function phoneRender(focusOverride = null) {
  phoneSyncAppName();
  const body = phoneEl()?.querySelector('.ph-dynamic');
  const focusScope = phoneEl()?.querySelector('.ph-body');
  if (!body) return;
  const nowSec = Math.floor(Date.now() / 1000);
  if (phoneSide.pairingQr && phoneSide.pairingQr.expiresAt > 0 && phoneSide.pairingQr.expiresAt <= nowSec) {
    phoneSide.pairingQr = null;
  }
  const port = phoneSide.data?.port || Number(location.port) || 0;
  const fallbackUrl = phoneSide.showUrlQr ? phoneBoardUrl(port, TOKEN) : '';
  const url = phoneSide.showUrlQr ? phoneBoardUrl(port, TOKEN, phoneSide.data?.appName || '') : '';
  const html = phoneBodyHtml(phoneSide.data, {
    showUrlQr: phoneSide.showUrlQr,
    boardUrl: url,
    fallbackBoardUrl: fallbackUrl,
    busy: phoneSide.busy,
    nowSec,
    pairingQr: phoneSide.pairingQr,
    manualOpen: phoneSide.manualOpen,
  });
  if (html === phoneSide.lastHtml) {
    if (focusOverride) phoneRestoreFocus(focusScope, focusOverride);
    return;
  }
  const htmlKey = html.replace(/(<p class="ph-pair-meta">)[^<]*(<\/p>)/, '$1$2');
  const metaMatch = html.match(/<p class="ph-pair-meta">([^<]*)<\/p>/);
  const metaEl = body.querySelector('.ph-pair-meta');
  if (metaEl && metaMatch && htmlKey === phoneSide.lastHtmlKey) {
    phoneSide.lastHtml = html;
    metaEl.textContent = metaMatch[1];
    if (focusOverride) phoneRestoreFocus(focusScope, focusOverride);
    return;
  }
  const focusKey = focusOverride || phoneFocusKeyOf(focusScope);
  phoneSide.lastHtml = html;
  phoneSide.lastHtmlKey = htmlKey;
  body.innerHTML = html;
  phoneRestoreFocus(focusScope, focusKey);
}

function phoneSchedule() {
  clearTimeout(phoneSide.timer);
  if (!phoneSide.shown || document.hidden) return;
  const fast = phoneSide.data?.pairing?.status === 'waiting';
  phoneSide.timer = setTimeout(() => phoneRead().then(phoneSchedule), fast ? PHONE_FAST_POLL_MS : PHONE_POLL_MS);
}

async function phonePost(path, body = {}) {
  const res = await fetch(path, {
    method: 'POST',
    headers: { 'X-Adjutant-Token': TOKEN, 'Content-Type': 'application/json' },
    body: JSON.stringify(body),
  });
  return { status: res.status, body: await res.json().catch(() => ({})) };
}

async function phoneAct(label, run) {
  if (phoneSide.busy) return;
  const body = phoneEl()?.querySelector('.ph-body');
  const focusBefore = phoneFocusKeyOf(body);
  phoneSide.busy = true;
  phoneStatus(label);
  phoneRender();
  try {
    await run();
  } finally {
    phoneSide.busy = false;
    phoneRender(focusBefore);
  }
  if (phoneSide.shown) {
    // Discard any GET /api/phone started before this mutation so stale data cannot wipe pairingQr.
    clearTimeout(phoneSide.timer);
    phoneSide.gen++;
    phoneSide.fetching = -1;
    phoneRead({ keepStatus: true }).then(phoneSchedule);
  }
}

async function phoneRead({ keepStatus = false } = {}) {
  const gen = phoneSide.gen;
  if (!phoneSide.shown || phoneSide.fetching === gen || document.hidden) return;
  phoneSide.fetching = gen;
  try {
    const res = await fetch('/api/phone', { headers: { 'X-Adjutant-Token': TOKEN } });
    if (!res.ok) throw new Error(String(res.status));
    const parsed = phoneCleanOverview(await res.json());
    if (!parsed) throw new Error('invalid');
    if (gen === phoneSide.gen && phoneSide.shown) {
      phoneSide.data = parsed;
      if (!parsed.pairing || parsed.pairing.status !== 'waiting' || parsed.pairing.reason === 'connecting' || (phoneSide.pairingQr && phoneSide.pairingQr.name !== parsed.pairing.name)) {
        phoneSide.pairingQr = null;
      }
      if (!phoneSide.busy && !keepStatus) phoneStatus('');
      phoneRender();
    }
  } catch {
    if (gen === phoneSide.gen && phoneSide.shown) {
      phoneRender();
      phoneStatus(PHONE_LIST_FAILED);
    }
  } finally {
    if (phoneSide.fetching === gen) phoneSide.fetching = -1;
  }
}

function phoneMount(host) {
  phoneSide.host = host;
  host.classList.add('ph-panel');
  host.innerHTML = '<header class="ph-head"><h2 class="ph-title">スマホ</h2><span class="ph-status" role="status"></span>'
    + '<button type="button" class="m3-icon-button ph-x" data-ph-close aria-label="隠す" title="隠す（右端の列に戻ります）"><span class="material-symbols-outlined" aria-hidden="true">remove</span></button></header>'
    + '<div class="ph-body">'
    + '<section class="ph-sec ph-app-name-sec" hidden>'
    + '<h3 class="ph-sec-title">アプリ名</h3>'
    + '<div class="ph-app-name-row">'
    + '<input type="text" id="ph-app-name" class="ph-input" placeholder="adj" autocomplete="off" aria-label="アプリ名" aria-describedby="ph-app-name-help">'
    + '<button type="button" class="ph-btn" data-ph-app-name-save>保存</button>'
    + '</div>'
    + '<div class="ph-app-name-suggest" hidden>'
    + '<button type="button" class="ph-btn" data-ph-app-name-suggest></button>'
    + '</div>'
    + '<p class="ph-empty-hint" id="ph-app-name-help">スマホでアプリとしてインストールするときの名前です（既定は adj、PC 名は自動で入りません）。Chrome がアプリを作るとき、この名前を含む manifest が Google のサーバーに送られます。PC 名には個人名が含まれることがあるため、確認してから使ってください。</p>'
    + '<p class="ph-empty-hint">1 台のスマホで 2 台の PC を使うときは、PC ごとに別の serverPort が必要です（ポートごとに別アプリ扱い）。スマホ側で直接入力した名前がある場合はそちらが優先され、インストール済みのアプリ名は入れ直したときに反映されます。</p>'
    + '</section>'
    + '<div class="ph-dynamic"></div>'
    + '</div>';
  const appNameInput = host.querySelector('#ph-app-name');
  if (appNameInput) {
    appNameInput.addEventListener('compositionstart', () => {
      phoneSide.appNameComposing = true;
      phoneSide.appNameDraftRev++;
    });
    appNameInput.addEventListener('compositionend', () => {
      phoneSide.appNameComposing = false;
      phoneSide.appNameDraft = appNameInput.value;
      phoneSide.appNameDraftRev++;
    });
    appNameInput.addEventListener('input', () => {
      phoneSide.appNameDraft = appNameInput.value;
      phoneSide.appNameDraftRev++;
    });
    appNameInput.addEventListener('keydown', e => {
      if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229 || phoneSide.appNameComposing) return;
      e.preventDefault();
      phoneSaveAppName(appNameInput.value);
    });
  }
  host.addEventListener('toggle', e => {
    if (e.target instanceof HTMLDetailsElement && e.target.classList.contains('ph-manual')) {
      phoneSide.manualOpen = e.target.open;
    }
  }, true);
  host.addEventListener('click', e => {
    const t = e.target;
    if (t.closest('[data-ph-close]')) return phoneStrip?.close({ focus: true });
    if (t.closest('[data-ph-app-name-save]')) {
      const input = phoneEl()?.querySelector('#ph-app-name');
      return phoneSaveAppName(input ? input.value : '');
    }
    if (t.closest('[data-ph-app-name-suggest]')) {
      const suggested = phoneSide.data?.suggestedAppName || '';
      if (phoneSide.busy || !suggested) return;
      const input = phoneEl()?.querySelector('#ph-app-name');
      phoneSide.appNameDraft = suggested;
      phoneSide.appNameDraftRev++;
      if (input) input.value = suggested;
      return phoneSaveAppName(suggested);
    }
    if (t.closest('[data-ph-url-toggle]')) {
      phoneSide.showUrlQr = !phoneSide.showUrlQr;
      phoneRender();
      return;
    }
    if (t.closest('[data-ph-pair-start]')) {
      return phoneAct('ペアリングを準備中…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/pair');
          if (status !== 200) {
            phoneSide.pairingQr = null;
            phoneStatus(phoneErrorText(status, body));
          } else {
            phoneSide.pairingQr = typeof body?.name === 'string' && typeof body?.qrPayload === 'string'
              ? { name: body.name, qrPayload: body.qrPayload, expiresAt: Number.isFinite(body.expiresAt) ? body.expiresAt : 0 }
              : null;
            phoneStatus('');
          }
        } catch {
          phoneSide.pairingQr = null;
          phoneStatus('ペアリングを開始できませんでした。');
        }
      });
    }
    if (t.closest('[data-ph-pair-cancel]')) {
      return phoneAct('キャンセル中…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/pair/cancel');
          if (status !== 200) {
            phoneStatus(phoneErrorText(status, body));
          } else {
            phoneSide.pairingQr = null;
            phoneStatus('');
          }
        } catch {
          phoneStatus('キャンセルできませんでした。');
        }
      });
    }
    const conn = t.closest('[data-ph-connect]');
    if (conn) {
      const serial = conn.dataset.phConnect;
      return phoneAct('スマホで開いています…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/connect', { serial });
          if (status !== 200) phoneStatus(phoneErrorText(status, body));
          else phoneStatus('スマホのブラウザを開きました');
        } catch {
          phoneStatus('接続できませんでした。');
        }
      });
    }
    const autoOn = t.closest('[data-ph-auto-on]');
    if (autoOn) {
      const serial = autoOn.dataset.phAutoOn;
      return phoneAct('自動再接続を有効にしています…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/auto-reconnect', { serial, enabled: true });
          if (status !== 200) phoneStatus(phoneErrorText(status, body));
          else phoneStatus('自動でつなぎ直す設定をオンにしました');
        } catch {
          phoneStatus('自動再接続を有効にできませんでした。');
        }
      });
    }
    const autoOff = t.closest('[data-ph-auto-off]');
    if (autoOff) {
      const serial = autoOff.dataset.phAutoOff;
      const serialno = autoOff.dataset.phAutoId;
      const payload = serialno ? { serialno, enabled: false } : { serial, enabled: false };
      return phoneAct('自動再接続をオフにしています…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/auto-reconnect', payload);
          if (status !== 200) phoneStatus(phoneErrorText(status, body));
          else phoneStatus(phoneAutoOffStatus(body));
        } catch {
          phoneStatus('自動再接続をオフにできませんでした。');
        }
      });
    }
    const autoOffId = t.closest('[data-ph-auto-off-id]');
    if (autoOffId) {
      const serialno = autoOffId.dataset.phAutoOffId;
      return phoneAct('自動再接続をオフにしています…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/auto-reconnect', { serialno, enabled: false });
          if (status !== 200) phoneStatus(phoneErrorText(status, body));
          else phoneStatus(phoneAutoOffStatus(body));
        } catch {
          phoneStatus('自動再接続をオフにできませんでした。');
        }
      });
    }
    const disc = t.closest('[data-ph-disconnect]');
    if (disc) {
      const serial = disc.dataset.phDisconnect;
      return phoneAct('切断しています…', async () => {
        try {
          const { status, body } = await phonePost('/api/phone/disconnect', { serial });
          if (status !== 200) phoneStatus(phoneErrorText(status, body));
          else phoneStatus(phoneDisconnectStatus(body));
        } catch {
          phoneStatus('切断できませんでした。');
        }
      });
    }
  });
  host.addEventListener('keydown', e => {
    if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    phoneStrip?.close({ focus: true });
  });
}

function phoneShow(_sel, { focus = false } = {}) {
  phoneSide.shown = true;
  const openGen = ++phoneSide.gen;
  phoneSide.lastHtml = '';
  phoneSide.lastHtmlKey = '';
  phoneRender();
  phoneStatus('読み込み中…');
  phoneRead().then(() => {
    phoneSchedule();
    if (focus && phoneSide.shown && phoneSide.gen === openGen) {
      (phoneEl()?.querySelector('[data-ph-pair-start]') || phoneEl()?.querySelector('[data-ph-close]'))?.focus({ preventScroll: true });
    }
  });
}

function phoneHide() {
  phoneSide.shown = false;
  phoneSide.gen++;
  phoneSide.fetching = -1;
  clearTimeout(phoneSide.timer);
}

phoneReg.mount = phoneMount;
phoneReg.show = phoneShow;
phoneReg.hide = phoneHide;
phoneReg.resize = () => {};
phoneReg.select = () => {};
phoneStrip = sideToolsRegister(phoneReg);

document.addEventListener('visibilitychange', () => {
  if (!phoneSide.shown) return;
  if (document.hidden) clearTimeout(phoneSide.timer);
  else phoneRead().then(phoneSchedule);
});
