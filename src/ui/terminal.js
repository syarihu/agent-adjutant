/* A tmux session's terminal, inside any container. The component only assumes the container
   has a size of its own: it fills it and follows it. The task panel and the work view's middle
   mount it; a page of its own for a session can mount the same. xterm.js is served by the
   resident server and loaded on first use. */
let xtermLoading = null;
function loadXterm(base = BASE) {
  if (window.Terminal && window.FitAddon && window.Unicode11Addon && window.WebLinksAddon) return Promise.resolve();
  if (xtermLoading) return xtermLoading;
  const token = encodeURIComponent(TOKEN);
  const link = document.createElement('link');
  link.rel = 'stylesheet';
  link.href = `${base}/vendor/xterm.css?token=${token}`;
  document.head.appendChild(link);
  xtermLoading = new Promise((resolve, reject) => {
    const script = document.createElement('script');
    script.src = `${base}/vendor/xterm.js?token=${token}`;
    script.onload = resolve;
    script.onerror = () => reject(new Error('xterm.js を読み込めませんでした'));
    document.head.appendChild(script);
  });
  // A failed load is tried again on the next open.
  xtermLoading.catch(() => { xtermLoading = null; });
  return xtermLoading;
}

/* In the desktop app (`data-shell="app"`, see app-shell.css) the terminal paints no background of
   its own, so the window's translucency shows through it; its dark backdrop is the container's,
   mixed down to `--app-alpha` there (app-shell.css, which also clears the black xterm.css gives
   the viewport). The DOM renderer takes the theme's background as it is; `allowTransparency` is
   what the canvas and WebGL renderers would need, so it is set for them. The cursor's accent
   defaults to the background, which would leave the character under a block cursor invisible, so
   it is given xterm's default black. A browser gets no options from here and renders as it always
   did. */
function appShellTerminalOptions(root = document.documentElement) {
  if (root?.getAttribute('data-shell') !== 'app') return {};
  return { allowTransparency: true, theme: { background: 'rgba(0, 0, 0, 0)', cursorAccent: '#000000' } };
}

/* A browser extension that runs before the page (Vimium's insert mode) can take Escape from a
   focused terminal: it blurs the text area and the key never reaches xterm, nor the page. All
   the page sees is the text area losing the focus to nothing, with no press elsewhere and the
   window still focused. Said once, so the person knows where the key went. Neither the focus
   nor the key is put back: a guessed ESC would interrupt the agent. */
let termPointerAt = 0;
document.addEventListener('pointerdown', e => {
  if (!e.target?.closest?.('.adj-terminal')) termPointerAt = Date.now();
}, true);
const terminalLostToNothing = (e, { now = Date.now(), pointerAt = termPointerAt, hasFocus = document.hasFocus() } = {}) =>
  !!e.target?.classList?.contains('xterm-helper-textarea') && !!e.target.closest?.('.adj-terminal')
  && e.relatedTarget == null && hasFocus && now - pointerAt > 500;
// Settled a task later: the page's own disposal (another row, another view, the panel closed) and
// hiding (another tab of the panel) blur the text area too, and leave it gone or hidden by then. A
// window that lost the focus meanwhile does not spend the one note either.
const terminalStillThere = (ta, active = document.activeElement) =>
  document.hasFocus() && ta.isConnected && !!ta.closest('.adj-terminal')
  && (ta.closest('.adj-terminal').checkVisibility?.() ?? true) && !active?.closest?.('.adj-terminal');
let terminalTakenNoted = false;
document.addEventListener('focusout', e => {
  if (terminalTakenNoted || !terminalLostToNothing(e)) return;
  const ta = e.target;
  setTimeout(() => {
    if (terminalTakenNoted || !terminalStillThere(ta)) return;
    terminalTakenNoted = true;
    note('ターミナルのフォーカスが外れました', true,
      'ブラウザの拡張機能（Vimium など）が Escape を先に取ると、エージェントには届きません。拡張機能の設定でこのボードを除外してください');
  });
}, true);

const TERMINAL_ENDS = {
  1000: '切り離しました',
  4410: 'ウィンドウは終わっています',
  4404: 'セッションが見つからないか、tmux 上にありません',
  1006: '接続できませんでした',
  4408: '応答がなかったため、接続が切れました',
  4503: 'サーバーが起動したばかりで、まだ接続できません',
};
function terminalEndText(code, reason) {
  // Not a close code: the page could not start the terminal at all, and says why.
  if (code === 0) return reason || '接続できませんでした';
  if (code === 4500) return `tmux の操作に失敗しました: ${reason || '理由は不明です'}`;
  return TERMINAL_ENDS[code] || `接続が閉じました（${code}）`;
}

/* Links inside the terminal are opened only with the platform modifier (Cmd on macOS, Ctrl
   elsewhere) so that plain clicks and text selection are left alone. tmux forwards OSC 8
   hyperlinks only when the client has the feature, while plain text URLs are found by the
   addon. A URL that tmux broke across two screen lines is not joined (xterm only joins lines it
   wrapped itself), and when tmux has the mouse on, the click also reaches tmux, where it only
   selects the pane. */
// The addon's own expression with one balanced pair of parentheses allowed inside, so a URL such
// as a Wikipedia title (`/wiki/Rust_(programming_language)`) is not cut at its `(`. A `)` with no
// `(` before it in the URL, as in `(see https://…)`, still ends it.
const TERMINAL_URL = /(https?|HTTPS?):\/\/(?:[^\s"'!*(){}|\\^<>`]|\([^\s"'!*(){}|\\^<>`]*\))*(?:[^\s"':,.!?{}|\\^~\[\]`()<>]|\([^\s"'!*(){}|\\^<>`]*\))/;
/* A path to a Markdown file in what the terminal shows, for `onMarkdownPath` (the work view's middle terminal opens it in the viewer panel).
   The rule is that a whole word is a path, or there is no link: the text is split on whitespace, and a word is a candidate only once the
   punctuation around it is taken off, in this order and each once: (a) a sentence's `,` `.` `;` `:` `)` at the end, outside any enclosure;
   (b) an enclosure, an opening `(`, `[`, `<`, quote or backtick with its matching closer, which is taken off whole and nothing more is taken
   off its inside (`"docs/a.md,"` is not a path: the comma is part of the name); (c) at most one `:line` or `:line:col`, which is stripped
   inside an enclosure too (`(docs/a.md:12).` is `docs/a.md`). What is left must end in `.md`, be at most 1024 characters, hold no `://` (a URL
   is the web-links addon's, so one click does not open two things), no quote or backtick (an apostrophe inside, as in
   `team's-notes.md`, is part of a name), and not start with `~` (which is not expanded) or with a bracket that was not closed. A word that is
   not all that gives no link, never a part of it: a link to a different file than the one printed is worse than none. So a path in quotes
   with a space in it has none, and a line with a backslash in it has none at all (`docs/release\ notes.md`: the space belongs to the name).
   Whether it is a file in the session's worktree is the server's to say. */
const TERMINAL_PATH_MAX = 1024;
const TERMINAL_CLOSERS = { '(': ')', '[': ']', '<': '>', '"': '"', "'": "'", '`': '`' };

/* The part of `word` that is the path, as `[from, to)`, or null. */
function terminalPathOf(word) {
  // The limit is the path's; the word around it may hold an enclosure and a position too. A word far longer is not read at all.
  if (word.length > TERMINAL_PATH_MAX + 64) return null;
  const closer = TERMINAL_CLOSERS[word[0]];
  let from = 0;
  let to = word.length;
  // (a) What ends a sentence, but not the closer of the enclosure the word starts with.
  while (to > 1 && /[,.;:)]/.test(word[to - 1]) && !(closer && word[to - 1] === closer)) to--;
  // (b) The enclosure, with its closer, if it is closed.
  if (closer && to > 1 && word[to - 1] === closer) { from = 1; to--; }
  // (c) One position.
  const position = /:\d+(?::\d+)?$/.exec(word.slice(Math.max(from, to - 64), to));
  if (position) to -= position[0].length;
  const path = word.slice(from, to);
  if (path.length > TERMINAL_PATH_MAX) return null;
  if (!/\.md$/i.test(path) || path.split('/').pop().length <= 3) return null;
  if (path.includes('://') || /["`]/.test(path) || path[0] === "'" || path.endsWith("'") || /^[~(\[<]/.test(path)) return null;
  return [from, to];
}

/* Where the word's own text ends: what follows the quote or the path in `word`, `,` `.` `;` `:` `)` and `:line[:col]`, left out. */
function terminalWordEnd(word) {
  let to = word.length;
  for (;;) {
    // Only the end of the word is looked at, so a very long word is not copied again for every position taken off it.
    const position = /:\d+(?::\d+)?$/.exec(word.slice(Math.max(0, to - 64), to));
    if (position) to -= position[0].length;
    else if (to > 0 && /[,.;:)]/.test(word[to - 1])) to--;
    else return to;
  }
}

/* What the quotes in `word` leave of it: -1 when it cannot be read as a whole word, else how many apostrophes are inside it. A `"` or a backtick may
   only be the exact pair around the word (a closing one may be followed by a sentence's punctuation), and an apostrophe only that or one between
   two letters or digits (`team's`); anything else is a quote that may open or close something that spans words, or part of a word
   (`--output="x y.md"`), and where it ends is not what it seems. The apostrophes that are counted are the inner ones, not the pair. */
function terminalQuotes(word) {
  const core = word.slice(0, terminalWordEnd(word));
  const inside = core.length >= 2 && '"\'`'.includes(core[0]) && core.endsWith(core[0]) ? core.slice(1, -1) : word;
  let apostrophes = 0;
  for (let i = 0; i < inside.length; i++) {
    const c = inside[i];
    if (c === '"' || c === '`') return -1;
    if (c === "'") {
      if (!(i > 0 && i < inside.length - 1 && /[\p{L}\p{N}]/u.test(inside[i - 1]) && /[\p{L}\p{N}]/u.test(inside[i + 1]))) return -1;
      apostrophes++;
    }
  }
  return apostrophes;
}

/* The Markdown paths in `text`: `[{ start, end, path }]`, `start` and `end` being offsets into `text` (end excluded). One pass over the words.
   Words are split at a space or a tab only: any other white space (U+3000, a no-break space) is part of a name for all that can be told, so a
   word that holds one gives no link. Three things make the whole text give no link, since where a word ends is then not what it seems: a
   backslash anywhere (it escapes a space or a quote); a quote that is not the exact pair around one word (`terminalQuotes`): `"docs/old
   draft.md"`, `--output="x y.md"`, `cat "a b.md"` and `` `cat docs/a.md` `` give nothing, while `` `docs/a.md` と `docs/b.md` `` does; and more
   than one apostrophe inside words (`pre'fix notes.md suffix'post.md` is one argument to a shell), though one (`team's`, `don't`) is fine.
   The text is a whole logical line: the provider does not read a line it has had to cut (`terminalMarkdownProvider`). */
function terminalMarkdownPaths(text) {
  const source = String(text);
  const found = [];
  if (source.includes('\\')) return found;
  const words = [...source.matchAll(/[^ \t]+/g)];
  let apostrophes = 0;
  for (const m of words) {
    const quotes = terminalQuotes(m[0]);
    if (quotes < 0) return found;
    apostrophes += quotes;
  }
  if (apostrophes > 1) return found;
  for (const m of words) {
    const word = m[0];
    if (/\s/.test(word)) continue;
    const span = terminalPathOf(word);
    if (span) found.push({ start: m.index + span[0], end: m.index + span[1], path: word.slice(span[0], span[1]) });
  }
  return found;
}

/* Whether a buffer row may go on in the next, as far as can be told. It does if (a) something was printed in its last cell (a space too) or
   that cell is the second half of a wide character, or (b) its last cell is empty, the cell before it holds a printed character (a space too), and
   the next row starts with a wide character: the empty cell a wide character leaves when it did not fit. A short row is not that, however
   the next one starts, and links as any line. tmux repaints a long line with explicit cursor positions, so the rows it split are not marked
   wrapped. `next` is the row that follows and `cols` the width the terminal is now: a row kept from before it was made narrower is longer than
   what is on screen, and its cells past `cols` are not there. */
function terminalRowFull(line, next, cols) {
  const last = line.getCell(cols - 1);
  if (!last) return false;
  if (last.getWidth() === 0 || last.getChars() !== '') return true;
  const before = cols > 1 ? line.getCell(cols - 2) : null;
  return !!before && (before.getWidth() === 0 || before.getChars() !== '') && next?.getCell(0)?.getWidth() === 2;
}

/* Whether the row ends in the one empty cell that a wide character left when it did not fit and went to `next` (the row after, wrapped or not):
   the last cell is empty, the one before it holds something (a row of blanks is not a row that something was cut from), and `next` starts with
   a wide character. */
function terminalPadded(line, next, cols) {
  if (!next || cols < 2) return false;
  const end = line.getCell(cols - 1);
  const before = line.getCell(cols - 2);
  const head = next.getCell(0);
  if (!end || !before || !head || end.getWidth() !== 1 || end.getChars() !== '' || head.getWidth() !== 2) return false;
  return before.getWidth() === 0 || (before.getChars() !== '' && before.getChars() !== ' ');
}

/* A buffer row as text, and for each UTF-16 unit of it the first and last cell it covers (1-based, as xterm's link ranges are). A wide
   character (Japanese text) takes two cells, so an offset into the text is not a column. An empty cell reads as a space (a printed space is
   a character of its own, and a tab leaves empty cells that are blanks between words), except for the one cell left empty at the end of a row
   when a wide character did not fit and went to the next row (`next` is that row, wrapped or not, as tmux's repaint does not mark it): the text
   goes on from there as if the cell were not there, so that a word is not cut in two where it may not have been (a tab, a space or nothing may have
   stood in that cell, and the screen does not keep which; the word that results spans two rows, and gives no link). Every other empty cell is a
   space: when in doubt the words stay apart. Only the `cols` cells on screen are read. */
function terminalLineCells(line, next, cols) {
  let last = cols;
  if (terminalPadded(line, next, cols)) last--;
  let text = '';
  const from = [];
  const to = [];
  for (let x = 0; x < last; x++) {
    const cell = line.getCell(x);
    if (!cell) continue;
    const width = cell.getWidth();
    // The second half of a wide character: the character before it already covers it.
    if (width === 0) continue;
    const chars = cell.getChars() || ' ';
    for (let k = 0; k < chars.length; k++) { from.push(x + 1); to.push(x + width); }
    text += chars;
  }
  return { text, from, to };
}

/* How many rows either way from the row asked for are read: a path is not wrapped over more, and a line wrapped over thousands of rows must
   not be read whole on every hover. */
const TERMINAL_WRAP_ROWS = 20;

/* The rows of the logical line that row `index` (0-based) is part of: back to the first row, then on through every row that is wrapped
   from the one before (at most `reach` either way; `clippedTop` and `clippedBottom` say whether the line goes on past them). `rowAt(i)` is the buffer's row `i`, or nothing past its ends. */
function terminalLogicalRows(rowAt, index, reach = TERMINAL_WRAP_ROWS) {
  let first = index;
  while (first > 0 && index - first < reach && rowAt(first)?.isWrapped) first--;
  const rows = [];
  for (let i = first; rowAt(i) && (i === first || rowAt(i).isWrapped) && i - index <= reach; i++) rows.push(i);
  // Whether the line goes on beyond the rows read, above or below: what is at that edge is the middle of something.
  return { rows, clippedTop: !!rowAt(first)?.isWrapped, clippedBottom: !!rowAt(rows[rows.length - 1] + 1)?.isWrapped };
}

/* The link provider xterm is given for Markdown paths: `onPath(path)` is called on a click with the platform's modifier. It reads the whole
   logical line the row belongs to (xterm wraps a long line over several rows) for the rules that are about the line: a quote, a backslash,
   apostrophes, a row that may be split, a line that is cut. A path itself has to be on one row: where a word is broken across rows nothing says
   whether a space, a tab or nothing was at the break (at the right margin they leave the same cells), so such a word is not a link. */
function terminalMarkdownProvider(term, onPath) {
  return {
    provideLinks(y, callback) {
      const rowAt = i => term.buffer.active.getLine(i);
      const cols = term.cols;
      if (!rowAt(y - 1)) return callback(undefined);
      const { rows, clippedTop, clippedBottom } = terminalLogicalRows(rowAt, y - 1);
      // Only 20 rows either side are read. Where the line goes on past them, what is read may begin or end inside a quote or a word, and what lies
      // beyond (an apostrophe, a closing quote) changes how the rest reads: such a line gives no link at all.
      if (clippedTop || clippedBottom) return callback(undefined);
      // Rows that tmux split are not marked as wrapped, so a line whose first row follows a full row, or whose last row is full and is followed
      // by a row, may be a part of a longer line: what is read of it may begin or end inside a word or a quote. It gives no link at all.
      const above = rows[0] > 0 ? rowAt(rows[0] - 1) : null;
      const below = rowAt(rows[rows.length - 1] + 1);
      if (above && terminalRowFull(above, rowAt(rows[0]), cols)) return callback(undefined);
      if (below && terminalRowFull(rowAt(rows[rows.length - 1]), below, cols)) return callback(undefined);
      // Every row at its full width, trailing spaces too.
      let text = '';
      const unit = [];
      for (const i of rows) {
        const cells = terminalLineCells(rowAt(i), rowAt(i + 1), cols);
        text += cells.text;
        for (let k = 0; k < cells.text.length; k++) unit.push({ row: i + 1, from: cells.from[k], to: cells.to[k] });
      }
      // Of the paths the text holds, the ones on the row asked for, wholly: one that is broken across rows is not a link, and neither is one that
      // starts in the first cell of its row, which may be the rest of one whose start is not there (scrolled away inside a scroll region, cut by a
      // repaint of tmux's or by a resize). Agent output nearly always puts something before a path: a bullet, an indent, a command.
      const links = terminalMarkdownPaths(text)
        .filter(({ start, end }) => unit[start].row === y && unit[end - 1].row === y && unit[start].from > 1)
        .map(({ start, end, path }) => ({
          range: { start: { x: unit[start].from, y }, end: { x: unit[end - 1].to, y } },
          text: path,
          activate: event => { if (terminalLinkModifier(event)) onPath(path); },
        }));
      callback(links.length ? links : undefined);
    },
  };
}

function terminalLinkOpens(event, uri, mac = IS_MAC) {
  if (!terminalLinkModifier(event, mac) || !uri) return false;
  try {
    const u = new URL(uri);
    return u.protocol === 'http:' || u.protocol === 'https:';
  } catch {
    return false;
  }
}
// What a click has to hold to open a link of any kind: Cmd on macOS, Ctrl elsewhere.
function terminalLinkModifier(event, mac = IS_MAC) {
  return mac ? !!event?.metaKey : !!event?.ctrlKey;
}
// Takes the event and the URI alone: whatever else a caller passes (xterm's range) is not a platform.
function openTerminalLink(event, uri) {
  if (!terminalLinkOpens(event, uri)) return;
  window.open(uri, '_blank', 'noopener,noreferrer');
}

/* xterm sends a plain CR for both Enter and Shift+Enter, so the agent inside would submit its prompt
   where the person asked for a new line. ESC CR (what Option+Enter sends) is read by Claude Code as a
   newline, and tmux passes it on without `extended-keys`, which a CSI u sequence would need.
   The handler sees keydown, keypress and keyup: the keydown sends, and the keypress that follows it
   must be swallowed or xterm would still send the CR. */
const SHIFT_ENTER_SEQUENCE = '\x1b\r';
function shiftEnterKey(e) {
  if (e.isComposing || e.keyCode === 229) return null;
  if (e.key !== 'Enter' || !e.shiftKey || e.ctrlKey || e.altKey || e.metaKey) return null;
  return e.type === 'keydown' ? 'send' : 'swallow';
}

/* `base` is the board's path; a view across boards, where `BASE` is empty, names the board of
   the session. `path` is the socket's path when it is not a board session's (a PR's reader: it may carry a query). `onMarkdownPath(path)`,
   when given, is called for a Markdown path clicked with the platform's modifier (`terminalMarkdownProvider`); without it the terminal has no such links.
   A connection that is lost is made again on the same screen, as `termAgain` (terminal-again.js) says: the last picture stays until the
   new one is here, and `onEnd` is not called. `running()` is whether the session runs as far as the page knows. `onEnd(code, reason)` is
   an end to show; `onBack()` takes it back, when the page is shown again over a lost connection that had been given up. */
function mountSessionTerminal(container, { sessionId, path = null, onEnd, onBack, running = () => true, base = BASE, focus = true, onMarkdownPath = null } = {}) {
  container.classList.add('adj-terminal');
  let term = null;
  let fit = null;
  let ws = null;
  let observer = null;
  let frame = 0;
  let disposed = false;
  const encoder = new TextEncoder();
  // The connection: how many were made (`link`), when the one now opened, and whether there was ever one to lose.
  let links = 0;
  let openedAt = 0;
  let connected = false;
  let tries = 0;
  // A close that is to be tried again (after `againTimer`, or when the page is shown), and the one `onEnd` was told. Never both.
  let waiting = null;
  let ended = null;
  let againTimer = 0;
  // What the connection owes an answer to: a try that connects, a probe.
  let limitTimer = 0;
  let probing = false;
  let holdTimer = 0;
  let noticeTimer = 0;
  let notice = null;

  // A hidden container has no size to fit to, and an inert one (covered by the chat view or an off-screen pane) keeps its PTY size.
  const fittable = () => !!fit && !container.hasAttribute('inert') && !container.closest?.('[inert]') && container.clientWidth > 0 && container.clientHeight > 0;
  const scheduleFit = () => {
    if (frame || disposed) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      const sliding = typeof document !== 'undefined'
        && (document.body?.classList?.contains('narrow-sliding') || document.body?.classList?.contains('narrow-dragging'));
      if (sliding) {
        if (typeof narrowSlideMarkResize === 'function') narrowSlideMarkResize();
        return;
      }
      if (!disposed && fittable()) fit.fit();
    });
  };
  const line = text => term && term.write(`\r\n\x1b[2m[${text}]\x1b[0m\r\n`);

  const open = () => !!ws && ws.readyState === WebSocket.OPEN;
  // Said over the picture only once it takes a while: a connection that is back at once shows nothing.
  const sayAgain = () => {
    if (notice || noticeTimer) return;
    noticeTimer = setTimeout(() => {
      noticeTimer = 0;
      notice = document.createElement('div');
      notice.className = 'adj-terminal-again';
      notice.setAttribute('role', 'status');
      term.element.appendChild(notice);
      notice.textContent = 'ターミナルにつなぎ直しています…';
    }, 1000);
  };
  const unsayAgain = () => {
    clearTimeout(noticeTimer);
    noticeTimer = 0;
    notice?.remove();
    notice = null;
  };
  // Lets the socket go, whatever state it is in: nothing it still has to say is heard.
  const letGo = () => {
    clearTimeout(limitTimer);
    probing = false;
    clearTimeout(holdTimer);
    const old = ws;
    ws = null;
    if (!old) return;
    old.onopen = old.onmessage = old.onclose = null;
    try { old.close(); } catch {}
  };
  // No answer in time is a lost connection, whatever the browser still thinks of the socket.
  const answerWithin = ms => {
    clearTimeout(limitTimer);
    limitTimer = setTimeout(() => { letGo(); lost(1006, ''); }, ms);
  };

  const connect = again => {
    letGo();
    links++;
    const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const query = `token=${encodeURIComponent(TOKEN)}&cols=${term.cols}&rows=${term.rows}`;
    const target = path || `${base}/api/sessions/${encodeURIComponent(sessionId)}/terminal`;
    const socket = new WebSocket(`${scheme}//${location.host}${target}${target.includes('?') ? '&' : '?'}${query}`);
    ws = socket;
    socket.binaryType = 'arraybuffer';
    // The first output of a connection made again is held for a moment, then written in one go behind a reset (RIS): tmux clears the
    // screen before it draws it, and the old picture is to be followed by the new one, not by an empty screen.
    let held = again ? [] : null;
    const show = () => {
      const all = held;
      held = null;
      unsayAgain();
      term.write('\x1bc');
      for (const bytes of all) term.write(bytes);
    };
    socket.onopen = () => {
      clearTimeout(limitTimer);
      connected = true;
      openedAt = Date.now();
      // A resize while connecting was not sent; the size now is what the PTY should have.
      socket.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
    };
    socket.onmessage = e => {
      if (!(e.data instanceof ArrayBuffer)) {
        // The server's one text message is its answer to a probe. Output is none: it may have been on its way since before the page slept.
        clearTimeout(limitTimer);
        probing = false;
        return;
      }
      const bytes = new Uint8Array(e.data);
      if (!held) return void term.write(bytes);
      if (held.push(bytes) === 1) holdTimer = setTimeout(show, 80);
    };
    socket.onclose = e => {
      letGo();
      lost(e.code, e.reason);
    };
  };

  const end = ({ code, reason }) => {
    waiting = null;
    ended = { code, reason };
    unsayAgain();
    line(terminalEndText(code, reason));
    onEnd?.(code, reason);
  };
  const next = was => termAgain({ code: was.code, tries, hidden: document.hidden, connected, running: running() });
  const lost = (code, reason) => {
    if (openedAt && Date.now() - openedAt >= TERM_STEADY_MS) tries = 0;
    openedAt = 0;
    waiting = { code, reason };
    const { act, wait } = next(waiting);
    if (act === 'end') return end(waiting);
    if (act === 'hold') return unsayAgain();
    sayAgain();
    againTimer = setTimeout(tryAgain, wait);
  };
  // The page may have been hidden, or the session may have ended, since the try was planned: asked again now.
  const tryAgain = () => {
    const { act } = next(waiting);
    if (act === 'hold') return unsayAgain();
    if (act === 'end') return end(waiting);
    waiting = null;
    tries++;
    sayAgain();
    if (fittable()) fit.fit();
    connect(true);
    answerWithin(TERM_TRY_MS);
  };
  /* The page is shown again: what was lost meanwhile is connected at once, with a fresh count, and a connection that looks open is
     asked to answer, since a phone may not have noticed yet that it is dead. */
  const onVisibility = () => {
    if (document.hidden || disposed || !term) return;
    tries = 0;
    connected = true;
    if (open()) {
      probing = true;
      ws.send(JSON.stringify({ type: 'ping' }));
      return answerWithin(TERM_PROBE_MS);
    }
    if (ws && links === 1) return answerWithin(TERM_TRY_MS);
    // A try that was under way may have died while the page was hidden: made anew rather than waited for.
    if (ws) {
      letGo();
      waiting = { code: 1006, reason: '' };
    }
    if (ended) {
      if (next(ended).act !== 'try') return;
      waiting = ended;
      ended = null;
      // The redraw may take this terminal down: the selection can have moved on.
      onBack?.();
      if (disposed) return;
    }
    if (!waiting) return;
    clearTimeout(againTimer);
    tryAgain();
  };
  document.addEventListener('visibilitychange', onVisibility);

  (async () => {
    try {
      await loadXterm(base);
    } catch (e) {
      if (!disposed) { container.textContent = e.message; onEnd?.(0, e.message); }
      return;
    }
    if (disposed) return;
    term = new Terminal({
      allowProposedApi: true,
      scrollback: 1000,
      fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
      fontSize: 13,
      linkHandler: {
        activate: openTerminalLink,
        allowNonHttpProtocols: false,
      },
      ...appShellTerminalOptions(),
    });
    fit = new FitAddon.FitAddon();
    term.loadAddon(fit);
    term.loadAddon(new Unicode11Addon.Unicode11Addon());
    term.loadAddon(new WebLinksAddon.WebLinksAddon(openTerminalLink, { urlRegex: TERMINAL_URL }));
    if (onMarkdownPath) term.registerLinkProvider(terminalMarkdownProvider(term, onMarkdownPath));
    term.unicode.activeVersion = '11';
    term.open(container);
    // On macOS the board's shortcuts work even here (Cmd+K opens the session search; Cmd+1…9 and Option(+Shift)+↑/↓ move between organisations and sessions, and Option+Cmd+1…9 open the panels of the strip at the right edge of 「いまの仕事」, which xterm would only send as escape sequences nobody binds); Shift+Enter sends a newline for the agent (see shiftEnterKey); every other key, Ctrl+K (readline's kill-line) included, is the agent's.
    term.attachCustomKeyEventHandler(e => {
      if (IS_MAC && isPaletteShortcut(e, true) && openPaletteFromKey(e)) return false;
      // The key is taken now and acted on after xterm has dispatched it: the action may dispose this terminal.
      if (IS_MAC && runBoardShortcut(e, { fromTerminal: true })) return false;
      const shiftEnter = shiftEnterKey(e);
      if (!shiftEnter) return true;
      if (shiftEnter === 'send') {
        e.preventDefault();
        if (open()) ws.send(encoder.encode(SHIFT_ENTER_SEQUENCE));
      }
      return false;
    });
    fit.fit();

    connect(false);
    term.onData(data => { if (open()) ws.send(encoder.encode(data)); });
    // Mouse reports and the like arrive as a string of bytes, not of characters.
    term.onBinary(data => {
      if (open()) ws.send(Uint8Array.from(data, c => c.charCodeAt(0) & 0xff));
    });
    term.onResize(({ cols, rows }) => {
      if (open()) ws.send(JSON.stringify({ type: 'resize', cols, rows }));
    });
    observer = new ResizeObserver(scheduleFit);
    observer.observe(container);
    // A function is a focus that can be taken back while xterm loads (task-panel.js, syncTermSlot): asked now.
    if (typeof focus === 'function' ? focus() : focus) term.focus();
  })();

  return {
    // Whether there was a terminal to focus: false while xterm is still loading (the mount's own `focus` covers that time).
    focus() {
      if (!term) return false;
      term.focus();
      return true;
    },
    // Keys typed for the person, with no Enter: they finish the sentence. False when the socket is not open, or not known to be
    // alive (a probe is unanswered): the caller keeps the text, which a dead socket would swallow.
    type(text) {
      if (!open() || probing) return false;
      ws.send(encoder.encode(text));
      return true;
    },
    // Text pasted the way a person's paste is: xterm turns line breaks into CR and wraps the text in
    // the bracketed-paste markers when the terminal asked for them (under tmux it always does, and tmux
    // passes them on only to a program that asked). False as `type` is.
    paste(text) {
      if (!term || !open() || probing) return false;
      term.paste(text);
      return true;
    },
    // The Enter key alone.
    enter() { return this.type('\r'); },
    // Which connection this is: another number later means it was lost in between, and what was sent just before may not have arrived.
    link: () => links,
    fit: scheduleFit,
    // The last lines on screen, for a panel to show once the pane behind them is gone. Read
    // before `dispose`, which takes the buffer with it.
    snapshot() {
      if (!term) return [];
      const buffer = term.buffer.active;
      const lines = [];
      for (let i = buffer.length - 1; i >= 0 && lines.length < 40; i--) {
        const text = buffer.getLine(i)?.translateToString(true) ?? '';
        if (text.trim()) lines.unshift(text);
      }
      return lines;
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      if (frame) cancelAnimationFrame(frame);
      observer?.disconnect();
      document.removeEventListener('visibilitychange', onVisibility);
      clearTimeout(againTimer);
      unsayAgain();
      // Closing the socket is the detach: the session itself keeps running.
      letGo();
      term?.dispose();
      container.classList.remove('adj-terminal');
      container.textContent = '';
    },
  };
}

/* A terminal is offered only where it can open: the resident server has tmux, and the session
   is alive in a tmux window. Where it cannot, there is no button at all. */
const sessionInTmux = s => !!(s?.present && s.terminal?.backend === 'tmux' && s.terminal.window);
const boardTerminalReady = s => !!state.boardTerminal?.available && sessionInTmux(s);
const sessionOfTask = task => task && !scopeAll() && (stateNow().sessions || []).find(s =>
  // The worktree stands in only for a session with no task of its own: one that belongs to
  // another task is not this card's, even where a worktree was reused.
  s.kind === 'worker' && (s.task ? s.task === task.id : !!task.worktree && s.worktree === task.worktree));
/* The task a worker belongs to on this board, by the same rule: its own `task`, else the worktree
   a task names. */
const taskOfSession = s => !!s && s.kind === 'worker' && (state.tasks || []).find(t =>
  (!scopeAll() || t._slug === s._slug) && (s.task ? t.id === s.task : !!t.worktree && t.worktree === s.worktree)) || null;
const readySessionOfTask = task => {
  const s = sessionOfTask(task);
  return boardTerminalReady(s) ? s : null;
};
