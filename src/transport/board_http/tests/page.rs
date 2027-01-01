//! The page's text: what it has, and in what order.

use std::collections::BTreeSet;

use super::super::assets::UI_HTML;
use super::fixtures::*;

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
    assert!(UI_HTML.contains(
        "const SIDE_ORDER = ['qa', 'emulator', 'reports', 'markdown', 'pins', 'phone'];"
    ));
    // 「エミュレータ」 is the second: it registers its object by name after the first's, with the tabs frame loaded before it.
    assert_eq!(
        UI_HTML
            .matches("emuStrip = sideToolsRegister(emuReg);")
            .count(),
        1
    );
    assert!(UI_HTML.contains("id: 'emulator', icon: 'android'"));
    assert!(UI_HTML.contains("id: 'phone', icon: 'phonelink'"));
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
    let panel = include_str!("../../../ui/task-panel.js");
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
fn the_hand_over_is_offered_beside_the_reset() {
    let body = |name: &str| {
        let from = UI_HTML.split(name).nth(1).unwrap();
        from[..from.find("\n\u{7d}\n").unwrap()].to_string()
    };
    assert!(body("function sessionButtons").contains("hubHandOverButton(s)"));
    let bar = body("function termBarHtml");
    let reset = bar.find("actionButtonHtml(reset)").unwrap();
    assert!(reset < bar.find("actionButtonHtml(handOver)").unwrap());
    assert!(bar.contains("hubHandOverPillHtml(hub)"));
    let detail = body("function hubDetailHtml");
    assert!(detail.contains("handOverSuggestionHtml(h, s)"));
    assert!(detail.contains("handOverPanelButtonHtml(handOver,"));
    for piece in [
        "引き継いでリセット",
        "const CONTEXT_WARN_PERCENT = 70;",
        "ctx >= CONTEXT_WARN_PERCENT ? ' warn'",
        "data-wk-hand-over-cancel",
        "'hand-over-cancel'",
        "handOver?.stopping",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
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
        "TOKEN_STORAGE_KEY",
    ] {
        assert!(UI_HTML.contains(piece), "{piece}");
    }
    assert!(!UI_HTML.contains("'?token=' + encodeURIComponent(TOKEN)"));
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
    // 「依頼する」 is one button of the list column (its top, or its lower right on a phone), routed through the page's `data-action` handler; the usage is pinned under the lists.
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
    assert!(!include_str!("../../../ui/card-dialog.js").contains("bindDecide("));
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

#[test]
fn the_page_shows_a_report_in_a_sandbox_that_cannot_reach_it() {
    assert!(UI_HTML.contains(super::super::report::REPORT_POLICY));
    assert!(UI_HTML.contains("sandbox=\"allow-scripts\""));
    assert!(UI_HTML.contains("referrerpolicy=\"no-referrer\""));
    assert!(!UI_HTML.contains("allow-same-origin"));
}

#[test]
fn the_page_has_the_watch_entry_list_and_scripts_before_main() {
    for piece in [
        "id=\"nav-watch\"",
        "data-action=\"watch-add\"",
        "id=\"watch-list\"",
        "id=\"watch-rows\"",
        "id=\"watch-info\"",
        "id=\"watch-item-side\"",
    ] {
        assert_eq!(UI_HTML.matches(piece).count(), 1, "{piece}");
    }
    // One in the desktop rail, one in the phone overflow menu behind その他.
    assert_eq!(UI_HTML.matches("data-action=\"watch\"").count(), 2);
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
