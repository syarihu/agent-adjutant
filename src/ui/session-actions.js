/* ── Actions on a session ── */
const sessBusy = new Set(); // in-flight requests: a second press is ignored and buttons dim
const enc = encodeURIComponent;

/* One row in the flow of the page, above whichever view is on: never laid over the panel's terminal. */
/* A warning from the board about the checkpoint a start used is shown as an error-styled notice, after the start's own, and logged as one. */
function warnCheckpoint(label, data) {
  const warning = checkpointWarningOf(data);
  if (!warning) return;
  note(`${label} → ${warning}`, true);
  showSessNotice(warning, true);
}

function showSessNotice(text, isError = false) {
  const el = sessEl('sess-notice');
  el.hidden = !text;
  el.className = 'sess-notice' + (isError ? ' err' : '');
  el.setAttribute('role', isError ? 'alert' : 'status');
  el.innerHTML = text
    ? `<span class="sess-notice-text">${esc(text)}</span><button type="button" class="btn-m3-text" data-sess-dismiss>閉じる</button>` : '';
}

async function sessAct(key, label, fn) {
  if (sessBusy.has(key)) return;
  sessBusy.add(key);
  renderTaskPanel();
  try {
    await fn();
  } catch (e) {
    note(`${label} → ${e.message}`, true);
    showSessNotice(`${label}: ${e.message}`, true);
  } finally {
    sessBusy.delete(key);
    renderTaskPanel();
  }
}

/* Why the board cannot start `h` (and so cannot reset it), or '' when it can. */
const hubStartWhy = h => h.parent && !h.key ? 'キーが分からないため起動できません。adj hub --hub <キー> で起動してください'
  : !state.hubStart?.available ? 'ボードからの起動は terminal.preset が "tmux" のときだけ使えます' : '';

/* Why a fresh start of `h` would be refused for what is chosen for its repository, or ''. A start that reopens the last conversation
   is not refused; a reset (`fresh`) never reopens one. On the page that merges the boards, a hub carries its own board's answer. */
function hubStartRefusal(h, fresh = false) {
  const start = h?._hubStart || stateNow().hubStart;
  if (!start?.refusal || (!fresh && start.resumes?.includes(h?.id))) return '';
  return start.refusal;
}
const hubRunWhy = (h, fresh = false) => hubStartWhy(h) || hubStartRefusal(h, fresh);
/* The same for a worker the hub `h` would be asked to start. */
const sessionStartRefusal = h => (h?._sessionStart || stateNow().sessionStart)?.refusal || '';

/* What the board can do about a hub, by the same rule as its row in the hub list: a parent-task
   hub that no checkout reports to any more is closed, whether or not it runs. */
function hubActionOf(s) {
  const h = (state.hubs || []).find(x => x.id === s.id);
  if (!h) return null;
  const present = !!(s.present ?? h.state?.present);
  // A reset started from the rail leaves these two doing nothing until it is over.
  const resetting = !!hubTurnover(h);
  const starting = hubStartingNow(h);
  if (h.parent && !h.children) return { act: 'hub-close', icon: 'close', label: 'hub を閉じる', disabled: starting, title: hubTurnover(h) || (starting ? 'hub を起動しています' : 'この hub を止めて一覧から外します。タスク・gate・受信箱の記録は残ります') };
  if (present) return { act: 'hub-stop', icon: 'stop', label: 'hub を止める', disabled: resetting, title: hubTurnover(h) || 'hub が動いている tmux のペインを閉じます' };
  const why = hubRunWhy(h) || hubWaitWhy(h);
  return { act: 'hub-start', icon: 'play_arrow', label: 'hub を起動', title: why || 'tmux の新しいウィンドウで adj hub を実行します', disabled: !!why };
}

const canResume = s => s.kind === 'worker' && !s.present && !!s.conversation && state.sessionResume?.terminalAvailable !== false && (s.resumeRunnerMatches ?? !!state.sessionResume?.available) && !restartingNow(s);

/* A restart on this page is under way for `s`: from the request until the new process shows. */
const restartKey = s => `${boardOfSession(s).slug}/${s.id}`;
function restartingNow(s) {
  if (s.kind === 'hub') {
    const h = (state.hubs || []).find(x => x.id === s.id);
    return !!h && hubRestartPending(h);
  }
  return restartPending(sessRestarting.get(restartKey(s)), s);
}

/* Why `s` cannot be restarted from the board, or '' when it can: the first of these that
   holds, as 再開's. Only a running hub or worker is offered it, so the page asks `canRestart`
   first. */
function restartWhy(s) {
  if (restartingNow(s)) return '再起動しています';
  if (s.kind === 'hub') {
    if (!s.conversation) return 'hubRunner に --session-id {sessionId} を指定して起動してください';
    const h = (state.hubs || []).find(x => x.id === s.id);
    if (h && (hubResetting.has(h.id) || handOverTurning(h))) return hubTurnover(h);
    // The hub's own answer, by what its saved session was started as, where it is not the board's.
    const resume = s.hubResume || state.hubResume;
    if (!resume?.available) return resume?.reason || 'ボードからは再起動できません';
    return h ? hubStartWhy(h) : '';
  }
  if (state.sessionResume?.terminalAvailable === false) return state.sessionResume.reason || 'terminal.preset に tmux を設定してください';
  if (s.resumeRunnerMatches === true) return '';
  if (s.resumeRunnerMatches === false) return `agentResumeRunner に ${s.agent} の会話を {sessionId} で再開するコマンドを設定してください`;
  if (!s.conversation && s.agentSession?.sessionId) return '会話のエージェントを確認できません。フックの設定を確認してください';
  if (!s.conversation) return '会話 ID がありません。フックを有効にするか、対応する agentRunner に {sessionId} を指定して起動してください';
  if (!state.sessionResume?.available) return state.sessionResume?.reason || 'ボードからは再起動できません';
  return '';
}
const canRestart = s => (s.kind === 'hub' || (s.kind === 'worker' && !!s.worktree)) && !!(s.present || restartingNow(s));
const linkedWorktree = s => s.kind === 'worker' && !!s.worktree && s.worktree !== state.main;

/* The hub reset as a button entry, shared by the actions menu and the bar above a hub's terminal so
   both carry the same label, tooltip and disabled reason. */
function hubResetButton(s) {
  const h = s.kind === 'hub' && (state.hubs || []).find(x => x.id === s.id);
  if (!h) return null;
  const why = hubRunWhy(h, true) || hubWaitWhy(h);
  return { act: 'hub-reset', icon: 'fiber_new', label: 'hub をリセット…', title: why || 'hub をリセット：新しい会話で hub を起動し直します（adj hub --new）', disabled: !!why };
}

/* ── 「引き継いでリセット」 ──
   The board asks the hub for a hub note, waits until it has written it and ended its turn, stops it and starts it on a new
   conversation that reads the note. What the page is told of it is the hub's `handOver`. */
const HAND_OVER_LABEL = '引き継いでリセット';
const HAND_OVER_TITLE = 'hub が引き継ぎメモを書いてから、新しい会話で起動し直します';
const handOverBusyKey = h => `hub-hand-over-${h.slug}-${h.id}`;

/* Why it cannot be asked of `h`, or ''. What a reset is refused for is said in the page's words; the server's other reasons are
   shown as they are. */
function hubHandOverWhy(h) {
  const why = hubTurnover(h) || (h.handOver.pending ? '引き継ぎを待っています' : '') || hubRunWhy(h, true) || hubWaitWhy(h);
  if (why || h.handOver.canRequest) return why;
  return h.state?.present === false ? 'hub が止まっています' : h.handOver.why || 'この hub には頼めません';
}

/* The button entry of the hub `h`, or null for one the board says nothing of. */
function hubHandOverButtonOf(h) {
  if (!h?.handOver) return null;
  const why = hubHandOverWhy(h);
  return { act: 'hub-hand-over', icon: 'move_up', label: HAND_OVER_LABEL, title: why || HAND_OVER_TITLE, disabled: !!why || sessBusy.has(handOverBusyKey(h)) };
}

/* The hub's 「引き継いでリセット」 button when its context is at CONTEXT_WARN_PERCENT or more and no request is waiting, or null.
   `onlyReady` drops a disabled button (the heading and the row tooltip only suggest what can be run now).
   `keepBusy` keeps an otherwise-ready button while its request is in flight so a poll does not make it vanish before turning into the pill.
   `hubOnly` checks readiness from the hub's own record instead of the selected board's global `state.hubStart` (used by list tooltips when no board is selected). */
function hubHandOverSuggestOf(h, s, { onlyReady = false, keepBusy = false, hubOnly = false } = {}) {
  const percent = s?.present ? s.agentSession?.contextPercent : null;
  if (percent == null || !(percent >= CONTEXT_WARN_PERCENT) || h?.handOver?.pending) return null;
  if (hubOnly) {
    return h?.handOver?.canRequest && !hubTurnover(h) && !sessBusy.has(handOverBusyKey(h)) ? h.handOver : null;
  }
  const button = hubHandOverButtonOf(h);
  if (!button) return null;
  if (onlyReady && button.disabled && !(keepBusy && !hubHandOverWhy(h))) return null;
  return button;
}

/* The same for a hub's session, shared by the actions menu and the bar above its terminal. */
function hubHandOverButton(s) {
  return hubHandOverButtonOf(s.kind === 'hub' && (state.hubs || []).find(x => x.id === s.id));
}

/* The pill of a request that is waiting, with what it waits for, or ''. */
function hubHandOverPillHtml(h) {
  const ho = h?.handOver;
  if (!ho?.pending) return '';
  const title = ho.stopping ? 'hub を止めて、新しい会話で起動し直しています'
    : ho.written ? '引き継ぎメモは書き終わりました。hub のターンが終わると、新しい会話で起動し直します'
    : 'hub が引き継ぎメモを書くのを待っています。30 分たつと取りやめます';
  const held = ho.wakeNote && !ho.written ? `\nhub を起こせていません: ${ho.wakeNote}` : '';
  // A request to move to another agent is the same wait, named for the agent.
  const said = ho.nextAgent ? (ho.written ? `まもなく ${ho.nextAgent} に引き継ぎ` : `${ho.nextAgent} に引き継ぎ待ち`)
    : ho.written ? 'まもなくリセット' : '引き継ぎ待ち';
  return `<span class="m3-pill pill-warn" title="${esc((ho.nextAgent ? title.replace('新しい会話で', `${ho.nextAgent} の新しい会話で`) : title) + held)}">${esc(said)}</span>`;
}

/* 「取りやめる」 while the request is waiting; none once the hub is being stopped. */
function hubHandOverCancelOf(h) {
  if (!h?.handOver?.pending || h.handOver.stopping) return null;
  const agent = h.handOver.nextAgent;
  const title = agent ? `${agent} への引き継ぎを取りやめます。hub は止めません` : '引き継いでリセットを取りやめます。hub は止めません';
  return { act: 'hub-hand-over-cancel', icon: 'close', label: '取りやめる', title, disabled: sessBusy.has(handOverBusyKey(h)) };
}

/* `base` is the route of the hub's own board. */
async function postHandOver(h, base, path, label, said) {
  return sessAct(handOverBusyKey(h), label, async () => {
    const data = await boardApi(base, `/api/hubs/${enc(h.id)}/${path}`, { method: 'POST', body: '{}' });
    const text = said(data);
    note(`${label} (${h.name})`, false, text);
    showSessNotice(text);
    await refresh();
    refreshWork(true);
  });
}
const hubHandOver = (h, base) => postHandOver(h, base, 'hand-over', HAND_OVER_LABEL, data =>
  'hub に引き継ぎメモを頼みました。書き終わると新しい会話で起動し直します' + (data.woken === false && data.why ? `（hub を起こせていません: ${data.why}）` : ''));
const hubHandOverCancel = (h, base) => {
  const what = h.handOver?.nextAgent ? '引き継ぎ' : '引き継いでリセット';
  return postHandOver(h, base, 'hand-over-cancel', `${what}を取りやめ`, () => `${what}を取りやめました`);
};

/* What `runSessionAction` does with the two, for the hub of the session. */
function runHandOverAction(act, s) {
  const h = (state.hubs || []).find(x => x.id === s.id);
  if (!h) return;
  return (act === 'hub-hand-over' ? hubHandOver : hubHandOverCancel)(h, hubBaseOf(h));
}

function sessionButtons(s) {
  const bar = [];
  const menu = [];
  if (canResume(s)) bar.push({ act: 'resume', icon: 'restart_alt', label: '再開', title: '保存された会話を tmux の新しいウィンドウで再開します' });
  if (canStartFromCheckpoint(s) && !restartingNow(s)) bar.push({ act: 'checkpoint-start', icon: 'history', label: 'チェックポイントから再開', title: '書き残された状態から、新しい会話を tmux の新しいウィンドウで始めます（保存された会話は開き直しません）' });
  if (checkpointPending(s)) bar.push({ act: 'checkpoint-wait', icon: 'hourglass_top', label: checkpointWaitLabel(s), title: checkpointWaitTitle(s), disabled: true });
  if (canMoveSession(s)) {
    const held = restartingNow(s) || sessBusy.has(checkpointBusyKey('move-agent', s));
    bar.push({ act: 'move-agent', icon: 'swap_horiz', label: '別のエージェントに引き継ぐ…', title: restartingNow(s) ? '再起動しています' : 'このタスクを、別のエージェントの新しい会話で続けます', disabled: held });
  }
  if (canRestart(s)) {
    const why = restartWhy(s);
    bar.push({ act: 'restart', icon: 'autorenew', label: 'セッションを再起動…', title: why || '今の会話のまま、止めて起動し直します。新しい Claude Code に切り替えたいときなどに使います', disabled: !!why });
  }
  if (s.kind === 'worker' && s.present && linkedWorktree(s)) bar.push({ act: 'close', icon: 'tab_close', label: 'セッションを閉じる', title: restartingNow(s) ? '再起動しています' : 'worker のタブを閉じます（worktree は残ります）', disabled: restartingNow(s) });
  if (s.kind === 'hub') {
    const hub = hubActionOf(s);
    if (hub) bar.push(hub);
    const reset = hubResetButton(s);
    if (reset) menu.push(reset);
    const handOver = hubHandOverButton(s);
    if (handOver) menu.push(handOver);
    const move = hubMoveButton(s);
    if (move) menu.push(move);
  }
  if (boardTerminalReady(s)) {
    const open = state.sessionOpen;
    bar.push(open?.available
      ? { act: 'open', icon: 'open_in_new', label: '端末で開く', title: `${open.terminal} で開く` }
      : { act: 'open', icon: 'open_in_new', label: '端末で開く', title: 'この端末からは開けません（terminal.attach が未設定で、iTerm2 も見つかりません）', disabled: true });
  }
  if (linkedWorktree(s)) menu.push({ act: 'ide', icon: 'code', label: 'IDE で開く' });
  if (s.worktree) menu.push({ act: 'copy', icon: 'content_copy', label: 'パスをコピー' });
  if (linkedWorktree(s)) menu.push({ act: 'cleanup', icon: 'delete_sweep', label: '片付ける…', title: restartingNow(s) ? '再起動しています' : '', disabled: restartingNow(s) });
  return { bar, menu };
}

const actionButtonHtml = (b, { busy = false } = {}) =>
  `<button type="button" class="btn-m3-tonal sess-act" data-sess-act="${b.act}"${b.title ? ` title="${esc(b.title)}"` : ''}${b.disabled || busy ? ' disabled' : ''}>` +
  `<span class="material-symbols-outlined" aria-hidden="true">${b.icon}</span><span>${esc(b.label)}</span></button>`;

function runSessionAction(act, s) {
  const key = sessionKey(s);
  const id = enc(s.id);
  switch (act) {
    case 'open':
      return sessAct('open', `端末で開く (${key})`, async () => {
        const data = await api(`/api/sessions/${id}/open`, { method: 'POST', body: '{}' });
        note(`端末で開く (${key})`, false, data.description);
        showSessNotice(data.description || '端末で開きました');
      });
    case 'close':
      if (restartingNow(s)) return note('再起動しています。終わってから操作してください', true);
      return worktreeAct('close', s.worktree);
    case 'resume':
      return sessAct('resume', `セッションを再開 (${key})`, async () => {
        const data = await api(`/api/sessions/${id}/resume`, { method: 'POST', body: '{}' });
        note(`セッションを再開 (${key})`, false, data.description);
        showSessNotice('再開しました' + (data.hubRunning === false ? '。hub は止まっています' : ''));
        warnCheckpoint(`セッションを再開 (${key})`, data);
        await refresh();
      });
    case 'checkpoint-start':
      return sessAct(checkpointBusyKey('checkpoint-start', s), `チェックポイントから再開 (${key})`, async () => {
        const data = await api(`/api/sessions/${id}/start-from-checkpoint`, { method: 'POST', body: '{}' });
        note(`チェックポイントから再開 (${key})`, false, data.description);
        showSessNotice('チェックポイントから新しい会話を始めました' + (data.hubRunning === false ? '。hub は止まっています' : ''));
        warnCheckpoint(`チェックポイントから再開 (${key})`, data);
        await refresh();
      });
    case 'hub-start':
      if ((state.hubs || []).some(x => x.id === s.id && hubStartingNow(x))) return showSessNotice('hub を起動しています');
      return sessAct('hub-start', `hub を起動 (${key})`, async () => {
        const data = await api(`/api/hubs/${id}/start`, { method: 'POST', body: '{}' });
        const text = data.alreadyRunning ? 'hub はすでに動いています' : 'hub を tmux で起動しました';
        note(`hub を起動 (${key})`, false, text);
        showSessNotice(text);
        await refresh();
      });
    case 'restart':
      return s.kind === 'hub' ? openHubStopDialog(s.id, 'restart') : openRestartDialog(s);
    case 'move-agent':
      if (restartingNow(s)) return note('再起動しています。終わってから操作してください', true);
      return openMoveAgentDialog(s);
    case 'hub-reset':
      return openHubStopDialog(s.id, 'reset');
    case 'hub-hand-over':
    case 'hub-hand-over-cancel':
      return runHandOverAction(act, s);
    case 'hub-move-agent':
      return openHubMoveDialog((state.hubs || []).find(x => x.id === s.id));
    case 'hub-stop':
    case 'hub-close':
      return openHubStopDialog(s.id, act === 'hub-stop' ? 'stop' : 'close');
    case 'ide':
      return worktreeAct('ide', s.worktree);
    case 'copy':
      // Without a secure context there is no clipboard object, and the call throws.
      return Promise.resolve().then(() => navigator.clipboard.writeText(s.worktree))
        .then(() => showSessNotice('パスをコピーしました'))
        .catch(e => {
          note(`パスをコピー (${sessionKey(s)}) → ${e.message}`, true);
          showSessNotice(`パスをコピーできませんでした: ${e.message}`, true);
        });
    case 'cleanup':
      if (restartingNow(s)) return note('再起動しています。終わってから操作してください', true);
      return openCleanupDialog(s);
  }
}

/* 「状態を保存して閉じる」: the worker is asked to write its state; the tab is closed by the board once it has ended its turn. */
function requestCheckpointClose(s) {
  const key = sessionKey(s);
  return sessAct(checkpointBusyKey('checkpoint-close', s), `状態を保存して閉じる (${key})`, async () => {
    const data = await api(`/api/sessions/${enc(s.id)}/checkpoint-close`, { method: 'POST', body: '{}' });
    note(`状態を保存して閉じる (${key})`, false, data.description);
    showSessNotice('worker に状態の保存を頼みました。書き終わってターンが終わると、タブを閉じます');
    await refresh();
  });
}

/* ── Restarting a running session on its conversation ── */
/* What a restart would cut off, as sentences for the dialog. Unread inbox items are not here:
   the new hub reads them again, so they are information, not a loss. */
function restartWarnings(s, after = '再起動後') {
  const out = [];
  if (s.waiting) {
    out.push(`確認待ち（${kindOf(s.waiting.kind)[0]}${s.waiting.title ? `: ${s.waiting.title}` : ''}）があります。gate は残り${after}も答えられますが、待っている途中の処理は中断されます。`);
  }
  if (s.present && restingState(s) === 'unknown') {
    out.push(`状態が分からないため、作業の途中かもしれません${s.phase ? `（フェーズ: ${s.phase}）` : ''}。実行中のコマンドや書きかけの返答は中断されます。`);
  } else if (s.present && sessionActivity(s) === 'working') {
    out.push(`直近 1 分以内に出力があり、作業の途中かもしれません${s.phase ? `（フェーズ: ${s.phase}）` : ''}。実行中のコマンドや書きかけの返答は中断されます。`);
  }
  return out;
}

function fillWarnings(id, items) {
  const el = document.getElementById(id);
  el.hidden = !items.length;
  el.innerHTML = items.map(t => `<li class="warn">${esc(t)}</li>`).join('');
}

let restartTarget = null;
function openRestartDialog(s) {
  const why = restartWhy(s);
  if (why) return note(`セッションを再起動できません: ${why}`, true);
  restartTarget = s;
  const name = baseName(s.worktree) || s.id;
  sessEl('sess-restart-lead').textContent = `${name} の worker を閉じて、同じ worktree で同じ会話を再開します（開き直す tmux のウィンドウでは adj worker --resume --worktree ${s.worktree} が動きます）。`;
  fillWarnings('sess-restart-warnings', restartWarnings(s));
  sessEl('sess-restart-note').textContent = 'worktree・outbox・gate の記録は残り、再開した worker は outbox を確認して続きから進めます。';
  const dialog = sessEl('sess-restart-dialog');
  dialog.returnValue = '';
  dialog.showModal();
}
sessEl('sess-restart-dialog').addEventListener('close', e => {
  const s = restartTarget;
  restartTarget = null;
  if (e.target.returnValue === 'restart' && s) sessRestart(s);
});

/* Close the worker and open it again on the same conversation. The session counts as
   restarting from the request until a process other than the old one shows (`restartPending`),
   and for no longer than RESTART_MS; the buttons that would act on the old one stay held. */
async function sessRestart(s) {
  const key = sessionKey(s);
  const label = `セッションを再起動 (${key})`;
  const mark = restartKey(s);
  if (restartingNow(s)) return note('再起動しています。終わってから操作してください', true);
  return sessAct(`restart-${mark}`, label, async () => {
    // The pid of what runs now, not of the session as it was when the dialog opened: the
    // worker may have been restarted by hand in between, and the old pid would read as new.
    const current = (state.sessions || []).find(x => x.id === s.id && x.kind === s.kind) || s;
    const was = { pid: current.pid ?? null };
    sessRestarting.set(mark, { ...was, at: Date.now() });
    renderTaskPanel();
    showSessNotice('セッションを再起動しています…');
    try {
      const data = await api(`/api/sessions/${enc(s.id)}/restart`, { method: 'POST', body: '{}' });
      sessRestarting.set(mark, { ...was, at: Date.now() });
      note(label, false, data.description);
      showSessNotice('再起動しました' + (data.hubRunning === false ? '。hub は止まっています' : ''));
      warnCheckpoint(label, data);
      if (panelTerm.sessionId === s.id) panelTerm.reconnect = true;
      await refresh();
    } catch (e) {
      sessRestarting.delete(mark);
      showSessNotice(`セッションを再起動できませんでした: ${e.message}`, true);
      note(`${label} → ${e.message}`, true);
      // The window may have been closed before the start failed.
      await refresh();
    } finally {
      renderTaskPanel();
    }
  });
}

/* ── Moving a task to another agent ── */
let moveTarget = null;
/* By session: the agent picked in a request that failed, offered again when the dialog is reopened on it. */
const moveAgentKept = new Map();
/* By session: the worker a move after a save was asked of, so the terminals connect to the one that follows it. */
const deferredMoves = new Map();

/* Looked at whenever a terminal is synced. A worker with another pid or start is the new one: the slots on that session
   reconnect. A request seen pending and then gone with the same worker still running was withdrawn. */
function followDeferredMoves() {
  for (const [key, asked] of deferredMoves) {
    const s = (stateNow().sessions || []).find(x => x.kind === 'worker' && restartKey(x) === key);
    if (!s || !s.present) continue;
    if (s.pid !== asked.pid || s.startedAt !== asked.startedAt) {
      for (const slot of [panelTerm, workTerm]) if (slot.sessionId === s.id) slot.reconnect = true;
      deferredMoves.delete(key);
    } else if (checkpointPending(s)) asked.seen = true;
    else if (asked.seen) deferredMoves.delete(key);
  }
}
/* The agent the session is on, which is no choice: the registry name when it was started as one, else the program. */
const moveAgentNow = s => checkpointOf(s)?.currentAgent || s.agent || '';

/* The lines of the dialog that depend on the session: what stays, what happens to the old one and what the new one has to go on. */
function moveAgentTexts(s) {
  const kept = 'worktree・ブランチ・未コミットの変更・タスク・gate はそのまま残ります。';
  const cp = checkpointOf(s);
  if (!s.present) {
    return {
      text: `${kept}同じ worktree で、選んだエージェントの新しい会話を始めます。前の会話は開き直しません。`,
      note: cp?.hasNote ? '前のセッションが残したメモがあります。そこから引き継ぎます。'
        : '前のセッションが残したメモはありません。タスクの記録と作業ツリーから引き継ぎます。',
    };
  }
  const text = `${kept}今の worker のセッションは閉じて、同じ worktree で、選んだエージェントの新しい会話を始めます。今の会話は開き直しません。`;
  if (cp?.hasNote) return { text, note: '書かれたメモがあります。今すぐ引き継ぐと、そのメモから始めます。' };
  const now = '「メモなしで今すぐ引き継ぐ」は、すぐに閉じて、タスクの記録と作業ツリーから引き継ぎます。';
  return {
    text,
    note: cp?.canSaveAndMove
      ? `「状態を保存して引き継ぐ」は、今の worker に状況を書いてもらい、ターンが終わってから引き継ぎます。${now}`
      : `いまは状態の保存を頼めません。${now}`,
  };
}

/* The select and its buttons, again whenever the list is read or a choice is made: nothing can be pressed until an agent is. */
function drawMoveAgent(want) {
  const s = moveTarget;
  if (!s) return;
  const base = boardOfSession(s).base;
  const select = sessEl('move-agent-select');
  fillAgentSelect(select, base, {
    first: { value: '', label: '選んでください' }, without: moveAgentNow(s), want: typeof want === 'string' ? want : '',
  });
  const unread = agentChoiceNote(base);
  sessEl('move-agent-unread').hidden = !unread;
  sessEl('move-agent-unread').textContent = unread;
  for (const id of ['move-agent-save', 'move-agent-go']) sessEl(id).disabled = !select.value;
}

function openMoveAgentDialog(s) {
  if (!canMoveSession(s)) return note('いまは引き継げません', true);
  moveTarget = s;
  const select = sessEl('move-agent-select');
  // Nothing picked for another session is carried over.
  select.innerHTML = '';
  select.value = '';
  select._filled = undefined;
  const texts = moveAgentTexts(s);
  sessEl('move-agent-name').textContent = baseName(s.worktree) || s.id;
  sessEl('move-agent-path').textContent = s.worktree;
  sessEl('move-agent-text').textContent = texts.text;
  sessEl('move-agent-note').textContent = texts.note;
  fillWarnings('move-agent-warnings', s.present ? restartWarnings(s, '引き継いだ後') : []);
  sessEl('move-agent-save').hidden = !(s.present && checkpointOf(s).canSaveAndMove);
  sessEl('move-agent-go').hidden = !checkpointOf(s).canMove;
  sessEl('move-agent-go-label').textContent = !s.present ? '引き継ぐ' : checkpointOf(s).hasNote ? '今すぐ引き継ぐ' : 'メモなしで今すぐ引き継ぐ';
  drawMoveAgent(moveAgentKept.get(restartKey(s)));
  loadAgentChoices(boardOfSession(s).base, drawMoveAgent);
  const dialog = sessEl('move-agent-dialog');
  dialog.returnValue = '';
  dialog.showModal();
}
sessEl('move-agent-select').addEventListener('change', () => drawMoveAgent());
sessEl('move-agent-dialog').addEventListener('close', e => {
  const target = moveTarget;
  moveTarget = null;
  const how = e.target.returnValue;
  const agent = sessEl('move-agent-select').value;
  if (!target || !agent || (how !== 'save' && how !== 'now')) return;
  // Looked up again: what the board offered when the dialog opened may have changed under it. A worker that has started or been
  // replaced since is not what the person agreed to close.
  const s = (state.sessions || []).find(x => x.id === target.id && x.kind === 'worker' && x.worktree === target.worktree);
  const cp = checkpointOf(s);
  const same = !!s && !!s.present === !!target.present && s.pid === target.pid && s.startedAt === target.startedAt;
  const still = same && !!(how === 'save' ? s.present && cp?.canSaveAndMove : cp?.canMove);
  if (!still) return showSessNotice('セッションの状態が変わったため、引き継ぎませんでした', true);
  moveSessionAgent(s, agent, how === 'save');
});

/* After its worker saves its state (`save`), or now. */
function moveSessionAgent(s, agent, save) {
  const label = `別のエージェントに引き継ぐ (${sessionKey(s)})`;
  return sessAct(checkpointBusyKey('move-agent', s), label, async () => {
    try {
      const data = await boardApi(boardOfSession(s).base, `/api/sessions/${enc(s.id)}/move-agent`, { method: 'POST', body: JSON.stringify({ agent, save }) });
      moveAgentKept.delete(restartKey(s));
      if (save) deferredMoves.set(restartKey(s), { pid: s.pid, startedAt: s.startedAt });
      note(label, false, data.description);
      showSessNotice(save ? `worker に状態の保存を頼みました。書き終わってターンが終わると、${agent} に引き継ぎます`
        : `${agent} に引き継ぎました` + (data.hubRunning === false ? '。hub は止まっています' : ''));
      warnCheckpoint(label, data);
      // The new worker has a window of its own to connect to.
      if (!save) for (const slot of [panelTerm, workTerm]) if (slot.sessionId === s.id) slot.reconnect = true;
    } catch (e) {
      moveAgentKept.set(restartKey(s), agent);
      throw e;
    } finally {
      // Also after a failure: the old session may be closed already.
      await refresh();
    }
  });
}

/* ── Clean up a worktree ── */
let cleanupTarget = null;

function cleanupFactsHtml(s, git) {
  const items = [];
  if (s.present) items.push(['ok', 'セッションが動いています。片付けると閉じます']);
  const u = git.uncommitted || {};
  if (u.files > 0) items.push(['warn', `未コミットの変更: ${u.files} ファイル（+${u.insertions} -${u.deletions}）`]);
  if (u.untracked > 0) items.push(['warn', `追跡されていないファイル: ${u.untracked} 件`]);
  const up = git.unpushed || {};
  if (up.count > 0) {
    const commits = (up.commits || []).slice(0, 5).map(c => `${c.sha} ${c.subject}`).join('、');
    items.push(['warn', `push されていないコミット: ${up.count} 件${commits ? `（${commits}）` : ''}`]);
  }
  const m = git.merged || {};
  items.push(['ok', m.merged === true ? `${m.ref || m.base} にマージ済みです`
    : m.merged === false ? `${m.ref || m.base || 'ベース'} にはマージされていません`
      : `マージ済みかは判定できません${m.reason ? `（${m.reason}）` : ''}`]);
  if (!items.some(([k]) => k === 'warn')) items.unshift(['ok', '失われる作業はありません']);
  return items.map(([k, t]) => `<li class="${k}">${esc(t)}</li>`).join('');
}

/* The words for a clean-up that went through: what was removed, and whether any part of it needs the person's eye. Shared by the
   dialog and by 「片付ける」 on a row of the list. */
function cleanupSummary(data) {
  const branch = data.branch?.name
    ? (data.branch.deleted ? `ブランチ ${data.branch.name} も削除しました` : `ブランチ ${data.branch.name} は消せませんでした: ${data.branch.error}`) : '';
  const badHooks = (data.hooks || []).filter(h => !h.ok).length;
  const text = ['worktree を片付けました', branch, (data.tasks || []).length ? `タスク ${data.tasks.length} 件を完了にしました` : '',
    badHooks ? `onWorktreeRemove が ${badHooks} 件失敗しました` : '', (data.taskErrors || []).length ? 'タスクの更新に失敗したものがあります' : '']
    .filter(Boolean).join('。');
  const bad = !!branch && !data.branch.deleted || badHooks > 0 || (data.taskErrors || []).length > 0;
  return { text, bad };
}

/* `base` is the board the session belongs to: the page's own, or, from the list of the work, the row's. `blocked` is for a clean-up
   that was already refused: the way past it (typing the name) is open at once. */
async function openCleanupDialog(s, base = BASE, { blocked = false } = {}) {
  if (restartingNow(s)) return note('再起動しています。終わってから操作してください', true);
  const name = baseName(s.worktree) || s.id;
  cleanupTarget = { s, name, base };
  sessEl('cleanup-name').textContent = name;
  sessEl('cleanup-path').textContent = s.worktree;
  sessEl('cleanup-force-name').textContent = name;
  sessEl('cleanup-confirm').placeholder = name;
  sessEl('cleanup-confirm').value = '';
  sessEl('cleanup-force-run').disabled = true;
  sessEl('cleanup-run').disabled = false;
  const force = sessEl('cleanup-force');
  force.hidden = true;
  force.open = false;
  cleanupError(blocked ? '失われる作業があるため、削除しませんでした。' : '');
  if (blocked) { force.hidden = false; force.open = true; }
  sessEl('cleanup-facts').innerHTML = '<li>確認しています…</li>';
  const dialog = sessEl('cleanup-dialog');
  dialog.returnValue = '';
  dialog.showModal();
  try {
    const git = await boardApi(base, `/api/sessions/${enc(s.id)}/git`);
    if (cleanupTarget?.s !== s) return;
    sessEl('cleanup-facts').innerHTML = cleanupFactsHtml(s, git);
  } catch (e) {
    if (cleanupTarget?.s !== s) return;
    sessEl('cleanup-facts').innerHTML = `<li class="warn">${esc(`git の状態を確認できませんでした: ${e.message}`)}</li>`;
  }
}

function cleanupError(text) {
  const el = sessEl('cleanup-error');
  el.hidden = !text;
  el.textContent = text || '';
}

async function runCleanup(forced) {
  const t = cleanupTarget;
  if (!t || sessBusy.has('cleanup')) return;
  const line = `worktree を片付ける (${t.name})` + (forced ? ' 強制' : '');
  sessBusy.add('cleanup');
  sessEl('cleanup-run').disabled = true;
  sessEl('cleanup-force-run').disabled = true;
  cleanupError('');
  try {
    const data = await boardApi(t.base, `/api/sessions/${enc(t.s.id)}/cleanup`, {
      method: 'POST', body: JSON.stringify(forced ? { force: true, confirm: sessEl('cleanup-confirm').value } : {}),
    });
    if (!data.removed) {
      const reasons = (data.reasons || []).map(r => `<li class="warn">${esc(r.detail)}</li>`).join('');
      sessEl('cleanup-facts').innerHTML = (data.git ? cleanupFactsHtml(t.s, data.git) : '') + reasons;
      cleanupError('失われる作業があるため、削除しませんでした。' + (data.closed ? 'セッションは閉じました。' : ''));
      const force = sessEl('cleanup-force');
      force.hidden = false;
      force.open = true;
      note(line, false, '失われる作業があるため削除しませんでした');
      return;
    }
    sessEl('cleanup-dialog').close('done');
    const { text, bad } = cleanupSummary(data);
    note(line, bad, text);
    showSessNotice(text, bad);
    if (multiBoard) refreshWork(true);
    await refresh();
  } catch (e) {
    cleanupError(e.message);
    note(line, true, e.message);
  } finally {
    sessBusy.delete('cleanup');
    sessEl('cleanup-run').disabled = false;
    sessEl('cleanup-force-run').disabled = sessEl('cleanup-confirm').value !== cleanupTarget?.name;
  }
}
sessEl('cleanup-run').addEventListener('click', () => runCleanup(false));
sessEl('cleanup-force-run').addEventListener('click', () => runCleanup(true));
sessEl('cleanup-confirm').addEventListener('input', e => {
  sessEl('cleanup-force-run').disabled = !cleanupTarget || e.target.value !== cleanupTarget.name;
});
// Enter in the box would submit the dialog's own form, which closes it.
sessEl('cleanup-confirm').addEventListener('keydown', e => {
  if (e.key !== 'Enter' || e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  if (cleanupTarget && e.target.value === cleanupTarget.name) runCleanup(true);
});
sessEl('cleanup-dialog').addEventListener('close', () => { cleanupTarget = null; });

sessEl('sess-notice').addEventListener('click', e => { if (e.target.closest('[data-sess-dismiss]')) showSessNotice(''); });
