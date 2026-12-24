/* Optional tool window for the mounted persona chat. Keep pins outside the log cache, scoped to the board and agent conversation. */
const PC_PINS_PREFIX = 'adj-chat-pins:';
const pcPinsKey = key => PC_PINS_PREFIX + key;
const pcPinsSide = { body: null, open: false, html: null, key: null };

function pcReadPins(key) {
  try { return personaChatParsePins(localStorage.getItem(pcPinsKey(key))); }
  catch { return new Map(); }
}

/* A conversation can outlive its board slot (including a /clear followed by a stop).
   Only enumerate this board's other copies on explicit request. Never join them to the chat. */
function pcOtherPinKeys(board, current) {
  const keys = [];
  for (let i = 0; i < localStorage.length; i++) {
    const storageKey = localStorage.key(i);
    if (!storageKey?.startsWith(PC_PINS_PREFIX)) continue;
    const key = storageKey.slice(PC_PINS_PREFIX.length);
    if (key === current) continue;
    let pair;
    try { pair = JSON.parse(key); } catch { continue; }
    if (Array.isArray(pair) && pair.length === 2 && pair[0] === board && typeof pair[1] === 'string') keys.push(key);
  }
  return keys.sort();
}

async function pcChangePin({ seq, at, kind, text }, add, conversation = pcShell.pinKey) {
  if (!conversation) return;
  const key = pcPinsKey(conversation);
  const pin = { seq, at, kind, text };
  const id = personaChatPinId(pin);
  const edit = () => {
    const pins = personaChatParsePins(localStorage.getItem(key));
    if (add) pins.set(id, pin);
    else pins.delete(id);
    if (pins.size) localStorage.setItem(key, JSON.stringify([...pins.values()]));
    else localStorage.removeItem(key);
  };
  try {
    // Serialize read-modify-write across tabs where Web Locks are available.
    if (window.navigator?.locks) await window.navigator.locks.request(key, edit);
    else edit();
  } catch {
    note('ピン留めを変更できませんでした', true, 'ブラウザの保存容量とサイトデータの設定を確認してください');
    return;
  }
  if (!pcShell) {
    pcPinsSync();
    return;
  }
  if (pcShell.pinKey !== conversation && pcPinsSide.other !== conversation) return;
  if (pcShell.pinKey === conversation) pcShell.pins = pcReadPins(conversation);
  pcRenderList({ preserveScroll: true });
  pcAnnounce(add ? 'ピン留めしました' : 'ピン留めを解除しました');
}

window.addEventListener('storage', e => {
  if (e.key !== null && !e.key.startsWith(PC_PINS_PREFIX)) return;
  const side = pcPinsSide;
  if (side.open && !side.select.hidden) {
    const selected = side.other;
    pcManagePins(true, false);
    if (selected) {
      side.select.value = selected;
      side.other = side.select.value || null;
      if (!side.other) side.select.selectedIndex = 0;
    }
  }
  if (!pcShell) return pcPinsSync();
  if (pcShell.pinKey) pcShell.pins = pcReadPins(pcShell.pinKey);
  pcRenderList({ preserveScroll: true });
});

function pcManagePins(on, focus = true) {
  const side = pcPinsSide;
  side.other = null;
  side.select.hidden = !on;
  side.manage.hidden = !pcShell;
  side.manage.textContent = on ? '現在の会話に戻る' : 'このボードの別の会話のピンを管理';
  if (!on) return;
  try {
    const keys = pcOtherPinKeys(side.board, pcShell?.pinKey);
    side.select.replaceChildren(new Option(keys.length ? '管理する会話を選択' : '別の会話のピンはありません', ''));
    for (const key of keys) side.select.add(new Option(JSON.parse(key)[1], key));
  } catch {
    side.select.replaceChildren(new Option('保存データを読み込めませんでした', ''));
  }
  if (focus) side.select.focus();
}

function pcPinsSync() {
  const side = pcPinsSide;
  const board = pcShell?.board ?? side.selectedBoard;
  let available = !!pcShell;
  if (!available && board) {
    try { available = pcOtherPinKeys(board, null).length > 0; } catch { /* Storage disabled. */ }
  }
  pcPinsStrip.setPresent(available);
  if (side.board !== board || side.shell !== pcShell || side.key !== (pcShell?.pinKey ?? null)) {
    side.board = board;
    side.shell = pcShell;
    pcManagePins(!pcShell && side.open, false);
    side.key = pcShell?.pinKey ?? null;
    side.html = null;
    side.body.replaceChildren();
    side.body.scrollTop = 0;
  }
  const count = pcShell?.pins.size ?? 0;
  if (side.count !== count) {
    side.count = count;
    pcPinsStrip.setBadge(side.count);
  }
  if (!available) {
    side.body.replaceChildren();
    side.select.replaceChildren();
    side.pins = side.ids = side.html = side.other = null;
    return;
  }
  if (!side.open) return;
  if (!pcShell && side.select.hidden) pcManagePins(true, false);
  const managing = !side.select.hidden;
  const conversation = managing ? side.other : pcShell.pinKey;
  const pins = managing ? (conversation ? pcReadPins(conversation) : new Map()) : pcShell.pins;
  if (managing && conversation && !pins.size) {
    pcManagePins(true, side.body.contains(document.activeElement));
    return pcPinsSync();
  }
  const html = managing
    ? (conversation ? personaChatPinsHtml(pins, [], 'エージェント') : '')
    : personaChatPinsHtml(pins, pcCacheGet(pcShell.key).entries, pcShell.name);
  if (conversation !== side.displayed) {
    side.displayed = conversation;
    side.body.scrollTop = 0;
    side.html = null;
  }
  side.pins = pins;
  if (html === side.html) return;
  const focused = side.body.contains(document.activeElement) ? document.activeElement : null;
  const oldIndex = focused?.closest('.pc-pin-item')?.dataset.pinIndex;
  const id = side.ids?.[oldIndex];
  const focusedLink = focused?.tagName === 'A' ? focused : null;
  const focusedLinkIndex = focusedLink
    ? [...(focused.closest('.pc-pin-text')?.querySelectorAll('a') || [])].indexOf(focusedLink)
    : -1;
  side.ids = [...pins.keys()];
  side.html = html;
  side.body.innerHTML = html;
  if (id) {
    const index = side.ids.indexOf(id);
    let target = null;
    if (index >= 0) {
      if (focused.hasAttribute('data-pin-remove')) {
        target = side.body.querySelector(`[data-pin-index="${index}"] [data-pin-remove]`);
      } else if (focused.hasAttribute('data-pin-jump')) {
        target = side.body.querySelector(`[data-pin-index="${index}"] [data-pin-jump]`);
      } else if (focusedLinkIndex >= 0) {
        const candidate = side.body.querySelectorAll(`[data-pin-index="${index}"] .pc-pin-text a`)[focusedLinkIndex];
        if (candidate && candidate.getAttribute('href') === focusedLink.getAttribute('href')) target = candidate;
      }
    }
    (target || side.body).focus({ preventScroll: true });
  }
}

function pcPinsMount(host) {
  host.classList.add('wk-qa');
  host.innerHTML = '<div class="wk-qa-layers"><section class="qd-layer wk-qa-layer" aria-labelledby="pc-pins-title">'
    + '<header class="qd-head"><div class="qd-head-main"><h2 class="qd-title" id="pc-pins-title">ピン留め</h2></div>'
    + '<button type="button" class="m3-icon-button qd-x" data-pins-close aria-label="閉じる" title="閉じる"><span class="material-symbols-outlined" aria-hidden="true">close</span></button></header>'
    + '<button type="button" class="btn-m3-tonal pc-pins-manage">このボードの別の会話のピンを管理</button>'
    + '<select class="pc-pins-select" aria-label="管理する会話" hidden></select>'
    + '<div class="qd-body" tabindex="0" role="region" aria-label="ピン留めした発言"></div></section></div>';
  const side = pcPinsSide;
  side.body = host.querySelector('.qd-body');
  side.manage = host.querySelector('.pc-pins-manage');
  side.select = host.querySelector('.pc-pins-select');
  side.manage.addEventListener('click', () => {
    pcManagePins(side.select.hidden);
    pcPinsSync();
  });
  side.select.addEventListener('change', () => {
    side.other = side.select.value || null;
    pcPinsSync();
  });
  host.addEventListener('click', e => {
    if (e.target.closest('[data-pins-close]')) return pcPinsStrip.close({ focus: true });
    const remove = e.target.closest('[data-pin-remove]');
    if (remove) return pcChangePin([...side.pins.values()][Number(remove.dataset.pinRemove)], false, side.displayed);
    const jump = e.target.closest('[data-pin-jump]');
    if (!pcShell || !jump) return;
    const target = pcEl().querySelector(`[data-pc-pin="${CSS.escape(jump.dataset.pinJump)}"]`);
    if (!target) return;
    if (wk('work-view').classList.contains('side-overlay')) pcPinsStrip.close({ focus: false });
    target.focus({ preventScroll: true });
    target.closest('.pc-msg').scrollIntoView({ block: 'start' });
  });
  host.addEventListener('keydown', e => {
    if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    pcPinsStrip.close({ focus: true });
  });
}

const pcPinsStrip = sideToolsRegister({
  id: 'pins', icon: 'push_pin', label: 'ピン留め', optional: true, width: { min: 280, def: 360, max: 800 },
  mount: pcPinsMount,
  show(sel, { focus = false } = {}) {
    pcPinsSide.selectedBoard = sel?.board;
    pcPinsSide.open = true;
    pcPinsSync();
    if (focus) (pcShell ? pcPinsSide.body : pcPinsSide.select).focus({ preventScroll: true });
  },
  hide() {
    pcPinsSide.open = false;
    pcManagePins(false);
    pcPinsSide.body.replaceChildren();
    pcPinsSide.pins = pcPinsSide.ids = pcPinsSide.html = null;
  },
  resize() {},
  select({ board }) {
    if (pcPinsSide.selectedBoard === board) return;
    pcPinsSide.selectedBoard = board;
    if (!pcShell) pcPinsSync();
  },
});
