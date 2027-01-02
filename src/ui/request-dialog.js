/* ── 依頼する: asking a repository's hub for a task, as one layer of the dialog stack ─────────────────────────
   The person says where (a repository of the organisation, and which of its hubs) and what; the request goes the way the new-task
   form sent it (`POST /api/tasks` on the hub's board, needing reading), so the hub reads it and asks before it starts anything. In a
   page with more than one board this is the one place to ask; a board served alone keeps its own form. Loaded after dialog-stack.js. */

/* The hubs a request to `repo` (nwo, case ignored) can go to, as { slug, label }: the repository's own first, then the parent tasks'
   by key. Only boards that are not finished take one. */
function requestHubOptions(boardList, repo) {
  const mine = (boardList || []).filter(b => !b.finished && String(b.nwo || '').toLowerCase() === String(repo || '').toLowerCase());
  const own = mine.filter(b => !b.hub).map(b => ({ slug: b.slug, label: 'リポジトリ hub' }));
  const parents = mine.filter(b => b.hub).sort((a, b) => (String(a.hub) < String(b.hub) ? -1 : String(a.hub) > String(b.hub) ? 1 : 0))
    .map(b => ({ slug: b.slug, label: `親 hub · ${[b.hub, b.title].filter(Boolean).join(' ')}` }));
  return [...own, ...parents];
}

/* The repositories of the organisation `login` that a request can go to (they have a board that is not finished), as nwo. */
const requestRepos = (orgs, boardList, login) => ((orgs || []).find(o => o.login === login)?.repos || []).filter(r => requestHubOptions(boardList, r).length);

/* The board the dialog opens on: the one named, else the one the address is on while it is not finished (and, in the work view,
   while it is in the organisation shown), else the own board of the repository the list is narrowed to, else the first repository's own. */
function requestPickBoard(boardList, { slug = null, navBoard = null, inWork = false, org = null, workRepo = '' } = {}) {
  const live = (boardList || []).filter(b => !b.finished);
  const ownerOf = b => String(b.nwo || '').split('/').length > 1 ? String(b.nwo).split('/')[0].toLowerCase() : '';
  const named = live.find(b => b.slug === slug);
  if (named) return named;
  const at = live.find(b => b.slug === navBoard);
  if (at && (!inWork || org == null || ownerOf(at) === org)) return at;
  const inOrg = live.filter(b => org == null || ownerOf(b) === org);
  const own = repo => inOrg.find(b => !b.hub && String(b.nwo).toLowerCase() === repo);
  return (workRepo && own(workRepo)) || inOrg.find(b => !b.hub) || inOrg[0] || null;
}

/* The body of the request: only the person's words (the hub reads what is in them), needing reading, with the parent when the
   dialog was opened for a child and the agent when one was picked. */
const requestBody = (text, status, parent = null, agent = '') => ({ body: text, status, needsReading: true, ...(parent ? { parent } : {}), ...(agent ? { agent } : {}) });

/* Ctrl or ⌘ with Enter sends the request, unless the Enter is the IME's that confirms a conversion. */
const requestSendKey = e => e.key === 'Enter' && !!(e.ctrlKey || e.metaKey) && !e.isComposing && e.keyCode !== 229;

let requestBusy = false;
/* What was typed and not sent, kept between openings. */
let requestDraft = '';
/* The agent picked for it: kept and dropped together with it, and only the form's own while the dialog is open. */
let requestAgent = '';
let requestParent = null;
/* The text the dialog was opened with, when another view asked for it. */
let requestSeed = null;
/* The same for a child's request, by its parent's URL, and for one that opened with a text, by that text: { text, agent }. */
const requestChildDrafts = new Map();

const requestOptionsHtml = (options, chosen) => options.map(o => `<option value="${esc(o.value)}"${o.value === chosen ? ' selected' : ''}>${esc(o.label)}</option>`).join('');

/* Open the dialog. `slug` is the board to ask (a child form's parent is on one); `parent` is the parent task's URL; `text` is what to start from, kept
   apart from what the person had typed and not sent. */
function openRequestDialog({ parent = null, slug = null, text = null } = {}) {
  if (!multiBoard || dialogStack.has('request')) return;
  const live = boards.filter(b => !b.finished);
  if (!live.length) return note('依頼する', true, '依頼できるボードがありません');
  // A child's parent is on one board, and the selects are not editable: no other hub may take it.
  if (parent && !live.some(b => b.slug === slug)) return note('依頼する', true, '親タスクのボードがないため、子タスクを依頼できません');
  const here = currentOrg();
  const first = requestPickBoard(boards, { slug, navBoard: nav.board, inWork: view === 'work', org: here, workRepo: prefs.workRepo });
  const login = first ? orgOf(first.nwo) : here;
  const repos = requestRepos(orgList(boards, work.doc), boards, login);
  const repo = first && repos.find(r => r.toLowerCase() === String(first.nwo).toLowerCase()) || repos[0] || '';
  const hubs = requestHubOptions(boards, repo);
  const hub = hubs.find(h => h.slug === first?.slug)?.slug || hubs[0]?.slug || '';
  requestParent = parent;
  requestSeed = text;
  const draft = parent || text ? requestChildDrafts.get(parent || text) || { text: text || '', agent: '' } : { text: requestDraft, agent: requestAgent };
  // A child's parent is on one board: where it goes is not for choosing, so the parent URL cannot be sent to another repository's hub.
  const body = `<div class="req-form">
    <label class="req-field"><span>リポジトリ</span><select data-req-repo${parent ? ' disabled' : ''}>${requestOptionsHtml(repos.map(r => ({ value: r, label: r })), repo)}</select></label>
    <label class="req-field"><span>hub</span><select data-req-hub${parent ? ' disabled' : ''}>${requestOptionsHtml(hubs.map(h => ({ value: h.slug, label: h.label })), hub)}</select></label>
    ${parent ? `<p class="req-parent">親タスク: ${esc(parent)}</p>` : ''}
    <label class="req-field"><span>エージェント</span><select data-req-agent></select></label>
    <p class="req-parent" data-req-agent-note aria-live="polite"></p>
    <textarea class="req-input" data-req-text placeholder="やってほしいこと" aria-label="依頼の内容">${esc(draft.text)}</textarea>
    <p class="req-error" role="alert" data-req-error></p>
  </div>`;
  const foot = `<div class="req-foot"><span class="req-hint">hub が読んで、着手前にあなたに確認します</span>
    <div class="req-actions"><button type="button" class="btn-m3-tonal" data-req-send="backlog">あとで（Backlog）</button>
    <button type="button" class="btn-m3-primary" data-req-send="queued">渡す</button></div></div>`;
  dialogStack.push({
    key: 'request', title: '依頼する', body, foot, sheet: true, opener: document.activeElement,
    onClose: layer => {
      // An unsent text stays for the next opening, a child's for the same parent.
      const form = dialogStack.layerEl(layer.key);
      const typed = form?.querySelector('[data-req-text]')?.value;
      if (typed != null) {
        const agent = form.querySelector('[data-req-agent]').value;
        const key = requestParent || requestSeed;
        if (!key) { requestDraft = typed; requestAgent = agent; }
        else if (typed) requestChildDrafts.set(key, { text: typed, agent });
        else requestChildDrafts.delete(key);
      }
      requestParent = null;
      requestSeed = null;
    },
  });
  // Not the text: it starts small and grows when the person focuses it, which it would do at once if it had the focus already.
  const layer = dialogStack.layerEl('request');
  if (requestBusy) for (const b of layer.querySelectorAll('[data-req-send]')) b.disabled = true;
  layer?.querySelector('[data-req-repo]')?.focus();
  requestLoadAgents(layer, draft.agent);
}

/* The agents of the board chosen in the dialog; `want` is the draft's, for a dialog just opened. */
function requestDrawAgents(want = '') {
  const layer = dialogStack.layerEl('request');
  if (!layer) return;
  const base = `/b/${layer.querySelector('[data-req-hub]').value}`;
  fillAgentSelect(layer.querySelector('[data-req-agent]'), base, { want });
  const note = layer.querySelector('[data-req-agent-note]');
  note.textContent = agentChoiceNote(base);
  note.hidden = !note.textContent;
}
function requestLoadAgents(layer, want = '') {
  requestDrawAgents(want);
  loadAgentChoices(`/b/${layer.querySelector('[data-req-hub]').value}`, () => requestDrawAgents());
}

/* Send: refused with a line in the dialog when it is empty; otherwise one request at a time, both buttons dimmed meanwhile. */
async function requestSend(status) {
  const layer = dialogStack.layerEl('request');
  if (!layer || requestBusy) return;
  const error = layer.querySelector('[data-req-error]');
  const text = layer.querySelector('[data-req-text]').value.trim();
  const slug = layer.querySelector('[data-req-hub]').value;
  if (!text) { error.textContent = '依頼の内容を書いてください'; return; }
  if (!slug) { error.textContent = '依頼先の hub がありません'; return; }
  error.textContent = '';
  requestBusy = true;
  const buttons = () => [...(dialogStack.layerEl('request')?.querySelectorAll('[data-req-send]') || [])];
  for (const b of buttons()) b.disabled = true;
  const parent = requestParent;
  const key = parent || requestSeed;
  const body = requestBody(text, status, parent, layer.querySelector('[data-req-agent]').value);
  const line = 'adj task add --needs-reading --body -' + (status === 'queued' ? ' --queue' : '');
  // The dialog can be closed and opened again while this is out: what it does to the dialog is only for the one that sent.
  const mine = () => dialogStack.layerEl('request') === layer;
  const wasSent = (typed, agent) => typed.trim() === text && agent === (body.agent || '');
  try {
    const data = await boardApi(`/b/${slug}`, '/api/tasks', { method: 'POST', body: JSON.stringify(body) });
    note(line, false, (status === 'queued' ? '記録して受信箱へ。hub が読んで、着手前にあなたに確認します' : 'Backlog は受信箱へ送信しません') + handedNote(data.handed));
    if (mine()) dialogStack.closeAll();
    else {
      // Opened again since: it is what was sent only if its text and its agent were left alone, for the same parent.
      const again = dialogStack.layerEl('request');
      const [typed, picked] = ['[data-req-text]', '[data-req-agent]'].map(sel => again?.querySelector(sel));
      if (again && (requestParent || requestSeed) === key && wasSent(typed.value, picked.value)) typed.value = picked.value = '';
    }
    // After the layer's own close, which keeps the text: cleared only when it is what was sent, never what was typed since.
    const kept = key && requestChildDrafts.get(key);
    if (kept && wasSent(kept.text, kept.agent)) requestChildDrafts.delete(key);
    if (!key && wasSent(requestDraft, requestAgent)) { requestDraft = ''; requestAgent = ''; }
    refreshWork(true);
    refresh(true);
  } catch (e) {
    note(`${line} → ${e.message}`, true);
    // The text stays, so it can be sent again; the line is for the dialog that sent it.
    if (mine()) error.textContent = e.message;
  } finally {
    requestBusy = false;
    for (const b of buttons()) b.disabled = false;
  }
}

/* The repository was changed: the hubs of that one. */
function requestRepoChanged(layer) {
  const hubs = requestHubOptions(boards, layer.querySelector('[data-req-repo]').value);
  layer.querySelector('[data-req-hub]').innerHTML = requestOptionsHtml(hubs.map(h => ({ value: h.slug, label: h.label })), hubs[0]?.slug);
}

const requestEl = e => (dialogStack.has('request') ? e.target.closest('[data-qd-key="request"]') : null);
document.getElementById('question-dialog').addEventListener('click', e => {
  const b = requestEl(e) && e.target.closest('[data-req-send]');
  if (b) requestSend(b.dataset.reqSend);
});
document.getElementById('question-dialog').addEventListener('change', e => {
  const layer = requestEl(e);
  if (layer && e.target.matches('[data-req-repo]')) requestRepoChanged(layer);
  if (layer && e.target.matches('[data-req-repo], [data-req-hub]')) requestLoadAgents(layer);
});
document.getElementById('question-dialog').addEventListener('keydown', e => {
  if (requestEl(e) && e.target.matches('[data-req-text]') && requestSendKey(e)) { e.preventDefault(); requestSend('queued'); }
});
