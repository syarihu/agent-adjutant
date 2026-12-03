//! Static assets the board serves.

/// The page. One file, no build step, no network fetches — it is read from the binary and
/// runs from there. The source is kept in pieces under `src/ui/` only so it can be read; they
/// are joined here in order, so the browser still gets a single page and every request it
/// makes still carries the token. The scripts share one global scope, so their order matters.
pub(super) const UI_HTML: &str = concat!(
    include_str!("../../ui/page-head.html"),
    include_str!("../../ui/tokens.css"),
    include_str!("../../ui/components.css"),
    include_str!("../../ui/shell.css"),
    include_str!("../../ui/board.css"),
    include_str!("../../ui/review.css"),
    include_str!("../../ui/task-view.css"),
    include_str!("../../ui/console-and-dialog.css"),
    include_str!("../../ui/card-dialog.css"),
    include_str!("../../ui/question-card.css"),
    include_str!("../../ui/task-detail.css"),
    include_str!("../../ui/todo.css"),
    include_str!("../../ui/terminal.css"),
    include_str!("../../ui/sessions.css"),
    include_str!("../../ui/my-work.css"),
    include_str!("../../ui/qa-side.css"),
    include_str!("../../ui/motion.css"),
    include_str!("../../ui/pr-panel.css"),
    include_str!("../../ui/pr-diff.css"),
    include_str!("../../ui/task-read.css"),
    include_str!("../../ui/palette.css"),
    include_str!("../../ui/app-shell.css"),
    include_str!("../../ui/page-body.html"),
    include_str!("../../ui/util.js"),
    include_str!("../../ui/motion.js"),
    include_str!("../../ui/toast.js"),
    include_str!("../../ui/core.js"),
    include_str!("../../ui/org.js"),
    include_str!("../../ui/nav-legacy.js"),
    include_str!("../../ui/nav.js"),
    include_str!("../../ui/terminal.js"),
    include_str!("../../ui/board-order.js"),
    include_str!("../../ui/board.js"),
    include_str!("../../ui/board-list.js"),
    include_str!("../../ui/cards.js"),
    include_str!("../../ui/stack-pop.js"),
    include_str!("../../ui/task-panel.js"),
    include_str!("../../ui/actions.js"),
    include_str!("../../ui/decide.js"),
    include_str!("../../ui/task-view.js"),
    include_str!("../../ui/card-dialog.js"),
    include_str!("../../ui/sessions.js"),
    include_str!("../../ui/session-actions.js"),
    include_str!("../../ui/my-work-clean.js"),
    include_str!("../../ui/my-work-prompt.js"),
    include_str!("../../ui/sessions-side.js"),
    include_str!("../../ui/sessions-start.js"),
    include_str!("../../ui/my-work-seen.js"),
    include_str!("../../ui/org-switch.js"),
    include_str!("../../ui/my-work-others.js"),
    include_str!("../../ui/pr-read.js"),
    include_str!("../../ui/pr-diff.js"),
    include_str!("../../ui/task-read.js"),
    include_str!("../../ui/my-work-notify.js"),
    include_str!("../../ui/my-work-away.js"),
    include_str!("../../ui/gate-evidence.js"),
    include_str!("../../ui/question-card.js"),
    include_str!("../../ui/task-detail.js"),
    include_str!("../../ui/work-term.js"),
    include_str!("../../ui/dialog-stack.js"),
    include_str!("../../ui/qa-side.js"),
    include_str!("../../ui/gate-report.js"),
    include_str!("../../ui/request-dialog.js"),
    include_str!("../../ui/question-dialog.js"),
    include_str!("../../ui/my-work.js"),
    include_str!("../../ui/work-term-view.js"),
    include_str!("../../ui/task-detail-view.js"),
    include_str!("../../ui/qa-side-view.js"),
    include_str!("../../ui/my-work-others-view.js"),
    include_str!("../../ui/pr-panel.js"),
    include_str!("../../ui/pr-dialog.js"),
    include_str!("../../ui/pr-diff-view.js"),
    include_str!("../../ui/task-read-view.js"),
    include_str!("../../ui/task-read-drafts.js"),
    include_str!("../../ui/pr-send.js"),
    include_str!("../../ui/todo.js"),
    include_str!("../../ui/todo-view.js"),
    include_str!("../../ui/server-checks.js"),
    include_str!("../../ui/empty-guide.js"),
    include_str!("../../ui/palette.js"),
    include_str!("../../ui/shortcuts.js"),
    include_str!("../../ui/app-appearance.js"),
    include_str!("../../ui/main.js"),
    include_str!("../../ui/page-end.html"),
);

/// The terminal the board opens on a tmux session, served only by the resident server and only
/// when a page asks for it: xterm.js and the addons it is used with, as one script. The
/// license notice comes first, as the licenses ask for it to travel with the code (the files
/// themselves are documented in `src/ui/vendor/xterm/README.md`).
const XTERM_JS: &str = concat!(
    "/*! xterm.js - MIT License\n",
    include_str!("../../ui/vendor/xterm/LICENSE"),
    "\n@xterm/addon-fit and @xterm/addon-unicode11: Copyright (c) 2019, The xterm.js authors\n",
    "@xterm/addon-web-links: Copyright (c) 2017, The xterm.js authors\n",
    "(https://github.com/xtermjs/xterm.js), under the same license.\n*/\n",
    include_str!("../../ui/vendor/xterm/xterm.js"),
    "\n",
    include_str!("../../ui/vendor/xterm/addon-fit.js"),
    "\n",
    include_str!("../../ui/vendor/xterm/addon-unicode11.js"),
    "\n",
    include_str!("../../ui/vendor/xterm/addon-web-links.js"),
);

const XTERM_CSS: &str = concat!(
    "/*! xterm.js - MIT License\n",
    include_str!("../../ui/vendor/xterm/LICENSE"),
    "*/\n",
    include_str!("../../ui/vendor/xterm/xterm.css"),
);

/// The scripts and styles the board terminal loads, as `(content type, body)`. A page fetches
/// them only when it opens a terminal.
pub(super) fn vendor_asset(path: &str) -> Option<(&'static str, &'static str)> {
    match path {
        "/vendor/xterm.js" => Some(("text/javascript; charset=utf-8", XTERM_JS)),
        "/vendor/xterm.css" => Some(("text/css; charset=utf-8", XTERM_CSS)),
        _ => None,
    }
}
