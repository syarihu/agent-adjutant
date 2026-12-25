//! A shared Codex app-server runs hooks outside the terminal process tree.
//! Carry a per-launch id through the initial prompt, which a child does not inherit.
use super::*;

const PREFIX: &str = "[adjutant-launch ";

impl StartedOn {
    pub(crate) fn launch_prompt(&mut self, prompt: &str) -> Result<String, String> {
        if self.agent != "codex"
            || self
                .runner
                .split_whitespace()
                .any(|w| matches!(w, "--no-daemon" | "exec"))
        {
            return Ok(prompt.to_owned());
        }
        let id = new_session_id()?;
        let marked = format!("{PREFIX}{id}]\n{prompt}");
        self.codex_launch = Some(id);
        Ok(marked)
    }

    // Only the live record, never the saved resume metadata.
    pub(super) fn write_launch(&self, fields: &mut serde_json::Map<String, Value>) {
        self.write_into(fields);
        if let Some(id) = &self.codex_launch {
            fields.insert("codexLaunch".into(), json!(id));
        }
    }
}

pub(super) fn daemon_pid(home: &str) -> Option<u32> {
    let path = Path::new(home).join("app-server-daemon/daemon.pid");
    let data = crate::infra::fs::read_json(&path)?;
    u32::try_from(data["pid"].as_u64()?).ok()
}

pub(super) fn normalize(
    root: &Path,
    table: &ProcessTable,
    event: &AgentEvent,
) -> Option<AgentEvent> {
    if event.agent != "codex" || event.pid? != daemon_pid(event.config_dir.as_deref()?)? {
        return None;
    }
    // A missing pid preserves a prior successful join on later hooks. Unidentified
    // sessions use the ordinary silence timeout, never the daemon's lifetime.
    let mut normalized = event.clone();
    normalized.pid = None;
    if event.agent_id.is_none()
        && let HookEvent::UserPromptSubmit {
            prompt: Some(prompt),
            ..
        } = &mut normalized.hook
        && let Some((id, text)) = prompt
            .strip_prefix(PREFIX)
            .and_then(|s| s.split_once("]\n"))
        && let Some(pid) = owner(root, table, event, id)
    {
        normalized.pid = Some(pid);
        *prompt = text.to_owned();
    }
    Some(normalized)
}

fn owner(root: &Path, table: &ProcessTable, event: &AgentEvent, id: &str) -> Option<u32> {
    let live = |pid: Option<u64>, start: Option<&str>| {
        let pid = u32::try_from(pid?).ok()?;
        (same_start(&table.started(pid)?, start?) == Sameness::Same).then_some(pid)
    };
    let mut found = None;
    // The marker is visible to the user. Replaying the prompt in another
    // thread must not replace an already linked conversation.
    let accepts = |saved: Option<String>| saved.is_none_or(|s| s == event.session_id);
    if let Some(tree) = event.cwd.as_deref().map(Path::new)
        && let Recorded::Found(worker) = read_worker_record(tree)
        && worker.other.get("codexLaunch").and_then(Value::as_str) == Some(id)
    {
        if !accepts(worker_talk_id(tree)) {
            return None;
        }
        found = live(worker.pid, worker.anchor());
    }
    for (slug, hub) in hub_records(root) {
        if hub.other.get("codexLaunch").and_then(Value::as_str) == Some(id) {
            if found.is_some() || !accepts(hub_talk_id(root, &slug)) {
                return None;
            }
            found = live(hub.pid, recorded_anchor(&hub));
        }
    }
    found
}
