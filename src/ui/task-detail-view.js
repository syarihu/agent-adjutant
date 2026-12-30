/* ── The task detail in a dialog: the page's half (the markup is task-detail.js, the stack of dialogs is dialog-stack.js) ──────────
   Opened from 「タスク詳細」 in the heading over the middle terminal in 「いまの仕事」. It reads the task from the page, draws it with
   `tocDialogHtml`, follows the page's state while it is open, marks the entry of the table of contents that is on screen, and opens
   the Issue body and the card of a question as it was asked over it as further layers. Nothing in it answers a gate: the cards the
   panel draws are taken in with their buttons removed. Loaded after work-term-view.js and question-dialog.js. */

/* What the panel's renderers put in their markup that has nothing to do in a dialog that answers nothing: the 拡大 button, the picks of
   a gate, the controls of the panel's footer. (`data-open` is not here: the timeline's are turned into openers or text below.) */
const TASK_DETAIL_DROP = '[data-expand-open], [data-pick], [data-unpick], [data-record], [data-judge], [data-tp-gate], [data-fetch-issue], [data-add-child], [data-gate], .decide, .gate-comment, [data-act], .pick[data-choice], [data-qc-ide], [data-ide], [data-focus]';

/* The detail that is open: { key, board, slug, id, task (as last drawn), head, body (as drawn), gone }. */
let taskDetail = null;
/* On-demand diff state for the open task detail dialog. Never fetched on the regular poll. */
let taskDetailDiff = null;
/* On-demand highlight.js loader. Silent on failure so plain diffs stay without errors. */
let highlightLoading = null;
let highlightRetryAfter = 0;

function loadHighlightJs(base = BASE) {
  if (typeof window !== 'undefined' && window.hljs) return Promise.resolve(window.hljs);
  if (highlightLoading) return highlightLoading;
  if (Date.now() < highlightRetryAfter) return Promise.resolve(null);
  highlightLoading = new Promise(resolve => {
    const script = document.createElement('script');
    script.src = `${base}/vendor/highlight.js?token=${encodeURIComponent(TOKEN)}`;
    script.onload = () => {
      highlightRetryAfter = 0;
      resolve(window.hljs || null);
    };
    script.onerror = () => {
      script.remove();
      highlightLoading = null;
      highlightRetryAfter = Date.now() + 60_000;
      resolve(null);
    };
    document.head.appendChild(script);
  });
  return highlightLoading;
}

function selectionIntersectsNode(node) {
  const sel = typeof window !== 'undefined' ? window.getSelection?.() : null;
  if (!sel || sel.isCollapsed || !sel.rangeCount || !node) return false;
  for (let i = 0; i < sel.rangeCount; i++) {
    if (sel.getRangeAt(i).intersectsNode(node)) return true;
  }
  return false;
}

/* Upgrade open plain diff patches in place after highlight.js finishes loading.
   Preserves open files, scroll positions, focus and any active text selection. */
function upgradeLiveDiffHighlighting(originKey) {
  if (!taskDetail || taskDetail.key !== originKey || taskDetailDiff?.key !== originKey) return;
  if (!dialogStack.isOpen() || !window.hljs) return;
  const layer = taskDetailLayer();
  if (!layer || layer.hidden) return;
  const slot = layer.querySelector('[data-td-live-diff]');
  if (!slot) return;
  const diff = taskDetailDiff;
  const summaryFiles = Array.isArray(diff.summary?.files) ? diff.summary.files : [];
  const fileMetaByPath = new Map(summaryFiles.map(f => [f.path, f]));
  for (const patch of slot.querySelectorAll('.td-diff-patch[data-td-diff-lang]:not(.is-hl)')) {
    if (selectionIntersectsNode(patch)) continue;
    const path = patch.closest('.td-diff-file')?.querySelector('[data-td-diff-file]')?.dataset?.tdDiffFile;
    if (!path) continue;
    const f = fileMetaByPath.get(path);
    const activeScope = diff.scopes.get(path) || '';
    const scope = f ? taskDetailDiffDefaultScope(f, activeScope) : (activeScope || 'all');
    const cached = diff.files.get(taskDetailDiffCacheKey(path, scope));
    if (!cached || cached.status !== 'ok' || !cached.data || cached.data.binary) continue;
    const lang = patch.dataset.tdDiffLang;
    const rendered = renderLiveDiffWithMeta(cached.data.patch, TD_DIFF_MAX_LINE_CHARS, { lang, hljs: window.hljs });
    if (!rendered.highlighted) continue;
    const prevLeft = patch.scrollLeft;
    patch.innerHTML = rendered.html;
    patch.classList.add('is-hl');
    patch.scrollLeft = prevLeft;
  }
}

function maybeLoadHighlightForDiff(originKey, base) {
  if (typeof window !== 'undefined' && window.hljs) return;
  const diff = taskDetailDiff;
  if (!diff || diff.key !== originKey || !diff.open.size) return;
  const summaryFiles = Array.isArray(diff.summary?.files) ? diff.summary.files : [];
  let needed = false;
  for (const f of summaryFiles) {
    if (!diff.open.has(f.path) || f.binary) continue;
    if (typeof diffHighlightLang !== 'function' || !diffHighlightLang(f.path)) continue;
    const scope = taskDetailDiffDefaultScope(f, diff.scopes.get(f.path) || '');
    const cached = diff.files.get(taskDetailDiffCacheKey(f.path, scope));
    if (cached?.status === 'ok' && typeof cached.data?.patch === 'string' && !cached.data.binary) {
      const lines = cached.data.patch.split('\n');
      if (lines[lines.length - 1] === '') lines.pop();
      if (diffHighlightWithinLimits(lines, { maxLineChars: TD_DIFF_MAX_LINE_CHARS })) {
        needed = true;
        break;
      }
    }
  }
  if (!needed) return;
  void loadHighlightJs(base).then(engine => {
    if (engine) upgradeLiveDiffHighlighting(originKey);
  });
}

function resetTaskDetailDiff() {
  taskDetailDiff = null;
}

function ensureTaskDetailDiff(key) {
  if (!taskDetailDiff || taskDetailDiff.key !== key) {
    taskDetailDiff = {
      key,
      reqSeq: 0,
      status: 'idle',
      summary: null,
      error: null,
      open: new Set(),
      files: new Map(),
      scopes: new Map(),
      fileSeqs: new Map(),
    };
  }
  return taskDetailDiff;
}

function taskDetailDiffCacheKey(path, scope) {
  return `${path}\u0000${scope}`;
}

function taskDetailDiffDefaultScope(file, activeScope = '') {
  if (file.scope === 'untracked') return 'untracked';
  if (file.scope === 'both') return activeScope || 'all';
  if (file.scope === 'committed' || file.scope === 'uncommitted') return file.scope;
  return 'all';
}

function captureLiveDiffScroll(root) {
  const saved = new Map();
  if (!root) return saved;
  for (const patch of root.querySelectorAll('.td-diff-patch')) {
    const file = patch.closest('.td-diff-file')?.querySelector('[data-td-diff-file]')?.dataset?.tdDiffFile;
    if (file != null && patch.scrollLeft > 0) saved.set(file, patch.scrollLeft);
  }
  return saved;
}

function restoreLiveDiffScroll(root, saved) {
  if (!root || !saved?.size) return;
  for (const patch of root.querySelectorAll('.td-diff-patch')) {
    const file = patch.closest('.td-diff-file')?.querySelector('[data-td-diff-file]')?.dataset?.tdDiffFile;
    if (file != null && saved.has(file)) patch.scrollLeft = saved.get(file);
  }
}

function rerenderTaskDetailLiveDiff(originKey) {
  if (!taskDetail || taskDetail.key !== originKey || !dialogStack.isOpen()) return;
  const layer = taskDetailLayer();
  if (!layer || layer.hidden) return;
  const body = layer.querySelector('.qd-body');
  const prevTop = body ? body.scrollTop : 0;
  const slot = layer.querySelector('[data-td-live-diff]');
  const patchScrolls = captureLiveDiffScroll(slot);
  const active = document.activeElement;
  let focusSel = null;
  if (slot && active && slot.contains(active)) {
    if (active.matches('[data-td-diff-reload]')) focusSel = '[data-td-diff-reload]';
    else if (active.matches('[data-td-diff-file]')) focusSel = `[data-td-diff-file="${CSS.escape(active.dataset.tdDiffFile || '')}"]`;
    else if (active.matches('[data-td-diff-scope-tab]')) focusSel = `[data-td-diff-scope-tab="${CSS.escape(active.dataset.tdDiffScopeTab || '')}"][data-td-diff-path="${CSS.escape(active.dataset.tdDiffPath || '')}"]`;
  }
  const html = taskLiveDiffHtml(taskDetailDiff?.key === originKey ? taskDetailDiff : null);
  if (slot && html) {
    const tpl = document.createElement('template');
    tpl.innerHTML = html;
    const next = tpl.content.firstElementChild;
    if (next) {
      slot.replaceWith(next);
      restoreLiveDiffScroll(next, patchScrolls);
      if (body) body.scrollTop = prevTop;
      if (focusSel) next.querySelector(focusSel)?.focus({ preventScroll: true });
      maybeLoadHighlightForDiff(originKey, baseOf(taskDetail.task));
      return;
    }
  }
  tocRedraw(layer, taskDetail, taskDetailParts(taskDetail.task, taskDetail.pick));
  maybeLoadHighlightForDiff(originKey, baseOf(taskDetail.task));
}

async function loadTaskDetailFileDiff(info, path, scope) {
  const originKey = info.key;
  const diff = ensureTaskDetailDiff(originKey);
  const reloadSeq = diff.reqSeq;
  const ck = taskDetailDiffCacheKey(path, scope);
  const seq = (diff.fileSeqs.get(ck) || 0) + 1;
  diff.fileSeqs.set(ck, seq);
  diff.files.set(ck, { status: 'loading', data: null, error: null });
  rerenderTaskDetailLiveDiff(originKey);
  const query = `?path=${encodeURIComponent(path)}&scope=${encodeURIComponent(scope)}`;
  try {
    const data = await boardApi(baseOf(info.task), `/api/tasks/${encodeURIComponent(info.id)}/diff${query}`);
    if (!dialogStack.isOpen() || taskDetail?.key !== originKey || taskDetailDiff !== diff) return;
    if (diff.reqSeq !== reloadSeq || diff.fileSeqs.get(ck) !== seq) return;
    diff.files.set(ck, { status: 'ok', data, error: null });
  } catch (err) {
    if (!dialogStack.isOpen() || taskDetail?.key !== originKey || taskDetailDiff !== diff) return;
    if (diff.reqSeq !== reloadSeq || diff.fileSeqs.get(ck) !== seq) return;
    diff.files.set(ck, { status: 'error', data: null, error: err?.message || String(err) });
  }
  rerenderTaskDetailLiveDiff(originKey);
}

async function loadTaskDetailDiff(info, { force = false } = {}) {
  if (!info || !dialogStack.isOpen()) return;
  const originKey = info.key;
  const diff = ensureTaskDetailDiff(originKey);
  if (!force && (diff.status === 'loading' || diff.status === 'ok')) return;
  const seq = ++diff.reqSeq;
  diff.status = 'loading';
  diff.error = null;
  if (force) {
    diff.open.clear();
    diff.files.clear();
    diff.scopes.clear();
  }
  rerenderTaskDetailLiveDiff(originKey);
  try {
    const summary = await boardApi(baseOf(info.task), `/api/tasks/${encodeURIComponent(info.id)}/diff`);
    if (!dialogStack.isOpen() || taskDetail?.key !== originKey || taskDetailDiff !== diff) return;
    if (diff.reqSeq !== seq) return;
    diff.summary = summary;
    diff.status = 'ok';
    diff.error = null;
    // Cache inline patches returned with PR summaries so opening PR files never re-runs `gh pr diff`.
    const files = Array.isArray(summary?.files) ? summary.files : [];
    for (const f of files) {
      if (typeof f.patch === 'string') {
        const scope = taskDetailDiffDefaultScope(f);
        const ck = taskDetailDiffCacheKey(f.path, scope);
        diff.files.set(ck, {
          status: 'ok',
          error: null,
          data: {
            source: summary.source || 'pr',
            path: f.path,
            scope,
            patch: f.patch,
            binary: !!f.binary,
            modeChange: !!f.modeChange,
            submodule: !!f.submodule,
            truncated: !!f.truncated,
            notice: f.truncated ? 'diff truncated at 256 KiB' : null,
          },
        });
      }
    }
    // Small diffs auto-open non-generated, non-binary files for convenience.
    const totalLines = (summary?.totalAdd || 0) + (summary?.totalDel || 0);
    if (files.length > 0 && files.length <= TD_DIFF_AUTO_OPEN_MAX_FILES && totalLines <= TD_DIFF_AUTO_OPEN_MAX_LINES) {
      for (const f of files) {
        if (f.binary || f.conflicted || tdDiffIsGenerated(f.path)) continue;
        const scope = taskDetailDiffDefaultScope(f);
        const ck = taskDetailDiffCacheKey(f.path, scope);
        diff.open.add(f.path);
        if (!diff.files.has(ck)) {
          void loadTaskDetailFileDiff(info, f.path, scope);
        }
      }
    }
  } catch (err) {
    if (!dialogStack.isOpen() || taskDetail?.key !== originKey || taskDetailDiff !== diff) return;
    if (diff.reqSeq !== seq) return;
    diff.status = 'error';
    diff.error = err?.message || String(err);
  }
  rerenderTaskDetailLiveDiff(originKey);
}
/* The entry of the table of contents the person chose, by layer key, until they scroll by hand. Any `.td-layer` (the task detail,
   a parent's detail in work-term-view.js) keeps its own. */
const tocPinned = new Map();
/* Deferred redraws while a selection intersects a diff patch, keyed by layer key. */
const tocDeferredRedraws = new Map();
let tocSelectionWatch = false;

function selectionIntersectsAnyPatch(root) {
  if (!root) return false;
  const sel = typeof window !== 'undefined' ? window.getSelection?.() : null;
  if (!sel || sel.isCollapsed || !sel.rangeCount) return false;
  for (const patch of root.querySelectorAll('.td-diff-patch')) {
    if (selectionIntersectsNode(patch)) return true;
  }
  return false;
}

function flushDeferredTocRedraws() {
  for (const [key, entry] of tocDeferredRedraws) {
    if (!entry.layer.isConnected || entry.layer.hidden) {
      tocDeferredRedraws.delete(key);
      continue;
    }
    const body = entry.layer.querySelector('.qd-body');
    if (selectionIntersectsAnyPatch(body)) continue;
    tocDeferredRedraws.delete(key);
    tocRedraw(entry.layer, entry.info, entry.parts);
  }
  if (!tocDeferredRedraws.size && tocSelectionWatch && typeof document !== 'undefined') {
    document.removeEventListener('selectionchange', flushDeferredTocRedraws);
    tocSelectionWatch = false;
  }
}

function deferTocRedraw(layer, info, parts) {
  tocDeferredRedraws.set(info.key, { layer, info, parts });
  if (!tocSelectionWatch && typeof document !== 'undefined') {
    document.addEventListener('selectionchange', flushDeferredTocRedraws);
    tocSelectionWatch = true;
  }
}
/* The cards of the questions that are open over a detail, by layer key: the gate as it was. */
const taskDetailCards = new Map();

/* The markup as the dialog shows it: the panel's renderers cleaned of what answers, the timeline's gate titles turned into the opener
   of the card they were, or plain text. `byId` is the task's gates by id. `frame` false leaves the frame's own ids alone (a card has
   none to keep). */
function taskDetailClean(html, byId, frame = true) {
  const tpl = document.createElement('template');
  tpl.innerHTML = html;
  const root = tpl.content;
  root.querySelectorAll(TASK_DETAIL_DROP).forEach(x => x.remove());
  root.querySelectorAll('input, textarea, select').forEach(x => { x.disabled = true; });
  // The ids the panel's renderers made belong to the panel; the frame's own (the group titles) are kept.
  root.querySelectorAll('[id], [for], [aria-labelledby], [aria-controls]').forEach(x => {
    if (frame && x.matches('.td-group, .td-group-title')) return;
    for (const a of ['id', 'for', 'aria-labelledby', 'aria-controls']) x.removeAttribute(a);
  });
  root.querySelectorAll('[data-open]').forEach(b => {
    const g = byId.get(b.dataset.open);
    if (g && g.wait !== false && g.decision) {
      b.removeAttribute('data-open');
      b.dataset.tdCard = gateRef(g);
      b.title = 'そのときのカードを開く';
    } else b.replaceWith(document.createTextNode(b.textContent));
  });
  const box = document.createElement('div');
  box.append(root);
  return box.innerHTML;
}

/* The plan the 概要 shows: the task's own plan when it has one, and then nothing of a gate: its content, and where it stands
   (`approval`, from `planApprovalOf` like the panel's, never from whichever gate happens to be shown), so it cannot contradict
   the overview. Else the plan gate shown, as before. A plan record that was picked (`picked`: from a chip or a link) is shown as it
   is, as the panel shows the gate picked, unless it is the one that wrote the task's plan. */
function detailPlanOf(task, gate, all, picked = false) {
  if (!task.plan || (picked && gate && task.plan.gate !== gate.id)) return gate;
  const { problem, goal, steps, decided, unsure } = task.plan;
  return { id: '', kind: 'plan', title: '計画', problem, goal, steps, decided, unsure, approval: planApprovalOf(task, all) };
}

/* The head and the body of the detail of `task`, as the page has it now. `pick` is the record shown in a group instead of the one it
   would choose ({ overview | review | check: gate id }), as the panel's tabs keep a pick. */
function taskDetailParts(task, pick = {}) {
  task = withText(task);
  const all = gatesOf(task);
  const isWait = g => isWaiting(g);
  const waiting = all.filter(g => g.wait !== false && isWait(g));
  const board = boards.find(b => b.slug === (task._slug || nav.board));
  const worker = workerOf(task);
  const own = sessionOfTask(task);
  const nowText = taskDetailNowText(task, {
    waiting, worker, phaseMins: worker ? phaseMinutes(worker) : null, prNote: task.pr ? prNoteOf(task) : '',
  });
  const ctx = {
    isWaiting: isWait,
    plan: detailPlanOf(task, gateShownIn(task, 'overview', all, pick), all, !!pick.overview && all.some(g => g.id === pick.overview)),
    issueNumber: task.issueUrl ? issueNumberOf(task.issueUrl) : '',
    nowText,
    waiting,
    review: gateForTab(task, 'review', all, pick),
    check: gateForTab(task, 'check', all, pick),
    liveDiff: taskDetailDiff?.key === `detail:${nav.board}/${task.id}` ? taskDetailDiff : { status: 'idle' },
    // What the record asks for says it until a session does.
    agent: sessionAgentLabel(own) || task.agent || '',
    agentTip: sessionAgentTip(own),
  };
  const key = `detail:${nav.board}/${task.id}`;
  const frame = tocDialogHtml({
    lead: personaAssigneeHtml(task.persona, {
      nwo: board?.nwo || stateNow()?.repo || '', token: TOKEN, open: personaOpenKeys.has(key),
      // On the card itself: from the response that supplied it, so never older than its persona.
      character: typeof task.personaCharacter === 'string' ? task.personaCharacter : '',
      history: true,
    }),
    sub: taskDetailSub(task, { repo: workRepoName(board?.nwo || ''), phase: agentLabel(agentColOf(task)) }),
    title: task.title || task.id,
    now: nowText,
    groups: taskDetailGroups(task, all, ctx),
    idPrefix: 'td',
  });
  return { head: frame.head, body: taskDetailClean(frame.body, new Map(all.map(g => [g.id, g]))) };
}

/* The `<details>` of `root` by a key that survives a redraw: the text of its own summary, and how many before it had the same. */
function taskDetailFolds(root) {
  const seen = new Map();
  return new Map([...root.querySelectorAll('details')].map(d => {
    const text = d.querySelector(':scope > summary')?.textContent || '';
    const n = seen.get(text) || 0;
    seen.set(text, n + 1);
    return [`${n}\u0000${text}`, d];
  }));
}

const taskDetailLayer = () => (taskDetail ? dialogStack.layerEl(taskDetail.key) : null);

/* The entry of the table of contents that is current: the one for `key`. */
function tocMark(layer, key) {
  layer.querySelectorAll('[data-td-go]').forEach(b => {
    if (b.dataset.tdGo === key) b.setAttribute('aria-current', 'location'); else b.removeAttribute('aria-current');
  });
}

/* The entry that is current by where the body is scrolled to. */
function tocSpy(layer) {
  const body = layer.querySelector('.qd-body');
  const groups = [...body.querySelectorAll('[data-td-group]')];
  if (!groups.length) return;
  const top = body.getBoundingClientRect().top;
  const tops = groups.map(g => g.getBoundingClientRect().top - top + body.scrollTop);
  tocMark(layer, groups[tocActiveKey(tops, body.scrollTop, body.clientHeight, body.scrollHeight)].dataset.tdGroup);
}

/* Marks the entry that is on screen as the body of a `.td-layer` scrolls, until the person chooses one (the click handler below) and
   scrolls by hand again. Called once, when the layer is pushed. */
function tocWire(layer) {
  const key = layer.dataset.qdKey;
  const scroller = layer.querySelector('.qd-body');
  // The person scrolling by hand takes the choice back from the entry they clicked.
  const release = () => { tocPinned.delete(key); };
  scroller.addEventListener('wheel', release, { passive: true });
  scroller.addEventListener('touchmove', release, { passive: true });
  // A drag on the scrollbar has the body itself as its target.
  scroller.addEventListener('pointerdown', e => { if (e.target === scroller) release(); });
  scroller.addEventListener('keydown', e => { if (e.key !== 'Tab') release(); });
  let queued = false;
  scroller.addEventListener('scroll', () => {
    if (queued || tocPinned.has(key)) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      if (!tocPinned.has(key) && layer.isConnected && !layer.hidden) tocSpy(layer);
    });
  }, { passive: true });
}

/* A `.td-layer` drawn again with `parts` ({ head, body }) as its dialog's `info` ({ key, head, body }) had them: keeping where it was
   scrolled to, which entry is current and which sections were open, and not while the focus is in something of the body other than the
   body itself or the table of contents. */
function tocRedraw(layer, info, parts) {
  const body = layer.querySelector('.qd-body');
  if (parts.head === info.head && parts.body === info.body) {
    // Nothing to draw, but a layer that was under another one measures its text only now that it is shown.
    personaMoreWire(body);
    return;
  }
  const active = document.activeElement;
  const inside = active !== body && body.contains(active);
  const calm = inside && active.matches('[data-td-go], [data-td-group]');
  if (inside && !calm) return;
  // Do not wipe a user's active selection inside a diff patch during a follow redraw.
  if (selectionIntersectsAnyPatch(body)) {
    deferTocRedraw(layer, info, parts);
    return;
  }
  tocDeferredRedraws.delete(info.key);
  const top = body.scrollTop;
  const current = layer.querySelector('[data-td-go][aria-current]')?.dataset.tdGo;
  const focusKey = calm ? (active.dataset.tdGo ?? active.dataset.tdGroup) : null;
  const focusWas = calm ? (active.matches('[data-td-go]') ? 'go' : 'group') : '';
  // The heading names the dialog (dialog-stack.js sets its id): a new one takes the id of the old.
  const main = layer.querySelector('.qd-head-main');
  const titleId = main.querySelector('h2')?.id;
  main.innerHTML = parts.head;
  if (titleId) main.querySelector('h2').id = titleId;
  // What was unfolded or folded by hand stays so: each fold is known by its summary and which of that summary it is, so one that
  // comes or goes does not move the others' state (only one with the very same summary, before it, would).
  const folds = taskDetailFolds(body);
  const patchScrolls = captureLiveDiffScroll(body);
  body.innerHTML = parts.body;
  for (const [key, d] of taskDetailFolds(body)) if (folds.has(key)) d.open = folds.get(key).open;
  restoreLiveDiffScroll(body, patchScrolls);
  body.scrollTop = top;
  personaMoreWire(body);
  if (current) tocMark(layer, current);
  // What was drawn can be taller or shorter now: the entry follows unless the person chose one.
  if (!tocPinned.has(info.key)) tocSpy(layer);
  if (focusKey != null) {
    body.querySelector(focusWas === 'go' ? `[data-td-go="${CSS.escape(focusKey)}"]` : `[data-td-group="${CSS.escape(focusKey)}"]`)?.focus({ preventScroll: true });
  }
  info.head = parts.head;
  info.body = parts.body;
}

/* The group of the dialog a tab of the old panel (or the address's `pane`) belongs to: the plan is in 概要, the diff and the check in
   変更, anything else (the history, a record of another kind) in 経過. */
const detailSectionOfPane = pane => pane === 'review' || pane === 'check' ? 'change' : pane === 'history' ? 'log' : 'over';

/* Brings the group `key` of `layer` to the top of the body and makes it the entry that is current, as pressing it in the table of
   contents does: it stays so until the person scrolls by hand. `smooth` false jumps, for a dialog that has only just opened. */
function tocGoTo(layer, key, smooth = true) {
  const body = layer.querySelector('.qd-body');
  const group = [...body.querySelectorAll('[data-td-group]')].find(x => x.dataset.tdGroup === key);
  if (!group) return false;
  const calm = !smooth || window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  tocPinned.set(layer.dataset.qdKey, key);
  tocMark(layer, key);
  group.scrollIntoView({ block: 'start', behavior: calm ? 'auto' : 'smooth' });
  group.focus({ preventScroll: true });
  return true;
}

/* The records judged in `section` of `task` are read once the dialog shows them, as the panel marks the ones of the tab it opens
   (task-panel.js), so their chips on the card stop saying 未読. */
function taskDetailSeen(task, section) {
  for (const g of gatesOf(task)) {
    if (g.wait !== false || detailSectionOfPane(paneOfGate(g)) !== section) continue;
    const r = liveRecordOf(task, g);
    // Their chips are changed where they are, not drawn again: the one pressed is what this dialog gives focus back to.
    if (r && isUnread(r)) { markSeen(gateRef(r)); showRecordRead(gateRef(r)); }
  }
}

/* `section` ('over', 'change', 'log' or 'info') is the group the dialog opens at, also when it is open already; none reads 概要, as the
   panel's first tab did. `recordId` is the record to show in its group (the one a chip was pressed for), kept across redraws; a later
   open of the same dialog with another one shows that one. */
function openTaskDetail(task, opener, section = null, recordId = null) {
  task = withText(task);
  const key = `detail:${nav.board}/${task.id}`;
  const fresh = !dialogStack.has(key);
  const picked = recordId ? gatesOf(task).find(g => g.id === recordId) : null;
  const tab = picked ? tabOfPane(paneOfGate(picked)) : null;
  if (fresh) {
    if (dialogStack.isOpen()) dialogStack.closeAll();
    const pick = tab ? { [tab]: recordId } : {};
    const { head, body } = taskDetailParts(task, pick);
    taskDetail = { key, board: nav.board, slug: task._slug || '', id: task.id, task, head, body, pick, gone: false };
    dialogStack.push({
      key, cls: 'td-layer', head, body, opener,
      onClose: layer => { tocPinned.delete(layer.key); tocDeferredRedraws.delete(layer.key); personaOpenKeys.delete(layer.key); if (taskDetail?.key === layer.key) { taskDetail = null; resetTaskDetailDiff(); } },
    });
    tocWire(dialogStack.layerEl(key));
    personaMoreWire(dialogStack.layerEl(key));
  }
  const layer = dialogStack.layerEl(key);
  if (!fresh && tab && taskDetail?.key === key && taskDetail.pick[tab] !== recordId) {
    taskDetail.pick = { ...taskDetail.pick, [tab]: recordId };
    taskDetail.task = task;
    if (layer && !layer.hidden) tocRedraw(layer, taskDetail, taskDetailParts(task, taskDetail.pick));
  }
  if (section && layer && !layer.hidden) tocGoTo(layer, section, !fresh);
  if (section === 'change' && taskDetail?.key === key) void loadTaskDetailDiff(taskDetail);
  taskDetailSeen(task, section || 'over');
}

/* The slug whose state the open task detail dialog needs, when not the page's own board. */
function taskDetailOwnerSlug() {
  if (!taskDetail || !dialogStack.isOpen() || taskDetail.gone || !taskDetail.slug) return null;
  if (taskDetail.slug === nav.board) return null;
  const isOwner = (state.hubTasks || []).some(t => t.ownerHub?.slug === taskDetail.slug);
  return isOwner ? taskDetail.slug : null;
}

function taskDetailFollow() {
  withPanelState(drawTaskDetailFollow);
}

/* The open detail as the page's state now has it. It is drawn again only when its markup changed, keeping where it was scrolled to
   and which entry is current, and not while the focus is in something of the body other than the body itself or the table of
   contents. A task the state no longer lists is marked once and left as it was. A detail of another board than the page's is left. */
function drawTaskDetailFollow() {
  const info = taskDetail;
  if (!info || !dialogStack.isOpen() || info.gone || nav.board !== info.board) return;
  const layer = taskDetailLayer();
  if (!layer) return;
  const rawTask = (stateNow().tasks || []).find(t => t.id === info.id && (!info.slug || t._slug === info.slug));
  if (!rawTask) {
    // A state not read yet lists nothing: not the task being gone.
    if (stateNow().now == null) return;
    info.gone = true;
    layer.querySelector('.qd-head')?.insertAdjacentHTML('afterend', '<p class="qd-gone" role="status">このタスクは、いまの一覧にありません（最後に表示した内容です）</p>');
    return;
  }
  const task = withText(rawTask);
  info.task = task;
  // Under another layer (a card, the Issue) the detail has no box: a redraw there would lose where it was scrolled to and mark the
  // wrong entry. It is drawn when it is on top again, at the next render.
  if (layer.hidden) return;
  tocRedraw(layer, info, taskDetailParts(task, info.pick));
}

/* ── the table of contents and the layers over the detail ── */

/* The card of a question as it was asked, read only: { head, body } for a layer, built the same way wherever it is shown (over the detail
   here, in the panel of qa-side-view.js). The panel's renderers are cleaned of what answers, as the detail's own are. */
function taskDetailCardParts(g) {
  const c = questionCardHtml(g, { ...questionCtxOf(g), key: gateKey(g), readOnly: true });
  const how = `<p class="tp-muted td-was">${esc(`${when(g.answeredAt)} に ${taskDetailPickText(g)}`)}</p>`;
  return { head: c.head, body: taskDetailClean(c.body + how, new Map(), false) };
}

/* What a `data-qc-open` button of such a card opens, besides the HTML report (gate-report.js has its own way in): `{ layer }` with the
   title and the body, or `{ why }` when it cannot be shown, or null for a kind this does not open. `g` is the gate the card was drawn
   from and `task` its task. */
function taskDetailLayerOf(what, g, task) {
  if (task) task = withText(task);
  if (what === 'issue') {
    const issue = issueLayerOf(task, task?.issueUrl ? issueNumberOf(task.issueUrl) : '');
    return issue ? { layer: issue } : { why: 'Issue の本文は保存されていません' };
  }
  if (what === 'report') return { layer: { title: `レポート — ${task?.title || g.title || ''}`, body: `<div class="body">${md(g.body)}</div>` } };
  return null;
}

/* The card of a question as it was asked, read only, over the detail. */
function openTaskDetailCard(info, ref, opener) {
  const g = gatesOf(info.task).find(x => gateRef(x) === ref);
  if (!g) return note('開く', true, 'この質問の記録は読めません');
  const key = `was:${ref}`;
  if (dialogStack.has(key)) return;
  const { head, body } = taskDetailCardParts(g);
  taskDetailCards.set(key, { g, task: info.task });
  dialogStack.push({
    key, head, body, opener,
    // The detail under it was not drawn while it was covered: it is, once it is on top again.
    onClose: layer => { taskDetailCards.delete(layer.key); setTimeout(taskDetailFollow); },
  });
}

function onTaskDetailQuestionClick(e) {
  const diffReload = e.target.closest?.('[data-td-diff-reload]');
  if (diffReload && taskDetail && diffReload.closest('.td-layer')) {
    void loadTaskDetailDiff(taskDetail, { force: true });
    return;
  }
  const scopeTab = e.target.closest?.('[data-td-diff-scope-tab]');
  if (scopeTab && taskDetail && scopeTab.closest('.td-layer')) {
    const path = scopeTab.dataset.tdDiffPath;
    const scope = scopeTab.dataset.tdDiffScopeTab;
    if (!path || !scope) return;
    const diff = ensureTaskDetailDiff(taskDetail.key);
    diff.scopes.set(path, scope);
    diff.open.add(path);
    const ck = taskDetailDiffCacheKey(path, scope);
    if (!diff.files.has(ck) || diff.files.get(ck)?.status === 'error') {
      void loadTaskDetailFileDiff(taskDetail, path, scope);
    } else {
      rerenderTaskDetailLiveDiff(taskDetail.key);
    }
    return;
  }
  const diffFile = e.target.closest?.('[data-td-diff-file]');
  if (diffFile && taskDetail && diffFile.closest('.td-layer')) {
    const path = diffFile.dataset.tdDiffFile;
    const scope = diffFile.dataset.tdDiffScope || 'all';
    const diff = ensureTaskDetailDiff(taskDetail.key);
    if (diff.open.has(path)) {
      diff.open.delete(path);
      rerenderTaskDetailLiveDiff(taskDetail.key);
    } else {
      diff.open.add(path);
      const ck = taskDetailDiffCacheKey(path, scope);
      if (!diff.files.has(ck) || diff.files.get(ck)?.status === 'error') {
        void loadTaskDetailFileDiff(taskDetail, path, scope);
      } else {
        rerenderTaskDetailLiveDiff(taskDetail.key);
      }
    }
    return;
  }
  const go = e.target.closest?.('[data-td-go]');
  const info = taskDetail;
  if (go && go.closest('.td-layer')) {
    const layer = go.closest('.td-layer');
    tocGoTo(layer, go.dataset.tdGo);
    // Reading a group reads its records; the layer of a parent's detail has none.
    if (info && layer.dataset.qdKey === info.key) {
      taskDetailSeen(info.task, go.dataset.tdGo);
      if (go.dataset.tdGo === 'change') void loadTaskDetailDiff(info);
    }
    return;
  }
  const issue = e.target.closest?.('[data-td-issue]');
  const card = e.target.closest?.('[data-td-card]');
  if (!(issue || card) || !info || !(issue || card).closest('.td-layer')) return;
  if (info.board !== nav.board) return note('タスク詳細', true, '別のボードに移ったため、ここからは開けません');
  if (issue) {
    const layer = issueLayerOf(info.task, info.task.issueUrl ? issueNumberOf(info.task.issueUrl) : '');
    if (!layer) return note('開く', true, 'Issue の本文は保存されていません');
    dialogStack.push({ key: `td-issue:${info.key}`, opener: issue, onClose: () => setTimeout(taskDetailFollow), ...layer });
    return;
  }
  openTaskDetailCard(info, card.dataset.tdCard, card);
}
questionDialogEl().addEventListener('click', e => withPanelState(() => onTaskDetailQuestionClick(e)), true);

/* The buttons of a card as it was asked that open a layer need the gate the card was drawn from, which a read-only card does not carry
   (it answers nothing), so they are answered here, before `question-dialog.js` looks for a root they do not have. */
function onTaskDetailCardLayerClick(e) {
  const open = e.target.closest?.('[data-qc-open]');
  const layer = open?.closest('.qd-layer');
  const was = layer && taskDetailCards.get(layer.dataset.qdKey);
  if (!was) return;
  e.stopPropagation();
  const { g, task } = was;
  const what = open.dataset.qcOpen;
  if (what === 'html-report') return void openGateReport(g, open, task?.title || g.title || '');
  const made = taskDetailLayerOf(what, g, task);
  if (!made) return;
  if (made.why) return note('開く', true, made.why);
  dialogStack.push({ key: `${what}:${layer.dataset.qdKey}`, opener: open, ...made.layer });
}
questionDialogEl().addEventListener('click', e => withPanelState(() => onTaskDetailCardLayerClick(e)), true);

/* The button of the 担当者 block, in any dialog: it opens and closes the character where it is (persona.js). */
questionDialogEl().addEventListener('click', personaMoreClick);

/* Finding a task returned by `/api/personas/tasks` in the current board state. A task with no
   `_slug` belongs to this board's own slug. */
function findPersonaHistoryTask(slug, id) {
  const ownSlug = (nav.board && nav.board !== 'all') ? nav.board : boardSlug;
  return (stateNow().tasks || []).find(t => t.id === id && (t._slug ? t._slug === slug : (!slug || slug === ownSlug))) || null;
}

/* Opening the list of tasks a custom persona worked on, and jumping from an entry to its detail. */
let personaHistoryInFlight = false;
async function onPersonaHistoryClick(e) {
  const historyBtn = e.target.closest?.('[data-persona-history]');
  if (historyBtn) {
    const info = taskDetail;
    const key = historyBtn.dataset.personaHistory;
    if (!key || !info || personaHistoryInFlight) return;
    const layerKey = `persona-history:${key}`;
    if (dialogStack.has(layerKey)) return;
    const originKey = info.key;
    const name = personaName(info.task?.persona) || key;
    const path = `/api/personas/tasks?key=${encodeURIComponent(key)}`;
    // The task's own board (any board of the repository answers for all of its hubs).
    const fetchTasks = () => boardApi(baseOf(info.task), path);
    personaHistoryInFlight = true;
    try {
      const data = await fetchTasks();
      // Ignore the response if the dialog closed or switched to another task while it was in flight.
      if (!dialogStack.isOpen() || taskDetail?.key !== originKey) return;
      const tasks = Array.isArray(data?.tasks) ? data.tasks : [];
      const body = withPanelState(() => personaHistoryHtml(tasks, t => !!findPersonaHistoryTask(t.slug, t.id)));
      dialogStack.push({
        key: layerKey,
        title: `${name} が担当したタスク`,
        body,
        opener: historyBtn,
        onClose: () => setTimeout(taskDetailFollow),
      });
    } catch (err) {
      note('担当したタスク', true, err?.message || String(err));
    } finally {
      personaHistoryInFlight = false;
    }
    return;
  }
  const taskBtn = e.target.closest?.('[data-persona-history-task]');
  if (!taskBtn) return;
  const raw = taskBtn.dataset.personaHistoryTask || '';
  const slash = raw.indexOf('/');
  const slug = slash < 0 ? '' : raw.slice(0, slash);
  const id = slash < 0 ? raw : raw.slice(slash + 1);
  const found = findPersonaHistoryTask(slug, id);
  if (!found) {
    note('担当したタスク', true, 'このタスクはいまのボードの一覧にありません');
    return;
  }
  if (taskDetail && taskDetail.id === found.id && (!taskDetail.slug || taskDetail.slug === (found._slug || ''))) {
    dialogStack.pop();
    return;
  }
  openTaskDetail(found, taskBtn);
}
questionDialogEl().addEventListener('click', e => withPanelState(() => { void onPersonaHistoryClick(e); }));

registerView('task-detail', { render: () => taskDetailFollow() });
