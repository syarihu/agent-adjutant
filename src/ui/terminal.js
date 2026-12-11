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
   It is found by shape alone, in one buffer line: a run of characters that no space, quote, backtick, bracket or paren (nor a Japanese
   punctuation mark or a full-width space) breaks, ending in `.md` once what a sentence puts after it is taken off (`:12` and `:12:3`, as a
   compiler or a grep prints them, and `.`, `,`, `;`, `:`, `)`, `!`, `?`). Whether the path is a file in the session's worktree is the server's
   to say. A path in quotes may hold spaces. A URL is the web-links addon's: a run holding `://` is skipped, so one click does not open two things. */
const TERMINAL_PATH_TOKEN = /[^\s"'`()\[\]{}<>\u3000、。「」『』（）【】]+/g;

/* `token` without what follows the path: positions and punctuation, taken off until nothing more comes off. */
function terminalTrimPath(token) {
  let path = token;
  for (;;) {
    const next = path.replace(/:\d+(?::\d+)?$/, '').replace(/[.,;:)!?]+$/, '');
    if (next === path) return path;
    path = next;
  }
}

/* A quoted run that is a Markdown path with spaces in it (`"docs/release notes.md"`): double, single or backtick quotes, on one line, with
   no space just inside them. Taken before the bare tokens, as a token cut at the space would be `notes.md`. A quote left open, or a run that
   does not end in `.md`, matches nothing here and the words in it are looked at as tokens. */
const TERMINAL_QUOTED_PATH = /"([^"\n]*?\.md)"|'([^'\n]*?\.md)'|`([^`\n]*?\.md)`/gi;

const terminalIsMarkdownName = path => /\.md$/i.test(path) && path.split('/').pop().length > 3;

/* The longest path looked at. A longer run is no path (the longest the system takes is 4096 bytes; 1024 characters is far past any a person
   reads in a terminal), and trimming and testing it is the one thing here that could grow faster than the line. */
const TERMINAL_PATH_MAX = 1024;

/* Marks, for each offset of `text`, whether it is in a whitespace-delimited word that holds `://`. A URL that the web-links addon stops inside
   (`https://x/it's/a.md` ends at the apostrophe) leaves a tail that looks like a path: it is in such a word, so it is not offered. One pass
   over the text, whatever the number of paths asked about. */
function terminalUrlWords(text) {
  const marks = new Uint8Array(text.length);
  for (const word of text.matchAll(/\S+/g)) {
    if (word[0].includes('://')) marks.fill(1, word.index, word.index + word[0].length);
  }
  return marks;
}

/* The Markdown paths in `text`: `[{ start, end, path }]`, `start` and `end` being offsets into `text` (end excluded). Linear in the length of
   `text`: the lookups are by offset into marks made once, and nothing is searched for twice. */
function terminalMarkdownPaths(text) {
  const source = String(text);
  const found = [];
  const inUrl = terminalUrlWords(source);
  // The quoted ones, with the range each takes up (its quotes too), which no token inside is offered again.
  const taken = new Uint8Array(source.length);
  for (const m of source.matchAll(TERMINAL_QUOTED_PATH)) {
    const path = m[1] ?? m[2] ?? m[3];
    if (/^\s|\s$/.test(path) || !terminalIsMarkdownName(path)) continue;
    const last = m.index + m[0].length - 1;
    taken.fill(1, m.index, last + 1);
    // A quoted run that is too long to be a path, or in a URL's word, or holding one, is offered as nothing, and its words are not paths
    // either (the last of them would be a different file from the one quoted).
    if (path.length > TERMINAL_PATH_MAX || path.includes('://') || inUrl[m.index] || inUrl[last]) continue;
    const start = m.index + 1;
    found.push({ start, end: start + path.length, path });
  }
  for (const m of source.matchAll(TERMINAL_PATH_TOKEN)) {
    if (taken[m.index] || inUrl[m.index] || m[0].length > TERMINAL_PATH_MAX) continue;
    const path = terminalTrimPath(m[0]);
    // `.md` alone is no file's name.
    if (!terminalIsMarkdownName(path)) continue;
    found.push({ start: m.index, end: m.index + path.length, path });
  }
  return found.sort((x, y) => x.start - y.start);
}

/* A buffer row as text, and for each UTF-16 unit of it the first and last cell it covers (1-based, as xterm's link ranges are). A wide
   character (Japanese text) takes two cells, so an offset into the text is not a column. An empty cell reads as a space (a printed space is
   a character of its own, and a tab leaves empty cells that are blanks between words), except for the one cell xterm leaves empty at the end of
   a row when a wide character did not fit and went to the next row (`next` is that row): the text goes on from there as if the cell were
   not there. Every other empty cell is a space: when in doubt the words stay apart. */
function terminalLineCells(line, next = null) {
  let last = line.length;
  if (next && last > 0) {
    const end = line.getCell(last - 1);
    const head = next.getCell(0);
    if (end && head && end.getWidth() === 1 && end.getChars() === '' && head.getWidth() === 2) last--;
  }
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
   logical line the row belongs to (xterm wraps a long line over several rows), so a path the wrap cut is found whole, and both halves of it
   are the link; a link's range may then start and end on different rows. Only the links that touch the row asked for are given. */
function terminalMarkdownProvider(term, onPath) {
  return {
    provideLinks(y, callback) {
      const rowAt = i => term.buffer.active.getLine(i);
      if (!rowAt(y - 1)) return callback(undefined);
      const { rows, clippedTop, clippedBottom } = terminalLogicalRows(rowAt, y - 1);
      // Every row at its full width, trailing spaces too: a row's cells are what a wrapped path continues from.
      let text = '';
      const unit = [];
      for (const [n, i] of rows.entries()) {
        const cells = terminalLineCells(rowAt(i), n < rows.length - 1 ? rowAt(rows[n + 1]) : null);
        text += cells.text;
        for (let k = 0; k < cells.text.length; k++) unit.push({ row: i + 1, from: cells.from[k], to: cells.to[k] });
      }
      // Where the rows read are not the whole line, what is within a path's length of the cut edge may be the middle of a longer word or quote,
      // and a path read from it may be another file's: it is not offered. Nothing is better than a link to the wrong file.
      const near = ({ start, end }) => (clippedTop && start <= TERMINAL_PATH_MAX) || (clippedBottom && end >= text.length - TERMINAL_PATH_MAX);
      const links = terminalMarkdownPaths(text).filter(m => !near(m)).map(({ start, end, path }) => ({
        range: { start: { x: unit[start].from, y: unit[start].row }, end: { x: unit[end - 1].to, y: unit[end - 1].row } },
        text: path,
        activate: event => { if (terminalLinkModifier(event)) onPath(path); },
      })).filter(link => link.range.start.y <= y && y <= link.range.end.y);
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
   when given, is called for a Markdown path clicked with the platform's modifier (`terminalMarkdownProvider`); without it the terminal has no such links. */
function mountSessionTerminal(container, { sessionId, path = null, onEnd, base = BASE, focus = true, onMarkdownPath = null } = {}) {
  container.classList.add('adj-terminal');
  let term = null;
  let fit = null;
  let ws = null;
  let observer = null;
  let frame = 0;
  let disposed = false;
  const encoder = new TextEncoder();

  const scheduleFit = () => {
    if (frame || disposed) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      // A hidden container has no size to fit to.
      if (!disposed && fit && container.clientWidth > 0 && container.clientHeight > 0) fit.fit();
    });
  };
  const line = text => term && term.write(`\r\n\x1b[2m[${text}]\x1b[0m\r\n`);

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
        // `ws` is checked directly: it is set a few lines below, after the handler is attached.
        if (ws && ws.readyState === WebSocket.OPEN) ws.send(encoder.encode(SHIFT_ENTER_SEQUENCE));
      }
      return false;
    });
    fit.fit();

    const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const query = `token=${encodeURIComponent(TOKEN)}&cols=${term.cols}&rows=${term.rows}`;
    const socket = path || `${base}/api/sessions/${encodeURIComponent(sessionId)}/terminal`;
    ws = new WebSocket(`${scheme}//${location.host}${socket}${socket.includes('?') ? '&' : '?'}${query}`);
    ws.binaryType = 'arraybuffer';
    const open = () => ws && ws.readyState === WebSocket.OPEN;
    // A resize while connecting was not sent; the size now is what the PTY should have.
    ws.onopen = () => ws.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }));
    ws.onmessage = e => { if (e.data instanceof ArrayBuffer) term.write(new Uint8Array(e.data)); };
    ws.onclose = e => {
      if (disposed) return;
      line(terminalEndText(e.code, e.reason));
      onEnd?.(e.code, e.reason);
    };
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
    // Keys typed for the person, with no Enter: they finish the sentence. False when the socket is not open.
    type(text) {
      if (!ws || ws.readyState !== WebSocket.OPEN) return false;
      ws.send(encoder.encode(text));
      return true;
    },
    // Text pasted the way a person's paste is: xterm turns line breaks into CR and wraps the text in
    // the bracketed-paste markers when the terminal asked for them (under tmux it always does, and tmux
    // passes them on only to a program that asked). False when the socket is not open.
    paste(text) {
      if (!term || !ws || ws.readyState !== WebSocket.OPEN) return false;
      term.paste(text);
      return true;
    },
    // The Enter key alone.
    enter() { return this.type('\r'); },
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
      // Closing the socket is the detach: the session itself keeps running.
      try { ws?.close(); } catch {}
      term?.dispose();
      container.classList.remove('adj-terminal');
      container.textContent = '';
    },
  };
}

/* A terminal is offered only where it can open: the resident server has tmux, and the session
   is alive in a tmux window. Where it cannot, there is no button at all. */
const boardTerminalReady = s =>
  !!(state.boardTerminal?.available && s?.present && s.terminal?.backend === 'tmux' && s.terminal.window);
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
