/* The settings' 「エージェント」: which agent does the hub, the worker and the self-review of a repository (`/api/roles`). The server
   works out what is in force and where it is said; this page only words it. The first half is pure, the second draws the section. */

const AGENT_ROLES = ['hub', 'worker', 'selfReview'];
/* The code-review hub belongs to no repository (`REVIEW_HUB_ID`). */
const AGENT_NO_REPO = '@review';
const AGENT_LEVELS = { repository: 'このリポジトリの設定', defaults: 'defaults', topLevel: '設定のトップレベル' };

/* One entry per repository, not per hub, asked through its own hub's board where there is one. A board served alone is its own
   repository, which the server names. */
function agentRepos(multi, boards) {
  if (!multi) return [{ nwo: '', base: '' }];
  const byName = new Map();
  for (const b of boards) {
    if (b.nwo === AGENT_NO_REPO) continue;
    const name = b.nwo.toLowerCase();
    if (!byName.has(name) || !b.hub) byName.set(name, { nwo: b.nwo, base: `/b/${b.slug}` });
  }
  return [...byName.values()].sort((a, b) => a.nwo.localeCompare(b.nwo));
}

/* The repository to start on: the selected board's, else the first. */
function agentStartRepo(repos, boards, selected) {
  const nwo = boards.find(b => b.slug === selected)?.nwo.toLowerCase();
  return (repos.find(r => r.nwo.toLowerCase() === nwo) || repos[0])?.nwo ?? null;
}

/* 「<level> の <key>」, with a space after a level that ends in Latin letters only. */
function agentKeyAt(level, key) {
  const name = AGENT_LEVELS[level];
  return `${name}${/[a-z]$/i.test(name) ? ' ' : ''}の ${key}`;
}

/* Where the value in force is said. */
function agentSaidIn(role, now) {
  if (now.source === 'board') return 'この画面の選択';
  if (now.olderKey) return agentKeyAt(now.source, now.olderKey);
  if (now.source) return agentKeyAt(now.source, `roles.${role}`);
  return '組み込みの既定';
}

/* What 「設定ファイルのまま」 comes to. */
function agentComesTo(role, now) {
  if (now.refusal) return 'このままでは起動できません';
  const name = now.agent || now.program || '組み込みの既定';
  return now.olderKey ? `${name}、${agentSaidIn(role, now)}` : name;
}

/* The select's entries. One that cannot do the role cannot be picked, unless it is what is picked now. */
function agentOptions(view) {
  return [{ value: '', label: `設定ファイルのまま（${agentComesTo(view.role, view.withoutBoard)}）`, disabled: false },
    ...view.options.map(o => ({
      value: o.name,
      label: !o.registered ? `${o.name}（登録されていません）` : o.refusal ? `${o.name}（使えません）` : o.name,
      disabled: !!o.refusal && o.name !== view.board,
    }))];
}

function agentReasons(view) {
  return view.options.filter(o => o.refusal).map(o => `${o.name}: ${o.refusal}`);
}

/* 「いま効いているもの」: the first line, the command line when there is one, what else there is to say, and why a start is refused. */
function agentNow(view) {
  const now = view.current;
  const notes = [];
  if (view.role === 'selfReview' && !now.command && !now.refusal) notes.push('レビューは worker が手順に沿って行います。');
  if (!view.board && now.olderKey) {
    const said = agentSaidIn(view.role, now);
    notes.push(`いまは${/^[a-z]/.test(said) ? ' ' : ''}${said} が使われています。`);
  }
  for (const k of now.setAside) notes.push(`${agentKeyAt(k.level, k.key)} は使われません。`);
  return {
    head: [now.agent || now.program, agentSaidIn(view.role, now)].filter(Boolean).join(' ／ '),
    command: now.command,
    notes,
    refusal: now.refusal ? `起動できません: ${now.refusal}` : '',
  };
}

/* ── drawing ── */

/* `ask` numbers each read and write, and only the latest is let to draw. `picked` is the repository chosen in this opening, `shown`
   the one whose answer is on screen, `saving` the write that is out, and `reading` whether the latest read is still out. Nothing can
   be chosen while either is: what is on screen may be older than what is saved. */
const agentsUi = { ask: 0, picked: null, shown: null, data: null, saving: null, reading: false };
const agentsEl = id => document.getElementById(id);

function agentsText(id, text) {
  const el = agentsEl(id);
  el.textContent = text;
  el.hidden = !text;
}

/* A select that has the focus is not rebuilt under the person: its entries are replaced when it is left. */
function agentsFill(select, options, value) {
  const sig = JSON.stringify(options);
  // Entries held back by an earlier draw are older than these.
  select.agentsLater = null;
  if (select.dataset.sig !== sig) {
    if (document.activeElement === select) {
      select.agentsLater = () => agentsFill(select, options, value);
    } else {
      select.dataset.sig = sig;
      select.replaceChildren(...options.map(o => Object.assign(document.createElement('option'), { value: o.value, textContent: o.label, disabled: o.disabled })));
    }
  }
  select.value = value;
}

function agentsDisable(except) {
  const off = !!agentsUi.saving || agentsUi.reading || !!agentsUi.data?.unreadable;
  agentsEl('agents-repo').disabled = !!agentsUi.saving;
  for (const role of AGENT_ROLES) {
    const select = agentsEl(`agents-${role}`);
    select.disabled = off && select !== except;
  }
}

function renderAgents(data) {
  agentsUi.data = data;
  for (const view of data.roles) {
    const id = `agents-${view.role}`, now = agentNow(view);
    agentsFill(agentsEl(id), agentOptions(view), view.board || '');
    agentsText(`${id}-head`, now.head);
    agentsText(`${id}-command`, now.command || '');
    const notes = agentsEl(`${id}-notes`);
    notes.replaceChildren(...now.notes.map(text => Object.assign(document.createElement('span'), { className: 'note', textContent: text })));
    agentsText(`${id}-refusal`, now.refusal);
    const reasons = agentReasons(view);
    agentsEl(`${id}-reasons`).replaceChildren(...reasons.map(text => Object.assign(document.createElement('li'), { textContent: text })));
    agentsEl(`${id}-reasons`).hidden = !reasons.length;
  }
  agentsText('agents-path', data.path);
  agentsText('agents-unreadable', data.unreadable ? `${data.unreadable}。直すか削除するまで、hub と worker は新しく起動できません。` : '');
  agentsDisable();
  agentsEl('agents-body').hidden = false;
}

async function drawAgentsSetting() {
  const repos = agentRepos(multiBoard, boards);
  if (!repos.some(r => r.nwo === agentsUi.picked)) agentsUi.picked = agentStartRepo(repos, boards, nav.board);
  agentsEl('agents-repo-field').hidden = repos.length < 2;
  agentsFill(agentsEl('agents-repo'), repos.map(r => ({ value: r.nwo, label: r.nwo, disabled: false })), agentsUi.picked ?? '');
  const repo = repos.find(r => r.nwo === agentsUi.picked);
  const mine = ++agentsUi.ask;
  agentsText('agents-error', repo ? '' : '設定できるリポジトリがありません。');
  if (!repo || agentsUi.shown !== repo.nwo) agentsEl('agents-body').hidden = true;
  agentsEl('agents-loading').hidden = !repo;
  agentsUi.reading = !!repo;
  agentsDisable();
  // Cleared as a read is asked for, not as it lands: a write that fails in between says so after this.
  for (const role of AGENT_ROLES) agentsText(`agents-${role}-error`, '');
  if (!repo) return;
  // A read sent before a write has landed would draw what was there before it.
  if (agentsUi.saving) await agentsUi.saving.done.catch(() => {});
  if (mine !== agentsUi.ask) return;
  try {
    const data = await boardApi(repo.base, '/api/roles');
    if (mine !== agentsUi.ask) return;
    agentsUi.reading = false;
    agentsUi.shown = repo.nwo;
    renderAgents(data);
  } catch (e) {
    if (mine !== agentsUi.ask) return;
    agentsUi.reading = false;
    agentsUi.shown = null;
    agentsEl('agents-body').hidden = true;
    agentsText('agents-error', `エージェントの設定を読めませんでした: ${e.message}`);
  }
  agentsEl('agents-loading').hidden = true;
}

async function changeAgent(role) {
  const select = agentsEl(`agents-${role}`);
  // One write at a time: the box goes back to what is being sent.
  if (agentsUi.saving) { select.value = agentsUi.saving.role === role ? agentsUi.saving.value : select.value; return; }
  const repo = agentRepos(multiBoard, boards).find(r => r.nwo === agentsUi.shown);
  if (!repo || agentsUi.reading) return;
  const view = agentsUi.data.roles.find(v => v.role === role);
  const was = view.board || '';
  const want = select.value;
  if (want === was) return;
  const mine = ++agentsUi.ask;
  agentsText(`agents-${role}-error`, '');
  const done = boardApi(repo.base, '/api/roles', { method: 'POST', body: JSON.stringify({ role, agent: want || null }) });
  agentsUi.saving = { role, value: want, done };
  agentsDisable(select);
  /* What a write has to say goes under its select while that repository is still the one asked for (a read asked for meanwhile draws
     the rest), and beside the whole section, named, once another one is. */
  const say = text => {
    if (agentsUi.picked === repo.nwo || mine === agentsUi.ask) agentsText(`agents-${role}-error`, text);
    else agentsText('agents-error', `${repo.nwo}: ${text}`);
  };
  // Only the request: what goes wrong while drawing the answer is not a write that failed.
  let data;
  try {
    data = await done;
  } catch (e) {
    agentsUi.saving = null;
    if (mine === agentsUi.ask) select.value = was;
    say(`保存できませんでした: ${e.message}`);
    agentsDisable();
    return;
  }
  agentsUi.saving = null;
  agentsDisable();
  // A read asked for meanwhile draws what is saved.
  if (mine !== agentsUi.ask) return;
  if (data.unread) {
    // Saved, so the select keeps what was chosen. What is in force is not known until a read succeeds, for any role: the
    // self-review's command follows the worker's agent.
    view.board = want || null;
    for (const each of AGENT_ROLES) {
      const id = `agents-${each}`;
      agentsText(`${id}-head`, '読み直すまで分かりません');
      agentsText(`${id}-command`, '');
      agentsText(`${id}-refusal`, '');
      agentsEl(`${id}-notes`).replaceChildren();
    }
    say(`保存しましたが、読み直せませんでした: ${data.unread}`);
  } else renderAgents(data);
}

{
  const panel = agentsEl('settings-panel-agents');
  panel.addEventListener('change', e => {
    if (e.target.id === 'agents-repo') { agentsUi.picked = e.target.value; drawAgentsSetting(); return; }
    const role = AGENT_ROLES.find(r => e.target.id === `agents-${r}`);
    if (role) changeAgent(role);
  });
  panel.addEventListener('focusout', e => { e.target.agentsLater?.(); });
  // Opened again, they start on the board that is selected then.
  const dlg = agentsEl('settings-dialog');
  dlg.addEventListener('close', () => { if (!dlg.open) agentsUi.picked = null; });
}
