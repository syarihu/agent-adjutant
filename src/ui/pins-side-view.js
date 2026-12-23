/* Optional tool window for the mounted persona chat. Keep pins outside the log cache, scoped to the board and agent conversation. */
const pcPinsKey = key => `adj-chat-pins:${key}`;
const pcPinsSide = { body: null, open: false, html: null, key: null };

function pcReadPins(key) {
  try { return personaChatParsePins(localStorage.getItem(pcPinsKey(key))); }
  catch { return new Map(); }
}

function pcChangePin({ seq, at, kind, text }, add) {
  const key = pcPinsKey(pcShell.pinKey);
  const pin = { seq, at, kind, text };
  const id = personaChatPinId(pin);
  try {
    // Read again before editing so a pin just made in another tab is kept.
    const pins = personaChatParsePins(localStorage.getItem(key));
    if (add) pins.set(id, pin);
    else pins.delete(id);
    if (pins.size) localStorage.setItem(key, JSON.stringify([...pins.values()]));
    else localStorage.removeItem(key);
    pcShell.pins = pins;
  } catch {
    note('ピン留めを変更できませんでした', true, 'ブラウザの保存容量とサイトデータの設定を確認してください');
    return;
  }
  pcRenderList({ preserveScroll: true });
  pcAnnounce(add ? 'ピン留めしました' : 'ピン留めを解除しました');
}

window.addEventListener('storage', e => {
  if (!pcShell?.pinKey || (e.key !== null && e.key !== pcPinsKey(pcShell.pinKey))) return;
  pcShell.pins = pcReadPins(pcShell.pinKey);
  pcRenderList({ preserveScroll: true });
});

function pcPinsSync() {
  const side = pcPinsSide;
  pcPinsStrip.setPresent(!!pcShell);
  if (side.key !== (pcShell?.pinKey ?? null)) {
    side.key = pcShell?.pinKey ?? null;
    side.html = null;
    side.body.replaceChildren();
    side.body.scrollTop = 0;
  }
  if (!pcShell) return;
  if (side.count !== pcShell.pins.size) {
    side.count = pcShell.pins.size;
    pcPinsStrip.setBadge(side.count);
  }
  if (!side.open) return;
  const html = personaChatPinsHtml(pcShell.pins, pcCacheGet(pcShell.key).entries, pcShell.name);
  if (html === side.html) return;
  const focused = side.body.contains(document.activeElement) ? document.activeElement : null;
  const oldIndex = focused?.closest('.pc-pin-item')?.dataset.pinIndex;
  const id = side.ids?.[oldIndex];
  side.ids = [...pcShell.pins.keys()];
  side.html = html;
  side.body.innerHTML = html;
  if (id) {
    const action = focused.hasAttribute('data-pin-remove') ? 'remove' : 'jump';
    const index = side.ids.indexOf(id);
    const target = side.body.querySelector(`[data-pin-index="${index}"] [data-pin-${action}]`);
    (target || side.body).focus({ preventScroll: true });
  }
}

function pcPinsMount(host) {
  host.classList.add('wk-qa');
  host.innerHTML = '<div class="wk-qa-layers"><section class="qd-layer wk-qa-layer" aria-labelledby="pc-pins-title">'
    + '<header class="qd-head"><div class="qd-head-main"><h2 class="qd-title" id="pc-pins-title">ピン留め</h2></div>'
    + '<button type="button" class="m3-icon-button qd-x" data-pins-close aria-label="閉じる" title="閉じる"><span class="material-symbols-outlined" aria-hidden="true">close</span></button></header>'
    + '<div class="qd-body" tabindex="0" role="region" aria-label="ピン留めした発言"></div></section></div>';
  pcPinsSide.body = host.querySelector('.qd-body');
  host.addEventListener('click', e => {
    if (e.target.closest('[data-pins-close]')) return pcPinsStrip.close({ focus: true });
    if (!pcShell) return;
    const remove = e.target.closest('[data-pin-remove]');
    if (remove) return pcChangePin([...pcShell.pins.values()][Number(remove.dataset.pinRemove)], false);
    const jump = e.target.closest('[data-pin-jump]');
    if (!jump) return;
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
  show(_sel, { focus = false } = {}) {
    pcPinsSide.open = true;
    pcPinsSync();
    if (focus) pcPinsSide.body.focus({ preventScroll: true });
  },
  hide() { pcPinsSide.open = false; },
  resize() {}, select() {},
});
