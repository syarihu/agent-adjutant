/* ── 見張りを追加・編集: one layer of the dialog stack (dialog-stack.js), as 依頼する is (request-dialog.js) ──────────────────────
   The person picks a repository and writes the condition in their own words; the hub makes a GitHub search query from it, and the
   person confirms the query as it is shown before the watch can start. What each control says is watch-model.js's
   (`watchFormView`), and the calls a save makes are its `watchSavePlan`. Loaded after watch.js. */

/* The form in hand: the board the watch lives on, the watch as saved (null while adding), whether the hub was asked and has not
   answered, and the timer that looks for its answer. `role` is what the watch is for, chosen while adding. */
const watchForm = { slug: null, watch: null, role: 'issues', making: false, timer: null, busy: false, choices: null, ticked: null };

const watchLayer = () => dialogStack.layerEl('watch');
const watchField = (layer, name) => layer.querySelector(`[data-wf="${name}"]`);

/* The repositories a watch of `role` can be added for, as { slug, repo, vis }, from /api/watches/repos: the ones with none yet. */
function watchRepoChoices(doc, role) {
  const out = [];
  for (const board of doc?.boards || []) {
    for (const r of board.repos || []) if (role === 'prs' ? r.prs && !r.prsWatched : !r.watched) out.push({ slug: board.slug, repo: r.repo, hub: board.nwo, vis: watchVisWord(r.visibility) });
  }
  return out;
}

const watchVisLabel = vis => vis || '不明';

function watchRepoOptionsHtml(choices, chosen, shared) {
  return choices.map(c => `<option value="${esc(c.slug)}|${esc(c.repo)}"${`${c.slug}|${c.repo}` === chosen ? ' selected' : ''}>${esc(watchRepoLabel(c, shared.has(c.repo)))}</option>`).join('');
}

function watchDialogBody(w) {
  const words = WATCH_FORM_WORDS[watchForm.role];
  const role = ([key, r]) => `<label class="wf-check"><input type="radio" name="wf-role" data-wf="role" value="${key}"${key === watchForm.role ? ' checked' : ''}><span>${r.label}<span class="wf-note">${r.hint}</span></span></label>`;
  // What a saved watch is for does not change: the other kind is another watch.
  const roles = w ? `<div class="wf-field"><span>役割</span><div>${WATCH_ROLES[watchForm.role].label}</div></div>`
    : `<fieldset class="wf-field wf-roles"><legend>役割</legend>${Object.entries(WATCH_ROLES).map(role).join('')}</fieldset>`;
  return `<div class="wf-form">
    ${roles}
    <label class="wf-field"><span>リポジトリ</span><select data-wf="repo" disabled><option>読み込んでいます…</option></select>
      <span class="wf-note">${w ? '保存したあとは変えられない' : 'この hub が見張れるリポジトリから選ぶ。保存したあとは変えられない'}</span></label>
    <label class="wf-field"><span data-wf="condition-label">${words.condition}</span><textarea data-wf="condition" placeholder="${esc(words.placeholder)}">${esc(w?.condition || '')}</textarea>
      <span class="wf-note">自然な言葉で書く。hub が GitHub の検索条件に直す</span><span class="wf-note" data-wf="condition-note"></span></label>
    <div class="wf-field"><span>hub が作った検索条件</span>
      <div class="wf-query" data-wf="query"></div>
      <label class="wf-check"><input type="checkbox" data-wf="confirm" disabled><span>この検索条件で確認した</span></label>
    </div>
    <div class="wf-field"><span>書き込み権限チェック</span>
      <label class="wf-check"><input type="checkbox" data-wf="write"><span data-wf="write-label">${words.write}</span></label>
      <span class="wf-note" data-wf="write-note"></span>
    </div>
    <fieldset class="wf-field wf-roles" data-wf="receive-field"${watchForm.role === 'prs' ? '' : ' hidden'}><legend>受け取ったあと</legend>
      ${WATCH_RECEIVE.map(([value, label, hint]) => `<label class="wf-check"><input type="radio" name="wf-receive" data-wf="receive" value="${value}"${value === !!w?.startWorker ? ' checked' : ''}><span>${label}<span class="wf-note">${hint}</span></span></label>`).join('')}
      <span class="wf-note">${WATCH_RECEIVE_NOTE}</span>
    </fieldset>
    <div class="wf-field" data-wf="cleanup-field"${watchForm.role === 'prs' ? ' hidden' : ''}><span>ドラフト PR 作成後</span>
      <label class="wf-check"><input type="checkbox" data-wf="ready"><span>作業が終わったらドラフトを外す（ready for review）</span></label>
      <span class="wf-note">セルフレビュー・検証・CI・bot レビューがそろったときだけ。そろわなければドラフトのまま</span>
      <label class="wf-check"><input type="checkbox" data-wf="cleanup"><span>安全確認後に worktree を自動で片付ける</span></label>
      <span class="wf-note">作業タブを閉じ、PR は残す</span>
      <span class="wf-note">どちらもこれから拾うタスクに適用。マージは人が行う</span>
    </div>
    <p class="wf-error" role="alert" data-wf="error"></p>
  </div>`;
}

const watchDialogFoot = () => `<div class="wf-foot">
  <button type="button" class="btn-m3-text danger" data-wf-act="stop" hidden><span class="material-symbols-outlined" aria-hidden="true">stop</span><span>停止</span></button>
  <span class="grow"></span>
  <button type="button" class="btn-m3-text" data-wf-act="cancel">キャンセル</button>
  <button type="button" class="btn-m3-tonal" data-wf-act="save">保存</button>
  <button type="button" class="btn-m3-primary" data-wf-act="start" title="検索条件を確認すると押せる"><span class="material-symbols-outlined" aria-hidden="true">play_arrow</span><span>開始</span></button>
</div>`;

/* 「受け取ったあと」: whether a worker is started, and the same set from what was saved. */
const watchReceiveOf = layer => layer.querySelector('[data-wf="receive"]:checked')?.value === 'true';
const watchReceiveSet = (layer, on) => { for (const r of layer.querySelectorAll('[data-wf="receive"]')) r.checked = r.value === String(!!on); };

/* The watch the form is about, as its board and its key (`repo`, as the page names a watch): the saved one's, else what the select and the
   role say. */
function watchFormRepo(layer) {
  if (watchForm.watch) return { slug: watchForm.slug, repo: watchKeyOf(watchForm.watch) };
  const [slug, repo] = String(watchField(layer, 'repo').value || '').split('|');
  return slug && repo ? { slug, repo: watchKey(repo, watchForm.role) } : null;
}

/* The repository's visibility as far as the page knows: the watch's own poll first, else what /api/watches/repos says; null while neither
   has answered (the write access choice is left as it was saved until then), '' when it could not be read. */
const watchVisOfRepo = (layer, at) => {
  if (!at) return null;
  const row = watchRowOf(at.slug, at.repo);
  const own = row ? watchVisOf(row) : '';
  if (own) return own;
  if (watchForm.choices === null) return null;
  return watchForm.choices.find(c => c.slug === at.slug && c.repo === watchRepoOf(at.repo))?.vis || '';
};

/* What the controls say now: the query box, the two checkboxes and the buttons, from what is typed and what the hub has made. */
function watchFormRender() {
  const layer = watchLayer();
  if (!layer) return;
  const at = watchFormRepo(layer);
  const w = watchForm.watch;
  const confirmBox = watchField(layer, 'confirm');
  // The tick is for the proposal and the generation that were on screen when it was made: it goes when either has changed.
  if (watchForm.ticked && !watchConfirmOf(w, watchForm.ticked)) watchForm.ticked = null;
  const v = watchFormView({
    watch: w, condition: watchField(layer, 'condition').value, confirmedFor: watchForm.ticked,
    vis: watchVisOfRepo(layer, at), making: watchForm.making, role: watchForm.role,
  });
  const box = watchField(layer, 'query');
  const words = WATCH_FORM_WORDS[watchForm.role];
  const note = `<div class="tp-muted">${words.judged}</div>`;
  box.innerHTML = v.query === 'empty' ? `<div class="wf-making">${words.condition}を書くと、hub がここに検索条件を作ります</div>`
    : v.query === 'unsaved' ? `<div class="wf-making">${w ? '条件を変えたので、保存すると hub が検索条件を作り直します。作り直すまで見張りは止まります' : '保存すると、hub が検索条件を作ります'}</div>`
      : v.query === 'making' ? '<div class="wf-making"><span class="wf-dots"><i></i><i></i><i></i></span><span>hub が作成中…</span></div>'
        : `<div class="eg-cmd"><code class="eg-code">${esc(v.queryShown)}</code></div>${v.query === 'proposal' ? note : '<div class="tp-muted">確認済みの検索条件です。</div>'}`;
  confirmBox.disabled = !v.canConfirm;
  confirmBox.checked = v.confirmChecked;
  const write = watchField(layer, 'write');
  if (v.writeForced) { write.checked = true; write.disabled = true; } else write.disabled = false;
  watchField(layer, 'write-note').textContent = v.writeNote;
  watchField(layer, 'condition-note').textContent = v.conditionNote;
  for (const r of layer.querySelectorAll('[data-wf="role"]')) r.disabled = watchForm.busy || !!w;
  const running = w?.state === 'running';
  const set = (name, fn) => { const b = layer.querySelector(`[data-wf-act="${name}"]`); if (b) fn(b); };
  set('stop', b => { b.hidden = !running; });
  set('save', b => { b.disabled = v.saveDisabled || watchForm.busy; });
  set('start', b => { b.hidden = running; b.disabled = v.startDisabled || watchForm.busy; });
}

/* Open the dialog for `w` (a watch as the page has it) or, with none, to add one. */
async function openWatchDialog(w) {
  if (!multiBoard || dialogStack.has('watch')) return;
  const at = w ? { slug: w.slug, repo: watchKeyOf(w) } : null;
  watchForm.role = watchIsPrs(w) ? 'prs' : 'issues';
  watchForm.slug = at?.slug || null;
  watchForm.watch = w ? { ...w } : null;
  watchForm.making = false;
  watchForm.busy = false;
  watchForm.choices = null;
  watchForm.addable = null;
  watchForm.writeTouched = false;
  watchForm.ticked = null;
  dialogStack.push({
    key: 'watch', title: w ? '見張りを編集' : '見張りを追加', body: watchDialogBody(w), foot: watchDialogFoot(), opener: document.activeElement,
    onClose: () => { clearTimeout(watchForm.timer); watchForm.timer = null; watchForm.watch = null; },
  });
  const layer = watchLayer();
  const write = watchField(layer, 'write');
  watchField(layer, 'cleanup').checked = !!w?.cleanupAfterDraft;
  watchField(layer, 'ready').checked = !!w?.readyWhenDone;
  write.checked = w ? !!w.writeAccessCheck : true;
  watchFormRender();
  // The repositories the hubs may watch, with their visibility: asked of `gh` by the server, so the dialog does not wait on it.
  const sel = watchField(layer, 'repo');
  try {
    const doc = await boardApi('', '/api/watches/repos');
    if (watchLayer() !== layer) return;
    // Only the boards of the organisation selected, as the other views narrow what they list; so is the label that tells one hub's repository from another's.
    const org = currentOrg();
    watchForm.choices = watchChoicesIn((doc.boards || []).flatMap(b => (b.repos || []).map(r => ({ slug: b.slug, repo: r.repo, hub: b.nwo, vis: watchVisWord(r.visibility) }))), org);
    watchForm.addable = Object.fromEntries(Object.keys(WATCH_ROLES).map(role => [role, watchChoicesIn(watchRepoChoices(doc, role), org)]));
    watchForm.reposError = (doc.errors || []).map(e => `${e.slug}: ${e.error}`).join(' / ');
    const shared = watchSharedRepos(watchForm.choices);
    if (w) {
      sel.innerHTML = `<option>${esc(watchRepoLabel({ repo: w.repo, vis: watchVisOfRepo(layer, at), hub: w.hubRepo }, shared.has(w.repo)))}</option>`;
    } else watchFormRepos(layer);
  } catch (e) {
    if (watchLayer() === layer) watchField(layer, 'error').textContent = `リポジトリの一覧を取得できませんでした: ${e.message}`;
  }
  watchFormRender();
  watchField(layer, 'condition').focus();
  if (w && !w.query && !w.proposedQuery) watchFormAwait();
}

/* The repositories to choose from while adding, for the role chosen: the one that was chosen stays when it can be. */
function watchFormRepos(layer) {
  if (!watchForm.addable) return;
  const choices = watchForm.addable[watchForm.role];
  const sel = watchField(layer, 'repo');
  const was = sel.value;
  sel.disabled = !choices.length;
  if (!choices.length) {
    sel.innerHTML = '<option value="">見張れるリポジトリがありません</option>';
    watchField(layer, 'error').textContent = watchForm.reposError || `「${WATCH_ROLES[watchForm.role].label}」見張りは、すべてのリポジトリにあります`;
    return;
  }
  const here = choices.find(c => `${c.slug}|${c.repo}` === was) || choices.find(c => c.slug === nav.board) || choices[0];
  sel.innerHTML = watchRepoOptionsHtml(choices, `${here.slug}|${here.repo}`, watchSharedRepos(watchForm.choices));
  watchField(layer, 'error').textContent = '';
}

/* Another role was chosen while adding: its words, its repositories, and its condition to start from unless the person wrote one. */
function watchFormRole(layer, role) {
  // Not while the save is out: it was sent with the role the form had then.
  if (watchForm.busy || watchForm.watch || !Object.hasOwn(WATCH_ROLES, role) || role === watchForm.role) return;
  watchForm.role = role;
  const words = WATCH_FORM_WORDS[role];
  const condition = watchField(layer, 'condition');
  const untouched = ['', WATCH_PR_CONDITION].includes(condition.value.trim());
  if (untouched) condition.value = role === 'prs' ? WATCH_PR_CONDITION : '';
  // On for a watch that starts work, off for one that only shows: unless the person has said.
  if (!watchForm.writeTouched) watchField(layer, 'write').checked = role !== 'prs';
  condition.placeholder = words.placeholder;
  watchField(layer, 'condition-label').textContent = words.condition;
  watchField(layer, 'write-label').textContent = words.write;
  watchField(layer, 'cleanup-field').hidden = role === 'prs';
  watchField(layer, 'receive-field').hidden = role !== 'prs';
  watchFormRepos(layer);
}

/* The hub was asked for a query and has not made it: look every two seconds until it has, and as long as the dialog is open. */
function watchFormAwait() {
  watchForm.making = true;
  clearTimeout(watchForm.timer);
  const layer = watchLayer();
  if (!layer || !watchForm.watch) return;
  const { slug } = watchForm;
  const repo = watchKeyOf(watchForm.watch);
  watchForm.timer = setTimeout(async () => {
    if (watchLayer() !== layer || !watchForm.watch) return;
    try {
      const d = await boardApi(`/b/${slug}`, watchPathOf(repo));
      if (watchLayer() !== layer) return;
      watchApplySaved(layer, d);
      if (d.proposedQuery || d.query) watchForm.making = false;
      watchFormRender();
    } catch { /* the next look tries again */ }
    if (watchLayer() === layer && watchForm.making) watchFormAwait();
  }, 2000);
}

/* The list or the watch's document brought news while the dialog is open: what the dialog does not hold itself is taken over. A field the
   person has changed stays as their draft; the tick goes when the proposal or the generation it was made for has changed (the render). */
function watchDialogFollow() {
  if (!dialogStack.has('watch') || !watchForm.watch || watchForm.busy) return;
  const row = watchRowOf(watchForm.slug, watchKeyOf(watchForm.watch));
  const layer = watchLayer();
  if (!row || !layer || !watchFollowChanged(watchForm.watch, row)) return;
  watchApplySaved(layer, row);
  if (row.proposedQuery || row.query) watchForm.making = false;
  watchFormRender();
}

function watchApplySaved(layer, row) {
  const draft = watchDraftAfter(watchForm.watch, row, { condition: watchField(layer, 'condition').value, write: watchField(layer, 'write').checked, cleanup: watchField(layer, 'cleanup').checked, ready: watchField(layer, 'ready').checked, startWorker: watchReceiveOf(layer) });
  watchField(layer, 'condition').value = draft.condition;
  watchField(layer, 'write').checked = draft.write;
  watchField(layer, 'cleanup').checked = draft.cleanup;
  watchField(layer, 'ready').checked = draft.ready;
  watchReceiveSet(layer, draft.startWorker);
  watchForm.watch = { ...watchForm.watch, ...row };
}

/* Saved or started: the calls of the plan one after the other, the first that fails stops the rest and is said in the dialog. */
async function watchFormCommit(start) {
  const layer = watchLayer();
  if (!layer || watchForm.busy) return;
  const err = watchField(layer, 'error');
  const at = watchFormRepo(layer);
  if (!at) { err.textContent = '見張るリポジトリを選んでください'; return; }
  const condition = watchField(layer, 'condition').value;
  if (!condition.trim()) { err.textContent = `${WATCH_FORM_WORDS[watchForm.role].condition}を書いてください`; return; }
  const existing = watchForm.watch;
  const calls = watchSavePlan({
    watch: existing, repo: watchRepoOf(at.repo), role: watchForm.role, condition,
    // A box that is forced on (public, or not known) is not the person's choice: the saved preference is not sent, so a save that changed nothing changes nothing.
    cleanupAfterDraft: watchForm.role === 'prs' ? undefined : watchField(layer, 'cleanup').checked,
    readyWhenDone: watchForm.role === 'prs' ? undefined : watchField(layer, 'ready').checked,
    startWorker: watchForm.role === 'prs' ? watchReceiveOf(layer) : undefined,
    writeAccessCheck: existing && watchField(layer, 'write').disabled ? undefined : watchField(layer, 'write').checked,
    confirmedFor: watchForm.ticked, start,
  });
  err.textContent = '';
  watchForm.busy = true;
  watchFormRender();
  const base = `/b/${at.slug}`;
  // The dialog can be closed (and another opened) while a call is out: what is done to the form afterwards is only for this layer.
  const same = () => watchLayer() === layer;
  let last = null, failed = false, askedAgain = false;
  for (const [verb, body] of calls) {
    const line = `adj watch ${verb === 'add' ? 'add' : body.action} ${watchCliOf(at.repo)}`;
    try {
      last = verb === 'add' ? await boardApi(base, '/api/watches', { method: 'POST', body: JSON.stringify(body) })
        : await boardApi(base, watchPathOf(at.repo), { method: 'POST', body: JSON.stringify(watchBodyOf(at.repo, body)) });
      note(line, false, verb === 'add' ? '見張りを追加しました。hub が検索条件を作ります' : verb === 'edit' ? '保存しました' : verb === 'confirm' ? (body.start ? '確認して、見張りを始めました' : '検索条件を確認しました') : '見張りを始めました');
      if (verb === 'add' || (verb === 'edit' && body.condition != null)) askedAgain = true;
      if (last?.askError && same()) err.textContent = `hub に検索条件の作成を頼めませんでした: ${last.askError}`;
    } catch (e) {
      note(`${line} → ${e.message}`, true);
      if (same()) err.textContent = e.why ? `${e.message}（${e.why}）` : e.message;
      failed = true;
      break;
    }
  }
  if (!same()) { await watchPoll(true); return; }
  if (last?.watch) { watchForm.watch = { ...(existing || {}), ...last.watch, state: watchStateOf(last.watch), slug: at.slug }; watchForm.slug = at.slug; }
  if (!existing && last?.watch) {
    watchField(layer, 'repo').disabled = true;
    layer.querySelector('.qd-title').textContent = '見張りを編集';
    watchSelect(at.slug, watchKeyOf(last.watch));
  }
  await watchPoll(true);
  if (!same()) return;
  // The form is free again only now: until the refresh is in, a second press would act on what is not shown yet.
  watchForm.busy = false;
  // A condition just saved has no query until the hub makes one: the dialog stays and says so, instead of closing on a watch that waits.
  if (!failed && askedAgain) { watchForm.making = true; watchFormRender(); watchFormAwait(); return; }
  if (!failed && !last?.askError) { dialogStack.closeAll(); return; }
  // The refresh above came in while the form was busy, so the dialog did not follow it: it does now.
  watchDialogFollow();
  watchFormRender();
}

/* 停止 in the dialog. */
async function watchFormStop() {
  const layer = watchLayer();
  const w = watchForm.watch;
  if (!layer || !w || watchForm.busy) return;
  const same = () => watchLayer() === layer;
  watchForm.busy = true;
  watchFormRender();
  try {
    await boardApi(`/b/${watchForm.slug}`, watchPathOf(watchKeyOf(w)), { method: 'POST', body: JSON.stringify(watchBodyOf(watchKeyOf(w), { action: 'stop' })) });
    note(`adj watch stop ${watchCliOf(watchKeyOf(w))}`, false, '見張りを止めました');
    await watchPoll(true);
    if (!same()) return;
    watchForm.busy = false;
    dialogStack.closeAll();
  } catch (e) {
    note(`adj watch stop ${watchCliOf(watchKeyOf(w))} → ${e.message}`, true);
    if (!same()) return;
    watchForm.busy = false;
    watchField(layer, 'error').textContent = e.message;
    watchFormRender();
  }
}

const watchDialogEl = e => (dialogStack.has('watch') ? e.target.closest('[data-qd-key="watch"]') : null);
document.getElementById('question-dialog').addEventListener('click', e => {
  if (!watchDialogEl(e)) return;
  const b = e.target.closest('[data-wf-act]');
  if (!b || b.disabled) return;
  const act = b.dataset.wfAct;
  if (act === 'cancel') dialogStack.closeAll();
  else if (act === 'save') watchFormCommit(false);
  else if (act === 'start') watchFormCommit(true);
  else if (act === 'stop') watchFormStop();
});
/* `input` and `change` both come here: the pure `watchFormOnEvent` says what each does. */
const watchDialogEvent = e => {
  if (!watchDialogEl(e)) return;
  if (e.type === 'change' && e.target.dataset?.wf === 'write') watchForm.writeTouched = true;
  if (e.type === 'change' && e.target.dataset?.wf === 'role') watchFormRole(watchLayer(), e.target.value);
  const done = watchFormOnEvent(watchForm.ticked, watchForm.watch, { type: e.type, field: e.target.dataset?.wf, checked: !!e.target.checked });
  watchForm.ticked = done.ticked;
  if (done.rerender) watchFormRender();
};
document.getElementById('question-dialog').addEventListener('input', watchDialogEvent);
document.getElementById('question-dialog').addEventListener('change', watchDialogEvent);

/* ── 削除: asked in the page (watch-remove-dialog), as closing a worker's tab is (actions.js `openCloseDialog`). Only 「削除する」
   removes: cancel, Escape and the header's close button do nothing. The watch is named when the dialog opens and that is what is
   sent, so a screen that moves on meanwhile cannot send another watch's removal. ── */
const watchRemove = { slug: null, repo: null, nonce: null, busy: false };
const watchRemoveEl = id => document.getElementById(id);
const watchRemoveError = text => {
  const el = watchRemoveEl('watch-remove-error');
  el.textContent = text;
  el.hidden = !text;
};

function openWatchRemoveDialog(w) {
  if (!multiBoard || watchRemove.busy) return;
  watchRemove.slug = w.slug;
  watchRemove.repo = watchKeyOf(w);
  // Which watch the person was shown: one removed and added again meanwhile has another, and is not removed by this dialog.
  watchRemove.nonce = w.nonce || null;
  watchRemoveEl('watch-remove-lines').innerHTML = watchRemoveLines(w).map(line => `<p>${esc(line)}</p>`).join('');
  watchRemoveError('');
  watchRemoveEl('watch-remove-submit').disabled = false;
  const dialog = watchRemoveEl('watch-remove-dialog');
  if (!dialog.open) dialog.showModal();
}

/* The selection goes with the watch: the address and what the page remembers of it. */
function watchForget(slug, repo, nonce) {
  // A watch added again in the meantime (another nonce) is not the one that was removed: its selection stays.
  // Compared with the watch the page shows (the detail, which is read after the list), else the list's row.
  const shown = watchSelected();
  const now = shown && shown.slug === slug && watchKeyOf(shown) === repo ? shown : watchRowOf(slug, repo);
  if (nonce && now?.nonce && now.nonce !== nonce) return;
  if (watchUi.last && watchUi.last.slug === slug && watchUi.last.repo === repo) watchUi.last = null;
  watchItemClose();
  if (watchOn() && nav.board === slug && nav.watch === repo) {
    watchUi.detail = null;
    watchUi.detailJson = '';
    go({ board: 'all', view: 'watch', watch: null, task: null, pane: 'detail' });
  }
}

async function watchRemoveCommit() {
  if (watchRemove.busy || !watchRemove.repo) return;
  const { slug, repo, nonce } = watchRemove;
  const line = `adj watch remove ${watchCliOf(repo)}`;
  const submit = watchRemoveEl('watch-remove-submit');
  watchRemove.busy = true;
  submit.disabled = true;
  watchRemoveError('');
  try {
    const answer = await boardApi(`/b/${slug}`, watchPathOf(repo), { method: 'POST', body: JSON.stringify(watchBodyOf(repo, { action: 'remove', ...(nonce ? { nonce } : {}) })) });
    if (answer?.busy) {
      // Nothing was deleted: the dialog stays, says so, and the page shows the watch stopped if it was.
      watchRemoveError(watchRemoveBusyText(answer));
      note(`${line} → ${watchRemoveBusyText(answer)}`, true);
    } else {
      note(line, false, watchRemovedText(answer?.removed));
      const dialog = watchRemoveEl('watch-remove-dialog');
      if (dialog.open) dialog.close();
      watchForget(slug, repo, nonce);
    }
  } catch (e) {
    watchRemoveError(e.why ? `${e.message}（${e.why}）` : e.message);
    note(`${line} → ${e.message}`, true);
  } finally {
    watchRemove.busy = false;
    submit.disabled = false;
  }
  await watchPoll(true);
}

watchRemoveEl('watch-remove-submit').addEventListener('click', watchRemoveCommit);
// Escape does not close the dialog while the removal is out: the answer has to be seen.
watchRemoveEl('watch-remove-dialog').addEventListener('cancel', e => { if (watchRemove.busy) e.preventDefault(); });
for (const b of document.querySelectorAll('[data-dialog-close="watch-remove-dialog"]')) {
  b.addEventListener('click', e => { if (watchRemove.busy) e.stopImmediatePropagation(); }, true);
}
