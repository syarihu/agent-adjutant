/* ── The Android phone connection panel: the page's half (phone-side.js has the pure half) ──
   Registers as the 「スマホ」 panel in the tool window strip (`side-tools-view.js`). */

const phoneSide = { host: null, data: null, shown: false, gen: 0, fetching: -1, timer: 0, busy: false, showUrlQr: false, pairingQr: null, manualOpen: null, lastHtml: '', lastHtmlKey: '' };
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
  return ['data-ph-connect', 'data-ph-disconnect', 'data-ph-auto-on', 'data-ph-auto-off', 'data-ph-auto-off-id', 'data-ph-pair-start', 'data-ph-pair-cancel', 'data-ph-url-toggle', 'data-ph-manual-summary']
    .map(attr => (focused.hasAttribute(attr) ? [attr, focused.getAttribute(attr)] : null))
    .find(Boolean) || null;
}

function phoneRestoreFocus(body, focusKey) {
  if (!body || !focusKey) return;
  const [attr, val] = focusKey;
  const match = [...body.querySelectorAll(`[${attr}]`)].find(el => el.getAttribute(attr) === val);
  if (match && !match.disabled) match.focus({ preventScroll: true });
}

function phoneRender(focusOverride = null) {
  const body = phoneEl()?.querySelector('.ph-body');
  if (!body) return;
  const nowSec = Math.floor(Date.now() / 1000);
  if (phoneSide.pairingQr && phoneSide.pairingQr.expiresAt > 0 && phoneSide.pairingQr.expiresAt <= nowSec) {
    phoneSide.pairingQr = null;
  }
  const port = phoneSide.data?.port || Number(location.port) || 0;
  const url = phoneSide.showUrlQr ? phoneBoardUrl(port, TOKEN) : '';
  const html = phoneBodyHtml(phoneSide.data, {
    showUrlQr: phoneSide.showUrlQr,
    boardUrl: url,
    busy: phoneSide.busy,
    nowSec,
    pairingQr: phoneSide.pairingQr,
    manualOpen: phoneSide.manualOpen,
  });
  if (html === phoneSide.lastHtml) {
    if (focusOverride) phoneRestoreFocus(body, focusOverride);
    return;
  }
  const htmlKey = html.replace(/(<p class="ph-pair-meta">)[^<]*(<\/p>)/, '$1$2');
  const metaMatch = html.match(/<p class="ph-pair-meta">([^<]*)<\/p>/);
  const metaEl = body.querySelector('.ph-pair-meta');
  if (metaEl && metaMatch && htmlKey === phoneSide.lastHtmlKey) {
    phoneSide.lastHtml = html;
    metaEl.textContent = metaMatch[1];
    if (focusOverride) phoneRestoreFocus(body, focusOverride);
    return;
  }
  const focusKey = focusOverride || phoneFocusKeyOf(body);
  phoneSide.lastHtml = html;
  phoneSide.lastHtmlKey = htmlKey;
  body.innerHTML = html;
  phoneRestoreFocus(body, focusKey);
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
    + '<div class="ph-body"></div>';
  host.addEventListener('toggle', e => {
    if (e.target instanceof HTMLDetailsElement && e.target.classList.contains('ph-manual')) {
      phoneSide.manualOpen = e.target.open;
    }
  }, true);
  host.addEventListener('click', e => {
    const t = e.target;
    if (t.closest('[data-ph-close]')) return phoneStrip?.close({ focus: true });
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
