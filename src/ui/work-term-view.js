/* ── Over the middle terminal in 「いまの仕事」: the page's half (the markup is work-term.js) ─────────────────────────────────────
   Draws what slides down over the terminal's top (the questions of what is selected), the two floating buttons, and the block over a
   stopped hub; wires the heading's buttons and its ⋯ menu; and opens the dialogs behind them: 「最後のメッセージ」, 「書いて送る」,
   a hub's detail and a parent's detail. All of it is laid over the terminal and none of it takes room from it, so a question coming or going never resizes the
   terminal. Drawing never moves the focus: only a click does (a row chosen in the list hands it to the terminal, workChooseRow). Loaded after work-term-draw.js, whose `renderWorkTerm` calls it. */

/* The start check folded to its one line, by `gateKey`; kept while the page is. A form starts open. */
const workAskFolded = new Set();
/* A redraw of the questions waits while a comment box in them has the focus (checklist: no redraw while typing). */
let workAskHeld = false;
/* What the held draw was for (`workAskSubject`): a hold is dropped when the selection moved, or the old question would stay over the new terminal. */
let workAskDrawnFor = null;
const workAskSubject = () => `${panelSlug()}/${nav.task}`;
/* What was written in 「書いて送る」 and not sent, by `${board}/${session id}`; kept while the page is. A page reload does not keep it. */
const workSendDrafts = new Map();

const workAskEl = () => wk('wk-term-ask');
const workCommentFocused = () => !!document.activeElement?.matches?.('#wk-term-ask .gate-comment');

/* ── the questions ── */

/* The gates that slide down for what is selected: a task's own; a hub's (the page's own hub: another board's are not read here) or a
   session's with no task, which no task card shows. */
function workTermAskGates(task, own, hub) {
  const base = { gates: stateNow().gates || [], taskOfGate, answered: answeredGates, keyOf: gateKey };
  if (task) return workTermGatesOf({ ...base, task });
  const sessGates = hub ? (hubOther(hub) ? [] : sessGatesOf(hubSessionOf(hub)))
    : own?.kind === 'worker' && boardOfSession(own).own ? sessGatesOf(own) : [];
  return workTermGatesOf({ ...base, sessGates, hub: !!hub });
}

/* The merged session the board asks about for what is selected, as { a, board, sid }, or null: only where no gate is drawn (the worker's own
   clean-up gate is the only question then), and from the work document's entry, which holds the gates of a task on boards the page does not
   read. */
function workTermMergedAsk(sel, gates) {
  if (gates.length || !sel?.row || !sel.session) return null;
  workAskPrune(workAsk.kept, work.doc);
  const isDone = key => answeredGates.has(key);
  const e = workEntries(work.doc, isDone).find(x => x.board === sel.row.board && x.session?.id === sel.session.id);
  const a = e ? workMergedAskOf(e, { isDone, kept: workAsk.kept }) : null;
  return a ? { a, board: e.board, sid: e.session.id } : null;
}

/* The prompt waiting on a session's terminal for what is selected, as { p, board, sid, session }, or null:
   only when no gate is open on the session (gates take priority). */
function workTermPrompt(sel, gates) {
  if (gates.length || !sel?.row || !sel.session) return null;
  const isDone = key => answeredGates.has(key);
  const e = workEntries(work.doc, isDone).find(x => x.board === sel.row.board && x.session?.id === sel.session.id);
  const p = e ? workPromptOf(e, { isDone }) : (!sel.session.waiting || isDone(`${sel.session.waiting.slug}/${sel.session.waiting.id}`)) ? sel.session.prompt : null;
  return p ? { p, board: sel.row.board, sid: sel.session.id, session: sel.session } : null;
}

/* Drawn as the stage's top layer; the same markup is not drawn twice, and the slide plays only when it comes in from nothing. */
function drawWorkAsk(html) {
  const el = workAskEl();
  if (!el) return;
  if (workTermPart.ask !== undefined && workTermPart.ask !== html && workCommentFocused() && workAskDrawnFor === workAskSubject()) {
    workAskHeld = true;
    return;
  }
  workAskHeld = false;
  workAskDrawnFor = workAskSubject();
  const arriving = !workTermPart.ask && !!html;
  // A redraw replaces the button that was pressed: the focus goes back to the fold button of the same question.
  const foldKey = el.contains(document.activeElement) ? document.activeElement.closest?.('[data-wk-fold]')?.dataset.wkFold : null;
  setWorkTermPart('ask', el, html);
  if (foldKey != null && !el.contains(document.activeElement)) {
    [...el.querySelectorAll('[data-wk-fold]')].find(b => b.dataset.wkFold === foldKey)?.focus();
  }
  if (arriving) {
    el.classList.remove('slide');
    void el.offsetWidth;
    el.classList.add('slide');
  }
}

/* Why 「書いて送る」 is not possible just now, or ''. */
const workSendWhy = () => workTerm.ended != null ? 'ターミナルは切れています。「再接続」を押してください' : '';

/* The two buttons over the terminal's bottom right: only while the terminal itself is on screen (the placeholder covers it
   otherwise). 最後のメッセージ is there while the running agent has said something. With persona mode on (the selection has a
   persona) the persona floats over the terminal instead (persona-talk-view.js), and the buttons are not drawn. */
function drawWorkFabs(own, hub, sel = null) {
  const s = hub ? hubSessionOf(hub) : own;
  if (drawPersonaTalk(sel, hub, s)) return void setWorkTermPart('fabs', wk('wk-term-fabs'), '');
  const a = s?.present ? s.agentSession : null;
  const mins = a?.lastMessageAt != null && stateNow().now != null ? minutesSince(a.lastMessageAt, stateNow().now) : null;
  const html = workTerm.term && s?.present
    ? workTermFabsHtml({ hasLast: !!a?.lastMessage, lastAge: mins != null ? agoLabel(mins) : '', sendWhy: workSendWhy() }) : '';
  setWorkTermPart('fabs', wk('wk-term-fabs'), html);
}

/* Called by `renderWorkTerm` once the head and the terminal are in place. */
function renderWorkTermOverlays({ sel = null, own, task, hub, stopped = false }) {
  const gates = workTermAskGates(task, own, hub);
  const merged = workTermMergedAsk(sel, gates);
  const prompt = workTermPrompt(sel, gates);
  // Over a stopped hub the start check is one line, so the block with 「hub を起動」 under it is in reach.
  drawWorkAsk(prompt ? workPromptHtml(prompt.p, { boardSlug: prompt.board, sessionId: prompt.sid, session: prompt.session })
    : merged ? workTermMergedHtml(merged.a, { board: merged.board, sid: merged.sid, busy: workAsk.busy.has(workAskKey(merged.board, merged.sid)) })
    : workTermAskHtml(gates, {
      ctxOf: questionCtxOf, keyOf: gateKey, hub: !!hub, folded: workAskFolded, draftOf: key => questionDrafts.get(key) || '', foldAll: stopped,
    }));
  // What the placeholder says starts below what slides down over it.
  const ph = wk('wk-term-ph');
  const askBox = workAskEl().getBoundingClientRect();
  ph.style.paddingTop = !ph.hidden && askBox.height ? `${Math.ceil(askBox.bottom - ph.getBoundingClientRect().top + 12)}px` : '';
  drawWorkFabs(own, hub, sel);
  // The strip (and `workPromptOf`) let a gate hide a terminal prompt, but the chat's composer must still know the terminal is
  // asking: text and Enter sent there could pick an option. So it reads the prompt the pane shows directly, gate or not.
  const paneSess = sel?.session;
  const termPrompt = prompt || (paneSess?.prompt && paneSess.present ? { p: paneSess.prompt } : null);
  // The same for a merged-session ask, which the strip leaves to a gate.
  const chatMerged = merged || (gates.length ? workTermMergedAsk(sel, []) : null);
  drawPersonaChat({ sel, hub, s: hub ? hubSessionOf(hub) : own, task, merged: chatMerged, prompt: termPrompt });
  // Only the count is announced: the questions themselves are read where they are, and a redraw must not read the form out again.
  setWorkTermPart('askStatus', wk('wk-term-ask-status'), gates.length ? `確認待ちが ${gates.length} 件あります` : (prompt || merged?.a.ask === 'clean') ? '確認待ちが 1 件あります' : '');
}

/* A press on the merged session's line: 「ターミナルで確かめる」 puts the cursor in the terminal; the other two are the TODO's, run on the same facts. */
function workTermAskClick(b) {
  if (b.disabled) return;
  if (b.dataset.wkAskAct === 'check') {
    if (typeof personaChatClose === 'function') personaChatClose();
    if (!isCoarsePointer()) return workTerm.term?.focus();
    const ph = wk('wk-term-ph');
    const target = ph && !ph.hidden ? (ph.querySelector?.('button:not(:disabled)') || ph) : wk('wk-term-host');
    return target?.focus?.({ preventScroll: true });
  }
  b.disabled = true;
  workAskPress(b.dataset.wkAskAct, b.dataset.wkAskBoard, b.dataset.wkAskSid)
    .then(() => refreshWork(true))
    .then(() => renderWorkTerm());
}

function onWorkAskClick(e) {
  const promptKey = e.target.closest('[data-wk-prompt-key]');
  if (promptKey) {
    const { wkPromptBoard, wkPromptSession, wkPromptId, wkPromptKey: key } = promptKey.dataset;
    return workPromptPress(wkPromptBoard, wkPromptSession, wkPromptId, key)
      .then(() => renderWorkTerm());
  }
  const promptTerm = e.target.closest('[data-wk-prompt-terminal]');
  if (promptTerm) return focusWorkTerm();
  const merged = e.target.closest('[data-wk-ask-act]');
  if (merged) return workTermAskClick(merged);
  const fold = e.target.closest('[data-wk-fold]');
  if (fold) {
    const key = fold.dataset.wkFold;
    if (workAskFolded.has(key)) workAskFolded.delete(key); else workAskFolded.add(key);
    return renderWorkTerm();
  }
  const gate = e.target.closest('[data-qc-open-gate]');
  if (gate) {
    const g = questionLive(gate.dataset.qcOpenGate);
    return g ? openQuestionDialog(g, { opener: gate }) : note('開く', true, 'この質問は、もう待っていません');
  }
  const open = e.target.closest('[data-qc-open]');
  if (open) return questionOpenLayer(open.dataset.qcOpen, open);
  const b = e.target.closest('[data-qc-gate] .pick[data-choice], [data-qc-gate] [data-act], [data-qc-ide]');
  if (b && !b.disabled) questionAct(b);
}
workAskEl().addEventListener('click', e => withPanelState(() => onWorkAskClick(e)));
workAskEl().addEventListener('input', e => {
  const box = e.target.closest?.('.gate-comment');
  const key = box?.closest('[data-qc-gate]')?.dataset.qcGate;
  if (!key) return;
  if (box.value) questionDrafts.set(key, box.value); else questionDrafts.delete(key);
});
workAskEl().addEventListener('focusout', e => {
  if (!workAskHeld || !e.target.matches?.('.gate-comment')) return;
  // Focus moving to a button of the questions: drawing now would replace the button between its mousedown and its click and lose
  // the click. That click (or the next poll) redraws instead.
  if (e.relatedTarget && workAskEl().contains(e.relatedTarget)) return;
  setTimeout(() => {
    if (!workAskHeld || workCommentFocused()) return;
    workAskHeld = false;
    renderWorkTerm();
  });
});

/* ── the heading's buttons ── */

/* The session of the row selected, as the board lists it; a stopped hub with none has its record's. */
function workTermSession() {
  const sel = workSelected();
  const id = sel?.session?.id || (isSessRef(nav.task) ? sessIdOfRef(nav.task) : null);
  if (!id) return null;
  const hub = sel?.session?.kind === 'hub' ? (stateNow().hubs || []).find(x => x.id === id) : null;
  return (stateNow().sessions || []).find(x => x.id === id) || (hub ? hubSessionOf(hub) : null);
}

function onWorkTermHeadClick(e) {
  if (e.target.closest('[data-wk-back]')) return void mobileBackToList();
  const inMore = !!e.target.closest('.wk-more-menu');
  const openerOf = b => inMore ? (workMoreEl()?.querySelector('[data-wk-more]') || b) : b;
  // 「下読みを見る」 / 「下読みする」: the task's AI 下読み, as a dialog; the second asks for a read too.
  const own = e.target.closest('[data-own-read]');
  if (own) {
    if (own.disabled) return;
    if (inMore) closeWorkMore(false);
    return openOwnReadDialog(openerOf(own), { ask: own.dataset.ownRead === 'ask' });
  }
  const b = e.target.closest('[data-wk-term-act]');
  if (!b || b.disabled || b.getAttribute('aria-disabled') === 'true') return;
  const act = b.dataset.wkTermAct;
  // Keep the phone's ⋯ menu open while 「引き継いでリセット」 turns into the pill and 「取りやめる」 (and back).
  if (inMore && act !== 'hand-over' && act !== 'hand-over-cancel') closeWorkMore(false);
  const s = workTermSession();
  if (act === 'detail') {
    const task = isTaskRef(nav.task) ? taskById(nav.task) : null;
    return task ? openTaskDetail(task, openerOf(b)) : undefined;
  }
  if (act === 'parent') {
    const p = workSelectedParent(workSelected());
    return p ? openWorkParentDetail(p, openerOf(b)) : undefined;
  }
  if (!s) return;
  if (act === 'hubinfo') {
    const hub = (stateNow().hubs || []).find(h => h.id === s.id);
    return hub ? openWorkHubInfo(hub, openerOf(b)) : undefined;
  }
  if (act === 'hand-over' || act === 'hand-over-cancel') {
    const pressedFor = workHeadPressFor;
    workHeadPressFor = null;
    // Ignore a held pointer press if the selection moved to another hub before release.
    if (pressedFor != null && pressedFor !== `${panelSlug()}/${nav.task}`) return;
    // Use aria-disabled instead of disabled so the button keeps keyboard focus until it turns into the pill (and back).
    // Remove it before redrawing because setWorkTermPart skips innerHTML when a failed/no-op request leaves the HTML unchanged.
    b.setAttribute('aria-disabled', 'true');
    return Promise.resolve(runSessionAction(act === 'hand-over' ? 'hub-hand-over' : 'hub-hand-over-cancel', s))
      .finally(() => {
        b.removeAttribute('aria-disabled');
        renderWorkTerm();
      });
  }
  // The same two the session's buttons have, with the same checks.
  if (act === 'ide' && linkedWorktree(s)) return runSessionAction('ide', s);
  if (act === 'close' && s.kind === 'worker' && linkedWorktree(s)) return runSessionAction('close', s);
}
wk('wk-term-head').addEventListener('click', e => withPanelState(() => onWorkTermHeadClick(e)));
wk('wk-mid-row')?.addEventListener('click', e => {
  if (e.target.closest('[data-wk-back]')) mobileBackToList();
});

/* ── the ⋯ menu of a worker's heading ── */

const workMoreEl = () => wk('wk-term-head').querySelector('.wk-more');
const workMoreItems = () => {
  const box = workMoreEl();
  if (!box) return [];
  const sel = isNarrowViewport()
    ? '.wk-more-meta a[href], .wk-more-meta button:not(:disabled), .wk-more-acts button:not(:disabled), .wk-more-item:not(:disabled)'
    : '.wk-more-item:not(:disabled)';
  return [...box.querySelectorAll(sel)];
};

/* Open, as the repository menu is: the keyboard goes into it only when asked. */
function openWorkMore({ focus = true } = {}) {
  const box = workMoreEl();
  if (!box) return;
  box.querySelector('.wk-more-menu').hidden = false;
  box.querySelector('[data-wk-more]').setAttribute('aria-expanded', 'true');
  if (focus) {
    const items = workMoreItems();
    const firstAct = items.find(el => !el.closest('.wk-more-meta'));
    (firstAct || items[0])?.focus();
  }
}

/* Shut. `refocus` gives the keyboard back to the button. */
function closeWorkMore(refocus = false) {
  const box = workMoreEl();
  if (!box) return;
  const menu = box.querySelector('.wk-more-menu');
  const btn = box.querySelector('[data-wk-more]');
  if (!menu.hidden) {
    menu.hidden = true;
    btn.setAttribute('aria-expanded', 'false');
  }
  if (refocus) btn.focus();
}

/* A choice in the menu: the session's own action, with the same checks as the panel's buttons had. */
function workMoreAct(b) {
  const s = workTermSession();
  if (!s) return;
  const act = b.dataset.wkMoreAct;
  if (act === 'link-new' || act === 'link-existing') return openLinkDialog(s, act === 'link-new' ? 'new' : 'existing');
  if (act === 'goto-board') return s.task ? go({ board: b.dataset.board, view: workNavView(), task: s.task, pane: boardSideOn() ? 'term' : 'detail' }) : undefined;
  if (['move-agent', 'restart', 'open', 'copy', 'cleanup'].includes(act)) return runSessionAction(act, s);
}

function onWorkTermHeadMoreClick(e) {
  const toggle = e.target.closest('[data-wk-more]');
  if (toggle) {
    // A press from the keyboard (no pointer, so no click count) goes into the menu, as the arrow keys do.
    if (workMoreEl().querySelector('.wk-more-menu').hidden) openWorkMore({ focus: e.detail === 0 }); else closeWorkMore(true);
    return;
  }
  const item = e.target.closest('[data-wk-more-act]');
  if (!item || item.disabled) return;
  closeWorkMore(true);
  workMoreAct(item);
}
wk('wk-term-head').addEventListener('click', e => withPanelState(() => onWorkTermHeadMoreClick(e)));
wk('wk-term-head').addEventListener('keydown', e => {
  const box = e.target.closest?.('.wk-more');
  // Option+↑/↓ are the board's shortcuts (shortcuts.js) where they move between sessions, not the menu's; beside the board they still open it.
  if (!box || (e.altKey && boardMoveKeysOn())) return;
  const items = workMoreItems();
  const shut = box.querySelector('.wk-more-menu').hidden;
  if (e.target.matches('[data-wk-more]')) {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); openWorkMore({ focus: true }); }
    else if (e.key === 'Escape' && !shut) { e.preventDefault(); e.stopPropagation(); closeWorkMore(true); }
    return;
  }
  const at = items.indexOf(document.activeElement);
  if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeWorkMore(true); }
  else if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && items.length) {
    e.preventDefault();
    items[(at + (e.key === 'ArrowDown' ? 1 : items.length - 1) + items.length) % items.length].focus();
  } else if (e.key === 'Tab') closeWorkMore();
});
document.addEventListener('pointerdown', e => {
  if (!e.target.closest('.wk-more')) closeWorkMore();
});

/* ── the floating buttons ── */

wk('wk-term-fabs').addEventListener('click', e => {
  const b = e.target.closest('[data-wk-fab]');
  if (!b || b.disabled) return;
  if (b.dataset.wkFab === 'lastmsg') return openWorkLastMessage(b);
  if (b.dataset.wkFab === 'send') openWorkSend(b);
});

/* ── 最後のメッセージ ── */

let workLastToken = 0;

/* The agent's last message, as Markdown, in a dialog. The state carries the first part of it; when that is cut, the whole is read, and
   applied only to the dialog it was asked for, for the message it was asked about. */
function openWorkLastMessage(opener) {
  const s = workTermSession();
  const a = s?.present ? s.agentSession : null;
  if (!a?.lastMessage) return note('最後のメッセージ', true, 'このセッションはまだ何も話していません');
  const board = nav.board;
  const key = `lastmsg:${board}/${s.id}`;
  if (dialogStack.has(key)) return;
  if (dialogStack.isOpen()) dialogStack.closeAll();
  const mins = a.lastMessageAt != null && state.now != null ? minutesSince(a.lastMessageAt, state.now) : null;
  const title = wk('wk-term-head').querySelector('.wk-term-title')?.textContent || s.id;
  const cut = lastMessageCut(a.lastMessage);
  const noteHtml = text => `<div class="tp-muted lastmsg-note" role="status">${esc(text)}</div>`;
  const token = ++workLastToken;
  dialogStack.push({
    key, title: `最後のメッセージ — ${title}${mins != null ? `（${agoLabel(mins)}）` : ''}`, opener,
    body: `<div data-wk-lastmsg>${cut ? noteHtml('全文を読み込んでいます…') : ''}<div class="body">${md(a.lastMessage)}</div></div>`,
  });
  if (!cut) return;
  const fill = html => {
    // Not for another dialog, another message, or a board the page has left since.
    if (token !== workLastToken || !dialogStack.has(key) || nav.board !== board) return;
    const el = dialogStack.layerEl(key)?.querySelector('[data-wk-lastmsg]');
    if (el) el.innerHTML = html;
  };
  api(`/api/sessions/${enc(s.id)}/message`).then(data => {
    if (data?.sessionId !== a.sessionId || data.at !== a.lastMessageAt) {
      return fill(noteHtml('このあとに別のメッセージが届いたため、全文は読み込んでいません。表示しているのは、開いたときの先頭の部分です') + `<div class="body">${md(a.lastMessage)}</div>`);
    }
    const partial = data.whole === false ? noteHtml(`全文は残っていないため、先頭の ${LAST_MESSAGE_SHOWN_CHARS} 文字までを表示しています`) : '';
    fill(`${partial}<div class="body">${md(data.text || a.lastMessage)}</div>`);
  }).catch(err => {
    fill(noteHtml(`全文を読み込めませんでした: ${err.message}（先頭の ${LAST_MESSAGE_SHOWN_CHARS} 文字までを表示しています）`) + `<div class="body">${md(a.lastMessage)}</div>`);
  });
}

/* ── 書いて送る ── */

/* The box that is open: where it sends (the board and the session as they were when it opened), and whether a send went in. */
let workSendTarget = null;
let workSending = false;

function openWorkSend(opener) {
  if (!workTerm.term || !workTerm.sessionId) return note('書いて送る', true, 'ターミナルは開いていません');
  const board = workTerm.board;
  const sessionId = workTerm.sessionId;
  const draftKey = `${board}/${sessionId}`;
  const key = `send:${draftKey}`;
  if (dialogStack.has(key)) return;
  if (dialogStack.isOpen()) dialogStack.closeAll();
  const title = wk('wk-term-head').querySelector('.wk-term-title')?.textContent || sessionId;
  const { body, foot } = workSendParts({ draft: workSendDrafts.get(draftKey) || '', enter: prefs.sendEnter !== false });
  workSendTarget = { key, board, sessionId, draftKey, sent: false };
  dialogStack.push({
    key, title: `ターミナルに送る — ${title}`, body, foot: `<div class="wk-send-foot">${foot}</div>`, opener,
    onClose: layer => {
      // What is written stays for the next opening, unless it went in.
      const typed = dialogStack.layerEl(layer.key)?.querySelector('.wk-send-text')?.value;
      if (typed != null && !workSendTarget?.sent) typed ? workSendDrafts.set(draftKey, typed) : workSendDrafts.delete(draftKey);
      if (workSendTarget?.key === key) workSendTarget = null;
    },
  });
  dialogStack.layerEl(key)?.querySelector('.wk-send-text')?.focus();
}

/* Sends what is written in `box` as one paste — or, when `typed` is true and the text fits (`workTypeFits`), as typed chunks
   (`workTypeChunks`) spaced by `WORK_TYPE_GAP_MS` so the agent reads it as typed input rather than pasted material — and presses
   Enter after it when asked. It goes to the terminal `target` was made for (the board and the session as they were when the box
   was drawn), and only while that is the one in the middle and open: otherwise nothing is sent (or a partial typed send stops)
   and the draft stays. A refused or failed send keeps the draft. `buttons` are held while it goes. Says whether it went through
   (`went`: false for a refusal or a send that did not finish going in, which the person has been told) and the terminal it used,
   for the caller's own ending. `stillOn` says whether the place that sent it is still there: once it is not (the chat view was closed,
   which hands the keyboard to the terminal), the rest of a typed send and the Enter are not sent, so they do not mix with what the
   person types there. */
async function workSendCore({ box, buttons, withEnter, target, typed = false, stillOn = () => true }) {
  const text = workSendBody(box.value);
  if (!text.trim()) {
    note('ターミナルに送る', true, '送る内容が空です');
    return { went: false, entered: false };
  }
  if (workSendTooLong(text)) {
    note('ターミナルに送る', true, `長すぎるため送りませんでした（上限は ${WORK_SEND_MAX_BYTES / 1024} KiB）。下書きは残してあります`);
    return { went: false, entered: false };
  }
  const term = workTerm.term;
  if (!term || workTerm.board !== target.board || workTerm.sessionId !== target.sessionId) {
    note('ターミナルに送る', true, '開いたときのセッションのターミナルではなくなったため、送りませんでした。下書きは残してあります');
    return { went: false, entered: false };
  }
  // A connection made again in between may have lost what went before: nothing more is sent after it.
  const link = term.link();
  const held = buttons.filter(x => !x.disabled);
  held.forEach(x => { x.disabled = true; });
  // Read-only while it goes: what is typed meanwhile would be kept as a draft of text that was sent.
  box.readOnly = true;
  workSending = true;
  const asTyped = typed && workTypeFits(text);
  const actWord = asTyped ? '入力' : '貼り付け';
  // Too long to type in a reasonable time: it goes as a paste, and an `@path` in it is not attached.
  if (typed && !asTyped) note('ターミナルに送る', false, `長いため貼り付けで送ります（${WORK_TYPE_MAX_CHARS} 文字まで入力として送ります）。@ で書いたファイルは添付されません`);
  // What a typed send that stopped partway says: the chunks that went in sit on the agent's prompt, and sending the draft again would repeat them.
  const partly = '途中までしか入力できませんでした。入った分はセッションの入力欄に残っているので、消してから送り直してください。下書きは残してあります';
  let done = false;
  let entered = false;
  let typedSome = false;
  try {
    if (asTyped) {
      const chunks = workTypeChunks(text);
      for (let i = 0; i < chunks.length; i++) {
        if (i > 0) {
          await new Promise(resolve => setTimeout(resolve, WORK_TYPE_GAP_MS));
          if (workTerm.board !== target.board || workTerm.sessionId !== target.sessionId || workTerm.term !== term || term.link() !== link || !stillOn()) {
            note('ターミナルに送る', true, partly);
            return { went: false, entered: false, term };
          }
        }
        if (!term.type(chunks[i])) {
          note('ターミナルに送る', true, i === 0 ? 'ターミナルがつながっていないため、送れませんでした。下書きは残してあります' : partly);
          return i === 0 ? { went: false, entered: false } : { went: false, entered: false, term };
        }
        typedSome = true;
      }
    } else if (!term.paste(text)) {
      note('ターミナルに送る', true, 'ターミナルがつながっていないため、送れませんでした。下書きは残してあります');
      return { went: false, entered: false };
    }
    target.sent = true;
    workSendDrafts.delete(target.draftKey);
    if (withEnter) {
      await new Promise(resolve => setTimeout(resolve, WORK_SEND_ENTER_MS));
      if (workTerm.board !== target.board || workTerm.sessionId !== target.sessionId) note('ターミナルに送る', true, `${actWord}は済みましたが、表示しているセッションが変わったため、Enter は押していません`);
      else if (!stillOn()) note('ターミナルに送る', true, `${actWord}は済みましたが、送った画面が閉じられたため、Enter は押していません。必要ならターミナルで押してください`);
      else if (workTerm.term !== term || term.link() !== link) note('ターミナルに送る', true, `${actWord}は済みましたが、ターミナルがつなぎ直されたため、Enter は押していません。必要ならターミナルで押してください`);
      else if (!term.enter()) note('ターミナルに送る', true, `${actWord}は済みましたが、Enter を送れませんでした。ターミナルで押してください`);
      else entered = true;
    }
    done = true;
  } catch (err) {
    // A throw from the terminal: nothing is known to have gone in unless `sent` (or, partway through a typed send, `typedSome`) says so, and the draft stays otherwise.
    const after = target.sent ? '' : typedSome ? `。${partly}` : '。下書きは残してあります';
    note('ターミナルに送る', true, `${err?.message || err}${after}`);
    done = target.sent;
  } finally {
    workSending = false;
    box.readOnly = false;
    if (!done) held.forEach(x => { if (x.isConnected) x.disabled = false; });
  }
  return { went: done, entered, term };
}

/* The dialog's send: `workSendCore` for the box that is open, then the dialog's own ending. */
async function workSend(layerEl, withEnter) {
  const target = workSendTarget;
  if (!target || workSending) return;
  const { went, term } = await workSendCore({
    box: layerEl.querySelector('.wk-send-text'), buttons: [...layerEl.querySelectorAll('.qd-foot button')], withEnter, target,
  });
  if (!went) return;
  // Not another dialog that was opened meanwhile.
  if (dialogStack.has(target.key)) dialogStack.closeAll();
  // Only put in: the person reads it in the input box and presses Enter.
  if (!withEnter && workTerm.term === term) term.focus();
}

/* `workSend` from a listener: a failure is said, not left as an unhandled rejection. */
const workSendSafely = (layer, withEnter) => workSend(layer, withEnter)
  .catch(err => note('ターミナルに送る', true, `${err?.message || err}。下書きは残してあります`));

const workSendLayer = e => {
  const layer = e.target.closest?.('.qd-layer');
  return layer?.dataset.qdKey?.startsWith('send:') ? layer : null;
};
questionDialogEl().addEventListener('click', e => {
  const layer = workSendLayer(e);
  const b = layer && e.target.closest('[data-wk-send]');
  if (b && !b.disabled) workSendSafely(layer, b.dataset.wkSend === 'send' && layer.querySelector('[data-wk-send-enter]').checked);
});
questionDialogEl().addEventListener('keydown', e => {
  const layer = workSendLayer(e);
  // An Enter that confirms IME composition sends nothing (keyCode 229 where compositionend came first).
  if (!layer || !e.target.matches('.wk-send-text') || !(e.metaKey || e.ctrlKey) || e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  workSendSafely(layer, layer.querySelector('[data-wk-send-enter]').checked);
});
questionDialogEl().addEventListener('input', e => {
  const layer = workSendLayer(e);
  if (!layer || !e.target.matches('.wk-send-text') || !workSendTarget || workSendTarget.sent) return;
  if (e.target.value) workSendDrafts.set(workSendTarget.draftKey, e.target.value); else workSendDrafts.delete(workSendTarget.draftKey);
});
questionDialogEl().addEventListener('change', e => {
  if (!workSendLayer(e) || !e.target.matches('[data-wk-send-enter]')) return;
  prefs.sendEnter = e.target.checked;
  savePrefs();
});

/* ── a hub's detail ── */

/* The hub's panel, which the work view does not have a column for: the same detail, in a dialog. */
/* The banner that names the gate a hub is waiting on and opens it, when that gate is not one of the lines over the terminal (it has a
   task card, or is on another board): the panel's own rule (`sessJudgeOf`). */
function workHubWaitingHtml(h, s) {
  const open = workTermAskGates(null, null, h);
  return s.waiting && !open.some(g => g.id === s.waiting.id) ? sessGateHtml(s) : '';
}

const workHubInfoHtml = (h, s) => {
  // The dialog shows the last message whole, in a box of its own; a no-op unless the message is cut.
  ensureLastMessage(s);
  return personaAssigneeHtml(h.persona, {
    nwo: boards.find(b => b.slug === nav.board)?.nwo || state.repo || '', token: TOKEN, open: personaOpenKeys.has(`hubinfo:${nav.board}/${h.id}`),
    character: personaCharacterOf(h.persona, state.personaCharacters),
  })
    + workHubWaitingHtml(h, s) + (h.titleState ? `<div class="hub-title-tools">${hubTitleMarkHtml(h)}${hubTitleReadButtonHtml(h, hubPanelWakeBase(h))}${hubTitleWhyHtml(h)}</div>` : '')
    // The button that expands a card is the panel's own; the dialog shows the whole text instead, so nothing answers it.
    + hubDetailHtml(h, s, { expanded: true }).replace(/<button[^>]*data-expand-open[\s\S]*?<\/button>/g, '');
};

/* The hub dialog that is open: { key, board, id, html (as drawn), gone }. */
let workHubInfo = null;

function openWorkHubInfo(hub, opener) {
  const key = `hubinfo:${nav.board}/${hub.id}`;
  if (dialogStack.has(key)) return;
  if (dialogStack.isOpen()) dialogStack.closeAll();
  forgetLastMessage();
  const html = workHubInfoHtml(hub, hubSessionOf(hub));
  workHubInfo = { key, board: nav.board, id: hub.id, html, gone: false };
  dialogStack.push({
    key, title: `hub の詳細 — ${hubLabel(hub)}`, body: html, opener,
    onClose: layer => { personaOpenKeys.delete(layer.key); if (workHubInfo?.key === layer.key) workHubInfo = null; },
  });
  personaMoreWire(dialogStack.layerEl(key));
}

/* The dialog follows the page's state: its body is drawn again only when its markup changed and the focus is not in it, keeping where
   it was scrolled to and which sections were open. A hub the board no longer lists leaves it as it was, with a notice. */
function workTermDialogsFollow() {
  workParentDetailFollow();
  const info = workHubInfo;
  if (!info || !dialogStack.isOpen() || info.gone || nav.board !== info.board) return;
  const layer = dialogStack.layerEl(info.key);
  if (!layer) return;
  const hub = (state.hubs || []).find(h => h.id === info.id);
  if (!hub) {
    if (state.now == null) return;
    info.gone = true;
    layer.querySelectorAll('.qd-body button:not([data-persona-more])').forEach(x => { x.disabled = true; });
    layer.querySelector('.qd-head')?.insertAdjacentHTML('afterend', '<p class="qd-gone" role="status">この hub は一覧にありません</p>');
    return;
  }
  const html = workHubInfoHtml(hub, hubSessionOf(hub));
  const body = layer.querySelector('.qd-body');
  // Also when nothing is drawn: a dialog that was under another layer measures its text only now that it is shown.
  if (!layer.hidden) personaMoreWire(body);
  if (html === info.html || (document.activeElement !== body && body.contains(document.activeElement))) return;
  const top = body.scrollTop;
  const open = [...body.querySelectorAll('details')].map(d => d.open);
  const msgTops = lastMessageScrolls(body);
  body.innerHTML = html;
  restoreLastMessageScrolls(body, msgTops);
  body.scrollTop = top;
  body.querySelectorAll('details').forEach((d, i) => { if (open[i] != null) d.open = open[i]; });
  personaMoreWire(body);
  info.html = html;
}

/* A click in the hub dialog is the hub panel's click: the panel's own handler, for the hub the dialog was opened on. A dialog opened by
   an action is left first, for a dialog does not open over another one. */
const WORK_HUB_OPENS_DIALOG = ['stop', 'close', 'reset', 'restart', 'add-session', 'add-parent-hub'];
questionDialogEl().addEventListener('click', e => {
  const layer = e.target.closest?.('.qd-layer');
  if (!layer?.dataset.qdKey?.startsWith('hubinfo:') || !workHubInfo) return;
  // The 担当者 block's own button is answered in task-detail-view.js, not by the hub panel.
  if (e.target.closest('[data-persona-more]')) return;
  const info = workHubInfo;
  if (info.board !== nav.board) return note('hub の詳細', true, '別のボードに移ったため、ここからは操作できません');
  const hub = (state.hubs || []).find(h => h.id === info.id);
  if (!hub) return note('hub の詳細', true, 'この hub は一覧にありません');
  const b = e.target.closest('[data-tp-hub]');
  const act = b && !b.disabled ? b.dataset.tpHub : '';
  // The gate's own place is in the page behind the dialog.
  if (e.target.closest('[data-tp-sess-gate]')) dialogStack.closeAll();
  else if (WORK_HUB_OPENS_DIALOG.includes(act)) dialogStack.closeAll();
  // The same start as the stopped block's, with the same state while it is asked for; that state is shown in the middle, not here.
  else if (act === 'start') { dialogStack.closeAll(); return workStartHub(hub); }
  const idle = e.target.closest('[data-tp-worktree]');
  if (idle) {
    dialogStack.closeAll();
    return openIdleWorktree(idle.dataset.tpWorktree);
  }
  const queued = e.target.closest('[data-tp-task]');
  if (queued) {
    dialogStack.closeAll();
    return go({ board: nav.board, view: workNavView(), task: queued.dataset.tpTask, pane: boardSideOn() ? 'term' : 'detail' });
  }
  hubPanelClick(e, hub);
});

/* ── a parent's detail ── */

/* The parent dialog that is open: { key, board, parentKey, parent (as last drawn), head, body (as drawn), gone }. */
let workParentInfo = null;

function openWorkParentDetail(p, opener) {
  const key = `parent:${nav.board}/${p.key}`;
  if (dialogStack.has(key)) return;
  if (dialogStack.isOpen()) dialogStack.closeAll();
  const { head, body } = parentDetailParts(p);
  workParentInfo = { key, board: nav.board, parentKey: p.key, parent: p, head, body, gone: false };
  dialogStack.push({
    key, cls: 'td-layer', head, body, opener,
    onClose: layer => { tocPinned.delete(layer.key); personaOpenKeys.delete(layer.key); if (workParentInfo?.key === layer.key) workParentInfo = null; },
  });
  tocWire(dialogStack.layerEl(key));
  personaMoreWire(dialogStack.layerEl(key));
}

/* The same follow as the hub dialog's: drawn again only when its markup changed (task-detail-view.js keeps the place, the open sections
   and the current entry). A parent the work document no longer lists is marked once and left as it was. */
function workParentDetailFollow() {
  const info = workParentInfo;
  if (!info || !dialogStack.isOpen() || info.gone || nav.board !== info.board) return;
  const layer = dialogStack.layerEl(info.key);
  if (!layer) return;
  const p = workParentOf(info.parentKey);
  if (!p) {
    // A document not read yet lists nothing: not the parent being gone.
    if (!work.doc) return;
    info.gone = true;
    layer.querySelectorAll('.qd-body button:not([data-persona-more])').forEach(x => { x.disabled = true; });
    layer.querySelector('.qd-head')?.insertAdjacentHTML('afterend', '<p class="qd-gone" role="status">この親タスクは、いまの一覧にありません（最後に表示した内容です）</p>');
    return;
  }
  info.parent = p;
  // Under another layer the dialog has no box: it is drawn when it is on top again, at the next render.
  if (layer.hidden) return;
  tocRedraw(layer, info, parentDetailParts(p));
}

questionDialogEl().addEventListener('click', e => {
  const layer = e.target.closest?.('.qd-layer');
  const b = layer?.dataset.qdKey?.startsWith('parent:') ? e.target.closest('[data-pd-act]') : null;
  const info = workParentInfo;
  if (!b || b.disabled || !info || layer.dataset.qdKey !== info.key) return;
  if (info.board !== nav.board) return note('親タスクの詳細', true, '別のボードに移ったため、ここからは操作できません');
  const p = workParentOf(info.parentKey) || info.parent;
  if (b.dataset.pdAct === 'next') return nudgeHub(`/b/${p.hub}`);
  if (b.dataset.pdAct === 'add-child') {
    dialogStack.closeAll();
    openChildForm(p.url, p.hub);
  }
});

/* ── a stopped hub ── */

/* The hubs whose start was asked for from here and has not answered, by `${board}/${hub id}`. The start request answers once the hub is up,
   so until then the hub is coming up, not stopped: its block says so and has no button to press twice. Page-local: the markers a
   reset sets (`hubStartingNow`) are shared by every repository hub. */
const workHubStarting = new Set();
const workHubStartKey = hub => `${nav.board}/${hub.id}`;
const workHubStartPending = hub => !!hub && workHubStarting.has(workHubStartKey(hub));

/* 「hub を起動」 from the stopped block or the hub's dialog. A failure is said by the action itself, and the block comes back. */
async function workStartHub(hub) {
  const key = workHubStartKey(hub);
  if (workHubStarting.has(key)) return;
  // A new terminal is mounted once its window exists (syncTermSlot).
  workTerm.reconnect = true;
  workHubStarting.add(key);
  renderWorkTerm();
  try {
    await runSessionAction('hub-start', hubSessionOf(hub));
  } finally {
    workHubStarting.delete(key);
    renderWorkTerm();
  }
}

/* The block over a stopped hub's terminal (`workStoppedHubShown` says when). */
function workHubStoppedBlock(hub) {
  const s = hubSessionOf(hub);
  return workHubStoppedHtml({ since: sinceLabel(hubRowOf(hub)?.hubLastAlive), unread: hub.unseen || 0, act: hubActionOf(s) });
}
