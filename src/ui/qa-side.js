/* ── The answered questions of a task, in the first panel of the tool window strip beside the middle terminal: the pure half (qa-side-view.js draws and wires it) ──
   The task detail dialog lists a task's answered questions, but it covers the terminal. This is the same list beside it: the first icon of
   the strip at the right edge of 「いまの仕事」 (side-tools.js; 「質問と回答」, with how many) opens a panel of layers, the list first and, over
   it, the card of a question as it was asked, the Issue, the report. These functions take what the page read and return markup or numbers,
   touching neither the page, `state`, `nav` nor the network, so `src/ui/tests/qa-side.test.js` runs them under `node --test`. Loaded after
   dialog-stack.js and task-detail.js (`tdAnsweredOf`, `tdAnswerHtml`), and after question-card.js (`qcIcon`) and util.js (`esc`); they are
   called, not read, when the page loads. The panel's width, the room the terminal keeps and the widening are the strip's (side-tools.js).
   Everything that comes from a task or a gate is escaped here. */

/* The task's answered questions, newest first: the panel reads from the latest, where the task detail reads from the first. */
const qaAnsweredOf = (all, isWaiting) => tdAnsweredOf(all, isWaiting).reverse();

/* What the list says where it has no row to show, by `status`: the answers are being read ('loading', also the default), the read failed
   ('failed': that is not "none"), the task has none ('empty': they have been read and there are none) no task is selected ('no-task') or the one selected is not on the board ('missing').
   The panel stays open for each, so it says why there is nothing. */
const QA_LIST_SAYS = {
  loading: '読み込み中…',
  failed: '回答済みの質問を読めませんでした',
  empty: 'まだ回答した質問はありません',
  'no-task': '仕事を選ぶと、その仕事の質問と回答が出ます',
  missing: 'この仕事は見つかりません',
};

/* The list the first layer holds: each answered question as the task detail draws it (`answered` is `qaAnsweredOf`'s). With none, it says
   which of the reasons above there is; an unknown `status` is read as 'loading'. */
const qaListHtml = (answered, status = 'loading') => (answered || []).length
  ? `<div class="wk-qa-list">${answered.map(g => tdAnswerHtml(g)).join('')}</div>`
  : `<div class="wk-qa-list"><p class="tp-muted wk-qa-loading" role="status">${QA_LIST_SAYS[status] || QA_LIST_SAYS.loading}</p></div>`;

/* The layers that ask the strip for the room of a widened panel: the reports. */
const QA_WIDE_KINDS = ['report', 'html-report'];

/* The button that widens the panel, for a layer that wants room (the report): the same two icons and words as the dialog's. */
const qaWideButtonHtml = wide => `<button type="button" class="m3-icon-button qa-wide-btn" data-qa-wide aria-label="${wide ? '元の幅に戻す' : '広げて表示'}" title="${wide ? '元の幅に戻す' : '広げて表示'}">`
  + `<span class="material-symbols-outlined" aria-hidden="true">${wide ? 'close_fullscreen' : 'open_in_full'}</span></button>`;

/* One layer of the panel: a head (a way back from the second layer on, the title or a `head` the caller has built, the widen button for
   a layer that has one, and 「－」, which hides the panel back to the strip) over a body that scrolls. `id` names the title for the layer; `title` and `sub` (the line over it) are plain text,
   `head` markup the caller has escaped (a card's); `wide` is null for a layer with no widen button, else whether the panel is wide now; `body` is markup the caller
   has escaped. The classes are the dialog's, so a layer looks like one of its. */
function qaLayerHtml({ key = '', id = '', title = '', sub = '', head = '', back = false, wide = null, body = '', cls = '' } = {}) {
  const backBtn = back ? '<button type="button" class="m3-icon-button qd-back" data-qa-back aria-label="戻る" title="戻る"><span class="material-symbols-outlined" aria-hidden="true">arrow_back</span></button>' : '';
  const main = head || `${sub ? `<div class="qd-sub">${esc(sub)}</div>` : ''}<h2 class="qd-title"${id ? ` id="${esc(id)}"` : ''}>${esc(title)}</h2>`;
  return `<section class="qd-layer wk-qa-layer${cls ? ` ${esc(cls)}` : ''}" data-qa-key="${esc(key)}"${id ? ` aria-labelledby="${esc(id)}"` : ''}>`
    + `<header class="qd-head">${backBtn}<div class="qd-head-main">${main}</div>`
    + (wide == null ? '' : qaWideButtonHtml(!!wide))
    + '<button type="button" class="m3-icon-button qd-x" data-qa-close aria-label="隠す" title="隠す（右端の列に戻ります）"><span class="material-symbols-outlined" aria-hidden="true">remove</span></button></header>'
    + `<div class="qd-body" tabindex="0" role="region" aria-label="内容">${body}</div></section>`;
}
