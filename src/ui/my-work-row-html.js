/* ── いまの仕事: the markup of the list ──
   Rows, headings, hub chips and progress bars as html. Loaded after my-work-rows.js and before my-work.js; it only defines. */

/* The icon of a state: Material Symbols name, then the label read aloud. Colours are the stylesheet's (my-work-row-html.css; parked is in my-work-away.css). */
const WORK_GLYPH = {
  waiting: ['hourglass_top', '確認待ち'],
  permission: ['front_hand', '入力待ち'],
  working: ['progress_activity', '作業中'],
  restarting: ['progress_activity', '再起動中'],
  done: ['check_circle', '待機中'],
  failed: ['error', 'エラー'],
  stopped: ['warning', '停止'],
  idle: ['pause_circle', '待機中（出力なし）'],
  unknown: ['visibility_off', '状態不明'],
  seen: ['check_circle', '確認済み'],
  parked: ['schedule', '置いている'],
  ended: ['warning', '動いていない'],
  none: ['warning', '動いていない'],
};
const WORK_SUBAGENTS_SHOWN = 4;
/* From this share of its context window on, a session's context figure warns, and a hub is suggested 「引き継いでリセット」. */
const CONTEXT_WARN_PERCENT = 70;

/* What `workProgressText` says, with a dot of the bar's colour before each state. */
function workProgressHtml(p) {
  const { n, total } = workProgressCounts(p);
  const parts = WORK_COUNTED.filter(([k]) => n[k]).map(([k, word]) => `<i class="wk-dot ${k}" aria-hidden="true"></i>${esc(`${n[k]} ${word}`)}`);
  return `${parts.length ? `${parts.join(' · ')} ` : '0 '}/ ${esc(String(total))}`;
}

/* The progress bar of a parent: one segment per listed child, and a wider segment for each part of the unlisted remainder
   (closed, not started). A remainder segment is as wide as `grow` children *including the gaps between them*: a plain
   flex-grow would leave it narrower, because those gaps are not drawn when it is one segment. So its basis is that many
   gaps, and the free space left over is shared by the total, which gives every child the same width. The basis is capped
   at half of what the gaps between all the segments leave of the bar: with a huge total the gaps alone do not fit, and an
   uncapped basis would take all the free space and shrink the listed children to nothing. With two remainder segments the
   half is split between them by `grow`, so together they take no more than one segment would. */
function workBarHtml(p) {
  const segs = workSegments(p);
  const remainder = segs.reduce((sum, x) => sum + (x.grow || 0), 0);
  const gaps = segs.length - 1;
  const style = x => {
    if (!(x.grow > 1)) return '';
    const share = x.grow === remainder ? '' : ` * ${x.grow} / ${remainder}`;
    return ` style="flex:${x.grow} 1 min(calc(${x.grow - 1} * var(--wk-gap)), calc((100% - ${gaps} * var(--wk-gap)) / 2${share}))"`;
  };
  return `<span class="wk-bar" role="img" aria-label="${esc(workProgressText(p))}">${segs.map(x => `<i class="${x.cls}" title="${esc(x.title)}"${style(x)}></i>`).join('')}</span>`;
}

/* `inner` puts the glyph in a box of its own, one em square, so a badge can stay still while only the glyph turns round its centre. */
const workGlyphHtml = (st, extra = '', icon = null, promptKind = null, inner = false) => {
  const [glyph, defLabel] = WORK_GLYPH[st] || WORK_GLYPH.idle;
  const label = st === 'permission' && promptKind === 'permission' ? '許可待ち' : defLabel;
  // In a badge the spinner is drawn as a ring, not the font's glyph: the glyph is not centred on its box, so it wobbles as it turns.
  const ring = inner && !icon && (st === 'working' || st === 'restarting');
  const text = ring ? '<span class="wk-glyph-in wk-spinner"></span>' : inner ? `<span class="wk-glyph-in">${icon || glyph}</span>` : (icon || glyph);
  return `<span class="material-symbols-outlined wk-glyph ${st}${extra}" role="img" aria-label="${esc(label)}" title="${esc(label)}">${text}</span>`;
};

const workPercent = n => Math.max(0, Math.min(100, Math.round(Number(n) || 0)));

/* The colour family of an agent's terminal icon, by the binary that runs it; one this page does not know is neutral. */
const WORK_AGENT_TONE = { claude: 'claude', 'claude-code': 'claude', codex: 'codex', agy: 'gemini', antigravity: 'gemini', gemini: 'gemini' };
const workAgentTone = agent => WORK_AGENT_TONE[String(agent || '').toLowerCase()] || 'other';

/* What kind of hub a row is, on its first line: a parent-task hub is named by its key where the group is not that parent's. */
const workHubKind = (r, named = false) => r.hub?.parent ? (named && r.hub.key ? `親 hub ${r.hub.key}` : '親 hub') : 'リポジトリ hub';

/* How long a session has gone without its agent working, as the row says it. */
const workIdleLabel = mins => `idle ${mins < 60 ? `${mins}m` : mins < 1440 ? `${Math.floor(mins / 60)}h` : `${Math.floor(mins / 1440)}d`}`;

/* One row, top to bottom: the state with the agent, its model and context (a hub's first, its kind); the title; the branch and how long the session has been idle,
   with the diff at the right end (or 「#N マージ」 once the PR is merged: an Issue or PR number is not shown before that, #751); what it asks,
   what it is running, what it said and the gate; the sub-agents. A hub is a row too,
   with what its inbox holds in place of a branch; `named` says which parent task's hub it is, where that is not the group's. A hub
   that heads a parent's group is that parent's row: `parent` puts the parent's number and title where the hub's would be, and how far its
   children have got on a line of its own under the title, so the bar has the row's width and is not one of the meta's items. */
function workRowHtml(r, cell = '', band = false, named = false, parent = null, of = null) {
  const { s, st, data, task } = r;
  const a = s.present ? s.agentSession || {} : {};
  const ctx = a.contextPercent != null ? workPercent(a.contextPercent) : null;
  // The context figure is inside the row's button, so a hub whose context is nearly full is suggested the hand-over in the tooltips
  // only: the action is in its 詳細, its menu and the bar over its terminal.
  const suggest = r.isHub && ctx >= CONTEXT_WARN_PERCENT && r.hub?.handOver?.canRequest ? `\nコンテキストが ${CONTEXT_WARN_PERCENT}% 以上です。「引き継いでリセット」がおすすめです` : '';
  const who = sessionAgentLabel(s);
  const whoTip = sessionAgentTip(s);
  const ctxHtml = ctx == null ? '' : `<span class="wk-ctx${ctx >= 90 ? ' crit' : ctx >= CONTEXT_WARN_PERCENT ? ' warn' : ''}" title="コンテキスト ${ctx}%${suggest}">Context: ${ctx}%<span class="wk-ctx-bar"><i style="width:${ctx}%"></i></span></span>`;
  const agentLine = [
    r.isHub ? `<span class="wk-hk">${esc(workHubKind(r, named))}</span>` : '',
    who ? `<span class="wk-who"${whoTip ? ` title="${esc(whoTip)}"` : ''}><span class="material-symbols-outlined wk-agent-icon" data-agent="${workAgentTone(s.agent)}" aria-hidden="true">terminal</span><span class="wk-who-text">${esc(who)}</span></span>` : '',
    ctxHtml,
  ].filter(Boolean).join('<span class="wk-sep" aria-hidden="true">·</span>');
  const label = sessionLabel(s, false, data);
  const title = task?.title || label.text;
  const merged = workMerged(r);
  const prNumber = merged ? (task ? prRefNumber(task.pr) : s.branchPr?.number) : null;
  const since = a.updatedAt ?? s.phaseAt;
  const idle = st !== 'working' && st !== 'restarting' && since != null && data.now != null ? workIdleLabel(minutesSince(since, data.now)) : '';
  const subs = s.present ? (a.subagents || []) : [];
  const u = s.uncommitted;
  const diff = u && (u.insertions || u.deletions) ? `<span class="add">+${Number(u.insertions) || 0}</span> <span class="del">-${Number(u.deletions) || 0}</span>` : '';
  const inbox = r.isHub ? workInboxHtml(r.hub) : [];
  const meta = [
    workAwayChip(r.away),
    // On the meta line, not the title's, so it never pushes the title onto another line in a narrow list.
    task && !r.isHub ? pickedUpPillHtml(task) : '',
    of ? workOfMark(of) : '',
    s.branch && !r.isHub ? { html: esc(s.branch), cls: 'wk-branch' } : '',
    ...inbox,
    idle ? esc(idle) : '',
    r.isHub ? esc(r.word || workHubWord(st)) : '',
  ].filter(Boolean).map(workMetaSpan).join('') + (merged ? workMergedEnd(prNumber) : diff ? `<span class="wk-end">${diff}</span>` : '');
  // The gate is first unless the worker went on past it; its line is drawn either way, for it can still be answered.
  const first = gateFirst(s, data);
  const askText = a.request ? requestText(s) : (s.prompt ? workPromptText(s.prompt, s) : '');
  const asks = !first && agentStateOf(s) === 'permission' && askText ? workChipHtml('wk-line ask', askText) : '';
  // In 新着 a row says what the agent last said when it asks for nothing, and a hub's row does wherever it is. A parked row says so wherever it is listed.
  const said = (band || r.isHub) && !asks && !first && a.lastMessage ? workSaidHtml(a.lastMessage) : '';
  const parked = !s.waiting ? workParkedHtml(r) : '';
  const doing = st === 'working' && a.activity ? `<span class="wk-line">${esc(a.activity)}</span>` : '';
  const tree = subs.length
    ? subs.slice(0, WORK_SUBAGENTS_SHOWN).map(x => `<span class="wk-line tree">${esc(`└ ${x.type || 'サブエージェント'}${x.activity ? ` ${x.activity}` : ''}`)}</span>`).join('')
      + (subs.length > WORK_SUBAGENTS_SHOWN ? `<span class="wk-line tree">${esc(`└ ほか ${subs.length - WORK_SUBAGENTS_SHOWN} 件`)}</span>` : '') : '';
  // A worker stopped at a gate looks done to its agent: the line is what says the ball is the person's.
  const gate = s.waiting ? workChipHtml('wk-gate', workGateWho(s.waiting.kind, task, !first)) : '';
  const pKind = s.prompt?.kind;
  const glyph = r.isHub ? workGlyphHtml(st, ' hubicon', 'hub', pKind) : workGlyphHtml(st, '', null, pKind);
  // With a persona the avatar takes the glyph's place and carries it as a badge; without one the row is what it was.
  const badge = r.isHub ? workGlyphHtml(st, ' hubicon', 'hub', pKind, true) : workGlyphHtml(st, '', null, pKind, true);
  const ava = personaAvatarHtml(r.persona, badge, TOKEN, st, !!r.isHub, !r.isHub);
  return `<button type="button" class="wk-row ${st}${ava ? ' has-ava' : ''}" data-wk="${esc(r.key)}"${cell} title="${esc(sessionTip(s, st, data) + suggest)}">
    ${todoUnseenDot(r.cls === 'new')}${ava || glyph}<span class="wk-main">
      ${agentLine ? `<span class="wk-agent">${agentLine}</span>` : ''}
      <span class="wk-title">${r.isHub ? hubTitleMarkHtml(r.hub) : ''}${esc(parent ? workParentName(parent) || title : title)}</span>
      ${parent ? workParentLine(parent) : ''}
      ${meta ? `<span class="wk-meta">${meta}</span>` : ''}${asks}${gate}${doing}${said}${parked}${tree}
    </span></button>`;
}

/* The right end of a merged row's meta: the PR's number, shown from the merge on and not before (#751). */
const workMergedEnd = number => `<span class="wk-end">${number ? `#${esc(number)} ` : ''}マージ</span>`;

/* A parent's name as its heading says it: `#number title`, or its key. */
const workParentName = p => `${p.number ? `#${p.number}` : p.key}${p.title ? ` ${p.title}` : ''}`;

/* One span of a row's meta: a string is the html of a plain span, an object brings its class and a tooltip. */
const workMetaSpan = x => typeof x === 'string' ? `<span>${x}</span>` : `<span class="${x.cls}"${x.title ? ` title="${esc(x.title)}"` : ''}>${x.html}</span>`;

/* The mark on a row listed outside its parent's group, because no parent-task hub that runs the parent is running: the parent's title (its key
   when it has none), cut by the stylesheet, with the same in its title: no number is shown before a merge (#751). */
const workOfMark = p => ({ html: esc(`親: ${p.title || p.key}`), cls: 'wk-of', title: `親タスク: ${p.title || p.key}` });

/* How far a parent's children have got, as the line under the title of the row that heads its group: the bar, the count and whether it
   is a stack. It is not part of the meta, whose items wrap among each other and would shrink the bar to its least width. */
function workParentLine(p) {
  return `<span class="wk-line wk-progress">${workBarHtml(p)}<span class="wk-progress-text">${workProgressHtml(p)}</span>${p.stacked ? '<span class="wk-stack">stack</span>' : ''}</span>`;
}

/* The box under a hub's row that says requests are waiting unread, with the newest one's subject when the listed part of the
   inbox has one (it keeps the newest few; the count is of the whole inbox), and 「hub を起動」 when the hub is not running. A sibling
   of the row button, so the start button is never inside it. */
function workRequestsHtml(c) {
  const n = Number(c.hub?.requestsUnseen) || 0;
  if (!n) return '';
  const newest = (c.hub.inbox || []).find(m => m.kind === 'request' && !m.seen && m.counted);
  const subject = newest ? `: 「${esc(String(newest.subject || '').split('\n')[0])}」` : '';
  return `<span class="wk-inbox-req"><span class="material-symbols-outlined" aria-hidden="true">mark_email_unread</span><span class="wk-inbox-text">未読の依頼 ${n}${subject}</span>${workHubStartButtonHtml(c)}</span>`;
}

/* A hub's request for its hub note while it waits: the pill, and 「取りやめる」 on the hub's own board. A sibling of the row button,
   like the box of unread requests. */
function workHandOverHtml(c) {
  const pill = hubHandOverPillHtml(c.hub);
  if (!pill) return '';
  const cancel = hubHandOverCancelOf(c.hub);
  const off = cancel && (cancel.disabled || !c.wakeBase);
  const title = cancel && !c.wakeBase ? 'この hub のボードはこのサーバーにありません' : cancel?.title;
  return `<span class="wk-hand-over">${pill}${cancel ? `<button type="button" class="wk-clean-btn" data-wk-hand-over-cancel="${esc(c.key)}" title="${esc(title)}"${off ? ' disabled' : ''}>${esc(cancel.label)}</button>` : ''}</span>`;
}

/* What a hub's inbox holds, as the spans of a row's meta: the messages it has not read, and the ones it has; none for an empty count. */
const workInboxHtml = h => [
  (h?.unseen || 0) > 0 ? `受信箱 未確認 ${Number(h.unseen)}` : '',
  (h?.seen || 0) > 0 ? `確認済み ${Number(h.seen)}` : '',
].filter(Boolean);

/* How many things happened since the person left the task (#556): nothing is drawn for none. */
const workAwayChip = n => n > 0 ? `<span class="wk-away" aria-label="離れていた間に ${n} 件" title="離れていた間に ${n} 件">+${n}</span>` : '';

/* The first line of what the agent said at the end of its turn, cut to one line by the stylesheet; its Markdown markers
   are dropped, as this is one line of plain text. */
const workSaidHtml = message => {
  const line = mdPlain(String(message)).split('\n').map(x => x.trim()).find(Boolean);
  return line ? `<span class="wk-line msg">${esc(line)}</span>` : '';
};

/* The line of a parked row, with since when; nothing for a row that is not parked. */
function workParkedHtml(r) {
  const item = (r.live || []).find(i => i.kind === 'parked');
  return item ? `<span class="wk-line parked">${esc(workParkedText(item, r.data?.now ?? null))}</span>` : '';
}

/* What a row waiting on the person's decision says it waits for, by the gate's kind. */
const WORK_GATE_WAIT = {
  plan: '計画の確認を待っています',
  diff: '差分の確認を待っています',
  verify: '動作確認を待っています',
  result: '調査結果の確認を待っています',
  dispatch: '着手の確認を待っています',
  issue: '起票の確認を待っています',
  question: '質問への答えを待っています',
  relay: 'Jules に回す指摘の確認を待っています',
};
const workGateWait = kind => WORK_GATE_WAIT[kind] || `${kindOf(kind)[0]}の確認を待っています`;
/* A row's state chip: the stylesheet keeps it to one line and cuts it, so its full text is its title too. */
const workChipHtml = (cls, text) => `<span class="${cls}" title="${esc(text)}">${esc(text)}</span>`;
/* The line of a gate on a row: what it waits for, marked when the worker went on past it, or that it is parked (the gate stays open and answerable). */
const workGateWho = (kind, task, passed = false) => parkOf(task) ? `置いている — ${parkLabel(parkOf(task))}`
  : `${workGateWait(kind)}${passed ? '（答えないまま進行中）' : ''}`;

/* A row for something that waits on the person and has no session row of its own: a task whose PR is theirs, or whose gate
   opened with nothing running, or a session the list does not show. */
function workTurnRowHtml(r, cell = '', band = false, of = null) {
  const e = r.entry;
  const title = r.task?.title || (e.session ? sessionLabel(e.session, false, r.data).text : e.gateTitle || r.ref);
  const prNumber = workMerged(r) && r.task ? prRefNumber(r.task.pr) : null;
  const newest = workNewest(r);
  const idle = newest && r.data.now != null ? workIdleLabel(minutesSince(newest, r.data.now)) : '';
  const meta = [workAwayChip(r.away), r.task ? pickedUpPillHtml(r.task) : '', of ? workOfMark(of) : '', idle ? esc(idle) : ''].filter(Boolean).map(workMetaSpan).join('') + (workMerged(r) ? workMergedEnd(prNumber) : '');
  const gate = r.live.find(i => i.kind === 'gate');
  const pr = r.live.find(i => i.kind === 'pr');
  const lines = (gate ? workChipHtml('wk-gate', workGateWho(gate.gate, r.task)) : '')
    + (pr ? workChipHtml('wk-line ask', WORK_PR_NOW[pr.turn] || 'PR があなたの番です') : '');
  const st = r.st === 'parked' ? 'parked' : 'waiting';
  return `<button type="button" class="wk-row ${st}" data-wk="${esc(r.key)}"${cell}>
    ${todoUnseenDot(r.cls === 'new')}${r.isHub ? workGlyphHtml(st, ' hubicon', 'hub') : workGlyphHtml(st)}<span class="wk-main">
      ${r.isHub ? '<span class="wk-agent"><span class="wk-hk">hub</span></span>' : ''}
      <span class="wk-title">${esc(title)}</span>
      ${meta ? `<span class="wk-meta">${meta}</span>` : ''}${lines}${gate ? '' : workParkedHtml(r)}
    </span></button>`;
}

/* A row as the list draws it in `place`: a new row has its 既読 button beside it, wherever it sits, and the row itself stays one
   button, so selecting is the same everywhere. A hub's row has its wake button there too, and its start button in the box of unread requests under it, siblings of the row (they are
   buttons, and one button is not put inside another). */
function workItemHtml(r, place, named = false, parent = null, of = null) {
  const band = r.cls === 'new';
  const cellKey = `${place}/${r.key}`;
  const cell = ` data-wk-cell="${esc(cellKey)}"`;
  const hub = r.isHub && !r.turn;
  // A merged row has the line of 「片付ける」 under it, with its button: a sibling of the row button, so the row is wrapped.
  const clean = workCleanable(r);
  if (!band && !hub && !clean) return r.turn ? workTurnRowHtml(r, cell, false, of) : workRowHtml(r, cell, false, false, null, of);
  const act = (attr, icon, label) => `<button type="button" class="wk-act" ${attr}="${esc(r.id)}" title="${esc(label)}" aria-label="${esc(label)}"><span class="material-symbols-outlined" aria-hidden="true">${icon}</span></button>`;
  const acts = (band ? act('data-wk-read', 'done', '既読にする') : '') + (hub ? workHubWakeButtonHtml(r) + hubTitleReadButtonHtml(r.hub, r.wakeBase) : '');
  const row = r.turn ? workTurnRowHtml(r, '', true, of) : workRowHtml(r, '', band, named, parent, of);
  return `<div class="wk-band-row${hub ? ' wk-hub-row' : ''}${clean ? ' wk-clean-row' : ''}"${cell}>${row}${acts ? `<span class="wk-acts">${acts}</span>` : ''}${clean ? workCleanRowHtml(r) : ''}${hub ? workHandOverHtml(r) + workRequestsHtml(r) + workHubWhyHtml(r) + hubTitleWhyHtml(r.hub, 'wk-hub-why') : ''}</div>`;
}

/* How many rows are in each state, for a header that is folded. */
function workSummaryHtml(rows, hubWaits = 0) {
  const counts = new Map();
  for (const r of rows) counts.set(r.st, (counts.get(r.st) || 0) + 1);
  const hubLabel = esc(`hub があなたを待っています ${hubWaits} 件`);
  const hub = hubWaits > 0 ? `<span role="img" aria-label="${hubLabel}" title="${hubLabel}"><span class="material-symbols-outlined" aria-hidden="true">account_tree</span><span class="material-symbols-outlined wk-glyph waiting" aria-hidden="true">front_hand</span>${hubWaits}</span>` : '';
  return `<span class="wk-sum">${[...counts].sort((a, b) => workStateOrder(a[0]) - workStateOrder(b[0]))
    .map(([st, n]) => `<span>${workGlyphHtml(st)}${n}</span>`).join('')}${hub}</span>`;
}

/* The wake button beside a hub's row or chip while it has unseen messages, with the reason a press typed nothing. It is the row's (or
   chip's) sibling, never inside it, and follows the rules of the board's own (`hubWakeBlocked`). */
function workHubWakeHtml(c) {
  return workHubWakeButtonHtml(c) + workHubWhyHtml(c);
}

function workHubWakeButtonHtml(c) {
  const unseen = c.hub.unseen || 0;
  if (!unseen) return '';
  const off = hubWakeBlocked(c.hub, c.wakeBase);
  const label = `hub を起こす（受信箱の未確認 ${unseen} 件）`;
  return `<button type="button" class="wk-hub-wake" data-wk-wake="${esc(c.key)}" data-wake-slug="${esc(c.hub.slug)}"${off ? ' disabled' : ''} aria-label="${esc(label)}" title="${esc(off || label)}"><span class="material-symbols-outlined" aria-hidden="true">notifications_active</span>${unseen}</button>`;
}

/* 「hub を起動」 in the box of unread requests under a hub's row that is not running (it only shows while they wait): it can only be started from
   the board that owns it, and a parent-task hub only when its key is known. Disabled, it says why. */
function workHubStartButtonHtml(c) {
  // Between a hand-over's stop and start the hub is turning over, not stopped.
  if (!(Number(c.hub?.requestsUnseen) > 0) || !['stopped', 'none'].includes(c.st) || handOverTurning(c.hub)) return '';
  const off = !c.wakeBase ? 'この hub のボードはこのサーバーにありません' : c.hub.parent && !c.hub.key ? '親タスクのキーが分からない hub は、ここからは起動できません' : '';
  const label = off ? `hub を起動（${off}）` : 'hub を起動して、未読の依頼を読ませる';
  return `<button type="button" class="wk-hub-start" data-wk-start="${esc(c.key)}"${off ? ' disabled' : ''} aria-label="${esc(label)}" title="${esc(label)}">hub を起動</button>`;
}

/* The reason the last wake typed nothing, in a live region that stays in the markup so that its text is announced; a hub's row
   puts it on a line of its own, apart from the buttons. */
function workHubWhyHtml(c) {
  const why = hubWakeWhy(c.hub);
  return c.hub.unseen ? `<span class="hub-wake-why wk-hub-why" role="status">${esc(why)}</span>` : '';
}

/* The hubs on a heading, each a button of its own beside the heading's main button (never inside it). It says the hub, what it
   is doing, and, when it waits on the person, how many things; pressing it opens the hub (a stopped one offers 「hub を起動」
   there). A hub of a parent task is named by its key where the heading is not that parent's. */
function workHubChipsHtml(chips, where, named) {
  if (!chips?.length) return '';
  return `<span class="wk-hubs">${chips.map(c => {
    const off = ['stopped', 'ended', 'none'].includes(c.st);
    // Only a hub that is not there is started from its panel; an ended parent-task hub is closed there.
    const startable = c.st === 'stopped' || c.st === 'none';
    const name = named && c.hub.parent && c.hub.key ? `hub ${c.hub.key}` : 'hub';
    const tip = `${where ? `${where} の ` : ''}${name}${personaTip(c.persona)}: ${c.word}${c.waits ? `。あなたを待っているもの ${c.waits} 件` : ''}`;
    const wait = c.waits ? `<span class="wk-hub-wait${c.cls === 'new' ? ' new' : ''}" role="img" aria-label="${esc(`あなたを待っているもの ${c.waits} 件`)}" title="${esc(`あなたを待っているもの ${c.waits} 件`)}"><span class="material-symbols-outlined" aria-hidden="true">front_hand</span>${c.waits}</span>` : '';
    const chip = `<button type="button" class="wk-hub${c.st === 'working' || c.st === 'restarting' ? ' working' : off ? ' off' : ''}" data-wk-hub="${esc(c.key)}" aria-label="${esc(`${tip}。開く`)}" title="${esc(`${tip}${startable ? '。開くと hub を起動できます' : ''}`)}"><span class="material-symbols-outlined wk-hub-mark" aria-hidden="true">account_tree</span><span>${esc(name)}</span>${personaHtml(c.persona, TOKEN)}<span class="wk-hub-word">${esc(c.word)}</span>${wait}</button>`;
    return chip + workHubWakeHtml(c) + workHandOverHtml(c);
  }).join('')}</span>`;
}

function workFoldButton(key, folded, name) {
  const verb = folded ? '開く' : 'たたむ';
  return `<button type="button" class="wk-fold" data-wk-fold="${esc(key)}" aria-expanded="${!folded}" aria-label="${esc(`${name}を${verb}`)}" title="${esc(`${name}を${verb}`)}"><span class="material-symbols-outlined" aria-hidden="true">expand_more</span></button>`;
}

/* The name of the group of the rows with no parent issue: the repository's hub, and what it is doing, then what its inbox holds
   when something in it is not seen. */
function workHubGroupName(node) {
  const hub = node.hub;
  if (!hub) return { text: 'hub', html: 'hub' };
  const unseen = Number(hub.hub?.unseen) || 0;
  const text = `hub ・ ${hub.word}`;
  const label = `受信箱の未確認 ${unseen} 件`;
  return { text, html: esc(text) + (unseen > 0 ? ` <span class="wk-head-inbox" role="img" aria-label="${esc(label)}" title="${esc(label)}">受信箱 未確認 ${unseen}</span>` : '') };
}

/* The button that marks every new row read, for the list whose click handler is named by `attr` (a data attribute). */
function workReadAllButtonHtml(attr) {
  return `<button type="button" class="wk-act" ${attr} title="新着をすべて既読にする" aria-label="新着をすべて既読にする"><span class="material-symbols-outlined" aria-hidden="true">done_all</span></button>`;
}

/* Where the title of a parent heading stands, and the button that reads that issue now: the hub that gave the heading its title
   (`titleHub`), found by its slug and never by position, since a heading can be run by several hubs. Beside the heading's main button,
   not inside it. The heading has its own counter, so the sub-issue progress is in the button's tooltip only. */
function workTitleToolsHtml(p) {
  const h = p.titleHub ? (p.repo?.hubs || []).find(x => x.slug === p.titleHub) : null;
  if (!h?.titleState) return '';
  return `<span class="hub-title-tools">${hubTitleMarkHtml(h, false)}${hubTitleReadButtonHtml(h, workHubBase(h.slug))}${hubTitleWhyHtml(h)}</span>`;
}

/* A node's header. A folded one says how many rows are in each state, and shows the hubs it runs as chips (opened, they are rows below). */
function workHeadHtml(node, folded) {
  const sum = folded ? workSummaryHtml(node.rows, workHiddenHubWaits(node)) : '';
  const fold = (key, name) => workFoldButton(key, folded, name);
  const chips = (name, named) => folded ? workHubChipsHtml(node.hubs, name, named) : '';
  // A count of task rows: a heading with none says nothing.
  const count = node.rows.length ? `<span class="wk-count">${node.rows.length}</span>` : '';
  // A group the hub heads has the hub's row for a heading: this is the fold button and the count, and, while it is folded, how many rows are in each state.
  if (node.head) return `${fold(node.key, node.kind === 'parent' ? workParentName(node.parent) : 'hub')}${folded ? workSummaryHtml(node.rows, workHiddenHubWaits(node)) : ''}${count}`;
  if (node.kind === 'parent') {
    const p = node.parent;
    const name = `${p.number ? `#${p.number}` : p.key}${p.title ? ` ${p.title}` : ''}`;
    const current = nav.task === PARENT_REF + p.key;
    // A parent the document does not list has nothing to open: its header is plain text.
    const [open, close, attrs] = p.missing ? ['span', 'span', ''] : ['button', 'button', ` type="button" data-wk-parent="${esc(p.key)}"${current ? ' aria-current="true"' : ''}`];
    return `${fold(node.key, name)}<${open} class="wk-head-main"${attrs} title="${esc(`${name}\nこの親 Issue を動かしている hub のターミナルを開く`)}">
      <span class="wk-head-name">${p.number ? `<span class="key">#${p.number}</span>` : `<span class="key">${esc(p.key)}</span>`}${esc(p.title || '')}</span>
      <span class="wk-head-sub">${workBarHtml(p)}
      <span>${workProgressHtml(p)}</span>${p.stacked ? '<span class="wk-stack">stack</span>' : ''}${sum}</span></${close}>${chips(name)}${workTitleToolsHtml(p)}${count}`;
  }
  const hubName = node.kind === 'hub' ? workHubGroupName(node) : null;
  const name = node.kind === 'repo' ? node.nwo : hubName ? hubName.text : node.label;
  return `${fold(node.key, name)}<span class="wk-head-main"><span class="wk-head-name">${hubName ? hubName.html : esc(name)}</span>${sum ? `<span class="wk-head-sub">${sum}</span>` : ''}</span>${chips(name, node.kind === 'repo')}${count}`;
}

/* The tree as markup, and the pieces of it that are redrawn alone: `cells` maps a row's or header's key to its own html. */
function workTreeHtml(items, cells, rowsByKey, folded) {
  return items.map(it => {
    if (it.row) {
      // A row can be in the list twice (a band and the tree): the cell is the row in its place.
      const cell = `row:${it.place}/${it.row.key}`;
      cells.set(cell, workItemHtml(it.row, it.place, !!it.named, null, it.of || null));
      rowsByKey.set(it.row.key, it.row);
      return cells.get(cell);
    }
    const isFolded = folded.has(it.key);
    cells.set(`head:${it.key}`, workHeadHtml(it, isFolded));
    const body = isFolded ? '' : `<div class="wk-body${it.head ? ' wk-kids' : ''}">${it.items.length ? workTreeHtml(it.items, cells, rowsByKey, folded) : it.empty ? `<div class="wk-empty">${esc(it.empty)}</div>` : ''}</div>`;
    if (!it.head) return `<section class="wk-group" data-wk-g="${esc(it.key)}"><div class="wk-head ${it.kind}" data-wk-head="${esc(it.key)}">${cells.get(`head:${it.key}`)}</div>${body}</section>`;
    // The hub's row is the group's head, drawn beside the fold button; the heading's own cell holds the button and the count (the stylesheet puts them either side of the row).
    const row = `row:tree/${it.head.key}`;
    cells.set(row, workItemHtml(it.head, 'tree', false, it.kind === 'parent' ? it.parent : null));
    rowsByKey.set(it.head.key, it.head);
    return `<section class="wk-group wk-hubgrp" data-wk-g="${esc(it.key)}"><div class="wk-hubhead"><div class="wk-head ${it.kind}" data-wk-head="${esc(it.key)}">${cells.get(`head:${it.key}`)}</div>${cells.get(row)}</div>${body}</section>`;
  }).join('');
}

/* What the list says when the organisation has nothing in it. */
const WORK_EMPTY_HTML = '<div class="wk-empty wk-empty-none"><span class="material-symbols-outlined" aria-hidden="true">inbox</span><span>この組織にはまだセッションがありません。<br>「依頼する」から始められます。</span></div>';
