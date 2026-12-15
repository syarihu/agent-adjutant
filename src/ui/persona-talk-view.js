/* ── Persona mode over the middle terminal: the page's half (the markup is persona-talk.js) ─────────────────────────────────────
   While persona mode is on, the selected session's persona floats over the terminal's bottom right in place of 「最後のメッセージ」
   and 「書いて送る」: the icon is a button that can be dragged, and the bubble beside it holds the agent's last message and the box that
   sends text. Drawn from `drawWorkFabs` (work-term-view.js) on every render, so what a poll must not touch is never replaced: the shell
   (and the textarea in it) is drawn once for a session, and a later render changes only the message part, the age, the status line
   and the disabled states. Loaded after work-term-view.js, whose `workSendCore` sends. */

const PT_ID = 'pt';
/* What the shell was drawn for: where its sends go (the board and the session the terminal had then), what it said last, and what
   the last render put in it. */
let ptShell = null;
/* A drag in progress: the pointer, where it began, the offset it began at, and the offset it is at. */
let ptDrag = null;
/* The click that ends a drag is not a toggle. */
let ptNoClick = false;
/* Where the float is drawn now (clamped), so a drag starts from what is on screen. */
let ptPlaced = { ...PT_DEFAULT_POS };
let ptObserver = null;
/* The fallback that finishes a close whose animation end was not heard; one at a time, and every toggle drops it. */
let ptCloseTimer = null;
/* The sessions (by `${board}/${session id}`) with a message the person has not seen behind the shut bubble; kept while the page is. */
const ptUnread = new Set();
const PT_DRAG_PX = 4;

const ptEl = () => wk('wk-term-persona');
const ptOpen = () => prefs.personaTalkOpen !== false;

/* The float is removed: the mode is off, nothing is selected, or the terminal is not on screen. What was typed is already in
   `workSendDrafts` (it is kept on every input), so nothing is lost. */
function clearPersonaTalk() {
  const el = ptEl();
  if (!el || !ptShell) return false;
  ptObserver?.disconnect();
  el.innerHTML = '';
  ptShell = null;
  ptDrag = null;
  return false;
}

/* Puts the float where it belongs: the saved (or the dragged) offset kept inside the stage, with the bubble on the side that has room. */
function ptLayout(pos = (ptDrag?.moved && ptDrag.cur) || prefs.personaTalkPos) {
  const el = ptEl();
  const pt = el?.querySelector('.pt');
  if (!pt || !el.clientWidth || !el.clientHeight) return;
  const icon = pt.querySelector('.pt-icon');
  const bubble = pt.querySelector('.pt-bubble');
  const stage = { w: el.clientWidth, h: el.clientHeight };
  // The bubble is measured whole (no height limit), as wide as the stage allows; the limit is set from where it is put.
  pt.style.setProperty('--pt-max-w', `${Math.max(160, stage.w - icon.offsetWidth - 24)}px`);
  // Dropping the limit to measure resets the scroll of what the bubble holds: put back after.
  const body = pt.querySelector('.pt-body');
  const scrolled = body.scrollTop;
  pt.style.setProperty('--pt-bmax', 'none');
  const open = !bubble.hidden;
  const at = personaTalkPlace(pos, stage, { iw: icon.offsetWidth, ih: icon.offsetHeight, bw: open ? bubble.offsetWidth : 0, bh: open ? bubble.offsetHeight : 0 });
  // The icon is at the offset and nothing else moves it; the bubble is placed from it by the stylesheet (`pt-below`) and these.
  pt.style.setProperty('--pt-r', `${at.right}px`);
  pt.style.setProperty('--pt-b', `${at.bottom}px`);
  pt.style.setProperty('--pt-br', `${at.bubbleRight}px`);
  pt.style.setProperty('--pt-tail', `${at.tail}px`);
  pt.style.setProperty('--pt-bmax', open ? `${at.bubbleMax}px` : 'none');
  pt.classList.toggle('pt-below', at.below);
  if (body.scrollTop !== scrolled) body.scrollTop = scrolled;
  ptPlaced = { right: at.right, bottom: at.bottom };
  personaTalkSyncMore();
}

/* Draws the persona over the terminal of what is selected, and says whether it did: when it did, the two buttons are not drawn.
   `s` is the session the terminal shows (a hub's own for a hub). */
function drawPersonaTalk(sel, hub, s) {
  const el = ptEl();
  const persona = sel?.row?.persona || sel?.persona || null;
  const name = personaName(persona);
  if (!el || !name || !workTerm.term || !workTerm.sessionId || !s?.present) return clearPersonaTalk();
  const board = workTerm.board;
  const sessionId = workTerm.sessionId;
  const draftKey = `${board}/${sessionId}`;
  // One shell for a session: a persona that changes under it (a worker linked to a task) is put in place, so the box keeps the keyboard.
  const key = draftKey;
  if (el.querySelector('.pt')?.dataset.key !== key || !ptShell) {
    el.innerHTML = personaTalkShellHtml({ persona, token: TOKEN, open: ptOpen(), key, id: PT_ID });
    el.querySelector('.pt-send-text').value = workSendDrafts.get(draftKey) || '';
    el.querySelector('[data-pt-send-enter]').checked = prefs.sendEnter !== false;
    ptShell = { key, board, sessionId, draftKey, name, iconHtml: null, msg: null, msgId: null, thinking: null, began: null, label: '', cut: false, overflow: false };
    ptDrag = null;
    if (typeof ResizeObserver === 'function') {
      ptObserver ||= new ResizeObserver(() => ptLayout());
      ptObserver.disconnect();
      ptObserver.observe(el);
      // The bubble is placed from the icon and takes no room of its own in the float, so its size is watched itself.
      ptObserver.observe(el.querySelector('.pt-bubble'));
    }
  }
  const st = stateNow();
  const a = s.agentSession;
  // Thinking: the page's state has not arrived yet, or the agent's ledger says it is working and no gate waits on it. A missing or
  // unreadable ledger is not thinking (the bubble says that it is not known), and neither is a running one whose pane has gone quiet
  // (`idle`: an interrupted turn sends no hook), or the dots would hide the last reply for good.
  const thinking = st.now == null || (restingState(s, st) === 'working' && sessionState(s, st) !== 'waiting');
  const text = a?.lastMessage || '';
  const unknown = thinking ? '' : unknownWhy(s);
  const msg = personaTalkMsgHtml({ text, thinking, unknown });
  if (ptShell.msg !== msg) {
    ptShell.msg = msg;
    el.querySelector('.pt-msg').innerHTML = msg;
  }
  // A message that arrived since this shell last drew: the message part pops in and the icon bounces (a class, not a redraw, so the
  // keyboard and the box are untouched); with the bubble shut the icon carries a dot until it is opened.
  // An unreadable ledger says nothing about the message: the one remembered stays, or the next good read would count it as new. A row
  // that is not there yet is a baseline of none, so the first reply after it is new.
  const msgId = personaTalkMsgId(a);
  if (!a?.error) {
    if (personaTalkIsNew(ptShell.msgId, msgId)) {
      ptPlay(el.querySelector('.pt-msg'), 'pt-pop');
      ptPlay(el.querySelector('.pt-icon'), 'pt-bounce');
      if (!ptOpen()) ptUnread.add(draftKey);
    }
  }
  ptShell.msgId = personaTalkNextId(ptShell.msgId, a);
  // Drawn with the bubble open, it is seen.
  if (ptOpen()) ptUnread.delete(draftKey);
  const shown = !!text;
  ptShell.cut = shown && lastMessageCut(text);
  ptShell.shown = shown;
  personaTalkSyncMore();
  const mins = shown && a.lastMessageAt != null && st.now != null ? minutesSince(a.lastMessageAt, st.now) : null;
  const age = el.querySelector('.pt-age');
  const ageText = mins != null ? agoLabel(mins) : '';
  if (age.textContent !== ageText) age.textContent = ageText;
  const label = personaTalkLabel(name, text || (thinking ? '考えています' : unknown || 'まだ何も話していません'));
  ptShell.name = name;
  ptShell.label = label;
  const iconHtml = personaTalkIconInner(persona, TOKEN);
  if (ptShell.iconHtml !== iconHtml) {
    ptShell.iconHtml = iconHtml;
    el.querySelector('.pt-icon').innerHTML = iconHtml;
  }
  personaTalkSyncIcon();
  // What carries the name besides the labels follows a rename (the shell is drawn again only for another session or icon).
  const hint = personaTalkPlaceholder(name);
  if (el.querySelector('.pt-send-text').placeholder !== hint) el.querySelector('.pt-send-text').placeholder = hint;
  const region = el.querySelector('.pt-bubble');
  if (region.getAttribute('aria-label') !== label) region.setAttribute('aria-label', label);
  // The one line a screen reader hears: said when the thinking begins, and when a reply that is new since then has come (a turn can
  // end with nothing said, and the message that is there is an old one).
  const said = msgId;
  let status = null;
  if (thinking) {
    if (!ptShell.thinking) ptShell.began = said;
    status = '考えています';
  } else if (ptShell.thinking) {
    status = text && said !== ptShell.began ? '返事が来ました' : '';
  }
  if (status != null && el.querySelector('.pt-status').textContent !== status) el.querySelector('.pt-status').textContent = status;
  ptShell.thinking = thinking;
  // The box follows the draft it stands for: the dialog of the same session may have sent it or changed it. Not under the keyboard,
  // and not while a send holds the box.
  const draft = workSendDrafts.get(ptShell.draftKey) || '';
  const box = el.querySelector('.pt-send-text');
  if (!workSending && document.activeElement !== box && box.value !== draft) box.value = draft;
  personaTalkSyncSend();
  ptLayout();
  return true;
}

/* The icon's name, tooltip and dot: the label as the message says it, and 「新しいメッセージ」 while one waits unread behind a shut bubble. */
function personaTalkSyncIcon() {
  const icon = ptEl()?.querySelector('.pt-icon');
  if (!icon || !ptShell) return;
  const unread = !ptOpen() && ptUnread.has(ptShell.draftKey);
  icon.classList.toggle('pt-unread', unread);
  const label = unread ? `${ptShell.label}（新しいメッセージ）` : ptShell.label;
  if (icon.getAttribute('aria-label') !== label) icon.setAttribute('aria-label', label);
  const tip = personaTalkIconTitle(ptShell.name, unread);
  if (icon.title !== tip) icon.title = tip;
}

/* Plays a one-shot animation by its class, again if it is still on: no node is replaced. The class comes off when it ends. */
function ptPlay(el, cls) {
  if (!el) return;
  el.classList.remove(cls);
  void el.offsetWidth;
  el.classList.add(cls);
}
const ptReduced = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

/* 「全文を読む」 is there when the state's text is cut, or when the clamped text overflows what is drawn. Measured while the bubble is
   open (a shut one measures nothing, and keeps the last answer); only the `hidden` of the button changes, never a node. */
function personaTalkSyncMore() {
  const el = ptEl();
  if (!el || !ptShell) return;
  const text = el.querySelector('.pt-text.pt-clamp');
  const bubble = el.querySelector('.pt-bubble');
  if (text && !bubble.hidden && text.clientHeight) ptShell.overflow = text.scrollHeight > text.clientHeight + 1;
  else if (!text) ptShell.overflow = false;
  const want = !!ptShell.shown && (ptShell.cut || ptShell.overflow);
  const more = el.querySelector('.pt-more');
  if (more.hidden === want) more.hidden = !want;
}

/* The send box's disabled states: the reason sending is not possible, on the buttons and the box and said in words. Not while a send
   is in flight, whose buttons `workSendCore` holds. */
function personaTalkSyncSend() {
  const el = ptEl();
  if (!el || !ptShell || workSending) return;
  const why = workSendWhy();
  const box = el.querySelector('.pt-send-text');
  if (box.disabled !== !!why) box.disabled = !!why;
  for (const b of el.querySelectorAll('[data-pt-send]')) {
    if (b.disabled !== !!why) b.disabled = !!why;
    if (why) b.title = why; else b.removeAttribute('title');
  }
  const out = el.querySelector('.pt-send-why');
  if (out.textContent !== why) out.textContent = why;
  out.hidden = !why;
}

/* Opens or shuts the bubble; the choice is the browser's. Opening scales it out from the icon, and shutting scales it back and only then
   hides it (`personaTalkFinishClose`); a toggle meanwhile ends in what `prefs` says. Shutting it with the keyboard inside it puts
   the keyboard on the icon at once. Opening clears the unread dot. */
function personaTalkToggle(open) {
  const el = ptEl();
  const bubble = el?.querySelector('.pt-bubble');
  if (!bubble) return;
  prefs.personaTalkOpen = open;
  savePrefs();
  clearTimeout(ptCloseTimer);
  const icon = el.querySelector('.pt-icon');
  if (!open && bubble.contains(document.activeElement)) icon.focus();
  icon.setAttribute('aria-expanded', String(open));
  if (open) {
    if (ptShell) ptUnread.delete(ptShell.draftKey);
    bubble.classList.remove('pt-closing');
    bubble.toggleAttribute('inert', false);
    bubble.hidden = false;
    // Placed before it is shown, so it does not start from where it was.
    ptLayout();
    if (!ptReduced()) ptPlay(bubble, 'pt-opening');
  } else if (ptReduced() || bubble.hidden) {
    personaTalkFinishClose();
  } else {
    bubble.classList.remove('pt-opening');
    // Out of the tab order from the start of the fade, so the keyboard cannot go back into what is leaving.
    bubble.toggleAttribute('inert', true);
    ptPlay(bubble, 'pt-closing');
    // If the end of the animation is not heard (the page is in the background), it is finished anyway.
    ptCloseTimer = setTimeout(personaTalkFinishClose, 250);
  }
  personaTalkSyncIcon();
  ptLayout();
}

/* The end of shutting: hidden only if it is still meant to be shut. */
function personaTalkFinishClose() {
  clearTimeout(ptCloseTimer);
  const bubble = ptEl()?.querySelector('.pt-bubble');
  if (!bubble || ptOpen()) return;
  bubble.classList.remove('pt-closing', 'pt-opening');
  bubble.toggleAttribute('inert', true);
  bubble.hidden = true;
  ptLayout();
}

/* Sends what is written in the bubble to the session the shell was drawn for (`workSendCore` refuses when the terminal is not that
   one any more). A sent text is cleared; a refused or failed one stays. */
async function personaTalkSend(withEnter) {
  const shell = ptShell;
  const el = ptEl();
  const box = el?.querySelector('.pt-send-text');
  if (!shell || !box || workSending) return;
  const target = { board: shell.board, sessionId: shell.sessionId, draftKey: shell.draftKey, sent: false };
  const { went, term } = await workSendCore({ box, buttons: [...el.querySelectorAll('[data-pt-send]')], withEnter, target });
  if (!went) return;
  if (target.sent && box.isConnected) box.value = '';
  if (ptShell === shell) personaTalkSyncSend();
  // Only put in: the person reads it in the input box and presses Enter.
  if (!withEnter && workTerm.term === term) term.focus();
}

/* `personaTalkSend` from a listener: a failure is said, not left as an unhandled rejection. */
const personaTalkSendSafely = withEnter => personaTalkSend(withEnter)
  .catch(err => note('ターミナルに送る', true, `${err?.message || err}。下書きは残してあります`));

ptEl()?.addEventListener('click', e => {
  const more = e.target.closest('[data-pt-more]');
  if (more) return openWorkLastMessage(more);
  if (e.target.closest('[data-pt-icon]')) {
    if (!ptNoClick) personaTalkToggle(!ptOpen());
    return;
  }
  const b = e.target.closest('[data-pt-send]');
  if (b && !b.disabled) personaTalkSendSafely(b.dataset.ptSend === 'send' && ptEl().querySelector('[data-pt-send-enter]').checked);
});
ptEl()?.addEventListener('keydown', e => {
  if (e.isComposing || e.keyCode === 229) return;
  if (e.key === 'Escape' && e.target.closest('.pt-bubble') && ptOpen()) {
    e.preventDefault();
    e.stopPropagation();
    return personaTalkToggle(false);
  }
  // Enter is a line break; ⌘ or Ctrl with it sends.
  if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && e.target.matches('.pt-send-text')) {
    e.preventDefault();
    personaTalkSendSafely(ptEl().querySelector('[data-pt-send-enter]').checked);
  }
});
ptEl()?.addEventListener('input', e => {
  if (!ptShell || !e.target.matches('.pt-send-text')) return;
  if (e.target.value) workSendDrafts.set(ptShell.draftKey, e.target.value); else workSendDrafts.delete(ptShell.draftKey);
});
ptEl()?.addEventListener('change', e => {
  if (!e.target.matches('[data-pt-send-enter]')) return;
  prefs.sendEnter = e.target.checked;
  savePrefs();
});

/* The drag: a move of more than a few pixels is a drag (and its click is not a toggle); the place is saved when the pointer is let go. */
ptEl()?.addEventListener('animationend', e => {
  const t = e.target;
  if (t.classList.contains('pt-bubble')) {
    if (e.animationName === 'pt-close') personaTalkFinishClose();
    else t.classList.remove('pt-opening');
  } else t.classList.remove('pt-pop', 'pt-bounce');
});
// An image icon (a custom persona) would start the browser's own drag of the image and end the pointer's.
ptEl()?.addEventListener('dragstart', e => { if (e.target.closest?.('[data-pt-icon]')) e.preventDefault(); });
ptEl()?.addEventListener('pointerdown', e => {
  const icon = e.target.closest('[data-pt-icon]');
  if (!icon || e.button !== 0) return;
  ptDrag = { id: e.pointerId, x: e.clientX, y: e.clientY, right: ptPlaced.right, bottom: ptPlaced.bottom, moved: false, cur: null };
  try { icon.setPointerCapture(e.pointerId); } catch { /* a pointer that is already gone */ }
});
ptEl()?.addEventListener('pointermove', e => {
  if (!ptDrag || e.pointerId !== ptDrag.id) return;
  const dx = e.clientX - ptDrag.x;
  const dy = e.clientY - ptDrag.y;
  if (!ptDrag.moved && Math.hypot(dx, dy) < PT_DRAG_PX) return;
  ptDrag.moved = true;
  ptDrag.cur = { right: ptDrag.right - dx, bottom: ptDrag.bottom - dy };
  ptLayout();
});
const personaTalkDragEnd = e => {
  if (!ptDrag || e.pointerId !== ptDrag.id) return;
  if (ptDrag.moved) {
    prefs.personaTalkPos = { right: Math.round(ptPlaced.right), bottom: Math.round(ptPlaced.bottom) };
    savePrefs();
    ptNoClick = true;
    setTimeout(() => { ptNoClick = false; }, 0);
  }
  ptDrag = null;
};
ptEl()?.addEventListener('pointerup', personaTalkDragEnd);
ptEl()?.addEventListener('pointercancel', personaTalkDragEnd);
