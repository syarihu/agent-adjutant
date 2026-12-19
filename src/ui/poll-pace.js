/* ── Polling pace while the page is shown or hidden ─────────────────────────────────────────────
   Pure, like my-work-away.js: these return whether each timer reads from the server, touching
   neither the DOM nor globals, so `src/ui/tests/poll-pace.test.js` runs them under `node --test`.
   Loaded before main.js, which owns the timers.

   The desktop app disables WebKit's background throttling so a hidden window keeps finding
   notifications, and the page itself slows down here instead. While hidden, the 2-second poll
   stops and the 10-second tick keeps only what can ring a notification: boards, review requests
   and work for every view (the work view normally skips others/work on the slow tick because its
   2-second refresh reads them), and `/api/state` when a board is served alone (`multiBoard` is
   false). Every 10 seconds stays well within the server's 90-second freshness window
   (`PAGE_FRESH_SECS` in src/registry/notify_clients.rs), so the server still counts the client
   as open. */

const POLL_FAST_MS = 2000;
const POLL_SLOW_MS = 10000;

/* Whether the fast tick calls `refresh()`. */
function pollFastRuns(hidden) {
  return !hidden;
}

/* Which reads the slow tick performs: `{ boards, others, work, state }`. */
function pollSlowReads(hidden, view, multiBoard) {
  if (hidden) {
    return {
      boards: true,
      others: true,
      work: true,
      state: !multiBoard,
    };
  }
  return {
    boards: true,
    others: view !== 'work',
    work: view !== 'work',
    state: false,
  };
}
