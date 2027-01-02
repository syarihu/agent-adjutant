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
    include_str!("../../ui/my-work-repo-menu.css"),
    include_str!("../../ui/org-switch.css"),
    include_str!("../../ui/my-work-row-html.css"),
    include_str!("../../ui/my-work-rate.css"),
    include_str!("../../ui/work-term-head.css"),
    include_str!("../../ui/work-term.css"),
    include_str!("../../ui/persona-talk.css"),
    include_str!("../../ui/work-term-view.css"),
    include_str!("../../ui/my-work-away.css"),
    include_str!("../../ui/my-work-others-view.css"),
    include_str!("../../ui/request-dialog.css"),
    include_str!("../../ui/work-term-draw.css"),
    include_str!("../../ui/persona.css"),
    include_str!("../../ui/persona-chat.css"),
    include_str!("../../ui/watch.css"),
    include_str!("../../ui/side-tools.css"),
    include_str!("../../ui/qa-side.css"),
    include_str!("../../ui/reports-side.css"),
    include_str!("../../ui/markdown-side.css"),
    include_str!("../../ui/side-tabs.css"),
    include_str!("../../ui/emulator-side.css"),
    include_str!("../../ui/phone-side.css"),
    include_str!("../../ui/motion.css"),
    include_str!("../../ui/pr-panel.css"),
    include_str!("../../ui/pr-diff.css"),
    include_str!("../../ui/diff-highlight.css"),
    include_str!("../../ui/task-read.css"),
    include_str!("../../ui/palette.css"),
    include_str!("../../ui/settings.css"),
    include_str!("../../ui/sheet.css"),
    include_str!("../../ui/app-shell.css"),
    include_str!("../../ui/page-body.html"),
    include_str!("../../ui/util.js"),
    include_str!("../../ui/diff-highlight.js"),
    include_str!("../../ui/persona.js"),
    include_str!("../../ui/motion.js"),
    include_str!("../../ui/sheet.js"),
    include_str!("../../ui/toast.js"),
    include_str!("../../ui/core.js"),
    include_str!("../../ui/org.js"),
    include_str!("../../ui/nav-legacy.js"),
    include_str!("../../ui/nav.js"),
    include_str!("../../ui/terminal-again.js"),
    include_str!("../../ui/terminal.js"),
    include_str!("../../ui/board-order.js"),
    include_str!("../../ui/width-handle.js"),
    include_str!("../../ui/board.js"),
    include_str!("../../ui/board-list.js"),
    include_str!("../../ui/cards.js"),
    include_str!("../../ui/stack-pop.js"),
    include_str!("../../ui/task-panel.js"),
    include_str!("../../ui/agent-choice.js"),
    include_str!("../../ui/actions.js"),
    include_str!("../../ui/decide.js"),
    include_str!("../../ui/task-view.js"),
    include_str!("../../ui/card-dialog.js"),
    include_str!("../../ui/sessions.js"),
    include_str!("../../ui/session-actions.js"),
    include_str!("../../ui/hub-move-agent.js"),
    include_str!("../../ui/my-work-clean.js"),
    include_str!("../../ui/my-work-prompt.js"),
    include_str!("../../ui/sessions-side.js"),
    include_str!("../../ui/sessions-start.js"),
    include_str!("../../ui/my-work-seen.js"),
    include_str!("../../ui/org-switch.js"),
    include_str!("../../ui/rail-more.js"),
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
    include_str!("../../ui/work-term-head.js"),
    include_str!("../../ui/persona-talk.js"),
    include_str!("../../ui/persona-chat.js"),
    include_str!("../../ui/dialog-stack.js"),
    include_str!("../../ui/side-tools.js"),
    include_str!("../../ui/qa-side.js"),
    include_str!("../../ui/side-tabs.js"),
    include_str!("../../ui/emulator-side.js"),
    include_str!("../../ui/qr.js"),
    include_str!("../../ui/phone-side.js"),
    include_str!("../../ui/reports-side.js"),
    include_str!("../../ui/markdown-side.js"),
    include_str!("../../ui/gate-report.js"),
    include_str!("../../ui/request-dialog.js"),
    include_str!("../../ui/question-dialog.js"),
    include_str!("../../ui/my-work-rows.js"),
    include_str!("../../ui/my-work-row-html.js"),
    include_str!("../../ui/my-work.js"),
    include_str!("../../ui/my-work-rate.js"),
    include_str!("../../ui/my-work-repo-menu.js"),
    include_str!("../../ui/work-term-draw.js"),
    include_str!("../../ui/work-term-view.js"),
    include_str!("../../ui/persona-talk-view.js"),
    include_str!("../../ui/persona-chat-view.js"),
    include_str!("../../ui/diff-highlight-view.js"),
    include_str!("../../ui/task-detail-view.js"),
    include_str!("../../ui/side-tools-view.js"),
    include_str!("../../ui/qa-side-view.js"),
    include_str!("../../ui/side-tabs-view.js"),
    include_str!("../../ui/emulator-side-view.js"),
    include_str!("../../ui/phone-side-view.js"),
    include_str!("../../ui/reports-side-view.js"),
    include_str!("../../ui/markdown-side-view.js"),
    include_str!("../../ui/pins-side-view.js"),
    include_str!("../../ui/my-work-others-view.js"),
    include_str!("../../ui/pr-panel.js"),
    include_str!("../../ui/pr-dialog.js"),
    include_str!("../../ui/pr-diff-view.js"),
    include_str!("../../ui/task-read-view.js"),
    include_str!("../../ui/task-read-drafts.js"),
    include_str!("../../ui/pr-send.js"),
    include_str!("../../ui/todo.js"),
    include_str!("../../ui/todo-view.js"),
    include_str!("../../ui/watch-model.js"),
    include_str!("../../ui/watch.js"),
    include_str!("../../ui/watch-dialog.js"),
    include_str!("../../ui/server-checks.js"),
    include_str!("../../ui/empty-guide.js"),
    include_str!("../../ui/palette.js"),
    include_str!("../../ui/shortcuts.js"),
    include_str!("../../ui/settings-agents.js"),
    include_str!("../../ui/settings-swipe.js"),
    include_str!("../../ui/settings.js"),
    include_str!("../../ui/app-appearance.js"),
    include_str!("../../ui/poll-pace.js"),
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

/// highlight.js browser build with common languages, served on demand by every board (both
/// resident and standalone) when a diff is opened. The full BSD 3-Clause license notice comes
/// first, as required for redistribution (see `src/ui/vendor/highlight/README.md`).
const HIGHLIGHT_JS: &str = concat!(
    "/*! highlight.js (@highlightjs/cdn-assets) - BSD 3-Clause License\n",
    include_str!("../../ui/vendor/highlight/LICENSE"),
    "*/\n",
    include_str!("../../ui/vendor/highlight/highlight.min.js"),
);

const ICON_192_PNG: &[u8] = include_bytes!("../../ui/icons/icon-192.png");
const ICON_512_PNG: &[u8] = include_bytes!("../../ui/icons/icon-512.png");
const SW_JS: &str = include_str!("../../ui/pwa/sw.js");

const LIGHT_SURFACE_COLOR: &str = "#f9f9fc";
const DARK_SURFACE_COLOR: &str = "#111318";

fn manifest_surface_color(theme: Option<&str>) -> &'static str {
    match theme {
        Some("dark") => DARK_SURFACE_COLOR,
        _ => LIGHT_SURFACE_COLOR,
    }
}

fn manifest_json(name: &str, surface_color: &str) -> String {
    serde_json::json!({
        "id": "/",
        "name": name,
        "short_name": name,
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "background_color": surface_color,
        "theme_color": surface_color,
        "icons": [
            {
                "src": "/icons/icon-192.png",
                "sizes": "192x192",
                "type": "image/png",
                "purpose": "any"
            },
            {
                "src": "/icons/icon-512.png",
                "sizes": "512x512",
                "type": "image/png",
                "purpose": "any"
            }
        ]
    })
    .to_string()
}

/// Extra headers sent on every response serving `UI_HTML`.
///
/// The page itself carries no secret and is served without a token, so a page on another port of
/// `127.0.0.1` (same-site to browsers, because sites ignore ports) could otherwise frame it and
/// drive it with the token stored in `localStorage`.
const PAGE_HEADERS: &[(&str, &str)] = &[
    ("Content-Security-Policy", "frame-ancestors 'none'"),
    ("X-Frame-Options", "DENY"),
];

pub(super) fn serve_page(out: &mut impl std::io::Write) -> std::io::Result<()> {
    crate::infra::http::respond_with(
        out,
        200,
        "text/html; charset=utf-8",
        PAGE_HEADERS,
        UI_HTML.as_bytes(),
    )
}

pub(super) use crate::board::sanitize_app_name;

/// Serve one of the public, exact-path PWA assets (`manifest.webmanifest`, icons, `sw.js`).
/// Returns `Ok(false)` when `path` is not one of the exact allowed paths.
pub(super) fn serve_pwa_asset(
    req: &crate::infra::http::Request,
    out: &mut impl std::io::Write,
) -> std::io::Result<bool> {
    match req.path.as_str() {
        "/manifest.webmanifest" => {
            let name = req
                .param("name")
                .and_then(sanitize_app_name)
                .unwrap_or_else(|| crate::board::DEFAULT_APP_NAME.to_string());
            let surface_color = manifest_surface_color(req.param("theme"));
            let body = manifest_json(&name, surface_color);
            crate::infra::http::respond(
                out,
                200,
                "application/manifest+json; charset=utf-8",
                body.as_bytes(),
            )?;
            Ok(true)
        }
        "/icons/icon-192.png" => {
            crate::infra::http::respond(out, 200, "image/png", ICON_192_PNG)?;
            Ok(true)
        }
        "/icons/icon-512.png" => {
            crate::infra::http::respond(out, 200, "image/png", ICON_512_PNG)?;
            Ok(true)
        }
        "/sw.js" => {
            crate::infra::http::respond_with(
                out,
                200,
                "text/javascript; charset=utf-8",
                &[("Service-Worker-Allowed", "/")],
                SW_JS.as_bytes(),
            )?;
            Ok(true)
        }
        _ => Ok(false),
    }
}

/// The vendored scripts and styles a page loads on demand, as `(content type, body, resident_only)`.
/// Terminal assets are resident-only; diff highlighting assets are served by every board.
pub(super) fn vendor_asset(path: &str) -> Option<(&'static str, &'static str, bool)> {
    match path {
        "/vendor/xterm.js" => Some(("text/javascript; charset=utf-8", XTERM_JS, true)),
        "/vendor/xterm.css" => Some(("text/css; charset=utf-8", XTERM_CSS, true)),
        "/vendor/highlight.js" => Some(("text/javascript; charset=utf-8", HIGHLIGHT_JS, false)),
        _ => None,
    }
}
