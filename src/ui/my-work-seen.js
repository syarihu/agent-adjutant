/* ── いまの仕事: what is new and what was read ──────────────────────────────────────────────────
   Pure: these read the work document and the read marks they are handed and return, touching neither the
   page nor local storage, so `src/ui/tests/my-work-seen.test.js` runs them under `node --test`. Loaded
   after util.js (`stampSecs`) and before my-work.js, which draws and keeps the marks.

   A row holds items, one for each thing it waits on the person for, and each item has a `since`: when it
   began, on the server's clock. 新着 is a row with an item that began after the person last read it, which is
   when they saw the end of its chat, saw its terminal (or opened a session-less row while it was on screen),
   pressed "mark all read", or acted on it (answered a gate, typed into its session). Merely drawing a row in a
   background tab, behind a dialog, in a hidden/inert pane on a phone, or via automatic selection reads nothing.
   Each time is a number of seconds, as a mark keeps it:
     left     the person left the row after opening it, or pressed "mark all read". Only 離れていた間に (#556)
              reads it; it no longer decides what is new
     read     the person saw the row's chat end / terminal / opened panel on screen, or pressed "mark all read"
     back     the person took the park off the task: the row is new again from then
     cleared  the legacy ✓ of an earlier version, read as `read`
     parked   the start of the newest park of the task this browser saw (#555). A parked task is never new and
              is listed where its state puts it; when the park is gone and this was seen, `workParkPatches`
              writes `back`, so a row with something still open returns to 新着. Park and un-park both while no
              tab is open are not seen.

   The chat's own seen cursor is kept separately per repository (`adj.chatSeen.<nwo>`, helpers below) so
   `adj.seenWork.<nwo>` stays backward-compatible and future cross-device sync (#1349) can handle each cleanly. */

const WORK_HUB_REF = 'hub:';
const WORK_SESS_REF = 'session:';
/* The ref of a row that is only a gate, when no hub or session can hold it. */
const WORK_GATE_REF = 'gate:';
/* The PR turns that are the person's to act on, as the server names them. */
const WORK_PR_WORDS = {
  changes: '修正の依頼が残ったまま',
  'ci-failed': 'CI が落ちたまま',
  merge: 'マージ待ち',
  closed: '閉じられたまま',
};
/* How long a mark is kept for a row that is no longer listed. */
const WORK_MARK_KEPT_SECS = 7 * 86400;

/* The session of two that a row shows: one that runs over one that is gone, then the one heard from last. */
function workBetterSession(a, b) {
  if (!!a.present !== !!b.present) return !!a.present;
  return (a.agentSession?.updatedAt || a.phaseAt || 0) > (b.agentSession?.updatedAt || b.phaseAt || 0);
}

/* The open gates of the work document, oldest first. `entries` is `workEntries(doc, isGateDone)`, which leaves out the ones
   answered on this page. A task that is parked is set aside on purpose, so its gate is not a wait. `id` is the gate's ref as
   `gateRef` names it (`<board>/<gate id>`), `board` its board's slug and `gateId` its own id; `entryId` is the entry the gate
   is on and `parent` the key of its task's parent. */
function workWaits(entries) {
  const out = [];
  for (const e of entries || []) {
    if ((e.items || []).some(i => i.kind === 'parked')) continue;
    for (const g of e.gates || []) {
      const cut = String(g.key).lastIndexOf('/');
      out.push({ key: g.key, id: g.key, board: String(g.key).slice(0, Math.max(cut, 0)), gateId: String(g.key).slice(cut + 1), entryId: e.id,
        parent: e.task?.parent || null, kind: g.gate, since: g.since, nwo: e.nwo, title: e.task?.title || e.gateTitle || g.title || e.ref, taskId: e.task?.id || null });
    }
  }
  // A gate with no time is last, not first: nothing says it has waited.
  const at = w => (Number.isFinite(w.since) ? w.since : Infinity);
  return out.sort((a, b) => (at(a) === at(b) ? 0 : at(a) < at(b) ? -1 : 1));
}

/* The rows of the work document as entries, one to a row id (`<board>/<ref>`, the board the server says owns
   it): the task, or `hub:<id>`, or `session:<id>`. A task or parent-task hub that waits on the person with no
   session is an entry too, so what has nothing running is not lost. `isGateDone` says of `<slug>/<id>` whether
   the person answered that gate on this page, which the document does not yet know. */
function workEntries(doc, isGateDone = () => false) {
  const out = [];
  for (const repo of doc?.repos || []) {
    const byId = new Map();
    const entry = (board, ref) => {
      const id = `${board}/${ref}`;
      if (!byId.has(id)) byId.set(id, { id, nwo: repo.nwo, board, ref, row: null, task: null, session: null, isHub: false, gates: [], items: [] });
      return byId.get(id);
    };
    // The gates of the repository, once each, whichever of the places below names them first.
    const seen = new Set();
    const addGate = (e, slug, gate, openedAt) => {
      const key = `${slug}/${gate.id}`;
      if (seen.has(key) || isGateDone(key)) return;
      seen.add(key);
      e.gates.push({ kind: 'gate', gate: gate.kind, title: gate.title || '', since: stampSecs(openedAt), key });
    };

    for (const r of repo.rows || []) {
      const task = r.task || null;
      const isHub = r.session.kind === 'hub';
      const e = entry(r.board, task ? task.id : isHub ? WORK_HUB_REF + r.session.id : WORK_SESS_REF + r.session.id);
      // Of several sessions of one task, the one the list shows.
      if (e.session && !workBetterSession(r.session, e.session)) continue;
      Object.assign(e, { row: r, task, session: r.session, isHub });
    }
    for (const h of repo.hubSessions || []) {
      Object.assign(entry(h.board, WORK_HUB_REF + h.session.id), { row: h, session: h.session, isHub: true });
    }
    // Gates and PRs on a task: what the person has to do for a task that may have no session.
    const orphans = [];
    for (const t of repo.turns || []) {
      for (const g of t.gates || []) {
        const id = t.task?.id;
        // A gate whose task the board does not list (the turn has none, whatever `gate.task` names) is the waiting of the
        // session it was opened from, or its own row, below: a row keyed by a task nobody can open could not be judged.
        if (!id) { orphans.push(g); continue; }
        const e = entry(t.board, id);
        if (!e.task && t.task) e.task = t.task;
        addGate(e, g.slug, g, g.openedAt);
      }
      if (t.task) {
        const e = entry(t.board, t.task.id);
        if (!e.task) e.task = t.task;
      }
    }
    for (const e of [...byId.values()]) {
      const w = e.session?.waiting;
      if (w) addGate(e, w.slug, w, w.openedAt);
    }
    // A gate no session waits on (its hub is gone, or its `waiting` names another gate) is the hub's of its board, else its own.
    for (const g of orphans) {
      if (seen.has(`${g.slug}/${g.id}`) || isGateDone(`${g.slug}/${g.id}`)) continue;
      const hub = [...byId.values()].find(e => e.isHub && e.board === g.slug);
      const e = hub || entry(g.slug, `${WORK_GATE_REF}${g.slug}/${g.id}`);
      if (!hub) e.gateTitle = g.title || '';
      addGate(e, g.slug, g, g.openedAt);
    }
    for (const e of byId.values()) {
      e.items = workItems(e);
      out.push(e);
    }
  }
  return out;
}

/* The row to open after the person has dealt with `currentId`, when 「処理したら次へ」 is on: the next of `order` (the ids of 新着
   in the order the list draws them) that is still new (`newIds`), else the first that is left, else null (none is left: stay).
   The row just dealt with is never the answer, whether or not it is still new. */
function workNextNew(order, currentId, newIds) {
  const fresh = new Set(newIds);
  const live = id => id !== currentId && fresh.has(id);
  const at = order.indexOf(currentId);
  return (at < 0 ? undefined : order.slice(at + 1).find(live)) ?? order.find(live) ?? null;
}

/* What an entry waits on the person for, with when each began. The ledger's times are the status's own
   (`updatedAt` moves only when the status changes), so a session that goes on waiting is one item. A
   parent-task hub that finishes a turn is not one: it is a hub, and has nothing to clear. */
function workItems(e) {
  const items = [...e.gates];
  const a = e.session?.present ? e.session.agentSession : null;
  if (a && !a.error) {
    const since = a.updatedAt ?? null;
    if (a.status === 'waiting') items.push({ kind: 'permission', since });
    else if (a.status === 'failed') items.push({ kind: 'failed', since });
    else if (a.status === 'done' && !e.isHub && !e.gates.length) items.push({ kind: 'done', since });
  }
  const t = e.task;
  const park = parkOf(t);
  if (park) items.push({ kind: 'parked', reason: park.reason, text: park.text || '', since: stampSecs(park.since) });
  if (t?.waitsOnPerson && WORK_PR_WORDS[t.prTurn]) items.push({ kind: 'pr', turn: t.prTurn, since: stampSecs(t.prTurnAt) });
  return items;
}

/* When the person last acted on the entry other than by leaving it: answered a gate of its task, or typed into
   its session, wherever they did it. -Infinity when never. */
function workActedAt(e) {
  const times = [stampSecs(e.task?.gateAnsweredAt), e.session?.present ? e.session.agentSession?.lastPromptAt : null];
  return Math.max(-Infinity, ...times.filter(x => Number.isFinite(x)));
}

/* The time the person read the row, as a mark keeps it (-Infinity when never). `cleared` is the ✓ of an earlier version. */
const workReadAt = (mark = {}) => Math.max(-Infinity, ...[mark.read, mark.cleared].filter(Number.isFinite));

/* The items still on the person's list. A finished (done, failed) item that began before the row was read is not: it only
   asked to be taken notice of, so that a repository with nothing else going on can drop out of the list (#600). A gate, a
   permission wait, a park or a PR still waits on the person, read or not. */
function workLiveItems(items, mark = {}, actedAt = -Infinity) {
  // Acting on the row (answering, typing into its session) reads it as pressing 既読 does.
  const read = Math.max(workReadAt(mark), Number.isFinite(actedAt) ? actedAt : -Infinity);
  return items.filter(i => !((i.kind === 'done' || i.kind === 'failed') && Number.isFinite(read) && (i.since == null || i.since <= read)));
}

/* 'new' or null: a row is new when something began after it was last read, or it was sent back (un-parked) since. */
function workSeenClass(items, mark = {}, actedAt = -Infinity) {
  const live = workLiveItems(items, mark, actedAt);
  if (!live.length) return null;
  // Set aside on purpose: never new, whatever the marks say.
  if (live.some(i => i.kind === 'parked')) return null;
  const read = Math.max(workReadAt(mark), Number.isFinite(actedAt) ? actedAt : -Infinity);
  if (Number.isFinite(mark.back) && mark.back > read) return 'new';
  // An item with no time (a PR record from before the time was kept) is new until the row has been read once.
  const fresh = i => i.since == null ? read === -Infinity : i.since > read;
  return live.some(fresh) ? 'new' : null;
}

/* The class of an entry among the marks of its repository (`id` to mark). */
function workClassOf(e, marks) {
  return workSeenClass(e.items, marks?.[e.id] || {}, workActedAt(e));
}

/* The words of a parked row. `now` (the server's seconds), when given, puts how long the park has lasted after them. */
function workParkedText(item, now = null) {
  const age = now != null && Number.isFinite(item.since) ? ` · ${agoLabel(minutesSince(item.since, now))}から` : '';
  return `置いている — ${parkText(item)}${age}`;
}

/* ── the marks ── */

/* What to write on the marks (`[id, patch]`) for the parks and un-parks the document shows that the marks do not yet
   know. A parked entry remembers the start of its park (`parked`). One that was seen parked and is not any more goes back
   to 新着 (`back` is `now`), once: `back` then passes `parked`, which is what is asked. Times only move later, so a
   second call over the marks it wrote answers nothing. */
function workParkPatches(entries, marks, now) {
  const out = [];
  for (const e of entries) {
    const mark = marks?.[e.id] || {};
    const park = e.items.find(i => i.kind === 'parked');
    if (park) {
      const since = Number.isFinite(park.since) ? park.since : 0;
      if (!(mark.parked >= since)) out.push([e.id, { parked: since }]);
    } else if (Number.isFinite(mark.parked) && !(mark.back >= mark.parked)) out.push([e.id, { back: now }]);
  }
  return out;
}

/* What local storage held, read as marks: anything that is not an object of objects of times is dropped, so
   a damaged or foreign value is no marks and not an error. */
function workParseMarks(text) {
  let raw;
  try { raw = JSON.parse(text); } catch (e) { return {}; }
  const out = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const [id, m] of Object.entries(raw)) {
    if (id === '__proto__' || !m || typeof m !== 'object' || Array.isArray(m)) continue;
    const mark = {};
    for (const f of ['left', 'read', 'back', 'cleared', 'parked']) if (typeof m[f] === 'number' && Number.isFinite(m[f])) mark[f] = m[f];
    if (Object.keys(mark).length) out[id] = mark;
  }
  return out;
}

/* `marks` with `patch` applied to the row `id`: a time only moves later, so a mark written from another tab,
   or from before, is never undone by an older one. */
function workMarkMerge(marks, id, patch) {
  const cur = marks[id] || {};
  const mark = { ...cur };
  for (const [f, v] of Object.entries(patch)) if (Number.isFinite(v)) mark[f] = Math.max(Number.isFinite(cur[f]) ? cur[f] : -Infinity, v);
  return { ...marks, [id]: mark };
}

/* The marks of rows that are neither listed (`liveIds`) nor touched within a week: what is kept is bounded, and
   a row that drops out of one poll and is back in the next keeps its marks. */
function workPruneMarks(marks, liveIds, now) {
  const out = {};
  for (const [id, m] of Object.entries(marks)) {
    const newest = Math.max(-Infinity, ...['left', 'read', 'back', 'cleared', 'parked'].map(f => m[f]).filter(Number.isFinite));
    if (liveIds.has(id) || newest >= now - WORK_MARK_KEPT_SECS) out[id] = m;
  }
  return out;
}

/* ── the chat's seen cursor (`adj.chatSeen.<nwo>`) ──
   Each row id maps to `{ at, talkId, seq, exAt, exSeq }`:
     at      newest server-clock second seen in the chat (or when "mark all read" was pressed)
     talkId  conversation id from `/talk` that `seq` belongs to
     seq     newest `/talk` entry `seq` seen in `talkId`
     exAt    newest hub-worker exchange timestamp (server seconds) seen
     exSeq   newest exchange `seq` seen at `exAt`
   A session with no cursor yet returns unseen = false for every message, so opening a long log
   for the first time lands at the bottom instead of marking the entire history as unseen. */

function workParseChatSeen(text) {
  let raw;
  try { raw = JSON.parse(text); } catch { return {}; }
  const out = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const [id, m] of Object.entries(raw)) {
    if (id === '__proto__' || !m || typeof m !== 'object' || Array.isArray(m)) continue;
    const c = {};
    if (typeof m.at === 'number' && Number.isFinite(m.at)) c.at = m.at;
    if (typeof m.talkId === 'string' && m.talkId) c.talkId = m.talkId;
    if (typeof m.seq === 'number' && Number.isFinite(m.seq) && m.seq >= 0) c.seq = m.seq;
    if (typeof m.exAt === 'number' && Number.isFinite(m.exAt)) c.exAt = m.exAt;
    if (typeof m.exSeq === 'number' && Number.isFinite(m.exSeq) && m.exSeq >= 0) c.exSeq = m.exSeq;
    if (Object.keys(c).length) out[id] = c;
  }
  return out;
}

/* Merge `patch` into `map[id]` monotonically: an older write from another tab never moves a cursor back. */
function workChatSeenMerge(map, id, patch) {
  if (!patch || typeof patch !== 'object') return map;
  const cur = map[id] || {};
  const next = { ...cur };
  const pAt = typeof patch.at === 'number' && Number.isFinite(patch.at) ? patch.at : null;
  const cAt = typeof cur.at === 'number' && Number.isFinite(cur.at) ? cur.at : -Infinity;
  const pTalk = typeof patch.talkId === 'string' && patch.talkId ? patch.talkId : null;
  const pSeq = typeof patch.seq === 'number' && Number.isFinite(patch.seq) && patch.seq >= 0 ? patch.seq : null;
  if (pAt != null) {
    next.at = Math.max(cAt, pAt);
    // An at-only advance (such as "mark all read") supersedes an older (talkId, seq) cursor so pre-read messages stay read.
    if (pAt > cAt && !(pTalk && pSeq != null)) {
      delete next.talkId;
      delete next.seq;
    }
  }

  if (pTalk && pSeq != null) {
    if (!cur.talkId) {
      next.talkId = pTalk;
      next.seq = pSeq;
    } else if (cur.talkId === pTalk) {
      next.seq = Math.max(Number.isFinite(cur.seq) ? cur.seq : 0, pSeq);
    } else if ((pAt ?? -Infinity) > cAt) {
      // A newer conversation started (seq reset to 1): replace only when its timestamp is newer.
      next.talkId = pTalk;
      next.seq = pSeq;
    }
  }

  const pExAt = typeof patch.exAt === 'number' && Number.isFinite(patch.exAt) ? patch.exAt : null;
  const pExSeq = typeof patch.exSeq === 'number' && Number.isFinite(patch.exSeq) && patch.exSeq >= 0 ? patch.exSeq : null;
  if (pExAt != null) {
    const cExAt = typeof cur.exAt === 'number' && Number.isFinite(cur.exAt) ? cur.exAt : -Infinity;
    const cExSeq = typeof cur.exSeq === 'number' && Number.isFinite(cur.exSeq) ? cur.exSeq : -Infinity;
    if (pExAt > cExAt) {
      next.exAt = pExAt;
      if (pExSeq != null) next.exSeq = pExSeq;
      else delete next.exSeq;
    } else if (pExAt === cExAt && pExSeq != null && pExSeq > cExSeq) {
      next.exSeq = pExSeq;
    }
  }

  return { ...map, [id]: next };
}

function workPruneChatSeen(map, liveIds, now) {
  const out = {};
  for (const [id, c] of Object.entries(map)) {
    const newest = Math.max(-Infinity, ...[c.at, c.exAt].filter(Number.isFinite));
    if (liveIds.has(id) || newest >= now - WORK_MARK_KEPT_SECS) out[id] = c;
  }
  return out;
}

/* Whether one combined-timeline chat entry is unseen given `cursor` and the current `talkId`.
   Returns false when `cursor` is null/empty (first visit on a session must not treat the whole log as unseen)
   or when `entry` is an optimistic pending send. */
function workChatEntryUnseen(entry, cursor, talkId) {
  if (!cursor || typeof cursor !== 'object' || !entry || typeof entry !== 'object') return false;
  if (entry.pending === true) return false;
  if (entry.kind === 'exchange' && entry.x) {
    const x = entry.x;
    if (!Number.isFinite(x.at)) return false;
    if (Number.isFinite(cursor.exAt)) {
      if (x.at !== cursor.exAt) return x.at > cursor.exAt;
      return Number.isFinite(cursor.exSeq) && Number.isFinite(x.seq) && x.seq > cursor.exSeq;
    }
    return Number.isFinite(cursor.at) && x.at > cursor.at;
  }
  const at = entry.orderAt ?? entry.at;
  if (cursor.talkId && talkId && cursor.talkId === talkId && Number.isFinite(cursor.seq)) {
    return Number.isFinite(entry.seq) && entry.seq > cursor.seq;
  }
  return Number.isFinite(cursor.at) && Number.isFinite(at) && at > cursor.at;
}

/* Build a cursor patch that covers the given conversation entries and exchange entries. */
function workChatCursorOf(entries, exchangeEntries, talkId, fallbackAt = null) {
  let at = Number.isFinite(fallbackAt) ? fallbackAt : -Infinity;
  let seq = null;
  for (const e of entries || []) {
    if (!e || e.pending === true) continue;
    const eAt = e.orderAt ?? e.at;
    if (Number.isFinite(eAt) && eAt > at) at = eAt;
    if (Number.isFinite(e.seq) && (seq == null || e.seq > seq)) seq = e.seq;
  }
  let exAt = -Infinity;
  let exSeq = null;
  for (const x of exchangeEntries || []) {
    if (!x || !Number.isFinite(x.at)) continue;
    if (x.at > exAt) {
      exAt = x.at;
      exSeq = Number.isFinite(x.seq) ? x.seq : null;
    } else if (x.at === exAt && Number.isFinite(x.seq) && (exSeq == null || x.seq > exSeq)) {
      exSeq = x.seq;
    }
  }
  const patch = {};
  if (Number.isFinite(at)) patch.at = at;
  if (typeof talkId === 'string' && talkId && seq != null) {
    patch.talkId = talkId;
    patch.seq = seq;
  }
  if (Number.isFinite(exAt)) {
    patch.exAt = exAt;
    if (exSeq != null) patch.exSeq = exSeq;
  }
  return patch;
}

/* Whether a non-chat view (terminal, stopped session, or session-less row) has settled enough to be marked read.
   Prevents marking a row read while another board's state or terminal is still loading (before chat can mount). */
function workNonChatReady({
  workDoc = false,
  stateLoaded = false,
  hasRow = false,
  hasSession = false,
  sessionPresent = false,
  hasOwn = false,
  termMounted = false,
  chatPossible = false,
  chatMode = '',
  narrowDragging = false,
} = {}) {
  if (!workDoc || narrowDragging || chatMode === 'chat' || !hasRow) return false;
  if (!hasSession || !sessionPresent) return true;
  if (!stateLoaded) return false;
  if (!hasOwn) return true;
  if (chatMode === 'term') return termMounted;
  if (chatPossible) return false;
  return termMounted;
}
