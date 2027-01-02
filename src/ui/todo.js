/* ── TODO: what waits on the person, the pure half (src/ui/todo-view.js draws and wires it) ────────────────────────────────────
   One list over every repository, in the order it is best answered: first the questions that one tap settles (a terminal question, a merged session to clean
   up, a quick question of a worker), then the ones
   that have to be read before they are decided (a start check, a research result, a plan, a report, a diff). The pull requests the
   person was asked to review are not here: they are 「レビュー」's. The ones a watch received are, last, until they are looked at. These functions take the documents and return the list and its markup, touching neither the page
   nor the network, so `src/ui/tests/todo.test.js` runs them under `node --test`. Loaded after question-card.js (`quickRowHtml`,
   `QUESTION_ASK_OF_KIND`), my-work-clean.js (`workMergedAskOf`, `workMergedAskHtml`), my-work-prompt.js (`workPromptOf`, `todoPromptRowHtml`), my-work-seen.js (`workEntries`, `workWaits`) and gate-evidence.js (`gateFocusLine`); the answered rows use util.js (`DECISION`, `handoffText`, `stampSecs`, `agoLabel`). */

/* The order the gates to read are taken in: a start check, then the filing, the research or report, the plan, a question, what is
   to go to Jules, the check by hand, and the diff last. A kind not named here goes after them. */
const TODO_READ_ORDER = ['dispatch', 'issue', 'result', 'plan', 'question', 'relay', 'verify', 'diff'];
const todoKindRank = kind => {
  const i = TODO_READ_ORDER.indexOf(kind);
  return i < 0 ? TODO_READ_ORDER.length : i;
};
/* A gate with no time is last, not first: nothing says it has waited. */
const todoAt = item => (Number.isFinite(item.since) ? item.since : Infinity);
const todoOldest = (a, b) => (todoAt(a) === todoAt(b) ? 0 : todoAt(a) < todoAt(b) ? -1 : 1);

/* What waits on the person: `{ clean, prompts, quick, read, count }`. `doc` is the work document; `isDone(key)` says a gate was answered in this
   page, and `inScope(nwo)` whether a repository is one the list is for; `kept` is the keys of the sessions 「残す」 was pressed on and
   the document does not yet say so for. Gates of a parked task are left out (`workWaits`). `clean` is a merged session the board asks
   about by itself (`workMergedAskOf`, in my-work-clean.js): not a gate, so nothing reads a board for it. Oldest first by the time the session
   reached its last phase (`phaseAt`), those with none after, by title. `prompts` is questions waiting on a session's pane (`workPromptOf`),
   oldest first by `updatedAt`. `pulls` is the PRs a watch received that the person has not looked at (`records` are the review records,
   my-work-others.js), oldest first: each opens in 「レビュー」. */
function todoItems({ doc, isDone = () => false, inScope = () => true, kept = new Set(), records = [] }) {
  const quickKeys = new Set();
  for (const repo of doc?.repos || []) {
    for (const t of repo.turns || []) for (const g of t.gates || []) if (g.quick) quickKeys.add(`${g.slug}/${g.id}`);
  }
  const entries = workEntries(doc, isDone);
  const waits = workWaits(entries).filter(w => inScope(w.nwo)).map(w => ({ ...w, quick: quickKeys.has(w.key) }));
  const quick = waits.filter(w => w.quick).sort(todoOldest);
  const read = waits.filter(w => !w.quick).sort((a, b) => todoKindRank(a.kind) - todoKindRank(b.kind) || todoOldest(a, b));
  const clean = [];
  const prompts = [];
  for (const e of entries) {
    if (!inScope(e.nwo)) continue;
    const a = workMergedAskOf(e, { isDone, kept });
    if (a?.ask === 'clean') {
      clean.push({ key: workAskKey(e.board, e.session.id), board: e.board, sessionId: e.session.id, nwo: e.nwo, title: a.title, text: workMergedAskText(a, true),
        files: a.files, unpushed: a.unpushed, since: e.session.phaseAt });
    }
    const p = workPromptOf(e, { isDone });
    if (p) {
      const title = e.task?.title || e.session.title || e.session.taskTitle || baseName(e.session.worktree) || e.session.id;
      const since = e.session.agentSession?.updatedAt ?? e.session.updatedAt ?? e.session.phaseAt;
      prompts.push({
        key: workPromptKey(e.board, e.session.id),
        board: e.board,
        sessionId: e.session.id,
        nwo: e.nwo,
        title,
        text: workPromptText(p, { ...e.session, title }, true),
        prompt: p,
        session: e.session,
        since,
      });
    }
  }
  clean.sort((a, b) => todoOldest(a, b) || a.title.localeCompare(b.title));
  prompts.sort(todoOldest);
  const pulls = (records || []).filter(r => othersIsReceived(r) && r.received.waiting && inScope(r.repo))
    .map(r => ({ key: `pr:${r.id}`, id: r.id, nwo: r.repo, number: r.number, title: r.title, author: r.author, again: !!r.received.lookedSha, worker: othersWorkerText(r), marks: othersStandingMarks(r), since: stampSecs(r.received.since) }))
    .sort(todoOldest);
  return { clean, prompts, quick, read, pulls, count: clean.length + prompts.length + quick.length + read.length + pulls.length };
}

/* The boards to read now: those of the gates listed, read for the first time, or longer ago than `freshMs`, or before a listed gate
   they do not hold was first seen (that read may simply predate it); all of them when `force`. `boards[slug]` is `{ data, at }`,
   `seen[key]` when the page first saw the gate listed (ms), `have(slug, key)` whether the board's data lists the gate. */
function todoSlugsToRead(items, { boards, seen, have, now, freshMs, force = false }) {
  const slugs = new Set();
  for (const w of [...items.quick, ...items.read]) {
    const b = boards[w.board];
    if (force || !b || now - b.at >= freshMs || (b.data && !have(w.board, w.key) && b.at <= (seen[w.key] ?? 0))) slugs.add(w.board);
  }
  return slugs;
}

/* A gate is gone when a read of its board that came after the gate was first seen listed does not hold it: an older read says nothing. */
const todoIsGone = (board, listedAt, held) => !!board?.data && !held && board.at > (listedAt ?? 0);

/* The keys of what is read on the right, in the order the list shows them. */
const todoSelectable = items => items.read.map(w => w.key);

/* What is selected after the list changed: the same one while it is still there; else the one that has taken its place (the next, or
   the last when it was the last); with nothing selected before, the first. */
function todoPickSelection(sel, before, after) {
  if (sel && after.includes(sel)) return sel;
  const at = sel ? before.indexOf(sel) : -1;
  if (at < 0) return after[0] ?? null;
  return after[Math.min(at, after.length - 1)] ?? null;
}

/* ── What was seen ────────────────────────────────────────────────────────────────────────────────────────────────────────────
   Each item of the list is unseen until the person has had it in front of them, and then it is quiet: a row loses its dot and its weight,
   and the rail's badge goes grey once none is unseen. The marks are the page's own, in the browser's local storage (todo-view.js keeps them),
   as `{ item key: { since, at } }`: `since` is the item's `since` when it was seen, `at` when the mark was written (ms). An item whose `since` is
   later than the mark's is unseen again: it is another event, not the one that was seen. These functions only take and return values.
   The key is the one the list is keyed by (`<board>/<gate id>` for a gate, a merged session's `clean:<board>/<session>`), except a
   question on a terminal, which is keyed with the prompt's own id too: a new question in the same session is a new thing to see. */

/* How long the mark of an item that is no longer listed is kept. */
const TODO_OPENED_KEPT_MS = 7 * 86400 * 1000;
/* How far behind `at` of a listed item may fall before it is brought up to date. */
const TODO_OPENED_REFRESH_MS = 86400 * 1000;

/* The key an item is marked under, by its kind: 'read', 'quick', 'prompt', 'clean' or 'pull'. */
const todoMarkKey = (kind, item) => (kind === 'prompt' ? `prompt:${item.key}/${item.prompt?.id ?? ''}` : item.key);
const todoSinceOf = item => (Number.isFinite(item?.since) ? item.since : null);

/* Every item of the list as `{ key, since, kind }` (`kind` as `todoMarkKey` says), in the order the list shows them. */
function todoMarkEntries(items) {
  const entry = (kind, item) => ({ key: todoMarkKey(kind, item), since: todoSinceOf(item), kind });
  return [
    ...(items.prompts || []).map(p => entry('prompt', p)),
    ...(items.clean || []).map(c => entry('clean', c)),
    ...items.quick.map(w => entry('quick', w)),
    ...items.read.map(w => entry('read', w)),
    ...(items.pulls || []).map(p => entry('pull', p)),
  ];
}

/* The marks as text from storage. Anything that is not a mark (a number that is not finite, a missing time, a key that would set the
   prototype) is dropped, so a damaged value costs the marks it damaged and nothing else. */
function todoParseOpened(text) {
  let raw;
  try { raw = JSON.parse(text); } catch { return {}; }
  const out = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const [key, m] of Object.entries(raw)) {
    if (key === '__proto__' || !m || typeof m !== 'object' || Array.isArray(m)) continue;
    if ((m.since !== null && !Number.isFinite(m.since)) || !Number.isFinite(m.at)) continue;
    out[key] = { since: m.since, at: m.at };
  }
  return out;
}

/* Whether the item is unseen under `marks`: it has none, or it is later than the one it has. An item with no time is unseen until it
   has been marked once. */
function todoIsUnseen(marks, key, since) {
  const m = Object.hasOwn(marks, key) ? marks[key] : null;
  if (!m) return true;
  if (!Number.isFinite(since)) return false;
  return !Number.isFinite(m.since) || since > m.since;
}

/* `marks` with `entries` ({ key, since }) marked seen at `now`, and whether that changed anything. A time only moves later, so a mark
   written by another tab is not undone by an older one, and a pass that changes nothing writes nothing. */
function todoOpenedMerge(marks, entries, now) {
  const next = { ...marks };
  let changed = false;
  for (const { key, since } of entries) {
    if (key === '__proto__') continue;
    const cur = Object.hasOwn(next, key) ? next[key] : null;
    if (!cur) {
      next[key] = { since: Number.isFinite(since) ? since : null, at: now };
      changed = true;
    } else if (Number.isFinite(since) && (!Number.isFinite(cur.since) || since > cur.since)) {
      next[key] = { since, at: now };
      changed = true;
    }
  }
  return { marks: changed ? next : marks, changed };
}

/* `marks` without those of items that are not listed and were last listed more than `keptMs` ago. `at` is when the mark was written, so a
   mark of an item that is listed has its `at` brought up to `now` (when it is more than `TODO_OPENED_REFRESH_MS` behind, so that a load does not
   write each time): an item seen long ago that drops out of the list for a while (its task parked) is then kept for `keptMs` from when it left,
   not from when it was seen. `listed` is the keys of the whole list: the caller takes it from `todoItems` over every organisation (no
   `inScope`) and only when the work document was read whole, since a key that is merely missing from a narrower or failed read is not one
   that is gone. */
function todoOpenedPrune(marks, listed, now, keptMs = TODO_OPENED_KEPT_MS) {
  const next = {};
  let changed = false;
  for (const [key, m] of Object.entries(marks)) {
    if (listed.has(key)) {
      if (now - m.at > TODO_OPENED_REFRESH_MS) { next[key] = { ...m, at: now }; changed = true; } else next[key] = m;
    } else if (now - m.at > keptMs) changed = true;
    else next[key] = m;
  }
  return { marks: changed ? next : marks, changed };
}

/* The badge's numbers and words: the waiting count stays the number; `quiet` is when something waits and all of it has been seen. */
function todoBadgeOf(items, marks) {
  const unseen = todoMarkEntries(items).filter(e => todoIsUnseen(marks, e.key, e.since)).length;
  const count = items.count;
  const quiet = count > 0 && unseen === 0;
  return { count, unseen, quiet, title: quiet ? `${count} 件（すべて見た）` : `未読 ${unseen} 件 / 待ち ${count} 件` };
}

/* The dot at the corner of a row that is unseen, and the class that says which look the row has. Also used by todoPromptRowHtml (my-work-prompt.js). */
const todoUnseenClass = unseen => (unseen ? ' is-unseen' : ' is-seen');
const todoUnseenDot = unseen => (unseen ? '<span class="todo-unseen" role="img" aria-label="未読"></span>' : '');

const todoWaited = (since, now) => (Number.isFinite(since) ? `${agoLabel(minutesSince(since, now))}から待ち` : '待ち');

/* What the work document says about whether the list can be trusted: an error with no data is the error and no list (`blocked`); an
   error with old data keeps the data and adds a line. `blocked` is the one line to show instead of the list, `notes` the lines over
   it, and `emptyOk` whether nothing waiting may be said. */
function todoNotes({ workDoc, workError }) {
  if (!workDoc) return { blocked: workError ? `読み込めませんでした: ${workError}` : '読み込み中…', notes: [], emptyOk: false };
  const notes = [];
  let emptyOk = true;
  if (workError) notes.push(`最新を読めませんでした: ${workError}`);
  // A repository that could not be read contributes nothing, so nothing waiting is not known.
  for (const r of (workDoc.repos || []).filter(x => x.error)) { notes.push(`${r.nwo} を読めませんでした: ${r.error}`); emptyOk = false; }
  return { blocked: null, notes, emptyOk };
}

/* A quick question as its row, with where it is from. Until the board it is on has been read there is no question to show, and no button. */
function todoQuickRowHtml(item, g, ctx = {}, now = Date.now() / 1000, error = null, gone = false, unseen = false) {
  const from = `<div class="todo-from">${esc(item.nwo)} · ${esc(todoWaited(item.since, now))}</div>`;
  const look = todoUnseenClass(unseen);
  const dot = todoUnseenDot(unseen);
  // Read, and not listed: no question and no button; the next read of the work document drops the row.
  if (!g && gone) return `<div class="todo-quick todo-pending${look}" data-todo-key="${esc(item.key)}">${dot}<div class="qc-quick"><b class="qc-quick-text">${esc(item.title)}</b><span class="todo-loading">もう待っていません</span></div>${from}</div>`;
  if (!g) return `<div class="todo-quick todo-pending${look}" data-todo-key="${esc(item.key)}">${dot}<div class="qc-quick"><b class="qc-quick-text">${esc(item.title)}</b><span class="todo-loading">${error ? esc(`このボードを読めませんでした: ${error}`) : '読み込み中…'}</span></div>${from}</div>`;
  // The cached question stays (the server refuses an answer to one that no longer waits), with why it may be old.
  const stale = error ? `<div class="todo-note">${esc(`このボードの最新を読めませんでした: ${error}`)}</div>` : '';
  return `<div class="todo-quick${look}" data-todo-key="${esc(item.key)}">${dot}${quickRowHtml(g, { ...ctx, key: item.key, firstLine: true })}<div class="todo-task">${esc(item.title)}</div>${stale}${from}</div>`;
}

/* A merged session asked about, as a row of its own: the question and its two buttons, and the repository it is in. Not a gate: it has no
   board to wait for. */
function todoCleanRowHtml(item, busy = false, unseen = false) {
  const ask = { ask: 'clean' };
  return `<div class="todo-quick todo-clean${todoUnseenClass(unseen)}" data-todo-key="${esc(item.key)}">${todoUnseenDot(unseen)}${workMergedAskHtml(ask, { board: item.board, sid: item.sessionId, text: item.text, busy })}`
    + `<div class="todo-from">${esc(item.nwo)}</div></div>`;
}

/* A gate to read as a button that selects it: what kind, which task, what is asked (the worker's own words, else the kind's fixed question). */
function todoReadRowHtml(item, g, sel, now = Date.now() / 1000, gone = false, unseen = false) {
  const [label, color] = kindOf(item.kind);
  const ask = gone && !g ? 'もう待っていません' : gateFocusLine(g?.focus) || QUESTION_ASK_OF_KIND[item.kind] || QUESTION_ASK_OF_KIND.question;
  return `<button type="button" class="todo-row${todoUnseenClass(unseen)}" data-todo-sel="${esc(item.key)}"${sel === item.key ? ' aria-current="true"' : ''}>${todoUnseenDot(unseen)}`
    + `<span class="todo-kind"><i style="background:${esc(color)}"></i>${esc(label)}</span>`
    + `<span class="todo-title">${esc(item.title)}</span><span class="todo-ask">${esc(ask)}</span>`
    + `<span class="todo-from">${esc(item.nwo)} · ${esc(todoWaited(item.since, now))}</span></button>`;
}

/* A received PR as a button that opens it in 「レビュー」. The title and the author are other people's text. */
function todoPullRowHtml(item, now = Date.now() / 1000, unseen = false) {
  const marks = item.marks.map(([words, tip]) => `<span class="ov-mark" title="${esc(tip)}">${esc(words)}</span>`).join('');
  return `<button type="button" class="todo-row${todoUnseenClass(unseen)}" data-todo-pull="${esc(item.id)}" title="「レビュー」で開く">${todoUnseenDot(unseen)}`
    + `<span class="todo-kind"><i style="background:var(--md-sys-color-primary)"></i>PR${marks}</span>`
    + `<span class="todo-title">${esc(`#${item.number} ${item.title}`)}</span><span class="todo-ask">${esc([item.again ? '見たあとに新しいコミットがあります' : '見張りが受け取りました', item.worker].filter(Boolean).join(' · '))}</span>`
    + `<span class="todo-from">${esc([item.nwo, item.author ? `@${item.author}` : '', todoWaited(item.since, now)].filter(Boolean).join(' · '))}</span></button>`;
}

/* The whole list: prompt questions on a terminal, merged sessions asked about and the quick rows (one tap settles them), then (only when there is something to read) a
   separator and the gates to read, and last the PRs a watch received. `gateOf(key)` is the gate once its board has been read, `errorOf(key)` why that read failed, `goneOf(key)` whether the board was read and does not list it, `ctxOf(g)` the card's context, `sel` the selected key, `busyOf(key)` whether a request of a merged session's buttons is out, `unseenOf(markKey, since)` whether an item has not been seen (`todoMarkKey`; nothing is, by default). */
function todoListHtml(items, { gateOf = () => null, errorOf = () => null, goneOf = () => false, ctxOf = () => ({}), busyOf = () => false, unseenOf = () => false, sel = null, now = Date.now() / 1000, emptyOk = true } = {}) {
  // Nothing waiting is only said when the work document was read whole.
  if (!items.count) return emptyOk ? '<p class="todo-empty">あなたの番はありません</p>' : '';
  const unseen = (kind, item) => !!unseenOf(todoMarkKey(kind, item), todoSinceOf(item));
  const prompts = (items.prompts || []).map(p => todoPromptRowHtml(p, busyOf(p.key), unseen('prompt', p))).join('');
  const clean = (items.clean || []).map(c => todoCleanRowHtml(c, busyOf(c.key), unseen('clean', c))).join('');
  const quick = items.quick.map(w => { const g = gateOf(w.key); return todoQuickRowHtml(w, g, g ? ctxOf(g) : {}, now, errorOf(w.key), goneOf(w.key), unseen('quick', w)); }).join('');
  const heavy = items.read.length > 0;
  const oneTap = (items.prompts || []).length + (items.clean || []).length + items.quick.length > 0;
  return prompts + clean + quick
    + (heavy && oneTap ? '<h3 class="todo-sep">読んで決める</h3>' : heavy ? '<h3 class="todo-sep first">読んで決める</h3>' : '')
    + items.read.map(w => todoReadRowHtml(w, gateOf(w.key), sel, now, goneOf(w.key), unseen('read', w))).join('')
    + ((items.pulls || []).length ? `<h3 class="todo-sep${heavy || oneTap ? '' : ' first'}">受け取った PR</h3>` : '')
    + (items.pulls || []).map(p => todoPullRowHtml(p, now, unseen('pull', p))).join('');
}

/* ── 回答済み: the gates answered lately, to read again ────────────────────────────────────────────────────────────────────────
   A section at the bottom of the list (not of the popover). Its gates come from each board's `GET /api/gates/answered` (todo-view.js reads them while
   the section is open) and are never counted, never unseen and never picked by the selection of the list above: they are looked back at, not waited for.
   A key of its own, so that it never meets a waiting gate's. */

const TODO_ANSWERED_PREFIX = 'answered:';
const todoAnsweredKey = (board, id) => `${TODO_ANSWERED_PREFIX}${board}/${id}`;
const todoIsAnsweredKey = key => typeof key === 'string' && key.startsWith(TODO_ANSWERED_PREFIX);

/* How an answered gate was answered, in the words the history uses (util.js): what the points of a read-through sent, the choice
   picked, or the decision. */
function todoAnswerText(g) {
  if (g.handoff) return handoffText(g.handoff);
  if (g.choice) return (g.choices || []).find(c => c.id === g.choice)?.label || g.choice;
  return DECISION[g.decision] || g.decision || '回答済み';
}

/* 「<decision> · <when>に回答」; without a time that can be read, the decision alone. */
function todoAnsweredLine(g, now = Date.now() / 1000) {
  const at = stampSecs(g.answeredAt);
  return at == null ? todoAnswerText(g) : `${todoAnswerText(g)} · ${agoLabel(minutesSince(at, now))}に回答`;
}

/* An answered gate as a button that selects it, like a row to read in the seen look, with how it was answered under the question. */
function todoAnsweredRowHtml(g, sel, now = Date.now() / 1000) {
  const key = todoAnsweredKey(g._slug, g.id);
  const [label, color] = kindOf(g.kind);
  const ask = gateFocusLine(g.focus) || QUESTION_ASK_OF_KIND[g.kind] || QUESTION_ASK_OF_KIND.question;
  return `<button type="button" class="todo-row is-seen todo-answered" data-todo-sel="${esc(key)}"${sel === key ? ' aria-current="true"' : ''}>`
    + `<span class="todo-kind"><i style="background:${esc(color)}"></i>${esc(label)}</span>`
    + `<span class="todo-title">${esc(g.title || '')}</span><span class="todo-ask">${esc(ask)}</span>`
    + `<span class="todo-ans">${esc(todoAnsweredLine(g, now))}</span></button>`;
}

/* The line under the read-only card of an answered gate: how it was answered and when, kept to one short line so that a long answer cannot
   push the question out of view; the comment is `todoAnsweredCommentHtml`, at the end of the body. */
function todoAnsweredFootHtml(g, now = Date.now() / 1000) {
  const at = stampSecs(g.answeredAt);
  return '<div class="todo-ans-foot"><span class="material-symbols-outlined" aria-hidden="true">check_circle</span>'
    + `<b>${esc(todoAnswerText(g))}</b>`
    + (at == null ? '' : `<span>${esc(agoLabel(minutesSince(at, now)))}に回答</span>`)
    + '</div>';
}

/* The control that opens the whole diff of an answered diff gate, the one the live card has in its foot (question-card.js), which a read-only card
   leaves out; nothing for a gate with no diff. */
const todoAnsweredDiffHtml = g => (g.kind === 'diff' && g.diff
  ? `<div class="todo-ans-diff"><button type="button" class="m3-icon-button" data-qc-open="diff">${qcIcon('difference')}<span>差分を全部見る</span></button></div>` : '');

/* The comment sent with the answer, as a small block at the end of the card's body; nothing when there was none. */
const todoAnsweredCommentHtml = g => (g.comment ? `<section class="todo-ans-comment-block"><h4>コメント</h4><p class="todo-ans-comment">${esc(g.comment)}</p></section>` : '');

/* The section: a header that opens and closes it (the number is of what was read, left out until something was), and while open the
   lines of boards that could not be read (`notes`: a failure is not "none"), then the rows, newest answer first. `rows` is the gates
   tagged with their board (`_slug`) read so far, `loading` while some board has not answered yet: the rows so far, 「読み込み中…」 under them,
   and neither the number nor the line that says there is none. */
function todoAnsweredSectionHtml({ open = false, rows = null, notes = [], loading = false, sel = null, now = Date.now() / 1000 } = {}) {
  // A board that could not be read leaves the number short, so it is not given then.
  const count = rows && !notes.length && !loading ? ` (${rows.length})` : '';
  const head = `<button type="button" class="todo-ans-head" data-todo-ans-toggle aria-expanded="${open}"${open ? ' aria-controls="todo-ans-body"' : ''}>`
    + `<span class="material-symbols-outlined" aria-hidden="true">expand_more</span>回答済み${esc(count)}</button>`;
  if (!open) return `<div class="todo-ans-sec">${head}</div>`;
  const lines = notes.map(n => `<p class="todo-hint todo-note">${esc(n)}</p>`).join('');
  const list = (rows || []).map(g => todoAnsweredRowHtml(g, sel, now)).join('');
  const body = loading ? `${list}<p class="todo-hint">読み込み中…</p>`
    : list || (rows && !notes.length ? '<p class="todo-hint">この7日間に回答したものはありません</p>' : '');
  return `<div class="todo-ans-sec">${head}<div class="todo-ans-body" id="todo-ans-body">${lines}${body}</div></div>`;
}
