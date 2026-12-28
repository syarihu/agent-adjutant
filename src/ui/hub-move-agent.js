/* ── Moving a hub to another agent ──
   The hub is stopped and started on a new conversation of the agent picked, after it has written its hub note or at once. What the
   board offers is the hub's `handOver` (`canMove`, `canSaveAndMove`, `agents`); the code-review hub's is on its row in the
   `/api/others` document, and it keeps nothing to hand over. */
const HUB_MOVE_LABEL = '別のエージェントに引き継ぐ…';
const HUB_MOVE_TITLE = 'この hub を止めて、別のエージェントの新しい会話で起動し直します';

/* The button entry of the hub `h`, or null for one the board says nothing of. */
function hubMoveButtonOf(h) {
  const ho = h?.handOver;
  if (!ho?.agents) return null;
  const why = hubWaitWhy(h) || (ho.canMove ? '' : ho.moveWhy || 'この hub は引き継げません');
  return { act: 'hub-move-agent', icon: 'swap_horiz', label: HUB_MOVE_LABEL, title: why || HUB_MOVE_TITLE, disabled: !!why || sessBusy.has(handOverBusyKey(h)) };
}

/* The same for a hub's session, shared by the actions menu and the bar above its terminal. */
function hubMoveButton(s) {
  return hubMoveButtonOf(s.kind === 'hub' && (state.hubs || []).find(x => x.id === s.id));
}

/* Whether the hub's turn looks to be running, from its session: a move without a note could cut a merge or a clean-up. */
const hubTurnRunning = s => !!s?.present && (restingState(s) === 'unknown' || sessionActivity(s) === 'working');

/* What the dialog says of `target`: `{ name, agents, running, canSave, stopped, review, session }`. */
function hubMoveTexts(target) {
  const kept = target.review ? '受信箱と下読みの記録はそのまま残ります。' : 'hub の受信箱・タスク・gate・watch・worker はそのまま残ります。';
  const setting = 'roles.hub の設定は変えません。ここで選んだエージェントはこの hub にだけ残り、設定の選択が変わらないあいだは、リセットや再起動でも使います。ただし codex と agy の hub は会話を保存しないため、いったん止まると、次の起動は設定のエージェントになります。';
  const lead = `${target.stopped ? '' : '今の hub を止めて、'}選んだエージェントの新しい会話で ${target.name} を起動します。前の会話は開き直しません。${kept}`;
  if (target.review) return { lead, setting, note: 'コードレビュー hub には引き継ぐメモがありません。ターンの途中なら、そこで中断されます。' };
  if (target.stopped) return { lead, setting, note: '止まっている hub は、そのまま新しいエージェントで起動します。' };
  const now = '「メモなしで今すぐ引き継ぐ」はすぐに止めます。会話の中にしかないことは引き継がれません。';
  return {
    lead,
    setting,
    note: target.canSave
      ? `「メモを頼んで引き継ぐ」は、今の hub に状況を書いてもらい、ターンが終わってから引き継ぎます。30 分たっても書かれないときは取りやめて、hub は止めません。${now}`
      : `いまはメモを頼めません。${now}`,
  };
}

const hubMoveWarnings = target => target.running
  ? ['hub のターンが実行中のようです。今すぐ引き継ぐと、マージや片付けが途中で止まることがあります。'] : [];

/* `target` for a hub of the list. */
function hubMoveTargetOf(h) {
  const session = (stateNow().sessions || []).find(x => x.id === h.id && x.kind === 'hub');
  return {
    id: h.id, slug: h.slug, name: h.name, agents: h.handOver.agents, canSave: !!h.handOver.canSaveAndMove,
    stopped: h.state?.present === false, running: hubTurnRunning(session), review: false,
  };
}

/* The same for the code-review hub, from the row's document. */
function reviewHubMoveTarget(hub) {
  return {
    id: null, slug: hub.slug, name: 'コードレビュー hub', agents: hub.agents || [], canSave: false,
    stopped: hub.state !== 'running', running: false, review: true,
  };
}

let hubMoveTarget = null;
/* By hub (`hubMoveKey`): the agent picked in a move that failed, offered again when the dialog is reopened on it. */
const hubMoveKept = new Map();
const hubMoveKey = target => target.review ? 'review' : `${target.slug}/${target.id}`;
function showHubMoveDialog(target) {
  hubMoveTarget = target;
  const texts = hubMoveTexts(target);
  sessEl('hub-move-name').textContent = target.name;
  sessEl('hub-move-text').textContent = texts.lead;
  sessEl('hub-move-note').textContent = texts.note;
  sessEl('hub-move-setting').textContent = texts.setting;
  fillWarnings('hub-move-warnings', hubMoveWarnings(target));
  const select = sessEl('hub-move-select');
  select.innerHTML = [{ value: '', label: '選んでください' }, ...target.agents.map(name => ({ value: name, label: name }))]
    .map(o => `<option value="${esc(o.value)}">${esc(o.label)}</option>`).join('');
  const kept = hubMoveKept.get(hubMoveKey(target));
  select.value = target.agents.includes(kept) ? kept : '';
  sessEl('hub-move-save').hidden = target.stopped || !target.canSave;
  sessEl('hub-move-go-label').textContent = target.stopped ? '引き継いで起動' : target.review ? '引き継ぐ' : 'メモなしで今すぐ引き継ぐ';
  drawHubMove();
  const dialog = sessEl('hub-move-dialog');
  dialog.returnValue = '';
  dialog.showModal();
}

/* Nothing can be pressed until an agent is picked. */
function drawHubMove() {
  for (const id of ['hub-move-save', 'hub-move-go']) sessEl(id).disabled = !sessEl('hub-move-select').value;
}

function openHubMoveDialog(h) {
  const button = hubMoveButtonOf(h);
  if (!button || button.disabled) return note(`別のエージェントに引き継げません${button ? `: ${button.title}` : ''}`, true);
  showHubMoveDialog(hubMoveTargetOf(h));
}

function openReviewHubMoveDialog() {
  const hub = others.doc?.hub;
  if (!hub?.canMove || othersHubBusy()) return note('別のエージェントに引き継げません', true);
  showHubMoveDialog(reviewHubMoveTarget(hub));
}

sessEl('hub-move-select').addEventListener('change', () => drawHubMove());
sessEl('hub-move-dialog').addEventListener('close', e => {
  const target = hubMoveTarget;
  hubMoveTarget = null;
  const how = e.target.returnValue;
  const agent = sessEl('hub-move-select').value;
  if (!target || !agent || (how !== 'save' && how !== 'now')) return;
  if (target.review) return moveReviewHub(agent, target.stopped);
  // Looked up again: what the board offered when the dialog opened may have changed under it. By slug too: every repository's own
  // hub has the same id.
  const h = (state.hubs || []).find(x => x.id === target.id && x.slug === target.slug);
  const still = h?.handOver && h.handOver.canMove && (h.state?.present === false) === target.stopped
    && (how !== 'save' || h.handOver.canSaveAndMove);
  if (!still) return showSessNotice('hub の状態が変わったため、引き継ぎませんでした', true);
  moveHubAgent(h, agent, how === 'save', target.stopped, hubBaseOf(h));
});

/* What an answer to a move says to the person. */
function hubMoveSaid(data, agent) {
  if (data.requested) {
    return `hub にメモを頼みました。書き終わってターンが終わると、${agent} に引き継ぎます`
      + (data.woken === false && data.why ? `（hub を起こせていません: ${data.why}）` : '');
  }
  const said = data.moved === false ? `別の起動が先に hub を立ち上げたため、${agent} には引き継いでいません` : `${agent} に引き継ぎました`;
  return said + (data.warning ? `。新しい hub に渡すメモは残せませんでした: ${data.warning}` : '');
}

/* After its hub writes a note (`save`), or now. `base` is the route of the hub's own board. */
function moveHubAgent(h, agent, save, stopped, base) {
  const label = `別のエージェントに引き継ぐ (${h.name})`;
  return sessAct(handOverBusyKey(h), label, async () => {
    // A move at once stops the hub and opens the new one within the request: until the answer it counts as turning over.
    if (!save) {
      hubMoving.set(hubMovingKey(h), agent);
      redrawHubPanel();
    }
    try {
      // `stopped` is what the person was shown: the board then stops no hub that has started since.
      const data = await boardApi(base, `/api/hubs/${enc(h.id)}/move-agent`, { method: 'POST', body: JSON.stringify({ agent, save, stopped }) });
      if (data.moved === false) hubMoveKept.set(hubMoveKey({ slug: h.slug, id: h.id }), agent);
      else hubMoveKept.delete(hubMoveKey({ slug: h.slug, id: h.id }));
      // The markers name no board, so they are written only while the page still shows the hub's: an answer that comes late must
      // not mark another repository's.
      if (data.started && (state.hubs || []).some(x => x.id === h.id && x.slug === h.slug)) {
        if (h.parent) { if (h.key) hubKeyStartedAt[h.key] = Date.now(); } else repoHubStartedAt = Date.now();
      }
      const text = hubMoveSaid(data, agent);
      note(label, data.moved === false, text);
      showSessNotice(text, data.moved === false);
    } catch (e) {
      hubMoveKept.set(hubMoveKey({ slug: h.slug, id: h.id }), agent);
      throw e;
    } finally {
      hubMoving.delete(hubMovingKey(h));
      // Also after a failure: the old hub may be stopped already.
      await refresh();
      refreshWork(true);
    }
  });
}

/* The code-review hub's, from its row in レビュー. */
async function moveReviewHub(agent, stopped) {
  if (othersHubBusy()) return;
  const label = '別のエージェントに引き継ぐ (hub コードレビュー)';
  others.moving = true;
  renderOthersList(true);
  try {
    const data = await boardApi('', '/api/others/hub/move-agent', { method: 'POST', body: JSON.stringify({ agent, stopped }) });
    if (data.moved === false) hubMoveKept.set('review', agent);
    else hubMoveKept.delete('review');
    note(label, data.moved === false, hubMoveSaid(data, agent));
  } catch (e) {
    hubMoveKept.set('review', agent);
    note(label, true, e.message);
  } finally {
    try {
      await refreshOthers(true);
      if (typeof taskReadRefresh === 'function') await taskReadRefresh(true);
    } finally {
      others.moving = false;
      renderOthersList(true);
      prRedraw();
    }
  }
}
