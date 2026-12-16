/* ── Persona mode under the middle terminal: the pure half (persona-talk-view.js draws and wires it) ────────────────────────────
   While persona mode is on, the session's persona is a one-row bar under the terminal. It shows who it is, the state and the start of
   the agent's last message; pressing it slides up a panel over the lower part of the terminal with the whole message and the box that
   sends text (what the two floating buttons held). This file is the markup and the small rules of it, as functions of what they are
   given; they touch neither the page nor the network, so `src/ui/tests/persona-talk.test.js` runs them under `node --test`. Loaded
   after work-term.js (the send box's classes are its) and before my-work.js; uses `esc` and `md` (util.js) and `personaName` /
   `personaIconHtml` (persona.js) when called. */

/* The head of the message that goes into an accessible name. */
const PT_LABEL_CHARS = 80;
/* How many characters of the cut message the board's state carries; sessions-side.js owns the number, this is for a page that has not got it. */
const PT_SHOWN_CHARS = 1000;
/* The most the badge counts to: a wider number would change the bar's width. */
const PT_BADGE_MAX = 99;

/* The bar's one line from the message: its first line that has anything in it, escaped, with `inline code` as chips and nothing else
   turned into markup. It is not `md()`: the bar is a button, which a link may not be inside, and a block (a heading, a list) is one line
   here anyway. The marks that only say "this is a heading / item / quote" and a balanced `**bold**` pair are dropped so the line reads as words; an underscore is left alone, it is part of names such as `__init__`. */
function personaTalkInlineHtml(text) {
  const FENCE = /^(?:`{3,}|~{3,})[^`]*$/;
  const lines = String(text ?? '').split('\n').map(l => l.trim()).filter(Boolean);
  // A message that opens with a fenced block shows its first code line as it is, as one chip: inside a fence a `#` or a `**` is code,
  // not a mark. A fence with nothing after it shows nothing.
  if (lines.length && FENCE.test(lines[0])) {
    while (lines.length && FENCE.test(lines[0])) lines.shift();
    return lines.length ? `<code>${esc(lines[0])}</code>` : '';
  }
  // The marker is at the start of the line only: what follows a code chip (`count`>0) is the author's own text.
  const line = (lines[0] || '').replace(/^(?:#{1,6}\s+|>\s*|[-*+]\s+|\d+[.)]\s+)/, '');
  const parts = [];
  let last = 0;
  for (const m of line.matchAll(/`([^`]+)`/g)) {
    parts.push({ code: false, s: line.slice(last, m.index) }, { code: true, s: m[1] });
    last = m.index + m[0].length;
  }
  parts.push({ code: false, s: line.slice(last) });
  // `**` marks outside the code chips are paired in order, across the chips (`**run `x` now**`); a mark left without a partner stays as written.
  const marks = [];
  parts.forEach((p, i) => { if (!p.code) for (const m of p.s.matchAll(/\*\*/g)) marks.push(`${i}:${m.index}`); });
  const drop = new Set(marks.slice(0, marks.length - (marks.length % 2)));
  return parts.map((p, i) => {
    if (p.code) return `<code>${esc(p.s)}</code>`;
    let out = '';
    let pos = 0;
    for (const m of p.s.matchAll(/\*\*/g)) {
      if (!drop.has(`${i}:${m.index}`)) continue;
      out += p.s.slice(pos, m.index);
      pos = m.index + 2;
    }
    return esc(out + p.s.slice(pos));
  }).join('');
}

/* The bar's text: the start of the message, the reason the state is not known, or the line for no message; nothing while only the dots
   show. One line whatever is in it (the stylesheet cuts it with an ellipsis). The dots are not in it (`personaTalkDotsHtml`): they sit
   beside it, so the cut never takes them away. The screen reader hears the shell's status line and the bar's name, not these. */
function personaTalkBarLineHtml({ text = '', thinking = false, unknown = '' } = {}) {
  if (text) return personaTalkInlineHtml(text);
  if (thinking) return '';
  if (unknown) return `<span class="pt-line-note">${esc(unknown)}</span>`;
  return '<span class="pt-line-note">まだ何も話していません</span>';
}

/* Three dots for a reply being written, or ''. In the bar they are their own element after the line; in the panel they are under the message. */
const personaTalkDotsHtml = thinking => thinking ? '<span class="pt-dots" aria-hidden="true"><i></i><i></i><i></i></span>' : '';

/* The panel's message: the whole text as the board's Markdown (`md()` escapes before it parses), with `note` (that it is still being
   read, or could not be) as a small line above it. Only the shown text and the note are in it: what a poll changes often (the dots, the
   reason the state is not known) is `personaTalkMsgMoreHtml`, a sibling, so this part is replaced only when its own inputs change and a
   link the keyboard is on is not lost to a redraw. '' with no text. */
function personaTalkMsgHtml({ text = '', note = '' } = {}) {
  if (!text) return '';
  return `${note ? `<p class="pt-note pt-small">${esc(note)}</p>` : ''}<div class="body">${md(text)}</div>`;
}

/* What goes beside the message: with a message, the reason the state is not known as a small line under it and the dots under that;
   with none, the dots alone, else the reason, else the line for no message. */
function personaTalkMsgMoreHtml({ text = '', thinking = false, unknown = '' } = {}) {
  const dots = personaTalkDotsHtml(thinking);
  if (text) return `${unknown ? `<p class="pt-note pt-small">${esc(unknown)}</p>` : ''}${dots}`;
  if (thinking) return dots;
  if (unknown) return `<p class="pt-note">${esc(unknown)}</p>`;
  return '<p class="pt-note">まだ何も話していません</p>';
}

/* Whether a whole text read from the server is the one of the message the state's cut text `cut` is the start of: it begins with it,
   less the trailing `…` the registry put on and any trailing whitespace. An answer for the same session and time can still be another
   text (the same words said again with a new tail), and then the cut text stays. */
function personaTalkWholeMatches(cut, whole) {
  if (typeof whole !== 'string' || !whole) return false;
  const head = String(cut ?? '').replace(/\s+$/, '').replace(/…$/, '').replace(/\s+$/, '');
  return whole.startsWith(head);
}

/* What the panel shows of a message and the line to say about it. `text` is the cut text the state carries, `key` the message's key
   (personaTalkMsgId) and `entry` the whole-text lookup { key, data, loading, error } the view keeps for one message. Every render
   builds the message from this, so a poll never puts the cut text back over the whole one. An entry for another message says nothing. */
function personaTalkShownText(text, entry, key) {
  const shown = typeof LAST_MESSAGE_SHOWN_CHARS === 'number' ? LAST_MESSAGE_SHOWN_CHARS : PT_SHOWN_CHARS;
  const mine = entry && key && entry.key === key ? entry : null;
  if (!mine) return { text, note: '' };
  // A whole text that is here is shown whatever is going on after it: a new request out (the panel asks on every open) or one that
  // failed changes nothing on screen.
  if (mine.data) return { text: mine.data.text || text, note: mine.data.whole === false ? `全文は残っていないため、先頭の ${shown} 文字までを表示しています` : '' };
  if (mine.loading) return { text, note: '全文を読み込んでいます…' };
  if (mine.error) return { text, note: `全文を読み込めませんでした: ${mine.error}（先頭の ${shown} 文字までを表示しています）` };
  return { text, note: '' };
}

/* Which message the session has said last, as a key (the session, the time and a hash of the text): '' for none. A different key than the one drawn before is a message that arrived. */
const personaTalkMsgId = a => {
  const text = String(a?.lastMessage ?? '');
  if (!text) return '';
  // The time has a second's resolution: two replies in one second differ by their text, which a cheap hash stands for.
  let h = 0;
  for (let i = 0; i < text.length; i++) h = (Math.imul(h, 31) + text.charCodeAt(i)) | 0;
  return `${a.sessionId ?? ''}|${a.lastMessageAt ?? ''}|${text.length}:${h >>> 0}`;
};

/* The message key to remember after a read of the session's agent row `a`: what it says now, '' for a readable row with no message or no row
   yet (so the first reply after that is new), and the key already kept (`prev`) when the read failed, which says nothing about the message. */
const personaTalkNextId = (prev, a) => a?.error ? prev : personaTalkMsgId(a);

/* Whether `next` is a message that arrived since `prev` was drawn: not on the first draw of a shell (`prev` is null) and not for none. */
const personaTalkIsNew = (prev, next) => prev != null && next !== '' && next !== prev;

/* How many messages wait unread: none once the panel is open, one more for each that arrived while it is shut. */
const personaTalkUnreadAfter = (count, isNew, open) => open ? 0 : count + (isNew ? 1 : 0);

/* The badge's text: '' for none (the badge is hidden), and a cap so the bar's width does not move. */
const personaTalkBadgeText = count => count > PT_BADGE_MAX ? `${PT_BADGE_MAX}+` : count > 0 ? String(count) : '';

/* Whether the bar is put away: it was closed (×) while the session's last message was `dismissedAt`, and no other message has come since.
   `dismissedAt` is null when it was not closed. Only a message with another key brings the bar back: no message at all (`''`, an agent
   that was restarted and has not spoken yet) and an unknown key (`null`, from a ledger that could not be read) are not. */
const personaTalkDismissed = (dismissedAt, msgId) => dismissedAt != null && (dismissedAt === msgId || msgId === '' || msgId == null);

const personaTalkPlaceholder = name => `${name} に伝えること… (⌘+Enter で送信)`;

/* The accessible name of the panel and of the part that is not the bar: "<name>: <the head of what it says>", plain text for `setAttribute`. */
function personaTalkLabel(name, text = '') {
  const head = String(text ?? '').replace(/\s+/g, ' ').trim();
  if (!head) return name;
  const chars = [...head];
  return `${name}: ${chars.length > PT_LABEL_CHARS ? `${chars.slice(0, PT_LABEL_CHARS).join('')}…` : head}`;
}

/* The bar's accessible name: who, in what state, how many are unread, and the head of what it says. */
function personaTalkBarLabel({ name, state = '', unread = 0, text = '' } = {}) {
  const parts = [name];
  if (state) parts.push(state);
  if (unread > 0) parts.push(`未読 ${unread} 件`);
  const head = personaTalkLabel('', text).replace(/^: /, '');
  return head ? `${parts.join('、')}: ${head}` : parts.join('、');
}

/* What is inside an icon: the persona's icon, or a plain glyph for one that cannot be drawn. */
const personaTalkIconInner = (persona, token = '') => personaIconHtml(persona, token) || '<span class="material-symbols-outlined" aria-hidden="true">chat</span>';

/* The strip, drawn once for a session: the bar (a button that opens the panel), the small button that brings it back after ×, the panel
   (the icon larger, the name and state, the buttons that collapse and close, the message, then the send box) and the one status line a
   screen reader hears (its text is the only thing that changes). `key` says what the shell was drawn for (the session: a change of
   persona is put in place, not drawn again); `id` makes the ids that the bar and the box point at. The textarea is empty here: the view
   puts the draft in with `.value`, and a redraw of the shell never happens while it is the same key. The bar comes first in the document,
   so Tab goes from it into the panel it opens; where each sits is the stylesheet's. */
function personaTalkShellHtml({ persona, token = '', open = false, key = '', id = 'pt' } = {}) {
  const name = personaName(persona);
  const icon = personaTalkIconInner(persona, token);
  const panel = `${id}-panel`;
  const box = `${id}-text`;
  const state = '<span class="pt-state"><i class="pt-dot" aria-hidden="true"></i><span class="pt-state-word"></span></span>';
  const glyph = (cls, label, name) => `<button type="button" class="pt-btn" ${cls} aria-label="${label}" title="${label}"><span class="material-symbols-outlined" aria-hidden="true">${name}</span></button>`;
  return `<div class="pt" data-key="${esc(key)}">`
    + `<button type="button" class="pt-bar" data-pt-bar aria-expanded="${open ? 'true' : 'false'}" aria-controls="${esc(panel)}" aria-label="${esc(name)}"${open ? ' inert' : ''}>`
    + `<span class="pt-bar-icon" data-pt-icon>${icon}</span><span class="pt-name">${esc(name)}</span>${state}`
    + '<span class="pt-badge" hidden></span><span class="pt-divider" aria-hidden="true"></span><span class="pt-line"></span><span class="pt-bar-dots"></span>'
    + '<span class="pt-hint"><span class="material-symbols-outlined" aria-hidden="true">expand_less</span><span class="pt-hint-text">クリックで展開</span></span>'
    + '<span class="pt-age"></span></button>'
    + `<button type="button" class="pt-show" data-pt-show hidden>${esc(name)} を表示</button>`
    + `<section class="pt-panel" id="${esc(panel)}" role="region" aria-label="${esc(name)}"${open ? '' : ' hidden inert'}>`
    + `<div class="pt-ava"><span class="pt-ava-ring" data-pt-icon>${icon}</span></div>`
    + '<div class="pt-main"><div class="pt-head">'
    + `<span class="pt-name">${esc(name)}</span>${state}<span class="qc-spacer"></span><span class="pt-age"></span>`
    + `${glyph('data-pt-collapse', 'たたむ', 'expand_more')}${glyph('data-pt-close', '閉じる', 'close')}</div>`
    + '<div class="pt-msg-area" tabindex="-1"><div class="pt-msg"></div><div class="pt-msg-more"></div></div>'
    + '<div class="pt-send">'
    + `<label class="sr-only" for="${esc(box)}">書いて送る</label>`
    + `<textarea class="pt-send-text" id="${esc(box)}" rows="3" placeholder="${esc(personaTalkPlaceholder(name))}"></textarea>`
    + '<div class="pt-send-why tp-muted" hidden></div>'
    + '<div class="pt-send-foot"><label class="wk-send-enter"><input type="checkbox" data-pt-send-enter><span>送ったら Enter も押す</span></label>'
    + '<span class="tp-muted wk-send-key">⌘ / Ctrl + Enter で送る</span><span class="qc-spacer"></span>'
    + '<button type="button" class="btn-m3-tonal" data-pt-send="paste">入れるだけ</button>'
    + '<button type="button" class="btn-m3-primary pt-send-go" data-pt-send="send"><span class="material-symbols-outlined" aria-hidden="true">send</span>送る</button></div>'
    + '</div></div></section>'
    + '<span class="sr-only pt-status" role="status"></span></div>';
}
