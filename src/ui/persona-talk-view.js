/* ── Persona mode under the middle terminal: the page's half (the markup is persona-talk.js) ──────────────────────────────────────
   While persona mode is on, the selected session's persona is a one-row bar under the terminal in place of 「最後のメッセージ」 and
   「書いて送る」. Pressing the bar slides a panel up over the lower part of the terminal: the whole last message and the box that sends
   text. The bar takes its own row (the terminal is one bar shorter, once, when the mode turns on); the panel overlays and never
   resizes the terminal. Drawn from `drawWorkFabs` (work-term-view.js) on every render, so what a poll must not touch is never replaced:
   the shell (and the textarea in it) is drawn once for a session, and a later render changes only the parts, the ages, the status line
   and the disabled states. Loaded after work-term-view.js, whose `workSendCore` sends. */

const PT_ID = 'pt';
/* What the shell was drawn for: where its sends go (the board and the session the terminal had then), what it said last, and what
   the last render put in it. */
let ptShell = null;
/* The fallback that finishes a close whose animation end was not heard; one at a time, and every toggle drops it. */
let ptCloseTimer = null;
/* How many messages wait unread behind the collapsed bar, by `${board}/${session id}`; kept while the page is. */
const ptUnread = new Map();
/* The message key (personaTalkMsgId) each session's bar was closed at with ×; the bar stays away until the key differs. Kept while the page is. */
const ptDismissed = new Map();
/* The last message key each session's shell saw, kept across a switch to another session so a reply that came meanwhile is new when
   the person comes back; only a session's first draw ever is a baseline. */
const ptSeen = new Map();
/* The whole text of the message being read: { key, data, loading, error, stale } for one message, replaced (not edited) when another is
   asked for, so an answer for an older one finds itself no longer the entry and is dropped. Kept when the panel is shut. Opening asks
   again (the registry can replace the whole text under the same time and preview) while the loaded text stays on screen: only an answer
   that passes every check replaces it, and one that fails or is not for this message changes nothing. */
let ptWhole = null;
/* Set by opening the panel: the next read of the whole text asks again even for a key that is loaded. */
let ptAsk = false;
/* The session the last shell was drawn for, kept when it is cleared: a shell for another one starts collapsed. */
let ptLastKey = null;

const ptEl = () => wk('wk-term-persona');
/* The panel is open: kept per browser. A new browser starts collapsed, and what an earlier build kept is not read. */
const ptOpen = () => prefs.personaBarOpen === true;

/* The strip is removed: the mode is off, nothing is selected, or the terminal is not on screen. What was typed is already in
   `workSendDrafts` (it is kept on every input), so nothing is lost. */
function clearPersonaTalk() {
  const el = ptEl();
  if (!el || !ptShell) return false;
  clearTimeout(ptCloseTimer);
  ptAsk = false;
  el.innerHTML = '';
  ptShell = null;
  return false;
}

/* Sets the text of every part of one kind (the name and the age are in the bar and in the panel), touching a node only when it differs. */
function ptSetText(root, selector, text) {
  for (const n of root.querySelectorAll(selector)) if (n.textContent !== text) n.textContent = text;
}
function ptSetHtml(root, selector, html) {
  for (const n of root.querySelectorAll(selector)) if (n.innerHTML !== html) n.innerHTML = html;
}

/* Draws the persona under the terminal of what is selected, and says whether it did: when it did, the two buttons are not drawn.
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
    clearTimeout(ptCloseTimer);
    // Selecting a session puts the keyboard in its terminal, which an open panel would cover: another session's shell starts collapsed
    // (the pref follows). A redraw of the same session keeps the pref.
    // A terminal that already has the keyboard (a poll restored the shell) is covered the same way, and no focusin comes for it.
    const termFocused = !!wk('wk-term-host')?.contains(document.activeElement);
    if (((ptLastKey != null && ptLastKey !== key) || termFocused) && prefs.personaBarOpen === true) {
      prefs.personaBarOpen = false;
      savePrefs();
    }
    ptLastKey = key;
    ptAsk = false;
    el.innerHTML = personaTalkShellHtml({ persona, token: TOKEN, open: false, key, id: PT_ID });
    el.querySelector('.pt-send-text').value = workSendDrafts.get(draftKey) || '';
    el.querySelector('[data-pt-send-enter]').checked = prefs.sendEnter !== false;
    ptShell = { key, board, sessionId, draftKey, name, iconHtml: null, line: null, msg: null, more: null, msgId: ptSeen.has(draftKey) ? ptSeen.get(draftKey) : null, thinking: null, began: null, text: '', stateWord: '' };
  }
  const pt = el.querySelector('.pt');
  const st = stateNow();
  const a = s.agentSession;
  // Thinking: the page's state has not arrived yet, or the agent's ledger says it is working and no gate waits on it. A missing or
  // unreadable ledger is not thinking (the bar says that it is not known), and neither is a running one whose pane has gone quiet
  // (`idle`: an interrupted turn sends no hook), or the dots would hide the last reply for good.
  const thinking = st.now == null || (restingState(s, st) === 'working' && sessionState(s, st) !== 'waiting');
  const text = a?.lastMessage || '';
  const unknown = thinking ? '' : unknownWhy(s);
  // A message that arrived since this shell last drew: the bar and the message pop in (a class, not a redraw, so the keyboard and the
  // box are untouched), and one more waits unread behind a collapsed bar.
  // An unreadable ledger says nothing about the message: the one remembered stays, or the next good read would count it as new. A row
  // that is not there yet is a baseline of none, so the first reply after it is new.
  const msgId = personaTalkMsgId(a);
  const arrived = !a?.error && personaTalkIsNew(ptShell.msgId, msgId);
  if (arrived) {
    ptPlay(pt.querySelector('.pt-bar'), 'pt-flash');
    ptPlay(pt.querySelector('.pt-msg'), 'pt-pop');
  }
  ptShell.msgId = personaTalkNextId(ptShell.msgId, a);
  if (ptShell.msgId != null) ptSeen.set(draftKey, ptShell.msgId);
  // × put the bar away until another message comes: the key it was closed at is no longer the last one. That wins over the pref, which
  // is the browser's: another session's open does not show this one's panel, and does not clear its marker either.
  const away = personaTalkDismissed(ptDismissed.get(draftKey) ?? null, ptShell.msgId);
  if (!away) ptDismissed.delete(draftKey);
  const open = ptOpen() && !away;
  const unread = personaTalkUnreadAfter(ptUnread.get(draftKey) || 0, arrived, open);
  if (unread) ptUnread.set(draftKey, unread); else ptUnread.delete(draftKey);
  ptApplyAway(pt, away);
  ptSyncOpen(pt, open);
  // The whole text is asked for while the panel is open, once for each message (see `personaTalkToggle` for the retry).
  const wholeKey = `${draftKey}/${msgId}`;
  if (open) ptReadWhole(wholeKey, s, a, msgId);
  const shown = personaTalkShownText(text, ptWhole, wholeKey);
  // The message is parsed only when what it is made of changed, so a poll that moves the age does not parse it again, and a link
  // that has the keyboard stays.
  const msgKey = `${shown.note}\n${shown.text}`;
  if (ptShell.msg !== msgKey) {
    ptShell.msg = msgKey;
    // A new draw of the message keeps where the person had scrolled to, unless it is another message.
    const area = pt.querySelector('.pt-msg-area');
    const top = area.scrollTop;
    pt.querySelector('.pt-msg').innerHTML = personaTalkMsgHtml({ text: shown.text, note: shown.note });
    area.scrollTop = arrived ? 0 : top;
  }
  const more = personaTalkMsgMoreHtml({ text, thinking, unknown });
  if (ptShell.more !== more) {
    ptShell.more = more;
    pt.querySelector('.pt-msg-more').innerHTML = more;
  }
  const dots = personaTalkDotsHtml(thinking);
  if (ptShell.dots !== dots) {
    ptShell.dots = dots;
    pt.querySelector('.pt-bar-dots').innerHTML = dots;
  }
  const line = personaTalkBarLineHtml({ text, thinking, unknown });
  if (ptShell.line !== line) {
    ptShell.line = line;
    pt.querySelector('.pt-line').innerHTML = line;
  }
  const mins = text && a.lastMessageAt != null && st.now != null ? minutesSince(a.lastMessageAt, st.now) : null;
  ptSetText(pt, '.pt-age', mins != null ? agoLabel(mins) : '');
  // The state as the board words it everywhere else; the dot's colour is the stylesheet's, by the state.
  const stateName = sessionState(s, st);
  pt.dataset.state = stateName;
  ptShell.stateWord = STATE_LABEL[stateName] || '';
  ptSetText(pt, '.pt-state-word', ptShell.stateWord);
  ptShell.name = name;
  ptShell.text = text || (thinking ? '考えています' : unknown || 'まだ何も話していません');
  ptSetText(pt, '.pt-name', name);
  ptSetText(pt, '.pt-show', `${name} を表示`);
  const iconHtml = personaTalkIconInner(persona, TOKEN);
  if (ptShell.iconHtml !== iconHtml) {
    ptShell.iconHtml = iconHtml;
    ptSetHtml(pt, '[data-pt-icon]', iconHtml);
  }
  ptSyncBar();
  // What carries the name besides the labels follows a rename (the shell is drawn again only for another session or icon).
  const hint = personaTalkPlaceholder(name);
  const box = pt.querySelector('.pt-send-text');
  if (box.placeholder !== hint) box.placeholder = hint;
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
  if (status != null) ptSetText(pt, '.pt-status', status);
  ptShell.thinking = thinking;
  // The box follows the draft it stands for: the dialog of the same session may have sent it or changed it. Not under the keyboard,
  // and not while a send holds the box.
  const draft = workSendDrafts.get(ptShell.draftKey) || '';
  if (!workSending && document.activeElement !== box && box.value !== draft) box.value = draft;
  personaTalkSyncSend();
  return true;
}

/* The bar's badge and its name: the count of what waits unread, and the words a screen reader reads for the whole row. */
function ptSyncBar() {
  const pt = ptEl()?.querySelector('.pt');
  if (!pt || !ptShell) return;
  const unread = ptUnread.get(ptShell.draftKey) || 0;
  const badge = pt.querySelector('.pt-badge');
  const badgeText = personaTalkBadgeText(unread);
  if (badge.textContent !== badgeText) badge.textContent = badgeText;
  badge.hidden = !badgeText;
  const bar = pt.querySelector('.pt-bar');
  const label = personaTalkBarLabel({ name: ptShell.name, state: ptShell.stateWord, unread, text: ptShell.text });
  if (bar.getAttribute('aria-label') !== label) bar.setAttribute('aria-label', label);
  const region = pt.querySelector('.pt-panel');
  const regionLabel = personaTalkLabel(ptShell.name, ptShell.text);
  if (region.getAttribute('aria-label') !== regionLabel) region.setAttribute('aria-label', regionLabel);
}

/* The bar is put away (the strip keeps its height, so the terminal does not move) with only 「<name> を表示」 in its place, or is back. */
function ptApplyAway(pt, away) {
  const bar = pt.querySelector('.pt-bar');
  const show = pt.querySelector('.pt-show');
  // A control that goes away while it has the keyboard hands it to the one that takes its place.
  if (away) {
    show.hidden = false;
    if (bar.contains(document.activeElement)) show.focus();
    bar.hidden = true;
  } else {
    bar.hidden = false;
    if (show.contains(document.activeElement)) bar.focus();
    show.hidden = true;
  }
}

/* Puts the panel in what the render says (the pref, and not away): a panel the DOM has open while it should be shut (the pref was
   changed on another session, or × is in force) is shut at once, and one that should be open but is not (a message brought the bar
   back) is opened without the slide or the focus. A slide that is playing is left to finish. */
function ptSyncOpen(pt, open) {
  const panel = pt.querySelector('.pt-panel');
  const bar = pt.querySelector('.pt-bar');
  const shown = !panel.hidden;
  if (open && !shown) {
    panel.toggleAttribute('inert', false);
    panel.hidden = false;
  } else if (!open && shown && !panel.classList.contains('pt-closing')) {
    const had = panel.contains(document.activeElement);
    bar.toggleAttribute('inert', false);
    panel.classList.remove('pt-opening');
    panel.toggleAttribute('inert', true);
    panel.hidden = true;
    if (had) (bar.hidden ? pt.querySelector('.pt-show') : bar).focus();
  }
  bar.toggleAttribute('inert', open);
  const expanded = String(open);
  if (bar.getAttribute('aria-expanded') !== expanded) bar.setAttribute('aria-expanded', expanded);
}

/* Asks for the whole text of the message: once for a key while the panel stays open, and again each time it is opened (`ptAsk`), but never
   twice at once for a key. A text that is already here stays on screen meanwhile; an answer replaces it only when it is for this session's
   message and begins with the cut text the state has, and a failed or other answer changes nothing (with no text yet, they are the note
   and the cut text). An answer for an entry that has been replaced is dropped. What is shown always comes from `personaTalkShownText`,
   so the cut text is never put back over the whole one by a poll. */
function ptReadWhole(wholeKey, s, a, msgId) {
  const again = ptAsk;
  ptAsk = false;
  const text = a?.lastMessage || '';
  if (!msgId || a?.lastMessageAt == null || !text || !lastMessageCut(text)) return;
  let mine = ptWhole;
  if (mine?.key === wholeKey) {
    if (mine.loading || !again) return;
    mine.loading = true;
    if (!mine.data) { mine.error = null; mine.stale = false; }
  } else {
    mine = ptWhole = { key: wholeKey, data: null, loading: true, error: null, stale: false };
  }
  api(`/api/sessions/${enc(s.id)}/message`).then(data => {
    if (ptWhole !== mine) return;
    if (data?.sessionId === a.sessionId && data.at === a.lastMessageAt && personaTalkWholeMatches(text, data.text)) {
      mine.data = data;
      mine.error = null;
      mine.stale = false;
    } else if (!mine.data) mine.stale = true;
  }).catch(e => {
    if (ptWhole !== mine) return;
    if (!mine.data) mine.error = e.message;
  }).then(() => {
    if (ptWhole !== mine) return;
    mine.loading = false;
    // The normal draw puts it in place (and does nothing for a terminal that has moved to another session).
    renderWorkTerm();
  });
}

/* Plays a one-shot animation by its class, again if it is still on: no node is replaced. The class comes off when it ends. */
function ptPlay(el, cls) {
  if (!el) return;
  el.classList.remove(cls);
  void el.offsetWidth;
  el.classList.add(cls);
}
const ptReduced = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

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

/* Opens or collapses the panel; the choice is the browser's. Opening slides it up and moves the keyboard into it (the box, or the
   collapse button when the box is disabled), asks for the whole message again, and clears what was unread; the bar is inert meanwhile.
   Collapsing slides it down and only then hides it (`personaTalkFinishClose`), puts the keyboard on the bar at once, and a toggle
   meanwhile ends in what `prefs` says. `instant` skips the slide (for ×). */
function personaTalkToggle(open, { instant = false } = {}) {
  const el = ptEl();
  const panel = el?.querySelector('.pt-panel');
  const bar = el?.querySelector('.pt-bar');
  if (!panel || !bar) return;
  prefs.personaBarOpen = open;
  savePrefs();
  clearTimeout(ptCloseTimer);
  bar.setAttribute('aria-expanded', String(open));
  if (open) {
    if (ptShell) ptUnread.delete(ptShell.draftKey);
    // Asked again on every open, with what is loaded kept on screen until an answer that checks out comes (see `ptReadWhole`).
    ptAsk = true;
    bar.toggleAttribute('inert', true);
    panel.classList.remove('pt-closing');
    panel.toggleAttribute('inert', false);
    panel.hidden = false;
    if (!ptReduced()) ptPlay(panel, 'pt-opening');
    const box = panel.querySelector('.pt-send-text');
    (box.disabled ? panel.querySelector('[data-pt-collapse]') : box).focus();
    ptSyncBar();
    renderWorkTerm();
    return;
  }
  bar.toggleAttribute('inert', false);
  if (panel.contains(document.activeElement)) bar.focus();
  if (instant || ptReduced() || panel.hidden) {
    personaTalkFinishClose();
  } else {
    panel.classList.remove('pt-opening');
    // Out of the tab order from the start of the slide, so the keyboard cannot go back into what is leaving.
    panel.toggleAttribute('inert', true);
    ptPlay(panel, 'pt-closing');
    // If the end of the animation is not heard (the page is in the background), it is finished anyway.
    ptCloseTimer = setTimeout(personaTalkFinishClose, 250);
  }
}

/* The end of collapsing: hidden only if it is still meant to be collapsed. */
function personaTalkFinishClose() {
  clearTimeout(ptCloseTimer);
  const panel = ptEl()?.querySelector('.pt-panel');
  if (!panel || ptOpen()) return;
  const had = panel.contains(document.activeElement);
  panel.classList.remove('pt-closing', 'pt-opening');
  panel.toggleAttribute('inert', true);
  panel.hidden = true;
  if (had) {
    const bar = ptEl().querySelector('.pt-bar');
    (bar.hidden ? ptEl().querySelector('.pt-show') : bar).focus();
  }
}

/* × : the panel collapses and the bar goes until the next message. Only the small 「<name> を表示」 button stays in the strip, which
   keeps its height, so the terminal does not grow back and the person can still bring the box up when the agent waits for them.
   The keyboard goes to the terminal. */
function personaTalkDismiss() {
  const el = ptEl();
  const pt = el?.querySelector('.pt');
  if (!pt || !ptShell) return;
  ptDismissed.set(ptShell.draftKey, ptShell.msgId ?? '');
  personaTalkToggle(false, { instant: true });
  ptApplyAway(pt, true);
  ptFocusAfterCollapse(pt);
}

/* The keyboard after the panel was collapsed or put away: the terminal, but not while it is ended (the reconnect placeholder covers it
   and a focus there goes nowhere you can see), when it goes to what the strip shows instead. */
function ptFocusAfterCollapse(pt) {
  if (workTerm.term && workTerm.ended == null) return workTerm.term.focus();
  const show = pt.querySelector('.pt-show');
  (show.hidden ? pt.querySelector('.pt-bar') : show).focus();
}

/* 「<name> を表示」: the bar is back, collapsed, with the keyboard on it. */
function personaTalkRestore() {
  const el = ptEl();
  const pt = el?.querySelector('.pt');
  if (!pt || !ptShell) return;
  ptDismissed.delete(ptShell.draftKey);
  // Back collapsed: the pref may have been set to open on another session meanwhile.
  personaTalkToggle(false, { instant: true });
  ptApplyAway(pt, false);
  pt.querySelector('.pt-bar').focus();
}

/* Sends what is written in the panel to the session the shell was drawn for (`workSendCore` refuses when the terminal is not that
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
  // Only put in: the person reads it in the input box and presses Enter. The panel collapses first (the bar comes back), or it would
  // cover the prompt that now has the keyboard.
  if (!withEnter && workTerm.term === term) {
    if (ptShell === shell && ptOpen()) personaTalkToggle(false);
    if (workTerm.ended == null) term.focus();
  }
}

/* `personaTalkSend` from a listener: a failure is said, not left as an unhandled rejection. */
const personaTalkSendSafely = withEnter => personaTalkSend(withEnter)
  .catch(err => note('ターミナルに送る', true, `${err?.message || err}。下書きは残してあります`));

ptEl()?.addEventListener('click', e => {
  if (e.target.closest('[data-pt-bar]')) return personaTalkToggle(true);
  if (e.target.closest('[data-pt-collapse]')) return personaTalkToggle(false);
  if (e.target.closest('[data-pt-close]')) return personaTalkDismiss();
  if (e.target.closest('[data-pt-show]')) return personaTalkRestore();
  const b = e.target.closest('[data-pt-send]');
  if (b && !b.disabled) personaTalkSendSafely(b.dataset.ptSend === 'send' && ptEl().querySelector('[data-pt-send-enter]').checked);
});
ptEl()?.addEventListener('keydown', e => {
  if (e.isComposing || e.keyCode === 229) return;
  if (e.key === 'Escape' && e.target.closest('.pt-panel') && ptOpen()) {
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
ptEl()?.addEventListener('animationend', e => {
  const t = e.target;
  // The dots' animation never ends and does not bubble a class to take off; only the panel's slides and the one-shot pops do.
  if (t.classList.contains('pt-panel')) {
    if (e.animationName === 'pt-down') personaTalkFinishClose();
    else t.classList.remove('pt-opening');
  } else t.classList.remove('pt-pop', 'pt-flash');
});
/* The keyboard coming into the terminal by any route (a click on the selected row, 「ターミナルで確かめる」, the terminal's own click) collapses
   an open panel, which would cover the prompt. The terminal keeps the keyboard: nothing is focused from here. */
wk('wk-term-host')?.addEventListener('focusin', () => {
  if (ptShell && ptOpen() && !ptEl().querySelector('.pt-panel')?.hidden) personaTalkToggle(false);
});
