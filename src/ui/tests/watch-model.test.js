/* 見張り: the words, the stages and the steps of a save (src/ui/watch-model.js), and the address of the screen (nav.js), run with
   `node --test`. watch-model.js has no DOM, so it is loaded whole into a context with util.js and the board's stages. */
const test = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const read = f => fs.readFileSync(path.join(__dirname, '..', f), 'utf8');
const cut = (src, re) => {
  const m = src.match(re);
  assert.ok(m, `not found: ${re}`);
  return m[0];
};

const ctx = vm.createContext({ URL, URLSearchParams });
const run = (code, name) => vm.runInContext(code, ctx, { filename: name });
run(read('util.js'), 'util.js');
run(cut(read('core.js'), /^const AGENT_COLUMNS = \[[\s\S]*?\n\];\n/m), 'core.js');
run(cut(read('org.js'), /^const orgOf = [^\n]*\n/m), 'org.js');
run(read('watch-model.js'), 'watch-model.js');
const m = vm.runInContext(`({ watchStatusOf, watchVisWord, watchVisOf, watchCountsLine, watchCheckedLine, watchHeadSub, watchReasonOf, watchJudgeText,
  watchWaitingOf, watchScopeOf, watchRefOf, watchPathOf, watchRowsIn, watchErrorsIn, watchChoicesIn, watchOutsideOrg, watchSeqAccept, watchSharedRepos, watchRepoLabel, watchFormView, watchSavePlan, watchConfirmOf, watchTickFrom, watchFormOnEvent, watchFollowChanged, watchDraftAfter, watchWriteCheckView, watchStateOf, watchOpenTasksOf, watchRemoveLines, watchRemovedText, watchRemoveBusyText, watchErrorHides, watchKey, watchKeyOf, watchBodyOf, WATCH_PR_CONDITION, WATCH_RECEIVE, AGENT_COLUMNS })`, ctx);
const plain = x => JSON.parse(JSON.stringify(x));

const stamp = secs => new Date(secs * 1000).toISOString().replace(/[-:]/g, '').replace(/\.\d+Z$/, 'Z');
const NOW = Date.UTC(2026, 9, 1, 12, 0, 0) / 1000;

test('a watch is 開始中, 停止中 or 検索条件の確認待ち, and a state this page does not know is shown as it came', () => {
  assert.deepStrictEqual(plain(m.watchStatusOf({ state: 'running' })), ['開始中', 'pill-good']);
  assert.deepStrictEqual(plain(m.watchStatusOf({ state: 'stopped' })), ['停止中', 'pill-neutral']);
  assert.deepStrictEqual(plain(m.watchStatusOf({ state: 'pending' })), ['検索条件の確認待ち', 'pill-warn']);
  assert.deepStrictEqual(plain(m.watchStatusOf({ state: 'paused-soon' })), ['paused-soon', 'pill-neutral']);
  assert.deepStrictEqual(plain(m.watchStatusOf(null)), ['', 'pill-neutral']);
  // What an action answers with has no state of its own: it is derived the way the server does.
  assert.strictEqual(m.watchStateOf({ running: true, query: 'q' }), 'running');
  assert.strictEqual(m.watchStateOf({ running: false, query: 'q' }), 'stopped');
  assert.strictEqual(m.watchStateOf({ running: false }), 'pending');
});

test('visibility says public or private, and nothing for a repository that could not be read', () => {
  assert.strictEqual(m.watchVisWord('public'), 'public');
  assert.strictEqual(m.watchVisWord('private'), 'private');
  assert.strictEqual(m.watchVisWord('unknown'), '');
  assert.strictEqual(m.watchVisWord(undefined), '');
  assert.strictEqual(m.watchVisOf({ poll: { visibility: 'public' } }), 'public');
  assert.strictEqual(m.watchVisOf({ poll: null }), '');
});

test('the counts line has the three numbers, and a missing one is 0', () => {
  assert.strictEqual(m.watchCountsLine({ working: 2, pr: 1, done: 5, skipped: 4 }), '作業中 2 · PR 1 · 見送り 4');
  assert.strictEqual(m.watchCountsLine({}), '作業中 0 · PR 0 · 見送り 0');
  assert.strictEqual(m.watchCountsLine(undefined), '作業中 0 · PR 0 · 見送り 0');
});

test('the checked line counts from the server stamp: running says when the next look is, stopped says how long ago the last was', () => {
  const at = mins => ({ checkedAt: stamp(NOW - mins * 60) });
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: at(2) }, NOW), '2分前に確認・次は約3分後');
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: at(0) }, NOW), 'たった今に確認・次は約5分後');
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: at(7) }, NOW), '7分前に確認・次はまもなく');
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: at(125) }, NOW), '2時間前に確認・次はまもなく');
  assert.strictEqual(m.watchCheckedLine({ state: 'stopped', poll: at(120) }, NOW), '停止中・最後の確認は2時間前');
  assert.strictEqual(m.watchCheckedLine({ state: 'pending', poll: at(3) }, NOW), '停止中・最後の確認は3分前');
  // Never looked, or a stamp that is not one: nothing to count from. A clock behind the server's is 0, not negative.
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: null }, NOW), 'まだ確認していない');
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: { checkedAt: null, error: 'x' } }, NOW), 'まだ確認していない');
  assert.strictEqual(m.watchCheckedLine({ state: 'running', poll: { checkedAt: 'soon' } }, NOW), 'まだ確認していない');
  assert.strictEqual(m.watchCheckedLine({ state: 'stopped', poll: { checkedAt: stamp(NOW + 90) } }, NOW), '停止中・最後の確認はたった今');
});

test('the head says the visibility first, and leaves it out when it is not known', () => {
  const poll = { checkedAt: stamp(NOW - 60), visibility: 'private' };
  assert.strictEqual(m.watchHeadSub({ state: 'running', poll }, NOW), 'private · 1分前に確認・次は約4分後');
  assert.strictEqual(m.watchHeadSub({ state: 'running', poll: { ...poll, visibility: 'unknown' } }, NOW), '1分前に確認・次は約4分後');
  assert.strictEqual(m.watchHeadSub({ state: 'pending', poll: null }, NOW), 'まだ確認していない');
});

test('every reason has its words, and one this page does not know falls back to what came', () => {
  const label = item => m.watchReasonOf(item)[0];
  assert.strictEqual(label({ kind: 'skip', reason: '1〜2ファイルでは収まらない' }), '条件に合わない');
  assert.strictEqual(label({ kind: 'lost', reason: 'claimed by another watch' }), '他で着手済み');
  const checks = {
    fetch: '取得に失敗（次回再試行）', 'permission-lookup': '取得に失敗（次回再試行）', 'claimed-elsewhere': '他で着手済み',
    'no-write-access': '書き込み権限のない人の書き込み', 'bot-author': 'bot の書き込み', 'bot-editor': 'bot の書き込み',
    'no-author': '書いた人が分からない', 'no-comment-author': '書いた人が分からない', 'too-many-comments': 'コメントが多すぎる', closed: '閉じられた',
  };
  for (const [reason, words] of Object.entries(checks)) assert.strictEqual(label({ kind: 'check', reason }), words, reason);
  // A reason from a newer server, and an item with none.
  assert.strictEqual(label({ kind: 'check', reason: 'new-rule' }), 'new-rule');
  assert.strictEqual(label({ kind: 'check' }), '見送り');
  assert.strictEqual(label({ kind: 'other', reason: 'because' }), 'because');
  assert.strictEqual(label({}), '見送り');
  // Every row has a pill class and an icon, the fallback included.
  for (const item of [{ kind: 'skip' }, { kind: 'lost' }, { kind: 'check', reason: 'closed' }, { kind: 'check', reason: 'zzz' }, {}]) {
    const [, cls, icon] = m.watchReasonOf(item);
    assert.match(cls, /^pill-/);
    assert.ok(icon);
  }
});

test('what is said about a left issue is the judgement, the claim, or the failure detail', () => {
  assert.strictEqual(m.watchJudgeText({ kind: 'skip', reason: 'too big' }), 'too big');
  assert.strictEqual(m.watchJudgeText({ kind: 'lost', reason: 'taken' }), 'taken');
  assert.strictEqual(m.watchJudgeText({ kind: 'check', reason: 'fetch', detail: 'HTTP 502' }), 'HTTP 502');
  assert.strictEqual(m.watchJudgeText({ kind: 'check', reason: 'fetch' }), '');
});

test('a waiting issue is 判定待ち until it is taken, then 着手待ち', () => {
  assert.strictEqual(m.watchWaitingOf({ state: 'undecided' })[0], '判定待ち');
  assert.strictEqual(m.watchWaitingOf({ state: 'unjudged' })[0], '判定待ち');
  assert.strictEqual(m.watchWaitingOf({ state: 'taken' })[0], '着手待ち');
  assert.strictEqual(m.watchWaitingOf({ state: 'starting' })[0], '着手待ち');
  assert.strictEqual(m.watchWaitingOf({ state: 'later' })[0], '判定待ち');
});

test('a watch has the board\'s stages and 見送り after them; waiting issues go to 着手前 and left ones to 見送り', () => {
  const detail = { items: {
    started: [{ number: 4, taskId: 'adj-4' }, { number: 6, taskId: 'adj-6' }],
    waiting: [{ number: 7, state: 'undecided' }],
    skipped: [{ number: 8, kind: 'skip', reason: 'a' }, { number: 9, kind: 'check', reason: 'closed' }],
  } };
  const scope = m.watchScopeOf(detail, m.AGENT_COLUMNS);
  const ids = plain(scope.defs).map(d => d.id);
  assert.deepStrictEqual(ids, [...plain(m.AGENT_COLUMNS).map(d => d.id), 'skip']);
  assert.strictEqual(ids[ids.length - 1], 'skip');
  assert.deepStrictEqual(plain(scope.defs[scope.defs.length - 1]), { id: 'skip', label: '見送り', icon: 'block' });
  assert.deepStrictEqual([...scope.taskIds].sort(), ['adj-4', 'adj-6']);
  assert.deepStrictEqual(plain(scope.extras.before).map(x => [x.number, x.extra]), [[7, 'waiting']]);
  assert.deepStrictEqual(plain(scope.extras.skip).map(x => [x.number, x.extra]), [[8, 'skipped'], [9, 'skipped']]);
  // The board's stages are not changed by it.
  assert.strictEqual(m.AGENT_COLUMNS.length + 1, scope.defs.length);
});

test('a watch with no document yet has the stages and nothing in them', () => {
  const scope = m.watchScopeOf({ items: {} }, m.AGENT_COLUMNS);
  assert.strictEqual(scope.taskIds.size, 0);
  assert.deepStrictEqual(plain(scope.extras), { before: [], skip: [] });
  assert.strictEqual(m.watchScopeOf(null, m.AGENT_COLUMNS).defs.length, m.AGENT_COLUMNS.length + 1);
});

test('the address names the repository as owner/repo and nothing that could climb', () => {
  assert.strictEqual(m.watchRefOf('Acme/Widget'), 'acme/widget');
  assert.strictEqual(m.watchRefOf('acme/my.repo_2-x'), 'acme/my.repo_2-x');
  for (const bad of ['', null, undefined, 'acme', 'acme/', '/widget', 'a/b/c', '../x', 'acme/..', 'acme/.', '-acme/widget', 'ac me/widget', 'acme/wid get', 'acme/widget?x=1', 'acme/%2e%2e']) {
    assert.strictEqual(m.watchRefOf(bad), null, String(bad));
  }
  assert.strictEqual(m.watchPathOf('acme/widget'), '/api/watches/acme/widget');
});

const watch = (extra = {}) => ({ repo: 'acme/widget', generation: 1, state: 'pending', condition: '誤字を直すだけのもの', query: null, proposedQuery: null, writeAccessCheck: true, ...extra });

test('the query box and the buttons follow what was typed and what the hub has made', () => {
  const view = (w, extra = {}) => plain(m.watchFormView({ watch: w, condition: w ? w.condition : '', confirmedFor: null, vis: 'private', making: false, ...extra }));
  // Nothing written yet: nothing to make a query from.
  assert.strictEqual(view(null, { condition: '' }).query, 'empty');
  assert.strictEqual(view(null, { condition: '誤字' }).query, 'unsaved');
  // Saved, the hub has not answered.
  assert.strictEqual(view(watch(), { making: true }).query, 'making');
  assert.strictEqual(view(watch()).query, 'making');
  // The hub answered: a proposal to confirm, and 開始 waits for the tick.
  const proposed = watch({ proposedQuery: 'label:typo no:assignee' });
  const v = view(proposed);
  assert.deepStrictEqual([v.query, v.queryShown, v.canConfirm, v.confirmChecked, v.startDisabled], ['proposal', 'label:typo no:assignee', true, false, true]);
  const ticked = view(proposed, { confirmedFor: { generation: 1, query: 'label:typo no:assignee' } });
  assert.deepStrictEqual([ticked.confirmChecked, ticked.startDisabled], [true, false]);
  // A confirmed query on a stopped watch starts without a tick; saving is for a condition that is there.
  const stopped = watch({ state: 'stopped', query: 'label:typo' });
  assert.deepStrictEqual([view(stopped).query, view(stopped).startDisabled, view(stopped).canConfirm], ['query', false, false]);
  assert.strictEqual(view(null, { condition: '  ' }).saveDisabled, true);
  assert.strictEqual(view(stopped).saveDisabled, false);
});

test('a proposal that is already there is shown ahead of the wait, and is the only thing that can be confirmed', () => {
  const proposed = watch({ proposedQuery: 'label:typo', generation: 2 });
  const v = plain(m.watchFormView({ watch: proposed, condition: proposed.condition, confirmedFor: null, vis: 'private', making: true }));
  assert.deepStrictEqual([v.query, v.queryShown, v.canConfirm], ['proposal', 'label:typo', true]);
  // With none, the wait is shown and nothing can be confirmed.
  const waiting = plain(m.watchFormView({ watch: watch(), condition: watch().condition, confirmedFor: null, vis: 'private', making: true }));
  assert.deepStrictEqual([waiting.query, waiting.canConfirm], ['making', false]);
  // Every state in which the box can be ticked shows the proposal it is for.
  for (const making of [true, false]) {
    const view = plain(m.watchFormView({ watch: proposed, condition: proposed.condition, confirmedFor: null, vis: 'private', making }));
    assert.strictEqual(view.canConfirm, view.query === 'proposal');
  }
});

test('an edited condition drops the proposal from the form and says the watch starts over', () => {
  const proposed = watch({ proposedQuery: 'label:typo' });
  const v = plain(m.watchFormView({ watch: proposed, condition: '別の条件', confirmedFor: { generation: 1, query: 'label:typo' }, vis: 'private', making: false }));
  assert.deepStrictEqual([v.query, v.canConfirm, v.confirmChecked, v.startDisabled], ['unsaved', false, false, true]);
  assert.match(v.conditionNote, /検索条件は外れ/);
  const running = plain(m.watchFormView({ watch: watch({ state: 'running', query: 'q' }), condition: '別の条件', confirmedFor: null, vis: 'private', making: false }));
  assert.match(running.conditionNote, /止まります/);
  assert.strictEqual(plain(m.watchFormView({ watch: proposed, condition: '  誤字を直すだけのもの ', confirmedFor: null, vis: 'private', making: false })).conditionNote, '');
});

test('write access is forced on for a public repository and for one whose visibility is not known', () => {
  const view = vis => plain(m.watchFormView({ watch: null, condition: 'x', confirmedFor: null, vis, making: false }));
  assert.strictEqual(view('public').writeForced, true);
  assert.match(view('public').writeNote, /public リポジトリでは外せません/);
  assert.strictEqual(view('').writeForced, true);
  assert.match(view('').writeNote, /分からない/);
  assert.strictEqual(view('private').writeForced, false);
  assert.match(view('private').writeNote, /外してもかまいません/);
});

test('while the visibility is still being read the saved write access choice stands, and nothing is forced', () => {
  const v = plain(m.watchFormView({ watch: null, condition: 'x', confirmedFor: null, vis: null, making: false }));
  assert.strictEqual(v.writeForced, false);
  assert.match(v.writeNote, /確かめています/);
  assert.strictEqual(plain(m.watchFormView({ watch: null, condition: 'x', confirmedFor: null, vis: undefined, making: false })).writeForced, false);
});

test('the tick is for the proposal and the generation on screen when it was made, and goes when either changes', () => {
  const proposed = watch({ proposedQuery: 'label:typo', generation: 3 });
  const tick = { generation: 3, query: 'label:typo' };
  assert.deepStrictEqual(plain(m.watchConfirmOf(proposed, tick)), tick);
  // A poll replaced the proposal with another query, or the same words under a newer generation: not what was ticked.
  assert.strictEqual(m.watchConfirmOf({ ...proposed, proposedQuery: 'label:other' }, tick), null);
  assert.strictEqual(m.watchConfirmOf({ ...proposed, generation: 4 }, tick), null);
  assert.strictEqual(m.watchConfirmOf({ ...proposed, proposedQuery: null }, tick), null);
  assert.strictEqual(m.watchConfirmOf(proposed, null), null);
  // The form then shows it unticked and 開始 off, and the save sends nothing for it.
  const view = w => plain(m.watchFormView({ watch: w, condition: w.condition, confirmedFor: tick, vis: 'private', making: false }));
  assert.deepStrictEqual([view(proposed).confirmChecked, view(proposed).startDisabled], [true, false]);
  const replaced = { ...proposed, proposedQuery: 'label:other' };
  assert.deepStrictEqual([view(replaced).confirmChecked, view(replaced).startDisabled], [false, true]);
  const plan = w => plain(m.watchSavePlan({ watch: w, condition: w.condition, writeAccessCheck: true, confirmedFor: tick, start: true }));
  assert.deepStrictEqual(plan(replaced), []);
  // What is sent is the ticked pair, with the generation.
  assert.deepStrictEqual(plan(proposed), [['confirm', { action: 'confirm', query: 'label:typo', generation: 3, start: true }]]);
});

test('a save of a new watch is one add; an edit sends what changed, then the confirmation the person ticked', () => {
  const plan = a => plain(m.watchSavePlan(a));
  assert.deepStrictEqual(plan({ watch: null, repo: 'acme/widget', condition: ' 誤字 ', writeAccessCheck: false }),
    [['add', { repo: 'acme/widget', condition: '誤字', cleanupAfterDraft: false, readyWhenDone: false, writeAccessCheck: false }]]);
  const proposed = watch({ proposedQuery: 'label:typo' });
  // Nothing changed and nothing ticked: no call.
  assert.deepStrictEqual(plan({ watch: proposed, condition: proposed.condition, writeAccessCheck: true, confirmedFor: null, start: false }), []);
  const tick = { generation: 1, query: 'label:typo' };
  // Ticked and saved: confirm what was shown, without starting.
  assert.deepStrictEqual(plan({ watch: proposed, condition: proposed.condition, writeAccessCheck: true, confirmedFor: tick, start: false }),
    [['confirm', { action: 'confirm', query: 'label:typo', generation: 1, start: false }]]);
  // 開始 on a ticked proposal confirms and starts in one call.
  assert.deepStrictEqual(plan({ watch: proposed, condition: proposed.condition, writeAccessCheck: true, confirmedFor: tick, start: true }),
    [['confirm', { action: 'confirm', query: 'label:typo', generation: 1, start: true }]]);
  // 開始 on a proposal that was not ticked confirms nothing.
  assert.deepStrictEqual(plan({ watch: proposed, condition: proposed.condition, writeAccessCheck: true, confirmedFor: null, start: true }), []);
  // A ticked proposal and a changed write access check: confirm first (the edit moves the generation), then the edit, then the start.
  assert.deepStrictEqual(plan({ watch: proposed, condition: proposed.condition, writeAccessCheck: false, confirmedFor: tick, start: true }),
    [['confirm', { action: 'confirm', query: 'label:typo', generation: 1, start: false }], ['edit', { action: 'edit', writeAccessCheck: false }], ['start', { action: 'start' }]]);
  // Only the write access changed: an edit of it alone, and the proposal is kept for the person to confirm.
  assert.deepStrictEqual(plan({ watch: proposed, condition: proposed.condition, writeAccessCheck: false, confirmedFor: null, start: false }),
    [['edit', { action: 'edit', writeAccessCheck: false }]]);
  // A changed condition: the server drops the proposal and the query, so nothing is confirmed after it, ticked or not.
  assert.deepStrictEqual(plan({ watch: proposed, condition: '別の条件', writeAccessCheck: true, confirmedFor: tick, start: true }),
    [['edit', { action: 'edit', condition: '別の条件' }]]);
  assert.deepStrictEqual(plan({ watch: proposed, condition: '別の条件', writeAccessCheck: false, confirmedFor: null, start: false }),
    [['edit', { action: 'edit', condition: '別の条件', writeAccessCheck: false }]]);
});

test('an answer older than the last one taken in is dropped', () => {
  // Started 1, then 2 (after a stop): 2 is taken in first, and 1 arriving late must not undo it.
  let committed = 0;
  assert.strictEqual(m.watchSeqAccept(committed, 2), true);
  committed = 2;
  assert.strictEqual(m.watchSeqAccept(committed, 1), false);
  assert.strictEqual(m.watchSeqAccept(committed, 2), true);
  assert.strictEqual(m.watchSeqAccept(committed, 3), true);
});

test('a forced write access box sends nothing: an untouched save of a watch whose saved preference is off makes no call', () => {
  const plan = a => plain(m.watchSavePlan(a));
  const off = watch({ writeAccessCheck: false, state: 'stopped', query: 'q' });
  // The box shows on (forced by a public repository) and the dialog leaves the value out.
  assert.deepStrictEqual(plan({ watch: off, condition: off.condition, writeAccessCheck: undefined, confirmedFor: null, start: false }), []);
  // The person's own choice, when the box is free, still counts.
  assert.deepStrictEqual(plan({ watch: off, condition: off.condition, writeAccessCheck: true, confirmedFor: null, start: false }), [['edit', { action: 'edit', writeAccessCheck: true }]]);
  // A changed condition sends the condition alone.
  assert.deepStrictEqual(plan({ watch: off, condition: '別', writeAccessCheck: undefined, confirmedFor: null, start: false }), [['edit', { action: 'edit', condition: '別' }]]);
  // 開始 on it starts without touching the preference (and so without moving the generation).
  assert.deepStrictEqual(plan({ watch: off, condition: off.condition, writeAccessCheck: undefined, confirmedFor: null, start: true }), [['start', { action: 'start' }]]);
});

test('開始 on a stopped watch with its confirmed query is a start; on a running one it is nothing', () => {
  const plan = a => plain(m.watchSavePlan(a));
  const stopped = watch({ state: 'stopped', query: 'label:typo' });
  assert.deepStrictEqual(plan({ watch: stopped, condition: stopped.condition, writeAccessCheck: true, confirmedFor: null, start: true }), [['start', { action: 'start' }]]);
  const running = watch({ state: 'running', query: 'label:typo' });
  assert.deepStrictEqual(plan({ watch: running, condition: running.condition, writeAccessCheck: true, confirmedFor: null, start: true }), []);
  // No query at all: there is nothing to start.
  assert.deepStrictEqual(plan({ watch: watch(), condition: watch().condition, writeAccessCheck: true, confirmedFor: null, start: true }), []);
});

test('clicking the confirm box (input, then change) ends with the tick made and a save that confirms', () => {
  const w = watch({ proposedQuery: 'label:typo', generation: 2 });
  // The dialog's handlers, as watch-dialog.js runs them: the page's box, the form's tick, and a draw that sets the box from the tick.
  const box = { checked: false };
  let ticked = null;
  const draw = () => { box.checked = plain(m.watchFormView({ watch: w, condition: w.condition, confirmedFor: ticked, vis: 'private', making: false })).confirmChecked; };
  const fire = (type, field, checked) => {
    const done = m.watchFormOnEvent(ticked, w, { type, field, checked });
    ticked = done.ticked;
    if (done.rerender) draw();
  };
  draw();
  // The person clicks: the browser sets the box, then `input`, then `change`, each reading the box as it is.
  box.checked = true;
  fire('input', 'confirm', box.checked);
  assert.strictEqual(box.checked, true, 'an input event of the box does not draw it back');
  fire('change', 'confirm', box.checked);
  assert.strictEqual(box.checked, true);
  assert.deepStrictEqual(plain(ticked), { generation: 2, query: 'label:typo' });
  const plan = plain(m.watchSavePlan({ watch: w, condition: w.condition, writeAccessCheck: true, confirmedFor: ticked, start: true }));
  assert.deepStrictEqual(plan, [['confirm', { action: 'confirm', query: 'label:typo', generation: 2, start: true }]]);
  // Unticking takes it off.
  box.checked = false;
  fire('input', 'confirm', false);
  fire('change', 'confirm', false);
  assert.strictEqual(ticked, null);
  assert.strictEqual(box.checked, false);
  // Typing in the condition draws on every input; the checkbox that nobody pressed stays as it was.
  assert.strictEqual(plain(m.watchFormOnEvent(null, w, { type: 'input', field: 'condition' })).rerender, true);
  assert.strictEqual(plain(m.watchFormOnEvent(null, w, { type: 'input', field: 'write', checked: true })).rerender, false);
  assert.strictEqual(plain(m.watchFormOnEvent(null, w, { type: 'change', field: 'repo' })).rerender, true);
});

test('a tick needs a proposal on screen', () => {
  assert.strictEqual(m.watchTickFrom(true, watch()), null);
  assert.strictEqual(m.watchTickFrom(false, watch({ proposedQuery: 'q' })), null);
  assert.deepStrictEqual(plain(m.watchTickFrom(true, watch({ proposedQuery: 'q', generation: 5 }))), { generation: 5, query: 'q' });
});

test('a saved watch that moved under the dialog is followed by its generation too, and a draft is kept', () => {
  const old = watch({ proposedQuery: 'q', generation: 2, condition: 'a', writeAccessCheck: true });
  assert.strictEqual(m.watchFollowChanged(old, { ...old }), false);
  assert.strictEqual(m.watchFollowChanged(old, { ...old, generation: 3 }), true);
  assert.strictEqual(m.watchFollowChanged(old, { ...old, proposedQuery: 'r' }), true);
  assert.strictEqual(m.watchFollowChanged(old, { ...old, condition: 'b' }), true);
  assert.strictEqual(m.watchFollowChanged(null, old), false);
  const next = { ...old, generation: 3, condition: 'b', writeAccessCheck: false };
  // Untouched fields take the new saved values.
  assert.deepStrictEqual(plain(m.watchDraftAfter(old, next, { condition: 'a', write: true })), { condition: 'b', write: false, cleanup: false, ready: false, startWorker: false });
  // A condition the person was editing is their draft, and so is a changed box.
  assert.deepStrictEqual(plain(m.watchDraftAfter(old, next, { condition: 'my own words', write: true })), { condition: 'my own words', write: false, cleanup: false, ready: false, startWorker: false });
  assert.deepStrictEqual(plain(m.watchDraftAfter(old, next, { condition: 'a', write: false })), { condition: 'b', write: false, cleanup: false, ready: false, startWorker: false });
  assert.deepStrictEqual(plain(m.watchDraftAfter(old, { ...next, writeAccessCheck: true }, { condition: 'a', write: false })), { condition: 'b', write: false, cleanup: false, ready: false, startWorker: false });
  // And the tick made for the old pair is gone once the generation moved.
  const tick = { generation: 2, query: 'q' };
  assert.strictEqual(m.watchConfirmOf({ ...old, generation: 3 }, tick), null);
});

test('the head shows the write access check in force: forced on for public and unknown, the saved choice for private', () => {
  const at = (visibility, writeAccessCheck) => plain(m.watchWriteCheckView({ writeAccessCheck, poll: visibility === null ? null : { visibility } }));
  assert.deepStrictEqual(at('private', false), { on: false, note: '' });
  assert.deepStrictEqual(at('private', true), { on: true, note: '' });
  assert.deepStrictEqual(at('public', false), { on: true, note: '（public のため固定）' });
  assert.deepStrictEqual(at('public', true), { on: true, note: '（public のため固定）' });
  // Not known (read failed, or not looked at yet): as strict as public, with a note of its own.
  assert.deepStrictEqual(at('unknown', false), { on: true, note: '（公開かどうか不明のため固定）' });
  assert.deepStrictEqual(at(null, false), { on: true, note: '（公開かどうか不明のため固定）' });
});

test('a repository two hubs can watch is told apart by the hub in the select and the list, and one only one hub has is not', () => {
  const items = [
    { repo: 'acme/tracker', hub: 'acme/android' },
    { repo: 'acme/tracker', hub: 'acme/ios' },
    { repo: 'acme/android', hub: 'acme/android' },
    // The same hub twice (a watched and an unwatched entry of one board) is not two hubs.
    { repo: 'acme/ios', hub: 'acme/ios' },
    { repo: 'acme/ios', hub: 'acme/ios' },
  ];
  const shared = m.watchSharedRepos(items);
  assert.deepStrictEqual([...shared], ['acme/tracker']);
  const label = (c) => m.watchRepoLabel(c, shared.has(c.repo));
  assert.strictEqual(label({ repo: 'acme/tracker', vis: 'private', hub: 'acme/android' }), 'acme/tracker（private） · acme/android');
  assert.strictEqual(label({ repo: 'acme/tracker', vis: 'public', hub: 'acme/ios' }), 'acme/tracker（public） · acme/ios');
  assert.strictEqual(label({ repo: 'acme/android', vis: 'private', hub: 'acme/android' }), 'acme/android（private）');
  assert.strictEqual(label({ repo: 'acme/ios', vis: '', hub: 'acme/ios' }), 'acme/ios（不明）');
  assert.strictEqual(m.watchRepoLabel({ repo: 'a/b', vis: null, hub: 'x/y' }, true), 'a/b（不明） · x/y');
  assert.strictEqual(m.watchSharedRepos(null).size, 0);
});

test('見張り is split by the owner of the hub\'s repository, not of the repository watched', () => {
  const rows = [
    { repo: 'shared/tracker', hubRepo: 'acme/android' },
    { repo: 'shared/tracker', hubRepo: 'other/web' },
    { repo: 'acme/widget', hubRepo: 'Acme/Widget' },
  ];
  // The issue repository lives in another organisation than the hub that watches it: the hub's is what counts.
  assert.deepStrictEqual(plain(m.watchRowsIn(rows, 'acme')).map(r => r.hubRepo), ['acme/android', 'Acme/Widget']);
  assert.deepStrictEqual(plain(m.watchRowsIn(rows, 'other')).map(r => r.hubRepo), ['other/web']);
  assert.deepStrictEqual(plain(m.watchRowsIn(rows, 'nobody')), []);
  // No organisation known yet: nothing is hidden.
  assert.strictEqual(m.watchRowsIn(rows, null).length, 3);
  assert.deepStrictEqual(plain(m.watchRowsIn(undefined, 'acme')), []);
  // The count and the shared-repository label are worked out inside the organisation: `shared/tracker` is one hub's there.
  const inAcme = m.watchRowsIn(rows, 'acme');
  assert.strictEqual(m.watchSharedRepos(inAcme.map(r => ({ repo: r.repo, hub: r.hubRepo }))).size, 0);
});

test('the errors and the dialog\'s choices follow the same organisation', () => {
  const nwo = { a: 'acme/android', o: 'other/web' };
  const errors = [{ slug: 'a', error: 'x' }, { slug: 'o', error: 'y' }, { slug: 'gone', error: 'z' }];
  assert.deepStrictEqual(plain(m.watchErrorsIn(errors, 'acme', s => nwo[s])).map(e => e.slug), ['a', 'gone']);
  assert.deepStrictEqual(plain(m.watchErrorsIn(errors, 'other', s => nwo[s])).map(e => e.slug), ['o', 'gone']);
  assert.strictEqual(m.watchErrorsIn(errors, null, s => nwo[s]).length, 3);
  const choices = [{ slug: 'a', repo: 'shared/tracker', hub: 'acme/android' }, { slug: 'o', repo: 'shared/tracker', hub: 'other/web' }];
  assert.deepStrictEqual(plain(m.watchChoicesIn(choices, 'acme')).map(c => c.slug), ['a']);
  assert.strictEqual(m.watchChoicesIn(choices, null).length, 2);
  // Within one organisation the same repository is no longer told apart by hub: there is one.
  assert.strictEqual(m.watchSharedRepos(m.watchChoicesIn(choices, 'acme')).size, 0);
  assert.strictEqual(m.watchSharedRepos(choices).size, 1);
});

test('selecting another organisation clears a watch of the old one and keeps one of the new', () => {
  const row = { repo: 'acme/widget', hubRepo: 'acme/widget' };
  assert.strictEqual(m.watchOutsideOrg(row, 'other'), true);
  assert.strictEqual(m.watchOutsideOrg(row, 'acme'), false);
  assert.strictEqual(m.watchOutsideOrg(null, 'other'), false);
  assert.strictEqual(m.watchOutsideOrg(row, null), false);
});

// ── the address ──────────────────────────────────────────────────────────────

const navSrc = read('nav.js');
function world(multiBoard = true) {
  const c = vm.createContext({ URLSearchParams, URL, TOKEN: 't', multiBoard, nav: { board: null, view: 'agent', list: 'task', task: null, pane: 'detail', watch: null }, location: {},
    pendingOwnRead: null, HUB_REF: 'hub:', SESS_REF: 'session:', PARENT_REF: 'parent:', WORK_GATE_REF: 'gate:' });
  vm.runInContext([
    read('nav-legacy.js'),
    cut(read('core.js'), /^const PR_REF = [^\n]*;\nconst isPrRef = [^\n]*;\nconst prIdOfRef = [^\n]*;\nconst PR_PANES = [^\n]*;/m),
    cut(read('core.js'), /^\/\* The ref of a task[^\n]*\nconst isTaskRef = [^\n]*;/m),
    cut(read('watch-model.js'), /^const watchRepoOf = [^\n]*\n/m),
    cut(read('watch-model.js'), /^const watchRefOf = [^\n]*\n/m),
    cut(navSrc, /^const PANES = [^\n]*;/m),
    cut(navSrc, /^const DEFAULT_MULTI_VIEW = [^\n]*;/m),
    cut(navSrc, /^function parseUrl\([^)]*\) \{[\s\S]*?\n\}/m),
    cut(navSrc, /^function urlOf\([^)]*\) \{[\s\S]*?\n\}/m),
    cut(navSrc, /^const sameNav = [^\n]*\n/m),
  ].join('\n'), c);
  const parse = url => {
    const u = new URL(url, 'http://adj.test');
    return JSON.parse(JSON.stringify(c.parseUrl({ pathname: u.pathname, search: u.search, hash: u.hash })));
  };
  return { parse, urlOf: n => c.urlOf(n), c };
}

test('the address of 見張り names the watch and its board, and round-trips', () => {
  const w = world();
  assert.deepStrictEqual(w.parse('/?token=t&view=watch'), { board: 'all', view: 'watch', list: 'task', task: null, pane: 'detail', watch: null });
  const at = w.parse('/b/acme-widget-1/?token=t&view=watch&watch=Acme/Widget');
  assert.deepStrictEqual(at, { board: 'acme-widget-1', view: 'watch', list: 'task', task: null, pane: 'detail', watch: 'acme/widget' });
  assert.strictEqual(w.urlOf(at), '/b/acme-widget-1/?view=watch&watch=acme/widget');
  assert.strictEqual(w.urlOf({ board: 'all', view: 'watch', list: 'task', task: null, pane: 'detail', watch: null }), '/?view=watch');
  assert.deepStrictEqual(w.parse(w.urlOf(at)), at);
  // The encoded form of the slash reads the same.
  assert.strictEqual(w.parse('/b/acme-widget-1/?token=t&view=watch&watch=acme%2Fwidget').watch, 'acme/widget');
});

test('a card of the watch\'s board keeps its task and pane in the address, and other views never carry a watch', () => {
  const w = world();
  const at = w.parse('/b/acme-widget-1/?token=t&view=watch&watch=acme/widget&task=adj-4&pane=term');
  assert.deepStrictEqual([at.view, at.watch, at.task, at.pane], ['watch', 'acme/widget', 'adj-4', 'term']);
  assert.strictEqual(w.urlOf(at), '/b/acme-widget-1/?view=watch&watch=acme/widget&task=adj-4&pane=term');
  assert.strictEqual('watch' in w.parse('/b/acme-widget-1/?token=t&watch=acme/widget'), false);
  assert.strictEqual('watch' in w.parse('/?token=t&view=work'), false);
  // 「すべて」 has no watch and no task: a watch is on its own board.
  const all = w.parse('/?token=t&view=watch&watch=acme/widget&task=adj-4');
  assert.deepStrictEqual([all.board, all.watch, all.task], ['all', null, null]);
});

test('a watch that is not a repository name, and a board served alone, do not make the address', () => {
  const w = world();
  for (const bad of ['..%2Fx', 'acme', 'a/b/c', '']) {
    const at = w.parse(`/b/acme-widget-1/?token=t&view=watch&watch=${bad}`);
    assert.deepStrictEqual([at.view, at.board, at.watch], ['watch', 'all', null], bad);
  }
  // A board served alone has no list of watches: the view is the board's.
  const alone = world(false).parse('/?token=t&view=watch&watch=acme/widget');
  assert.strictEqual(alone.view, 'agent');
  assert.strictEqual('watch' in alone, false);
});

test('two addresses are the same screen only if they name the same watch', () => {
  const w = world();
  const a = { board: 'b', view: 'watch', list: 'task', task: null, pane: 'detail', watch: 'a/x' };
  assert.strictEqual(vm.runInContext('sameNav', w.c)(a, { ...a }), true);
  assert.strictEqual(vm.runInContext('sameNav', w.c)(a, { ...a, watch: 'a/y' }), false);
  assert.strictEqual(vm.runInContext('sameNav', w.c)({ ...a, watch: undefined }, { ...a, watch: null }), true);
});

test('the confirmation of a removal names the repository and says what goes and what stays', () => {
  const lines = plain(m.watchRemoveLines({ repo: 'acme/widget', counts: { working: 2, pr: 1, done: 4 } }));
  assert.ok(lines[0].includes('acme/widget') && lines[0].includes('止め'));
  assert.ok(lines.some(l => l.includes('確認結果') && l.includes('見送りの理由')));
  assert.ok(lines.some(l => l.includes('消えません') && l.includes('3 件')));
  assert.ok(lines.some(l => l.includes('担当者のままになっているか、古い版の宣言コメントが残っていることがあります') && l.includes('拾いません')));
  // With nothing open, no count is claimed.
  const none = plain(m.watchRemoveLines({ repo: 'acme/widget', counts: {} }));
  assert.ok(!none.some(l => l.includes('0 件')));
  assert.strictEqual(m.watchOpenTasksOf({ counts: { working: 2, pr: 1 } }), 3);
  assert.strictEqual(m.watchOpenTasksOf({}), 0);
});

test('the toast after a removal says what was left, and the busy answer says whether the watch was stopped', () => {
  assert.strictEqual(m.watchRemovedText({ repo: 'a/b', openTasks: [], claimedNotStarted: [] }), '見張りを削除しました');
  const text = m.watchRemovedText({ repo: 'a/b', openTasks: [{ number: 1, taskId: 't' }], claimedNotStarted: [4, 9] });
  assert.ok(text.includes('1 件') && text.includes('（#1）') && text.includes('#4、#9') && text.includes('担当者のままになっているか、古い版の宣言コメントが残っていることがあります'));
  // A task whose issue number is not known is named by its id, and records that could not be read are counted.
  const odd = m.watchRemovedText({ repo: 'a/b', openTasks: [{ number: null, taskId: 'task-x' }], claimedNotStarted: [], unreadableRecords: 2 });
  assert.ok(odd.includes('task-x') && odd.includes('2 件') && !odd.includes('GitHub に残'));
  assert.ok(m.watchRemoveBusyText({ busy: true, stopped: true }).includes('止めました'));
  assert.ok(!m.watchRemoveBusyText({ busy: true, stopped: false }).includes('止めました'));
});

test('only an error about the chosen watch (or its whole hub) keeps a missing watch from being taken for removed', () => {
  const at = { slug: 'acme-widget', repo: 'acme/widget' };
  assert.strictEqual(m.watchErrorHides([], at), false);
  assert.strictEqual(m.watchErrorHides(null, at), false);
  // A sibling watch with a broken record says nothing of this one.
  assert.strictEqual(m.watchErrorHides([{ slug: 'acme-widget', repo: 'acme/other', error: 'x' }], at), false);
  assert.strictEqual(m.watchErrorHides([{ slug: 'other-hub', repo: 'acme/widget', error: 'x' }], at), false);
  assert.strictEqual(m.watchErrorHides([{ slug: 'acme-widget', repo: 'acme/widget', error: 'x' }], at), true);
  assert.strictEqual(m.watchErrorHides([{ slug: 'acme-widget', error: 'the hub cannot be listed' }], at), true);
  assert.strictEqual(m.watchErrorHides([{ slug: 'acme-widget', repo: 'acme/', error: 'the owner cannot be read' }], at), true);
  assert.strictEqual(m.watchErrorHides([{ slug: 'acme-widget', repo: 'zed/', error: 'x' }], at), false);
  assert.strictEqual(m.watchErrorHides([{ slug: 'acme-widget' }], null), false);
});

test('cleanup is opt-in and saved before a confirmed watch starts', () => {
  const w = watch({ proposedQuery: 'q' });
  const plan = args => plain(m.watchSavePlan({ condition: w.condition, cleanupAfterDraft: true, ...args }));
  assert.equal(plan({ watch: null })[0][1].cleanupAfterDraft, true);
  assert.deepStrictEqual(plan({ watch: w, start: true, confirmedFor: { generation: w.generation, query: 'q' } }), [
    ['confirm', { action: 'confirm', query: 'q', generation: w.generation, start: false }],
    ['edit', { action: 'edit', cleanupAfterDraft: true }],
    ['start', { action: 'start' }],
  ]);
  const on = { ...w, cleanupAfterDraft: true };
  assert.deepStrictEqual(plan({ watch: on, cleanupAfterDraft: false }), [['edit', { action: 'edit', cleanupAfterDraft: false }]]);
  assert.equal(m.watchFollowChanged(w, on), true);
  assert.equal(m.watchDraftAfter(w, on, { cleanup: false }).cleanup, true);
  assert.equal(m.watchDraftAfter(w, w, { cleanup: true }).cleanup, true);
});

test('ready when done is opt-in and a setting of its own beside the cleanup', () => {
  const w = watch({ query: 'q', state: 'stopped' });
  const plan = args => plain(m.watchSavePlan({ condition: w.condition, readyWhenDone: true, cleanupAfterDraft: false, ...args }));
  assert.equal(plan({ watch: null })[0][1].readyWhenDone, true);
  assert.ok(!('readyWhenDone' in plan({ watch: null, role: 'prs' })[0][1]));
  assert.deepStrictEqual(plan({ watch: w, start: true }), [['edit', { action: 'edit', readyWhenDone: true }], ['start', { action: 'start' }]]);
  assert.deepStrictEqual(plan({ watch: w, cleanupAfterDraft: true }), [['edit', { action: 'edit', cleanupAfterDraft: true, readyWhenDone: true }]]);
  const on = { ...w, readyWhenDone: true };
  assert.deepStrictEqual(plan({ watch: on }), []);
  assert.deepStrictEqual(plan({ watch: on, readyWhenDone: undefined }), []);
  assert.deepStrictEqual(plan({ watch: on, readyWhenDone: false }), [['edit', { action: 'edit', readyWhenDone: false }]]);
  assert.equal(m.watchFollowChanged(w, on), true);
  assert.equal(m.watchDraftAfter(w, on, { ready: false }).ready, true);
  assert.equal(m.watchDraftAfter(w, w, { ready: true }).ready, true);
});

test('the two watches of a repository have keys, paths and bodies of their own, and one for issues keeps what it had', () => {
  const issues = { repo: 'acme/widget' };
  const prs = { repo: 'acme/widget', role: 'prs' };
  assert.strictEqual(m.watchKeyOf(issues), 'acme/widget');
  assert.strictEqual(m.watchKeyOf(prs), 'acme/widget@prs');
  assert.strictEqual(m.watchPathOf('acme/widget'), '/api/watches/acme/widget');
  assert.strictEqual(m.watchPathOf('acme/widget@prs'), '/api/watches/acme/widget?role=prs');
  assert.deepStrictEqual(plain(m.watchBodyOf('acme/widget', { action: 'stop' })), { action: 'stop' });
  assert.deepStrictEqual(plain(m.watchBodyOf('acme/widget@prs', { action: 'stop' })), { action: 'stop', role: 'prs' });
  assert.strictEqual(m.watchRefOf('Acme/Widget@prs'), 'acme/widget@prs');
  for (const bad of ['acme/widget@issues', 'acme/widget@prs@prs', 'acme/..@prs', '@prs']) assert.strictEqual(m.watchRefOf(bad), null, bad);
  // An error about one of them says nothing of the other.
  const at = { slug: 'b1', repo: 'acme/widget@prs' };
  assert.ok(!m.watchErrorHides([{ slug: 'b1', repo: 'acme/widget', role: 'issues' }], at));
  assert.ok(m.watchErrorHides([{ slug: 'b1', repo: 'acme/widget', role: 'prs' }], at));
});

test('a watch of pull requests forces no write access check, asks for no cleanup, and is saved with its role', () => {
  const v = m.watchFormView({ watch: null, condition: 'x', confirmedFor: null, vis: 'public', making: false, role: 'prs' });
  assert.ok(!v.writeForced && v.writeNote.includes('印を付けて'));
  assert.deepStrictEqual(plain(m.watchSavePlan({ watch: null, repo: 'acme/widget', role: 'prs', condition: ' open ', writeAccessCheck: false })),
    [['add', { repo: 'acme/widget', role: 'prs', condition: 'open', startWorker: false, writeAccessCheck: false }]]);
  assert.deepStrictEqual(plain(m.watchWriteCheckView({ role: 'prs', writeAccessCheck: false, poll: { visibility: 'public' } })), { on: false, note: '' });
  assert.ok(m.WATCH_PR_CONDITION.length > 0);
});

test('the stages of a watch of pull requests are what was received, what waits and what was left, and no task', () => {
  const scope = m.watchScopeOf({ role: 'prs', items: { received: [{ number: 1 }], waiting: [{ number: 2 }], skipped: [{ number: 3 }] } }, m.AGENT_COLUMNS);
  assert.deepStrictEqual(Array.from(scope.defs, d => d.id), ['received', 'judge', 'skip']);
  assert.strictEqual(scope.taskIds.size, 0);
  assert.deepStrictEqual(['received', 'judge', 'skip'].map(id => scope.extras[id][0].number), [1, 2, 3]);
  assert.strictEqual(m.watchCountsLine({ received: 2, waiting: 1, skipped: 3 }, 'prs'), '受け取り 2 · 判定待ち 1 · 見送り 3');
  assert.ok(m.watchRemoveLines({ repo: 'acme/widget', role: 'prs' }).some(l => l.includes('「レビュー」に残ります')));
});

test('whether a worker is started is saved for a watch of pull requests, and is sent only when it changed', () => {
  const w = { repo: 'acme/widget', role: 'prs', condition: 'open', query: 'q', state: 'running', generation: 1, writeAccessCheck: false };
  const plan = args => plain(m.watchSavePlan({ condition: 'open', role: 'prs', writeAccessCheck: false, ...args }));
  assert.strictEqual(plan({ watch: null, repo: 'acme/widget', startWorker: true })[0][1].startWorker, true);
  assert.deepStrictEqual(plan({ watch: w, startWorker: true }), [['edit', { action: 'edit', startWorker: true }]]);
  // A watch from before the choice only shows, and saving it as it is changes nothing.
  assert.deepStrictEqual(plan({ watch: w, startWorker: false }), []);
  assert.deepStrictEqual(plan({ watch: { ...w, startWorker: true }, startWorker: true }), []);
  assert.ok(!('startWorker' in plain(m.watchSavePlan({ watch: null, repo: 'acme/widget', condition: 'x' }))[0][1]));
  assert.ok(m.watchFollowChanged(w, { ...w, startWorker: true }));
  assert.strictEqual(m.watchDraftAfter(w, { ...w, startWorker: true }, { condition: 'open', startWorker: false }).startWorker, true);
  assert.deepStrictEqual(Array.from(m.WATCH_RECEIVE, r => r[0]), [false, true]);
  assert.ok(m.watchRemoveLines({ ...w, startWorker: true }).some(l => l.includes('worker と worktree も残ります')));
});
