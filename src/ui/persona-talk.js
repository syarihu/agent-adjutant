/* ── Persona mode over the middle terminal: the pure half (persona-talk-view.js draws and wires it) ─────────────────────────────
   While persona mode is on, the session's persona is a button over the terminal and a speech bubble beside it holds what the two
   floating buttons held: the agent's last message and the box that sends text. This file is the markup and the arithmetic of it, as
   functions of what they are given; they touch neither the page nor the network, so `src/ui/tests/persona-talk.test.js` runs them
   under `node --test`. Loaded after work-term.js (the send box's classes are its) and before my-work.js; uses `esc` (util.js) and
   `personaName` / `personaIconHtml` (persona.js) when called. */

/* The icon's place when none was saved: the offset in px from the stage's bottom right, where the two buttons were. */
const PT_DEFAULT_POS = { right: 20, bottom: 12 };
/* The room kept between the icon and its bubble, and the head of the message that goes into the icon's label. */
const PT_GAP = 10;
const PT_LABEL_CHARS = 80;

/* The message part of the bubble: the one thing a poll replaces. It holds nothing focusable, so a redraw never takes the keyboard
   from anything. `thinking` adds three dots (the screen reader hears the shell's status line, not these), alone when there is no message, `unknown` a sentence that
   says why the agent's state is not known, the message as plain text (escaped, not Markdown) with that sentence as a small line
   under it when both there are, else the line for no message. The message is always clamped by the stylesheet (a long line wraps to many rows, which no count of characters can tell);
   the view measures whether anything is cut. The age and 「全文を読む」 are not here, for the same reason. */
function personaTalkMsgHtml({ text = '', thinking = false, unknown = '' } = {}) {
  // A message the board did supply is shown even when the state is not known (the reason is a small line under it) and while the
  // agent writes the next one (the dots come under it, as a chat app's typing line does).
  const note = unknown ? `<p class="pt-note pt-small">${esc(unknown)}</p>` : '';
  const dots = thinking ? '<span class="pt-dots" aria-hidden="true"><i></i><i></i><i></i></span>' : '';
  if (text) return `<p class="pt-text pt-clamp">${esc(text)}</p>${note}${dots}`;
  if (thinking) return dots;
  if (unknown) return `<p class="pt-text pt-note">${esc(unknown)}</p>`;
  return '<p class="pt-text pt-note">まだ何も話していません</p>';
}

/* The two attributes that carry the persona's name besides the labels, so that a rename is put in place without drawing the shell again. */
const personaTalkIconTitle = (name, unread = false) => unread ? `${name} — 新しいメッセージ` : `${name} — ドラッグで動かせます`;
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

const personaTalkPlaceholder = name => `${name}に伝えること。Markdown のまま書ける`;

/* The icon's accessible name, plain text for `setAttribute`: "<name>: <the head of what it says>". */
function personaTalkLabel(name, text = '') {
  const head = String(text ?? '').replace(/\s+/g, ' ').trim();
  if (!head) return name;
  const chars = [...head];
  return `${name}: ${chars.length > PT_LABEL_CHARS ? `${chars.slice(0, PT_LABEL_CHARS).join('')}…` : head}`;
}

/* The float, drawn once for a session: the icon as a button, the bubble (the message part, the age and the button for all of it,
   then the send box), then the one status line a screen reader hears (its text is the only thing that changes). `key` says
   what the shell was drawn for (the session: a change of persona is put in place, not drawn again); `id` makes the ids that the icon and the label point at. The textarea is empty here: the view puts
   the draft in with `.value`, and a redraw of the shell never happens while it is the same key. */
/* What is inside the icon button: the persona's icon, or a plain glyph for one that cannot be drawn. */
const personaTalkIconInner = (persona, token = '') => personaIconHtml(persona, token) || '<span class="material-symbols-outlined" aria-hidden="true">chat</span>';

function personaTalkShellHtml({ persona, token = '', open = true, key = '', id = 'pt' } = {}) {
  const name = personaName(persona);
  const icon = personaTalkIconInner(persona, token);
  const bubble = `${id}-bubble`;
  const box = `${id}-text`;
  // The icon comes first in the document, so that Tab goes from it into the bubble it opens; where each sits is the stylesheet's.
  return `<div class="pt" data-key="${esc(key)}">`
    + `<button type="button" class="pt-icon" data-pt-icon aria-expanded="${open ? 'true' : 'false'}" aria-controls="${esc(bubble)}" aria-label="${esc(name)}" title="${esc(personaTalkIconTitle(name))}">${icon}</button>`
    + `<section class="pt-bubble" id="${esc(bubble)}" role="region" aria-label="${esc(name)}"${open ? '' : ' hidden'}>`
    + '<div class="pt-body"><div class="pt-msg"></div>'
    + '<div class="pt-meta"><span class="pt-age tp-muted"></span><button type="button" class="btn-m3-text pt-more" data-pt-more hidden>全文を読む</button></div>'
    + '<div class="pt-send">'
    + `<label class="pt-send-label" for="${esc(box)}">書いて送る</label>`
    + `<textarea class="pt-send-text" id="${esc(box)}" rows="2" placeholder="${esc(personaTalkPlaceholder(name))}"></textarea>`
    + '<div class="pt-send-why tp-muted" hidden></div>'
    + '<div class="pt-send-foot"><label class="wk-send-enter"><input type="checkbox" data-pt-send-enter><span>送ったら Enter も押す</span></label>'
    + '<span class="tp-muted wk-send-key">⌘ / Ctrl + Enter で送る</span><span class="qc-spacer"></span>'
    + '<button type="button" class="btn-m3-tonal" data-pt-send="paste">入れるだけ</button>'
    + '<button type="button" class="btn-m3-primary" data-pt-send="send">送る</button></div>'
    + '</div></div></section>'
    + '<span class="sr-only pt-status" role="status"></span></div>';
}

/* Where the float sits: the saved offset `pos` { right, bottom } (px from the stage's bottom right, to the icon's corner) kept
   inside the stage. That is always where the icon is, whichever side the bubble opens on. `stage` is { w, h }; `box` is { iw, ih }
   for the icon and { bw, bh } for the bubble as it would be drawn whole (0 while it is shut). The saved offset is not changed by a
   small stage: only what is drawn is. Returns
   - `right`, `bottom`: the icon's offset;
   - `below`: the bubble is under the icon (it does not fit above, and there is more room below);
   - `bubbleRight`: the bubble's offset from the stage's right edge, its right edge on the icon's but moved left or right so that the
     whole bubble is inside the stage;
   - `bubbleMax`: the room on the chosen side of the icon less the gap, which the bubble's height is limited to (it scrolls inside);
   - `tail`: where the bubble's tail is, in px from its left edge, pointing at the icon's middle. */
function personaTalkPlace(pos, stage, box) {
  const num = (v, d) => Number.isFinite(v) ? v : d;
  const iw = Math.max(0, num(box?.iw, 0)), ih = Math.max(0, num(box?.ih, 0));
  const bw = Math.max(0, num(box?.bw, 0)), bh = Math.max(0, num(box?.bh, 0));
  const sw = Math.max(0, num(stage?.w, 0)), sh = Math.max(0, num(stage?.h, 0));
  const clamp = (v, max) => Math.min(Math.max(v, 0), Math.max(0, max));
  const right = clamp(num(pos?.right, PT_DEFAULT_POS.right), sw - iw);
  const bottom = clamp(num(pos?.bottom, PT_DEFAULT_POS.bottom), sh - ih);
  const above = sh - bottom - ih;
  const room = bh ? bh + PT_GAP : 0;
  const below = room > above && bottom > above;
  const bubbleRight = clamp(right, sw - bw);
  const left = sw - bubbleRight - bw;
  const middle = sw - right - iw / 2;
  return {
    right, bottom, below, bubbleRight,
    bubbleMax: Math.max(0, (below ? bottom : above) - PT_GAP),
    tail: Math.min(Math.max(middle - left - 5, 14), Math.max(14, bw - 24)),
  };
}
