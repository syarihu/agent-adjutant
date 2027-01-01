/* ── Chat view for sessions with a name: the page's half (the pure half is persona-chat.js) ─────────────────────────────
   While `prefs.sessionChat` is on, a session that has a persona and whose conversation the board can read is shown in this view in the
   terminal's place in the middle pane, at once or from the heading's switch, as `prefs.sessionOpensIn` says: it fills `.wk-term-stage` below `#wk-term-ask`, and the terminal, its buttons and the persona bar under it are
   hidden but keep their boxes (persona-chat.css), so the terminal and its PTY keep running at the same size; `#wk-term-host` is inert
   while it is shown. The session's heading (`#wk-term-head`) is the chat's heading too: the right end of its first row switches
   between the two (「ターミナル」 while the chat is shown, 「チャット」 while the terminal is, when the chat is available). It polls
   `GET /api/sessions/<id>/talk?after=<n>` every 3 seconds while open and visible, merges entries per `${board}/${sessionId}` key,
   and sends messages through `workSendCore` (`work-term-view.js`). Loaded after `persona-talk-view.js`. */

const PC_ID = 'pc';
const PC_POLL_MS = 3000;
const PC_FETCH_TIMEOUT_MS = 15000;
const PC_MAX_KEYS = 8;
const PC_STICK_PX = 40;

/* Cached conversation state by `${board}/${sessionId}` (at most PC_MAX_KEYS keys, LRU order). */
const pcCache = new Map();
/* Keys with a `/talk` fetch currently in flight: never two requests at once for a key. */
const pcInFlight = new Set();
/* The hub-worker exchange by key, held and asked for beside the conversation, and the keys with a request in flight. */
const pcExchange = new Map();
const pcExInFlight = new Set();
/* Per-key monotonic request token so a late answer from a superseded request is dropped. */
const pcReqToken = new Map();
/* Expanded multi-tool run keys per session key; kept while the page stays open. */
const pcOpenTools = new Map();
/* Optimistic pending prompt rows per session key: `[{ id, text, at, afterSeq, serverAt }]`. */
const pcPending = new Map();
/* The `seq` of logged prompts that already acknowledged a pending row, per session key, so one prompt never acknowledges two. */
const pcAcked = new Map();
/* When the pending row of each acknowledged prompt was sent (in the server's clock), by `seq`, per session key: it keeps the prompt's place. */
const pcSentAt = new Map();
/* Estimated `serverNowSec - browserNowSec` from the most recent `/talk` response, or null before one arrives with `now`. */
let pcClockOffsetSec = null;
/* User avatar URLs that failed to load: not asked for again when the list is drawn again. */
const pcBadMeAvatars = new Set();
let pcPendingSeq = 0;

/* State of the currently mounted chat shell, or null when the chat is closed or unavailable. */
let pcShell = null;
/* Latest available session context passed into `drawPersonaChat`, kept even while closed so pressing the persona bar reopens it. */
let pcAvail = null;
/* Session key shown in the terminal though it may have a chat: the person closed the chat, or the session opened in the terminal. It stays
   so until another session is selected or the chat is opened by a press. */
let pcClosedKey = null;
/* Session key a press is opening to answer in its terminal: that selection starts there, whatever the setting says. */
let pcTermFor = null;
/* Session key the chat was last shown for. */
let pcShownKey = null;
/* Last selected session key (`${board}/${sessionId}`) observed by `drawPersonaChat`, independent of chat availability. */
let pcLastKey = null;
/* Active poll timeout id and generation counter incremented on close/clear/session switch. */
let pcPollTimer = null;
let pcPollGen = 0;

/* Returns `#wk-term-chat`, creating it once inside `.wk-term-stage` if the template omitted it. */
function pcEl() {
  let el = wk('wk-term-chat');
  if (!el) {
    const stage = document.querySelector('.wk-term-stage');
    if (stage) {
      el = document.createElement('div');
      el.className = 'wk-term-chat';
      el.id = 'wk-term-chat';
      stage.appendChild(el);
    }
  }
  return el;
}

/* Whether the selected row could open in chat mode once state and terminal attach: pref on, the session has a name, and the board can
   read its conversation. `s` is the session in the board's state, null while that is not loaded. */
function personaChatCouldOpen(sel, s = null) {
  if (!prefs.sessionChat) return false;
  const persona = sel?.row?.persona || sel?.persona || null;
  return Boolean(personaName(persona)) && personaChatReadable(s);
}

/* Whether the chat view is available for `(sel, s)` right now: it could open, the terminal is mounted and the session present. */
function pcAvailability(sel, s) {
  if (!personaChatCouldOpen(sel, s)) return null;
  const persona = sel?.row?.persona || sel?.persona || null;
  const name = personaName(persona);
  if (!workTerm.term || !workTerm.sessionId || !s?.present) return null;
  return { persona, name };
}

/* Toggles `inert` on the hidden terminal host, its buttons and the persona bar so neither clicks nor Tab reach them while the chat is
   shown in their place. While inert, `terminal.js` skips fitting so the PTY keeps its size; leaving inert refits it to the container. */
function pcSetInert(on) {
  const wasInert = wk('wk-term-host')?.hasAttribute('inert');
  for (const id of ['wk-term-host', 'wk-term-fabs', 'wk-term-persona']) wk(id)?.toggleAttribute('inert', on);
  if (!on && wasInert && workTerm.ended == null) workTerm.term?.fit();
}

/* Keeps the end of the chat in view when `.pc-body` changes height (such as when an on-screen keyboard opens or the composer grows),
   unless the person had scrolled up or a mention popover is holding the list still. */
function pcKeepBottomOnResize() {
  if (!pcShell?.stickBottom || pcShell.pop) return;
  const list = pcEl()?.querySelector('.pc-list');
  if (list) {
    list.scrollTop = list.scrollHeight;
    pcShell.autoTop = list.scrollTop;
  }
}

/* Keeps the chat header clear of `#wk-term-ask` when questions slide down over the stage. Never resizes `#wk-term-host`. */
function pcSyncTopPad(el = pcEl()) {
  if (!el) return;
  if (!pcShell) {
    el.style.paddingTop = '';
    return;
  }
  const ask = workAskEl();
  const h = ask ? ask.getBoundingClientRect().height : 0;
  el.style.paddingTop = h > 0 ? `${Math.ceil(h)}px` : '';
}

function pcCacheGet(key) {
  return pcCache.get(key) || personaChatEmptyHeld();
}

/* Stores a session's log cache entry in LRU order, evicting the oldest key past PC_MAX_KEYS. */
function pcCachePut(key, entry) {
  if (pcCache.has(key)) {
    pcCache.delete(key);
  } else if (pcCache.size >= PC_MAX_KEYS) {
    const oldest = pcCache.keys().next().value;
    if (oldest !== undefined) {
      pcCache.delete(oldest);
      pcOpenTools.delete(oldest);
      pcPending.delete(oldest);
      pcAcked.delete(oldest);
      pcExchange.delete(oldest);
      pcSentAt.delete(oldest);
    }
  }
  pcCache.set(key, entry);
}

function pcAtBottom(list) {
  if (!list) return true;
  return list.scrollHeight - list.scrollTop - list.clientHeight <= PC_STICK_PX;
}

function pcStopPoll() {
  clearTimeout(pcPollTimer);
  pcPollTimer = null;
}

/* Schedules the next poll 3 seconds after the previous one settles, paused while the tab is hidden. */
function pcSchedulePoll(gen) {
  pcStopPoll();
  if (!pcShell || gen !== pcPollGen || document.hidden) return;
  pcPollTimer = setTimeout(() => {
    pcPollTimer = null;
    if (!pcShell || gen !== pcPollGen || document.hidden) return;
    if (typeof workTermOn === 'function' && !workTermOn()) return void clearPersonaChat();
    if (!workTerm.term || !workTerm.sessionId || `${workTerm.board}/${workTerm.sessionId}` !== pcShell.key) {
      return void pcUnmountOnly();
    }
    pcPollNow();
  }, PC_POLL_MS);
}

/* Starts an immediate read for the open chat's session if visible, still active, and none is already in flight for its key. */
function pcPollNow() {
  if (!pcShell || document.hidden) return;
  if (typeof workTermOn === 'function' && !workTermOn()) return void clearPersonaChat();
  if (!workTerm.term || !workTerm.sessionId || `${workTerm.board}/${workTerm.sessionId}` !== pcShell.key) {
    return void pcUnmountOnly();
  }
  pcStopPoll();
  const { key, sessionId } = pcShell;
  pcExchangeFetch(key, sessionId);
  pcSuggestionFetch();
  if (pcInFlight.has(key)) return;
  const held = pcCacheGet(key);
  const after = held.loaded ? held.last : 0;
  pcFetch(key, sessionId, after);
}

/* Announces a short status update to screen readers, clearing first so repeated messages are announced again. */
function pcAnnounce(text) {
  const status = pcEl()?.querySelector('.pc-status');
  if (!status) return;
  status.textContent = '';
  if (!text) return;
  setTimeout(() => {
    if (status.isConnected) status.textContent = text;
  }, 0);
}

/* Reads `/api/sessions/<id>/talk?after=<after>` once for `key`, bounded by `PC_FETCH_TIMEOUT_MS`. Late answers from superseded
   or expired tokens are dropped; answers for a key that is no longer on screen are still stored in `pcCache` without touching
   another session's DOM. If an incremental read returns after its baseline was evicted or reset, discard and refetch from 0. */
function pcFetch(key, sessionId, after) {
  if (pcInFlight.has(key)) return;
  const shell = pcShell;
  pcInFlight.add(key);
  const token = (pcReqToken.get(key) || 0) + 1;
  pcReqToken.set(key, token);

  const cur = pcCacheGet(key);
  if (!cur.loaded) {
    pcCachePut(key, { ...cur, loading: true });
    if (pcShell?.key === key) pcRenderList();
  }

  const controller = typeof AbortController === 'function' ? new AbortController() : null;
  let timedOut = false;
  let abortToken = null;
  const timeoutId = setTimeout(() => {
    timedOut = true;
    if (pcReqToken.get(key) === token) {
      abortToken = token + 1;
      pcReqToken.set(key, abortToken);
    }
    controller?.abort();
  }, PC_FETCH_TIMEOUT_MS);

  const reqStartMs = Date.now();
  const opts = controller ? { signal: controller.signal } : {};
  api(`/api/sessions/${enc(sessionId)}/talk?after=${after}`, opts).then(answer => {
    clearTimeout(timeoutId);
    if (timedOut) {
      if (abortToken != null && pcReqToken.get(key) === abortToken) {
        pcInFlight.delete(key);
        const latestHeld = pcCacheGet(key);
        pcCachePut(key, personaChatMergeError(latestHeld, '時間内に応答がありませんでした'));
        if (pcShell && pcShell.key === key) {
          pcShell.visitFetchFailed = true;
          pcRenderList();
          pcSchedulePoll(pcPollGen);
        }
      }
      return;
    }
    if (pcReqToken.get(key) !== token) return;
    pcInFlight.delete(key);
    if (typeof answer?.now === 'number' && Number.isFinite(answer.now)) {
      pcClockOffsetSec = answer.now - Math.round((reqStartMs + Date.now()) / 2000);
      const pending = pcPending.get(key);
      if (pending) {
        for (const p of pending) {
          if (p && typeof p.at === 'number' && Number.isFinite(p.at) && !Number.isFinite(p.serverAt)) {
            p.serverAt = p.at + pcClockOffsetSec;
          }
        }
      }
    }
    const latestHeld = pcCacheGet(key);
    if (after > 0 && (!latestHeld.loaded || latestHeld.last < after)) {
      if (pcShell && pcShell.key === key) pcFetch(key, sessionId, 0);
      return;
    }
    const wasLoaded = latestHeld.loaded;
    const prevLast = latestHeld.last;
    const prevLen = latestHeld.entries.length;
    const merged = personaChatMerge(latestHeld, answer, after, { maxEntries: PC_MAX_ENTRIES });
    const sessionReset = Boolean(latestHeld.sessionId && merged.state.sessionId !== latestHeld.sessionId);
    if (merged.reset || sessionReset) {
      pcOpenTools.delete(key);
      pcAcked.delete(key);
      pcSentAt.delete(key);
      const pending = pcPending.get(key);
      if (pending) {
        for (const p of pending) {
          if (p) p.afterSeq = 0;
        }
      }
    }
    pcCachePut(key, merged.state);
    if (!pcShell || pcShell.key !== key) return;
    if (pcShell === shell) pcShell.confirmedTalk = answer?.sessionId || null;
    if (merged.reset && after > 0) {
      pcRenderList();
      pcFetch(key, sessionId, 0);
      return;
    }
    pcShell.visitTalkFresh = true;
    pcShell.visitFetchFailed = false;
    const grew = merged.state.last > prevLast || merged.state.entries.length > prevLen;
    const hasNewReply = wasLoaded && !merged.reset && !sessionReset
      && merged.state.entries.some(e => e.seq > prevLast && e.kind === 'reply');
    pcRenderList({ grew });
    if (hasNewReply) pcAnnounce(`${pcShell.name} から返事が来ました`);
    pcSchedulePoll(pcPollGen);
  }).catch(err => {
    clearTimeout(timeoutId);
    const expectedToken = timedOut ? abortToken : token;
    if (expectedToken == null || pcReqToken.get(key) !== expectedToken) return;
    pcInFlight.delete(key);
    const latestHeld = pcCacheGet(key);
    const msg = (timedOut || err?.name === 'AbortError')
      ? '時間内に応答がありませんでした'
      : (err?.message || String(err));
    pcCachePut(key, personaChatMergeError(latestHeld, msg));
    if (!pcShell || pcShell.key !== key) return;
    pcShell.visitFetchFailed = true;
    pcRenderList();
    pcSchedulePoll(pcPollGen);
  });
}

/* Reads `/api/sessions/<id>/exchange?after=<last>` once for `key`, on the conversation's timer. It never schedules a poll of its
   own, and a failure keeps what was held and shows its own line. When what is held no longer follows on (`reset`), it reads again
   with `fromStart`, which never resets, and what is held stays on screen until that answer lands. Should that read fail, what is
   held is dropped: it may be of a directory's earlier worker. */
function pcExchangeFetch(key, sessionId, fromStart = false) {
  if (pcExInFlight.has(key)) return;
  pcExInFlight.add(key);
  const held = pcExchange.get(key) || personaExchangeEmptyHeld();
  const after = held.loaded && !fromStart ? held.last : 0;
  const controller = typeof AbortController === 'function' ? new AbortController() : null;
  const timeoutId = setTimeout(() => controller?.abort(), PC_FETCH_TIMEOUT_MS);
  const settle = (state, failed = false) => {
    clearTimeout(timeoutId);
    pcExInFlight.delete(key);
    // A key evicted while the request was out keeps nothing.
    if (!pcCache.has(key)) return;
    const before = pcExchange.get(key) || personaExchangeEmptyHeld();
    pcExchange.set(key, state);
    if (pcShell?.key === key) {
      if (failed) pcShell.visitFetchFailed = true;
      else pcShell.visitExFresh = true;
      pcRenderList({ grew: state.last > before.last });
    }
  };
  api(`/api/sessions/${enc(sessionId)}/exchange?after=${after}`, controller ? { signal: controller.signal } : {}).then(answer => {
    const merged = personaExchangeMerge(pcExchange.get(key), answer, after);
    // Off screen there is nothing to keep showing: dropped, and read when the key is shown again.
    if (!merged.reset || pcShell?.key !== key || !pcCache.has(key)) return void settle(merged.state);
    // Another hub's log numbers its entries on its own: an open popover must not find its number there.
    if ((pcExchange.get(key)?.hub || '') !== (answer?.hub || '')) settle(merged.state);
    clearTimeout(timeoutId);
    pcExInFlight.delete(key);
    pcExchangeFetch(key, sessionId, true);
  }).catch(err => {
    const msg = err?.name === 'AbortError' ? '時間内に応答がありませんでした' : (err?.message || String(err));
    settle({ ...((!fromStart && pcExchange.get(key)) || personaExchangeEmptyHeld()), error: msg }, true);
  });
}

/* Unmounts the chat DOM, stops polling, and restores `#wk-term-host` and `#wk-term-persona` interactivity. */
function pcUnmountShell() {
  pcStopPoll();
  ++pcPollGen;
  pcSetInert(false);
  pcShell?.paneWatch?.disconnect();
  const el = pcEl();
  if (el) {
    el.innerHTML = '';
    el.style.paddingTop = '';
  }
  pcShell = null;
  pcPinsSync();
}

/* Unmounts the chat while keeping `pcClosedKey` and `pcLastKey` so a brief unavailability does not reopen a closed chat. */
function pcUnmountOnly() {
  pcAvail = null;
  if (pcShell) pcUnmountShell();
  else pcSetInert(false);
  return false;
}

/* Clears the chat view completely (setting turned off, leaving the work view, or switched to a PR read-through). */
function clearPersonaChat() {
  if (pcLastKey) { pcPending.delete(pcLastKey); pcAcked.delete(pcLastKey); }
  if (pcAvail?.key) { pcPending.delete(pcAvail.key); pcAcked.delete(pcAvail.key); }
  pcAvail = null;
  pcClosedKey = null;
  pcShownKey = null;
  pcLastKey = null;
  if (pcShell) pcUnmountShell();
  else pcSetInert(false);
  return false;
}

/* What the heading's switch between the terminal and the chat says (work-term-head.js): 'chat' while the chat is shown, 'term' while the
   terminal is and the chat could be opened for this session, '' when there is no chat to switch to. */
function personaChatHeadMode() {
  if (pcShell) return 'chat';
  return personaChatTakesBar() ? 'term' : '';
}

/* The switch between the terminal and the chat when a press makes it (not a selection, whose whole middle changes anyway). Going to
   the chat, the chat rises in while the terminal fades out under it: the terminal is already `visibility: hidden` by then, and the
   keyframes hold it visible until they end. Only the conversation fades in: the composer, which takes the keyboard as the chat opens,
   only moves, so its focus ring is never under the fade (motion.js). Going back, the terminal, its buttons and the persona bar fade in
   together; the chat goes at once, as closing does elsewhere (motion.css). A decelerating curve (M3's emphasized decelerate, as the menus in motion.css) over 420ms, so the change is followed
   by the eye. `motionAnimate` does nothing with reduced motion asked for. Neither changes a box, so the terminal keeps its size. */
const PC_SWITCH_MS = 420;
function pcSwitchMotion(toChat) {
  if (typeof motionAnimate !== 'function') return;
  const host = wk('wk-term-host');
  const opts = { duration: PC_SWITCH_MS, easing: 'cubic-bezier(.05, .7, .1, 1)' };
  if (toChat) {
    motionAnimate(pcEl()?.querySelector('.pc'), [{ transform: 'translateY(16px)' }, { transform: 'none' }], opts);
    motionAnimate(pcEl()?.querySelector('.pc-body'), [{ opacity: 0 }, { opacity: 1 }], opts);
    motionAnimate(host, [{ visibility: 'visible', opacity: 1 }, { visibility: 'visible', opacity: 0 }], opts);
  } else {
    motionAnimate(host, [{ opacity: 0, transform: 'translateY(-12px)' }, { opacity: 1, transform: 'none' }], opts);
    for (const id of ['wk-term-fabs', 'wk-term-persona']) motionAnimate(wk(id), [{ opacity: 0 }, { opacity: 1 }], opts);
  }
}

/* Draws the middle again after the chat was opened or closed from a press, so the heading's switch follows. */
function pcRedrawHead() {
  if (typeof renderWorkTerm === 'function') renderWorkTerm();
}

/* Whether pressing the persona bar should open the chat view instead of the bar's slide-up panel. */
function personaChatTakesBar() {
  return !!pcAvail && !!prefs.sessionChat && !!workTerm.term && `${workTerm.board}/${workTerm.sessionId}` === pcAvail.key;
}

/* Reopens the chat view for the currently selected session (called when pressing the persona bar). */
function personaChatOpen() {
  if (!personaChatTakesBar()) return false;
  pcClosedKey = null;
  const was = !!pcShell;
  const opened = pcMountOrUpdate({ fromSelection: false, focusComposer: true });
  pcRedrawHead();
  if (opened && !was) pcSwitchMotion(true);
  return opened;
}

/* Closes the chat view for the current session, keeping it closed until another session is selected or the bar is pressed,
   and returns keyboard focus to the terminal when it is still connected. */
function personaChatClose() {
  if (!pcShell) return false;
  pcClosedKey = pcShell.key;
  pcUnmountShell();
  pcRedrawHead();
  pcSwitchMotion(false);
  if (typeof work !== 'undefined') work.autoSeenKey = null;
  if (typeof workMaybeMarkNonChatSeen === 'function') workMaybeMarkNonChatSeen();
  if (workTerm.ended == null) {
    if (isCoarsePointer()) wk('wk-term-host')?.focus({ preventScroll: true });
    else workTerm.term?.focus();
  }
  return true;
}

/* A press elsewhere that opens session `key` (`board/session id`) to answer in its terminal (the TODO's 「ターミナルで答える」). Called
   before the selection is made; a chat already shown for it is closed. */
function personaChatAnswerInTerm(key) {
  if (pcShell?.key === key) personaChatClose();
  else pcTermFor = key;
}

/* Gives the keyboard to the chat of session `key` when it is shown: the composer, else the conversation. */
function personaChatTakeFocus(key) {
  if (pcShell?.key !== key) return false;
  const box = pcEl()?.querySelector('.pc-input');
  const target = !isCoarsePointer() && box && !box.disabled ? box : pcEl()?.querySelector('.pc-list');
  target?.focus({ preventScroll: true });
  return !!target;
}

/* Attaches a one-shot `error` listener to each user avatar image (no inline handler); one that already failed is removed at once,
   leaving the glyph underneath. */
function pcWatchMeAvatars(root) {
  for (const img of root.querySelectorAll('img[data-pc-me-img]')) {
    const drop = () => {
      const src = img.getAttribute('src');
      if (src) pcBadMeAvatars.add(src);
      img.remove();
    };
    img.addEventListener('error', drop, { once: true });
    if (img.complete && !img.naturalWidth) drop();
  }
}

/* ── The popover of an exchange message ──
   One element in the shell, beside the list and not in it, since the list's content is replaced on every change. `pcShell.pop` is
   the key of the message it is open for, or null; it goes with the shell. Elements of the list are found again by that key, never
   kept: a redraw replaces them. */

const pcPopEl = () => pcEl()?.querySelector('.pc-x-pop') || null;
const pcMention = key => [...(pcEl()?.querySelectorAll('[data-pc-mention]') || [])].find(b => b.dataset.pcMention === key) || null;
const pcPopEntry = key => (pcExchange.get(pcShell.key)?.entries || []).find(x => `x:${x.seq}` === key) || null;
/* Whether the task of a message can be opened from here, as the card's detail dialog is opened from the heading. */
const pcCanOpenTask = (slug, id) => !!withPanelState(() => findPersonaHistoryTask(slug, id));

/* Whether `node` is in the open popover or is its mention: focus between the two has not left. */
const pcPopPaired = node => !!node && (!!pcPopEl()?.contains(node) || node.dataset?.pcMention === pcShell.pop);

/* Gives a mention the focus. `reveal` also scrolls it into view when it is not wholly in the list's visible part, so the focus is
   not where it cannot be seen. Not left to `focus()`, which scrolls nothing for an element that already holds the focus. */
function pcFocusMention(mention, reveal) {
  mention.focus({ preventScroll: true });
  const list = reveal && pcEl()?.querySelector('.pc-list');
  if (!list) return;
  const r = mention.getBoundingClientRect();
  const view = list.getBoundingClientRect();
  if (r.top < view.top || r.bottom > view.bottom) mention.scrollIntoView({ block: 'nearest' });
}

/* Writes the popover's content when it changed, keeping where it was scrolled to and the focus on the task's button. */
function pcPopDraw(pop, x) {
  const parts = personaChatExchangePopHtml(x, pcExchange.get(pcShell.key), pcCanOpenTask);
  pop.setAttribute('aria-label', parts.label);
  if (pcShell.popHtml === parts.html) return;
  const held = document.activeElement !== pop && pop.contains(document.activeElement);
  const top = pop.scrollTop;
  pop.innerHTML = parts.html;
  pcShell.popHtml = parts.html;
  pop.scrollTop = top;
  // The button that held the focus is a new element now, or is gone.
  if (held) (pop.querySelector('[data-pc-x-task]') || pop).focus({ preventScroll: true });
}

/* Puts the open popover beside its mention. The natural height is read from `scrollHeight` with `maxHeight` left in place, and
   not from the box on screen, which the entrance animation scales (motion.css). */
function pcPopPlace() {
  const pop = pcShell?.pop ? pcPopEl() : null;
  const body = pop && pcEl().querySelector('.pc-body');
  const mention = pop && pcMention(pcShell.pop);
  if (!body || !mention) return;
  const top = pop.scrollTop;
  const pane = body.getBoundingClientRect();
  const r = mention.getBoundingClientRect();
  const at = personaChatPopPlace({
    pane: { width: body.clientWidth, height: body.clientHeight },
    anchor: { left: r.left - pane.left, top: r.top - pane.top, bottom: r.bottom - pane.top },
    width: pop.offsetWidth,
    height: pop.scrollHeight + pop.offsetHeight - pop.clientHeight,
  });
  pop.style.left = `${at.left}px`;
  pop.style.top = `${at.top}px`;
  pop.style.maxHeight = `${at.maxHeight}px`;
  pop.scrollTop = top;
}

/* Closes the popover. `refocus` says where the focus goes: 'mention', 'list', or nowhere, when it has its own way to go. */
function pcPopClose(refocus = '') {
  const key = pcShell?.pop;
  if (!key) return;
  // First: the focus moving below must not be taken for it leaving an open popover.
  pcShell.pop = null;
  pcShell.popHtml = null;
  // A press on its mention has nothing left to settle.
  pcShell.press = null;
  const mention = pcMention(key);
  mention?.setAttribute('aria-expanded', 'false');
  if (refocus === 'mention' && mention) pcFocusMention(mention, true);
  else if (refocus) pcEl()?.querySelector('.pc-list')?.focus({ preventScroll: true });
  const pop = pcPopEl();
  if (pop) {
    pop.hidden = true;
    pop.innerHTML = '';
  }
}

/* After the list was drawn again, or left as it was: the popover is brought up to what is held now and put beside its mention,
   which may be a new element. It closes when its message is no longer drawn. */
function pcPopSync() {
  if (!pcShell?.pop) return;
  const pop = pcPopEl();
  const x = pcPopEntry(pcShell.pop);
  const mention = pcMention(pcShell.pop);
  if (!pop || !x || !mention) return void pcPopClose(pop?.contains(document.activeElement) ? 'list' : '');
  pcPopDraw(pop, x);
  mention.setAttribute('aria-expanded', 'true');
  pcPopPlace();
}

function pcPopOpen(key) {
  const pop = pcPopEl();
  if (!pop || !pcPopEntry(key)) return;
  pcPopClose();
  pcShell.pop = key;
  // Shown before it is measured.
  pop.hidden = false;
  pcPopSync();
  pop.scrollTop = 0;
  pop.focus({ preventScroll: true });
}

/* A press outside closes the popover at once, except on its own mention, whose click closes it. What the press leaves to be
   decided is kept in `pcShell.press`, `{ key, own }` (`own`: it was on the open mention), until it is over. */
function pcPopPointerDown(e) {
  if (!pcShell) return;
  pcShell.press = null;
  if (!pcShell.pop) return;
  const pop = pcPopEl();
  if (!pop || pop.contains(e.target)) return;
  const key = pcShell.pop;
  const own = e.target.closest?.('[data-pc-mention]')?.dataset.pcMention === key;
  if (!own) pcPopClose();
  pcShell.press = { key, own };
}

/* The press is over. Waited out for a tick: a touch moves the focus only after the pointer is up, however long it was down. */
function pcPopRelease() {
  const shell = pcShell;
  const press = shell?.press;
  if (!press) return;
  setTimeout(() => {
    if (pcShell !== shell || shell.press !== press) return;
    shell.press = null;
    pcPopSettle(press);
  });
}

/* Where the press left the focus says what is still to do. It goes back to the mention only when the press took it nowhere; the
   list counts as nowhere, since a press on the text of a message focuses it. */
function pcPopSettle({ key, own }) {
  // An outside press: nothing when it opened a popover. A press on the open mention: nothing when its click came and closed it, or
  // when the focus is still with the two (dragged off where a pressed button is focused).
  if (own ? pcShell.pop !== key || pcPopPaired(document.activeElement) : pcShell.pop) return;
  const at = document.activeElement;
  const nowhere = !at || at === document.body || at === pcEl()?.querySelector('.pc-list');
  // Dragged off the mention, with no click to close it.
  if (own) pcPopClose();
  const mention = nowhere && pcMention(key);
  if (mention) pcFocusMention(mention, false);
}

/* The popover and its open mention are one pair: focus leaving the pair for something else closes the popover, and stays where it
   went. A focus that goes nowhere is not leaving, since a redraw of the list removes the focused mention. */
function pcPopFocusOut(e) {
  // While the open mention is pressed, WebKit gives the focus to the list around it before the click: that is not leaving.
  if (!pcShell?.pop || pcShell.press?.own) return;
  const to = e.relatedTarget;
  if (!to || !pcPopPaired(e.target) || pcPopPaired(to)) return;
  pcPopClose();
}

/* The task's button: the card's detail dialog, as the heading's 「タスク詳細」 opens it. */
function pcPopOpenTask(button) {
  const raw = button.dataset.pcXTask;
  const slash = raw.indexOf('/');
  const shell = pcShell;
  const key = shell.pop;
  withPanelState(() => {
    const task = findPersonaHistoryTask(raw.slice(0, slash), raw.slice(slash + 1));
    if (!task) return void note('タスクを開く', true, 'このタスクはいまのボードの一覧にありません');
    pcPopClose('mention');
    // A poll replaces the mention while the dialog is open, so it is looked up again when the dialog gives the focus back.
    const mention = () => (pcShell === shell ? pcMention(key) : null);
    openTaskDetail(task, {
      get isConnected() { return !!mention(); },
      focus: () => {
        const back = mention();
        if (back) pcFocusMention(back, true);
      },
    });
  });
}

/* Renders only the message list inside the open chat shell, preserving scroll position when scrolled up and restoring focus
   on an interactive toggle button inside the list if one was active. */
function pcRenderList({ forceScroll = false, grew = false, preserveScroll = false } = {}) {
  const el = pcEl();
  if (!el || !pcShell || !pcAvail) return;
  const list = el.querySelector('.pc-list');
  if (!list) return;

  const key = pcShell.key;
  const held = pcCacheGet(key);
  if (pcAvail.s?.agentSession?.sessionId || pcAvail.s?.conversation) pcShell.confirmedTalk = null;
  const pinKey = personaChatPinKey(pcShell.board, held.sessionId, pcAvail.s, pcShell.confirmedTalk);
  if (pcShell.pinKey !== pinKey) {
    pcShell.pinKey = pinKey;
    pcShell.pins = pinKey ? pcReadPins(pinKey) : new Map();
  }
  const nowSec = Math.floor(Date.now() / 1000);
  const rawPending = pcPending.get(key) || [];
  let acked = pcAcked.get(key);
  if (!acked) { acked = new Set(); pcAcked.set(key, acked); }
  let sentAt = pcSentAt.get(key);
  if (!sentAt) { sentAt = new Map(); pcSentAt.set(key, sentAt); }
  const activePending = personaChatPrunePending(rawPending, held.entries, nowSec,
    { acked, onAck: (seq, placeAt) => { acked.add(seq); if (Number.isFinite(placeAt)) sentAt.set(seq, placeAt); } });
  if (activePending.length) pcPending.set(key, activePending); else pcPending.delete(key);

  const exchange = pcExchange.get(key) || null;
  const visitReady = pcShell.visitTalkFresh && pcShell.visitExFresh && !pcShell.visitFetchFailed;
  if (!pcShell.unreadResolved && held.loaded && visitReady) {
    pcShell.unreadResolved = true;
    const combined = personaChatMergeTimeline(personaChatPlaceSent(held.entries, activePending, sentAt), exchange?.entries);
    pcShell.unreadLine = personaChatFirstUnreadKey(combined, pcShell.visitBaseCursor, held.sessionId);
  }

  const st = stateNow();
  const s = pcAvail.s;
  const thinking = !!s && restingState(s, st) === 'working' && sessionState(s, st) !== 'waiting';
  const me = personaChatMe(typeof work !== 'undefined' ? work?.doc : null, prefs.personaChatGithub, pcBadMeAvatars);
  const html = personaChatListHtml({
    entries: held.entries,
    pins: pinKey ? pcShell.pins : null,
    pending: activePending,
    persona: pcAvail.persona,
    token: TOKEN,
    me,
    loading: held.loading && !held.loaded,
    unnamed: held.unnamed === true,
    error: held.error,
    thinking,
    openTools: pcOpenTools.get(key) || new Set(),
    exchange,
    sentAt,
    unreadLine: pcShell.unreadLine,
  });

  const scrollToUnreadOrBottom = () => {
    const marker = pcShell.unreadLine ? list.querySelector('[data-pc-unread]') : null;
    if (marker) {
      const listRect = list.getBoundingClientRect();
      const markRect = marker.getBoundingClientRect();
      const offset = markRect.top - listRect.top + list.scrollTop - 24;
      list.scrollTop = Math.max(0, offset);
      pcShell.stickBottom = pcAtBottom(list);
      pcShell.hasNew = !pcShell.stickBottom;
    } else {
      list.scrollTop = list.scrollHeight;
      pcShell.stickBottom = true;
      pcShell.hasNew = false;
    }
    pcShell.autoTop = list.scrollTop;
    const jump = el.querySelector('[data-pc-jump]');
    if (jump) jump.hidden = pcShell.stickBottom || !pcShell.hasNew;
  };

  pcPinsSync();
  if (pcShell.listHtml === html) {
    if (pcShell.unreadResolved && !pcShell.unreadScrolled) {
      pcShell.unreadScrolled = true;
      const userScrolled = pcShell.userScrolledWhileWaiting;
      pcShell.userScrolledWhileWaiting = false;
      if (userScrolled) {
        pcShell.stickBottom = pcAtBottom(list);
      } else {
        scrollToUnreadOrBottom();
      }
    } else if (forceScroll) {
      list.scrollTop = list.scrollHeight;
      pcShell.autoTop = list.scrollTop;
      pcShell.userScrolledWhileWaiting = false;
      pcShell.stickBottom = true;
      pcShell.hasNew = false;
      const jump = el.querySelector('[data-pc-jump]');
      if (jump) jump.hidden = true;
    }
    pcPopSync();
    pcRecordVisibleSeen();
    return;
  }

  const atBottom = pcAtBottom(list);
  const initialScroll = pcShell.unreadResolved && !pcShell.unreadScrolled;
  // While a popover is open the list holds still, so the message it belongs to stays where it is being read.
  const shouldStick = !preserveScroll && !initialScroll && (forceScroll || (!pcShell.pop && (pcShell.stickBottom || atBottom)));
  const prevTop = list.scrollTop;
  const active = list.contains(document.activeElement) ? document.activeElement : null;
  const focusSel = active?.dataset?.pcPin != null ? `[data-pc-pin="${CSS.escape(active.dataset.pcPin)}"]`
    : active?.dataset?.pcTools != null ? `[data-pc-tools="${CSS.escape(active.dataset.pcTools)}"]`
    : active?.dataset?.pcMention != null ? `[data-pc-mention="${CSS.escape(active.dataset.pcMention)}"]` : null;

  list.innerHTML = html;
  pcShell.listHtml = html;
  pcWatchMeAvatars(list);

  if (initialScroll) {
    pcShell.unreadScrolled = true;
    const userScrolled = pcShell.userScrolledWhileWaiting;
    pcShell.userScrolledWhileWaiting = false;
    if (userScrolled) {
      list.scrollTop = prevTop;
      pcShell.stickBottom = pcAtBottom(list);
    } else {
      scrollToUnreadOrBottom();
    }
  } else if (shouldStick) {
    list.scrollTop = list.scrollHeight;
    pcShell.autoTop = list.scrollTop;
    if (forceScroll) pcShell.userScrolledWhileWaiting = false;
    pcShell.stickBottom = true;
    pcShell.hasNew = false;
  } else {
    list.scrollTop = prevTop;
    pcShell.stickBottom = pcAtBottom(list);
    if (grew && !pcShell.stickBottom) pcShell.hasNew = true;
  }

  const jump = el.querySelector('[data-pc-jump]');
  if (jump) jump.hidden = pcShell.stickBottom || !pcShell.hasNew;

  if (focusSel && !list.contains(document.activeElement)) {
    list.querySelector(focusSel)?.focus({ preventScroll: true });
  }
  pcPopSync();
  pcRecordVisibleSeen();
}

/* Record what the person can actually see in the open chat right now:
   - At the bottom (and visible on screen): advance the chat-seen cursor to the end of the loaded log and mark the row read.
   - Scrolled above the bottom: advance only the chat-seen cursor to the entries visible inside `.pc-list`; keep the row unread.
   - Never changes `pcShell.unreadLine` during the visit. */
function pcRecordVisibleSeen() {
  if (!pcShell || !pcShell.unreadResolved || pcShell.visitFetchFailed) return;
  if (typeof workSurfaceVisible !== 'function' || !workSurfaceVisible(pcEl())) return;
  if (!work.open) return;
  const list = pcEl()?.querySelector('.pc-list');
  if (!list) return;
  const held = pcCacheGet(pcShell.key);
  if (!held.loaded) return;
  const exchangeEntries = pcExchange.get(pcShell.key)?.entries || [];
  if (pcAtBottom(list)) {
    const hasTalkAt = held.entries.some(e => e && e.pending !== true && Number.isFinite(e.orderAt ?? e.at));
    const fallbackAt = hasTalkAt ? null : workServerNow();
    const patch = workChatCursorOf(held.entries, exchangeEntries, held.sessionId, fallbackAt);
    if (Object.keys(patch).length && typeof workWriteChatSeen === 'function') {
      workWriteChatSeen(work.open.nwo, [[work.open.id, patch]]);
    }
    if (typeof workMarkOpenRead === 'function') workMarkOpenRead();
    return;
  }
  const listRect = list.getBoundingClientRect();
  if (!listRect || listRect.height <= 0) return;
  const visibleTalk = [];
  const visibleEx = [];
  for (const row of list.querySelectorAll('[data-pc-seen-talk], [data-pc-seen-ex]')) {
    const r = row.getBoundingClientRect();
    if (r.top >= listRect.bottom) break;
    if (r.bottom <= listRect.top) continue;
    const at = Number(row.dataset.pcSeenAt);
    const hasAt = Number.isFinite(at);
    if (row.dataset.pcSeenTalk != null) {
      const seq = Number(row.dataset.pcSeenTalk);
      if (Number.isFinite(seq)) visibleTalk.push({ seq, ...(hasAt ? { at } : {}) });
    } else if (row.dataset.pcSeenEx != null) {
      const seq = Number(row.dataset.pcSeenEx);
      if (Number.isFinite(seq)) visibleEx.push({ seq, ...(hasAt ? { at } : {}) });
    }
  }
  if (!visibleTalk.length && !visibleEx.length) return;
  const patch = workChatCursorOf(visibleTalk, visibleEx, held.sessionId, null);
  if (Object.keys(patch).length && typeof workWriteChatSeen === 'function') {
    workWriteChatSeen(work.open.nwo, [[work.open.id, patch]]);
  }
}

/* Synchronises the composer's disabled state and notice banner. Left untouched while a send is in flight (`workSending`).
   A disconnected terminal disables the input box and the send button; while the terminal is asking only the send button is
   disabled, so a draft can still be written (Enter then sends nothing: `personaChatSend` checks the button).
   Renders the notice before disabling so focus leaving a disabled control has somewhere to go: the input box when it stays
   enabled, else 「ターミナルを開く」 (else the conversation). */
function pcSyncSend() {
  const el = pcEl();
  if (!el || !pcShell || !pcAvail || workSending) return;
  const { why, lockInput } = personaChatComposer({
    sendWhy: workSendWhy(),
    prompt: pcAvail.prompt,
    merged: pcAvail.merged,
    permission: pcAvail.permission,
    starting: personaChatStarting(pcAvail.s),
  });
  const box = el.querySelector('.pc-input');
  const sendBtn = el.querySelector('[data-pc-send]');
  const notice = el.querySelector('.pc-notice');
  if (notice) {
    const html = personaChatNoticeHtml(why);
    if (pcShell.noticeHtml !== html) {
      pcShell.noticeHtml = html;
      notice.innerHTML = html;
    }
    notice.hidden = !why;
  }
  const disableSend = !!why;
  const active = document.activeElement;
  const losing = (box && !box.disabled && lockInput && active === box)
    || (sendBtn && !sendBtn.disabled && disableSend && active === sendBtn);
  if (losing) {
    const target = (!lockInput && box) || notice?.querySelector('[data-pc-open-term]') || el.querySelector('.pc-list');
    target?.focus({ preventScroll: true });
  }
  if (box && box.disabled !== lockInput) box.disabled = lockInput;
  if (sendBtn) {
    if (sendBtn.disabled !== disableSend) sendBtn.disabled = disableSend;
    sendBtn.title = why || '送る';
  }
}

/* Returns the reason the composer cannot send right now ('' when allowed). */
function pcCurrentWhy() {
  if (!pcAvail) return '';
  return personaChatComposer({
    sendWhy: workSendWhy(),
    prompt: pcAvail.prompt,
    merged: pcAvail.merged,
    permission: pcAvail.permission,
    starting: personaChatStarting(pcAvail.s),
  }).why;
}

/* Updates the in-memory prompt suggestion and syncs the keyboard placeholder and touch button using text only. */
function pcSetSuggestion(raw) {
  const shell = pcShell;
  const el = pcEl();
  if (!shell || !el) return;
  const next = personaChatNormalizeSuggestion(raw);
  shell.suggestion = next;
  const box = el.querySelector('.pc-input');
  const btn = el.querySelector('[data-pc-suggest]');
  const label = btn?.querySelector('.pc-suggest-text');
  const coarse = personaChatCoarsePointer();
  const showBtn = Boolean(next && coarse && box && !box.disabled && !box.value);
  if (btn) {
    btn.hidden = !showBtn;
    if (showBtn) {
      btn.setAttribute('aria-label', `入力候補を入れる: ${next}`);
      btn.title = next;
      if (label) label.textContent = next;
    } else {
      btn.removeAttribute('aria-label');
      btn.removeAttribute('title');
      if (label) label.textContent = '';
    }
  }
  pcSyncComposerHint(box, shell.name);
  if (showBtn) pcKeepBottomOnResize();
}

/* Invalidates any in-flight suggestion read and clears the displayed suggestion. */
function pcInvalidateSuggestion(shell = pcShell) {
  if (!shell) return;
  shell.suggestionReq++;
  shell.suggestionInFlight = false;
  if (shell.suggestion) pcSetSuggestion('');
}

/* Reads `/api/sessions/<id>/suggestion` only for an open, visible, idle Claude Code session with an empty unlocked composer. */
function pcSuggestionFetch() {
  const shell = pcShell;
  const el = pcEl();
  if (!shell || !el || !pcAvail || document.hidden) return;
  const box = el.querySelector('.pc-input');
  const eligible = personaChatSuggestionEligible({
    agent: pcAvail.s?.agent,
    present: pcAvail.s?.present,
    state: restingState(pcAvail.s, stateNow()),
    why: pcCurrentWhy(),
    draft: box?.value || '',
  });
  if (!eligible) {
    pcInvalidateSuggestion(shell);
    return;
  }
  if (shell.suggestionInFlight) return;
  shell.suggestionInFlight = true;
  const token = ++shell.suggestionReq;
  api(`/api/sessions/${enc(shell.sessionId)}/suggestion`).then(answer => {
    if (pcShell !== shell || shell.suggestionReq !== token) return;
    shell.suggestionInFlight = false;
    const curBox = pcEl()?.querySelector('.pc-input');
    const stillEligible = pcAvail && personaChatSuggestionEligible({
      agent: pcAvail.s?.agent,
      present: pcAvail.s?.present,
      state: restingState(pcAvail.s, stateNow()),
      why: pcCurrentWhy(),
      draft: curBox?.value || '',
    });
    if (!stillEligible) {
      if (shell.suggestion) pcSetSuggestion('');
      return;
    }
    pcSetSuggestion(answer?.suggestion);
  }).catch(() => {
    if (pcShell !== shell || shell.suggestionReq !== token) return;
    shell.suggestionInFlight = false;
    if (shell.suggestion) pcSetSuggestion('');
  });
}

/* Puts the active suggestion into the empty composer without sending it. */
function pcAcceptSuggestion({ composing = false } = {}) {
  const shell = pcShell;
  const box = pcEl()?.querySelector('.pc-input');
  if (!shell || !box || box.disabled) return false;
  const text = personaChatAcceptSuggestion(box.value, shell.suggestion, { composing });
  if (!text) return false;
  box.value = text;
  workSendDrafts.set(shell.draftKey, text);
  pcSetSuggestion('');
  box.focus({ preventScroll: true });
  try {
    const end = text.length;
    box.setSelectionRange(end, end);
  } catch { /* ignore */ }
  pcAnnounce('入力候補を入力欄に入れました');
  return true;
}

/* ── Slash-skill suggestions (combobox over `.pc-input`) ── */
const PC_SKILLS_REFRESH_MS = 30000;

function pcReadSkillRecents() {
  try {
    const raw = typeof localStorage !== 'undefined' ? localStorage.getItem(PC_SKILL_RECENTS_KEY) : null;
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.filter(x => typeof x === 'string' && x) : [];
  } catch {
    return [];
  }
}

function pcSaveSkillRecent(name) {
  const next = personaChatRecordRecentSkill(pcReadSkillRecents(), name);
  try {
    if (typeof localStorage !== 'undefined') localStorage.setItem(PC_SKILL_RECENTS_KEY, JSON.stringify(next));
  } catch { /* ignore storage errors */ }
  return next;
}

/* Caps the skill listbox height so it fits between the chat top (heading / `#wk-term-ask`) and the composer (above the keyboard). */
function pcSkillMaxHeight() {
  const shell = pcShell;
  const el = pcEl();
  if (!shell?.skillOpen || !el) return;
  const pop = el.querySelector('.pc-skills');
  const foot = el.querySelector('.pc-foot');
  if (!pop || !foot) return;
  const elRect = el.getBoundingClientRect();
  const footRect = foot.getBoundingClientRect();
  const padTop = parseFloat(el.style.paddingTop) || 0;
  const room = Math.floor(footRect.top - (elRect.top + padTop) - 12);
  pop.style.maxHeight = `${Math.max(0, Math.min(280, room))}px`;
}

/* Closes the skill listbox without moving focus or scrolling the conversation. */
function pcSkillClose({ dismiss = false } = {}) {
  const shell = pcShell;
  const el = pcEl();
  if (!shell) return;
  const box = el?.querySelector('.pc-input');
  if (dismiss && box) shell.skillDismissedFor = box.value;
  shell.skillOpen = false;
  shell.skillItems = [];
  shell.skillIndex = 0;
  shell.skillMoved = false;
  shell.skillHtml = null;
  const pop = el?.querySelector('.pc-skills');
  if (pop) {
    pop.hidden = true;
    pop.innerHTML = '';
    pop.style.maxHeight = '';
  }
  if (box && box.getAttribute?.('aria-expanded') === 'true') {
    box.setAttribute('aria-expanded', 'false');
    box.removeAttribute?.('aria-activedescendant');
  }
}

/* Reads `/api/sessions/<id>/skills` on demand when the composer asks for `/` completions. Never called by the 3s poll. */
function pcSkillsFetch(force = false) {
  const shell = pcShell;
  if (!shell || !pcAvail || pcAvail.s?.agent !== 'claude') return;
  if (shell.skillsInFlight) return;
  const talkLast = pcCacheGet(shell.key).last || 0;
  const stale = shell.skills === null
    || force
    || (Date.now() - shell.skillsFetchedAt) > PC_SKILLS_REFRESH_MS
    || talkLast !== shell.skillsTalkLast;
  if (!stale) return;
  shell.skillsInFlight = true;
  const token = ++shell.skillsReq;
  api(`/api/sessions/${enc(shell.sessionId)}/skills`).then(answer => {
    if (pcShell !== shell || shell.skillsReq !== token) return;
    shell.skillsInFlight = false;
    shell.skills = personaChatNormalizeSkills(answer?.skills);
    shell.skillsFetchedAt = Date.now();
    shell.skillsTalkLast = pcCacheGet(shell.key).last || 0;
    pcSkillSync({ fetch: false });
  }).catch(() => {
    if (pcShell !== shell || shell.skillsReq !== token) return;
    shell.skillsInFlight = false;
    if (shell.skills === null) {
      shell.skills = [];
      shell.skillsFetchedAt = Date.now();
      shell.skillsTalkLast = pcCacheGet(shell.key).last || 0;
    }
    pcSkillSync({ fetch: false });
  });
}

/* Syncs the skill listbox with the current composer value. Never scrolls `.pc-list`, marks messages read, or opens the keyboard. */
function pcSkillSync({ fetch = true } = {}) {
  const shell = pcShell;
  const el = pcEl();
  if (!shell || !el || !pcAvail) return;
  const box = el.querySelector('.pc-input');
  const pop = el.querySelector('.pc-skills');
  if (!box || !pop || box.disabled || pcAvail.s?.agent !== 'claude') {
    pcSkillClose();
    return;
  }
  const value = box.value;
  const query = personaChatSkillQuery(value);
  if (query === null) {
    shell.skillDismissedFor = null;
    pcSkillClose();
    return;
  }
  if (shell.skillDismissedFor !== null && shell.skillDismissedFor === value) {
    pcSkillClose();
    return;
  }
  if (fetch) pcSkillsFetch(false);
  const skills = shell.skills;
  if (!skills || !skills.length) {
    pcSkillClose();
    return;
  }
  const sameQuery = shell.skillOpen && query === shell.skillQuery;
  const prevName = sameQuery && shell.skillMoved && shell.skillItems[shell.skillIndex]
    ? shell.skillItems[shell.skillIndex].name
    : null;
  const items = personaChatFilterSkills(skills, query, pcReadSkillRecents());
  if (!items.length) {
    pcSkillClose();
    return;
  }
  let nextIndex = 0;
  if (prevName) {
    const found = items.findIndex(item => item.name === prevName);
    if (found >= 0) nextIndex = found;
    else shell.skillMoved = false;
  }
  if (!sameQuery) shell.skillMoved = false;
  shell.skillOpen = true;
  shell.skillQuery = query;
  shell.skillItems = items;
  shell.skillIndex = nextIndex;
  const html = personaChatSkillListHtml(items, nextIndex, { id: PC_ID });
  if (shell.skillHtml !== html) {
    const prevScroll = pop.scrollTop;
    pop.innerHTML = html;
    shell.skillHtml = html;
    pop.scrollTop = prevScroll;
  }
  pop.hidden = false;
  box.setAttribute('aria-expanded', 'true');
  box.setAttribute('aria-activedescendant', `${PC_ID}-skill-${nextIndex}`);
  pcSkillMaxHeight();
}

/* Moves the active option inside the open skill listbox by `delta`, wrapping around. */
function pcSkillMove(delta) {
  const shell = pcShell;
  const el = pcEl();
  if (!shell?.skillOpen || !el || !shell.skillItems.length) return false;
  const n = shell.skillItems.length;
  const next = (shell.skillIndex + delta + n) % n;
  shell.skillIndex = next;
  shell.skillMoved = true;
  const pop = el.querySelector('.pc-skills');
  const box = el.querySelector('.pc-input');
  if (pop) {
    const buttons = pop.querySelectorAll('.pc-skill-item');
    buttons.forEach((btn, i) => {
      const on = i === next;
      btn.classList.toggle('is-active', on);
      btn.setAttribute('aria-selected', on ? 'true' : 'false');
      if (on) btn.scrollIntoView?.({ block: 'nearest' });
    });
    // Cached HTML still reflects the previous active option; clear it so the next sync reconciles the DOM.
    shell.skillHtml = null;
  }
  if (box) box.setAttribute('aria-activedescendant', `${PC_ID}-skill-${next}`);
  return true;
}

/* Fills the composer with `/<name> ` without sending it, keeping focus in the text box. */
function pcSkillAccept(name) {
  const shell = pcShell;
  const box = pcEl()?.querySelector('.pc-input');
  if (!shell || !box || box.disabled) return false;
  const clean = typeof name === 'string' ? name.trim() : '';
  if (!clean) return false;
  const text = `/${clean} `;
  box.value = text;
  workSendDrafts.set(shell.draftKey, text);
  shell.skillDismissedFor = null;
  pcSkillClose();
  pcInvalidateSuggestion(shell);
  box.focus({ preventScroll: true });
  try {
    const end = text.length;
    box.setSelectionRange(end, end);
  } catch { /* ignore */ }
  pcAnnounce(`/${clean} を入力欄に入れました`);
  return true;
}

/* Keeps the composer's placeholder and `enterkeyhint` in step with the current main pointer and active suggestion. */
function pcSyncComposerHint(box = pcEl()?.querySelector('.pc-input'), name = pcShell?.name) {
  if (!box || !name) return;
  const coarse = personaChatCoarsePointer();
  const showGhost = Boolean(pcShell?.suggestion && !coarse && !box.value && !box.disabled);
  const hint = showGhost ? pcShell.suggestion : personaChatPlaceholder(name, coarse);
  const enterHint = personaChatEnterKeyHint(coarse);
  if (box.placeholder !== hint) box.placeholder = hint;
  box.classList?.toggle('has-suggestion', showGhost);
  if (box.getAttribute('enterkeyhint') !== enterHint) box.setAttribute('enterkeyhint', enterHint);
}

/* Mounts the chat shell once per session (starting polling and moving focus when appropriate), or updates only the changed parts. */
function pcMountOrUpdate({ fromSelection = false, focusComposer = false } = {}) {
  const el = pcEl();
  if (!el || !pcAvail) return false;
  const { key, board, sessionId, s, persona, name } = pcAvail;
  let mountedNow = false;
  let moveFocus = false;

  if (el.querySelector('.pc')?.dataset.key !== key || !pcShell) {
    const active = document.activeElement;
    const host = wk('wk-term-host');
    // The terminal is about to turn inert: a keyboard left in it would be lost, so it moves here whatever opened the chat.
    moveFocus = focusComposer || !!host?.contains(active) || (fromSelection && (!active || active === document.body));
    pcStopPoll();
    ++pcPollGen;
    // Another session's shell is replaced without being unmounted.
    pcShell?.paneWatch?.disconnect();
    el.innerHTML = personaChatShellHtml({ persona, key, id: PC_ID });
    const box = el.querySelector('.pc-input');
    if (box) box.value = workSendDrafts.get(key) || '';
    pcShell = {
      key,
      board,
      sessionId,
      draftKey: key,
      pins: new Map(),
      pinKey: null,
      name,
      listHtml: null,
      noticeHtml: null,
      stickBottom: true,
      hasNew: false,
      pop: null,
      popHtml: null,
      press: null,
      paneWatch: null,
      suggestion: '',
      suggestionReq: 0,
      suggestionInFlight: false,
      skills: null,
      skillsInFlight: false,
      skillsReq: 0,
      skillsFetchedAt: 0,
      skillsTalkLast: 0,
      skillOpen: false,
      skillItems: [],
      skillIndex: 0,
      skillMoved: false,
      skillQuery: '',
      skillHtml: null,
      skillDismissedFor: null,
      visitBaseCursor: typeof workChatSeenOfOpen === 'function' ? workChatSeenOfOpen() : null,
      visitTalkFresh: false,
      visitExFresh: false,
      visitFetchFailed: false,
      unreadResolved: false,
      unreadLine: null,
      unreadScrolled: false,
      autoTop: null,
      userScrolledWhileWaiting: false,
    };
    const body = el.querySelector('.pc-body');
    if (body && typeof ResizeObserver === 'function') {
      pcShell.paneWatch = new ResizeObserver(() => {
        pcKeepBottomOnResize();
        pcPopPlace();
        pcSkillMaxHeight();
      });
      pcShell.paneWatch.observe(body);
    }
    mountedNow = true;
  }

  pcShownKey = key;
  pcSetInert(true);

  if (typeof ptUnread !== 'undefined' && ptUnread.has(key)) {
    ptUnread.delete(key);
    if (typeof ptSyncBar === 'function') ptSyncBar();
  }

  const pc = el.querySelector('.pc');
  const st = stateNow();
  const stateWord = STATE_LABEL[sessionState(s, st)] || '';
  const regionLabel = personaChatLabel(name, stateWord);
  if (pc.getAttribute('aria-label') !== regionLabel) pc.setAttribute('aria-label', regionLabel);
  pcShell.name = name;

  const box = pc.querySelector('.pc-input');
  if (box) {
    pcSyncComposerHint(box, name);
    const draft = workSendDrafts.get(pcShell.draftKey) || '';
    if (!workSending && document.activeElement !== box && box.value !== draft) box.value = draft;
  }

  pcSyncSend();
  const canSuggest = personaChatSuggestionEligible({
    agent: s?.agent,
    present: s?.present,
    state: restingState(s, st),
    why: pcCurrentWhy(),
    draft: box?.value || '',
  });
  if (!canSuggest) pcInvalidateSuggestion(pcShell);
  else if (pcShell.suggestion) pcSetSuggestion(pcShell.suggestion);
  pcSyncTopPad(el);
  pcSkillSync({ fetch: mountedNow || pcShell.skillOpen });
  pcRenderList({ forceScroll: mountedNow });

  if (mountedNow) {
    pcPollNow();
    // A row chosen, or a move from the terminal, asked for the keyboard of this session's terminal: the chat is in its place.
    const asked = workTerm.focusFor === key;
    if (asked) workTerm.focusFor = null;
    if (moveFocus || (asked && workTerm.mayFocus?.())) personaChatTakeFocus(key);
  }
  return true;
}

/* Called from `renderWorkTermOverlays` right after `drawWorkFabs`: opens, updates, keeps closed, or clears the chat view. */
function drawPersonaChat({ sel = null, hub = null, s = null, task = null, merged = null, prompt = null } = {}) {
  const el = pcEl();
  if (!prefs.sessionChat) return clearPersonaChat();

  const curKey = workTerm.sessionId ? `${workTerm.board}/${workTerm.sessionId}` : null;
  let selectionChanged = false;
  if (curKey && curKey !== pcLastKey) {
    if (pcLastKey) { pcPending.delete(pcLastKey); pcAcked.delete(pcLastKey); }
    pcLastKey = curKey;
    // What a session opens in is read here and nowhere else, so changing the setting leaves the one on screen as it is.
    pcClosedKey = prefs.sessionOpensIn === 'term' || pcTermFor === curKey ? curKey : null;
    pcTermFor = null;
    pcShownKey = null;
    selectionChanged = true;
  }

  const avail = pcAvailability(sel, s);
  if (!el || !avail) {
    // A session shown in the terminal for want of a name or a conversation keeps it when one comes (the mode turned on, names handed
    // out while it runs): the person may be typing there, so only the switch appears. One whose chat was already shown comes back.
    // Not decided before the work document and the board's state have both said what the session is.
    if (curKey && sel && s && pcShownKey !== curKey && !personaChatCouldOpen(sel, s)) pcClosedKey = curKey;
    return pcUnmountOnly();
  }

  const board = workTerm.board;
  const sessionId = workTerm.sessionId;
  const key = `${board}/${sessionId}`;
  pcAvail = {
    key, board, sessionId, s, hub, task, persona: avail.persona, name: avail.name,
    // `restingState`, not `sessionState`: an open gate makes the latter read `waiting` and would hide a permission wait.
    merged, prompt, permission: restingState(s, stateNow()) === 'permission',
  };

  if (pcClosedKey === key) {
    if (pcShell) pcUnmountShell();
    return false;
  }
  return pcMountOrUpdate({ fromSelection: selectionChanged });
}

/* Sends the composer text through `workSendCore` (as typed input when it fits, always with Enter), clears the box on success, and
   appends an immediate optimistic pending row that stays until the server log records the prompt or 60 s pass. */
async function personaChatSend() {
  const shell = pcShell;
  const el = pcEl();
  const box = el?.querySelector('.pc-input');
  const sendBtn = el?.querySelector('[data-pc-send]');
  if (!shell || !box || !sendBtn || box.disabled || sendBtn.disabled || workSending) return;

  const text = workSendBody(box.value);
  const usedSkill = personaChatSentSkill(text, shell.skills);
  pcSkillClose();
  pcInvalidateSuggestion(shell);
  const sentAt = Math.floor(Date.now() / 1000);
  const held = pcCacheGet(shell.key);
  const afterSeq = held.loaded ? held.last : null;
  const target = { board: shell.board, sessionId: shell.sessionId, draftKey: shell.draftKey, sent: false };
  const { went, entered } = await workSendCore({ box, buttons: [sendBtn], withEnter: true, target, typed: true, stillOn: () => pcShell === shell });
  if (!went) {
    pcSyncSend();
    return;
  }
  if (target.sent && entered) {
    if (usedSkill) pcSaveSkillRecent(usedSkill);
    if (box.isConnected) box.value = '';
    const serverAt = pcClockOffsetSec !== null ? sentAt + pcClockOffsetSec : null;
    const list = pcPending.get(shell.key) || [];
    list.push({ id: ++pcPendingSeq, text, at: sentAt, afterSeq, serverAt });
    pcPending.set(shell.key, list);
  } else if (target.sent) {
    if (box.value) workSendDrafts.set(shell.draftKey, box.value);
  }
  pcSyncSend();
  if (pcShell === shell && target.sent && entered) {
    pcRenderList({ forceScroll: true });
  }
}

const personaChatSendSafely = () => personaChatSend()
  .catch(err => note('ターミナルに送る', true, `${err?.message || err}。下書きは残してあります`));

/* Wire delegated listeners once onto `#wk-term-chat` and the heading's way back to the terminal, and global visibility/ask-height observers. */
(() => {
  const root = pcEl();
  if (!root) return;

  // The switch at the right end of the session's heading. A chat that went away on its own (a poll found the session gone) has
  // already left the heading to be drawn again: a press that finds nothing to switch then only does that.
  wk('wk-term-head')?.addEventListener('click', e => {
    const b = e.target.closest('[data-pc-view]');
    if (!b) return;
    const done = b.dataset.pcView === 'chat' ? personaChatOpen() : personaChatClose();
    if (!done) pcRedrawHead();
  });

  root.addEventListener('mousedown', e => {
    if (e.target.closest?.('.pc-skills')) e.preventDefault();
  });

  root.addEventListener('click', e => {
    const skillBtn = e.target.closest('[data-pc-skill]');
    if (skillBtn && pcShell) return void pcSkillAccept(skillBtn.dataset.pcSkill);
    const mention = e.target.closest('[data-pc-mention]');
    if (mention && pcShell) {
      const mKey = mention.dataset.pcMention;
      return void (pcShell.pop === mKey ? pcPopClose('mention') : pcPopOpen(mKey));
    }
    const task = e.target.closest('[data-pc-x-task]');
    if (task && pcShell?.pop) return void pcPopOpenTask(task);
    if (e.target.closest('[data-pc-open-term]')) return void personaChatClose();
    if (e.target.closest('[data-pc-suggest]')) return void pcAcceptSuggestion();
    const sendBtn = e.target.closest('[data-pc-send]');
    if (sendBtn && !sendBtn.disabled) return void personaChatSendSafely();
    const jump = e.target.closest('[data-pc-jump]');
    if (jump && pcShell) {
      const list = root.querySelector('.pc-list');
      if (list) list.scrollTop = list.scrollHeight;
      pcShell.stickBottom = true;
      pcShell.hasNew = false;
      jump.hidden = true;
      pcRecordVisibleSeen();
      return;
    }
    const pin = e.target.closest('[data-pc-pin]');
    if (pin && pcShell?.pinKey) {
      const entry = pcCacheGet(pcShell.key).entries.find(e => e.seq === Number(pin.dataset.pcPin));
      if (entry) pcChangePin(entry, pin.getAttribute('aria-pressed') !== 'true');
      return;
    }
    const tools = e.target.closest('[data-pc-tools]');
    if (tools && pcShell) {
      const tKey = tools.dataset.pcTools;
      let set = pcOpenTools.get(pcShell.key);
      if (!set) { set = new Set(); pcOpenTools.set(pcShell.key, set); }
      if (set.has(tKey)) set.delete(tKey); else set.add(tKey);
      return void pcRenderList({ preserveScroll: true });
    }
  });

  root.addEventListener('keydown', e => {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === 'Escape' && pcShell) {
      e.preventDefault();
      e.stopPropagation();
      // Skill list closes first, then an open popover; the chat stays.
      if (pcShell.skillOpen) return void pcSkillClose({ dismiss: true });
      if (pcShell.pop) return void pcPopClose('mention');
      return void personaChatClose();
    }
    if (pcShell?.skillOpen && e.target.matches?.('.pc-input')) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        return void pcSkillMove(1);
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        return void pcSkillMove(-1);
      }
      if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) {
        const picked = pcShell.skillItems[pcShell.skillIndex];
        if (picked) {
          e.preventDefault();
          return void pcSkillAccept(picked.name);
        }
      }
    }
    if (e.key === 'Tab' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey && e.target.matches?.('.pc-input')) {
      if (pcAcceptSuggestion({ composing: e.isComposing || e.keyCode === 229 })) {
        e.preventDefault();
      }
      return;
    }
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey && e.target.matches?.('.pc-input')) {
      // Where the main pointer is coarse (such as a phone), Enter stays a newline and only the button sends.
      if (personaChatCoarsePointer()) return;
      e.preventDefault();
      // Holding Enter down must not take a skill and immediately send it (or double-send).
      if (e.repeat) return;
      if (pcShell?.skillOpen && !e.ctrlKey && !e.metaKey) {
        const picked = pcShell.skillItems[pcShell.skillIndex];
        if (picked && personaChatSkillEnterTakes({
          query: pcShell.skillQuery,
          items: pcShell.skillItems,
          activeIndex: pcShell.skillIndex,
          moved: pcShell.skillMoved,
        })) {
          return void pcSkillAccept(picked.name);
        }
      }
      // Enter in an empty box sends nothing, quietly. While sending is stopped, `personaChatSend` returns and the notice says why.
      if (!e.target.value.trim()) return;
      return void personaChatSendSafely();
    }
  });

  root.addEventListener('input', e => {
    if (!pcShell || !e.target.matches?.('.pc-input')) return;
    if (e.target.value) workSendDrafts.set(pcShell.draftKey, e.target.value);
    else workSendDrafts.delete(pcShell.draftKey);
    if (e.target.value) pcInvalidateSuggestion(pcShell);
    pcShell.skillDismissedFor = null;
    pcSkillSync({ fetch: true });
  });

  // Outside presses are seen on the whole page, and so is a release, which can land anywhere.
  document.addEventListener('pointerdown', pcPopPointerDown);
  document.addEventListener('pointerup', pcPopRelease);
  document.addEventListener('pointercancel', pcPopRelease);
  root.addEventListener('focusout', pcPopFocusOut);

  root.addEventListener('scroll', e => {
    if (!pcShell || !e.target?.matches?.('.pc-list')) return;
    // A scroll never closes the popover: it follows its mention.
    pcPopPlace();
    const atBottom = pcAtBottom(e.target);
    if (!pcShell.unreadResolved) {
      if (atBottom) pcShell.userScrolledWhileWaiting = false;
      else if (pcShell.autoTop != null && Math.abs(e.target.scrollTop - pcShell.autoTop) > 2) pcShell.userScrolledWhileWaiting = true;
    }
    pcShell.stickBottom = atBottom;
    if (atBottom) {
      pcShell.hasNew = false;
      const jump = root.querySelector('[data-pc-jump]');
      if (jump) jump.hidden = true;
    }
    pcRecordVisibleSeen();
  }, { capture: true, passive: true });

  document.addEventListener('visibilitychange', () => {
    if (!pcShell) return;
    if (document.hidden) pcStopPoll();
    else pcPollNow();
  });

  if (typeof ResizeObserver === 'function') {
    const ask = workAskEl();
    if (ask) new ResizeObserver(() => {
      if (!pcShell) return;
      pcSyncTopPad();
      pcSkillMaxHeight();
    }).observe(ask);
  }

  if (typeof matchMedia === 'function') {
    matchMedia('(pointer: coarse)').addEventListener?.('change', () => {
      if (!pcShell) return;
      if (pcShell.suggestion) pcSetSuggestion(pcShell.suggestion);
      else pcSyncComposerHint();
    });
  }
})();
