/* ── Chat view for sessions with a name: the pure half (persona-chat-view.js draws and wires it) ────────────────────────
   While the chat setting is on and the selected session has a persona, with or without a character, a team-style chat view covers the
   terminal stage below the question strip. This file holds the log merging, message grouping, tool-run folding,
   pending-send pruning and HTML builders as pure functions of their arguments; they touch neither the DOM nor the network, so
   `src/ui/tests/persona-chat.test.js` runs them under `node --test`. Loaded after `persona-talk.js`; uses `esc`, `md` and `pad2`
   (util.js) and `personaName` / `personaIconHtml` (persona.js) when called. */

/* Maximum gap in seconds between consecutive messages from the same speaker to stay under one header. */
const PC_GAP_SEC = 300;
/* Maximum number of log entries retained in memory per session key. */
const PC_MAX_ENTRIES = 500;
/* Maximum age in seconds for an optimistic pending prompt row before it is dropped. */
const PC_PENDING_TTL_SEC = 60;
/* Composer notice shown while the terminal itself asks (a terminal prompt, merged-session line, or permission wait): typing stays open, sending stops. */
const PC_ASKING_TEXT = 'ターミナルが答えを待っています。ターミナルで答えるまで送れません（書いておくことはできます）';
/* Entry kinds shown in the chat log; any other kind is ignored. */
/* Why sending is stopped before a session has reported anything. */
const PC_STARTING_TEXT = 'エージェントからまだ報告がないため、送れません（書いておくことはできます）。起動時の確認が出ているか、adjutant の hook が入っていない可能性があります。ターミナルで確かめてください';
const PC_KINDS = new Set(['prompt', 'notice', 'tool', 'reply']);
/* The popover of an exchange message: its distance from the pane's edges and from the mention, and the least height a side of the
   mention has to offer before the popover takes the pane's whole height instead. */
const PC_POP_MARGIN = 8;
const PC_POP_GAP = 4;
const PC_POP_MIN_PX = 120;

/* Identifies the Claude Code notification wrapper at the start of `text` ('task', 'agent', or ''). */
function personaChatNoticeTag(text) {
  const trimmed = String(text ?? '').trimStart();
  if (trimmed.startsWith('<task-notification>')) return 'task';
  if (trimmed.startsWith('<agent-message ') || trimmed.startsWith('<agent-message>')) return 'agent';
  return '';
}

/* Whether a log entry is a system-injected notification (logged as `notice`, or a legacy non-pending `prompt` starting with a notice tag). */
function personaChatIsNotice(entry) {
  if (!entry || typeof entry !== 'object') return false;
  if (entry.kind === 'notice') return true;
  return entry.kind === 'prompt' && !entry.pending && Boolean(personaChatNoticeTag(entry.text));
}

/* Summarises a notification entry's raw text (and optional `notice` sub-kind) into `{ label, detail, failed, icon, tone }`
   for its folded system line. Only a completed task gets the check mark; a missing or unknown status is not taken as finished.
   `tone` names the line's colour ('task' for a completed task, 'agent' for a sub-agent's report, '' for gray). */
function personaChatNoticeInfo(text, notice = null) {
  if (notice === 'started') {
    return { label: 'adjutant がセッションを始めました', detail: '', failed: false, icon: 'play_circle', tone: '' };
  }
  if (notice === 'resumed') {
    return { label: 'adjutant がセッションを再開しました', detail: '', failed: false, icon: 'replay', tone: '' };
  }
  const raw = String(text ?? '');
  const tag = personaChatNoticeTag(raw);
  if (tag === 'agent') {
    return { label: 'サブエージェントの報告が届きました', detail: '', failed: false, icon: 'smart_toy', tone: 'agent' };
  }
  if (tag === 'task') {
    const statusMatch = raw.match(/<status>([\s\S]*?)<\/status>/);
    const status = statusMatch ? statusMatch[1].trim() : '';
    const summaryMatch = raw.match(/<summary>([\s\S]*?)<\/summary>/);
    const detail = summaryMatch ? summaryMatch[1].replace(/\s+/g, ' ').trim() : '';
    if (status === 'failed') {
      return { label: 'バックグラウンドタスクが失敗しました', detail, failed: true, icon: 'error', tone: '' };
    }
    if (status === 'killed') {
      return { label: 'バックグラウンドタスクが止められました', detail, failed: true, icon: 'error', tone: '' };
    }
    if (status === 'completed') {
      return { label: 'バックグラウンドタスクが終わりました', detail, failed: false, icon: 'task_alt', tone: 'task' };
    }
    return { label: 'バックグラウンドタスクの通知', detail, failed: false, icon: 'notifications', tone: '' };
  }
  return { label: '通知', detail: '', failed: false, icon: 'notifications', tone: '' };
}

/* True when the main pointer is coarse (e.g. a phone or tablet). Alias for the shared helper in util.js. */
const personaChatCoarsePointer = isCoarsePointer;

/* Hint for the on-screen keyboard's return key matching the current Enter rule. */
const personaChatEnterKeyHint = (coarse = personaChatCoarsePointer()) => (coarse ? 'enter' : 'send');

/* Placeholder text for the composer, naming the persona and the Enter rule for the current main pointer. */
const personaChatPlaceholder = (name, coarse = personaChatCoarsePointer()) => (coarse
  ? `${name} にメッセージを送る… (Enter で改行 / 送信ボタンで送信)`
  : `${name} にメッセージを送る… (Enter で送信 / Shift+Enter で改行)`);

/* Normalises a suggestion returned by `/api/sessions/<id>/suggestion` into a non-empty plain string, or ''. */
function personaChatNormalizeSuggestion(raw) {
  if (typeof raw !== 'string') return '';
  const text = raw.replace(/\r/g, '').trim();
  if (!text || text.includes('\0')) return '';
  return text;
}

/* Whether the chat view should poll for and show a Claude Code prompt suggestion right now. */
function personaChatSuggestionEligible({ agent = '', present = false, state = '', why = '', draft = '' } = {}) {
  return Boolean(present && agent === 'claude' && state === 'done' && !why && !String(draft ?? ''));
}

/* Returns the suggestion text to place into an empty composer on Tab or tap, or null when it must not be accepted. */
function personaChatAcceptSuggestion(currentValue, suggestion, { composing = false } = {}) {
  if (composing) return null;
  if (String(currentValue ?? '')) return null;
  const text = personaChatNormalizeSuggestion(suggestion);
  return text || null;
}

/* ── Slash-skill suggestions in the composer ── */
const PC_SKILL_RECENTS_KEY = 'adj-skill-recents';
const PC_SKILL_RECENTS_MAX = 20;
const PC_SKILL_DESC_MAX = 240;

/* Returns the filter query after a leading `/` when the composer is completing a skill name, or null otherwise.
   Paths such as `/Users/x`, `/` in the middle of a message, and anything after whitespace (arguments) return null. */
function personaChatSkillQuery(text) {
  const s = String(text ?? '');
  const m = /^\/([^\s/]*)$/.exec(s);
  return m ? m[1] : null;
}

/* Cuts a skill description to its first non-empty line, bounded to `max` Unicode code points. */
function personaChatCutSkillDesc(raw, max = PC_SKILL_DESC_MAX) {
  const first = String(raw ?? '').replace(/\r/g, '').split('\n').map(l => l.trim()).find(Boolean) || '';
  const chars = [...first];
  if (chars.length <= max) return first;
  return `${chars.slice(0, Math.max(0, max - 1)).join('')}…`;
}

/* Defensively normalises skills returned by `/api/sessions/<id>/skills` into deduplicated `{ name, description }` items. */
function personaChatNormalizeSkills(raw) {
  if (!Array.isArray(raw)) return [];
  const seen = new Set();
  const out = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    const name = typeof item.name === 'string' ? item.name.trim() : '';
    if (!name || name.length > 128 || /[\s\u0000-\u001f\u007f/]/.test(name)) continue;
    if (seen.has(name)) continue;
    seen.add(name);
    out.push({ name, description: personaChatCutSkillDesc(item.description) });
  }
  return out;
}

/* Classifies how `item` matches a query using the filter's case-insensitive rule:
   'prefix', 'substring', 'description', or ''. */
function personaChatSkillMatchKind(item, query) {
  const q = String(query ?? '').trim().toLowerCase();
  if (!q) return '';
  const nameLow = String(item?.name ?? '').toLowerCase();
  const descLow = String(item?.description ?? '').toLowerCase();
  if (nameLow.startsWith(q)) return 'prefix';
  if (nameLow.includes(q)) return 'substring';
  if (descLow.includes(q)) return 'description';
  return '';
}

/* Filters and orders skills for `query`:
   - Empty query: most recently used skills first (in `recents` order), then the rest in session order.
   - Non-empty query: name matches first (prefix before substring), then description matches, case-insensitive (Japanese included). */
function personaChatFilterSkills(skills, query, recents = []) {
  const list = Array.isArray(skills) ? skills : [];
  if (!list.length) return [];
  const rank = new Map();
  if (Array.isArray(recents)) {
    recents.forEach((name, i) => {
      if (typeof name === 'string' && !rank.has(name)) rank.set(name, i);
    });
  }
  const byRecent = (a, b) => {
    const ra = rank.has(a.name) ? rank.get(a.name) : Infinity;
    const rb = rank.has(b.name) ? rank.get(b.name) : Infinity;
    return ra !== rb ? ra - rb : 0;
  };
  const q = String(query ?? '').trim().toLowerCase();
  if (!q) {
    return list.slice().sort(byRecent);
  }
  const namePrefix = [];
  const nameSub = [];
  const descSub = [];
  for (const item of list) {
    const kind = personaChatSkillMatchKind(item, q);
    if (kind === 'prefix') namePrefix.push(item);
    else if (kind === 'substring') nameSub.push(item);
    else if (kind === 'description') descSub.push(item);
  }
  return namePrefix.sort(byRecent).concat(nameSub.sort(byRecent), descSub.sort(byRecent));
}

/* Whether pressing Enter while the skill list is open should take the highlighted skill instead of sending the text as typed.
   Once the highlight was moved, Enter always takes it. Otherwise it sends in one press when the query is the full name of a skill
   in the list (case-insensitive, matching the filter), or when it is an ASCII command whose highlighted entry matched only by
   description (so built-in commands like `/compact` are not turned into an unrelated skill). */
function personaChatSkillEnterTakes({ query = '', items = [], activeIndex = 0, moved = false } = {}) {
  if (!Array.isArray(items) || !items.length) return false;
  if (moved) return true;
  const q = String(query ?? '').trim().toLowerCase();
  if (!q) return true;
  if (items.some(item => String(item?.name ?? '').toLowerCase() === q)) return false;
  const picked = items[activeIndex];
  const isAsciiCommand = /^[\x21-\x7e]+$/.test(q);
  if (isAsciiCommand && personaChatSkillMatchKind(picked, q) === 'description') return false;
  return true;
}

/* Moves `name` to the front of the recent-skills list, deduplicated and capped to `max`. */
function personaChatRecordRecentSkill(recents, name, max = PC_SKILL_RECENTS_MAX) {
  const clean = typeof name === 'string' ? name.trim() : '';
  if (!clean) return Array.isArray(recents) ? recents.slice(0, max) : [];
  const next = [clean];
  for (const item of Array.isArray(recents) ? recents : []) {
    if (typeof item === 'string' && item && item !== clean) next.push(item);
    if (next.length >= max) break;
  }
  return next;
}

/* Returns the skill name invoked by a sent message (`/name` or `/name args`), only when it matches `knownSkills`. */
function personaChatSentSkill(text, knownSkills) {
  const m = /^\/([^\s/]+)(?:\s|$)/.exec(String(text ?? ''));
  if (!m) return '';
  const name = m[1];
  return Array.isArray(knownSkills) && knownSkills.some(s => s && s.name === name) ? name : '';
}

/* Renders the listbox option buttons for the currently filtered skills. All names and descriptions are escaped. */
function personaChatSkillListHtml(items, activeIndex, { id = 'pc' } = {}) {
  if (!Array.isArray(items) || !items.length) return '';
  const active = activeIndex >= 0 && activeIndex < items.length ? activeIndex : 0;
  return items.map((item, i) => {
    const selected = i === active;
    return `<button type="button" role="option" tabindex="-1" class="pc-skill-item${selected ? ' is-active' : ''}"`
      + ` id="${esc(`${id}-skill-${i}`)}" aria-selected="${selected ? 'true' : 'false'}" data-pc-skill="${esc(item.name)}" data-pc-skill-index="${i}">`
      + `<span class="pc-skill-name">/${esc(item.name)}</span>`
      + `${item.description ? `<span class="pc-skill-desc">${esc(item.description)}</span>` : ''}`
      + '</button>';
  }).join('');
}

/* The programs whose hooks log a conversation the board can read (`PROGRAMS` in src/kernel/agents/builtin.rs, by the names of their
   processes; page_words.rs checks that none is missing). */
const PC_TALK_AGENTS = {
  claude: true,
  codex: true,
  agy: true,
  antigravity: true,
};

/* Whether the board can show the conversation of session `s`: it runs one of those programs, or its hooks have reported a session all the
   same (a wrapper around one). Not known yet, while the board's state is loading, counts as readable: nothing is decided on it then. */
function personaChatReadable(s) {
  if (!s || typeof s.agent !== 'string' || !s.agent.trim()) return true;
  return Object.hasOwn(PC_TALK_AGENTS, s.agent.trim()) || Boolean(s.agentSession?.sessionId);
}

/* Accessible name for the chat region: who the chat is with, and the session's state when known. */
const personaChatLabel = (name, stateWord = '') => stateWord ? `${name} とのチャット（${stateWord}）` : `${name} とのチャット`;

/* Whether the terminal itself is asking for an answer right now (a terminal prompt, merged-session line, or permission wait).
   An open gate on the board is not counted and does not stop sending: the terminal is not asking for it. */
function personaChatAsking({ prompt = null, merged = null, permission = false } = {}) {
  return Boolean(prompt || merged || permission);
}

/* Whether session `s` is a Claude Code whose hooks have reported nothing yet. It reports as soon as it has started, so until then its
   screen may be a question from before that (whether to trust the directory), which the board cannot read: an Enter could answer it. */
function personaChatStarting(s) {
  return Boolean(s?.present && s.agent === 'claude' && !s.agentSession);
}

/* The composer's state right now: `why` is the reason sending is stopped ('' when it is allowed), and `lockInput` whether
   the input box is disabled too. A disconnected terminal (`sendWhy`) locks both and takes precedence; while the terminal is
   asking, typing stays open so a draft can be written, and only sending is stopped (text and Enter could pick an option). */
function personaChatComposer({ sendWhy = '', prompt = null, merged = null, permission = false, starting = false } = {}) {
  if (sendWhy) return { why: String(sendWhy), lockInput: true };
  if (personaChatAsking({ prompt, merged, permission })) return { why: PC_ASKING_TEXT, lockInput: false };
  if (starting) return { why: PC_STARTING_TEXT, lockInput: false };
  return { why: '', lockInput: false };
}

/* Local calendar date and HH:MM clock time for a unix-seconds timestamp, via the runtime's local Date. */
function personaChatLocalDate(secs) {
  if (typeof secs !== 'number' || !Number.isFinite(secs)) return { dayKey: '', dayLabel: '', time: '' };
  const d = new Date(secs * 1000);
  if (Number.isNaN(d.getTime())) return { dayKey: '', dayLabel: '', time: '' };
  return {
    dayKey: `${d.getFullYear()}-${d.getMonth() + 1}-${d.getDate()}`,
    dayLabel: `${d.getMonth() + 1}月${d.getDate()}日`,
    time: `${pad2(d.getHours())}:${pad2(d.getMinutes())}`,
  };
}

/* Fresh cache record for a session key before any log response has arrived. */
function personaChatEmptyHeld() {
  return { sessionId: null, entries: [], last: 0, error: null, loading: false, loaded: false };
}

/* Merges one `/api/sessions/<id>/talk?after=<after>` response into the held cache record for a session.
   Returns `{ reset: true, state }` when the conversation changed (`sessionId` differs) or the log restarted (`last < after`)
   on an incremental read (`after > 0`), telling the caller to drop what was held and immediately read again from 0.
   Otherwise returns `{ reset: false, state }` with new entries merged by rising `seq`, capped to `maxEntries`. */
function personaChatMerge(held, answer, after = 0, { maxEntries = PC_MAX_ENTRIES } = {}) {
  const cur = held || personaChatEmptyHeld();
  const prevSid = typeof cur.sessionId === 'string' && cur.sessionId ? cur.sessionId : null;
  const nextSid = typeof answer?.sessionId === 'string' && answer.sessionId ? answer.sessionId : null;
  const nextLast = typeof answer?.last === 'number' && Number.isFinite(answer.last) && answer.last >= 0 ? answer.last : 0;
  const reqAfter = typeof after === 'number' && Number.isFinite(after) && after > 0 ? after : 0;
  // An answer that names no conversation says only that there is none to read now: what is held stays until another one is named,
  // marked as such (`unnamed`), since a new session in the same place may be the one that has reported nothing yet.
  if (prevSid !== null && nextSid === null) return { reset: false, state: { ...cur, error: null, loading: false, unnamed: true } };
  const sessionChanged = prevSid !== null && nextSid !== prevSid;
  const restarted = reqAfter > 0 && nextLast < reqAfter;

  if ((sessionChanged || restarted) && reqAfter > 0) {
    return {
      reset: true,
      state: { sessionId: null, entries: [], last: 0, error: null, loading: false, loaded: false },
    };
  }

  const replace = reqAfter === 0 || sessionChanged;
  const baseEntries = replace ? [] : (Array.isArray(cur.entries) ? cur.entries : []);
  const baseLast = replace ? 0 : (typeof cur.last === 'number' && Number.isFinite(cur.last) ? cur.last : 0);
  const raw = Array.isArray(answer?.entries) ? answer.entries : [];
  const seen = new Set();
  const added = [];
  let maxSeq = baseLast;

  for (const e of raw) {
    if (!e || typeof e !== 'object') continue;
    if (typeof e.seq !== 'number' || !Number.isFinite(e.seq)) continue;
    if (e.seq <= baseLast || seen.has(e.seq)) continue;
    seen.add(e.seq);
    if (e.seq > maxSeq) maxSeq = e.seq;
    added.push(e);
  }

  let entries = added.length ? baseEntries.concat(added) : baseEntries.slice();
  if (entries.length > maxEntries) entries = entries.slice(entries.length - maxEntries);

  return {
    reset: false,
    state: {
      sessionId: replace ? nextSid : (nextSid ?? prevSid),
      entries,
      last: Math.max(baseLast, nextLast, maxSeq),
      error: null,
      loading: false,
      loaded: true,
    },
  };
}

/* Records a failed read while preserving whatever entries and cursor were already held. */
function personaChatMergeError(held, error) {
  const cur = held || personaChatEmptyHeld();
  return {
    sessionId: cur.sessionId ?? null,
    entries: Array.isArray(cur.entries) ? cur.entries : [],
    last: typeof cur.last === 'number' && Number.isFinite(cur.last) ? cur.last : 0,
    error: String(error || '不明なエラー'),
    loading: false,
    loaded: Boolean(cur.loaded),
  };
}

/* Normalises message text for matching a pending send against a logged prompt: trim and collapse whitespace. */
const personaChatNormText = text => String(text ?? '').trim().replace(/\s+/g, ' ');

/* Whether a logged prompt (normalised) is the pending text (normalised). The log keeps at most the first 50,000 characters of a
   prompt and ends a cut one with …, so a cut prompt matches a pending text that begins with what was kept. */
function personaChatSameText(logged, sent) {
  if (logged === sent) return true;
  if (!logged.endsWith('…')) return false;
  const head = logged.slice(0, -1).trimEnd();
  return head.length > 0 && sent.startsWith(head);
}

/* Drops optimistic pending prompt rows one-to-one once a distinct server `prompt` entry arrives,
   or once they are at least `ttlSec` (60 s) old on the browser's own clock (`nowSec - p.at`).
   When `p.afterSeq` is known (a finite number), matching checks `e.seq > p.afterSeq` without comparing
   the browser's and server's clocks. When nothing was known of the log at send time (`p.afterSeq` absent)
   and `p.serverAt` has been learned from the server's clock, matching checks `e.at >= p.serverAt - 2`
   (server clock vs server clock). `acked` holds the `seq` of prompts that acknowledged a row on an earlier
   call, which are skipped; `onAck(seq, serverAt)` is told each prompt this call uses and its send time
   in the server's clock (or `null` when unknown), for the caller to keep. */
function personaChatPrunePending(pending, entries, nowSec, { ttlSec = PC_PENDING_TTL_SEC, acked = null, onAck = null } = {}) {
  if (!Array.isArray(pending) || !pending.length) return [];
  const prompts = [];
  for (const e of entries || []) {
    if (e?.kind !== 'prompt' || personaChatIsNotice(e) || typeof e.seq !== 'number' || !Number.isFinite(e.seq)
      || typeof e.at !== 'number' || !Number.isFinite(e.at)) continue;
    // A prompt that acknowledged a row on an earlier call is spent: the row it took is gone, and it must not take another.
    if (acked && acked.has(e.seq)) continue;
    prompts.push({ seq: e.seq, at: e.at, norm: personaChatNormText(e.text) });
  }
  const used = new Set();
  const kept = [];
  for (const p of pending) {
    if (!p || typeof p.at !== 'number' || !Number.isFinite(p.at)) continue;
    if (typeof nowSec === 'number' && Number.isFinite(nowSec) && (nowSec - p.at) >= ttlSec) continue;
    const pNorm = personaChatNormText(p.text);
    const hasAfterSeq = typeof p.afterSeq === 'number' && Number.isFinite(p.afterSeq);
    const hasServerAt = typeof p.serverAt === 'number' && Number.isFinite(p.serverAt);
    let matched = false;
    if (hasAfterSeq || hasServerAt) {
      for (let i = 0; i < prompts.length; i++) {
        if (used.has(i)) continue;
        const afterSend = hasAfterSeq ? prompts[i].seq > p.afterSeq : prompts[i].at >= p.serverAt - 2;
        if (afterSend && personaChatSameText(prompts[i].norm, pNorm)) {
          used.add(i);
          if (typeof onAck === 'function') onAck(prompts[i].seq, hasServerAt ? p.serverAt : null);
          matched = true;
          break;
        }
      }
    }
    if (!matched) kept.push(p);
  }
  return kept;
}

/* ── The exchange between the hub and its workers (`/api/sessions/<id>/exchange`) ──
   Held beside the conversation and never in it: its `seq` is another space, and pins, pending rows and reset detection read only
   the conversation. The two are put in time order when the list is drawn. */

function personaExchangeEmptyHeld() {
  return { entries: [], last: 0, personas: {}, cards: {}, tasks: {}, hub: '', owner: '', error: null, loaded: false };
}

/* Merges one answer into the held exchange. An incremental read (`after > 0`) gives `reset: true`, telling the caller to read again
   from 0, when what is held does not reach `after` (it was dropped while the request was out), the log started over
   (`last < after`), the entries are picked otherwise (`owner`), or they are from another hub's log (`hub`, whose `seq` is its own). `personas`, `cards`,
   `tasks`, `hub` and `owner` are whole on every answer. On an incremental merge a held card or title that a retained entry still
   uses stays, since the server may have trimmed that entry from its log; the answer's values win. */
function personaExchangeMerge(held, answer, after = 0, { maxEntries = PC_MAX_ENTRIES } = {}) {
  const cur = held || personaExchangeEmptyHeld();
  const nextLast = Number.isFinite(answer?.last) && answer.last >= 0 ? answer.last : 0;
  const owner = typeof answer?.owner === 'string' ? answer.owner : '';
  const hub = typeof answer?.hub === 'string' ? answer.hub : '';
  if (after > 0 && (!cur.loaded || cur.last < after || nextLast < after || (cur.owner || '') !== owner || (cur.hub || '') !== hub)) {
    return { reset: true, state: personaExchangeEmptyHeld() };
  }
  const map = value => (value && typeof value === 'object' ? value : {});
  const base = after > 0 && Array.isArray(cur.entries) ? cur.entries : [];
  let maxSeq = after > 0 ? (cur.last || 0) : 0;
  const added = [];
  for (const e of Array.isArray(answer?.entries) ? answer.entries : []) {
    if (!e || !Number.isFinite(e.seq) || e.seq <= maxSeq) continue;
    maxSeq = e.seq;
    added.push(e);
  }
  const entries = base.concat(added).slice(-maxEntries);
  const kept = (held, fresh, used) => {
    if (after === 0) return map(fresh);
    const all = { ...map(held), ...map(fresh) };
    return Object.fromEntries(Object.entries(all).filter(([key]) => used.has(key)));
  };
  const workers = entries.map(e => e.worker);
  return {
    reset: false,
    state: {
      entries,
      last: Math.max(nextLast, maxSeq),
      personas: kept(cur.personas, answer?.personas, new Set([hub, ...workers])),
      cards: kept(cur.cards, answer?.cards, new Set(entries.flatMap(e => [e.workerPersona, e.hubPersona]))),
      tasks: kept(cur.tasks, answer?.tasks, new Set(workers)),
      hub,
      owner,
      error: null,
      loaded: true,
    },
  };
}

/* The conversation and the exchange in time order. Exchange entries are wrapped as `{ kind: 'exchange', x, at }`, so a kind of a
   message never meets the conversation's kinds. A conversation entry is placed by `orderAt` when it has one, else `at`. On the
   same second the conversation comes first, then the exchange by `seq`. */
function personaChatMergeTimeline(entries, exchange) {
  const talk = entries || [];
  const mail = (exchange || [])
    // A way or a kind only a newer adjutant knows is left out, as an unknown kind of the conversation is.
    .filter(x => x && Number.isFinite(x.at) && x.dir !== 'other' && x.event !== 'other')
    .sort((a, b) => a.at - b.at || a.seq - b.seq)
    .map(x => ({ kind: 'exchange', at: x.at, x }));
  const out = [];
  let i = 0;
  let j = 0;
  while (i < talk.length && j < mail.length) {
    if (mail[j].at < (talk[i]?.orderAt ?? talk[i]?.at)) out.push(mail[j++]);
    else out.push(talk[i++]);
  }
  return out.concat(talk.slice(i), mail.slice(j));
}

/* The conversation with the prompts the person sent from here put where they were sent: the pending rows, and the logged prompts
   whose send time in the server's clock is kept (the log dates a prompt when the agent took it, which can be later). Each goes
   before the first entry dated later than its send time and carries that time as `orderAt`. A pending row whose server-clock send
   time is not yet known stays at the end without mixing in the browser's clock. Everything else stays in log order, since the text
   of an earlier turn can carry an older time. */
function personaChatPlaceSent(entries, pending, sentAt) {
  const out = [];
  const sent = [];
  const tail = [];
  for (const e of entries || []) {
    if (e?.kind === 'prompt' && sentAt.has(e.seq)) sent.push({ ...e, orderAt: sentAt.get(e.seq) });
    else out.push(e);
  }
  for (const p of pending || []) {
    if (typeof p?.serverAt === 'number' && Number.isFinite(p.serverAt)) {
      sent.push({ seq: -1, at: p.serverAt, orderAt: p.serverAt, kind: 'prompt', text: p.text, failed: false, pending: true });
    } else {
      tail.push({ seq: -1, at: null, kind: 'prompt', text: p.text, failed: false, pending: true });
    }
  }
  for (const row of sent.sort((a, b) => a.orderAt - b.orderAt)) {
    const next = out.findIndex(e => (e?.orderAt ?? e?.at) > row.orderAt);
    out.splice(next < 0 ? out.length : next, 0, row);
  }
  return tail.length ? out.concat(tail) : out;
}

/* Transforms raw log entries (optionally followed by pending prompt rows) into display items:
   - `{ type: 'day', key, label }` when the local calendar date changes;
   - `{ type: 'head', speaker: 'agent', key, at, time }` opening the agent's header before a tool run when no agent group is open;
   - `{ type: 'message', speaker: 'user' | 'agent', grouped, at, time, entry, pending }` for prompts and replies;
   - `{ type: 'notice', key, entry, at, time, label, detail, failed, icon, tone }` for system-injected notifications;
   - `{ type: 'tools', key, entries, failedCount, latest }` folding each consecutive run of tool entries into one item;
   - `{ type: 'exchange', key, x, time }` for a wrapped exchange entry, which closes a tool run and ends a speaker's group.
   Unknown entry kinds are ignored. Consecutive messages from the same speaker within `gapSec` (default 5 minutes) of the
   previous message of that run are marked `grouped: true` so the speaker's avatar and name appear once; tool entries open
   or continue the agent's group and advance its timestamp, notices keep an open agent group, and a day change resets grouping. */
function personaChatItems(entries, { gapSec = PC_GAP_SEC } = {}) {
  const items = [];
  let prevDayKey = null;
  let lastSpeaker = null;
  let lastAt = null;
  let openTools = null;

  for (const e of entries || []) {
    if (!e || typeof e !== 'object') continue;
    const isExchange = e.kind === 'exchange' && Boolean(e.x);
    if (!isExchange && !PC_KINDS.has(e.kind)) continue;
    // A sent prompt is shown at the time it takes its place by; `at` stays, as pins identify by it.
    const at = e.orderAt ?? e.at;
    const { dayKey, dayLabel, time } = personaChatLocalDate(at);
    if (dayKey && dayKey !== prevDayKey) {
      items.push({ type: 'day', key: dayKey, label: dayLabel });
      prevDayKey = dayKey;
      openTools = null;
      lastSpeaker = null;
      lastAt = null;
    }

    if (isExchange) {
      items.push({ type: 'exchange', key: `x:${e.x.seq}`, x: e.x, time });
      openTools = null;
      lastSpeaker = null;
      lastAt = null;
      continue;
    }

    if (e.kind === 'tool') {
      const failed = e.failed === true;
      const text = String(e.text ?? '');
      const hasAt = typeof at === 'number' && Number.isFinite(at);
      if (openTools) {
        openTools.entries.push(e);
        if (failed) openTools.failedCount++;
        openTools.latest = text;
      } else {
        const gapExceeded = lastAt !== null && hasAt && Math.abs(at - lastAt) > gapSec;
        if (lastSpeaker !== 'agent' || gapExceeded) {
          items.push({
            type: 'head',
            speaker: 'agent',
            key: `h:${e.seq != null ? e.seq : items.length}`,
            at: hasAt ? at : null,
            time,
          });
        }
        openTools = {
          type: 'tools',
          key: `t:${e.seq != null ? e.seq : items.length}`,
          entries: [e],
          failedCount: failed ? 1 : 0,
          latest: text,
        };
        items.push(openTools);
      }
      lastSpeaker = 'agent';
      if (hasAt) lastAt = at;
      continue;
    }

    if (personaChatIsNotice(e)) {
      openTools = null;
      const hasAt = typeof at === 'number' && Number.isFinite(at);
      items.push({
        type: 'notice',
        key: `n:${e.seq != null ? e.seq : items.length}`,
        entry: e,
        at: hasAt ? at : null,
        time,
        ...personaChatNoticeInfo(e.text, e.notice),
      });
      // Notices are injected by the runtime during the agent's work: keep an agent reply group open across them,
      // but reset a user group so the person's next prompt starts with its own header.
      if (lastSpeaker !== 'agent') {
        lastSpeaker = null;
        lastAt = null;
      }
      continue;
    }

    openTools = null;
    const speaker = e.kind === 'prompt' ? 'user' : 'agent';
    const hasAt = typeof at === 'number' && Number.isFinite(at);
    const grouped = lastSpeaker === speaker && lastAt !== null && hasAt && Math.abs(at - lastAt) <= gapSec;
    items.push({
      type: 'message',
      speaker,
      grouped,
      at: hasAt ? at : null,
      time,
      entry: e,
      pending: e.pending === true,
    });
    lastSpeaker = speaker;
    lastAt = hasAt ? at : null;
  }

  return items;
}

/* Inner markup for the agent's avatar: the persona icon, or the first character of its name when no icon can be drawn. */
function personaChatAgentAvatarHtml(persona, token = '', size = 32) {
  const icon = personaIconHtml(persona, token, size);
  if (icon) return icon;
  const name = personaName(persona);
  const initial = [...name][0] || '?';
  return `<span class="pc-ava-initial" aria-hidden="true">${esc(initial)}</span>`;
}

/* The person's GitHub login and avatar from the work document, or null when the setting is off or the login is not known. */
function personaChatMe(doc, on, bad = new Set()) {
  if (!on) return null;
  const login = doc?.me?.login;
  if (typeof login !== 'string' || !login.trim()) return null;
  const url = doc?.me?.avatarUrl;
  const avatarUrl = typeof url === 'string' && /^https:\/\//.test(url) && !(bad && bad.has(url)) ? url : null;
  return { login, avatarUrl };
}

/* Inner markup for the person's avatar: the person glyph, with the GitHub avatar laid over it when known. */
function personaChatUserAvatarHtml(me = null) {
  const glyph = '<span class="material-symbols-outlined" aria-hidden="true">person</span>';
  const url = me?.avatarUrl;
  if (typeof url !== 'string' || !/^https:\/\//.test(url)) return glyph;
  return `${glyph}<img class="pc-ava-img" src="${esc(url)}" referrerpolicy="no-referrer" alt="" data-pc-me-img>`;
}

/* Collapses whitespace in a tool summary so it fits cleanly on one line. */
const personaChatToolSummary = text => String(text ?? '').replace(/\s+/g, ' ').trim() || 'ツール実行';

/* Data attributes on a rendered chat row so the view can measure which entries were actually visible in the viewport. */
function personaChatSeenAttrs(item) {
  if (!item) return '';
  if (item.type === 'exchange' && item.x && Number.isFinite(item.x.seq)) {
    const at = Number.isFinite(item.x.at) ? ` data-pc-seen-at="${item.x.at}"` : '';
    return ` data-pc-seen-ex="${item.x.seq}"${at}`;
  }
  if (item.type === 'tools' && Array.isArray(item.entries) && item.entries.length) {
    const last = item.entries[item.entries.length - 1];
    if (last && !last.pending && Number.isFinite(last.seq)) {
      const atVal = last.orderAt ?? last.at;
      const at = Number.isFinite(atVal) ? ` data-pc-seen-at="${atVal}"` : '';
      return ` data-pc-seen-talk="${last.seq}"${at}`;
    }
    return '';
  }
  const e = item.entry;
  if (e && !item.pending && !e.pending && Number.isFinite(e.seq)) {
    const atVal = e.orderAt ?? e.at;
    const at = Number.isFinite(atVal) ? ` data-pc-seen-at="${atVal}"` : '';
    return ` data-pc-seen-talk="${e.seq}"${at}`;
  }
  return '';
}

/* First unseen entry key `{ kind: 'talk' | 'exchange', seq }` in a merged timeline, or null when nothing is unseen or no cursor exists. */
function personaChatFirstUnreadKey(combined, cursor, talkId) {
  if (!cursor || typeof cursor !== 'object' || typeof workChatEntryUnseen !== 'function') return null;
  for (const e of combined || []) {
    if (!workChatEntryUnseen(e, cursor, talkId)) continue;
    if (e.kind === 'exchange' && e.x && Number.isFinite(e.x.seq)) return { kind: 'exchange', seq: e.x.seq };
    if (Number.isFinite(e.seq)) return { kind: 'talk', seq: e.seq };
  }
  return null;
}

/* Whether a display item contains the target `unreadLine` marker. */
function personaChatUnreadMatch(item, unreadLine) {
  if (!unreadLine || !item) return false;
  if (unreadLine.kind === 'exchange') return item.type === 'exchange' && item.x?.seq === unreadLine.seq;
  if (item.type === 'tools') return Array.isArray(item.entries) && item.entries.some(e => e && !e.pending && e.seq === unreadLine.seq);
  if (item.type === 'message' || item.type === 'notice') return !item.pending && item.entry?.seq === unreadLine.seq;
  return false;
}

const personaChatUnreadLineHtml = () => '<div class="pc-unread" role="separator" data-pc-unread><span>ここから未読</span></div>';

/* Markup for a folded tool run (compact system line indented to the text column, without avatar or speaker name).
   A single tool renders as one line; two or more render as a button with `aria-expanded` and a list of every summary. */
function personaChatToolsHtml(item, { open = false } = {}) {
  const count = item.entries.length;
  const hasFailed = item.failedCount > 0;
  const latest = personaChatToolSummary(item.latest);
  const failedBadge = hasFailed
    ? `<span class="pc-failed">${item.failedCount > 1 ? `失敗 ${item.failedCount} 件` : '失敗'}</span>`
    : '';
  const seenAttrs = personaChatSeenAttrs(item);

  // A failed run takes the failure's colour alone.
  const stateCls = hasFailed ? ' pc-tools-failed' : ' pc-tone-tool';

  if (count === 1) {
    return `<div class="pc-row pc-tools${stateCls}"${seenAttrs}>`
      + `<div class="pc-tools-line" title="${esc(latest)}">`
      + '<span class="material-symbols-outlined pc-tool-ico" aria-hidden="true">build</span>'
      + `${failedBadge}<span class="pc-tool-text">${esc(latest)}</span>`
      + '</div></div>';
  }

  const listItems = item.entries.map(e => {
    const line = personaChatToolSummary(e.text);
    const failed = e.failed === true;
    return `<li class="pc-tool-item${failed ? ' pc-tool-failed' : ''}">`
      + `${failed ? '<span class="pc-failed">失敗</span>' : ''}<span class="pc-tool-item-text">${esc(line)}</span></li>`;
  }).join('');

  return `<div class="pc-row pc-tools${stateCls}"${seenAttrs}>`
    + `<button type="button" class="pc-tools-btn" data-pc-tools="${esc(item.key)}" aria-expanded="${open ? 'true' : 'false'}" title="${esc(latest)}">`
    + '<span class="material-symbols-outlined pc-tool-ico" aria-hidden="true">build</span>'
    + `<span class="pc-tool-count">ツール ${count} 件</span>${failedBadge}`
    + `<span class="pc-tool-text">${esc(latest)}</span>`
    + `<span class="material-symbols-outlined pc-tool-chev" aria-hidden="true">${open ? 'expand_less' : 'expand_more'}</span>`
    + '</button>'
    + `<ul class="pc-tools-list"${open ? '' : ' hidden'}>${listItems}</ul>`
    + '</div>';
}

/* Markup for a folded system-injected notification line (sub-agent hand-back or background task notice).
   Reuses `data-pc-tools` so clicking toggles the full raw text in `<pre>` via the existing open-set handler. */
function personaChatNoticeLineHtml(item, { open = false } = {}) {
  const fullText = String(item.entry?.text ?? '');
  const failed = item.failed === true;
  const icon = item.icon || 'notifications';
  const label = item.label || '通知';
  const detail = item.detail || '';
  const tip = detail || label;
  const toneCls = item.tone === 'task' ? ' pc-tone-task' : item.tone === 'agent' ? ' pc-tone-agent' : '';
  return `<div class="pc-row pc-tools pc-notice-row${failed ? ' pc-tools-failed' : toneCls}"${personaChatSeenAttrs(item)}>`
    + `<button type="button" class="pc-tools-btn" data-pc-tools="${esc(item.key)}" aria-expanded="${open ? 'true' : 'false'}" title="${esc(tip)}">`
    + `<span class="material-symbols-outlined pc-tool-ico" aria-hidden="true">${esc(icon)}</span>`
    + `<span class="pc-tool-count">${esc(label)}</span>`
    + (detail ? `<span class="pc-tool-text">${esc(detail)}</span>` : '')
    + `<span class="material-symbols-outlined pc-tool-chev" aria-hidden="true">${open ? 'expand_less' : 'expand_more'}</span>`
    + '</button>'
    + `<pre class="pc-notice-full"${open ? '' : ' hidden'}>${esc(fullText)}</pre>`
    + '</div>';
}

/* Markup for an agent header row that opens a tool run before any reply text has arrived (avatar, name and time, no content). */
function personaChatHeadHtml(item, { persona, token = '' } = {}) {
  const name = personaName(persona);
  return '<div class="pc-row pc-msg pc-msg-head pc-agent pc-head-only">'
    + `<div class="pc-ava">${personaChatAgentAvatarHtml(persona, token, 32)}</div>`
    + '<div class="pc-col">'
    + `<div class="pc-meta"><span class="pc-author">${esc(name)}</span>`
    + `${item.time ? `<time class="pc-time">${esc(item.time)}</time>` : ''}</div>`
    + '</div></div>';
}

/* Markup for a single message row (either a header row with avatar, name and time, or an indented continuation row). */
function personaChatMessageHtml(item, { persona, token = '', me = null, pins = new Map() } = {}) {
  const e = item.entry;
  const isUser = item.speaker === 'user';
  const failed = !isUser && e.failed === true;
  const name = isUser ? (me?.login || 'あなた') : personaName(persona);
  let content = '';

  if (isUser) {
    content = `<div class="pc-prompt-text">${mdAutoLinks(esc(e.text ?? ''))}</div>`
      + (item.pending ? '<div class="pc-pending-meta"><span class="pc-pending-tag">送信済み</span></div>' : '');
  } else {
    content = `<div class="pc-reply-body body">${md(e.text ?? '', { autolink: true })}</div>`;
  }

  const pinned = pins && personaChatPinned(pins, e);
  const label = pinned ? 'ピン留めを解除' : 'ピン留め';
  const pin = !pins || item.pending || !Number.isSafeInteger(e.seq) ? ''
    : `<button type="button" class="m3-icon-button pc-pin" data-pc-pin="${e.seq}" aria-pressed="${pinned}" aria-label="${label}" title="${label}">`
      + '<span class="material-symbols-outlined" aria-hidden="true">push_pin</span></button>';
  const rowCls = `pc-row pc-msg ${item.grouped ? 'pc-msg-cont' : 'pc-msg-head'} ${isUser ? 'pc-user' : 'pc-agent'}`
    + `${item.pending ? ' pc-pending' : ''}${failed ? ' pc-failed-row' : ''}`;

  const seenAttrs = personaChatSeenAttrs(item);
  if (!item.grouped) {
    const avatar = isUser ? personaChatUserAvatarHtml(me) : personaChatAgentAvatarHtml(persona, token, 32);
    return `<div class="${rowCls}"${seenAttrs}>`
      + `<div class="pc-ava${isUser ? ' pc-ava-user' : ''}">${avatar}</div>`
      + '<div class="pc-col">'
      + `<div class="pc-meta"><span class="pc-author">${esc(name)}</span>`
      + `${item.time ? `<time class="pc-time">${esc(item.time)}</time>` : ''}`
      + `${failed ? '<span class="pc-failed">失敗</span>' : ''}</div>`
      + `<div class="pc-content">${content}</div></div>${pin}`
      + '</div>';
  }

  return `<div class="${rowCls}"${seenAttrs}>`
    + `<div class="pc-gutter">${item.time ? `<time class="pc-time pc-time-hover">${esc(item.time)}</time>` : ''}</div>`
    + '<div class="pc-col">'
    + `${failed ? '<div class="pc-failed-head"><span class="pc-failed">失敗</span></div>' : ''}`
    + `<div class="pc-content">${content}</div></div>${pin}`
    + '</div>';
}

/* The outlines the working icon morphs through, in order: a rounded four-pointed sparkle, a circle, and a rounded star turned 45 degrees.
   They share the same path commands so SMIL can interpolate between them. */
const PC_MORPH_SPARKLE = 'M 20.0 3.5 C 22.2 3.5 22.3 12.4 24.9 15.1 C 27.6 17.7 36.5 17.8 36.5 20.0 C 36.5 22.2 27.6 22.3 24.9 24.9 C 22.3 27.6 22.2 36.5 20.0 36.5 C 17.8 36.5 17.7 27.6 15.1 24.9 C 12.4 22.3 3.5 22.2 3.5 20.0 C 3.5 17.8 12.4 17.7 15.1 15.1 C 17.7 12.4 17.8 3.5 20.0 3.5 Z';
const PC_MORPH_CIRCLE = 'M 20.0 7.5 C 23.3 7.5 26.5 8.8 28.8 11.2 C 31.2 13.5 32.5 16.7 32.5 20.0 C 32.5 23.3 31.2 26.5 28.8 28.8 C 26.5 31.2 23.3 32.5 20.0 32.5 C 16.7 32.5 13.5 31.2 11.2 28.8 C 8.8 26.5 7.5 23.3 7.5 20.0 C 7.5 16.7 8.8 13.5 11.2 11.2 C 13.5 8.8 16.7 7.5 20.0 7.5 Z';
const PC_MORPH_STAR = 'M 20.0 11.5 C 23.6 11.5 28.8 7.6 30.6 9.4 C 32.4 11.2 28.5 16.4 28.5 20.0 C 28.5 23.6 32.4 28.8 30.6 30.6 C 28.8 32.4 23.6 28.5 20.0 28.5 C 16.4 28.5 11.2 32.4 9.4 30.6 C 7.6 28.8 11.5 23.6 11.5 20.0 C 11.5 16.4 7.6 11.2 9.4 9.4 C 11.2 7.6 16.4 11.5 20.0 11.5 Z';

/* The working icon: an 18px outline filled with currentColor that morphs (SMIL, so it runs in WKWebView too) while CSS turns it.
   CSS cannot stop SMIL, so the icon carries a second, still outline: with reduced motion the CSS shows that one in place of the
   morphing one and fades it in and out. Done in CSS, it follows the setting at once, also while the row is shown. */
function personaChatWorkingIconHtml() {
  const morph = '<animate attributeName="d" dur="2.4s" repeatCount="indefinite" calcMode="spline"'
    + ' keyTimes="0;0.25;0.5;0.75;1" keySplines="0.45 0 0.55 1;0.45 0 0.55 1;0.45 0 0.55 1;0.45 0 0.55 1"'
    + ` values="${[PC_MORPH_SPARKLE, PC_MORPH_CIRCLE, PC_MORPH_STAR, PC_MORPH_CIRCLE, PC_MORPH_SPARKLE].join(';')}" />`;
  return '<svg class="agent-morph-icon" viewBox="0 0 40 40" width="18" height="18" aria-hidden="true" focusable="false">'
    + `<path class="agent-morph-live" fill="currentColor" d="${PC_MORPH_SPARKLE}">${morph}</path>`
    + `<path class="agent-morph-still" fill="currentColor" d="${PC_MORPH_SPARKLE}" /></svg>`;
}

/* Typing indicator row at the bottom of the list while the agent is working: the avatar, a visible status and the working icon after it.
   The status does not tell thinking from running a tool: the log records a tool only once it has finished, so it cannot say which. */
function personaChatTypingHtml({ persona, token = '' } = {}) {
  const name = personaName(persona);
  return '<div class="pc-row pc-typing">'
    + `<div class="pc-ava pc-ava-sm">${personaChatAgentAvatarHtml(persona, token, 24)}</div>`
    + '<div class="pc-col pc-typing-col">'
    + `<span class="pc-typing-status"><span class="sr-only">${esc(name)} が</span>考え中…</span>`
    + personaChatWorkingIconHtml()
    + '</div></div>';
}

/* The word for each kind of a worker's message to its hub. */
const PC_X_KIND_LABEL = {
  report: '報告',
  question: '質問',
  answer: '回答',
  ack: '確認',
  done: '完了',
  'draft-cleanup': '片付けの依頼',
  'needs-user': '確認待ち',
  request: '依頼',
  next: '次のタスクの依頼',
  gate: '確認への回答',
  'jules-pr': 'Jules の PR',
  'jules-review': 'Jules の PR へのレビュー',
};

/* The label saying what an exchange entry is. A hub's message carries no kind of its own, so its subject's marker says. */
function personaChatExchangeLabel(x) {
  if (x.event === 'handover') return '引き継ぎ';
  if (x.event === 'phase') return x.subject === 'plan' ? '着手' : `フェーズ: ${x.subject}`;
  if (x.event === 'ack') return '確認';
  if (x.dir === 'toWorker') {
    const subject = String(x.subject ?? '').toLowerCase();
    if (subject.startsWith('[question') || subject.startsWith('[質問')) return '質問';
    return subject.startsWith('[ack') ? '確認' : '連絡';
  }
  // The kind is free text, so one with no word gets the general label rather than its raw id.
  return Object.hasOwn(PC_X_KIND_LABEL, x.kind) ? PC_X_KIND_LABEL[x.kind] : '連絡';
}

/* The card and name of one side of an entry: the card of the persona recorded in the entry, else its owner's. A worker with no
   name at all is called by its worktree's own name. */
function personaChatExchangeParty(x, side, exchange) {
  const own = (map, key) => (key && Object.hasOwn(map || {}, key) ? map[key] : null);
  const card = own(exchange?.cards, side === 'hub' ? x.hubPersona : x.workerPersona)
    || own(exchange?.personas, side === 'hub' ? exchange?.hub : x.worker);
  const place = side === 'hub' ? 'ハブ' : (String(x.worktree ?? '').split('/').filter(Boolean).pop() || 'ワーカー');
  return { card, name: personaName(card) || place };
}

/* The two sides of an entry: who sent it and who it was sent to. */
function personaChatExchangeSides(x, exchange) {
  const toWorker = x.dir === 'toWorker';
  return {
    from: personaChatExchangeParty(x, toWorker ? 'hub' : 'worker', exchange),
    to: personaChatExchangeParty(x, toWorker ? 'worker' : 'hub', exchange),
  };
}

/* Markup for one message between the hub and a worker, drawn as a message in a group chat: the sender's icon and name, the time,
   and a bubble holding only a mention of the receiver and the chat line (else the subject). The mention is a button that opens the
   rest in a popover (persona-chat-view.js). The markup never says which popover is open: `aria-expanded` is set on the element,
   so opening and closing do not draw the list again. All of it is text written by an agent, so it is only escaped: no Markdown
   and no links. */
function personaChatExchangeHtml(item, { exchange = null, token = '' } = {}) {
  const x = item.x;
  const { from, to } = personaChatExchangeSides(x, exchange);
  const line = String(x.line ?? '').trim();
  return `<div class="pc-row pc-msg pc-msg-head pc-exchange ${x.dir === 'toWorker' ? 'pc-x-to-worker' : 'pc-x-to-hub'}"${personaChatSeenAttrs(item)}>`
    + `<div class="pc-ava">${personaChatAgentAvatarHtml(from.card, token, 32)}</div>`
    + '<div class="pc-col">'
    + `<div class="pc-meta"><span class="pc-author">${esc(from.name)}</span>`
    + `${item.time ? `<time class="pc-time">${esc(item.time)}</time>` : ''}</div>`
    + '<div class="pc-x-bubble">'
    + `<button type="button" class="pc-x-mention" data-pc-mention="${esc(item.key)}" aria-haspopup="dialog" aria-expanded="false"`
    + ` aria-label="${esc(`${from.name} から @${to.name} 宛てのメッセージの全文を開く`)}">@${esc(to.name)}</button>`
    + `<div class="pc-x-line">${esc(line || String(x.subject ?? ''))}</div></div>`
    + '</div></div>';
}

/* The popover of one message's mention, `{ label, html }`: what it is, the task, the subject and the full message, all escaped
   only. The task's title is a button when `canOpen(slug, id)` says the task can be opened from here, else plain text. The subject
   is left out of a `phase` entry, where it is an internal word, and when it only repeats the title above it. */
function personaChatExchangePopHtml(x, exchange, canOpen = () => false) {
  const { from, to } = personaChatExchangeSides(x, exchange);
  const tasks = exchange?.tasks || {};
  const title = x.worker && Object.hasOwn(tasks, x.worker) ? String(tasks[x.worker]) : '';
  const ref = /^task:([^/]*)\/(.+)$/.exec(String(x.worker ?? ''));
  let task = '';
  if (title) {
    task = ref && canOpen(ref[1], ref[2])
      ? `<button type="button" class="pc-x-pop-task" data-pc-x-task="${esc(`${ref[1]}/${ref[2]}`)}">${esc(title)}</button>`
      : `<span class="pc-x-pop-task">${esc(title)}</span>`;
  }
  const subject = x.event === 'phase' || String(x.subject ?? '') === title ? '' : String(x.subject ?? '');
  const body = String(x.body ?? '');
  return {
    label: `${from.name} から ${to.name} へのメッセージ`,
    html: `<div class="pc-x-pop-head"><span class="pc-x-pop-kind">${esc(personaChatExchangeLabel(x))}</span>${task}</div>`
      + `${subject ? `<div class="pc-x-pop-subject">${esc(subject)}</div>` : ''}`
      + `${body ? `<div class="pc-x-pop-body">${esc(body)}</div>` : ''}`,
  };
}

/* Where the popover goes, `{ left, top, maxHeight }` relative to the pane: below the mention (`anchor`, also relative to the pane)
   when it fits there, else on the side with more room, scrolling within `maxHeight`. An anchor scrolled out of the pane counts as
   being at its edge, and a pane too short for either side gives the popover its whole height. */
function personaChatPopPlace({ pane, anchor, width, height }) {
  const margin = PC_POP_MARGIN;
  const gap = PC_POP_GAP;
  const left = Math.max(margin, Math.min(anchor.left, pane.width - width - margin));
  const within = y => Math.max(margin - gap, Math.min(y, pane.height - margin + gap));
  const top = within(anchor.top);
  const bottom = within(anchor.bottom);
  const below = pane.height - margin - gap - bottom;
  const above = top - gap - margin;
  if (height <= below) return { left, top: bottom + gap, maxHeight: below };
  const up = above > below;
  const room = up ? above : below;
  if (room < Math.min(height, PC_POP_MIN_PX)) return { left, top: margin, maxHeight: Math.max(0, pane.height - margin * 2) };
  return { left, top: up ? top - gap - Math.min(height, room) : bottom + gap, maxHeight: room };
}

/* The way to the terminal from the list, for when the chat has nothing of the conversation to show. */
const personaChatToTermHtml = () => '<p class="pc-state-act"><button type="button" class="btn-m3-tonal" data-pc-open-term>ターミナルを開く</button></p>';

/* What the list says while the board has read nothing of the conversation: the agent has just started, or its hooks do not report. */
const personaChatNoTalkHtml = () => '<p class="pc-state-note">まだ会話の記録がありません。エージェントとのやり取りが始まると、ここに出ます。'
  + '待っても出ないときは、ターミナルで様子を確かめてください</p>' + personaChatToTermHtml();

/* Full list markup: day separators, message groups, folded tool runs and notices, empty/loading/error lines, and the typing row. */
function personaChatListHtml({
  entries = [],
  pending = [],
  persona = null,
  token = '',
  me = null,
  loading = false,
  unnamed = false,
  error = null,
  thinking = false,
  pins = new Map(),
  openTools = new Set(),
  gapSec = PC_GAP_SEC,
  exchange = null,
  sentAt = new Map(),
  unreadLine = null,
} = {}) {
  const combined = personaChatMergeTimeline(personaChatPlaceSent(entries, pending, sentAt), exchange?.entries);
  const items = personaChatItems(combined, { gapSec });
  const parts = [];
  let unreadDrawn = false;
  const errorLine = error ? `<p class="pc-error-line" role="alert">会話を読めませんでした: ${esc(error)}</p>${personaChatToTermHtml()}` : '';

  if (!items.length) {
    if (error) parts.push(errorLine);
    else if (loading) parts.push('<p class="pc-state-note">読み込み中</p>');
    else parts.push(personaChatNoTalkHtml());
  } else {
    for (const item of items) {
      if (!unreadDrawn && unreadLine && personaChatUnreadMatch(item, unreadLine)) {
        parts.push(personaChatUnreadLineHtml());
        unreadDrawn = true;
      }
      if (item.type === 'day') {
        parts.push(`<div class="pc-day" role="separator"><span>${esc(item.label)}</span></div>`);
      } else if (item.type === 'head') {
        parts.push(personaChatHeadHtml(item, { persona, token }));
      } else if (item.type === 'tools') {
        parts.push(personaChatToolsHtml(item, { open: openTools.has(item.key) }));
      } else if (item.type === 'exchange') {
        parts.push(personaChatExchangeHtml(item, { exchange, token }));
      } else if (item.type === 'notice') {
        parts.push(personaChatNoticeLineHtml(item, { open: openTools.has(item.key) }));
      } else {
        parts.push(personaChatMessageHtml(item, { persona, token, me, pins }));
      }
    }
    if (error) parts.push(errorLine);
    // Messages between the hub and its workers alone: the conversation itself is still to come.
    else if (unnamed || (!loading && !entries.length && !pending.length)) parts.push(personaChatNoTalkHtml());
  }

  // Its own line: a failed read of the exchange hides nothing of the conversation.
  if (exchange?.error) parts.push(`<p class="pc-error-line" role="alert">やり取りを読めませんでした: ${esc(exchange.error)}</p>`);
  if (thinking) parts.push(personaChatTypingHtml({ persona, token }));
  return parts.join('');
}

/* Composer notice shown above the input box when sending is disabled (disconnected terminal or waiting in terminal). */
function personaChatNoticeHtml(reason) {
  if (!reason) return '';
  return '<span class="material-symbols-outlined pc-notice-ico" aria-hidden="true">terminal</span>'
    + `<span class="pc-notice-text">${esc(reason)}</span>`
    + '<button type="button" class="btn-m3-tonal pc-open-term" data-pc-open-term>ターミナルを開く</button>';
}

/* The chat shell, drawn once per session so later renders never replace the textarea or disturb focus and scroll. It has no heading of
   its own: the session's heading over the middle (`#wk-term-head`) names the session, and ends with the way back to the terminal. */
function personaChatShellHtml({ persona = null, key = '', id = 'pc' } = {}) {
  const name = personaName(persona);
  const inputId = `${id}-input`;
  const coarse = personaChatCoarsePointer();
  return `<section class="pc" data-key="${esc(key)}" role="region" aria-label="${esc(personaChatLabel(name))}">`
    + '<div class="pc-body">'
    + '<div class="pc-list" tabindex="0" role="region" aria-label="会話"></div>'
    + '<div class="pc-x-pop" role="dialog" tabindex="-1" hidden></div>'
    + '<button type="button" class="pc-jump" data-pc-jump hidden>'
    + '<span class="material-symbols-outlined" aria-hidden="true">arrow_downward</span>'
    + '<span>新しいメッセージ</span></button>'
    + '</div>'
    + '<div class="pc-foot">'
    + `<div class="pc-skills" id="${esc(id)}-skills" role="listbox" aria-label="スキル候補" hidden></div>`
    + '<button type="button" class="pc-suggest" data-pc-suggest hidden>'
    + '<span class="material-symbols-outlined pc-suggest-ico" aria-hidden="true">auto_awesome</span>'
    + '<span class="pc-suggest-text"></span></button>'
    + '<div class="pc-notice" hidden></div>'
    + '<div class="pc-composer">'
    + `<label class="sr-only" for="${esc(inputId)}">${esc(name)} にメッセージを送る</label>`
    + `<textarea class="pc-input" id="${esc(inputId)}" rows="2" role="combobox" aria-autocomplete="list" aria-expanded="false" aria-controls="${esc(id)}-skills" enterkeyhint="${personaChatEnterKeyHint(coarse)}" placeholder="${esc(personaChatPlaceholder(name, coarse))}"></textarea>`
    + '<button type="button" class="btn-m3-primary pc-send" data-pc-send aria-label="送る" title="送る">'
    + '<span class="material-symbols-outlined" aria-hidden="true">send</span></button>'
    + '</div></div>'
    + '<div class="sr-only pc-status" role="status"></div>'
    + '</section>';
}

/* A board worker name can be reused. Only show pins for the conversation returned by /talk, and never for a stale cache. */
function personaChatPinKey(board, conversation, session, confirmed) {
  // Match talk_session_id in board/view/session_talk.rs, including the fallback when the ledger has no live row.
  const current = session?.agentSession?.sessionId?.trim() || session?.conversation?.trim();
  // Codex can have only a kept talk id. Trust it only after a successful poll for this mount.
  const expected = current || (session?.agent === 'codex' ? confirmed : null);
  if (!conversation || expected !== conversation) return null;
  return JSON.stringify([board, conversation]);
}

/* A pin keeps its own copy: the chat drops older entries after PC_MAX_ENTRIES. A restarted log can reuse a sequence number. */
const personaChatPinId = e => `${e.seq}-${e.at}-${e.kind}-${e.text}`;
const personaChatPinned = (pins, e) => pins.has(personaChatPinId(e));

function personaChatParsePins(raw) {
  const pins = new Map();
  let rows;
  try { rows = JSON.parse(raw); } catch { return pins; }
  if (Array.isArray(rows)) for (const e of rows) {
    if (Number.isSafeInteger(e?.seq) && e.seq > 0 && Number.isSafeInteger(e.at)
        && ['prompt', 'reply'].includes(e.kind) && typeof e.text === 'string') pins.set(personaChatPinId(e), e);
  }
  return pins;
}

function personaChatPinsHtml(pins, entries, name) {
  if (!pins.size) return '<p class="tp-muted">ピン留めした発言はありません</p>';
  const live = new Set(entries.map(personaChatPinId));
  return [...pins.values()].reverse().map((e, i) => {
    const index = pins.size - i - 1;
    const { dayLabel, time } = personaChatLocalDate(e.at);
    const who = e.kind === 'prompt' ? 'あなた' : name;
    const jump = personaChatPinned(live, e)
      ? `<button type="button" class="btn-m3-text pc-pin-jump" data-pin-jump="${e.seq}" aria-label="会話へ（${esc(who)} · ${dayLabel} ${time}）" title="会話で表示">会話へ</button>`
      : '';
    const content = e.kind === 'prompt'
      ? `<div class="pc-prompt-text">${mdAutoLinks(esc(e.text ?? ''))}</div>`
      : `<div class="pc-reply-body body">${md(e.text ?? '', { autolink: true })}</div>`;
    return `<div class="pc-pin-item" data-pin-index="${index}">`
      + `<div class="pc-pin-head"><span class="pc-pin-meta">${esc(who)} · ${dayLabel} ${time}</span>${jump}`
      + `<button type="button" class="m3-icon-button" data-pin-remove="${index}" aria-label="ピン留めを解除" title="ピン留めを解除">`
      + '<span class="material-symbols-outlined" aria-hidden="true">close</span></button></div>'
      + `<div class="pc-pin-text">${content}</div></div>`;
  }).join('');
}
