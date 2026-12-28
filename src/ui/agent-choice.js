/* ── The agent of one start, picked in a form (the new-task form, 依頼する and a session with no task) ─────────────────
   The choices are the registered agents of the board that is asked, as `GET /api/roles` lists them for the worker. The first
   option is always the default, which names nothing. Loaded before the forms that use it. */

/* By board base: `{ names }`, or `{ failed: true }`. Kept while a newer read is out, so a redraw does not drop the selection. */
const agentChoices = new Map();

const agentNamesOf = view => ((view?.roles || []).find(r => r.role === 'worker')?.options || [])
  .filter(o => o.registered && !o.refusal).map(o => o.name);

/* The number of the latest read of each board: an earlier one that answers after it is out of date. */
const agentReads = new Map();

/* Read the agents of the board at `base` again and call `redraw`. The answer is filed under that board, and `redraw` reads the
   board the form is on by then, so one for a board no longer chosen changes nothing. A read that fails keeps the list there is. */
async function loadAgentChoices(base, redraw) {
  const read = (agentReads.get(base) || 0) + 1;
  agentReads.set(base, read);
  let answer;
  try {
    answer = { names: agentNamesOf(await boardApi(base, '/api/roles')) };
  } catch {
    answer = agentChoices.get(base)?.names ? null : { failed: true };
  }
  if (agentReads.get(base) !== read) return;
  if (answer) agentChoices.set(base, answer);
  redraw();
}

const AGENTS_UNREAD = 'エージェントの一覧を読めませんでした';
const agentChoiceNote = base => agentChoices.get(base)?.failed ? AGENTS_UNREAD : '';

/* Fill `select` with `first` ({ value, label }) and the agents of `base`, each valued `prefix` + name. Rewritten only when the
   options changed, and the selection (`want` for a select with none yet) is put back. A picked agent the list does not have (not
   read yet, or gone from it) stays as an option of its own: the default is never taken in its place without the person.
   `without` is an agent that is no choice here. */
function fillAgentSelect(select, base, { first = { value: '', label: '標準（設定どおり）' }, prefix = '', want = '', without = '' } = {}) {
  const names = agentChoices.get(base)?.names;
  const options = [first, ...(names || []).filter(name => name !== without).map(name => ({ value: prefix + name, label: name }))];
  const was = select.value || want;
  // A default that changed is no pick: only an agent's own value is carried over.
  if (was && was !== first.value && was !== prefix + without && was.startsWith(prefix) && !options.some(o => o.value === was)) {
    const name = was.slice(prefix.length);
    options.push({ value: was, label: names ? `${name}（一覧にありません）` : name });
  }
  const html = options.map(o => `<option value="${esc(o.value)}">${esc(o.label)}</option>`).join('');
  if (select._filled !== html) {
    select.innerHTML = html;
    select._filled = html;
  }
  if (options.some(o => o.value === was)) select.value = was;
}
