/* ── TODO: the page's half (the list and its markup are todo.js; the card is question-card.js) ───────────────────────────────────
   The sidebar's third entry counts what waits on the person, shows it in a popover while the pointer or the keyboard is on the entry,
   and opens a view of it: the list on the left (quick questions answered where they stand, then what is read before it is decided) and
   the selected question as the same card the dialog has on the right. The work document is the page's own (`work`); a gate's content is not in them, so the state of each board that has a gate is read
   here (`todo.boards`) and handed to the card through a question source (question-dialog.js). Loaded after question-dialog.js,
   my-work.js, my-work-others-view.js and pr-panel.js, and before main.js. */

/* The organisation the sidebar has selected (org.js), or every one while none is known: the one place that narrows the TODO. The
   selection is worked out once, for the whole pass. */
const todoInScope = () => { const scope = orgScope(); return nwo => orgInScope(scope, nwo); };

/* How long what was read of a board is kept before a poll reads it again. */
const TODO_BOARD_FRESH_MS = 10000;
/* The pointer rests on the entry this long before the popover opens, and has left both this long before it closes. */
const TODO_POP_OPEN_MS = 150;
const TODO_POP_CLOSE_MS = 250;
/* Where the marks of what was seen are kept (todo.js, 「What was seen」), and how many days back 回答済み reads. */
const TODO_OPENED_KEY = 'adj.todoOpened';
const TODO_ANSWERED_DAYS = 7;
/* The marks are pruned, and those of listed items renewed, at most this often: a tab left open for days must renew too. */
const TODO_PRUNE_EVERY_MS = 3600 * 1000;
/* The archive is parsed whole for each read of it, so a poll reads it again only when the last read is this old; opening the section and an answer read at once. */
const TODO_ANSWERED_FRESH_MS = 60000;

const todo = {
  boards: {},      // slug -> { data (the board's state, its lists tagged with the board), at, error }
  boardSeq: {},    // slug -> the number of the last read sent
  boardFlight: {}, // slug -> the number of the read in flight, while one is
  boardApplied: {},// slug -> the number of the last read applied
  seen: {},        // key -> when the page first saw the gate listed by the work document (ms): not the person's seeing it, which is `opened`
  opened: null,    // the marks of what the person has seen (`todoParseOpened`), read from storage when first needed and when another tab writes
  visit: new Map(),// mark key -> 'read' | 'one': marked during this visit to the view, and so still drawn unseen until the person moves on
  wasIn: false,    // the TODO view was on at the last `todoFollow`
  prunedAt: 0,     // when the marks were last pruned and renewed (ms)
  answered: { open: false, openedAt: 0, boards: {}, seq: {}, applied: {}, inflight: {} }, // 回答済み: slug -> { gates, at, error }; open is this tab's alone, openedAt when it was last opened (ms)
  items: null,     // what `todoMine` said at the last round
  keys: [],        // what can be selected, as last drawn
  sel: null,       // the selected key (a gate's): the page's, not the address's
  narrowOpen: false, // at ≤ 720px, whether the selected card is shown instead of the list
  html: { pop: null, list: null, card: null },
  card: null,      // { key, head, body } of the gate drawn on the right
  popOpen: false,
  over: { tab: false, pop: false },
  timer: null,
};

/* What waits on the person, in the selected organisation unless `inScope` says otherwise (the organisation switch counts the others with it). */
const todoMine = (inScope = todoInScope()) => {
  workAskPrune(workAsk.kept, work.doc);
  return todoItems({ doc: work.doc, isDone: key => answeredGates.has(key), inScope, kept: workAsk.kept, records: othersRecords() });
};

/* ── What was seen ── */

/* The marks, from storage the first time; a value that cannot be read is no marks. Held here so a draw does not parse storage. */
function todoOpenedNow() {
  if (todo.opened) return todo.opened;
  try { todo.opened = todoParseOpened(localStorage.getItem(TODO_OPENED_KEY) || ''); } catch { todo.opened = {}; }
  return todo.opened;
}

/* `change(marks)` ({ marks, changed }) applied to what storage holds now (another tab may have written since), and written only when
   it changed something. A write that fails (storage blocked or full) leaves the marks of this page as they are. */
function todoOpenedUpdate(change) {
  let stored;
  try { stored = todoParseOpened(localStorage.getItem(TODO_OPENED_KEY) || ''); } catch { stored = todoOpenedNow(); }
  const r = change(stored);
  todo.opened = r.marks;
  if (!r.changed) return;
  try { localStorage.setItem(TODO_OPENED_KEY, JSON.stringify(r.marks)); } catch {}
}

/* Whether an item is drawn as unseen: not marked, or marked during this visit and not yet left. */
const todoUnseenOf = (key, since) => todo.visit.has(key) || todoIsUnseen(todoOpenedNow(), key, since);

/* `entries` ({ key, since, kind }) marked as seen, when the page is in front of the person; those that were unseen keep the look until
   they move on (`todo.visit`). The popover and a hidden tab mark nothing. */
function todoMarkSeen(entries) {
  if (!entries.length || document.visibilityState !== 'visible') return;
  const marks = todoOpenedNow();
  const fresh = entries.filter(e => todoIsUnseen(marks, e.key, e.since));
  if (!fresh.length) return;
  for (const e of fresh) todo.visit.set(e.key, e.kind === 'read' ? 'read' : 'one');
  todoOpenedUpdate(stored => todoOpenedMerge(stored, entries, Date.now()));
}

/* The marks of what is no longer listed, once the work document has been read whole: from the list of every organisation, since the
   selected one's would drop the others' marks. Not while a repository could not be read, when a key missing from the list may be there. */
function todoPruneOpened() {
  if (!work.doc || !others.doc || others.error || Date.now() - todo.prunedAt < TODO_PRUNE_EVERY_MS) return;
  const st = todoStatus();
  if (st.blocked || st.notes.length) return;
  todo.prunedAt = Date.now();
  const listed = new Set(todoMarkEntries(todoMine(() => true)).map(e => e.key));
  todoOpenedUpdate(stored => todoOpenedPrune(stored, listed, Date.now()));
}

const todoSlugOf = key => key.slice(0, Math.max(key.lastIndexOf('/'), 0));

/* The gate as its board last said it, or null while the board has not been read or no longer lists it as waiting. */
function todoGateOf(key) {
  const g = (todo.boards[todoSlugOf(key)]?.data?.gates || []).find(x => gateKey(x) === key);
  return g && g.wait !== false ? g : null;
}
/* The board was read and does not list the gate as waiting: not the same as a board not read yet. */
const todoGoneOf = key => todoIsGone(todo.boards[todoSlugOf(key)], todo.seen[key], !!todoGateOf(key));
registerQuestionSource(key => {
  if (answeredGates.has(key)) return null;
  const g = todoGateOf(key);
  return g ? { g, data: todo.boards[todoSlugOf(key)].data, at: todo.boards[todoSlugOf(key)].at } : todoGoneOf(key) ? { gone: true } : null;
});

/* Why the board of `key` could not be read, or null. */
const todoBoardError = key => todo.boards[todoSlugOf(key)]?.error || null;

/* Remember when each gate was first listed, and forget those that are not. */
function todoNoteListed(items) {
  const keys = new Set([...items.quick, ...items.read].map(w => w.key));
  for (const k of keys) todo.seen[k] ??= Date.now();
  for (const k of Object.keys(todo.seen)) if (!keys.has(k)) delete todo.seen[k];
}

/* The boards that have a gate in the list are read, while the list is on screen or about to be. */
const todoBoardsWanted = () => view === 'todo' || todo.popOpen;

/* Read the state of each board that has a gate (without its sessions, as 「すべて」 does), unless it was read a moment ago and `force`
   does not say otherwise. A board that cannot be read keeps what was read of it, with the reason. Each read draws as it arrives. */
async function todoLoadBoards(force = false) {
  if (!multiBoard) return;
  const items = todoMine();
  todoNoteListed(items);
  const stale = [...todoSlugsToRead(items, {
    boards: todo.boards, seen: todo.seen, have: (slug, key) => !!todoGateOf(key), now: Date.now(), freshMs: TODO_BOARD_FRESH_MS, force,
  })];
  await Promise.all(stale.map(todoReadBoard));
}

/* One board's state, as `todoLoadBoards` reads it, drawn when it arrives. */
async function todoReadBoard(slug) {
  // Stamped when asked, not when answered: a read that began before a gate was listed says nothing of it.
  const sent = Date.now();
  const n = todo.boardSeq[slug] = (todo.boardSeq[slug] || 0) + 1;
  todo.boardFlight[slug] = n;
  // A read sent before a newer one was applied (or before an answer took a gate off) must not put it back.
  const current = () => {
    if (n < (todo.boardApplied[slug] || 0)) return false;
    todo.boardApplied[slug] = n;
    return true;
  };
  try {
    const next = await boardApi(`/b/${slug}`, '/api/state?sessions=0');
    if (!current()) return;
    // The lists `mergeStates` (core.js) tags with their board, since the cards match on `_slug`.
    const tagged = Object.fromEntries(['tasks', 'gates', 'waits', 'parents', 'workers', 'hubs'].map(k => [k, (next[k] || []).map(x => ({ ...x, _slug: slug, _base: `/b/${slug}` }))]));
    todo.boards[slug] = { data: { ...next, ...tagged }, at: sent, error: null };
  } catch (e) {
    if (!current()) return;
    todo.boards[slug] = { data: todo.boards[slug]?.data || null, at: sent, error: e.message };
  } finally {
    if (todo.boardFlight[slug] === n) delete todo.boardFlight[slug];
  }
  todoFollow();
}

/* The board of a selected answered gate may have nothing waiting, and so not be in `todo.boards`: its state (the task's request, Issue and plan
   the card shows) is read on demand: when it has not been, and again once `TODO_BOARD_FRESH_MS` after a read that failed, never twice at once. */
function todoEnsureBoard(slug) {
  const b = todo.boards[slug];
  if (todo.boardFlight[slug]) return;
  if (!b || (b.error && Date.now() - b.at >= TODO_BOARD_FRESH_MS)) todoReadBoard(slug);
}

/* ── 回答済み ── */

/* The boards whose answered gates are read: those of the selected organisation, as 「すべて」 reads them (a hub that is finished has no board to ask). */
const todoAnsweredBoards = () => { const scope = todoInScope(); return boards.filter(b => !b.finished && scope(b.nwo)); };

/* What the section draws: `rows` the gates answered lately of those boards read so far, newest answer first (each board sends at most 50),
   `notes` the boards that could not be read (a failure is not "none"), and `loading` while a board has not answered since the section was opened
   (an old read of it is shown meanwhile). */
function todoAnsweredView() {
  const a = todo.answered;
  const listed = todoAnsweredBoards().map(b => [b, a.boards[b.slug]]);
  const notes = listed.filter(([, r]) => r?.error).map(([b, r]) => `${b.nwo} の回答済みを読めませんでした: ${r.error}`);
  const rows = listed.flatMap(([, r]) => r?.gates || []).sort((x, y) => (y.answeredAt || '').localeCompare(x.answeredAt || '') || x.id.localeCompare(y.id));
  // With no board listed yet nothing has answered; with none in this organisation there is nothing to wait for.
  const loading = !boardsLoaded || listed.some(([, r]) => !r || r.at < a.openedAt);
  return { open: a.open, rows, notes, loading };
}

const todoAnsweredFind = key => (todo.answered.open ? todoAnsweredView().rows || [] : []).find(g => todoAnsweredKey(g._slug, g.id) === key) || null;
/* Whether `key` is an answered gate the section still lists. */
const todoAnsweredHas = key => todoIsAnsweredKey(key) && !!todoAnsweredFind(key);

// The card's layers (the diff, the report) look the gate up by the key the card carries.
registerQuestionSource(key => {
  const g = todoIsAnsweredKey(key) ? todoAnsweredFind(key) : null;
  return g ? { g, data: todo.boards[g._slug]?.data || null, at: Date.now(), historical: true } : null;
});

/* Read the answered gates of each board of the selected organisation, unless that was done a moment ago and `force` does not say otherwise.
   A board that cannot be read keeps what was read of it, with the reason. */
async function todoLoadAnswered(force = false) {
  const a = todo.answered;
  if (!multiBoard || !a.open || view !== 'todo') return;
  const stale = todoAnsweredBoards().filter(b => (force || !a.inflight[b.slug])
    && (force || !a.boards[b.slug] || a.boards[b.slug].at < a.openedAt || Date.now() - a.boards[b.slug].at >= TODO_ANSWERED_FRESH_MS));
  await Promise.all(stale.map(async ({ slug }) => {
    const sent = Date.now();
    const n = a.seq[slug] = (a.seq[slug] || 0) + 1;
    // One read at a time per board for the polls: it parses the whole archive. A forced read may still go out beside it.
    a.inflight[slug] = n;
    // A read sent before a newer one was applied must not put the older list back.
    const current = () => {
      if (n < (a.applied[slug] || 0)) return false;
      a.applied[slug] = n;
      return true;
    };
    try {
      const list = await boardApi(`/b/${slug}`, `/api/gates/answered?days=${TODO_ANSWERED_DAYS}`);
      if (!current()) return;
      if (!Array.isArray(list)) throw new Error('読めない形で返りました');
      a.boards[slug] = { gates: list.map(g => ({ ...g, _slug: slug, _base: `/b/${slug}` })), at: sent, error: null };
    } catch (e) {
      if (!current()) return;
      a.boards[slug] = { gates: a.boards[slug]?.gates || [], at: sent, error: e.message };
    } finally {
      if (a.inflight[slug] === n) delete a.inflight[slug];
    }
    todoFollow();
  }));
}

/* Opens or closes the section; its state is this tab's alone. Closing it with one of its gates selected moves the selection back to the waiting ones. */
function todoAnsweredToggle() {
  todo.answered.open = !todo.answered.open;
  if (todo.answered.open) todo.answered.openedAt = Date.now();
  todoFollow(true);
  if (todo.answered.open) todoLoadAnswered(true);
}

/* ── Drawing ── */

/* Where the focus is inside `el`, as something that can be found again after `el` is drawn anew. */
function todoFocusMark(el) {
  const a = document.activeElement;
  if (!a || !el.contains(a)) return null;
  if (a.dataset.todoPull) return `[data-todo-pull="${CSS.escape(a.dataset.todoPull)}"]`;
  if (a.dataset.todoSel) return `[data-todo-sel="${CSS.escape(a.dataset.todoSel)}"]`;
  if (a.hasAttribute('data-todo-ans-toggle')) return '[data-todo-ans-toggle]';
  const root = a.closest('[data-qc-gate]');
  const what = a.dataset.choice ? `[data-choice="${CSS.escape(a.dataset.choice)}"]` : a.dataset.act ? `[data-act="${CSS.escape(a.dataset.act)}"]` : '';
  return root && what ? `[data-qc-gate="${CSS.escape(root.dataset.qcGate)}"] ${what}` : null;
}

/* The parts of `el` that scroll, in document order: the list (and the popover's). */
const todoScrollers = el => [...el.querySelectorAll('.todo-scroll')];

/* `html` into `el` when it is not what is there, the focus kept on the same button and each part that scrolls where it was scrolled to
   (the markup is replaced whole, so the list would otherwise start at the top on every redraw). */
function todoSetHtml(slot, el, html) {
  if (todo.html[slot] === html) return;
  todo.html[slot] = html;
  const mark = todoFocusMark(el);
  const tops = todoScrollers(el).map(n => n.scrollTop);
  el.innerHTML = html;
  if (mark) el.querySelector(mark)?.focus({ preventScroll: true });
  todoScrollers(el).forEach((n, i) => { if (tops[i]) n.scrollTop = tops[i]; });
}

const todoCtxOf = g => ({ ...questionCtxFor(g), key: gateKey(g) });

/* Why the list cannot be trusted to be whole, as a line: a read that failed is not an empty list. */
function todoStatus() {
  const st = todoNotes({ workDoc: work.doc, workError: work.error });
  // The received PRs come from the review records: when those could not be read, nothing waiting is not known.
  if (others.error) {
    st.notes.push(`受け取った PR の最新を読めませんでした: ${others.error}`);
    st.emptyOk = false;
  }
  return st;
}
const todoNotesHtml = notes => notes.map(n => `<p class="todo-hint todo-note">${esc(n)}</p>`).join('');

/* `withAnswered` adds 回答済み at the bottom: the view has it, the popover does not. */
function todoListOf(items, sel, withAnswered = false) {
  // Nothing has been read yet, or the read failed: not the same as nothing waiting.
  const st = todoStatus();
  if (st.blocked) return todoNotesHtml([st.blocked]);
  const now = Date.now() / 1000;
  return todoNotesHtml(st.notes)
    + todoListHtml(items, { gateOf: todoGateOf, errorOf: todoBoardError, goneOf: todoGoneOf, busyOf: key => workAsk.busy.has(key), unseenOf: todoUnseenOf, sel, now, emptyOk: st.emptyOk })
    + (withAnswered ? todoAnsweredSectionHtml({ ...todoAnsweredView(), sel, now }) : '');
}

/* The number on the rail and on the list's head: how many wait, grey once all of them have been seen. */
function todoBadgeAttrs(items) {
  const b = todoBadgeOf(items, todoOpenedNow());
  return { ...b, cls: `rail-badge${b.count ? '' : ' zero'}${b.quiet ? ' quiet' : ''}` };
}

function todoDrawBadge(items) {
  const badge = document.getElementById('todo-count');
  if (!badge) return;
  const b = todoBadgeAttrs(items);
  badge.textContent = items.count;
  badge.classList.toggle('zero', items.count === 0);
  badge.classList.toggle('quiet', b.quiet);
  badge.title = b.title;
  // Going up bumps it; not the first count read, nor another organisation's, nor one before the work document is here.
  if (!work.doc) motionForget('rail-todo');
  else if (motionCountedUp('rail-todo', String(currentOrg()), items.count)) replayClass(badge, 'mo-bump', 300);
}

function todoDrawList(items) {
  const el = document.getElementById('todo-list');
  const b = todoBadgeAttrs(items);
  todoSetHtml('list', el, `<h2 class="todo-head">あなたの番<span class="${b.cls}" title="${esc(b.title)}">${items.count}</span></h2>`
    + `<div class="todo-scroll">${todoListOf(items, todo.sel, true)}</div>`);
  todoMotion(el);
}

/* A row that was not in the list rises in (motion.js). The list is compared only with the drawing of the same organisation and the same
   boards read: the boards come one after another, and each one that arrives is not the person's news (entering the view starts over
   in setView). */
function todoMotion(el) {
  if (motionCalm() || !work.doc) return motionForget('todo');
  // Every kind of row by its own key: the gates to read (data-todo-sel), and the quick questions, terminal prompts and cleanup
  // questions (data-todo-key).
  const rows = new Map([...el.querySelectorAll('.todo-row[data-todo-sel]:not(.todo-answered), .todo-row[data-todo-pull], .todo-quick[data-todo-key]')].map(r => [r.dataset.todoSel ?? r.dataset.todoKey ?? `pr:${r.dataset.todoPull}`, r]));
  const sig = [currentOrg(), Object.keys(todo.boards).length, !!others.doc].join('|');
  const fresh = diffKeys(motionTrack('todo', sig, new Set(rows.keys())), rows.keys());
  for (const key of fresh.slice(0, 12)) { const r = rows.get(key); if (!motionHolds(r)) replayClass(r, 'mo-row-in', 400, { cutOnFocus: true }); }
}

function todoEmptyCardHtml(items) {
  const st = todoStatus();
  if (st.blocked) return `<div class="todo-card-empty">${todoNotesHtml([st.blocked])}</div>`;
  // With one-tap rows left (a merged session asked about, a quick question), something does wait: there is only nothing here to select.
  const [line, hint] = items.quick.length || (items.clean || []).length ? ['選んで読む質問はありません', '左の確認は、その場で押せます。']
    : (items.pulls || []).length ? ['選んで読む質問はありません', '左の PR を押すと、「レビュー」で開きます。'] : ['あなたの番はありません', 'worker が何か聞いてきたら、ここに出ます。'];
  return `<div class="todo-card-empty">${todoNotesHtml(st.notes)}${st.emptyOk ? `<p class="todo-empty">${esc(line)}</p><p class="todo-hint">${esc(hint)}</p>` : ''}</div>`;
}

/* The gate's card: the head when it changed, the body that scrolls when it changed and nothing in it has the focus (keeping where it was
   scrolled to), and the foot only when another gate is selected, so that what is typed in it is never lost. */
function todoDrawGateCard(el, key, g) {
  // Drawn in the view, selected and read: it is in front of the person (the auto-selected first row, and the one that takes the place of an answered one, count).
  // On phone width, the card is hidden behind the list until a row is opened (`todo.narrowOpen`).
  const item = todo.items?.read.find(w => w.key === key);
  if (item && view === 'todo' && (!isNarrowViewport() || todo.narrowOpen)) todoMarkSeen([{ key, since: todoSinceOf(item), kind: 'read' }]);
  const ctx = todoCtxOf(g);
  // The selected card is the one read: the AI 下読み of its task's PR is asked for it alone, and the card is drawn again when it comes.
  questionReadEnsure(g, ctx.task);
  const c = questionCardHtml(g, { ...ctx, draft: questionDrafts.get(key) || '' });
  // The cached card stays, with why it may be old.
  const why = todoBoardError(key);
  if (why) c.head += `<p class="todo-note">${esc(`このボードの最新を読めませんでした: ${why}`)}</p>`;
  const shown = todo.card?.key === key && el.querySelector('article[data-qc-gate]');
  if (!shown) {
    todo.html.card = null;
    const back = `<button type="button" class="tool-btn todo-back" data-todo-back aria-label="一覧に戻る" title="一覧に戻る">${qcIcon('arrow_back')}</button>`;
    el.innerHTML = `<article class="qc todo-article" data-qc-gate="${esc(key)}"><header class="qd-head">${back}<div class="qd-head-main">${c.head}</div></header>`
      + `<div class="qd-body" tabindex="0" role="region" aria-label="内容">${c.body}</div><footer class="qd-foot">${c.foot}</footer></article>`;
    todo.card = { key, head: c.head, body: c.body };
    return;
  }
  if (c.head !== todo.card.head) {
    el.querySelector('.qd-head-main').innerHTML = c.head;
    todo.card.head = c.head;
  }
  const body = el.querySelector('.qd-body');
  if (c.body === todo.card.body || (document.activeElement !== body && body.contains(document.activeElement))) return;
  const top = body.scrollTop;
  body.innerHTML = c.body;
  body.scrollTop = top;
  todo.card.body = c.body;
}

/* An answered gate's card as it was asked, read only, with how it was answered under it. */
function todoDrawAnsweredCard(el, key) {
  const g = todoAnsweredFind(key);
  if (!g) { todo.card = null; return todoSetHtml('card', el, '<div class="todo-card-empty"><p class="todo-hint">読み込み中…</p></div>'); }
  todoEnsureBoard(g._slug);
  // The context a layer opened from the card is built from too (questionCtxFor, by this key and the source registered above).
  const c = questionCardHtml(g, { ...questionCtxFor(g, key), key, readOnly: true });
  // The state of the board could not be read: the card is drawn from the gate alone, and says why, as the live card does.
  const why = todo.boards[g._slug]?.error;
  if (why) c.head += `<p class="todo-note">${esc(`このボードの最新を読めませんでした: ${why}`)}</p>`;
  const body = `${c.body}${todoAnsweredDiffHtml(g)}${todoAnsweredCommentHtml(g)}`;
  const foot = todoAnsweredFootHtml(g);
  // Drawn as the live card is: the article once per key, then the head and the body only when their markup changed (and not while the focus is in
  // the body, keeping where it is scrolled to), and the foot, which holds the relative time, on its own.
  const shown = todo.card?.key === key && el.querySelector('article[data-qc-gate]');
  if (!shown) {
    todo.html.card = null;
    const back = `<button type="button" class="tool-btn todo-back" data-todo-back aria-label="一覧に戻る" title="一覧に戻る">${qcIcon('arrow_back')}</button>`;
    el.innerHTML = `<article class="qc todo-article" data-qc-gate="${esc(key)}"><header class="qd-head">${back}<div class="qd-head-main">${c.head}</div></header>`
      + `<div class="qd-body" tabindex="0" role="region" aria-label="内容">${body}</div><footer class="qd-foot">${foot}</footer></article>`;
    todo.card = { key, head: c.head, body, foot };
    return;
  }
  if (c.head !== todo.card.head) {
    el.querySelector('.qd-head-main').innerHTML = c.head;
    todo.card.head = c.head;
  }
  if (foot !== todo.card.foot) {
    el.querySelector('.qd-foot').innerHTML = foot;
    todo.card.foot = foot;
  }
  const box = el.querySelector('.qd-body');
  if (body === todo.card.body || (document.activeElement !== box && box.contains(document.activeElement))) return;
  const top = box.scrollTop;
  box.innerHTML = body;
  box.scrollTop = top;
  todo.card.body = body;
}

function todoDrawCard(items) {
  const el = document.getElementById('todo-card');
  const key = todo.sel;
  if (todoIsAnsweredKey(key)) return todoDrawAnsweredCard(el, key);
  if (!key) { todo.card = null; return todoSetHtml('card', el, todoEmptyCardHtml(items)); }
  const g = todoGateOf(key);
  if (!g) {
    todo.card = null;
    const why = todoBoardError(key);
    const text = todoGoneOf(key) ? 'この質問は、もう待っていません' : why ? `このボードを読めませんでした: ${why}` : '読み込み中…';
    const back = `<button type="button" class="tool-btn todo-back" data-todo-back aria-label="一覧に戻る" title="一覧に戻る">${qcIcon('arrow_back')}</button>`;
    return todoSetHtml('card', el, `<article class="qc todo-article"><header class="qd-head">${back}</header><div class="todo-card-empty"><p class="todo-hint">${esc(text)}</p></div></article>`);
  }
  todoDrawGateCard(el, key, g);
}

function todoDrawPop(items) {
  const pop = document.getElementById('todo-pop');
  todoSetHtml('pop', pop, `<button type="button" class="todo-pop-head" data-todo-open><b>あなたの番 ${items.count}</b><span>押すと TODO を開く</span></button>`
    + `<div class="todo-scroll">${todoListOf(items, null)}</div>`);
  todoPlace();
}

/* What is drawn follows what is known: the badge on every view, the popover while it is open, the list and the card in the TODO view.
   Each part is drawn only when its markup changed; `force` draws it anyway. */
function todoFollow(force = false) {
  if (!multiBoard) return;
  const items = todo.items = todoMine();
  todoNoteListed(items);
  // What was marked during a visit keeps its look until the person leaves the view.
  const inView = view === 'todo';
  if (todo.wasIn && !inView) todo.visit.clear();
  todo.wasIn = inView;
  if (force) todo.html = { pop: null, list: null, card: null };
  const keys = todoSelectable(items);
  // An answered gate that is still listed stays selected: it is not one of the waiting, which the pick chooses among.
  if (!todoAnsweredHas(todo.sel)) todo.sel = todoPickSelection(todo.sel, todo.keys, keys);
  if (inView && !todo.sel && todo.narrowOpen) {
    todo.narrowOpen = false;
    if (history.state?.adjTodoDetail) history.replaceState(sheetMarks(history.state), '', urlOf());
    syncNarrowPane();
  }
  todo.keys = keys;
  if (inView) {
    if (todo.popOpen) todoPopClose();
    // A row to read stays unseen only while it is the selected one.
    for (const [k, kind] of todo.visit) if (kind === 'read' && k !== todo.sel) todo.visit.delete(k);
    // The one-tap rows are in front of the person as they are drawn (unless hidden behind the detail card at ≤ 720px);
    // the card marks the row to read as it is drawn, so it comes first and the badge follows.
    if (!isNarrowViewport() || !todo.narrowOpen) {
      todoMarkSeen(todoMarkEntries(items).filter(e => e.kind === 'clean' || e.kind === 'prompt' || e.kind === 'pull' || (e.kind === 'quick' && todoGateOf(e.key))));
    }
    todoDrawCard(items);
    todoDrawBadge(items);
    todoDrawList(items);
  } else {
    todoDrawBadge(items);
    if (todo.popOpen) todoDrawPop(items);
  }
  todoPruneOpened();
}

// Another organisation was selected: the badge, the popover and the view are of that one.
onOrgChange(() => { todoFollow(true); if (todoBoardsWanted()) todoLoadBoards(); todoLoadAnswered(); });

registerView('todo-view', { render: () => todoFollow() });
questionReadListeners.push(() => { if (view === 'todo') todoFollow(); });

/* Called every round, whichever view is on: the boards of the list are read only while it is shown, and the badge follows the documents. */
async function todoPoll() {
  if (todoBoardsWanted()) await todoLoadBoards();
  await todoLoadAnswered();
  todoFollow();
}

/* The view was left: what was marked during the visit is drawn seen from now on. */
function todoLeave() {
  todo.visit.clear();
  todo.wasIn = false;
}

/* ── Opening the view ── */

/* The TODO view, with `sel` selected when it is given. */
function todoOpen(sel = null) {
  if (sel) todo.sel = sel;
  if (view !== 'todo') go({ board: 'all', view: 'todo', task: null, pane: 'detail' });
  if (sel && isNarrowViewport() && !todo.narrowOpen) {
    todo.narrowOpen = true;
    if (typeof narrowLastRemember === 'function') narrowLastRemember('todo:', { kind: 'todo', key: sel });
    history.pushState({ adjTodoDetail: true }, '', urlOf());
    syncNarrowPane();
  }
  todoFollow(true);
}

function todoSelect(key) {
  todo.sel = key;
  if (isNarrowViewport() && !todo.narrowOpen) {
    todo.narrowOpen = true;
    if (typeof narrowLastRemember === 'function') narrowLastRemember('todo:', { kind: 'todo', key });
    history.pushState({ adjTodoDetail: true }, '', urlOf());
  } else if (isNarrowViewport() && todo.narrowOpen && key && typeof narrowLastRemember === 'function') {
    narrowLastRemember('todo:', { kind: 'todo', key });
  }
  syncNarrowPane();
  // Choosing an answered card again tries a board whose state could not be read once more.
  const failed = todoIsAnsweredKey(key) ? todo.boards[todoAnsweredFind(key)?._slug] : null;
  if (failed?.error) failed.at = 0;
  todoFollow(true);
}

/* ── The popover ── */

const todoTabEl = () => document.getElementById('nav-todo');
const todoPopEl = () => document.getElementById('todo-pop');
const todoInside = el => !!el && (todoTabEl().contains(el) || todoPopEl().contains(el));

/* Beside the rail, with no gap the pointer would cross; kept inside the window. */
function todoPlace() {
  const pop = todoPopEl();
  if (pop.hidden) return;
  const r = todoTabEl().getBoundingClientRect();
  const w = Math.min(380, window.innerWidth - 16);
  pop.style.width = `${w}px`;
  const h = pop.offsetHeight;
  const left = r.right;
  const top = r.top;
  pop.style.left = `${Math.max(8, Math.min(left, window.innerWidth - w - 8))}px`;
  pop.style.top = `${Math.max(8, Math.min(top, window.innerHeight - h - 8))}px`;
}

function todoPopOpen() {
  clearTimeout(todo.timer);
  // Not in the TODO view, which has the list itself, and not under a dialog.
  if (todo.popOpen || view === 'todo' || questionDialogEl().open || !multiBoard) return;
  todo.popOpen = true;
  todoPopEl().hidden = false;
  todo.html.pop = null;
  todoFollow();
  todoLoadBoards();
}

function todoPopClose({ focusTab = false } = {}) {
  clearTimeout(todo.timer);
  if (!todo.popOpen) return;
  const had = todoPopEl().contains(document.activeElement);
  todo.popOpen = false;
  todoPopEl().hidden = true;
  todo.html.pop = null;
  if (focusTab || had) todoTabEl().focus({ preventScroll: true });
}

/* The popover opens a moment after the pointer arrives, and closes a moment after it has left both the entry and the popover. */
function todoPopSchedule() {
  clearTimeout(todo.timer);
  if (todo.over.tab || todo.over.pop) {
    if (!todo.popOpen) todo.timer = setTimeout(todoPopOpen, TODO_POP_OPEN_MS);
  } else if (todo.popOpen) {
    todo.timer = setTimeout(() => { if (!todo.over.tab && !todo.over.pop && !todoInside(document.activeElement)) todoPopClose(); }, TODO_POP_CLOSE_MS);
  }
}

for (const [name, el] of [['tab', todoTabEl()], ['pop', todoPopEl()]]) {
  el.addEventListener('pointerenter', () => {
    todo.over[name] = true;
    // The wish to look is the hint to read the boards, so the questions are in by the time it is open.
    if (name === 'tab' && view !== 'todo') { todoLoadBoards(); }
    todoPopSchedule();
  });
  el.addEventListener('pointerleave', () => { todo.over[name] = false; todoPopSchedule(); });
}
todoTabEl().addEventListener('focus', () => { if (todoTabEl().matches(':focus-visible')) { todoLoadBoards(); todoPopOpen(); } });
// Focus moving on to something outside both closes it. A click that moves no focus (nothing focused is under the pointer) is not a move.
document.addEventListener('focusout', e => {
  if (todo.popOpen && e.relatedTarget && todoInside(e.target) && !todoInside(e.relatedTarget)) todoPopClose();
});
document.addEventListener('pointerdown', e => { if (todo.popOpen && !todoInside(e.target)) todoPopClose(); });
document.addEventListener('keydown', e => {
  // An open dialog takes Escape, whichever it is.
  if (e.key !== 'Escape' || !todo.popOpen || e.isComposing || e.keyCode === 229 || document.querySelector('dialog[open]')) return;
  e.preventDefault();
  todoPopClose({ focusTab: true });
});
window.addEventListener('resize', todoPlace);

/* ── Clicks ── */

const TODO_FOCUSABLE = 'button:not([disabled]), a[href]';
function todoRefocus(box, index) {
  const all = [...box.querySelectorAll(TODO_FOCUSABLE)];
  (all[Math.min(index, all.length - 1)] || (box.id === 'todo-pop' ? todoTabEl() : null))?.focus({ preventScroll: true });
}

/* A press on a merged session's 「片付ける」 or 「残す」: the button is out of reach while its request is, and the focus moves on to the row that
   takes its place when the row goes. */
function todoAskClick(b, box) {
  if (b.disabled) return;
  const at = box.id !== 'todo-card' ? [...box.querySelectorAll(TODO_FOCUSABLE)].indexOf(b) : -1;
  b.disabled = true;
  workAskPress(b.dataset.wkAskAct, b.dataset.wkAskBoard, b.dataset.wkAskSid)
    .then(() => refreshWork(true))
    .then(() => {
      todoFollow(true);
      if (at >= 0 && (!document.activeElement || document.activeElement === document.body)) todoRefocus(box, at);
    });
}

function todoPromptClick(b, box) {
  if (b.disabled) return;
  const at = box.id !== 'todo-card' ? [...box.querySelectorAll(TODO_FOCUSABLE)].indexOf(b) : -1;
  const { wkPromptBoard, wkPromptSession, wkPromptId, wkPromptKey: key } = b.dataset;
  workPromptPress(wkPromptBoard, wkPromptSession, wkPromptId, key)
    .then(() => {
      todoFollow(true);
      if (at >= 0 && (!document.activeElement || document.activeElement === document.body)) todoRefocus(box, at);
    });
}

function todoClick(e) {
  if (e.target.closest('[data-todo-back]')) return void mobileBackToList();
  const promptKey = e.target.closest('[data-wk-prompt-key]');
  if (promptKey) return todoPromptClick(promptKey, e.currentTarget);
  const promptTerm = e.target.closest('[data-wk-prompt-terminal]');
  if (promptTerm) {
    const { wkPromptBoard, wkPromptTerminal: sid } = promptTerm.dataset;
    const r = typeof workRows === 'function' ? workRows().find(x => (x.board === wkPromptBoard || x.hubSlug === wkPromptBoard) && x.s?.id === sid) : null;
    if (typeof personaChatAnswerInTerm === 'function') personaChatAnswerInTerm(`${r?.board || wkPromptBoard}/${sid}`);
    if (r && typeof selectWorkRow === 'function') return selectWorkRow(r);
    if (typeof go === 'function') go({ board: wkPromptBoard || 'all', view: 'work', task: SESS_REF + sid });
    return;
  }
  const ask = e.target.closest('[data-wk-ask-act]');
  if (ask) return todoAskClick(ask, e.currentTarget);
  if (e.target.closest('[data-todo-ans-toggle]')) return todoAnsweredToggle();
  const pull = e.target.closest('[data-todo-pull]');
  if (pull) {
    todoPopClose();
    return othersOpenReceived(pull.dataset.todoPull);
  }
  const row = e.target.closest('[data-todo-sel]');
  if (row) return e.currentTarget.id === 'todo-pop' ? todoOpen(row.dataset.todoSel) : todoSelect(row.dataset.todoSel);
  if (e.target.closest('[data-todo-open]')) return todoOpen();
  const open = e.target.closest('[data-qc-open]');
  if (open) return questionOpenLayer(open.dataset.qcOpen, open);
  const b = e.target.closest('.pick[data-choice], [data-act], [data-qc-ide]');
  if (!b || b.disabled) return;
  const key = b.closest('[data-qc-gate]')?.dataset.qcGate;
  if (b.dataset.act === 'talk') {
    const g = key && questionLive(key);
    if (!g) return note('話す', true, 'この質問は、もう待っていません');
    // As `talk` does (decide.js), which finds the gate in the page's own state and so cannot for another board's: the window of
    // the worker, or the hub's for a gate the hub opened.
    if (g.answeredByHub) focusHub(g._slug); else worktreeAct('focus', g.worktree, false, g._slug);
    return note('gate は開いたままです', false, 'タブで確認後、「解決済みとして閉じる」を押してください');
  }
  // The answered row goes; focus used to be on its button, and moves to the row that takes its place (below, else above).
  const box = e.currentTarget;
  const at = b === document.activeElement && box.id !== 'todo-card' ? [...box.querySelectorAll(TODO_FOCUSABLE)].indexOf(b) : -1;
  questionAct(b).then(went => {
    todoFollow(true);
    // What was just answered is now one of 回答済み, when it is open; a refused action changed nothing.
    if (went) todoLoadAnswered(true);
    if (at >= 0 && (!document.activeElement || document.activeElement === document.body)) todoRefocus(box, at);
  });
}
for (const id of ['todo-pop', 'todo-list', 'todo-card']) document.getElementById(id).addEventListener('click', todoClick);

// What is typed in the card is kept for the next time it is opened, as the dialog keeps it.
document.getElementById('todo-card').addEventListener('input', e => {
  const box = e.target.closest?.('.gate-comment');
  const key = box?.closest('[data-qc-gate]')?.dataset.qcGate;
  if (!key) return;
  if (box.value) questionDrafts.set(key, box.value); else questionDrafts.delete(key);
});

// Another tab marked something seen: the marks are read again, and what is drawn follows. Nothing is marked by this (todoMarkSeen only).
window.addEventListener('storage', e => {
  if (e.key !== null && e.key !== TODO_OPENED_KEY) return;
  todo.opened = null;
  todoFollow();
});
// A view drawn while the tab was behind marked nothing: it is in front of the person now.
document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible' && view === 'todo') todoFollow(); });
