use std::collections::BTreeSet;

use crate::board::view::Lines;
use crate::infra::http::{self, Request};

use super::assets::{UI_HTML, vendor_asset};
use super::auth::{is_own_origin, page_rings, refuse};
use super::resident::split_board_path;
use super::routes::{HubAction, Route, SessionAction, matches_etag, state_etag};

#[test]
fn the_page_pieces_join_into_one_document() {
    // A piece left out or put out of order shows here rather than as a blank page.
    assert!(UI_HTML.starts_with("<!DOCTYPE html>"));
    assert!(UI_HTML.trim_end().ends_with("</html>"));
    for tag in ["<style>", "</style>", "<body>", "</body>"] {
        assert_eq!(UI_HTML.matches(tag).count(), 1, "{tag}");
    }
    // The page's script, and the small one in the head that applies the chosen theme.
    for tag in ["<script>", "</script>"] {
        assert_eq!(UI_HTML.matches(tag).count(), 2, "{tag}");
    }
    let at = |tag: &str| UI_HTML.find(tag).unwrap();
    assert!(at("<style>") < at("</style>"));
    assert!(at("</style>") < at("<body>"));
    assert!(at("</script>") < at("<style>"));
    let last = |tag: &str| UI_HTML.rfind(tag).unwrap();
    assert!(at("<body>") < last("<script>"));
    assert!(last("<script>") < last("</script>"));
    assert!(last("</script>") < at("</body>"));
}

#[test]
fn old_addresses_are_read_through_nav_legacy_before_the_page_parses_its_own() {
    // `/review`, `view=sessions`, `#gate/<id>` and `#session/<id>` land where `legacyNav` says: the address
    // is parsed through it, and a gate it names is opened once the work document is in.
    for piece in [
        "function legacyNav",
        "const legacy = legacyNav(loc, multiBoard);",
        "pendingGate = legacy?.pendingGate || null;",
        "function openPendingGate",
        "if (pendingGate && view === 'work') openPendingGate();",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("function legacyNav") < at("function parseUrl"));
    assert!(at("function parseUrl") < at("setInterval(slowTick"));
    // The server still answers the old path with the page, so that the page can redirect it.
    assert!(UI_HTML.contains("path === '/review'"));
}

#[test]
fn the_page_shows_the_parent_and_adds_a_child_through_the_new_task_form() {
    for piece in [
        // The row, and the button that opens the form with the parent filled in.
        "function parentRowHtml",
        "data-add-child=",
        "function openChildForm",
        "子タスクを足す",
        "記録と違う",
        // The page merging several boards keeps their parents.
        "parents: parts.flatMap(p => tag(p.data.parents, p.slug))",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The button carries its parent in an attribute and is wired by a listener, not inline.
    assert!(!UI_HTML.contains("onclick=\"openChildForm"));
}

#[test]
fn the_page_has_one_task_panel_and_no_drawer() {
    for piece in [
        "id=\"task-panel\"",
        "id=\"tp-term-host\"",
        "data-pane=",
        "panelDock",
        "panelDialog",
        "function renderTaskPanel",
        "function openTaskPanel",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    for gone in [
        "id=\"task-drawer\"",
        "function renderDrawer",
        "let panelPop",
        "sidesheet-header",
        // The icon form of the sidebar: the rail is always icons, and the list is a column of its own.
        "rail-icons",
        "function applyRailMode",
        // The page header and the CLI console's bottom sheet, and the global footer rule that capped a card's foot.
        "top-app-bar",
        "m3-bottom-sheet",
        "toggleBottomSheet",
        "id=\"log\"",
        "sheet-latest-cmd",
        "id=\"crumbs\"",
        "page-subtitle",
        "class=\"side-tabs\"",
        "footer { border-top",
        // The card's button for the terminal tab outside the board.
        "class=\"m3-icon-button\" title=\"ターミナルのworkerタブを前面表示\"",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The terminal's host sits inside the panel, which sits between the sidebar and the page.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("id=\"nav-rail\"") < at("id=\"task-panel\""));
    assert!(at("id=\"task-panel\"") < at("id=\"tp-term-host\""));
    assert!(at("id=\"tp-term-host\"") < at("id=\"app-main\""));
}

#[test]
fn the_page_has_one_question_dialog_with_the_card_and_the_stack() {
    // One dialog holds every layer; a second element with the id would be a second place to answer in.
    assert_eq!(UI_HTML.matches("id=\"question-dialog\"").count(), 1);
    for piece in [
        "function questionCardHtml",
        "function quickRowHtml",
        "function questionStripHtml",
        "function dialogStackCore",
        "function openQuestionDialog",
        "function questionDialogFollow",
        "registerView('question-dialog'",
        "'task-panel', 'question-dialog', 'task-detail', 'todo-view', 'layout'",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The card is built from the gate's evidence and the gate's buttons, so those come first; the work view draws the strip.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("function gateEvidenceParts") < at("function questionCardHtml"));
    assert!(at("function questionCardHtml") < at("function dialogStackCore"));
    assert!(at("function dialogStackCore") < at("function openQuestionDialog"));
    assert!(at("function openQuestionDialog") < at("function renderWorkTerm"));
    assert!(at("function questionStripHtml") < at("function workTermAskHtml("));
    assert!(at("function workTermAskHtml(") < at("function renderWorkTerm("));
    assert!(at("function renderWorkTerm(") < at("function renderWorkTermOverlays("));
    // What is laid over the middle terminal pastes through the terminal's own paste, so the agent reads one event.
    assert!(UI_HTML.contains("term.paste("));
    assert!(at("function choicesHtml") < at("function questionCardHtml"));
    // The card's own buttons are plain buttons with `data-qc-*` or `data-act`: no new `data-action` name reaches main.js.
    assert!(!UI_HTML.contains("data-action=\"qc-"));
    assert!(!UI_HTML.contains("data-action=\"qd-"));
}

#[test]
fn the_page_has_one_tool_window_strip_beside_the_middle_terminal() {
    // One strip, one column for the panels with one handle and one holder for the hosts, inside the work view and after the terminal's
    // section. A host is made for each panel that registers, so adding a panel adds nothing here.
    for id in [
        "id=\"side-strip\"",
        "id=\"side-col\"",
        "id=\"side-resize\"",
        "id=\"side-hosts\"",
    ] {
        assert_eq!(UI_HTML.matches(id).count(), 1, "{id}");
    }
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("id=\"wk-term\"") < at("id=\"side-col\""));
    assert!(at("id=\"side-col\"") < at("id=\"side-strip\""));
    assert!(at("id=\"side-strip\"") < at("id=\"todo-view\""));
    // The old panel and its heading button are gone: the strip is the only way in.
    assert!(!UI_HTML.contains("id=\"wk-qa\""));
    assert!(!UI_HTML.contains("qaButtonHtml"));
    assert!(!UI_HTML.contains("qaSideButtonOf"));
    assert!(!UI_HTML.contains("data-wk-term-act=\"qa\""));
    assert!(!UI_HTML.contains("if (act === 'qa')"));
    // The panels are registered once each, in the strip's order, and 「質問と回答」 is the first.
    // (「質問と回答」, 「レポート」, the Markdown viewer and pins register an object literal; 「エミュレータ」 registers its object by name.)
    assert_eq!(UI_HTML.matches("= sideToolsRegister({").count(), 4);
    assert!(UI_HTML.contains("id: 'qa', icon: 'forum'"));
    assert!(UI_HTML.contains("id: 'reports', icon: 'description'"));
    assert!(at("const emuSide = ") < at("const rpSide = "));
    assert!(at(".wk-qa-layers {") < at(".wk-rp-list {"));
    assert!(UI_HTML.contains("id: 'markdown', icon: 'article'"));
    assert!(at("const rpSide = ") < at("const mvSide = "));
    assert!(at(".wk-rp-list {") < at(".wk-mv-body {"));
    assert!(UI_HTML.contains("id: 'pins', icon: 'push_pin'"));
    assert!(at("const mvSide = ") < at("const pcPinsSide = "));
    assert!(
        UI_HTML.contains("const SIDE_ORDER = ['qa', 'emulator', 'reports', 'markdown', 'pins'];")
    );
    // 「エミュレータ」 is the second: it registers its object by name after the first's, with the tabs frame loaded before it.
    assert_eq!(
        UI_HTML
            .matches("emuStrip = sideToolsRegister(emuReg);")
            .count(),
        1
    );
    assert!(UI_HTML.contains("id: 'emulator', icon: 'smartphone'"));
    assert!(at("const qaSide = ") < at("const emuSide = "));
    assert!(at("function sideTabsCreate") < at("const emuSide = "));
    assert!(at("function stRowHtml") < at("function emPaneHtml"));
    assert!(at(".wk-qa-layers {") < at(".st-tablist {"));
    assert!(at(".st-tablist {") < at(".emu-panel {"));
    assert!(at(".emu-panel {") < at("@keyframes mo-from-right"));
    // The strip's rules come before the panel that uses them; the page's half of the strip after `bindWidthHandle`
    // (width-handle.js), which it calls as it loads, and before the panel that registers with it.
    assert!(at("const SIDE_TOOLS = ") < at("const qaAnsweredOf"));
    assert!(at("function sideStripHtml") < at("const sideTools = "));
    assert!(at("function bindWidthHandle") < at("const sideTools = "));
    assert!(at("const sideTools = ") < at("const qaSide = "));
    // The list is the task detail's own rows, so the pure half comes after them; the page's half after the task detail's, whose card it
    // builds, and after the report's loader; and the stylesheets before motion.css, which plays the layers' entrances.
    assert!(at("function tdAnsweredOf") < at("const qaAnsweredOf"));
    assert!(at("function dialogStackCore") < at("const qaSide = "));
    assert!(at("function taskDetailCardParts") < at("const qaSide = "));
    assert!(at("function loadGateReport") < at("const qaSide = "));
    assert!(at(".side-strip {") < at(".wk-qa-layers {"));
    assert!(at(".wk-qa-layers {") < at("@keyframes mo-from-right"));
    // Whenever the strip goes away it tells the open panel, and the callers do not guess whether it has loaded.
    assert!(!UI_HTML.contains("typeof qaSideShut"));
    assert!(!UI_HTML.contains("typeof qaSideFollow"));
    assert!(UI_HTML.contains("sideToolsSync();"));
    assert!(UI_HTML.contains("sideToolsFollow();"));
    // The numbers the stylesheet and the script share are written once.
    assert!(!UI_HTML.contains("--wk-qa-w"));
    assert!(!UI_HTML.contains("calc(100cqw - 240px)"));
}

#[test]
fn the_page_shows_a_tasks_read_through_in_the_middle() {
    // The tabs and the read-through are one each: a second copy would be a second place to type into.
    for id in [
        "id=\"wk-mid-row\"",
        "id=\"wk-mid-lead\"",
        "id=\"wk-mid-tabs\"",
        "id=\"wk-term-pane\"",
        "id=\"task-read\"",
        "id=\"task-read-index\"",
        "id=\"task-read-body\"",
        "id=\"task-read-band\"",
        "id=\"task-read-content\"",
    ] {
        assert_eq!(UI_HTML.matches(id).count(), 1, "{id}");
    }
    // The row is always shown: its lead holds the sidebar's toggle, and only the tabs go away for what is not a review request.
    assert!(!UI_HTML.contains("id=\"wk-mid-row\" hidden"));
    assert_eq!(UI_HTML.matches("id=\"rail-toggle\"").count(), 1);
    let (lead, toggle, tabs) = (
        UI_HTML.find("id=\"wk-mid-lead\"").unwrap(),
        UI_HTML.find("id=\"rail-toggle\"").unwrap(),
        UI_HTML.find("id=\"wk-mid-tabs\"").unwrap(),
    );
    assert!(
        lead < toggle && toggle < tabs,
        "the toggle goes in the lead, before the tabs"
    );
    assert!(UI_HTML.contains(".wk-mid-tabs[hidden] { display: none; }"));
    for function in [
        "function taskReadHeadMode(",
        "function ownReadLineText(",
        "function taskReadGroups(",
        "function taskReaderHeadHtml(",
        "function taskReadShown(",
        "function taskReadRefresh(",
        "function taskReadAsk(",
        "function taskReadFollow(",
        "function openOwnReadDialog(",
        "function ownReadDialogSync(",
        "function prDialogPaint(",
        "function prShown(",
        "function prSaveSettled(",
        "function taskReadHand(",
        "function prSendOpen(",
        "function prSendSync(",
        "function prRecOf(",
        "function markIndexCurrent(",
        "function scrollToCard(",
        "function keepReadingPlace(",
        "function syncReaderTerm(",
        "function showMidTabs(",
        "function drawReadMiddle(",
        "function drawReaderTerm(",
        "function renderPrRead(",
        "function renderPrPanel(",
    ] {
        assert_eq!(UI_HTML.matches(function).count(), 1, "{function}");
    }
    // What a later change builds on. The dialog that sends the comments is one, and the column of drafts is gone.
    for piece in [
        "data-drafts=\"off\"",
        "id=\"review-send-dialog\"",
        "const prSend = {",
        "let pendingOwnRead = null",
        "data-own-read=",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    assert_eq!(UI_HTML.matches("id=\"review-send-dialog\"").count(), 1);
    for gone in [
        "OWN_HOOKS",
        "id=\"tp-read-drafts\"",
        "function prDraftsHtml(",
        "function prDrawDrafts(",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The scripts share one scope and run in order: the pure half after the diff's, the page's half after the diff's page half and
    // before the entry point, which draws the first screen.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("function prParseDiff(") < at("function taskReadHeadMode("));
    assert!(at("function taskReadHeadMode(") < at("function prShown("));
    assert!(at("function prdGoto(") < at("function taskReadShown("));
    assert!(at("function taskReadShown(") < at("function setView("));
    // The send dialog's script comes after the hand-over it calls and before the entry point that draws the first screen.
    assert!(at("function taskReadHand(") < at("const prSend = {"));
    assert!(at("const prSend = {") < at("function setView("));
    // The tabs are above the head of the middle, and the read-through is beside the terminal's pane, not inside it.
    assert!(at("id=\"wk-mid-row\"") < at("id=\"wk-term-head\""));
    assert!(at("id=\"wk-term-pane\"") < at("id=\"task-read\""));
    let pane = at("id=\"wk-term-pane\"");
    let read = at("id=\"task-read\"");
    assert!(!UI_HTML[pane..read].contains("</section>"));
    // What is laid over the terminal is one each, inside the pane and beside the host, not in it: the terminal clears its host.
    for id in ["id=\"wk-term-ask\"", "id=\"wk-term-fabs\""] {
        assert_eq!(UI_HTML.matches(id).count(), 1, "{id}");
        assert!(pane < at(id) && at(id) < read, "{id}");
        assert!(at("id=\"wk-term-host\"") < at(id), "{id}");
    }
    assert!(at(".prd-stale {") < at(".wk-mid-row {"));
    // A review request's read-through is one view with no tabs: nothing names a tab, and the read-through is not a tab's panel.
    assert!(!UI_HTML.contains("wk-mid-tab-pr-"));
    assert!(!UI_HTML.contains("id=\"task-read\" role=\"tabpanel\""));
}

#[test]
fn the_task_panel_has_the_tabs_and_the_full_view_is_gone() {
    for piece in [
        "const PANES = ['detail', 'term', 'review', 'check', 'history']",
        "id=\"tp-tabs\"",
        "m3-segmented-tabs",
        "タスクサマリ",
        "コードレビュー",
        "動作確認",
        "function drawTaskPane",
        "function showPanelTab",
        "function openTask(",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The task's own full view was retired into these tabs.
    for gone in [
        "renderTaskView",
        "backToBoard",
        "redrawTaskView",
        "id=\"task-view\"",
        "view === 'task'",
        "view !== 'task'",
        "taskView",
        "TASK_TABS",
        "#task-view",
        "with-rail",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The panel's decision buttons go through `decideAct`; `bindDecide` would bind `data-ide` a
    // second time next to the panel's own delegated handler.
    let panel = include_str!("../../ui/task-panel.js");
    assert!(panel.contains("decideAct("));
    assert!(!panel.contains("bindDecide("));
}

#[test]
fn a_session_opens_in_the_panel_and_the_sessions_tab_is_gone() {
    for piece in [
        "SESS_REF = 'session:'",
        "function boardOfSession",
        "mountSessionTerminal(",
        "function openSessionRef",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    for gone in [
        "term-overlay",
        "openTerminalOverlay",
        "closeTerminalOverlay",
        // The tab and everything that drew its list.
        "id=\"sessions-view\"",
        "id=\"tab-sessions\"",
        "id=\"sess-groups\"",
        "data-tab=\"sessions\"",
        "function sessionTree",
        "function sessionGroups",
        "function renderSessionsView",
        "function patchSessionList",
        "function showSessions",
        "sessionsFolded:",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The script uses what `terminal.js` and `actions.js` define, and `main.js` calls it.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("function mountSessionTerminal") < at("function sessionState"));
    assert!(at("function sessionState") < at("setInterval(slowTick"));
}

#[test]
fn the_page_wires_no_inline_handlers() {
    // A name in an attribute string only fails when clicked; the table is checked in one place.
    for attr in ["onclick=\"", "onchange=\"", "oninput=\"", "onsubmit=\""] {
        assert!(!UI_HTML.contains(attr), "{attr}");
    }
    assert_eq!(UI_HTML.matches("const ACTIONS = {").count(), 1);
    let table = UI_HTML.split("const ACTIONS = {").nth(1).unwrap();
    let table = &table[..table.find("\n};").unwrap()];
    let keys: Vec<&str> = table
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .map(|l| l.split(':').next().unwrap().trim().trim_matches('\''))
        .collect();
    assert!(!keys.is_empty());
    let keys_set: BTreeSet<&str> = keys.iter().copied().collect();
    assert_eq!(keys.len(), keys_set.len(), "a key twice");
    let used: BTreeSet<&str> = UI_HTML
        .split("data-action=\"")
        .skip(1)
        .map(|s| &s[..s.find('"').unwrap()])
        .collect();
    assert_eq!(keys_set, used);
}

#[test]
fn the_hub_terminal_bar_leads_with_the_reset() {
    assert!(UI_HTML.contains("function hubResetButton"));
    let helper = UI_HTML.split("function hubResetButton").nth(1).unwrap();
    let helper = &helper[..helper.find("\nfunction ").unwrap()];
    assert!(helper.contains("s.kind === 'hub'"));
    assert!(helper.contains("hubRunWhy(h, true) || hubWaitWhy(h)"));
    let buttons = UI_HTML.split("function sessionButtons").nth(1).unwrap();
    let buttons = &buttons[..buttons.find("\n\u{7d}\n").unwrap()];
    assert!(buttons.contains("hubResetButton(s)"));
    let bar = UI_HTML.split("function termBarHtml").nth(1).unwrap();
    let bar = &bar[..bar.find("\n\u{7d}\n").unwrap()];
    let gap = bar.find("tp-bar-gap").unwrap();
    assert!(bar.contains("const reset = hubResetButton(s);"));
    let reset = bar.find("actionButtonHtml(reset)").unwrap();
    let again = bar.find("data-tp-reconnect").unwrap();
    let acts = bar.find("sessionButtons(s).bar").unwrap();
    assert!(gap < reset && reset < again && again < acts);
}

#[test]
fn the_session_actions_and_dialogs_stay() {
    for piece in [
        "id=\"sess-notice\"",
        "id=\"cleanup-dialog\"",
        "hub-reset",
        "function hubReset",
        "id=\"hub-stop-icon\"",
        "function hubRestart",
        "function sessRestart",
        "id=\"sess-restart-dialog\"",
        "セッションを再起動",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The notice is in the flow above whichever view is on, not inside one of them.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("id=\"sess-notice\"") < at("<main>"));
}

#[test]
fn a_session_is_named_by_its_title_and_not_by_the_tabs() {
    for piece in [
        "function sessionTitle",
        "function hubTitle",
        "function sessionTip",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The tab's title is for the tooltip: it does not stand in for the task's.
    assert!(!UI_HTML.contains("if (s.title) return s.title"));
}

#[test]
fn the_tab_title_names_the_board() {
    for piece in [
        "function boardTitle",
        "function pageHub",
        "+ boardTitle()",
        "— adj`",
        "'すべて — adj'",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    assert!(!UI_HTML.contains("+ 'adj';"));
}

#[test]
fn a_session_with_no_task_opens_in_the_task_panel() {
    for piece in [
        "const SESS_REF = 'session:'",
        "const sessOfRef",
        "function panelRefOf",
        "function sessDetailHtml",
        "function sessPanelHeadHtml",
        "タスクのないセッション",
        "data-side-act=\"${act}\"",
        "sideBtn('link-new'",
        "owned ? owned.id : SESS_REF + s.id",
        "function boardApi",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The Sessions view has no terminal area or sidebar of its own any more.
    for gone in [
        "id=\"sess-term-host\"",
        "id=\"sess-side\"",
        "id=\"sess-context\"",
        "function mountSelected",
        "function renderSessionSidebar",
        "sess-term-open",
        "`&session=$\u{7b}",
        "heldBySessions",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The panel's detail is defined before `main.js` starts polling.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("function sessDetailHtml") < at("setInterval(slowTick"));
}

#[test]
fn the_hub_panel_can_start_and_link_sessions() {
    for piece in [
        "data-tp-hub=\"${act}\"",
        "addBtn('add-session'",
        "addBtn('add-parent-hub'",
        "case 'add-session': return openStartDialog();",
        "case 'add-parent-hub': return openHubKeyDialog();",
        "id=\"hubkey-dialog\"",
        "id=\"start-dialog\"",
        "id=\"link-dialog\"",
        "function proposeName",
        "function worktreeNameProblem",
        "function sessionPendingRows",
        "function openLinkDialog",
        "起動を依頼中",
        "function idleWorktreesHtml",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The + menu of the セッション tab is gone with it.
    for gone in [
        "id=\"sess-add\"",
        "id=\"sess-add-menu\"",
        "function renderAddMenu",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The script that draws the panel calls into the one that knows the pending rows, which
    // is defined after it and before `main.js` starts polling.
    let at = |piece: &str| UI_HTML.find(piece).unwrap();
    assert!(at("function sessDetailHtml") < at("function sessionPendingRows"));
    assert!(at("function sessionPendingRows") < at("setInterval(slowTick"));
}

#[test]
fn a_session_with_no_task_is_a_card_on_the_agent_board() {
    for piece in [
        "function sessionCard",
        "data-sess-link=",
        "タスクなし",
        "lastOutputText(s)",
        "count: shown.length + bareIn.length",
        "!tasks.length && !bare.length",
        // The list draws such a session as a row too, so the default view does not hide it.
        "function sessionRow",
        "<span class=\"card-worker-cmd\">${esc(agentText(s))}</span>",
        ".session-card .card-worker-status { flex-wrap: wrap; }",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // Pressing the card opens its terminal beside the board, so it has no terminal button of its own.
    for gone in ["function ghostEl", ".card.ghost", "data-sess-open="] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
}

fn request(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
    Request {
        method: method.to_string(),
        path: path.to_string(),
        query: match path.split_once("?token=") {
            Some((_, token)) => vec![("token".to_string(), token.to_string())],
            None => Vec::new(),
        },
        headers: headers
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        body: Vec::new(),
    }
}

fn parsed(method: &str, path: &str) -> Result<Option<Route>, String> {
    Route::parse(&request(method, path, &[]))
}

#[test]
fn a_board_path_names_one_slug() {
    assert_eq!(
        split_board_path("/b/acme-x-1/api/state"),
        Some(("acme-x-1", "/api/state"))
    );
    assert_eq!(split_board_path("/b/acme-x-1"), Some(("acme-x-1", "/")));
    assert_eq!(split_board_path("/b/acme-x-1/"), Some(("acme-x-1", "/")));
    for refused in [
        "/b//x",
        "/b/../x",
        "/b/ACME/",
        "/b/",
        "/api/state",
        "/board/x",
    ] {
        assert_eq!(split_board_path(refused), None, "{refused}");
    }
}

#[test]
fn a_post_to_a_board_path_needs_the_same_origin() {
    let path = "/b/acme-x-1/api/tasks";
    let with = |origin: Option<&str>| {
        let mut headers = vec![("X-Adjutant-Token", "t")];
        headers.extend(origin.map(|o| ("Origin", o)));
        refuse("t", 4577, &request("POST", path, &headers))
    };
    assert_eq!(with(Some("http://127.0.0.1:4577")), None);
    assert_eq!(with(Some("http://localhost:4577")), None);
    assert_eq!(
        with(Some("http://127.0.0.1:9999")),
        Some((403, "cross-origin request"))
    );
    assert_eq!(
        with(Some("https://example.com")),
        Some((403, "cross-origin request"))
    );
    assert_eq!(with(None), Some((403, "no Origin header")));
}

#[test]
fn a_hub_route_names_an_id_and_an_action() {
    fn route(path: &str) -> Option<(String, HubAction)> {
        match parsed("POST", path) {
            Ok(Some(Route::Hub(id, action))) => Some((id, action)),
            _ => None,
        }
    }
    assert_eq!(
        route("/api/hubs/hub/start"),
        Some(("hub".into(), HubAction::Start))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/stop"),
        Some(("hub-wid-957".into(), HubAction::Stop))
    );
    // As `encodeURIComponent` sends them.
    assert_eq!(
        route("/api/hubs/hub-foo%2Fbar/start"),
        Some(("hub-foo/bar".into(), HubAction::Start))
    );
    assert_eq!(
        route("/api/hubs/hub-%E8%A6%AA%20%E3%82%AD%E3%83%BC/stop"),
        Some(("hub-親 キー".into(), HubAction::Stop))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/close"),
        Some(("hub-wid-957".into(), HubAction::Close))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/reset"),
        Some(("hub-wid-957".into(), HubAction::Reset))
    );
    assert_eq!(
        route("/api/hubs/hub-wid-957/restart"),
        Some(("hub-wid-957".into(), HubAction::Restart))
    );
    assert_eq!(
        route("/api/hubs/a+b/start"),
        Some(("a+b".into(), HubAction::Start))
    );
    // An encoding that is wrong is the caller's mistake to be told, not another route.
    for bad in [
        "/api/hubs/hub-%zz/start",
        "/api/hubs/hub-%2/start",
        "/api/hubs/%FF/start",
    ] {
        assert!(parsed("POST", bad).is_err(), "{bad}");
    }
    for refused in [
        "/api/hubs/hub/rewind",
        "/api/hubs//start",
        "/api/hubs/a/b/start",
        "/api/hubs/hub",
    ] {
        assert_eq!(parsed("POST", refused), Ok(None), "{refused}");
    }
    assert_eq!(
        parsed("POST", "/api/tasks/hub/start"),
        Ok(Some(Route::UpdateTask("start".into())))
    );
    // The hub actions are posts.
    assert_eq!(parsed("GET", "/api/hubs/hub/start"), Ok(None));
}

#[test]
fn the_page_places_a_pr_by_its_turn_and_says_when_the_poll_has_stopped() {
    for piece in [
        "t.waitsOnPerson ? 'prreview'",
        "'other-reviewer': ['レビュー待ち（他の人）'",
        "changes: ['修正の依頼あり'",
        "merge: ['マージ待ち'",
        "'ci-failed': ['CI 失敗'",
        "closed: ['閉じられた'",
        "PR の自動確認が止まっています",
        "title=\"PR の状態を読み直す\"",
    ] {
        assert!(UI_HTML.contains(piece), "the page lacks {piece}");
    }
}

/// The body of one table of the page: what lies between `open` and the first `close` after it.
fn page_table(open: &str, close: &str) -> &'static str {
    assert_eq!(UI_HTML.matches(open).count(), 1, "{open}");
    let body = &UI_HTML[UI_HTML.find(open).unwrap() + open.len()..];
    &body[..body
        .find(close)
        .unwrap_or_else(|| panic!("{open} has no {close}"))]
}

/// Whether `body` has `name` as a key, `name:` or `'name':`, and not as the end of a longer word.
fn has_key(body: &str, name: &str) -> bool {
    body.contains(&format!("'{name}':"))
        || body.match_indices(&format!("{name}:")).any(|(i, _)| {
            body[..i]
                .chars()
                .last()
                .is_none_or(|c| !(c.is_alphanumeric() || "_-'".contains(c)))
        })
}

fn serde_name(v: impl serde::Serialize) -> String {
    serde_json::to_value(v)
        .unwrap()
        .as_str()
        .unwrap()
        .to_string()
}

/// Every variant of an enum, as an array beside a `match` over the same list with no wildcard
/// arm: a new variant does not compile until it is listed.
macro_rules! every {
    ($ty:ident: $($variant:ident),+ $(,)?) => {{
        let _ = |v: $ty| match v {
            $($ty::$variant => {})+
        };
        [$($ty::$variant),+]
    }};
}

/// Fails with every one of `names` the page's `const {table} = {` has no key for.
#[track_caller]
fn assert_words(table: &str, names: impl IntoIterator<Item = impl AsRef<str>>) {
    let body = page_table(&format!("const {table} = {{"), "};");
    let missing: Vec<String> = names
        .into_iter()
        .filter(|name| !has_key(body, name.as_ref()))
        .map(|name| name.as_ref().to_string())
        .collect();
    assert!(missing.is_empty(), "{table} has no {}", missing.join(", "));
}

// Not checked here:
// - JULES_LABEL, PR_STATES: no server enum matches what is sent.
// - PR_LEVEL: only old records have it.
// - STACK_PR_ICON: the same as PR_STATES.
// - PRD_CAT_TAB, and the session state tables (STATE_LABEL, ROW_LABEL, WORK_GLYPH,
//   WORK_HUB_WORD): the page derives the value itself.
// - PRD_ANN_LABEL: the page maps an unknown value on purpose.
// - RATE_POOLS: the server writes the pool names as literals (board/view/rate_limits.rs), so
//   there is no list to read.
// - DECISION_LABEL_OF_KIND, TAB_OF_KIND: partial on purpose, a miss falls back to the general one.
// - TASK_HAND_WHY, TASK_READ_WHY, MV_REASONS: a miss shows the server's own sentence.
// - WORK_AGENT_TONE: a colour, neutral for an agent the page does not know.
// - TERMINAL_ENDS: close codes, checked by src/ui/tests/terminal-ends.test.js.

#[test]
fn the_page_has_a_word_for_every_value_the_server_sends() {
    use crate::board::view::{HumanCol, Progress};
    use crate::registry::AgentStatus;
    use crate::task::{DoneWhen, StopAt};

    assert_words("PHASE_LABEL", crate::registry::PHASES);
    assert_words("AGENT_COL_OF_PHASE", crate::registry::PHASES);
    assert_words("PC_X_KIND_LABEL", crate::mail::MESSAGE_KINDS);
    // Listed by hand, as `every!` cannot take a tuple variant. `Other` is a newer binary's word,
    // which the page maps to "unknown" on purpose.
    let statuses = [
        AgentStatus::Idle,
        AgentStatus::Running,
        AgentStatus::Waiting,
        AgentStatus::Done,
        AgentStatus::Failed,
    ];
    let _ = |s: AgentStatus| match s {
        AgentStatus::Idle
        | AgentStatus::Running
        | AgentStatus::Waiting
        | AgentStatus::Done
        | AgentStatus::Failed
        | AgentStatus::Other(_) => {}
    };
    assert_words("AGENT_STATES", statuses.iter().map(AgentStatus::as_str));
    let progress = every!(Progress: Merged, Done, Pr, Working, NotStarted);
    assert_words("WORK_PROGRESS", progress.map(serde_name));
    let columns = every!(HumanCol: Dispatch, Plan, Diff, Verify, PrReview, Question);
    assert_words("HUMAN_LABEL", columns.map(serde_name));
    assert_words("PARK_REASON_LABEL", crate::task::PARK_REASONS);
    let stops = every!(StopAt: Plan, Diff, All, Nothing, PlanOnly);
    assert_words("STOP_AT", stops.map(serde_name));
    let done = every!(DoneWhen: ReportOnly, Verify, Pr, Review);
    assert_words("DONE_WHEN", done.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_pr_turn() {
    use crate::task::PrTurn;

    let turns = every!(
        PrTurn: Draft, Unrequested, OtherReviewer, Checks, Changes, Merge, CiFailed, Merged,
        Closed,
    );
    assert_words("WORK_PR_MOVED", turns.map(serde_name));
    // A PR nobody was asked to review has no pill of its own, by design.
    let pilled = turns.into_iter().filter(|t| *t != PrTurn::Unrequested);
    assert_words("PR_TURN", pilled.map(serde_name));
    // These tables speak only of a turn that waits on the person.
    let persons: Vec<String> = turns
        .into_iter()
        .filter(|t| t.persons())
        .map(serde_name)
        .collect();
    for table in ["PR_TURN_WAIT", "WORK_PR_NOW", "WORK_PR_WORDS"] {
        assert_words(table, &persons);
    }
}

#[test]
fn the_page_has_a_word_for_every_gate_value() {
    use crate::gate::Outcome as FindingOutcome;
    use crate::gate::{CLOSED, Kind, StopRule, TERMINAL};

    let kinds = every!(Kind: Plan, Diff, Verify, Dispatch, Issue, Question, Result, Relay);
    // Gates are sent through serde, and the work document's waits through `as_str`.
    assert_eq!(kinds.map(serde_name), kinds.map(Kind::as_str));
    for table in [
        "KINDS",
        "WAIT_OF_KIND",
        "WORK_GATE_WAIT",
        "QUESTION_ASK_OF_KIND",
        "QC_PRIMARY_OF_KIND",
    ] {
        assert_words(table, kinds.map(serde_name));
    }
    // A question is answered, not sent back.
    let sent_back = kinds.into_iter().filter(|k| *k != Kind::Question);
    assert_words("QC_SENDBACK_OF_KIND", sent_back.map(serde_name));

    let options: BTreeSet<String> = kinds.into_iter().flat_map(Kind::default_options).collect();
    // A button table without an option draws no button for it.
    for table in ["DECISION_LABEL", "BUTTONS", "BUTTON"] {
        assert_words(table, &options);
    }
    // What was answered is also a chosen proposal, or a gate closed without the board.
    let decided = options
        .iter()
        .map(String::as_str)
        .chain(["choice", CLOSED, TERMINAL]);
    assert_words("DECISION", decided);

    let rules = every!(StopRule: RoundLimit, VerifyFailed, ManualCheck, Unsure, StopAt);
    assert_words("STOP_RULE", rules.map(serde_name));
    let outcomes = every!(FindingOutcome: Open, Fixed, Declined);
    assert_words("OUTCOME", outcomes.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_watch_value() {
    use crate::watch::{FailReason, WaitingState, WatchState};

    let states = every!(WatchState: Running, Stopped, Pending);
    assert_words("WATCH_STATUS", states.map(serde_name));
    let reasons = every!(
        FailReason: Fetch, BotAuthor, NoAuthor, BotEditor, Closed, NoCommentAuthor,
        TooManyComments, ClaimedElsewhere, NoWriteAccess, PermissionLookup,
    );
    assert_words("WATCH_CHECK_REASON", reasons.map(serde_name));
    let waiting = every!(WaitingState: Undecided, Unjudged, Taken, Starting);
    assert_words("WATCH_WAITING", waiting.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_review_value() {
    use crate::others::State as OthersState;
    use crate::others::{Category, DoneReason, ReadOutcome, ReviewState};

    // The `serde(other)` values left out below stand for what a newer binary wrote: this one
    // never produces them.
    let states = every!(
        OthersState: Requested, AiReading, AiReady, Pushed, WaitingOnAuthor, Done, Unknown,
    );
    let states = states.into_iter().filter(|s| *s != OthersState::Unknown);
    assert_words("OTHERS_STATE", states.map(serde_name));
    let done = every!(DoneReason: Approved, Merged, Closed, Withdrawn, Unknown);
    let done = done.into_iter().filter(|r| *r != DoneReason::Unknown);
    assert_words("OTHERS_DONE_WORD", done.map(serde_name));
    let reviews = every!(ReviewState: Approved, ChangesRequested, Commented, Requested, Other);
    let reviews = reviews.into_iter().filter(|r| *r != ReviewState::Other);
    assert_words("PR_REVIEW_STATE", reviews.map(serde_name));
    let categories = every!(Category: Logic, Ui, Doc, Test, Resource);
    assert_words("PR_CATEGORY", categories.map(serde_name));
    let outcomes = every!(ReadOutcome: Addressed, Replied, Untouched);
    assert_words("PR_SINCE_STATUS", outcomes.map(serde_name));
}

#[test]
fn the_page_has_a_word_for_every_check_and_persona_mark() {
    use crate::board::CheckId;

    let checks = every!(CheckId: Config, Tmux, TmuxVersion, Gh, GhAuth, Mcp);
    for table in ["SC_LABELS", "EG_LABELS"] {
        assert_words(table, checks.map(|c| c.wire()));
    }
    assert_words("PERSONA_SHAPES", crate::registry::SHAPES);
    assert_words("PERSONA_COLORS", crate::registry::COLORS);
}

#[test]
fn the_page_parks_a_task_from_one_dialog_and_wires_it_without_inline_handlers() {
    for piece in [
        "id=\"park-dialog\"",
        "aria-labelledby=\"park-title\"",
        "data-park-task=",
        "data-park-off",
        "置くのをやめる",
        "function setPark",
        "function parkClick",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    assert!(!UI_HTML.contains("onclick=\"openParkDialog"));
}

#[test]
fn the_page_paths_are_the_page_and_nothing_under_them() {
    for path in ["/", "/index.html", "/review"] {
        assert_eq!(parsed("GET", path), Ok(Some(Route::Page)), "{path}");
    }
    for path in ["/api/boards", "/review/x", "/b/x/"] {
        assert_eq!(parsed("GET", path), Ok(None), "{path}");
    }
    assert!(matches!(
        parsed("GET", "/api/state"),
        Ok(Some(Route::State { .. }))
    ));
}

#[test]
fn the_sidebar_lists_boards_and_has_no_hub_footer() {
    for piece in [
        "id=\"board-rows\"",
        "function renderBoardRows",
        "function parseUrl",
        "function urlOf",
        "history.pushState",
        "popstate",
        "function mergeStates",
        "id=\"f-board\"",
        "'?token='",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    for piece in ["id=\"hub-rows\"", "自律 hub", "function renderHubRows"] {
        assert!(!UI_HTML.contains(piece), "{piece}");
    }
    // The sidebar keeps the number of 新着, and the rail's レビュー the PRs waiting on you: no 要対応
    // queue, no gate count, and no 「あなたの確認待ち」 badge on a board's row.
    for gone in [
        "id=\"gate-count\"",
        "function renderGateCount",
        "mini-badge",
        "id=\"sessions-waiting\"",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    assert!(UI_HTML.contains("id=\"work-new-count\""));
}

const TOKEN: &str = "s3cret";
const PORT: u16 = 4577;

#[test]
fn the_page_opens_with_the_token_in_the_url() {
    let req = request("GET", "/?token=s3cret", &[]);
    assert_eq!(refuse(TOKEN, PORT, &req), None);
}

#[test]
fn no_token_is_refused() {
    let req = request("GET", "/", &[]);
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((403, "bad or missing token"))
    );
}

#[test]
fn a_wrong_token_is_refused() {
    let req = request("GET", "/?token=guess", &[]);
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((403, "bad or missing token"))
    );
}

/// The page's own calls carry the token in a header, which is also the half of the
/// CSRF defence a cross-site form cannot reproduce.
#[test]
fn a_post_from_our_own_page_is_allowed() {
    let req = request(
        "POST",
        "/api/tasks",
        &[
            ("X-Adjutant-Token", TOKEN),
            ("Origin", "http://127.0.0.1:4577"),
        ],
    );
    assert_eq!(refuse(TOKEN, PORT, &req), None);
}

/// The attack this exists for: a page on another site knows the token (it leaked
/// through a log, a screenshot, a shell history) and submits a form. It cannot set the
/// header, so it dies here even holding the secret.
#[test]
fn a_post_carrying_the_token_only_in_the_url_is_refused() {
    let req = request(
        "POST",
        "/api/tasks?token=s3cret",
        &[("Origin", "https://evil.example")],
    );
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((
            403,
            "state-changing requests must send the token as a header"
        ))
    );
}

#[test]
fn a_post_from_another_origin_is_refused() {
    let req = request(
        "POST",
        "/api/tasks",
        &[
            ("X-Adjutant-Token", TOKEN),
            ("Origin", "https://evil.example"),
        ],
    );
    assert_eq!(
        refuse(TOKEN, PORT, &req),
        Some((403, "cross-origin request"))
    );
}

/// A non-browser client (curl, a script) sends no `Origin`. It is refused for the
/// state-changing routes rather than trusted: there is no way to tell it from a
/// browser that stripped the header.
#[test]
fn a_post_with_no_origin_is_refused() {
    let req = request("POST", "/api/tasks", &[("X-Adjutant-Token", TOKEN)]);
    assert_eq!(refuse(TOKEN, PORT, &req), Some((403, "no Origin header")));
}

#[test]
fn localhost_and_the_loopback_address_are_the_same_origin() {
    for origin in [
        "http://127.0.0.1:4577",
        "http://localhost:4577",
        "http://[::1]:4577",
    ] {
        assert!(is_own_origin(origin, PORT), "{origin}");
    }
    assert!(!is_own_origin("http://127.0.0.1:4578", PORT));
    assert!(!is_own_origin("https://127.0.0.1:4577", PORT));
    assert!(!is_own_origin("http://127.0.0.1:4577.evil.example", PORT));
}

/// Refused before the body is read, so a caller cannot make this process allocate a
/// gigabyte by saying it is about to send one.
#[test]
fn an_oversized_body_is_refused_before_the_token_is_even_checked() {
    let huge = (http::MAX_BODY + 1).to_string();
    let req = request("POST", "/api/tasks", &[("Content-Length", &huge)]);
    assert_eq!(refuse(TOKEN, PORT, &req), Some((413, "body too large")));
}

fn upgrade_headers(origin: Option<&str>) -> Vec<(&str, &str)> {
    let mut headers = vec![
        ("Connection", "Upgrade"),
        ("Upgrade", "websocket"),
        ("Sec-WebSocket-Version", "13"),
        ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
    ];
    headers.extend(origin.map(|o| ("Origin", o)));
    headers
}

#[test]
fn a_handshake_with_no_origin_is_refused_even_with_the_token() {
    let req = request(
        "GET",
        "/b/x/api/sessions/hub/terminal?token=s3cret",
        &upgrade_headers(None),
    );
    assert_eq!(refuse(TOKEN, PORT, &req), Some((403, "no Origin header")));
}

#[test]
fn a_handshake_from_another_site_is_refused() {
    for origin in [
        "http://evil.example",
        "http://127.0.0.1:4578",
        "https://127.0.0.1:4577",
        "null",
    ] {
        let req = request(
            "GET",
            "/b/x/api/sessions/hub/terminal?token=s3cret",
            &upgrade_headers(Some(origin)),
        );
        assert_eq!(
            refuse(TOKEN, PORT, &req),
            Some((403, "cross-origin request")),
            "{origin}"
        );
    }
}

#[test]
fn a_handshake_needs_the_token_however_good_its_origin() {
    for path in [
        "/b/x/api/sessions/hub/terminal",
        "/b/x/api/sessions/hub/terminal?token=guess",
    ] {
        let req = request("GET", path, &upgrade_headers(Some("http://127.0.0.1:4577")));
        assert_eq!(
            refuse(TOKEN, PORT, &req),
            Some((403, "bad or missing token")),
            "{path}"
        );
    }
}

/// A browser cannot set headers on a WebSocket, so the token rides in the URL.
#[test]
fn a_handshake_from_the_boards_own_origin_may_carry_the_token_in_the_url() {
    for origin in ["http://127.0.0.1:4577", "http://localhost:4577"] {
        let req = request(
            "GET",
            "/b/x/api/sessions/hub/terminal?token=s3cret",
            &upgrade_headers(Some(origin)),
        );
        assert_eq!(refuse(TOKEN, PORT, &req), None, "{origin}");
    }
}

/// The origin rule is for handshakes: the page and its polling GETs are as they were.
#[test]
fn a_plain_get_is_still_asked_for_no_origin() {
    let req = request("GET", "/b/x/api/state?token=s3cret", &[]);
    assert_eq!(refuse(TOKEN, PORT, &req), None);
}

#[test]
fn a_terminal_route_names_a_session_id() {
    fn id(path: &str) -> Option<String> {
        match parsed("GET", path) {
            Ok(Some(Route::Terminal(id))) => Some(id),
            _ => None,
        }
    }
    assert_eq!(id("/api/sessions/hub/terminal"), Some("hub".into()));
    assert_eq!(
        id("/api/sessions/worker-widget/terminal"),
        Some("worker-widget".into())
    );
    // As `encodeURIComponent` sends a hub id with a slash or a space in it.
    assert_eq!(
        id("/api/sessions/hub-foo%2Fbar/terminal"),
        Some("hub-foo/bar".into())
    );
    assert_eq!(
        id("/api/sessions/hub-%E8%A6%AA%20%E3%82%AD%E3%83%BC/terminal"),
        Some("hub-親 キー".into())
    );
    for bad in [
        "/api/sessions/hub-%zz/terminal",
        "/api/sessions/%FF/terminal",
    ] {
        assert!(parsed("GET", bad).is_err(), "{bad}");
    }
    for other in [
        "/api/sessions//terminal",
        "/api/sessions/a/b/terminal",
        "/api/sessions/hub",
        "/api/sessions/hub/terminal/x",
        "/api/hubs/hub/terminal",
        "/terminal",
    ] {
        assert_eq!(parsed("GET", other), Ok(None), "{other}");
    }
    assert_eq!(parsed("GET", "/"), Ok(Some(Route::Page)));
    // Any method: the handshake never looked at it.
    assert!(matches!(
        parsed("POST", "/api/sessions/hub/terminal"),
        Ok(Some(Route::Terminal(_)))
    ));
}

#[test]
fn a_session_route_names_a_session_id_and_an_action() {
    fn method(action: &str) -> &'static str {
        if matches!(action, "git" | "message" | "talk" | "markdown") {
            "GET"
        } else {
            "POST"
        }
    }
    fn route(id: String, action: &str) -> Route {
        match action {
            "link" => Route::LinkSession(id),
            "git" => Route::SessionGit(id),
            "message" => Route::SessionMessage(id),
            "talk" => Route::SessionTalk(id),
            "markdown" => Route::SessionMarkdown(id),
            "resume" => Route::Session(id, SessionAction::Resume),
            "restart" => Route::Session(id, SessionAction::Restart),
            "open" => Route::Session(id, SessionAction::Open),
            "checkpoint-close" => Route::Session(id, SessionAction::CheckpointClose),
            "start-from-checkpoint" => Route::Session(id, SessionAction::StartFromCheckpoint),
            "keep" => Route::KeepSession(id),
            "prompt" => Route::AnswerPrompt(id),
            _ => Route::Session(id, SessionAction::CleanUp),
        }
    }
    for action in [
        "link",
        "git",
        "message",
        "talk",
        "markdown",
        "resume",
        "restart",
        "open",
        "cleanup",
        "keep",
        "prompt",
        "checkpoint-close",
        "start-from-checkpoint",
    ] {
        let method = method(action);
        assert_eq!(
            parsed(method, &format!("/api/sessions/worker-x/{action}")),
            Ok(Some(route("worker-x".into(), action))),
            "{action}"
        );
        // As `encodeURIComponent` sends an id with a slash or a space in it.
        assert_eq!(
            parsed(method, &format!("/api/sessions/worker-a%2Fb%20c/{action}")),
            Ok(Some(route("worker-a/b c".into(), action))),
            "{action}"
        );
        assert!(
            parsed(method, &format!("/api/sessions/%FF/{action}")).is_err(),
            "{action}"
        );
        for other in [
            format!("/api/sessions//{action}"),
            format!("/api/sessions/a/b/{action}"),
            format!("/api/sessions/worker-x/{action}/x"),
        ] {
            for method in ["GET", "POST"] {
                assert_eq!(parsed(method, &other), Ok(None), "{method} {other}");
            }
        }
        let task_path = format!("/api/tasks/x/{action}");
        assert_eq!(parsed("GET", &task_path), Ok(None), "{task_path}");
        assert_eq!(
            parsed("POST", &task_path),
            Ok(Some(Route::UpdateTask(action.into()))),
            "{task_path}"
        );
    }
    assert_eq!(parsed("GET", "/api/sessions"), Ok(None));
    assert_eq!(
        parsed("POST", "/api/sessions"),
        Ok(Some(Route::StartSession))
    );
    // An action is not another's route, and the terminal is not one of these.
    assert_eq!(parsed("POST", "/api/sessions/worker-x/git"), Ok(None));
    assert_eq!(parsed("POST", "/api/sessions/worker-x/message"), Ok(None));
    assert_eq!(parsed("POST", "/api/sessions/worker-x/talk"), Ok(None));
    assert_eq!(parsed("POST", "/api/sessions/worker-x/markdown"), Ok(None));
    assert_eq!(
        parsed("POST", "/api/sessions/worker-x/terminal"),
        Ok(Some(Route::Terminal("worker-x".into())))
    );
    assert_eq!(parsed("POST", "/api/sessions/worker-x/remove"), Ok(None));
}

#[test]
fn the_answered_gates_route_reads_a_number_of_days() {
    let days = |query: &[(&str, &str)]| {
        let mut req = request("GET", "/api/gates/answered", &[]);
        req.query = query
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Route::parse(&req)
    };
    assert_eq!(days(&[]), Ok(Some(Route::AnsweredGates { days: 7 })));
    assert_eq!(
        days(&[("days", "3")]),
        Ok(Some(Route::AnsweredGates { days: 3 }))
    );
    // Held to what the board reads, not refused.
    assert_eq!(
        days(&[("days", "0")]),
        Ok(Some(Route::AnsweredGates { days: 1 }))
    );
    assert_eq!(
        days(&[("days", "9999")]),
        Ok(Some(Route::AnsweredGates { days: 30 }))
    );
    // A word is a mistake to say, not the default.
    for bad in ["x", "", "-1", "1.5"] {
        assert!(days(&[("days", bad)]).is_err(), "{bad}");
    }
    // A gate id is still a gate id: only `report` follows it, and only GET reads this.
    assert_eq!(
        parsed("POST", "/api/gates/answered"),
        Ok(Some(Route::AnswerGate("answered".into())))
    );
    assert_eq!(
        parsed("GET", "/api/gates/g1/report"),
        Ok(Some(Route::GateReport("g1".into())))
    );
    assert_eq!(parsed("GET", "/api/gates/answered/x"), Ok(None));
}

#[test]
fn a_task_route_names_a_task_id() {
    assert_eq!(
        parsed("GET", "/api/tasks/t1/history"),
        Ok(Some(Route::TaskHistory("t1".into())))
    );
    for bad in ["/api/tasks//history", "/api/tasks/a/b/history"] {
        assert_eq!(parsed("GET", bad), Err("no such task".to_string()), "{bad}");
    }
    assert_eq!(parsed("GET", "/api/tasks/t1"), Ok(None));
    // The id is the segment as written, never decoded.
    assert_eq!(
        parsed("GET", "/api/tasks/a%2Fb/history"),
        Ok(Some(Route::TaskHistory("a%2Fb".into())))
    );
    assert_eq!(
        parsed("POST", "/api/tasks/a/b"),
        Ok(Some(Route::UpdateTask("b".into())))
    );
    assert_eq!(
        parsed("POST", "/api/worktrees/a/b"),
        Ok(Some(Route::Worktree("b".into())))
    );
}

#[test]
fn the_task_read_routes_come_before_the_task_update() {
    assert_eq!(
        parsed("GET", "/api/tasks/t1/ai"),
        Ok(Some(Route::TaskRead("t1".into())))
    );
    assert_eq!(
        parsed("POST", "/api/tasks/t1/ai"),
        Ok(Some(Route::AskTaskRead("t1".into())))
    );
    // The id is the segment as written, never decoded.
    assert_eq!(
        parsed("POST", "/api/tasks/a%2Fb/ai"),
        Ok(Some(Route::AskTaskRead("a%2Fb".into())))
    );
    // A task named `ai` is still updated at its own address, and has no read at one segment.
    assert_eq!(
        parsed("POST", "/api/tasks/ai"),
        Ok(Some(Route::UpdateTask("ai".into())))
    );
    assert_eq!(parsed("GET", "/api/tasks/ai"), Ok(None));
    assert_eq!(parsed("GET", "/api/tasks/t1/ai/x"), Ok(None));
    // Other methods are no route.
    assert_eq!(parsed("PUT", "/api/tasks/t1/ai"), Ok(None));
}

#[test]
fn the_task_read_routes_are_resident_only() {
    for method in ["GET", "POST"] {
        let route = parsed(method, "/api/tasks/t1/ai").unwrap().unwrap();
        assert!(route.resident_only(), "{method}");
    }
}

#[test]
fn the_hand_over_route_comes_before_the_task_update_and_is_resident_only() {
    let route = parsed("POST", "/api/tasks/t1/hand").unwrap().unwrap();
    assert_eq!(route, Route::HandToWorker("t1".into()));
    assert!(route.resident_only());
    // The id is the segment as written, never decoded.
    assert_eq!(
        parsed("POST", "/api/tasks/a%2Fb/hand"),
        Ok(Some(Route::HandToWorker("a%2Fb".into())))
    );
    // A task named `hand` is still updated at its own address.
    assert_eq!(
        parsed("POST", "/api/tasks/hand"),
        Ok(Some(Route::UpdateTask("hand".into())))
    );
    assert_eq!(parsed("GET", "/api/tasks/t1/hand"), Ok(None));
}

#[test]
fn each_refusal_to_hand_the_drafts_over_has_its_status_and_why() {
    use super::handlers::hand_status;
    use crate::board::review::HandRefused as R;
    use crate::gate::Kind;
    for (why, status, because) in [
        (R::NoTask, 404, None),
        (R::Nothing, 400, None),
        (R::NoPr, 409, Some("no-pr")),
        (R::PrChanged, 409, Some("pr-changed")),
        (R::PrDone, 409, Some("pr-done")),
        (R::NoRecord, 409, Some("no-record")),
        (R::NoWorker, 409, Some("no-worker")),
        (R::NoGate, 409, Some("no-gate")),
        (R::GateWaiting(Kind::Plan), 409, Some("gate-waiting")),
        (R::GateChanged, 409, Some("gate-changed")),
        (R::Busy, 409, Some("busy")),
        (R::Unreadable("x".into()), 500, None),
        (R::Failed("x".into()), 500, None),
    ] {
        assert_eq!(hand_status(&why), (status, because), "{why:?}");
    }
}

#[test]
fn only_the_resident_serves_what_reaches_outside_the_repository() {
    for (method, path) in [
        ("POST", "/api/sessions/x/resume"),
        ("POST", "/api/sessions/x/open"),
        ("POST", "/api/sessions/x/keep"),
        ("POST", "/api/sessions/x/prompt"),
        ("POST", "/api/hubs"),
        ("POST", "/api/hubs/x/start"),
        ("GET", "/api/sessions/x/terminal"),
        ("GET", "/api/emulators"),
        ("POST", "/api/emulators/launch"),
        ("POST", "/api/emulators/stop"),
        ("POST", "/api/emulators/dismiss"),
        ("GET", "/vendor/xterm.js"),
    ] {
        let route = parsed(method, path).unwrap().unwrap();
        assert!(route.resident_only(), "{path}");
    }
    for (method, path) in [
        ("GET", "/"),
        ("GET", "/api/state"),
        ("GET", "/api/tasks/t1/history"),
        ("GET", "/api/gates/answered"),
        ("POST", "/api/tasks"),
        ("POST", "/api/sessions"),
        ("POST", "/api/sessions/x/link"),
        ("GET", "/api/sessions/x/git"),
        ("GET", "/api/sessions/x/message"),
        ("GET", "/api/sessions/x/talk"),
        ("POST", "/api/hub/next"),
        ("POST", "/api/hub/wake"),
        ("POST", "/api/worktrees/focus"),
        ("POST", "/api/gates/g"),
    ] {
        let route = parsed(method, path).unwrap().unwrap();
        assert!(!route.resident_only(), "{path}");
    }
}

#[test]
fn the_terminal_assets_are_only_served_by_the_resident_server() {
    assert!(matches!(
        parsed("GET", "/vendor/xterm.js"),
        Ok(Some(r @ Route::Asset(..))) if r.resident_only()
    ));
    assert!(matches!(
        parsed("GET", "/vendor/xterm.css"),
        Ok(Some(r @ Route::Asset(..))) if r.resident_only()
    ));
    let (kind, js) = vendor_asset("/vendor/xterm.js").unwrap();
    assert!(kind.starts_with("text/javascript"));
    assert!(js.starts_with("/*! xterm.js - MIT License"));
    assert!(js.contains("Permission is hereby granted"));
    // The library and addons come in the one script, each defining its global.
    for global in ["Terminal", "FitAddon", "Unicode11Addon", "WebLinksAddon"] {
        assert!(js.contains(global), "{global}");
    }
    assert!(!js.contains("sourceMappingURL"));
    let (kind, css) = vendor_asset("/vendor/xterm.css").unwrap();
    assert!(kind.starts_with("text/css"));
    assert!(css.starts_with("/*! xterm.js - MIT License"));
    assert!(css.contains(".xterm"));
    assert!(vendor_asset("/vendor/other.js").is_none());
    assert_eq!(parsed("GET", "/vendor/other.js"), Ok(None));
}

/// The library is fetched by a page that opens a terminal, not carried by every page.
#[test]
fn the_page_does_not_carry_the_terminal_library() {
    assert!(!UI_HTML.contains("Permission is hereby granted"));
}

#[test]
fn the_views_register_themselves() {
    // `render` and `switchBoard` go through the views' table, never their functions or caches.
    fn body_of(head: &str) -> &'static str {
        assert_eq!(UI_HTML.matches(head).count(), 1, "{head}");
        let rest = UI_HTML.split(head).nth(1).unwrap();
        &rest[..rest.find("\n\u{7d}\n").unwrap()]
    }
    let bodies = [
        body_of("function render() {"),
        body_of("function switchBoard() {"),
    ];
    for name in [
        "renderColumns",
        "renderBoardRows",
        "renderBoardHead",
        "renderWorkView",
        "renderTaskPanel",
        "hideTaskPanelState",
        "disposeTermSlot",
        "sessView",
        "histories",
        "historyFailed",
        "openReplies",
    ] {
        for body in bodies {
            assert!(!body.contains(name), "{name}");
        }
    }
    assert_eq!(UI_HTML.matches("const VIEW_ORDER = [").count(), 1);
    let order = UI_HTML.split("const VIEW_ORDER = [").nth(1).unwrap();
    let order = &order[..order.find(']').unwrap()];
    let names: Vec<&str> = order
        .split(',')
        .map(|n| n.trim().trim_matches('\''))
        .filter(|n| !n.is_empty())
        .collect();
    assert_eq!(names.len(), 11);
    assert_eq!(
        names.iter().collect::<BTreeSet<_>>().len(),
        names.len(),
        "a name twice"
    );
    for name in &names {
        assert_eq!(
            UI_HTML.matches(&format!("registerView('{name}'")).count(),
            1,
            "{name}"
        );
    }
    // No registration outside the order (it would throw at load).
    assert_eq!(UI_HTML.matches("registerView('").count(), names.len());
}

#[test]
fn the_page_has_the_todo_entry_popover_and_view() {
    for piece in [
        "id=\"nav-todo\"",
        "data-action=\"todo\"",
        "id=\"todo-pop\"",
        "id=\"todo-list\"",
        "id=\"todo-view\"",
        "id=\"todo-count\"",
    ] {
        assert_eq!(UI_HTML.matches(piece).count(), 1, "{piece}");
    }
    // The list is made from the question card's pieces and the question sources, which are defined first.
    let at = |piece: &str| {
        assert_eq!(UI_HTML.matches(piece).count(), 1, "{piece}");
        UI_HTML.find(piece).unwrap()
    };
    assert!(at("function questionCardHtml") < at("function todoItems"));
    assert!(at("function todoItems") < at("function todoFollow"));
    assert!(at("function registerQuestionSource") < at("function todoFollow"));
    // The one place that narrows the TODO.
    assert_eq!(UI_HTML.matches("const todoInScope").count(), 1);
    // Review requests are the レビュー entry's, not the TODO's.
    assert!(!UI_HTML.contains("data-todo-pr-open"));
    assert!(!UI_HTML.contains("function todoPrCardHtml"));
}

#[test]
fn a_session_waiting_on_a_prompt_is_rung_for_and_opens_in_the_work_view() {
    assert!(
        !UI_HTML.contains("要対応レビュー"),
        "the queue is gone, and so is its name"
    );
    for piece in [
        // The merged state of every board carries the waits.
        "waits: parts.flatMap(p => tag(p.data.waits, p.slug))",
        // The notification's click opens the session in 「いまの仕事」, on its board.
        "function openWait(w)",
        "task: SESS_REF + w.session",
        "permissionLabel(asked)",
        // A board served alone counts them in its tab title, beside what waits on the person.
        "(state.waits || []).length",
        // A quiet wait is listed without a desktop notification.
        "w.quiet",
        // The page says on every request whether it rings, so the server rings only when it does not.
        "'X-Adjutant-Notify'",
        "notifyPageRings(",
        // The app says it is the app, and a browser page rings nothing while the app is open.
        "'X-Adjutant-Shell'",
        "'X-Adjutant-Can-Notify'",
        "notifyAppHolds(",
        "X-Adjutant-Notices",
        "X-Adjutant-Board-Slug",
        "notifyNoticeRings(",
    ] {
        assert!(UI_HTML.contains(piece), "the page lacks {piece}");
    }
    for gone in ["const waitRef =", "data-rv-open-wait", "const boardWaiting"] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
}

#[test]
fn a_request_says_whether_its_page_rings_notifications() {
    let rings = |headers: &[(&str, &str)]| page_rings(&request("GET", "/api/boards", headers));
    assert!(rings(&[("X-Adjutant-Notify", "1")]));
    assert!(rings(&[("x-adjutant-notify", "1")]));
    assert!(!rings(&[("x-adjutant-notify", "0")]));
    assert!(!rings(&[]));
    assert!(!rings(&[("X-Adjutant-Notify", "yes")]));
}

#[test]
fn the_page_has_the_work_view_and_no_review_queue() {
    for piece in [
        // The sidebar entry, the three-column view and the middle terminal's host.
        "id=\"nav-work\"",
        "data-action=\"work\"",
        "id=\"work-view\"",
        "id=\"wk-term-host\"",
        // The page's own notification settings, and the end-of-turn notifications read from the document.
        "id=\"settings-dialog\"",
        "function notifyEndEvents",
        "id=\"list-resize\"",
        // The list column is hidden from the toggle at the head of the middle, in this view only, and the choice is kept.
        "aria-controls=\"side-list\"",
        "data-action=\"rail-toggle\"",
        "body.view-work.rail-hidden #side-list { display: none; }",
        "body.view-work.rail-hidden { --list-w: 0px; }",
        "prefs.railHidden = prefs.railHidden === true",
        // The question dialog's 「広げて表示」 is kept the same way.
        "prefs.questionWide = prefs.questionWide === true",
        // The list is the resident's own document, not a merge made in the page.
        "boardApi('', '/api/work')",
        "view=work",
        "const DEFAULT_MULTI_VIEW = 'work'",
        "const PARENT_REF = 'parent:'",
        // 「ターミナルで話す」 goes to the middle terminal in this view, and beside the board.
        "if (workTermOn()) return focusWorkTerm();",
        // The organisation the page looks at: one API for every view that narrows itself to it.
        "function currentOrg",
        "function setCurrentOrg",
        "const ORG_EVENT = 'adj:org'",
        // The organisation switch, the place to ask for a task and the repository filter.
        "id=\"org-switch\"",
        "id=\"wk-req-btn\"",
        "id=\"wk-repo-filter\"",
        // 「依頼する」 and 「片付ける」 on a merged row.
        "function openRequestDialog",
        "data-wk-clean",
    ] {
        assert!(UI_HTML.contains(piece), "the page lacks {piece}");
    }
    assert_eq!(UI_HTML.matches("id=\"rail-toggle-count\"").count(), 1);
    // 「依頼する」 is one button at the top of the list column, routed through the page's `data-action` handler; the usage is pinned under the lists.
    assert!(UI_HTML.contains(
        "<button type=\"button\" class=\"wk-req-btn\" id=\"wk-req-btn\" data-action=\"new-task\">"
    ));
    assert_eq!(UI_HTML.matches("id=\"wk-req-btn\"").count(), 1);
    {
        let at = |piece: &str| {
            UI_HTML
                .find(piece)
                .unwrap_or_else(|| panic!("the page lacks {piece}"))
        };
        assert!(at("id=\"list-ask\"") < at("id=\"wk-list\""));
        assert!(
            at("id=\"todo-list\"") < at("id=\"wk-rate\"")
                && at("id=\"wk-rate\"") < at("id=\"list-resize\"")
        );
    }
    assert!(UI_HTML.contains("body.view-todo #wk-rate { display: none; }"));
    // The organisation switch shows its name under the avatar with ⇕, and opens on hover.
    assert!(UI_HTML.contains("unfold_more"));
    assert!(!UI_HTML.contains("id=\"org-name\""));
    // A board served alone has no list of boards to read the work from.
    assert!(UI_HTML
        .contains(".single-board #nav-work, .single-board #nav-todo, .single-board #nav-review { display: none; }"));
    // An icon rail with the places to go, and the list of the one chosen in a column beside the
    // terminal's, not inside it. A board served alone has the rail and the middle only.
    for piece in [
        "id=\"nav-boards\"",
        "data-action=\"boards\"",
        "id=\"nav-review\"",
        "data-action=\"review\"",
        "id=\"review-count\"",
        "id=\"side-list\"",
        "body.single-board #side-list { display: none; }",
    ] {
        assert!(UI_HTML.contains(piece), "the page lacks {piece}");
    }
    let at = |piece: &str| {
        UI_HTML
            .find(piece)
            .unwrap_or_else(|| panic!("the page lacks {piece}"))
    };
    assert!(
        at("id=\"nav-rail\"") < at("id=\"side-list\"")
            && at("id=\"side-list\"") < at("id=\"wk-groups\"")
            && at("id=\"wk-groups\"") < at("id=\"task-panel\"")
    );
    // The two lists are the rail's entries, not tabs of the list.
    assert!(!UI_HTML.contains("data-wk-tab"));
    assert!(!UI_HTML.contains("role=\"tablist\" aria-label=\"サイドバーの表示\""));
    assert!(!UI_HTML.contains("rail-global"));
    // The list is one organisation's, by repository and hub: there is no grouping to choose.
    assert!(!UI_HTML.contains("wk-group-menu"));
    assert!(!UI_HTML.contains("data-wk-group"));
    // One width for both lists: the column's handle is the only one.
    assert!(!UI_HTML.contains("wk-list-resize"));
    // The panel has no terminal tab in this view.
    assert!(UI_HTML.contains("const term = view === 'work' ? ''"));
    // What 要対応 did is done in the panel: a gate with no task card is judged in a panel of its own,
    // an old link lands in the list, and 「処理したら次へ」 is a box in the 新着 header.
    for piece in [
        "function gateJudgeHtml",
        "function gateDockHtml",
        "function legacyNav",
        "function workNextNew",
        "data-wk-advance",
    ] {
        assert!(UI_HTML.contains(piece), "the page lacks {piece}");
    }
    for gone in [
        "id=\"review\"",
        "id=\"rv-judge\"",
        "function renderReview",
        "function goToQueue",
        "reviewTerm",
        "go({ view: 'review'",
        "setView('review')",
    ] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
    // The address `/review` still opens the page, which sends it on.
    assert!(UI_HTML.contains("path === '/review'"));
}

#[test]
fn every_icon_only_button_has_a_name() {
    // A Material Symbols ligature alone names the button after the icon ("close").
    const ICON: &str = "<span class=\"material-symbols-outlined\"";
    let mut seen = 0;
    for part in UI_HTML.split("<button").skip(1) {
        // A `>` inside a `${...}` template expression does not end the tag.
        let (mut depth, mut gt) = (0, None);
        for (i, c) in part.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                '>' if depth == 0 => {
                    gt = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let (Some(gt), Some(end)) = (gt, part.find("</button>")) else {
            continue;
        };
        let (tag, inner) = (&part[..gt], &part[gt + 1..end]);
        let Some(at) = inner.find(ICON) else {
            continue;
        };
        let close = at + inner[at..].find("</span>").unwrap() + "</span>".len();
        if !(inner[..at].trim().is_empty() && inner[close..].trim().is_empty()) {
            continue;
        }
        seen += 1;
        assert!(
            tag.contains("aria-label=\"") && !tag.contains("aria-label=\"\""),
            "<button{tag}>"
        );
        assert!(
            inner[at..close].contains("aria-hidden=\"true\""),
            "<button{tag}>"
        );
    }
    assert!(seen >= 18, "{seen}");
}

#[test]
fn waking_the_hub_is_a_post_to_its_own_route() {
    assert!(matches!(
        parsed("POST", "/api/hub/wake"),
        Ok(Some(Route::WakeHub))
    ));
    // Not something a page may only look at.
    assert!(matches!(parsed("GET", "/api/hub/wake"), Ok(None)));
}

#[test]
fn reading_the_hub_s_title_is_a_post_that_a_hub_s_own_board_answers() {
    let route = parsed("POST", "/api/hub/title");
    assert!(matches!(route, Ok(Some(Route::ReadHubTitle))));
    assert!(matches!(parsed("GET", "/api/hub/title"), Ok(None)));
    // Like waking it: a board served alone is where it lives, not only the resident.
    assert!(!Route::<String>::ReadHubTitle.resident_only());
}

#[test]
fn the_state_asks_for_the_last_lines_of_all_sessions_or_of_the_hubs_only() {
    let lines_of = |query: Option<&str>| {
        let mut req = request("GET", "/api/state", &[]);
        if let Some(value) = query {
            req.query.push(("lines".to_string(), value.to_string()));
        }
        match Route::parse(&req) {
            Ok(Some(Route::State { lines, .. })) => lines,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(lines_of(None), Lines::None);
    assert_eq!(lines_of(Some("1")), Lines::All);
    assert_eq!(lines_of(Some("hub")), Lines::Hubs);
    assert_eq!(lines_of(Some("0")), Lines::None);
    assert_eq!(lines_of(Some("hubs")), Lines::None);
}

#[test]
fn the_page_wakes_the_hub_from_its_panel_and_has_no_hub_strip_over_the_columns() {
    for piece in ["/api/hub/wake", "/api/state?lines=hub"] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    // The hub's entry above the agent columns is gone: the board's head is its name, and the hub is opened from its row.
    for gone in ["id=\"hub-strip-slot\"", "function renderHubStrip"] {
        assert!(!UI_HTML.contains(gone), "{gone}");
    }
}

#[test]
fn the_wake_button_is_in_the_hub_panel_and_beside_the_chip_in_the_work_view() {
    for piece in [
        "data-tp-hub=\"wake\"",
        "data-wk-wake=",
        "function hubWakeBlocked",
        "function redrawHubWake",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
}

#[test]
fn card_issue_and_pr_chips_sit_together_and_agent_columns_are_seven_equal_ones() {
    assert!(UI_HTML.contains("<span class=\"card-gh-chips\">${issue}${pr}</span>"));
    assert!(UI_HTML.contains("PR #${esc(prNumber)}"));
    // Seven equal columns, none narrower than the width the person set: a narrow window or the sidebar scrolls the board sideways.
    assert!(
        UI_HTML
            .contains("grid-template-columns: repeat(7, minmax(var(--board-col-w, 280px), 1fr));")
    );
    assert!(!UI_HTML.contains("body.board-side #board-agent"));
    assert!(UI_HTML.contains("function bindColResize"));
}

#[test]
fn the_board_has_seven_stages_with_the_person_first_and_opens_as_a_list() {
    let stages = page_table("const AGENT_COLUMNS = [", "];");
    let ids: Vec<&str> = stages
        .lines()
        .filter_map(|l| l.split("id:'").nth(1)?.split('\'').next())
        .collect();
    assert_eq!(ids, ["me", "merge", "rev", "ai", "work", "before", "done"]);
    for piece in [
        // The list is the default, the columns the other drawing; both are in the head, beside the title.
        "prefs.boardView = prefs.boardView === 'cols' ? 'cols' : 'list';",
        "data-board-view=\"list\"",
        "data-board-view=\"cols\"",
        "id=\"board-list\"",
        "id=\"board-group\"",
        // The rail names the view 工程.
        "stacked_bar_chart",
        // The stack's popover and the chip that opens it.
        "id=\"stack-pop\"",
        "class=\"stack-chip\"",
        "function orderStage",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    assert!(!UI_HTML.contains("view_kanban"));
    // 「PR確認」 is セルフレビュー's, in the columns and in the list alike.
    assert!(UI_HTML.contains("const prBtnHtml = id => id === 'me' && !scopeAll()"));
}

#[test]
fn the_panel_head_links_the_task_issue_and_pr() {
    assert!(UI_HTML.contains("function ghHeadLinksHtml"));
    assert!(UI_HTML.contains("function issueLabelOf"));
    let head = UI_HTML.split("function panelHeadHtml").nth(1).unwrap();
    let head = &head[..head.find("\n\u{7d}\n").unwrap()];
    let links = head.find("ghHeadLinksHtml(task)").unwrap();
    let origin = head.find("origin-chip").unwrap();
    let pill = head.find("${pill}").unwrap();
    assert!(links < origin && origin < pill);
    for other in ["function hubPanelHeadHtml", "function sessPanelHeadHtml"] {
        let f = UI_HTML.split(other).nth(1).unwrap();
        assert!(!f[..f.find("\n\u{7d}\n").unwrap()].contains("ghHeadLinksHtml"));
    }
    let bar = UI_HTML.split("function termBarHtml").nth(1).unwrap();
    let bar = &bar[..bar.find("\n\u{7d}\n").unwrap()];
    assert!(!bar.contains("ghHeadLinksHtml") && !bar.contains("ghBarLinksHtml"));
    // The work view has no bar over its terminal: the heading says the state, and its buttons are elsewhere.
    assert!(!UI_HTML.contains("termBarHtml(own, workTerm"));
    assert!(!UI_HTML.contains("wk-term-bar"));
    assert!(!UI_HTML.contains("ghBarLinksHtml"));
    assert!(!UI_HTML.contains("tp-bar-link"));
}

#[test]
fn the_panel_head_does_not_show_the_task_record_id() {
    let head = UI_HTML.split("function panelHeadHtml").nth(1).unwrap();
    let head = &head[..head.find("\n\u{7d}\n").unwrap()];
    assert!(!head.contains("tp-key"));
    assert!(!head.contains("task.id"));
}

#[test]
fn the_card_dialog_is_in_the_page_after_what_it_calls() {
    // 「拡大」 (card-dialog.js) calls what decide.js and task-panel.js define, and is wired by
    // the panel's own answer path, not by `bindDecide`.
    let at = |s: &str| UI_HTML.find(s).unwrap_or_else(|| panic!("missing: {s}"));
    assert!(UI_HTML.contains("id=\"card-dialog\""));
    assert!(UI_HTML.contains("data-card-dialog-close"));
    assert!(at("function decideAct") < at("function openCardDialog"));
    assert!(at("const tp = id =>") < at("function openCardDialog"));
    assert!(!include_str!("../../ui/card-dialog.js").contains("bindDecide("));
    // The whole task is drawn from what the panel draws it with, and the page it sits in is the index and the grid.
    for needed in [
        "function gatesOf",
        "function timelineHtml",
        "function decideHtml",
        "function detailsKvHtml",
        "function gateWaitHeadHtml",
    ] {
        assert!(at(needed) < at("function openCardDialog"), "{needed}");
    }
    // Called when the dialog is opened, not when the page loads, so it may come after.
    assert!(UI_HTML.contains("function lastMessageHtml"));
    assert!(UI_HTML.contains("class=\"card-dialog-index\""));
    assert!(UI_HTML.contains("class=\"card-dialog-update\""));
    assert!(UI_HTML.contains("function cardDialogTaskGroups"));
    // The head's button is the panel head's own, and carries no task id.
    let head = UI_HTML.split("function panelHeadHtml").nth(1).unwrap();
    let head = &head[..head.find("\n}\n").unwrap()];
    assert!(head.contains("data-expand-task"));
    assert!(!head.contains("task.id"));
    // The panel draws, then the dialog follows.
    let render = UI_HTML.split("function renderTaskPanel()").nth(1).unwrap();
    let render = &render[..render.find("\n}\n").unwrap()];
    assert!(render.contains("renderTaskPanelNow()") && render.contains("cardDialogFollow"));
}

#[test]
fn the_task_detail_is_in_the_page_after_what_it_calls() {
    // The detail (task-detail-view.js) pushes layers on the dialog stack and draws what the gates, the question card and the
    // panel's renderers draw; it is called when a button is pressed, but the stack is read when the page loads.
    let at = |s: &str| UI_HTML.find(s).unwrap_or_else(|| panic!("missing: {s}"));
    for needed in [
        "const dialogStack",
        "function gatesOf",
        "function questionCardHtml",
    ] {
        assert!(at(needed) < at("function openTaskDetail"), "{needed}");
    }
    // Read when the scripts load: the question card's icon helper, and the dialog element and the view registry.
    assert!(at("const qcIcon") < at("const TD_ICON = qcIcon"));
    assert!(at("const questionDialogEl") < at("function openTaskDetail"));
    assert!(at("function registerView") < at("registerView('task-detail'"));
}

// ── the drafts of a PR, and the terminal of its reader ──────────────

mod others_drafts {
    use super::super::resident::{route_resident, upgrade_resident};
    use super::*;
    use crate::board::Resident;
    use serde_json::{Value, json};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    fn resident(root: &std::path::Path) -> Resident {
        Resident {
            root: root.to_path_buf(),
            token: TOKEN.to_string(),
            port: PORT,
            boards: Default::default(),
            machine: Default::default(),
            terminals: Default::default(),
            pr_poll: Default::default(),
            waits: Default::default(),
            owner_icons: Default::default(),
            viewer_login: Default::default(),
            diffs: Default::default(),
            record_cache: Default::default(),
            work_cache: Default::default(),
            emulators_dir: None,
        }
    }

    fn put_record(root: &std::path::Path) {
        let record = json!({
            "id": "acme/widget#7", "repo": "Acme/Widget", "number": 7,
            "url": "https://github.com/acme/widget/pull/7",
            "registered": true, "title": "t", "base": "main", "head": "f", "headSha": "h1",
            "prState": "open", "additions": 1, "deletions": 1, "changedFiles": 1,
            "requested": true, "requestedAt": "20261001T000000Z",
            "firstSeenAt": "20261001T000000Z", "readAt": "20261001T000000Z"
        });
        let dir = root.join("others");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("acme~widget~7.json"), record.to_string()).unwrap();
    }

    /// The status and JSON body of the answer to one request.
    fn ask(
        resident: &Resident,
        method: &str,
        id: Option<&str>,
        body: Option<&Value>,
    ) -> (u16, Value) {
        let mut req = request(method, "/api/others/drafts", &[]);
        if let Some(id) = id {
            req.query = vec![("id".to_string(), id.to_string())];
        }
        if let Some(body) = body {
            req.body = body.to_string().into_bytes();
        }
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    /// The status and JSON body of a request to `path`.
    fn call(resident: &Resident, method: &str, path: &str) -> (u16, Value) {
        let mut out = Vec::new();
        route_resident(resident, &request(method, path, &[]), &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn the_aide_routes_are_gone() {
        let sandbox = crate::testing::Sandbox::new("{}");
        let r = resident(&sandbox.state());
        for (method, path) in [
            ("GET", "/api/aide"),
            ("GET", "/api/aide/display"),
            ("POST", "/api/aide/open"),
            ("POST", "/api/aide/reset"),
        ] {
            let (status, _) = call(&r, method, path);
            assert_eq!(status, 404, "{method} {path}");
        }
    }

    #[test]
    fn the_server_route_answers_an_empty_list_until_a_check_has_run() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let (status, body) = call(&r, "GET", "/api/server");
        assert_eq!(status, 200);
        assert_eq!(body, json!({ "checkedAt": null, "checks": [] }));
    }

    #[test]
    fn the_server_route_carries_the_latest_result_and_a_recent_one_is_not_rerun() {
        use crate::board::{Check, CheckId, MachineChecks};
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let now = crate::infra::clock::now_secs();
        r.machine.set(MachineChecks {
            checks: vec![Check {
                id: CheckId::Gh,
                ok: false,
                fatal: false,
                detail: None,
            }],
            tmux: None,
            config_path: String::new(),
            tmux_backend: false,
            checked_at: now,
        });
        let (status, body) = call(&r, "GET", "/api/server");
        assert_eq!(status, 200);
        assert_eq!(body["checkedAt"], now);
        assert_eq!(body["checks"][0]["id"], "gh");
        assert_eq!(body["checks"][0]["ok"], false);
        assert!(body["checks"][0]["fix"].is_string());
        // Asked again at once, the answer is the one that was kept: no program is run.
        let (status, again) = call(&r, "POST", "/api/server/check");
        assert_eq!(status, 200);
        assert_eq!(again, body);
    }

    #[test]
    fn the_resident_serves_xterm_at_its_root_for_the_terminal_of_a_reader() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        for (path, kind) in [
            ("/vendor/xterm.js", "text/javascript"),
            ("/vendor/xterm.css", "text/css"),
        ] {
            let mut out = Vec::new();
            route_resident(&r, &request("GET", path, &[]), &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            assert!(text.starts_with("HTTP/1.1 200"), "{path}: {text:.80}");
            assert!(text.contains(kind), "{path}");
            assert!(text.len() > 1000, "{path}");
        }
        let mut out = Vec::new();
        route_resident(&r, &request("GET", "/vendor/other.js", &[]), &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("HTTP/1.1 404"));
    }

    fn drafts() -> Value {
        json!({
            "version": 1, "fromSha": null,
            "drafts": [{"key": "r1", "source": "reader", "path": "src/a.rs", "line": 4,
                        "side": "right", "body": "why not a match?"}],
            "overall": {"body": "looks fine"}
        })
    }

    #[test]
    fn drafts_are_read_back_as_saved_and_404_before_the_first_save() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        let (status, body) = ask(&r, "GET", Some("acme/widget#7"), None);
        assert_eq!((status, body["error"].as_str()), (404, Some("no drafts")));

        let (status, saved) = ask(
            &r,
            "POST",
            None,
            Some(&json!({"id": "acme/widget#7", "drafts": drafts()})),
        );
        assert_eq!(status, 200, "{saved}");
        assert_eq!(saved["id"], "acme/widget#7");
        assert!(saved["savedAt"].is_string());
        assert_eq!(saved["drafts"][0]["body"], "why not a match?");

        let (status, read) = ask(&r, "GET", Some("acme/widget#7"), None);
        assert_eq!((status, &read), (200, &saved));
    }

    #[test]
    fn a_get_for_a_bad_id_is_400() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        for id in [None, Some("widget#7"), Some("not a pr")] {
            assert_eq!(ask(&r, "GET", id, None).0, 400, "{id:?}");
        }
    }

    #[test]
    fn a_save_that_is_not_valid_is_400_with_every_problem() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        let mut bad = drafts();
        bad["drafts"][0]["line"] = json!(0);
        bad["drafts"][0]["key"] = json!("a b");
        let (status, body) = ask(
            &r,
            "POST",
            None,
            Some(&json!({"id": "acme/widget#7", "drafts": bad})),
        );
        assert_eq!(status, 400);
        assert_eq!(body["error"], "the drafts are not valid");
        assert_eq!(body["problems"].as_array().unwrap().len(), 2, "{body}");
        // Nothing was written.
        assert_eq!(ask(&r, "GET", Some("acme/widget#7"), None).0, 404);
    }

    #[test]
    fn what_a_get_answered_is_not_accepted_back_as_the_drafts() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        let post = |drafts: &Value| {
            ask(
                &r,
                "POST",
                None,
                Some(&json!({"id": "acme/widget#7", "drafts": drafts})),
            )
        };
        let (_, saved) = post(&drafts());
        // `id` and `savedAt` are the server's, so echoing them is an unknown key.
        let (status, body) = post(&saved);
        assert_eq!(status, 400);
        assert!(
            body["problems"][0]
                .as_str()
                .unwrap()
                .contains("unknown field")
        );
    }

    #[test]
    fn a_save_needs_an_id_an_object_and_a_record() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let cases = [
            (json!({"drafts": drafts()}), 400),
            (json!({"id": "nope", "drafts": drafts()}), 400),
            (json!({"id": "acme/widget#7"}), 400),
            (json!({"id": "acme/widget#7", "drafts": []}), 400),
            // A PR adj has no record of.
            (json!({"id": "acme/widget#7", "drafts": drafts()}), 404),
        ];
        for (body, want) in cases {
            assert_eq!(ask(&r, "POST", None, Some(&body)).0, want, "{body}");
        }
        let mut req = request("POST", "/api/others/drafts", &[]);
        req.body = b"not json".to_vec();
        let mut out = Vec::new();
        route_resident(&r, &req, &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().starts_with("HTTP/1.1 400"));
    }

    /// `POST /api/others/pending` with `body`. Only refusals are asked for here: an answer that
    /// would reach GitHub would run the real `gh`.
    fn push(resident: &Resident, body: &Value) -> (u16, Value) {
        let mut req = request("POST", "/api/others/pending", &[]);
        req.body = body.to_string().into_bytes();
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn putting_drafts_into_a_pending_review_is_refused_before_any_call_to_github() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        // No id, a bad id.
        assert_eq!(push(&r, &json!({})).0, 400);
        assert_eq!(push(&r, &json!({"id": "nope"})).0, 400);
        // A PR adj has no record of.
        assert_eq!(push(&r, &json!({"id": "acme/widget#7"})).0, 404);

        put_record(root.path());
        // A record with no drafts.
        let (status, body) = push(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!(
            (status, body["error"].as_str()),
            (404, Some("there are no drafts to send"))
        );

        // Drafts with nothing that can be sent: a comment on no file, and a blank overall comment.
        let saved = json!({
            "version": 1, "fromSha": null,
            "drafts": [{"key": "p1", "source": "person", "side": "right", "body": "on the PR"}],
            "overall": {"body": "  "}
        });
        assert_eq!(
            ask(
                &r,
                "POST",
                None,
                Some(&json!({"id": "acme/widget#7", "drafts": saved}))
            )
            .0,
            200
        );
        let (status, body) = push(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!(status, 400);
        assert_eq!(body["nothing"], true, "{body}");
    }

    #[test]
    fn stopping_the_code_review_hub_with_none_running_says_so() {
        let sandbox = crate::testing::Sandbox::empty();
        let r = resident(&sandbox.state());
        let req = request("POST", "/api/others/hub/stop", &[]);
        let mut out = Vec::new();
        route_resident(&r, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert_eq!(text.split(' ').nth(1), Some("200"), "{text}");
        let body: Value = serde_json::from_str(text.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(body, json!({"stopped": true, "wasRunning": false}));
    }

    #[test]
    fn a_sync_body_that_is_not_a_list_of_owners_is_refused_before_anything_runs() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        // Held as a second process would hold it: a body that is taken answers 409 without `gh`.
        let _held = crate::infra::fs::try_lock(&root.path().join("others/sync.lock"))
            .unwrap()
            .unwrap();
        let status = |body: &str| {
            let mut req = request("POST", "/api/others/sync", &[]);
            req.body = body.as_bytes().to_vec();
            let mut out = Vec::new();
            route_resident(&r, &req, &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            text.split(' ').nth(1).unwrap().to_string()
        };
        for body in [
            "",
            "{}",
            r#"{"skipOwners": null}"#,
            r#"{"skipOwners": ["Acme"]}"#,
        ] {
            assert_eq!(status(body), "409", "{body}");
        }
        for body in [
            "nope",
            "[]",
            "null",
            r#"{"skipOwners": "acme"}"#,
            r#"{"skipOwners": [1]}"#,
        ] {
            assert_eq!(status(body), "400", "{body}");
        }
    }

    #[test]
    fn one_record_is_served_by_its_id_and_no_record_is_not_a_record_that_cannot_be_read() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        let ask = |id: &str| {
            let mut req = request("GET", "/api/others/record", &[]);
            req.query = vec![("id".to_string(), id.to_string())];
            let mut out = Vec::new();
            route_resident(&r, &req, &mut out).unwrap();
            let text = String::from_utf8(out).unwrap();
            let status: u16 = text.split(' ').nth(1).unwrap().parse().unwrap();
            let body = text.split_once("\r\n\r\n").unwrap().1;
            (
                status,
                serde_json::from_str::<Value>(body).unwrap_or(Value::Null),
            )
        };
        assert_eq!(call(&r, "GET", "/api/others/record").0, 400);
        assert_eq!(ask("nope").0, 400);
        assert_eq!(ask("acme/widget#7").0, 404);

        put_record(root.path());
        let (status, body) = ask("acme/widget#7");
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["id"], "acme/widget#7");
        assert_eq!(body["title"], "t");

        std::fs::write(root.path().join("others/acme~widget~7.json"), "{ broken").unwrap();
        assert_eq!(ask("acme/widget#7").0, 500);
    }

    /// `POST /api/others/reader/close` with `body`.
    fn close(resident: &Resident, body: &Value) -> (u16, Value) {
        let mut req = request("POST", "/api/others/reader/close", &[]);
        req.body = body.to_string().into_bytes();
        let mut out = Vec::new();
        route_resident(resident, &req, &mut out).unwrap();
        let text = String::from_utf8(out).unwrap();
        let status = text.split(' ').nth(1).unwrap().parse().unwrap();
        let body = text.split_once("\r\n\r\n").unwrap().1;
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    #[test]
    fn closing_a_reader_answers_by_what_it_came_to() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        assert_eq!(close(&r, &json!({})).0, 400);
        assert_eq!(close(&r, &json!({"id": "nope"})).0, 400);
        // A PR adj has no record of.
        assert_eq!(close(&r, &json!({"id": "acme/widget#7"})).0, 404);

        // A record with no read, so no reader.
        put_record(root.path());
        let (status, body) = close(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!((status, body["why"].as_str()), (409, Some("no-reader")));
        assert!(body["error"].is_string());

        // A reader whose process is gone (a child that has been waited for) is closed and the read
        // stays; a running one would fail.
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let gone = child.id();
        child.wait().unwrap();
        let path = root.path().join("others/acme~widget~7.json");
        let mut record: Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        record["ai"] = json!({"status": "ready", "sessionId": "sid-a", "pid": gone,
                              "psStarted": "Thu Oct  1 00:00:02 2026"});
        std::fs::write(&path, record.to_string()).unwrap();
        let (status, body) = close(&r, &json!({"id": "acme/widget#7"}));
        assert_eq!(status, 200, "{body}");
        assert_eq!(body["record"]["ai"]["status"], "ready");
        assert!(body["record"]["ai"]["readerClosedAt"].is_string());
        assert!(body["warning"].is_null());
        // Closed already: nothing open to close.
        assert_eq!(close(&r, &json!({"id": "acme/widget#7"})).0, 409);
    }

    /// Send a handshake to `upgrade_resident` over a real socket and say what came back.
    fn upgrade(resident: &Resident, path: &str, id: Option<&str>) -> Vec<u8> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        let mut req = request("GET", path, &upgrade_headers(None));
        if let Some(id) = id {
            req.query = vec![("id".to_string(), id.to_string())];
        }
        let reader = std::io::BufReader::new(server.try_clone().unwrap());
        upgrade_resident(resident, &req, server, reader).unwrap();
        client.flush().unwrap();
        let mut got = Vec::new();
        client.read_to_end(&mut got).unwrap();
        got
    }

    #[test]
    fn the_reader_terminal_route_refuses_a_bad_id_before_the_handshake() {
        let root = tempfile::tempdir().unwrap();
        let r = resident(root.path());
        for id in [None, Some("not a pr")] {
            let got = String::from_utf8(upgrade(&r, "/api/others/terminal", id)).unwrap();
            assert!(got.starts_with("HTTP/1.1 400"), "{id:?}: {got}");
        }
    }

    #[test]
    fn the_reader_terminal_route_says_why_there_is_no_window_as_a_close_code() {
        let root = tempfile::tempdir().unwrap();
        put_record(root.path());
        let r = resident(root.path());
        r.machine.set(crate::board::MachineChecks {
            checks: Vec::new(),
            tmux: Some((3, 4)),
            config_path: String::new(),
            tmux_backend: true,
            checked_at: 0,
        });
        // A record that nobody asked a read of has no reader: the handshake is accepted, and the
        // socket then closes with 4404 and the reason.
        let got = upgrade(&r, "/api/others/terminal", Some("acme/widget#7"));
        let at = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        let frame = &got[at..];
        assert_eq!(frame[0], 0x88);
        assert_eq!(&frame[2..4], &4404u16.to_be_bytes());
        assert_eq!(&frame[4..], b"no reader window for this pull request");
    }
}

// ── the HTML report a gate carries ──

#[test]
fn a_report_route_names_one_gate_id_and_nothing_else_under_gates_is_a_get() {
    assert_eq!(
        parsed("GET", "/api/gates/20260922T041233Z-diff/report"),
        Ok(Some(Route::GateReport("20260922T041233Z-diff".to_string())))
    );
    for path in [
        "/api/gates/g1/other",
        "/api/gates/g1",
        "/api/gates//report",
        "/api/gates/a/b/report",
        "/api/gates/report",
    ] {
        assert_eq!(parsed("GET", path), Ok(None), "{path}");
    }
    // The answer is still a POST to the id alone.
    assert_eq!(
        parsed("POST", "/api/gates/g1"),
        Ok(Some(Route::AnswerGate("g1".to_string())))
    );
    // A board a hub serves shows gates too, so the report is not the resident's alone.
    assert!(!Route::<String>::GateReport("g1".to_string()).resident_only());
}

/// A board's server over a sandboxed state directory, with one question gate open that carries
/// `html` as its report. The gate's id comes back with it.
fn board_with_report(
    sandbox: &crate::testing::Sandbox,
    html: &str,
) -> (crate::board::Server, String) {
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    let ctx = crate::registry::context_at(repo, sandbox.state()).unwrap();
    let wt = sandbox.state().join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    std::fs::write(wt.join("report.html"), html).unwrap();
    let request = crate::gate::GateRequest::from_json(&serde_json::json!({
        "kind": "question", "title": "q", "focus": "f",
        "worktree": wt.to_string_lossy(), "report": "report.html",
    }))
    .unwrap();
    let (gate, _, _) = crate::gate::open(&ctx, request).unwrap();
    let server = crate::board::Server {
        ctx,
        token: "secret".to_string(),
        port: 0,
        resident: false,
        jules: Default::default(),
        hub_titles: Default::default(),
        last_lines: Default::default(),
        prompts: Default::default(),
        diffs: Default::default(),
        record_cache: Default::default(),
        machine: Default::default(),
        terminals: Default::default(),
        pr_poll: None,
        waits: Default::default(),
    };
    (server, gate.id)
}

/// The status line, the header block and the body of what `route` wrote.
fn answered(server: &crate::board::Server, req: &Request) -> (String, String, String) {
    let mut out = Vec::new();
    super::routes::route(server, req, &mut out).unwrap();
    let text = String::from_utf8(out).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let (status, headers) = head.split_once("\r\n").unwrap();
    (status.to_string(), headers.to_string(), body.to_string())
}

const TOKEN_HEADER: [(&str, &str); 1] = [("X-Adjutant-Token", "secret")];

#[test]
fn a_report_is_served_as_html_under_a_policy_that_fetches_nothing() {
    let sandbox = crate::testing::Sandbox::empty();
    // What a worker might write against the rules: the policy, not the page, is what stops it.
    let html = "<!doctype html><script src=\"https://example.com/x.js\"></script>\
                <img src=\"https://example.com/x.png\"><script>parent.document</script>";
    let (server, id) = board_with_report(&sandbox, html);
    let (status, headers, body) = answered(
        &server,
        &request("GET", &format!("/api/gates/{id}/report"), &TOKEN_HEADER),
    );
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(
        headers.contains("Content-Type: text/html; charset=utf-8"),
        "{headers}"
    );
    let policy = headers
        .lines()
        .find_map(|l| l.strip_prefix("Content-Security-Policy: "))
        .unwrap();
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(policy.ends_with("; sandbox allow-scripts"), "{policy}");
    assert!(!policy.contains("allow-same-origin"), "{policy}");
    assert!(
        headers.contains("Referrer-Policy: no-referrer"),
        "{headers}"
    );
    assert_eq!(body, html);
}

#[test]
fn a_report_is_not_handed_to_a_token_in_the_address() {
    let sandbox = crate::testing::Sandbox::empty();
    let (server, id) = board_with_report(&sandbox, "<p>x</p>");
    let mut by_query = request("GET", &format!("/api/gates/{id}/report"), &[]);
    by_query.query = vec![("token".to_string(), "secret".to_string())];
    let (status, _, body) = answered(&server, &by_query);
    assert_eq!(status, "HTTP/1.1 403 Forbidden");
    assert!(
        body.contains("a report is read through the board page"),
        "{body}"
    );
    let by_header = request("GET", &format!("/api/gates/{id}/report"), &TOKEN_HEADER);
    assert_eq!(answered(&server, &by_header).0, "HTTP/1.1 200 OK");
}

#[test]
fn an_unknown_gate_and_an_id_that_climbs_have_no_report() {
    let sandbox = crate::testing::Sandbox::empty();
    let (server, _) = board_with_report(&sandbox, "<p>x</p>");
    // A file a path built from the id would reach if nothing checked it.
    std::fs::write(sandbox.state().join("gates/secret.html"), "<p>nope</p>").unwrap();
    for id in ["20260101T000000Z-diff", "..%2F..%2Fsecret", "..", "a%2Fb"] {
        let (status, _, body) = answered(
            &server,
            &request("GET", &format!("/api/gates/{id}/report"), &TOKEN_HEADER),
        );
        assert_eq!(status, "HTTP/1.1 404 Not Found", "{id}");
        assert!(body.contains("no such report"), "{id}: {body}");
        assert!(!body.contains("nope"), "{id}");
    }
}

#[test]
fn the_page_shows_a_report_in_a_sandbox_that_cannot_reach_it() {
    assert!(UI_HTML.contains(super::report::REPORT_POLICY));
    assert!(UI_HTML.contains("sandbox=\"allow-scripts\""));
    assert!(UI_HTML.contains("referrerpolicy=\"no-referrer\""));
    assert!(!UI_HTML.contains("allow-same-origin"));
}

// ── a Markdown file in a session's worktree ──

#[cfg(unix)]
mod session_markdown {
    use super::*;

    /// A board whose one worker session, `worker-main`, runs in the repository's own checkout:
    /// the worktree the file requests are read under, which is returned with it.
    fn board_with_worker(
        sandbox: &crate::testing::Sandbox,
        resident: bool,
    ) -> (crate::board::Server, std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let main = dir.path().canonicalize().unwrap().join("repo");
        std::fs::create_dir_all(&main).unwrap();
        crate::testing::init_repo(&main, "main");
        let record = crate::registry::worker_record_path(&main);
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(
            &record,
            serde_json::json!({"pid": std::process::id()}).to_string(),
        )
        .unwrap();
        let repo = crate::kernel::identity::RepoInfo {
            main: main.to_string_lossy().to_string(),
            nwo: "acme/widget".to_string(),
            repo: "widget".to_string(),
            hub: None,
            slug: "acme-widget".to_string(),
            hub_name: "adjutant-acme-widget".to_string(),
            nwo_source: "dirname",
        };
        let server = crate::board::Server {
            ctx: crate::registry::context_at(repo, sandbox.state()).unwrap(),
            token: "secret".to_string(),
            port: 0,
            resident,
            jules: Default::default(),
            hub_titles: Default::default(),
            last_lines: Default::default(),
            prompts: Default::default(),
            diffs: Default::default(),
            record_cache: Default::default(),
            machine: Default::default(),
            terminals: Default::default(),
            pr_poll: None,
            waits: Default::default(),
        };
        (server, main, dir)
    }

    fn markdown_request(id: &str, path: Option<&str>, headers: &[(&str, &str)]) -> Request {
        let mut req = request("GET", &format!("/api/sessions/{id}/markdown"), headers);
        req.query = path
            .map(|p| vec![("path".to_string(), p.to_string())])
            .unwrap_or_default();
        req
    }

    #[test]
    fn the_markdown_route_is_the_residents_and_names_a_session() {
        assert_eq!(
            parsed("GET", "/api/sessions/worker-a%2Fb/markdown"),
            Ok(Some(Route::SessionMarkdown("worker-a/b".to_string())))
        );
        assert!(Route::<String>::SessionMarkdown("w".to_string()).resident_only());
    }

    #[test]
    fn a_board_that_is_not_the_resident_has_no_such_route() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, false);
        std::fs::write(main.join("a.md"), "# a").unwrap();
        let (status, _, body) = answered(
            &server,
            &markdown_request("worker-main", Some("a.md"), &TOKEN_HEADER),
        );
        assert_eq!(status, "HTTP/1.1 404 Not Found");
        assert!(body.contains("no such route"), "{body}");
    }

    #[test]
    fn the_exchange_route_shows_a_worker_its_own_side_and_keeps_names_after_release() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, _main, _dir) = board_with_worker(&sandbox, false);
        assert_eq!(
            parsed("GET", "/api/sessions/worker-a%2Fb/exchange"),
            Ok(Some(Route::SessionExchange("worker-a/b".to_string())))
        );
        assert!(!Route::<String>::SessionExchange("w".to_string()).resident_only());

        let get = |after: Option<&str>| {
            let mut req = request("GET", "/api/sessions/worker-main/exchange", &TOKEN_HEADER);
            if let Some(a) = after {
                req.query = vec![("after".to_string(), a.to_string())];
            }
            let (status, _, body) = answered(&server, &req);
            (
                status,
                serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            )
        };
        let state = sandbox.state();
        std::fs::create_dir_all(state.join("exchange")).unwrap();
        // Keyed by the slug the server works out for its own board.
        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        let own = format!("task:{slug}/t1");
        let now = crate::infra::clock::now_secs();
        let line = |seq: u64, worker: &str, persona: &str| {
            serde_json::json!({
                "seq": seq, "at": now, "dir": "toHub", "event": "message", "kind": "answer",
                "subject": "s", "worker": worker, "workerPersona": persona,
            })
            .to_string()
        };
        std::fs::write(
            state.join("exchange").join(format!("{slug}.jsonl")),
            format!(
                "{}\n{}\n",
                line(1, &own, "builtin:2"),
                line(2, "task:other/t9", "builtin:3")
            ),
        )
        .unwrap();
        std::fs::write(
            crate::registry::worker_record_path(&_main),
            serde_json::json!({"pid": std::process::id(), "task": "t1"}).to_string(),
        )
        .unwrap();

        // Mode off: nothing is shown.
        let (status, body) = get(None);
        assert_eq!(status, "HTTP/1.1 200 OK");
        assert_eq!(body["entries"], serde_json::json!([]));

        // Nobody holds a persona any more: the entry's recorded one names it.
        std::fs::write(state.join("personas.json"), r#"{"enabled": true}"#).unwrap();
        let (_, first) = get(None);
        assert_eq!(first["entries"].as_array().unwrap().len(), 1, "{first}");
        assert_eq!(first["last"], 2);
        assert_eq!(first["owner"], format!("{own} hub-closed"));
        assert_eq!(first["entries"][0]["workerPersona"], "builtin:2");
        assert_eq!(first["cards"]["builtin:2"]["name"], "すずり");
        assert_eq!(first["personas"][own.as_str()]["name"], "すずり");
        // No record of the task, so no title.
        assert_eq!(first["tasks"], serde_json::json!({}));
        let mut task = crate::task::Task::new(
            "t1".to_string(),
            crate::task::Kind::Start,
            "Fix the list".to_string(),
            crate::task::DoneWhen::Pr,
            "20261001T000000Z",
        );
        task.status = crate::task::Status::Dispatched;
        let record = state.join("tasks").join(&slug).join("t1.json");
        std::fs::create_dir_all(record.parent().unwrap()).unwrap();
        std::fs::write(&record, serde_json::to_string(&task).unwrap()).unwrap();

        // The owner has another persona now: the next answer still has the recorded one's card.
        std::fs::write(
            state.join("personas.json"),
            serde_json::json!({"enabled": true, "assignments": {own.as_str(): "builtin:0"}})
                .to_string(),
        )
        .unwrap();
        let (_, body) = get(Some("2"));
        assert_eq!(body["entries"], serde_json::json!([]));
        assert_eq!(body["personas"][own.as_str()]["name"], "どんぐり");
        assert_eq!(body["cards"]["builtin:2"]["name"], "すずり");
        assert_eq!(body["tasks"][own.as_str()], "Fix the list", "{body}");
        assert_eq!(get(Some("x")).0, "HTTP/1.1 400 Bad Request");

        // With a folder of the person's own as the pool, a built-in name recorded before is still
        // shown.
        let faces = tempfile::tempdir().unwrap();
        std::fs::write(
            std::env::var("ADJUTANT_CONFIG").unwrap(),
            serde_json::json!({"personaDir": faces.path()}).to_string(),
        )
        .unwrap();
        let (_, body) = get(None);
        assert_eq!(body["cards"]["builtin:2"]["name"], "すずり", "{body}");

        // A folder that cannot be used hides every name, the recorded built-in ones too.
        std::fs::write(
            std::env::var("ADJUTANT_CONFIG").unwrap(),
            serde_json::json!({"personaDir": "relative"}).to_string(),
        )
        .unwrap();
        let (_, body) = get(None);
        assert_eq!(body["cards"], serde_json::json!({}), "{body}");
        assert_eq!(body["personas"], serde_json::json!({}), "{body}");

        // The directory goes on to another task: the answer says it is for other work.
        std::fs::write(
            crate::registry::worker_record_path(&_main),
            serde_json::json!({"pid": std::process::id(), "task": "t2"}).to_string(),
        )
        .unwrap();
        let (_, body) = get(Some("2"));
        assert_eq!(
            body["owner"],
            format!("task:{slug}/t2 hub-closed"),
            "{body}"
        );
        let (_, body) = get(None);
        assert_eq!(body["entries"], serde_json::json!([]));
    }

    #[test]
    fn each_exchange_entry_is_in_at_most_one_view_and_in_one_while_its_worktree_stays() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, dir) = board_with_worker(&sandbox, false);
        let state = sandbox.state();
        let faces = dir.path().join("faces");
        std::fs::create_dir_all(&faces).unwrap();
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&[0; 16]);
        for file in ["01.png", "02.png", "03.png"] {
            std::fs::write(faces.join(file), &png).unwrap();
        }
        std::fs::write(
            faces.join("personas.json"),
            serde_json::json!([
                {"file": "01.png", "name": "a", "character": "Calm."},
                {"file": "02.png", "name": "b", "character": "Brisk."},
                {"file": "03.png", "name": "c"},
            ])
            .to_string(),
        )
        .unwrap();
        std::fs::write(
            std::env::var("ADJUTANT_CONFIG").unwrap(),
            serde_json::json!({"personaDir": faces}).to_string(),
        )
        .unwrap();

        let slug = crate::kernel::identity::slug_for("acme/widget", None);
        let own = format!("task:{slug}/t1");
        let other = format!("task:{slug}/t9");
        std::fs::create_dir_all(&state).unwrap();
        let assign = |hub: &str, worker: &str| {
            std::fs::write(
                state.join("personas.json"),
                serde_json::json!({"enabled": true, "assignments": {
                    format!("hub:{slug}"): hub,
                    own.as_str(): worker,
                    other.as_str(): "file:02.png",
                }})
                .to_string(),
            )
            .unwrap();
        };
        assign("file:01.png", "file:02.png");

        let worker_of = |worktree: &std::path::Path, task: &str| {
            let record = crate::registry::worker_record_path(worktree);
            std::fs::create_dir_all(record.parent().unwrap()).unwrap();
            std::fs::write(
                record,
                serde_json::json!({"pid": std::process::id(), "task": task}).to_string(),
            )
            .unwrap();
        };
        worker_of(&main, "t1");
        let git = |args: &[&str]| {
            let out = crate::infra::git::git(args, Some(&main)).unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        };
        git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "commit",
            "--allow-empty",
            "-qm",
            "x",
        ]);
        let linked = dir.path().canonicalize().unwrap().join("wt");
        git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
        worker_of(&linked, "t9");
        // The key the linked worker held before its task was linked to it.
        std::fs::write(
            linked.join(".claude").join("adjutant-session.json"),
            serde_json::json!({"sessionId": "s", "personaKey": "worker:old"}).to_string(),
        )
        .unwrap();

        // (dir, event, kind, subject, reply), each said by every worker: `shapes` adds the worker.
        let shapes: Vec<_> = [
            ("toWorker", "handover", "handover", "t", false),
            ("toHub", "phase", "phase", "plan", false),
            ("toHub", "message", "answer", "s", false),
            ("toHub", "message", "done", "s", false),
            ("toWorker", "message", "tell", "[question q] s", false),
            ("toWorker", "message", "tell", "[ack] s", false),
            ("toWorker", "message", "tell", "s", false),
            ("toWorker", "message", "tell", "s", true),
            ("toWorker", "ack", "answer", "s", false),
            ("toWorker", "ack", "done", "s", false),
        ]
        .into_iter()
        .flat_map(|(dir, event, kind, subject, reply)| {
            [
                Some(own.as_str()),
                Some(other.as_str()),
                Some("worker:old"),
                Some("task:another-board/t1"),
                None,
            ]
            .map(|worker| (dir, event, kind, subject, reply, worker))
        })
        .collect();
        let now = crate::infra::clock::now_secs();
        let log: String = shapes
            .iter()
            .enumerate()
            .map(|(i, (dir, event, kind, subject, reply, worker))| {
                let entry = serde_json::json!({
                    "seq": i + 1, "at": now, "dir": dir, "event": event, "kind": kind,
                    "subject": subject, "reply": reply, "worker": worker,
                });
                format!("{entry}\n")
            })
            .collect();
        std::fs::create_dir_all(state.join("exchange")).unwrap();
        std::fs::write(state.join("exchange").join(format!("{slug}.jsonl")), log).unwrap();

        let view = |id: &str| {
            let read = crate::board::view::session_exchange_of(&server, id, 0).unwrap();
            let seqs: std::collections::BTreeSet<u64> =
                read.entries.iter().map(|e| e.seq).collect();
            (seqs, read.owner)
        };
        let linked_id = || {
            let (sessions, _) =
                crate::board::view::board_sessions(&server, &crate::board::settings_now(&server));
            sessions
                .into_iter()
                .find(|s| s.kind != "hub" && s.worktree == linked.to_string_lossy())
                .unwrap()
                .id
        };
        // Every entry is in the hub's view or in exactly one of the views of `workers`.
        let exactly_one = |workers: &[&str]| {
            let mut all: Vec<u64> = view("hub").0.into_iter().collect();
            for id in workers {
                all.extend(view(id).0);
            }
            all.sort_unstable();
            assert_eq!(all, (1..=shapes.len() as u64).collect::<Vec<_>>());
        };
        let has = |id: &str, worker: Option<&str>| {
            let seqs = view(id).0;
            shapes
                .iter()
                .enumerate()
                .filter(|(i, shape)| shape.5 == worker && seqs.contains(&(*i as u64 + 1)))
                .count()
        };

        let wt = linked_id();
        exactly_one(&["worker-main", &wt]);
        // The channels as they are: the hub's has what a worker raised and the replies to it.
        assert_eq!(has("hub", Some(&own)), 4);
        assert_eq!(has("worker-main", Some(&own)), 6);
        assert_eq!(has(&wt, Some("worker:old")), 6);
        assert_eq!(has("hub", None), 10);
        // A worker of another board reads that board's log, and so never this one.
        assert_eq!(has("hub", Some("task:another-board/t1")), 10);
        let owner = view("hub").1;
        assert_eq!(owner, format!("{own} {other} worker:old"));

        // A worker with no character has no view to open, so the hub's has all of its entries.
        assign("file:01.png", "file:03.png");
        exactly_one(&[&wt]);
        assert_eq!(has("hub", Some(&own)), 10);
        assert_eq!(view("hub").1, format!("{other} worker:old unopened:{own}"));
        assign("file:01.png", "file:02.png");

        // A hub with no character has no view to open, so a worker's has its own of both channels.
        assign("file:03.png", "file:02.png");
        assert_eq!(has("worker-main", Some(&own)), 10);
        assert_eq!(has(&wt, Some(&other)), 10);
        assert_eq!(view("worker-main").1, format!("{own} hub-closed"));
        assign("file:01.png", "file:02.png");

        // A worker that went on to another hub of the repository reads that hub's log.
        std::fs::write(
            crate::registry::worker_record_path(&linked),
            serde_json::json!({"pid": std::process::id(), "task": "t9", "hub": "elsewhere"})
                .to_string(),
        )
        .unwrap();
        assert_eq!(has("hub", Some("worker:old")), 10);
        worker_of(&linked, "t9");

        git(&["worktree", "remove", "--force", linked.to_str().unwrap()]);
        // What was in the removed worker's channel by rule went with it: the hub's view has what
        // was its own and the tell that nothing places.
        let (hubs, owner) = view("hub");
        for (i, (_, event, kind, subject, reply, worker)) in shapes.iter().enumerate() {
            if *worker != Some(other.as_str()) && *worker != Some("worker:old") {
                continue;
            }
            let in_hub = (*event == "message" && *kind == "done")
                || (*event == "ack" && *kind == "done")
                || *subject == "[ack] s"
                || *reply
                || (*event == "message" && *kind == "tell" && *subject == "s");
            assert_eq!(
                hubs.contains(&(i as u64 + 1)),
                in_hub,
                "{event} {kind} {subject} {reply} {worker:?}"
            );
        }
        assert_eq!(has("hub", Some(&other)), 5);
        assert_eq!(has("hub", Some("worker:old")), 5);
        assert_eq!(has("hub", Some(&own)), 4);
        assert_eq!(has("hub", None), 10);
        assert_eq!(owner, own);
    }

    #[test]
    fn a_worker_is_told_the_hand_over_line_of_its_task() {
        let sandbox = crate::testing::Sandbox::empty();
        let (_server, main, _dir) = board_with_worker(&sandbox, false);
        std::fs::write(
            crate::registry::worker_record_path(&main),
            serde_json::json!({"pid": std::process::id(), "task": "t1"}).to_string(),
        )
        .unwrap();
        let context_of_hub = |hub: Option<&str>| {
            let repo = crate::kernel::identity::resolve_in(Some(&main), None, hub).unwrap();
            crate::registry::context_at(repo, sandbox.state()).unwrap()
        };
        let (own, other) = (context_of_hub(None), context_of_hub(Some("other")));
        let slug = own.repo.slug.clone();
        let state = sandbox.state();
        std::fs::create_dir_all(state.join("exchange")).unwrap();
        let enabled = |on: bool| {
            std::fs::write(
                state.join("personas.json"),
                serde_json::json!({"enabled": on, "assignments": {
                    format!("hub:{slug}"): "builtin:1",
                    format!("hub:{}", other.repo.slug): "builtin:3",
                }})
                .to_string(),
            )
            .unwrap();
        };
        let handed = |seq: u64, line: Option<&str>| {
            let entry = serde_json::json!({
                "seq": seq, "at": crate::infra::clock::now_secs(), "dir": "toWorker",
                "event": "handover", "worker": format!("task:{slug}/t1"), "line": line,
            });
            std::fs::write(
                state.join("exchange").join(format!("{slug}.jsonl")),
                format!("{entry}\n"),
            )
            .unwrap();
        };
        let roster = || crate::board::view::persona_roster(&own, Some(&main));
        enabled(true);
        handed(1, Some("yours"));
        assert_eq!(roster()["hub"]["handOverLine"], "yours", "{}", roster());
        // Asked about another hub, its answer does not carry this one's line.
        let elsewhere = crate::board::view::persona_roster(&other, Some(&main));
        assert!(elsewhere["hub"].is_object(), "{elsewhere}");
        assert!(elsewhere["hub"].get("handOverLine").is_none());
        handed(2, None);
        assert!(roster()["hub"].get("handOverLine").is_none());
        handed(3, Some("yours"));
        enabled(false);
        assert_eq!(roster(), serde_json::json!({"enabled": false}));
    }

    #[test]
    fn the_talk_route_refuses_bad_after_before_lookup_and_returns_entries_with_failed_bool() {
        use crate::registry::{AgentEvent, HookEvent, record_agent_event};
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, false);
        std::fs::write(
            main.join(".claude").join("adjutant-session.json"),
            serde_json::json!({"sessionId": "agent-http-1"}).to_string(),
        )
        .unwrap();

        let talk_req = |id: &str, after: Option<&str>| {
            let mut req = request("GET", &format!("/api/sessions/{id}/talk"), &TOKEN_HEADER);
            if let Some(a) = after {
                req.query = vec![("after".to_string(), a.to_string())];
            }
            req
        };

        // Invalid `after` is refused before any session lookup (even for a missing session).
        for bad in ["abc", "-1", "+1", "1.5"] {
            let (status, _, body) = answered(&server, &talk_req("worker-nope", Some(bad)));
            assert_eq!(status, "HTTP/1.1 400 Bad Request", "{bad}");
            assert!(
                body.contains("after must be a whole number"),
                "{bad}: {body}"
            );
        }

        let at = crate::infra::clock::now_secs();
        let ev = |hook: HookEvent, summary: Option<&str>| AgentEvent {
            agent: "claude".to_string(),
            session_id: "agent-http-1".to_string(),
            hook,
            agent_id: None,
            agent_type: None,
            cwd: Some(main.to_string_lossy().to_string()),
            summary: summary.map(str::to_string),
            pid: Some(std::process::id()),
            config_dir: None,
            turn_texts: Vec::new(),
            prompt_id: None,
            at,
        };
        record_agent_event(
            &sandbox.state(),
            &ev(
                HookEvent::UserPromptSubmit {
                    typed: true,
                    prompt: Some("Run tests".to_string()),
                },
                None,
            ),
        )
        .unwrap();
        record_agent_event(
            &sandbox.state(),
            &ev(HookEvent::PostToolUseFailure, Some("Bash: cargo test")),
        )
        .unwrap();

        let seq1 = (at.max(0) as u64).max(1);
        let seq2 = seq1 + 1;

        // Absent and blank `after` both read from 0; `failed` is always present as a bool.
        for after in [None, Some(""), Some("  ")] {
            let (status, _, body) = answered(&server, &talk_req("worker-main", after));
            assert_eq!(status, "HTTP/1.1 200 OK", "{after:?}");
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(parsed["sessionId"], "agent-http-1");
            assert_eq!(parsed["last"], seq2);
            let entries = parsed["entries"].as_array().unwrap();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0]["seq"], seq1);
            assert_eq!(entries[0]["kind"], "prompt");
            assert_eq!(entries[0]["text"], "Run tests");
            assert_eq!(entries[0]["failed"], serde_json::json!(false));
            assert!(entries[0].get("notice").is_none());
            assert_eq!(entries[1]["seq"], seq2);
            assert_eq!(entries[1]["kind"], "tool");
            assert_eq!(entries[1]["failed"], serde_json::json!(true));
        }

        let after_first = seq1.to_string();
        let (status, _, body) = answered(&server, &talk_req("worker-main", Some(&after_first)));
        assert_eq!(status, "HTTP/1.1 200 OK");
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed["last"], seq2);
        assert_eq!(parsed["entries"].as_array().unwrap().len(), 1);
        assert_eq!(parsed["entries"][0]["seq"], seq2);

        // adjutant's own startup prompt comes back as a notice that says so.
        record_agent_event(
            &sandbox.state(),
            &ev(
                HookEvent::UserPromptSubmit {
                    typed: true,
                    prompt: Some(crate::kernel::runner::WORKER_STARTUP_PROMPT.to_string()),
                },
                None,
            ),
        )
        .unwrap();
        let after_second = seq2.to_string();
        let (status, _, body) = answered(&server, &talk_req("worker-main", Some(&after_second)));
        assert_eq!(status, "HTTP/1.1 200 OK");
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        let entries = parsed["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["kind"], "notice");
        assert_eq!(entries[0]["notice"], "started");
    }

    #[test]
    fn a_file_is_read_only_when_the_token_is_a_header() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, true);
        std::fs::create_dir_all(main.join("docs")).unwrap();
        std::fs::write(main.join("docs/a.md"), "# a").unwrap();
        let mut by_query = markdown_request("worker-main", Some("docs/a.md"), &[]);
        by_query
            .query
            .push(("token".to_string(), "secret".to_string()));
        let (status, _, body) = answered(&server, &by_query);
        assert_eq!(status, "HTTP/1.1 403 Forbidden");
        assert!(body.contains("through the board page"), "{body}");
        let (status, _, body) = answered(
            &server,
            &markdown_request("worker-main", Some("docs/a.md"), &TOKEN_HEADER),
        );
        assert_eq!(status, "HTTP/1.1 200 OK");
        let got: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(got["path"], "docs/a.md");
        assert_eq!(got["text"], "# a");
        assert!(got["modified"].is_number(), "{body}");
    }

    #[test]
    fn each_refusal_has_its_own_status_and_words() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, dir) = board_with_worker(&sandbox, true);
        std::fs::write(main.join("big.md"), vec![b'a'; (1 << 20) + 1]).unwrap();
        std::fs::write(main.join("bad.md"), [0xff, 0xfe]).unwrap();
        std::fs::write(main.join("note.txt"), "x").unwrap();
        std::fs::create_dir_all(main.join("dir.md")).unwrap();
        std::fs::write(dir.path().join("out.md"), "x").unwrap();
        let out = dir.path().join("out.md");
        let out = out.to_str().unwrap();
        // (session, path, status, words in `error`, `reason`)
        let cases = [
            (
                "worker-nope",
                Some("a.md"),
                "404 Not Found",
                "no such session",
                Some("no-session"),
            ),
            (
                "worker-main",
                Some("none.md"),
                "404 Not Found",
                "no such file",
                Some("not-found"),
            ),
            (
                "worker-main",
                None,
                "400 Bad Request",
                "path is required",
                None,
            ),
            (
                "worker-main",
                Some("note.txt"),
                "400 Bad Request",
                "only .md",
                Some("not-markdown"),
            ),
            (
                "worker-main",
                Some(out),
                "403 Forbidden",
                "outside this session's worktree",
                Some("outside"),
            ),
            (
                "worker-main",
                Some("dir.md"),
                "400 Bad Request",
                "not a regular file",
                Some("not-regular"),
            ),
            (
                "worker-main",
                Some("big.md"),
                "413 Payload Too Large",
                "larger than 1 MiB",
                Some("too-large"),
            ),
            (
                "worker-main",
                Some("bad.md"),
                "400 Bad Request",
                "not UTF-8",
                Some("not-utf8"),
            ),
        ];
        for (id, path, status, words, reason) in cases {
            let (got, _, body) = answered(&server, &markdown_request(id, path, &TOKEN_HEADER));
            assert_eq!(got, format!("HTTP/1.1 {status}"), "{id} {path:?}: {body}");
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert!(
                json["error"].as_str().unwrap().contains(words),
                "{id} {path:?}: {body}"
            );
            assert_eq!(json["reason"].as_str(), reason, "{id} {path:?}: {body}");
        }
    }

    /// The request as the socket reader parses it, so that the query is decoded as it is for a browser's.
    fn read_raw(raw: &str) -> Request {
        crate::infra::http::read_request(&mut std::io::BufReader::new(raw.as_bytes()))
            .unwrap()
            .unwrap()
    }

    #[test]
    fn a_path_with_a_replacement_character_is_refused_before_any_lookup() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, main, _dir) = board_with_worker(&sandbox, true);
        // A file really named with U+FFFD, which `%FF` decodes to (the decoding is lossy): it is refused too, as the two cannot be told apart.
        std::fs::write(main.join("\u{FFFD}.md"), "x").unwrap();
        std::fs::write(main.join("設計.md"), "y").unwrap();
        let get = |path: &str| {
            let raw = format!(
                "GET /api/sessions/worker-main/markdown?path={path} HTTP/1.1\r\nX-Adjutant-Token: secret\r\n\r\n"
            );
            answered(&server, &read_raw(&raw))
        };
        for bad in ["%FF.md", "a%C3.md", "%EF%BF%BD.md"] {
            let (status, _, body) = get(bad);
            assert_eq!(status, "HTTP/1.1 400 Bad Request", "{bad}: {body}");
            let json: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(json["reason"], "bad-path", "{bad}");
        }
        // A name in UTF-8 is read.
        assert_eq!(get("%E8%A8%AD%E8%A8%88.md").0, "HTTP/1.1 200 OK");
    }

    #[test]
    fn a_refused_token_has_no_reason_so_the_page_cannot_word_it_as_a_file_refusal() {
        let sandbox = crate::testing::Sandbox::empty();
        let (server, _main, _dir) = board_with_worker(&sandbox, true);
        let (status, _, body) =
            answered(&server, &markdown_request("worker-main", Some("a.md"), &[]));
        assert_eq!(status, "HTTP/1.1 403 Forbidden");
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(json.get("reason").is_none(), "{body}");
    }
}

// ── the emulators ──

#[cfg(unix)]
mod emulators {
    use super::super::resident::{handle_resident, route_resident};
    use super::*;
    use crate::board::Resident;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    fn resident() -> Resident {
        Resident {
            root: std::env::temp_dir(),
            token: TOKEN.to_string(),
            port: PORT,
            boards: Default::default(),
            machine: Default::default(),
            terminals: Default::default(),
            pr_poll: Default::default(),
            waits: Default::default(),
            owner_icons: Default::default(),
            viewer_login: Default::default(),
            diffs: Default::default(),
            record_cache: Default::default(),
            work_cache: Default::default(),
            emulators_dir: None,
        }
    }

    /// Send `raw` to the resident over a real socket and return what it answers.
    fn exchange(resident: &Resident, raw: &str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (server, _) = listener.accept().unwrap();
        client.write_all(raw.as_bytes()).unwrap();
        handle_resident(resident, server).unwrap();
        let mut got = String::new();
        client.read_to_string(&mut got).unwrap();
        got
    }

    fn upgrade(path_and_query: &str, token: Option<&str>, origin: Option<&str>) -> String {
        let mut raw = format!(
            "GET {path_and_query} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: Upgrade\r\n\
             Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
        );
        if let Some(token) = token {
            raw.push_str(&format!("X-Adjutant-Token: {token}\r\n"));
        }
        if let Some(origin) = origin {
            raw.push_str(&format!("Origin: {origin}\r\n"));
        }
        raw.push_str("\r\n");
        exchange(&resident(), &raw)
    }

    #[test]
    fn the_list_is_behind_the_token_like_any_other_route() {
        // What the list says (and that it names no port or token) is tested over directories of its own in
        // emulator_ctl.rs: this route reads the host's own, which a test must not depend on.
        let r = resident();
        let got = exchange(&r, "GET /api/emulators HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(got.starts_with("HTTP/1.1 403"), "{got}");
        let got = exchange(
            &r,
            "GET /api/emulators HTTP/1.1\r\nHost: x\r\nX-Adjutant-Token: wrong\r\n\r\n",
        );
        assert!(got.starts_with("HTTP/1.1 403"), "{got}");
    }

    #[test]
    fn a_board_the_resident_serves_does_not_answer_the_list() {
        let r = resident();
        let mut out = Vec::new();
        route_resident(
            &r,
            &request("GET", "/b/some-board/api/emulators", &[]),
            &mut out,
        )
        .unwrap();
        let got = String::from_utf8(out).unwrap();
        // There is no such board here, and so nothing to answer for it.
        assert!(got.starts_with("HTTP/1.1 404"), "{got}");
    }

    #[test]
    fn the_screen_needs_the_token_and_our_origin_like_the_terminal() {
        let own = format!("http://127.0.0.1:{PORT}");
        let path = "/api/emulators/screen?id=5554-Whatever";
        assert!(upgrade(path, None, Some(&own)).starts_with("HTTP/1.1 403"));
        assert!(upgrade(path, Some("wrong"), Some(&own)).starts_with("HTTP/1.1 403"));
        assert!(upgrade(path, Some(TOKEN), None).starts_with("HTTP/1.1 403"));
        assert!(
            upgrade(path, Some(TOKEN), Some("http://evil.example")).starts_with("HTTP/1.1 403")
        );
        // What follows (the emulator is looked up, and found or not) reads discovery, which the tests of
        // `serve_in` in emulator.rs do over a directory of their own.
    }

    #[test]
    fn the_screen_refuses_an_id_of_a_wrong_shape_before_looking_for_it() {
        let own = format!("http://127.0.0.1:{PORT}");
        for path in [
            "/api/emulators/screen",
            "/api/emulators/screen?id=",
            "/api/emulators/screen?id=..%2F..%2Fetc",
            "/api/emulators/screen?id=a%20b",
            "/api/emulators/screen?id=127.0.0.1:8554",
        ] {
            let got = upgrade(path, Some(TOKEN), Some(&own));
            assert!(got.starts_with("HTTP/1.1 400"), "{path}: {got}");
        }
    }

    fn post(path: &str, token: bool, origin: Option<&str>, body: &str) -> String {
        let mut raw = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        if token {
            raw.push_str(&format!("X-Adjutant-Token: {TOKEN}\r\n"));
        }
        if let Some(origin) = origin {
            raw.push_str(&format!("Origin: {origin}\r\n"));
        }
        raw.push_str("\r\n");
        raw.push_str(body);
        exchange(&resident(), &raw)
    }

    #[test]
    fn starting_and_ending_an_emulator_need_the_token_as_a_header_and_our_origin() {
        let own = format!("http://127.0.0.1:{PORT}");
        for path in [
            "/api/emulators/launch",
            "/api/emulators/stop",
            "/api/emulators/dismiss",
        ] {
            let body = r#"{"avd":"X","id":"x"}"#;
            assert!(
                post(path, false, Some(&own), body).starts_with("HTTP/1.1 403"),
                "{path}: no token"
            );
            assert!(
                post(path, true, None, body).starts_with("HTTP/1.1 403"),
                "{path}: no Origin"
            );
            assert!(
                post(path, true, Some("http://evil.example"), body).starts_with("HTTP/1.1 403"),
                "{path}: another site"
            );
            // The token in the URL is not enough for a POST.
            let via_url = exchange(
                &resident(),
                &format!(
                    "POST {path}?token={TOKEN} HTTP/1.1\r\nHost: x\r\nOrigin: {own}\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            );
            assert!(via_url.starts_with("HTTP/1.1 403"), "{path}: {via_url}");
            // Through, it is the route's own answer: a body that names nothing is a 400, and
            // nothing is started or stopped.
            assert!(
                post(path, true, Some(&own), "{}").starts_with("HTTP/1.1 400"),
                "{path}"
            );
        }
        // A GET of a POST route is no route.
        let got = exchange(
            &resident(),
            &format!(
                "GET /api/emulators/launch HTTP/1.1\r\nHost: x\r\nX-Adjutant-Token: {TOKEN}\r\n\r\n"
            ),
        );
        assert!(got.starts_with("HTTP/1.1 404"), "{got}");
    }

    #[test]
    fn a_page_that_is_not_a_websocket_gets_no_screen() {
        let r = resident();
        let got = exchange(
            &r,
            &format!(
                "GET /api/emulators/screen?id=a HTTP/1.1\r\nHost: x\r\nX-Adjutant-Token: {TOKEN}\r\n\r\n"
            ),
        );
        assert!(got.starts_with("HTTP/1.1 404"), "{got}");
    }
}

// ── the watches ──────────────────────────────────────────────────────────────

#[test]
fn the_watch_routes_name_one_repository_and_refuse_a_path_that_climbs() {
    assert_eq!(
        parsed("GET", "/api/watches/Acme/Widget"),
        Ok(Some(Route::Watch("acme/widget".into())))
    );
    assert_eq!(
        parsed("POST", "/api/watches/acme/widget"),
        Ok(Some(Route::ActOnWatch("acme/widget".into())))
    );
    assert_eq!(parsed("POST", "/api/watches"), Ok(Some(Route::AddWatch)));
    // Other shapes are other routes' or none: `repos` and the list are the resident's.
    assert_eq!(parsed("GET", "/api/watches"), Ok(None));
    assert_eq!(parsed("GET", "/api/watches/repos"), Ok(None));
    assert_eq!(parsed("GET", "/api/watches/a/b/c"), Ok(None));
    assert_eq!(parsed("PUT", "/api/watches/acme/widget"), Ok(None));
    assert_eq!(parsed("DELETE", "/api/watches/acme/widget"), Ok(None));
    // A segment is as `normalize_repo` takes it, and an encoding is never decoded into one.
    for bad in [
        "/api/watches/../widget",
        "/api/watches/acme/..",
        "/api/watches/acme/.",
        "/api/watches/-acme/widget",
        "/api/watches/ac%2Fme/widget",
        "/api/watches/acme/wid%20get",
        "/api/watches//widget",
        "/api/watches/acme/",
    ] {
        assert!(parsed("GET", bad).is_err(), "{bad}");
        assert!(parsed("POST", bad).is_err(), "{bad}");
    }
    // They are served by a board a hub serves too.
    assert!(!Route::<String>::Watch("a/b".into()).resident_only());
    assert!(!Route::<String>::AddWatch.resident_only());
    assert!(!Route::<String>::ActOnWatch("a/b".into()).resident_only());
}

#[test]
fn a_watch_is_changed_only_by_a_request_that_proves_the_page_sent_it() {
    for path in ["/api/watches", "/api/watches/acme/widget"] {
        let without_token = request("POST", path, &[("Origin", "http://127.0.0.1:4577")]);
        assert_eq!(
            super::auth::refuse("secret", 4577, &without_token).map(|r| r.0),
            Some(403)
        );
        let without_origin = request("POST", path, &TOKEN_HEADER);
        assert_eq!(
            super::auth::refuse("secret", 4577, &without_origin).map(|r| r.0),
            Some(403)
        );
        let elsewhere = request(
            "POST",
            path,
            &[
                ("X-Adjutant-Token", "secret"),
                ("Origin", "http://evil.example"),
            ],
        );
        assert_eq!(
            super::auth::refuse("secret", 4577, &elsewhere).map(|r| r.0),
            Some(403)
        );
        let page = request(
            "POST",
            path,
            &[
                ("X-Adjutant-Token", "secret"),
                ("Origin", "http://127.0.0.1:4577"),
            ],
        );
        assert_eq!(super::auth::refuse("secret", 4577, &page), None);
    }
}

fn watch_board(sandbox: &crate::testing::Sandbox) -> crate::board::Server {
    let repo = crate::kernel::identity::RepoInfo {
        main: "/tmp/acme-widget".to_string(),
        nwo: "acme/widget".to_string(),
        repo: "widget".to_string(),
        hub: None,
        slug: "acme-widget".to_string(),
        hub_name: "adjutant-acme-widget".to_string(),
        nwo_source: "dirname",
    };
    crate::board::Server {
        ctx: crate::registry::context_at(repo, sandbox.state()).unwrap(),
        token: "secret".to_string(),
        port: 0,
        resident: false,
        jules: Default::default(),
        hub_titles: Default::default(),
        last_lines: Default::default(),
        prompts: Default::default(),
        diffs: Default::default(),
        record_cache: Default::default(),
        machine: Default::default(),
        terminals: Default::default(),
        pr_poll: None,
        waits: Default::default(),
    }
}

/// What `route` answers for a request with `body`: the status code and the JSON.
fn send_json(
    server: &crate::board::Server,
    method: &str,
    path: &str,
    body: serde_json::Value,
) -> (u16, serde_json::Value) {
    let mut req = request(method, path, &TOKEN_HEADER);
    req.body = body.to_string().into_bytes();
    let (status, _, text) = answered(server, &req);
    let code = status.split(' ').nth(1).unwrap().parse().unwrap();
    (
        code,
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    )
}

fn the_inbox(server: &crate::board::Server) -> Vec<crate::mail::Entry> {
    crate::mail::pending(&server.ctx.state, &server.ctx.repo.slug).messages
}

#[test]
fn adding_a_watch_asks_the_hub_for_a_query_once_and_an_edit_of_the_condition_asks_again() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);

    let (code, added) = send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "Acme/Widget", "condition": "crashes", "writeAccessCheck": true}),
    );
    assert_eq!(code, 200, "{added}");
    assert_eq!(added["watch"]["repo"], "acme/widget");
    assert_eq!(added["watch"]["writeAccessCheck"], true);
    assert_eq!(added["watch"]["cleanupAfterDraft"], false);
    let (code, opted_in) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "cleanupAfterDraft": true}),
    );
    assert_eq!(code, 200, "{opted_in}");
    assert_eq!(opted_in["watch"]["cleanupAfterDraft"], true);
    assert_eq!(
        opted_in["watch"]["generation"],
        added["watch"]["generation"]
    );
    assert!(opted_in["asked"].is_null());
    assert_eq!(added["asked"], "posted");
    assert_eq!(added["askError"], serde_json::Value::Null);
    let waiting = the_inbox(&server);
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].kind, "watch");
    assert!(
        waiting[0]
            .tags
            .contains(&("watch-ask".into(), "query".into()))
    );
    assert!(
        waiting[0]
            .tags
            .contains(&("watch-repo".into(), "acme/widget".into()))
    );

    // A second watch of the same repository is refused and says nothing to the hub.
    let (code, again) = send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "other"}),
    );
    assert_eq!(code, 400);
    assert!(again["error"].as_str().unwrap().contains("already watched"));
    assert_eq!(the_inbox(&server).len(), 1);

    // A write access change is not a reason to make a query again; a new condition is, and the unread
    // ask for the old one does not stand in for it.
    let (code, edited) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "writeAccessCheck": false}),
    );
    assert_eq!(code, 200, "{edited}");
    assert_eq!(edited["asked"], serde_json::Value::Null);
    let (_, edited) = send_json(
        &server,
        "POST",
        "/api/watches/acme/widget",
        json!({"action": "edit", "condition": "something else"}),
    );
    assert_eq!(edited["asked"], "posted");
    assert_eq!(edited["watch"]["condition"], "something else");
    assert_eq!(edited["watch"]["cleanupAfterDraft"], true);
    assert_eq!(the_inbox(&server).len(), 2);
}

#[test]
fn a_proposed_query_is_confirmed_as_it_was_proposed_and_start_and_stop_move_the_watch() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "crashes"}),
    );
    let act =
        |body: serde_json::Value| send_json(&server, "POST", "/api/watches/acme/widget", body);

    // Nothing is proposed yet.
    let (code, refused) = act(json!({"action": "confirm", "query": "label:bug", "generation": 1}));
    assert_eq!(code, 400);
    assert!(refused["error"].as_str().unwrap().contains("proposed"));

    crate::watch::propose_query(&server.ctx, "acme/widget", "label:bug", 1).unwrap();
    let (_, shown) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    assert_eq!(shown["proposedQuery"], "label:bug");
    assert_eq!(shown["state"], "pending");
    assert_eq!(
        act(json!({"action": "confirm", "query": "label:p1", "generation": 1})).0,
        400
    );
    // The generation is part of what was shown: missing, or another, is refused and changes nothing.
    assert_eq!(
        act(json!({"action": "confirm", "query": "label:bug"})).0,
        400
    );
    assert_eq!(
        act(json!({"action": "confirm", "query": "label:bug", "generation": 2})).0,
        400
    );
    let (_, still) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    assert_eq!(still["proposedQuery"], "label:bug");

    let (code, confirmed) =
        act(json!({"action": "confirm", "query": "label:bug", "generation": 1, "start": true}));
    assert_eq!(code, 200, "{confirmed}");
    assert_eq!(confirmed["watch"]["running"], true);
    assert_eq!(confirmed["watch"]["query"], "label:bug");
    assert!(confirmed["watch"].get("proposedQuery").is_none());

    let (_, stopped) = act(json!({"action": "stop"}));
    assert_eq!(stopped["watch"]["running"], false);
    let (_, started) = act(json!({"action": "start"}));
    assert_eq!(started["watch"]["running"], true);
}

#[test]
fn a_watch_is_removed_by_a_request_and_can_be_added_again() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "crashes"}),
    );
    crate::watch::propose_query(&server.ctx, "acme/widget", "label:bug", 1).unwrap();
    crate::watch::confirm(&server.ctx, "acme/widget", "label:bug", 1, true).unwrap();
    let act =
        |body: serde_json::Value| send_json(&server, "POST", "/api/watches/acme/widget", body);

    // The page names the watch it showed: another one (added again since) is not removed.
    let (_, shown) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    let nonce = shown["nonce"].as_str().unwrap().to_string();
    for body in [
        json!({"action": "remove"}),
        json!({"action": "remove", "nonce": null}),
        json!({"action": "remove", "nonce": "  "}),
    ] {
        let (code, missing) = act(body);
        assert_eq!(code, 400);
        assert!(
            missing["error"]
                .as_str()
                .unwrap()
                .contains("nonce is required")
        );
    }
    let (code, refused) = act(json!({"action": "remove", "nonce": "another"}));
    assert_eq!(code, 400);
    assert!(refused["error"].as_str().unwrap().contains("not the watch"));
    assert_eq!(
        send_json(&server, "GET", "/api/watches/acme/widget", json!(null)).0,
        200
    );
    let (code, removed) = act(json!({"action": "remove", "nonce": nonce}));
    assert_eq!(code, 200, "{removed}");
    assert_eq!(removed["removed"]["repo"], "acme/widget");
    assert_eq!(removed["removed"]["openTasks"], json!([]));
    assert_eq!(removed["removed"]["claimedNotStarted"], json!([]));
    assert_eq!(
        send_json(&server, "GET", "/api/watches/acme/widget", json!(null)).0,
        400
    );
    // Nothing is left to remove.
    let (code, again) = act(json!({"action": "remove", "nonce": nonce}));
    assert_eq!(code, 400);
    assert!(again["error"].as_str().unwrap().contains("not watched"));

    let (code, added) = send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "crashes"}),
    );
    assert_eq!(code, 200, "{added}");
    // The generation goes on from the removed watch's.
    assert!(added["watch"]["generation"].as_u64().unwrap() > 2);
}

#[test]
fn a_bad_watch_request_is_a_400_that_changes_nothing() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    let post = |path: &str, body: serde_json::Value| send_json(&server, "POST", path, body).0;
    // A repository this hub may not watch, and one that is not a name.
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "other/repo", "condition": "x"})
        ),
        400
    );
    assert_eq!(
        post("/api/watches", json!({"repo": "../x", "condition": "x"})),
        400
    );
    // Missing and mistyped fields.
    assert_eq!(post("/api/watches", json!({"condition": "x"})), 400);
    assert_eq!(post("/api/watches", json!({"repo": "acme/widget"})), 400);
    // A blank string is absent, not a condition.
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "acme/widget", "condition": "   "})
        ),
        400
    );
    assert_eq!(
        post("/api/watches", json!({"repo": "  ", "condition": "x"})),
        400
    );
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "acme/widget", "condition": 1})
        ),
        400
    );
    assert_eq!(
        post(
            "/api/watches",
            json!({"repo": "acme/widget", "condition": "x", "writeAccessCheck": "yes"})
        ),
        400
    );
    assert_eq!(post("/api/watches", json!([1])), 400);
    assert!(
        crate::watch::list(&server.ctx.state, &server.ctx.repo.slug)
            .unwrap()
            .is_empty()
    );
    assert!(the_inbox(&server).is_empty());

    send_json(
        &server,
        "POST",
        "/api/watches",
        json!({"repo": "acme/widget", "condition": "x"}),
    );
    let act = |body: serde_json::Value| post("/api/watches/acme/widget", body);
    assert_eq!(act(json!({"action": "explode"})), 400);
    assert_eq!(act(json!({})), 400);
    assert_eq!(act(json!({"action": "edit"})), 400);
    assert_eq!(act(json!({"action": "confirm"})), 400);
    assert_eq!(act(json!({"action": "start"})), 400);
    // A watch that is not there.
    assert_eq!(
        post("/api/watches/acme/none", json!({"action": "stop"})),
        400
    );
    let (code, _) = send_json(&server, "GET", "/api/watches/acme/none", json!(null));
    assert_eq!(code, 400);
}

#[test]
fn a_watch_is_read_with_its_issues_and_a_parent_task_hub_cannot_add_one() {
    use serde_json::json;
    let sandbox = crate::testing::Sandbox::empty();
    let server = watch_board(&sandbox);
    crate::testing::seed_watch(&server.ctx.state, "acme-widget", "acme/widget", &[4]);
    let (code, doc) = send_json(&server, "GET", "/api/watches/acme/widget", json!(null));
    assert_eq!(code, 200);
    assert_eq!(doc["repo"], "acme/widget");
    assert_eq!(doc["poll"]["visibility"], "private");
    assert_eq!(doc["items"]["waiting"][0]["title"], "Issue 4");

    let mut parent = watch_board(&sandbox);
    parent.ctx.repo.hub = Some("ALPHA-1".to_string());
    let (code, refused) = send_json(
        &parent,
        "POST",
        "/api/watches",
        json!({"repo": "acme/other", "condition": "x"}),
    );
    assert_eq!(code, 400);
    assert!(refused["error"].as_str().unwrap().contains("own hub"));
    // A record left on a parent task's hub is neither shown nor started there: it would never be polled.
    crate::testing::seed_watch(
        &parent.ctx.state,
        &parent.ctx.repo.slug,
        "acme/widget",
        &[4],
    );
    for (method, path, body) in [
        ("GET", "/api/watches/acme/widget", json!(null)),
        (
            "POST",
            "/api/watches/acme/widget",
            json!({"action": "start"}),
        ),
        (
            "POST",
            "/api/watches/acme/widget",
            json!({"action": "stop"}),
        ),
        (
            "POST",
            "/api/watches/acme/widget",
            json!({"action": "edit", "condition": "x"}),
        ),
    ] {
        let (code, refused) = send_json(&parent, method, path, body);
        assert_eq!(code, 400, "{method} {path}");
        assert!(
            refused["error"].as_str().unwrap().contains("own hub"),
            "{refused}"
        );
    }
}

#[test]
fn the_page_has_the_watch_entry_list_and_scripts_before_main() {
    for piece in [
        "id=\"nav-watch\"",
        "data-action=\"watch\"",
        "data-action=\"watch-add\"",
        "id=\"watch-list\"",
        "id=\"watch-rows\"",
        "id=\"watch-info\"",
        "id=\"watch-item-side\"",
    ] {
        assert_eq!(UI_HTML.matches(piece).count(), 1, "{piece}");
    }
    // The model comes before what draws from it, and the dialog after the layer stack it pushes to.
    let at = |piece: &str| {
        assert_eq!(UI_HTML.matches(piece).count(), 1, "{piece}");
        UI_HTML.find(piece).unwrap()
    };
    assert!(at("function watchFormView") < at("function watchRenderChrome"));
    assert!(at("const dialogStack = ") < at("function openWatchDialog"));
    assert!(at("function openWatchDialog") < at("boot();"));
}

#[test]
fn the_persona_routes_are_every_boards_and_the_icon_takes_a_key_and_never_a_path() {
    assert_eq!(parsed("GET", "/api/personas"), Ok(Some(Route::Personas)));
    assert_eq!(
        parsed("POST", "/api/personas"),
        Ok(Some(Route::SetPersonas))
    );
    assert_eq!(
        parsed("GET", "/api/personas/icon/file:01.png"),
        Ok(Some(Route::PersonaIcon("file:01.png".to_string())))
    );
    let tasks_route = |query: &[(&str, &str)]| {
        let mut req = request("GET", "/api/personas/tasks", &[]);
        req.query = query
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        Route::parse(&req)
    };
    assert_eq!(
        tasks_route(&[("key", "file:01.png")]),
        Ok(Some(Route::PersonaTasks("file:01.png".to_string())))
    );
    assert_eq!(
        tasks_route(&[("key", "kuri")]),
        Ok(Some(Route::PersonaTasks("kuri".to_string())))
    );
    assert!(tasks_route(&[]).is_err());
    assert!(tasks_route(&[("key", "   ")]).is_err());
    let too_long = "a".repeat(129);
    assert!(tasks_route(&[("key", &too_long)]).is_err());
    assert_eq!(parsed("POST", "/api/personas/tasks"), Ok(None));
    // Only a GET reads an image; nothing is written through this path.
    assert_eq!(parsed("POST", "/api/personas/icon/file:01.png"), Ok(None));
    assert_eq!(parsed("DELETE", "/api/personas"), Ok(None));
    for route in [
        Route::<String>::Personas,
        Route::SetPersonas,
        Route::PersonaIcon("k".to_string()),
        Route::PersonaTasks("k".to_string()),
    ] {
        assert!(!route.resident_only());
    }
}

#[test]
fn state_etag_and_matches_etag_handle_exact_lists_weak_and_missing() {
    let a = state_etag("{\"now\":0,\"tasks\":[]}");
    let a_again = state_etag("{\"now\":0,\"tasks\":[]}");
    let b = state_etag("{\"now\":0,\"tasks\":[{\"id\":\"t1\"}]}");
    assert_eq!(a, a_again);
    assert_ne!(a, b);
    assert!(a.starts_with('"') && a.ends_with('"'), "{a}");
    let hex = &a[1..a.len() - 1];
    assert_eq!(hex.len(), 16, "{a}");
    assert!(hex.bytes().all(|c| c.is_ascii_hexdigit()), "{a}");

    assert!(matches_etag(Some(&a), &a));
    assert!(matches_etag(
        Some(&format!("\"0000000000000000\", {a}")),
        &a
    ));
    assert!(matches_etag(Some(&format!("W/{a}")), &a));
    assert!(matches_etag(
        Some(&format!(
            "\"0000000000000000\", W/{a}, \"ffffffffffffffff\""
        )),
        &a
    ));
    assert!(!matches_etag(Some(&b), &a));
    assert!(!matches_etag(Some(""), &a));
    assert!(!matches_etag(None, &a));
    assert!(matches_etag(Some("*"), &a));
    assert!(matches_etag(Some(" * "), &a));
}

#[test]
fn the_page_sends_if_none_match_and_reads_the_server_clock_header() {
    for piece in [
        "function boardStateApi(",
        "'If-None-Match'",
        "'X-Adjutant-Now'",
        "function withText(",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
}

#[test]
fn api_state_returns_etag_and_answers_304_when_if_none_match_matches() {
    let sandbox = crate::testing::Sandbox::empty();
    let (server, _id) = board_with_report(&sandbox, "<p>x</p>");
    let mut first = request("GET", "/api/state", &TOKEN_HEADER);
    first.query = vec![("sessions".to_string(), "0".to_string())];
    let (status, headers, body) = answered(&server, &first);
    assert_eq!(status, "HTTP/1.1 200 OK");
    assert!(!body.is_empty());
    let etag = headers
        .lines()
        .find_map(|l| l.strip_prefix("ETag: "))
        .expect("ETag header on 200");
    assert!(
        headers.lines().any(|l| l.starts_with("X-Adjutant-Now: ")),
        "{headers}"
    );

    let mut second = request(
        "GET",
        "/api/state",
        &[("X-Adjutant-Token", "secret"), ("If-None-Match", etag)],
    );
    second.query = vec![("sessions".to_string(), "0".to_string())];
    let (status304, headers304, body304) = answered(&server, &second);
    assert_eq!(status304, "HTTP/1.1 304 Not Modified");
    assert_eq!(body304, "");
    assert!(
        !headers304.to_ascii_lowercase().contains("content-length"),
        "{headers304}"
    );
    assert!(
        headers304.lines().any(|l| l == format!("ETag: {etag}")),
        "{headers304}"
    );
    assert!(
        headers304
            .lines()
            .any(|l| l.starts_with("X-Adjutant-Now: ")),
        "{headers304}"
    );
}
