/* ── Connecting a terminal again after its connection was lost ─────────────────────────────────
   Pure, like poll-pace.js: whether a terminal whose socket closed is connected again, and when, in one place for every terminal the
   page mounts. `mountSessionTerminal` (terminal.js) asks it each time; `src/ui/tests/terminal-again.test.js` runs it. Loaded before
   terminal.js. */

/* The closes that say nothing about the session: the connection broke, or could not be made (1006), the other side is going away
   (1001), the server gave up on a page that no longer answered (4408: a phone that slept), or it has just started and has not looked for tmux yet
   (4503). Any other code is an end the server names
   (detached 1000, no session 4404, the window is gone 4410, tmux failed 4500), and is never tried again. */
const TERM_LOST_CODES = [1001, 1006, 4408, 4503];
const termLost = code => TERM_LOST_CODES.includes(code);

/* How long before each try, in order; when they are used up, the person is asked (「再接続」). */
const TERM_AGAIN_WAITS_MS = [0, 1000, 2000, 4000, 8000];
/* A connection that held this long starts the count afresh; one that broke sooner counts on, or a server that takes connections and
   drops them would be asked for ever. */
const TERM_STEADY_MS = 10000;
/* How long a try may take to connect, and how long a connection that looks open may take to answer once the page is back. */
const TERM_TRY_MS = 8000;
const TERM_PROBE_MS = 5000;

/* What to do about a terminal that closed with `code`: `{ act: 'end' }` (say so, as `onEnd`), `{ act: 'hold' }` (the page is hidden:
   nothing until it is shown) or `{ act: 'try', wait }`. `tries` is how many were made since a connection last held, `connected` whether
   there was a connection to lose (a mount that never got one fails at once, as the person is waiting on it), and `running` whether the
   session runs as far as the page knows. That may be old: the server's answer to the try (4404, 4410) has the last word. */
function termAgain({ code, tries, hidden, connected, running }) {
  if (!termLost(code) || !running) return { act: 'end' };
  if (hidden) return { act: 'hold' };
  if (!connected || tries >= TERM_AGAIN_WAITS_MS.length) return { act: 'end' };
  return { act: 'try', wait: TERM_AGAIN_WAITS_MS[tries] };
}
