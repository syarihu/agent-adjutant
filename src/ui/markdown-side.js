/* ── A Markdown file beside the terminal: the pure half (markdown-side-view.js draws it) ──
   The fourth panel of the tool window strip, and the only one that is there just while it holds something: a path clicked in the middle
   terminal (terminal.js, with Cmd, or Ctrl off macOS) opens the file here, and closing the file takes the icon away. This half is what the
   viewer keeps and how that changes: the file it was asked for (the board's path, the session and the path as the terminal printed it), and
   what came of reading it. A read answers late as often as not (another file was opened, or this one closed, while it was on its way), so
   every change of what is wanted takes a new number (`seq`) and an answer is taken only for the number it was asked under. The functions
   take a state and return the next, touching neither the page nor the network, so `src/ui/tests/markdown-side.test.js` runs them under
   `node --test`. Loaded after reports-side.js. */

/* What is said when an answer cannot be read (not JSON, or not a file), and the fallback for a failure that says nothing: the panel never shows a blank error. */
const MV_UNREADABLE = '読めませんでした（応答を読めませんでした）';

/* Nothing open. `status` is 'idle' (no file), 'loading', 'ready' or 'error'. `loaded` is whether there is a document to show, which an empty
   file is (its text is empty, which is no sign that nothing was read). `path` is the file's path below the worktree, as the server
   gives it once it has read the file (what the header shows); until then the header shows what was asked for. */
const mvNew = () => ({ file: null, seq: 0, status: 'idle', loaded: false, path: '', text: '', modified: null, error: '' });

/* The file to open, `{ base, sessionId, path }`, or null when it names nothing: a blank session or path is no file. `base` is the board's
   path and is empty for a board served at the root. */
function mvFileOf(raw) {
  const text = v => (typeof v === 'string' && v.trim() ? v : '');
  const sessionId = text(raw?.sessionId);
  const path = text(raw?.path);
  if (!sessionId || !path) return null;
  return { base: typeof raw.base === 'string' ? raw.base : '', sessionId, path };
}

/* Another file is wanted (it replaces the one that was open: one at a time). What was on screen goes, as it is another file's. */
const mvOpen = (state, file) => ({ ...mvNew(), file, seq: state.seq + 1, status: 'loading' });

/* The same file again (it is shown again, or reload was pressed): what is on screen stays until the answer, and an answer to the
   earlier ask is no longer taken. */
const mvAgain = state => (state.file ? { ...state, seq: state.seq + 1, status: 'loading' } : state);

/* The file is closed: nothing is kept, and an answer still on its way is dropped. */
const mvShut = state => ({ ...mvNew(), seq: state.seq + 1 });

/* What the server answered for the ask numbered `seq`, or `state` itself when it is not the answer to the current ask. */
function mvLoaded(state, seq, read) {
  if (!state.file || seq !== state.seq) return state;
  if (typeof read?.text !== 'string' || typeof read?.path !== 'string') return mvFailed(state, seq, MV_UNREADABLE);
  return { ...state, status: 'ready', loaded: true, path: read.path, text: read.text, modified: Number.isFinite(read.modified) ? read.modified : null, error: '' };
}

/* The ask numbered `seq` failed with `error`, in words for the person. What was on screen goes: it may be what failed to be read again. */
const mvFailed = (state, seq, error) => (!state.file || seq !== state.seq ? state : { ...state, status: 'error', loaded: false, text: '', modified: null, error: error || MV_UNREADABLE });

/* Where the file is read from. */
const mvUrl = file => `${file.base}/api/sessions/${encodeURIComponent(file.sessionId)}/markdown?path=${encodeURIComponent(file.path)}`;

/* The header's text: the path below the worktree once it is known, else the one that was asked for. */
const mvTitle = state => state.path || state.file?.path || '';

/* What the person is told for each `reason` the server gives with a refusal of the file. */
const MV_REASONS = {
  'no-session': 'セッションが見つかりません',
  'not-found': 'ファイルが見つかりません',
  'not-markdown': '開けるのは .md のファイルだけです',
  outside: 'このファイルはセッションの worktree の外にあるため開けません（.git の中や、worktree の中の別のチェックアウトも開けません）',
  'not-regular': '通常のファイルではないため開けません',
  'too-large': 'ファイルが 1 MiB を超えているため開けません',
  'not-utf8': 'UTF-8 のテキストではないため開けません',
  'bad-path': 'パスが文字として正しくないため開けません',
};

/* What the person is told when the server refuses. `answer` is its JSON, `{ error, reason }`. The words come from `reason`, which only the
   refusals of the file carry; any other refusal (a token the server turned away) has none, and is shown as the server said it, not as a
   refusal of the file. */
function mvErrorText(status, answer) {
  const reason = typeof answer?.reason === 'string' ? answer.reason : '';
  if (Object.hasOwn(MV_REASONS, reason)) return MV_REASONS[reason];
  const said = typeof answer?.error === 'string' ? answer.error : '';
  return `読めませんでした（${said || `HTTP ${status}`}）`;
}
