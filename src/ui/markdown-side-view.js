/* ── A Markdown file beside the terminal: the page's half (markdown-side.js has the state) ──
   The fourth panel of the tool window strip (side-tools-view.js), and an optional one: its icon is on the strip only while a file is open
   (`setPresent`). `mvOpenFile` is what the middle terminal calls for a path clicked in it: the file replaces any other, the icon comes,
   the panel opens and the file is read. The panel shows the file's path below the worktree, a reload button and a close button that closes
   the file and takes the icon away; the icon and Escape only hide the panel, and the file is read again when it is shown again. It keeps its
   file when another session is selected: the file belongs to the session it came from, and reload asks that one. Nothing is polled. The
   text is drawn by `md`, which escapes before it parses; the path and the errors go in as text. It borrows the first panel's layer classes
   (`.wk-qa`, `.qd-*`, in qa-side.css) and looks things up inside its own host. Loaded after side-tools-view.js (which it registers with)
   and util.js (`md`). */

/* What the panel keeps: `host` is the element the strip gave it, `open` whether the strip has shown it, `state` what markdown-side.js
   keeps, `sent` the ask that was last sent (an ask is sent once, whoever calls for it). */
const mvSide = { host: null, open: false, state: mvNew(), sent: 0 };

/* What the panel tells the strip with ({ close, setPresent, ... }), once it is registered (the bottom of this file). */
let mvStrip = null;

const mvEl = () => mvSide.host;
const mvBodyEl = () => mvEl().querySelector('.qd-body');

/* ── drawing ── */

/* The header's path and the body for what the state holds. The same text again is not drawn again, so a reload that finds the file
   unchanged does not take the reader back to the top. */
function mvRender() {
  const host = mvEl();
  if (!host) return;
  const { state } = mvSide;
  const title = mvTitle(state);
  const head = host.querySelector('.qd-title');
  head.textContent = title;
  head.title = title;
  const body = mvBodyEl();
  // The signature says what would be drawn; the markup is made only once it is known to differ (`md` is not run again for an unchanged file).
  let sig;
  let html;
  if (state.status === 'error') {
    sig = `error:${state.error}`;
    html = () => '<p class="tp-muted wk-mv-err" role="alert"></p>';
  } else if (state.loaded) {
    sig = `text:${state.text}`;
    html = () => (state.text ? `<div class="body wk-mv-body">${md(state.text.replace(/\r\n?/g, '\n'))}</div>` : '<p class="tp-muted">空のファイルです</p>');
  } else {
    sig = 'loading';
    html = () => '<p class="tp-muted" role="status">読み込み中…</p>';
  }
  if (body.dataset.sig === sig) return;
  // The reader's place is kept for the same file (a reload) and not for another.
  const key = state.file ? `${state.file.base}|${state.file.sessionId}|${state.file.path}` : '';
  const top = body.dataset.key === key ? body.scrollTop : 0;
  body.innerHTML = html();
  // The error's words go in as text, whatever the server said.
  if (state.status === 'error') body.querySelector('.wk-mv-err').textContent = state.error;
  body.dataset.sig = sig;
  body.dataset.key = key;
  body.scrollTop = top;
}

/* ── reading ── */

/* Sends the ask the state holds, once: `show` and `mvOpenFile` both ask for it, and only the first sends. */
async function mvSend() {
  const { file, seq } = mvSide.state;
  if (!file || seq === mvSide.sent) return;
  mvSide.sent = seq;
  try {
    // A read that never answers must not leave the panel loading for ever (reload is ignored meanwhile): it ends after 30 seconds, where the
    // browser can say so.
    const options = { headers: { 'X-Adjutant-Token': TOKEN } };
    if (typeof AbortSignal !== 'undefined' && AbortSignal.timeout) options.signal = AbortSignal.timeout(30000);
    const res = await fetch(mvUrl(file), options);
    const answer = await res.json().catch(() => null);
    if (!res.ok) return mvLand(seq, null, mvErrorText(res.status, answer));
    // A success that is not a file (an unreadable body, or one with no text) says so rather than leaving a blank error.
    if (typeof answer?.text !== 'string' || typeof answer?.path !== 'string') return mvLand(seq, null, MV_UNREADABLE);
    mvLand(seq, answer, null);
  } catch (e) {
    mvLand(seq, null, `読めませんでした（${e?.message || e}）`);
  }
}

/* An answer comes in; one for an ask that is not the current is dropped by the state. */
function mvLand(seq, read, error) {
  const next = read ? mvLoaded(mvSide.state, seq, read) : mvFailed(mvSide.state, seq, error);
  if (next === mvSide.state) return;
  mvSide.state = next;
  mvRender();
}

/* ── what the middle terminal and the strip call ── */

/* Opens `file` (`{ base, sessionId, path }`) in the panel: it replaces the file that was open, gets its icon, is shown and is read. The keyboard
   stays where it is (the person clicked a path in the terminal). Returns whether it is open: where the strip is not there it is not, and
   nothing is left behind. */
function mvOpenFile(raw) {
  const file = mvFileOf(raw);
  if (!file) return false;
  mvSide.state = mvOpen(mvSide.state, file);
  mvRender();
  mvStrip?.setPresent(true);
  const opened = sideToolsOpen('markdown', { focus: false });
  if (!opened) {
    mvCloseFile();
    return false;
  }
  // Already shown: `show` is not called again for it.
  mvSend();
  return true;
}

/* The close button: the file goes, and the icon with it (the strip shuts the panel at once). */
function mvCloseFile() {
  mvSide.state = mvShut(mvSide.state);
  mvSide.sent = 0;
  mvRender();
  mvStrip?.setPresent(false);
}

/* The reload button: the same file again, from the session it came from. While a read is on its way it does nothing (a second read would
   only make the first one's answer be dropped). */
function mvReload() {
  if (!mvSide.state.file || mvSide.state.status === 'loading') return;
  mvSide.state = mvAgain(mvSide.state);
  mvRender();
  mvSend();
}

/* `mount`: the host is the panel's, and what is drawn into it stays there while it is hidden. */
function mvMount(host) {
  mvSide.host = host;
  host.classList.add('wk-qa', 'wk-mv');
  host.innerHTML = '<div class="wk-qa-layers"><section class="qd-layer wk-qa-layer wk-mv-layer" aria-labelledby="wk-mv-title">'
    + '<header class="qd-head"><div class="qd-head-main"><h2 class="qd-title wk-mv-title" id="wk-mv-title"></h2></div>'
    + '<button type="button" class="m3-icon-button qd-x" data-mv-reload aria-label="再読み込み" title="再読み込み"><span class="material-symbols-outlined" aria-hidden="true">refresh</span></button>'
    + '<button type="button" class="m3-icon-button qd-x" data-mv-close aria-label="ファイルを閉じる" title="ファイルを閉じる（右端のアイコンも消えます）"><span class="material-symbols-outlined" aria-hidden="true">close</span></button></header>'
    + '<div class="qd-body" tabindex="0" role="region" aria-label="Markdown の内容"></div></section></div>';
  host.addEventListener('click', e => {
    if (e.target.closest('[data-mv-reload]')) return mvReload();
    if (e.target.closest('[data-mv-close]')) mvCloseFile();
  });
  host.addEventListener('keydown', e => {
    // An IME takes Escape to cancel its conversion: that is not ours. Escape only hides; the file stays for the icon to bring back.
    if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
    e.preventDefault();
    e.stopPropagation();
    mvStrip?.close({ focus: true });
  });
}

/* `show`: the panel is on screen. The file is read again, so what is shown is what is on disk now (nothing polls); one still being read for
   the first time is not asked for twice. */
function mvShow(_sel, { focus = false } = {}) {
  mvSide.open = true;
  if (mvSide.state.file && mvSide.state.status !== 'loading') mvSide.state = mvAgain(mvSide.state);
  mvRender();
  mvSend();
  if (focus) mvBodyEl()?.focus({ preventScroll: true });
}

/* `hide`: the file is kept (the icon is still there), only the view goes. */
function mvHide() {
  mvSide.open = false;
}

/* The fourth panel of the strip, optional: it has no icon until a file is opened. The selection is not its business: the file stays with
   the session it came from when another is selected. */
mvStrip = sideToolsRegister({
  id: 'markdown', icon: 'article', label: 'Markdownビューア', optional: true, width: { min: 360, def: 520, max: 1000 },
  mount: mvMount, show: mvShow, hide: mvHide, resize: () => {}, select: () => {},
});
