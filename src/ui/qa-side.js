/* ── The answered questions of a task, in a sidebar to the right of the middle terminal: the pure half (qa-side-view.js draws and wires it) ──
   The task detail dialog lists a task's answered questions, but it covers the terminal. This is the same list beside it: a button at the
   heading's button row (「質問と回答」, with how many) opens a sidebar of layers, the list first and, over it, the card of a question as it
   was asked, the Issue, the report. These functions take what the page read and return markup or numbers, touching neither the page,
   `state`, `nav` nor the network, so `src/ui/tests/qa-side.test.js` runs them under `node --test`. Loaded after dialog-stack.js and
   task-detail.js (`tdAnsweredOf`, `tdAnswerHtml`), and after question-card.js (`qcIcon`) and util.js (`esc`); they are called, not read,
   when the page loads. Everything that comes from a task or a gate is escaped here. */

/* The sidebar's width in px: what the person may set, what it starts at, the room always left for the terminal (`rest`; qa-side.css keeps
   the same 240), the room it keeps when widened (`wideRest`, 360 there as well) and the work area's width under which there is no room for
   both, so the sidebar is not offered (`roomMin`: the least width plus `rest`). */
const QA_SIDE = { min: 320, max: 900, def: 420, rest: 240, wideRest: 360, roomMin: 560 };

/* Whether a work area `area` px wide has room for the sidebar beside the terminal. A width of 0 is a view not on screen, which says nothing. */
const qaSideRoom = area => !(Number(area) > 0) || Number(area) >= QA_SIDE.roomMin;

/* A width the person set, as the sidebar may have it: a number within its range, and within what `max` (the room the window leaves) allows,
   which is never less than the least. Anything that is not a number is the default. */
const qaSideClamp = (w, max = QA_SIDE.max) => Math.round(Math.max(QA_SIDE.min, Math.min(Math.max(QA_SIDE.min, Number(max) || QA_SIDE.max), Number(w) || QA_SIDE.def)));

/* The widest the sidebar may be when the work area (the width of the view, which is the terminal and the sidebar) is `area` px wide: it leaves
   the terminal its room. */
const qaSideMax = area => Math.min(QA_SIDE.max, Math.max(QA_SIDE.min, Math.floor(Number(area) || 0) - QA_SIDE.rest));

/* The task's answered questions, newest first: the sidebar reads from the latest, where the task detail reads from the first. */
const qaAnsweredOf = (all, isWaiting) => tdAnsweredOf(all, isWaiting).reverse();

/* The button in the heading's button row. `count` is how many questions were answered; with none there is no button, unless `keep` (the
   sidebar is open and waiting for the answers: the button must stay to close it, and it has no number then). `open` is whether the
   sidebar is open (the page keeps it up to date on the button itself, so a heading drawn again does not move the keyboard). */
function qaButtonHtml(count, open = false, { keep = false } = {}) {
  const n = Math.floor(Number(count) || 0);
  if (n < 1 && !keep) return '';
  return `<button type="button" class="btn-m3-text wk-qa-btn" data-wk-term-act="qa" aria-controls="wk-qa" aria-expanded="${open ? 'true' : 'false'}" title="${n ? esc(`回答した質問 ${n} 件`) : '質問と回答'}">`
    + `${qcIcon('forum')}<span>質問と回答</span>${n ? `<span class="wk-qa-count">${n}</span>` : ''}</button>`;
}

/* The list the first layer holds: each answered question as the task detail draws it (`answered` is `qaAnsweredOf`'s). With none, the
   answers are still being read (the page closes the sidebar when none are left once they have been) or could not be (`status` 'failed'), so it says so. */
const qaListHtml = (answered, status = 'loading') => (answered || []).length
  ? `<div class="wk-qa-list">${answered.map(g => tdAnswerHtml(g)).join('')}</div>`
  : `<div class="wk-qa-list"><p class="tp-muted wk-qa-loading" role="status">${status === 'failed' ? '回答済みの質問を読めませんでした' : '読み込み中…'}</p></div>`;

/* Whether widening the sidebar would make it wider: the room a work area `area` px wide leaves beside a terminal that keeps `wideRest` is
   more than the width it has now. A report's layer offers the button only then. */
const qaWideUseful = (area, width) => (Number(area) || 0) - QA_SIDE.wideRest > (Number(width) || 0) + 1;

/* The layers that ask for the room of a widened sidebar: the reports. */
const QA_WIDE_KINDS = ['report', 'html-report'];

/* The button that widens the sidebar, for a layer that wants room (the report): the same two icons and words as the dialog's. */
const qaWideButtonHtml = wide => `<button type="button" class="m3-icon-button qa-wide-btn" data-qa-wide aria-label="${wide ? '元の幅に戻す' : '広げて表示'}" title="${wide ? '元の幅に戻す' : '広げて表示'}">`
  + `<span class="material-symbols-outlined" aria-hidden="true">${wide ? 'close_fullscreen' : 'open_in_full'}</span></button>`;

/* One layer of the sidebar: a head (a way back from the second layer on, the title or a `head` the caller has built, the widen button for
   a layer that has one, and ×) over a body that scrolls. `id` names the title for the layer; `title` and `sub` (the line over it) are plain text,
   `head` markup the caller has escaped (a card's); `wide` is null for a layer with no widen button, else whether the sidebar is wide now; `body` is markup the caller
   has escaped. The classes are the dialog's, so a layer looks like one of its. */
function qaLayerHtml({ key = '', id = '', title = '', sub = '', head = '', back = false, wide = null, body = '', cls = '' } = {}) {
  const backBtn = back ? '<button type="button" class="m3-icon-button qd-back" data-qa-back aria-label="戻る" title="戻る"><span class="material-symbols-outlined" aria-hidden="true">arrow_back</span></button>' : '';
  const main = head || `${sub ? `<div class="qd-sub">${esc(sub)}</div>` : ''}<h2 class="qd-title"${id ? ` id="${esc(id)}"` : ''}>${esc(title)}</h2>`;
  return `<section class="qd-layer wk-qa-layer${cls ? ` ${esc(cls)}` : ''}" data-qa-key="${esc(key)}"${id ? ` aria-labelledby="${esc(id)}"` : ''}>`
    + `<header class="qd-head">${backBtn}<div class="qd-head-main">${main}</div>`
    + (wide == null ? '' : qaWideButtonHtml(!!wide))
    + '<button type="button" class="m3-icon-button qd-x" data-qa-close aria-label="閉じる" title="閉じる"><span class="material-symbols-outlined" aria-hidden="true">close</span></button></header>'
    + `<div class="qd-body" tabindex="0" role="region" aria-label="内容">${body}</div></section>`;
}
