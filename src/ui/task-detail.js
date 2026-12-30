/* ── The task detail: the pure half (src/ui/task-detail-view.js opens, draws and wires it) ────────────────────────────────────────
   One task as one dialog with a table of contents: 概要 (the request, the goal, the plan, the questions asked and how they were
   answered, what it does now), 変更 (the diff and the checks), 経過 (the timeline) and 詳細 (where it lives and how it was set up).
   These functions take the task and what surrounds it and return markup, touching neither the page, `state`, `nav` nor the network, so
   `src/ui/tests/task-detail.test.js` runs them under `node --test`. Everything that comes from the page arrives as an argument.
   Loaded after question-card.js (`qcIcon`) and after util.js (`esc`, `md`, `when`, `ago`, `kindOf`, `DECISION`, `decisionLabel`,
   `handoffText`), decide.js (`gateRef`, the review and check cards), gate-evidence.js (`gateFocusLine`), board.js (`DONE_WHEN`,
   `STOP_AT`) and task-view.js (`timelineHtml`, `diffCardHtml`, `filesTableHtml`, `issueNumberOf`, `prRefNumber`): they are called, not
   read, when the page loads. Nothing here answers a gate: questions are answered over the terminal and in the TODO. */

const TD_ICON = qcIcon;

/* The frame of a dialog with a table of contents. It knows nothing about tasks, so another dialog can use it. `groups` are
   [{ key, icon, label, html }], `html` being markup the caller has built; `sub` is the strings of the line over the title, joined by
   ` · `; `now` is one line under the title, left out when empty; `lead` is markup the caller has built that goes at the top of the content,
   over the first group, with no entry in the table of contents (the 担当者 block); `idPrefix` keeps the ids of two such dialogs apart.
   Returns the head and the body for `dialogStack.push`. */
function tocDialogHtml({ sub = [], title = '', now = '', groups = [], idPrefix = 'td', lead = '' }) {
  const line = (sub || []).filter(Boolean).join(' · ');
  const head = `${line ? `<div class="qd-sub">${esc(line)}</div>` : ''}<h2 class="qd-title">${esc(title)}</h2>`
    + (now ? `<p class="td-now">${TD_ICON('schedule')}<span>${esc(now)}</span></p>` : '');
  const toc = groups.map((g, i) =>
    `<button type="button" data-td-go="${esc(g.key)}"${i === 0 ? ' aria-current="location"' : ''}>${TD_ICON(g.icon)}<span>${esc(g.label)}</span></button>`).join('');
  const sections = groups.map(g => {
    const id = `${idPrefix}-title-${g.key}`;
    return `<section class="td-group" data-td-group="${esc(g.key)}" aria-labelledby="${esc(id)}" tabindex="-1">`
      + `<h3 class="td-group-title" id="${esc(id)}">${TD_ICON(g.icon)}<span>${esc(g.label)}</span></h3>${g.html}</section>`;
  }).join('');
  return { head, body: `<div class="td-split"><nav class="td-toc" aria-label="目次">${toc}</nav><div class="td-content">${lead}${sections}</div></div>` };
}

/* The index of the group the table of contents marks: the last whose top is at or above the top of the view (plus `offset`, so a
   heading just under the edge counts). At the very end of the scroll it is the last, for a short last group never reaches the top. */
function tocActiveKey(tops, scrollTop, clientHeight, scrollHeight, offset = 40) {
  if (!tops.length) return 0;
  if (scrollTop > 0 && scrollTop + clientHeight >= scrollHeight - 2) return tops.length - 1;
  let at = 0;
  tops.forEach((top, i) => { if (top <= scrollTop + offset) at = i; });
  return at;
}

/* ── the head ── */

/* The line over the title: the repository, the Issue, the PR and the phase; what the task does not have is left out. */
function taskDetailSub(task, { repo = '', phase = '' } = {}) {
  const issue = task.issueUrl ? issueNumberOf(task.issueUrl) : '';
  const pr = task.pr ? prRefNumber(task.pr) : '';
  return [repo, issue ? `Issue #${issue}` : '', pr ? `PR #${pr}` : '', phase].filter(Boolean);
}

/* What the task is waiting for or doing, in one line. `waiting` are the gates asking a person, oldest first; `worker` the task's worker
   when there is one; `phaseMins` how long it has been in its phase; `prNote` what the PR waits on. */
function taskDetailNowText(task, { waiting = [], worker = null, phaseMins = null, prNote = '' } = {}) {
  if (waiting.length === 1) {
    const g = waiting[0];
    return g.kind === 'dispatch' ? '着手確認を待っています' : `「${kindOf(g.kind)[0]}」を待っています`;
  }
  if (waiting.length > 1) return `確認待ちが ${waiting.length} 件あります（${waiting.map(g => kindOf(g.kind)[0]).join('・')}）`;
  if (worker?.present && worker.phase) {
    return `worker は${PHASE_LABEL[worker.phase] || worker.phase}${phaseMins != null ? `（${minutesLabel(phaseMins)}前から）` : ''}`;
  }
  if (task.status === 'done') return '完了しました';
  if (task.status === 'cancelled') return '取り消しました';
  if (task.status === 'pr' && prNote) return prNote;
  if (task.status === 'backlog' || task.status === 'queued') return '着手前です';
  return '';
}

/* ── 概要 ── */

const tdRow = (icon, label, inner) => `<div class="td-row"><h4>${TD_ICON(icon)}<span>${esc(label)}</span></h4><div>${inner}</div></div>`;
const tdMuted = text => `<div class="tp-muted">${esc(text)}</div>`;

/* How an answered gate was answered, as text: the choice picked, what the points of a read-through sent, or the decision. */
function taskDetailPickText(g) {
  if (g.handoff) return handoffText(g.handoff);
  if (g.choice) return (g.choices || []).find(c => c.id === g.choice)?.label || g.choice;
  return DECISION_LABEL[g.decision] ? decisionLabel(g.decision, g.kind) : DECISION[g.decision] || g.decision;
}

/* The other ways it could have been answered: the choices not picked, or for a gate with none, the other options. */
function taskDetailOthers(g) {
  if ((g.choices || []).length) return g.choices.filter(c => c.id !== g.choice).map(c => c.label);
  return (g.options || []).filter(o => o !== g.decision && o !== 'close').map(o => decisionLabel(o, g.kind));
}

/* The question of a gate in a line. */
const tdQuestionOf = g => gateFocusLine(g.focus) || g.title || '';

function tdKindChip(kind) {
  const [label, color] = kindOf(kind);
  return `<span class="qc-kind"><i style="background:${esc(color)}"></i>${esc(label)}</span>`;
}

/* One question that was asked and answered. */
function tdAnswerHtml(g) {
  const others = taskDetailOthers(g);
  return '<div class="td-qa">'
    + `<div class="td-qa-head"><span class="td-qa-at" title="${esc(ago(g.answeredAt))}">${esc(when(g.answeredAt))}</span>${tdKindChip(g.kind)}</div>`
    + `<div class="td-qa-q">${esc(tdQuestionOf(g))}</div>`
    + '<div class="td-qa-body">'
    + `<div class="td-qa-pick">${TD_ICON('check')}<span>${esc(taskDetailPickText(g))}</span></div>`
    + (others.length ? `<div class="td-qa-others">ほかの選択肢: ${esc(others.join(' / '))}</div>` : '')
    + (g.comment ? (g.handoff ? handoffDetailsHtml(g.comment) : `<div class="qc-quote td-qa-comment">${esc(g.comment)}</div>`) : '')
    + `<button type="button" class="btn-m3-text td-qa-card" data-td-card="${esc(gateRef(g))}">そのときのカード</button>`
    + '</div></div>';
}

/* The plan's steps, and where the plan stands. Steps are plain text, as the panel draws them. */
function tdPlanHtml(plan, waiting) {
  const steps = plan.steps || [];
  let h = steps.length
    ? `<ol class="td-steps">${steps.map(x => `<li>${esc(x.text)}${x.detail ? `<div class="tp-muted">${esc(x.detail)}</div>` : ''}</li>`).join('')}</ol>`
    : `<div>${esc(plan.title || '')}</div>${tdMuted('手順は書かれていません')}`;
  // The task's own plan says where it stands itself (`approval`: [mark, text]); a gate's is read from the gate.
  const status = plan.approval ? plan.approval[1] : waiting ? '承認待ち'
    : ['approve', 'choice'].includes(plan.decision) ? `承認済み（${when(plan.answeredAt)}）`
    : plan.decision === 'changes' ? '差し戻し済み' : '';
  if (status) h += tdMuted(status);
  return h;
}

/* The report of a task that has no plan: the latest result gate's sections, or its body. */
function tdFoundHtml(result) {
  if ((result.sections || []).length) return result.sections.map(s => `<h5>${esc(s.heading)}</h5><div class="body">${md(s.body)}</div>`).join('');
  return result.body ? `<div class="body">${md(result.body)}</div>` : '';
}

/* The questions of a task that were asked and answered, oldest answer first: the gates that did ask a person (`wait` is not false), are
   not waiting now and carry a decision. The 質問と回答 row and the panel of 「いまの仕事」's strip (qa-side.js) both list these. */
function tdAnsweredOf(all, isWaiting) {
  return all.filter(g => g.wait !== false && !isWaiting(g) && g.decision)
    .sort((a, b) => (a.answeredAt || '').localeCompare(b.answeredAt || ''));
}

/* The 概要 group. `all` is every gate of the task, oldest first. `ctx`: isWaiting(g), plan (the plan gate shown, or null), issueNumber,
   nowText, waiting (the gates asking a person now, oldest first). A row with nothing to say is left out, except 依頼, 質問と回答 and いま. */
function taskOverviewHtml(task, all, ctx = {}) {
  const isWaiting = ctx.isWaiting || (() => false);
  const plan = ctx.plan || null;
  const waiting = ctx.waiting || [];
  const rows = [];
  // 依頼
  let req = task.body ? `<div class="qc-quote">${md(task.body)}</div>`
    : task.issueSnapshot?.title ? `<div class="qc-quote"><b>${esc(task.issueSnapshot.title)}</b></div>`
    : task.textOmitted ? '<span class="tp-muted">読み込み中…</span>'
    : '<span class="tp-muted">依頼文はありません</span>';
  if (task.issueSnapshot?.body) {
    req += `<div><button type="button" class="btn-m3-text" data-td-issue>${esc(ctx.issueNumber ? `Issue #${ctx.issueNumber} の本文` : 'Issue の本文')}</button></div>`;
  }
  rows.push(tdRow('person', '依頼', req));
  if (plan) {
    if (plan.goal) rows.push(tdRow('flag', 'ゴール', `<div class="body">${md(plan.goal)}</div>`));
    rows.push(tdRow('format_list_numbered', '計画', tdPlanHtml(plan, isWaiting(plan))));
  } else if (task.textOmitted) {
    rows.push(tdRow('format_list_numbered', '計画', '<span class="tp-muted">読み込み中…</span>'));
  } else {
    const result = [...all].reverse().find(g => g.kind === 'result');
    const found = result ? tdFoundHtml(result) : '';
    if (found) rows.push(tdRow('search', '調べたこと', found));
  }
  // 質問と回答
  const asked = tdAnsweredOf(all, isWaiting);
  rows.push(tdRow('forum', '質問と回答', asked.length ? asked.map(tdAnswerHtml).join('') : '<span class="tp-muted">まだありません</span>'));
  // いま
  let now = ctx.nowText ? `<div>${esc(ctx.nowText)}</div>` : '';
  for (const g of waiting) now += tdMuted(`「${kindOf(g.kind)[0]}」 ${tdQuestionOf(g)}`);
  if (waiting.length) now += tdMuted('答えるのは、ターミナルの上の質問か TODO からです');
  rows.push(tdRow('schedule', 'いま', now || '<span class="tp-muted">—</span>'));
  return rows.join('');
}

/* ── 変更（差分・動作確認） ── */

const TD_DIFF_MAX_LINE_CHARS = 2000;
const TD_DIFF_AUTO_OPEN_MAX_FILES = 8;
const TD_DIFF_AUTO_OPEN_MAX_LINES = 400;

/* Render a unified diff patch line as plain escaped HTML with visible control/BiDi chars and long-line clipping. */
function renderPlainDiffLine(raw, cls, maxLineChars) {
  let text = raw.replace(/\r$/, '');
  let clipped = false;
  if (text.length > maxLineChars) {
    text = text.slice(0, maxLineChars);
    clipped = true;
  }
  const vis = esc(visibleDiffText(text));
  return `<div class="${cls}">${vis || ' '}${clipped ? '<span class="td-diff-clip"> … (行が長いため省略)</span>' : ''}</div>`;
}

const TD_DIFF_HL_CACHE_MAX = 32;
const tdDiffHlCache = new Map();

function tdDiffHlCacheGet(key) {
  if (!tdDiffHlCache.has(key)) return null;
  const val = tdDiffHlCache.get(key);
  // Refresh LRU order.
  tdDiffHlCache.delete(key);
  tdDiffHlCache.set(key, val);
  return val;
}

function tdDiffHlCacheSet(key, val) {
  if (tdDiffHlCache.has(key)) tdDiffHlCache.delete(key);
  tdDiffHlCache.set(key, val);
  if (tdDiffHlCache.size > TD_DIFF_HL_CACHE_MAX) {
    const oldest = tdDiffHlCache.keys().next().value;
    tdDiffHlCache.delete(oldest);
  }
}

/* Render a unified diff patch with optional hunk-by-hunk syntax highlighting.
   Returns `{ html, highlighted }`; falls back to plain escaped text if highlighting is unavailable, over limits, or fails.
   Caches results by `(maxLineChars, lang, engine-present, patch)` so follow redraws and file toggles do not re-highlight unchanged patches. */
function renderLiveDiffWithMeta(patch, maxLineChars = TD_DIFF_MAX_LINE_CHARS, opts = null) {
  const src = String(patch ?? '');
  if (!src) return { html: '<div class="tp-muted">差分テキストはありません</div>', highlighted: false };
  const lang = opts?.lang ?? (opts?.path && typeof diffHighlightLang === 'function' ? diffHighlightLang(opts.path) : null);
  const engine = opts?.hljs ?? null;
  const cacheKey = lang && engine ? `${maxLineChars}\u0000${lang}\u0000${src}` : null;
  if (cacheKey) {
    const hit = tdDiffHlCacheGet(cacheKey);
    if (hit) return hit;
  }
  const lines = src.split('\n');
  if (lines[lines.length - 1] === '') lines.pop();

  const canHighlight = !!(
    lang
    && engine
    && typeof diffHighlightHunk === 'function'
    && typeof diffHighlightWithinLimits === 'function'
    && diffHighlightWithinLimits(lines, { maxLineChars })
  );

  let inHunk = false;
  const entries = lines.map(raw => {
    const clean = raw.replace(/\r$/, '');
    let cls = '';
    let kind = 'header';
    let sign = '';
    let text = clean;
    if (raw.startsWith('diff --git ')) {
      inHunk = false;
      cls = 'h';
    } else if (raw.startsWith('@@ ')) {
      inHunk = true;
      cls = 'h';
    } else if (!inHunk && (raw.startsWith('+++') || raw.startsWith('---'))) {
      cls = 'h';
    } else if (inHunk && raw.startsWith('+')) {
      cls = 'a';
      kind = 'add';
      sign = '+';
      text = clean.slice(1);
    } else if (inHunk && raw.startsWith('-')) {
      cls = 'd';
      kind = 'del';
      sign = '-';
      text = clean.slice(1);
    } else if (raw.startsWith('\\')) {
      cls = 'm';
      kind = 'meta';
    } else if (inHunk) {
      kind = 'ctx';
      if (clean.startsWith(' ')) {
        sign = ' ';
        text = clean.slice(1);
      }
    }
    return { raw, cls, kind, sign, text };
  });

  let hlByIdx = null;
  let highlighted = false;
  if (canHighlight) {
    hlByIdx = new Array(entries.length).fill(null);
    let i = 0;
    while (i < entries.length) {
      if (entries[i].kind === 'header') { i++; continue; }
      const start = i;
      const hunkLines = [];
      while (i < entries.length && entries[i].kind !== 'header') {
        hunkLines.push({ kind: entries[i].kind, text: entries[i].text });
        i++;
      }
      const res = diffHighlightHunk(hunkLines, lang, engine, { maxLineChars });
      if (res) {
        highlighted = true;
        for (let j = 0; j < res.length; j++) hlByIdx[start + j] = res[j];
      }
    }
  }

  const html = entries.map((e, i) => {
    const hl = hlByIdx ? hlByIdx[i] : null;
    if (hl != null && (e.kind === 'add' || e.kind === 'del' || e.kind === 'ctx')) {
      const signHtml = e.sign === '+' || e.sign === '-'
        ? `<span class="hl-sign">${e.sign}</span>`
        : e.sign;
      const body = `${signHtml}${hl}`;
      return `<div class="${e.cls ? `${e.cls} is-hl` : 'is-hl'}">${body || ' '}</div>`;
    }
    return renderPlainDiffLine(e.raw, e.cls, maxLineChars);
  }).join('');
  const out = { html, highlighted };
  if (cacheKey) tdDiffHlCacheSet(cacheKey, out);
  return out;
}

/* Render a unified diff patch with escaping, visible control/BiDi chars, long-line truncation, and optional syntax highlighting. */
function renderLiveDiff(patch, maxLineChars = TD_DIFF_MAX_LINE_CHARS, opts = null) {
  return renderLiveDiffWithMeta(patch, maxLineChars, opts).html;
}

const TD_DIFF_STATUS_LABEL = {
  added: '追加',
  deleted: '削除',
  modified: '変更',
  renamed: '名前変更',
  copied: 'コピー',
  typechange: '種別変更',
  unmerged: '競合',
  untracked: '新規',
};

const TD_DIFF_SCOPE_LABEL = {
  committed: 'コミット済み',
  uncommitted: '未コミット',
  both: '両方',
  untracked: '新規',
  pr: 'PR',
};

const TD_DIFF_MSG_MAP = {
  'the base branch is not in this repository': 'ベースブランチがこのリポジトリにありません',
  'no merge base with the base branch': 'ベースブランチとの共通祖先（merge-base）がありません',
  'no commit yet': 'まだコミットがありません',
  'no base branch is known': 'ベースブランチを特定できません',
  'worktree is no longer on disk': 'worktree はすでに削除されています',
  'worktree has unresolved merge or rebase conflicts': 'マージまたは rebase の競合が未解決です',
  'worktree is clean against base (showing pull request diff)': 'worktree に base との差分がないため、PR の差分を表示しています',
  'symlink (target not followed)': 'シンボリックリンクです（リンク先は読み取りません）',
  'not a regular file': '通常ファイルではないため表示できません',
  'file list or stats were truncated because the output exceeded the size limit': '出力がサイズ上限を超えたため、ファイル一覧または集計を省略しました',
  'pull request diff exceeded the size limit and was truncated': 'PR の差分がサイズ上限を超えたため省略しました',
  'untracked file preview is not supported on this platform': 'この環境では新規ファイルのプレビューに対応していません',
  'some untracked files were not line-counted': '一部の新規ファイルは上限により行数を数えていません',
};

/* Translate known server diff reason/notice strings into Japanese; unknown text is returned as-is. */
function tdDiffMessageText(msg) {
  const s = String(msg ?? '').trim();
  if (!s) return '';
  return s.split('; ').map(part => {
    if (TD_DIFF_MSG_MAP[part]) return TD_DIFF_MSG_MAP[part];
    let m = /^showing the first (\d+) of (\d+) changed files$/.exec(part);
    if (m) return `変更ファイル ${m[2]}件のうち先頭 ${m[1]}件を表示しています`;
    m = /^(?:diff|file) truncated at (\d+) KiB$/.exec(part);
    if (m) return `サイズ上限（${m[1]} KiB）を超えたため省略しました`;
    m = /^could not read pull request diff: (.+)$/.exec(part);
    if (m) return `PR の差分を取得できませんでした: ${m[1]}`;
    m = /^cannot read untracked file safely: (.+)$/.exec(part);
    if (m) return `新規ファイルを安全に読み取れませんでした: ${m[1]}`;
    return part;
  }).join(' / ');
}

function tdDiffIsGenerated(path) {
  return typeof prDiffIsGenerated === 'function' ? prDiffIsGenerated(path) : false;
}

/* One line saying where the live diff came from, against what base, and when it was read. */
function taskLiveDiffMetaText(summary) {
  if (!summary) return '';
  const parts = [];
  if (summary.source === 'worktree') {
    parts.push('worktree');
    if (summary.baseRef) parts.push(`${summary.baseRef} から`);
    else if (summary.base) parts.push(`${summary.base} から`);
    if (summary.head) parts.push(`HEAD ${summary.head}`);
    if (summary.detached) parts.push('detached HEAD');
  } else if (summary.source === 'pr') {
    const num = summary.pr ? prRefNumber(summary.pr) : '';
    parts.push(num ? `PR #${num}` : 'PR');
    if (summary.prSha) parts.push(summary.prSha.slice(0, 7));
  }
  if (summary.readAt) parts.push(`${when(summary.readAt)} 取得`);
  return parts.join(' · ');
}

function tdDiffFileRowHtml(f, { open = false, state = null, activeScope = '', hljs = null } = {}) {
  const pathText = visibleDiffText(f.path);
  const oldText = f.oldPath && f.oldPath !== f.path ? visibleDiffText(f.oldPath) : '';
  const statusLabel = TD_DIFF_STATUS_LABEL[f.status] || f.status;
  const scopeLabel = TD_DIFF_SCOPE_LABEL[f.scope] || '';
  const generated = tdDiffIsGenerated(f.path);
  const defaultScope = f.scope === 'untracked' ? 'untracked' : (f.scope === 'both' ? (activeScope || 'all') : (f.scope === 'committed' ? 'committed' : (f.scope === 'uncommitted' ? 'uncommitted' : 'all')));
  const chips = [
    `<span class="td-diff-chip td-st-${esc(f.status)}">${esc(statusLabel)}</span>`,
    scopeLabel && f.scope !== 'untracked' ? `<span class="td-diff-chip td-sc-${esc(f.scope)}">${esc(scopeLabel)}</span>` : '',
    f.staged ? '<span class="td-diff-chip">staged</span>' : '',
    f.unstaged ? '<span class="td-diff-chip">unstaged</span>' : '',
    f.conflicted ? '<span class="td-diff-chip td-warn">競合</span>' : '',
    f.binary ? '<span class="td-diff-chip">バイナリ</span>' : '',
    f.modeChange ? '<span class="td-diff-chip">権限変更</span>' : '',
    f.submodule ? '<span class="td-diff-chip">サブモジュール</span>' : '',
    generated ? '<span class="td-diff-chip">生成物</span>' : '',
  ].filter(Boolean).join('');

  let body = '';
  if (open) {
    let tabs = '';
    if (f.scope === 'both') {
      const cur = activeScope || 'all';
      tabs = '<div class="td-diff-scope-tabs" role="tablist" aria-label="表示範囲">'
        + [['all', '全体'], ['committed', 'コミット済み'], ['uncommitted', '未コミット']].map(([k, label]) =>
          `<button type="button" role="tab" aria-selected="${cur === k}" class="chip${cur === k ? ' good' : ''}" data-td-diff-scope-tab="${esc(k)}" data-td-diff-path="${esc(f.path)}">${label}</button>`).join('')
        + '</div>';
    }
    let content = '';
    if (!state || state.status === 'loading') {
      content = '<div class="tp-muted td-diff-pad">差分を読み込み中…</div>';
    } else if (state.status === 'error') {
      content = `<div class="tp-muted td-diff-pad td-diff-err">${esc(state.error || '差分を取得できませんでした')}</div>`;
    } else if (state.data) {
      const notice = state.data.notice ? `<div class="td-diff-note">${esc(visibleDiffText(tdDiffMessageText(state.data.notice)))}</div>` : '';
      if (state.data.binary) {
        content = `${notice}<div class="tp-muted td-diff-pad">バイナリファイルのため差分は表示しません</div>`;
      } else {
        const lang = typeof diffHighlightLang === 'function' ? diffHighlightLang(f.path) : null;
        const rendered = renderLiveDiffWithMeta(state.data.patch, TD_DIFF_MAX_LINE_CHARS, { lang, hljs });
        const cls = rendered.highlighted ? 'diff td-diff-patch is-hl' : 'diff td-diff-patch';
        const langAttr = lang ? ` data-td-diff-lang="${esc(lang)}"` : '';
        content = `${notice}<div class="${cls}"${langAttr}>${rendered.html}</div>`;
      }
    }
    body = `<div class="td-diff-file-body">${tabs}${content}</div>`;
  }

  return `<div class="td-diff-file${open ? ' is-open' : ''}">`
    + `<button type="button" class="td-diff-file-head" aria-expanded="${open}" data-td-diff-file="${esc(f.path)}" data-td-diff-scope="${esc(defaultScope)}">`
    + `${TD_ICON(open ? 'expand_more' : 'chevron_right')}`
    + `<span class="td-diff-path">${oldText ? `${esc(oldText)} → ` : ''}${esc(pathText)}</span>`
    + `<span class="td-diff-chips">${chips}</span>`
    + `<span class="td-diff-stat"><span class="a">+${f.add || 0}</span><span class="d">−${f.del || 0}</span></span>`
    + `</button>${body}</div>`;
}

/* The live diff container drawn inside 変更. `live` is { status, summary, error, open, files, scopes }. */
function taskLiveDiffHtml(live) {
  if (!live || live.status === 'idle') {
    return '<div class="td-live-diff" data-td-live-diff>'
      + '<div class="td-diff-bar"><button type="button" class="btn-m3-text" data-td-diff-reload>'
      + `${TD_ICON('refresh')}<span>差分を読み込む</span></button></div></div>`;
  }
  if (live.status === 'loading' && !live.summary) {
    return '<div class="td-live-diff" data-td-live-diff><div class="panel"><div class="empty-state">差分を読み込み中…</div></div></div>';
  }
  if (live.status === 'error' && !live.summary) {
    return '<div class="td-live-diff" data-td-live-diff><div class="panel">'
      + `<div class="td-diff-bar"><span class="td-diff-err">${esc(live.error || '差分を読み込めませんでした')}</span>`
      + `<button type="button" class="btn-m3-text" data-td-diff-reload>${TD_ICON('refresh')}<span>再読み込み</span></button></div>`
      + '</div></div>';
  }
  const s = live.summary;
  if (!s || s.source === 'none') {
    if (s?.reason) {
      return '<div class="td-live-diff" data-td-live-diff><div class="panel">'
        + `<div class="td-diff-bar"><span class="tp-muted">${esc(visibleDiffText(tdDiffMessageText(s.reason)))}</span>`
        + `<button type="button" class="btn-m3-text" data-td-diff-reload>${TD_ICON('refresh')}<span>再読み込み</span></button></div>`
        + '</div></div>';
    }
    return '';
  }
  const meta = taskLiveDiffMetaText(s);
  const files = s.files || [];
  let h = '<div class="panel td-live-diff" data-td-live-diff>';
  h += '<div class="td-diff-bar">'
    + `<div class="td-diff-meta"><b>${TD_ICON('difference')}<span>変更ファイル ${s.totalFiles ?? files.length}件</span></b>`
    + `<span class="td-diff-stat"><span class="a">+${s.totalAdd || 0}</span><span class="d">−${s.totalDel || 0}</span></span>`
    + (meta ? `<span class="tp-muted">${esc(meta)}</span>` : '')
    + '</div>'
    + `<button type="button" class="btn-m3-text" data-td-diff-reload${live.status === 'loading' ? ' disabled' : ''}>${TD_ICON('refresh')}<span>${live.status === 'loading' ? '読み込み中…' : '再読み込み'}</span></button>`
    + '</div>';
  if (s.conflict) h += '<div class="td-diff-note td-warn">マージまたは rebase の競合が未解決です</div>';
  if (s.reason) h += `<div class="td-diff-note">${esc(visibleDiffText(tdDiffMessageText(s.reason)))}</div>`;
  if (s.notice) h += `<div class="td-diff-note">${esc(visibleDiffText(tdDiffMessageText(s.notice)))}</div>`;
  if (!files.length) {
    h += '<div class="tp-muted td-diff-pad">差分はありません</div>';
  } else {
    const hasOpen = p => typeof live.open?.has === 'function' ? live.open.has(p) : false;
    const getFile = k => typeof live.files?.get === 'function' ? live.files.get(k) : null;
    const getScope = p => typeof live.scopes?.get === 'function' ? live.scopes.get(p) : '';
    const hljs = live.hljs ?? (typeof globalThis.hljs !== 'undefined' ? globalThis.hljs : null);
    h += '<div class="td-diff-list">' + files.map(f => {
      const open = hasOpen(f.path);
      const activeScope = getScope(f.path) || '';
      const key = `${f.path}\u0000${f.scope === 'untracked' ? 'untracked' : (activeScope || (f.scope === 'committed' || f.scope === 'uncommitted' ? f.scope : 'all'))}`;
      return tdDiffFileRowHtml(f, { open, state: getFile(key) || null, activeScope, hljs });
    }).join('') + '</div>';
  }
  return h + '</div>';
}

/* The panel's own cards for the review gate (`ctx.review`) and the check gate (`ctx.check`), under a line of facts. The cards carry the
   panel's 拡大 buttons and the like; the view half takes those out. */
function taskChangesHtml(task, all, ctx = {}) {
  const review = ctx.review || null;
  const check = ctx.check || null;
  const live = ctx.liveDiff || null;
  const pr = task.pr ? prRefNumber(task.pr) : '';
  const facts = [...(review?.facts || []), ...(pr ? [`PR #${pr}`] : [])];
  let h = facts.length ? `<div class="qc-chips">${facts.map(f => `<span class="qc-chip">${esc(f)}</span>`).join('')}</div>` : '';
  const hasLive = live && live.summary && live.summary.source !== 'none';
  if (live) h += taskLiveDiffHtml(live);
  if (review) {
    h += roundsCardHtml(review) + findingsCardHtml(review);
    if (hasLive) {
      if (review.diff) {
        h += `<details class="panel td-worker-diff"><summary>ワーカーが記録した差分</summary>${filesTableHtml(review) + diffCardHtml(review)}</details>`;
      }
    } else {
      h += filesTableHtml(review) + diffCardHtml(review);
    }
  }
  if (check) {
    h += commandsCardHtml(check) + manualCardHtml(check);
    if (check.run) h += `<div class="panel"><h3>動かし方</h3><div class="diff"><div>${esc(check.run).split('\n').join('</div><div>')}</div></div></div>`;
  }
  return h || '<span class="tp-muted">まだ変更はありません</span>';
}

/* ── 経過 ── */

const taskHistoryHtml = (task, all) => timelineHtml(task, all);

/* ── 詳細 ── */

/* Which agents worked on the task, in order, when more than one did; a run of one agent is said once. */
function taskWorkedBy(task) {
  const names = [];
  for (const run of task.workedBy || []) if (run?.agent && run.agent !== names[names.length - 1]) names.push(run.agent);
  return names.length > 1 ? names.join(' → ') : '';
}

function taskDetailKvHtml(task, { agent = '', agentTip = '' } = {}) {
  const mono = v => `<span class="mono2">${esc(v)}</span>`;
  const rows = [];
  if (task.worktree) rows.push(['worktree', mono(task.worktree)]);
  if (task.branch) rows.push(['ブランチ', mono(task.branch) + (task.base ? esc(`（${task.base} から）`) : '')]);
  rows.push(['完了条件', esc(DONE_WHEN[task.doneWhen] || task.doneWhen || '—')]);
  rows.push(['止める所', esc(STOP_AT[task.stopAt || 'plan'] || task.stopAt || '—')]);
  if (task.instruction) rows.push(['申し送り', `<span class="td-pre">${esc(task.instruction)}</span>`]);
  if (agent) rows.push(['エージェント', agentTip && agentTip !== agent ? `<span title="${esc(agentTip)}">${esc(agent)}</span>` : esc(agent)]);
  const worked = taskWorkedBy(task);
  if (worked) rows.push(['担当したエージェント', esc(worked)]);
  rows.push(['タスクID', mono(task.id)]);
  rows.push(['作成', esc(`${when(task.createdAt)}（${ago(task.createdAt)}）`)]);
  return `<dl class="td-kv">${rows.map(([k, v]) => `<dt>${esc(k)}</dt><dd>${v}</dd>`).join('')}</dl>`;
}

/* ── the whole ── */

/* The four groups for `tocDialogHtml`. `ctx`: what `taskOverviewHtml` and `taskChangesHtml` take, and `agent`. */
function taskDetailGroups(task, all, ctx = {}) {
  return [
    { key: 'over', icon: 'description', label: '概要', html: taskOverviewHtml(task, all, ctx) },
    { key: 'change', icon: 'difference', label: '変更（差分・動作確認）', html: taskChangesHtml(task, all, ctx) },
    { key: 'log', icon: 'timeline', label: '経過', html: taskHistoryHtml(task, all) },
    { key: 'info', icon: 'info', label: '詳細', html: taskDetailKvHtml(task, { agent: ctx.agent, agentTip: ctx.agentTip }) },
  ];
}
