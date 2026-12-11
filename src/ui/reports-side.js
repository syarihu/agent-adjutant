/* ── The HTML reports of a task, in the third panel of the tool window strip beside the middle terminal: the pure half (reports-side-view.js draws and wires it) ──
   A worker's HTML report (the `report` of a gate) used to be reachable one at a time: 質問と回答 → the card it was asked on → レポートを開く.
   This lists them all. The third icon of the strip at the right edge of 「いまの仕事」 (side-tools.js; 「レポート」, with how many) opens a panel
   whose first layer is the selected task's reports, newest first, and over it the report of the row that was pressed. A gate that is
   answered, a record (`wait: false`) and a gate still waiting all count: the report stays readable after the gate is archived. A `quick`
   gate has no report button on its card (question-card.js), so it has none here. These functions take what the page read and return
   markup or lists, touching neither the page, `state`, `nav` nor the network, so `src/ui/tests/reports-side.test.js` runs them under
   `node --test`. Loaded after task-detail.js (`tdKindChip`) and task-view.js (`claimSeq`), qa-side.js (`QA_LIST_SAYS`) and util.js (`esc`,
   `when`, `ago`) and decide.js (`gateRef`); they are called, not read, when the page loads. Everything that comes from a gate is escaped
   here. */

/* The task's gates that have a report, newest first (`gates` is `gatesOf`'s, oldest first, but it is not relied on): the one opened last
   leads, and gates opened in the same second go by the sequence at the end of the id, reversed from how `gatesOf` orders them. */
const rpReportsOf = gates => (gates || [])
  .filter(g => g && g.report && !g.quick)
  .sort((a, b) => (b.openedAt || '').localeCompare(a.openedAt || '') || claimSeq(b) - claimSeq(a));

/* What the list says where it has no row, by `status`: the same reasons as the answered questions' list (`QA_LIST_SAYS`), with the words
   of reports for 'failed' and 'empty'. An unknown `status` is read as 'loading'. */
const RP_LIST_SAYS = {
  ...QA_LIST_SAYS,
  failed: 'レポートを読めませんでした',
  empty: 'まだレポートはありません',
  'no-task': '仕事を選ぶと、その仕事のレポートが出ます',
};

/* One row: the gate's kind, a mark when it is still waiting for an answer, when it was opened (the stamp's own words as the title) and its
   title; the whole row is the button that opens the report. */
function rpRowHtml(g, waiting = false) {
  const title = g.title || '';
  return `<button type="button" class="wk-rp-row" data-rp-open="${esc(gateRef(g))}">`
    + `<span class="wk-rp-head">${tdKindChip(g.kind)}${waiting ? '<span class="wk-rp-wait">回答待ち</span>' : ''}`
    + `<span class="wk-rp-at" title="${esc(ago(g.openedAt))}">${esc(when(g.openedAt))}</span></span>`
    + `<span class="wk-rp-title">${esc(title)}</span></button>`;
}

/* What a list that has rows says under them while the answered gates are not all known: the history is still being read ('loading'), or its
   read failed ('failed'), so only the gates waiting now and the records are listed. The other statuses say nothing. */
const RP_PARTIAL_SAYS = {
  loading: '回答済みのレポートを読み込み中…',
  failed: '回答済みのレポートを読めませんでした（ほかにもある場合があります）',
};

/* The list the first layer holds (`reports` is `rpReportsOf`'s; `waitingNow` says whether a gate is still waiting). With none, it says which
   of the reasons above there is. With rows and a `status` of 'loading' or 'failed' the rows stay usable and one line under them says the
   list may be incomplete. */
function rpListHtml(reports, status = 'loading', waitingNow = () => false) {
  if (!(reports || []).length) return `<div class="wk-rp-list"><p class="tp-muted wk-qa-loading" role="status">${RP_LIST_SAYS[status] || RP_LIST_SAYS.loading}</p></div>`;
  const partial = RP_PARTIAL_SAYS[status];
  return `<div class="wk-rp-list">${reports.map(g => rpRowHtml(g, !!waitingNow(g))).join('')}`
    + `${partial ? `<p class="tp-muted wk-rp-partial" role="status">${partial}</p>` : ''}</div>`;
}
