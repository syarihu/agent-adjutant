//! `agents`: the registry laid out by the config, over what is built in.
//!
//! Merged per field, repository over `defaults` over the top level. A `null` field drops what
//! was inherited for it, a `null` agent drops everything inherited for that name, and a blank
//! string is the same as not said. Nothing here fails: what cannot be used is said in
//! `warnings` and left out.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::Settings;
use super::resolve::shape_of;
use crate::kernel::agents::{
    AgentDef, Capabilities, Role, builtin_agents, builtin_commands, builtin_review_runner, program,
    registry_on,
};
use crate::kernel::runner::{self, check_model};

const FIELDS: [&str; 9] = [
    "runner",
    "resumeRunner",
    "hubRunner",
    "hubResumeRunner",
    "model",
    "args",
    "workerArgs",
    "hubArgs",
    "selfReviewRunner",
];

/// The placeholders of the other commands, which a review command is not given.
const REVIEW_UNFILLED: [&str; 7] = [
    "{prompt}",
    "{sessionId}",
    "{name}",
    "{args}",
    "{worktree}",
    "{title}",
    "{settings}",
];

/// Names that already mean something where an agent is named.
const RESERVED: [&str; 4] = ["auto", "generic", "claude-code", "antigravity"];

/// What the levels have said about one agent so far.
#[derive(Default)]
struct Said {
    text: BTreeMap<&'static str, String>,
    lists: BTreeMap<&'static str, Vec<String>>,
}

fn is_name(name: &str) -> bool {
    let mut chars = name.chars();
    name.len() <= 32
        && matches!(chars.next(), Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-'))
}

pub(super) fn resolve_agents(
    root: &Map<String, Value>,
    defaults: &Map<String, Value>,
    entry: &Map<String, Value>,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, AgentDef> {
    let mut said: BTreeMap<String, Said> = BTreeMap::new();
    for (place, level) in [
        ("", root),
        ("defaults: ", defaults),
        ("this repository: ", entry),
    ] {
        // A level of the wrong shape was already reported by `check_shapes`.
        let Some(agents) = level.get("agents").and_then(Value::as_object) else {
            continue;
        };
        for (name, value) in agents {
            if name.starts_with("//") {
                continue;
            }
            if RESERVED.contains(&name.as_str()) {
                warnings.push(format!(
                    "{place}agents.{name} is a reserved name ({}): ignored",
                    RESERVED.join(", ")
                ));
                continue;
            }
            if !is_name(name) {
                warnings.push(format!(
                    "{place}agents.{name} is not an agent name (a-z, 0-9, _ or -, at most 32, \
                     starting with a letter or digit): ignored"
                ));
                continue;
            }
            match value {
                Value::Null => {
                    said.remove(name);
                }
                Value::Object(fields) => {
                    let agent = said.entry(name.clone()).or_default();
                    read_level(&format!("{place}agents.{name}"), fields, agent, warnings);
                }
                other => warnings.push(format!(
                    "{place}agents.{name} is {} but has to be an object: ignored",
                    shape_of(other)
                )),
            }
        }
    }

    let mut registry = builtin_agents();
    for name in registry.keys().cloned().collect::<Vec<_>>() {
        if let Some(mut said) = said.remove(&name) {
            let agent = lay_over_builtin(&name, &mut said, warnings);
            registry.insert(name, agent);
        }
    }
    for (name, mut said) in said {
        let Some(command) = said.text.remove("runner") else {
            warnings.push(format!(
                "agents.{name} has no runner, so it is not registered"
            ));
            continue;
        };
        let mut agent = AgentDef {
            runner: command,
            resume_runner: said.text.remove("resumeRunner"),
            hub_runner: said.text.remove("hubRunner"),
            hub_resume_runner: said.text.remove("hubResumeRunner"),
            self_review_runner: said.text.remove("selfReviewRunner"),
            model: None,
            args: Vec::new(),
            worker_args: Vec::new(),
            hub_args: Vec::new(),
            capabilities: Capabilities::default(),
        };
        take_extras(&mut said, &mut agent);
        finish(&name, &mut agent, warnings);
        registry.insert(name, agent);
    }
    registry
}

fn read_level(
    place: &str,
    fields: &Map<String, Value>,
    agent: &mut Said,
    warnings: &mut Vec<String>,
) {
    for (key, value) in fields {
        if key.starts_with("//") {
            continue;
        }
        let Some(&field) = FIELDS.iter().find(|field| *field == key) else {
            warnings.push(format!(
                "{place}.{key} is not a field of an agent ({}): ignored",
                FIELDS.join(", ")
            ));
            continue;
        };
        if value.is_null() {
            agent.text.remove(field);
            agent.lists.remove(field);
            continue;
        }
        if matches!(field, "args" | "workerArgs" | "hubArgs") {
            let list: Option<Vec<String>> = value.as_array().and_then(|items| {
                items
                    .iter()
                    .map(|item| item.as_str().map(str::to_string))
                    .collect()
            });
            match list {
                Some(list) => {
                    agent.lists.insert(field, list);
                }
                None => warnings.push(format!(
                    "{place}.{field} has to be an array of strings: ignored"
                )),
            }
            continue;
        }
        let Some(text) = value.as_str() else {
            warnings.push(format!(
                "{place}.{field} is {} but has to be a string: ignored",
                shape_of(value)
            ));
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if field == "model"
            && let Err(refusal) = check_model(text)
        {
            warnings.push(format!("{place}.model is ignored: {refusal}"));
            continue;
        }
        agent.text.insert(field, text.to_string());
    }
}

fn take_extras(said: &mut Said, agent: &mut AgentDef) {
    agent.model = said.text.remove("model");
    agent.args = said.lists.remove("args").unwrap_or_default();
    agent.worker_args = said.lists.remove("workerArgs").unwrap_or_default();
    agent.hub_args = said.lists.remove("hubArgs").unwrap_or_default();
}

fn lay_over_builtin(name: &str, said: &mut Said, warnings: &mut Vec<String>) -> AgentDef {
    let [runner, resume, hub, hub_resume] =
        builtin_commands(name).expect("only built-in names are laid over");
    let mut command = |start_key: &str, resume_key: &str, start: &str, resume: &str| {
        let said_start = said.text.remove(start_key);
        let said_resume = said.text.remove(resume_key);
        // A changed start command without a resume command of its own: the built-in one
        // would reopen the session differently from how it was started.
        let changed = said_start.as_deref().is_some_and(|own| own != start);
        let resume = said_resume.or_else(|| (!changed).then(|| resume.to_string()));
        (
            said_start.unwrap_or_else(|| start.to_string()),
            resume,
            changed,
        )
    };
    let (runner, resume_runner, changed) = command("runner", "resumeRunner", runner, resume);
    let (hub_runner, hub_resume_runner, hub_changed) =
        command("hubRunner", "hubResumeRunner", hub, hub_resume);
    let self_review_runner = said
        .text
        .remove("selfReviewRunner")
        .or_else(|| builtin_review_runner(name).map(str::to_string));
    let mut agent = AgentDef {
        runner,
        resume_runner,
        hub_runner: Some(hub_runner),
        hub_resume_runner,
        self_review_runner,
        model: None,
        args: Vec::new(),
        worker_args: Vec::new(),
        hub_args: Vec::new(),
        capabilities: Capabilities::default(),
    };
    take_extras(said, &mut agent);
    finish(name, &mut agent, warnings);
    for (missing, changed, start, resume, reason) in [
        (
            agent.resume_runner.is_none(),
            changed,
            "runner",
            "resumeRunner",
            &mut agent.capabilities.resume,
        ),
        (
            agent.hub_resume_runner.is_none(),
            hub_changed,
            "hubRunner",
            "hubResumeRunner",
            &mut agent.capabilities.hub_resume,
        ),
    ] {
        if missing && changed {
            *reason = crate::kernel::agents::Resume::No {
                reason: format!(
                    "{start} is changed and no {resume} is given, so the built-in resume command \
                     would reopen it differently"
                ),
            };
        }
    }
    agent
}

/// What holds only of the merged entry: arguments that cannot be passed, commands that cannot
/// do what they are for, and what the agent can do.
fn finish(name: &str, agent: &mut AgentDef, warnings: &mut Vec<String>) {
    let kind = runner::registry_program(&agent.runner);
    if program(&kind).is_some() {
        for (field, list) in [
            ("args", &mut agent.args),
            ("workerArgs", &mut agent.worker_args),
            ("hubArgs", &mut agent.hub_args),
        ] {
            let names_model = list.iter().any(|arg| {
                arg == "--model"
                    || arg == "-m"
                    || arg.starts_with("--model=")
                    || arg.starts_with("-m=")
            });
            if names_model {
                list.clear();
                warnings.push(format!(
                    "agents.{name}.{field} chooses a model: ignored, set agents.{name}.model instead"
                ));
            }
        }
    }
    // The prompt is read on stdin and a review is no session, so nothing but the model is
    // filled in. A command that asks for more would be run with the braces still in it.
    if let Some(template) = &agent.self_review_runner
        && let Some(unfilled) = REVIEW_UNFILLED
            .iter()
            .find(|placeholder| template.contains(*placeholder))
    {
        warnings.push(format!(
            "agents.{name}.selfReviewRunner is ignored: {unfilled} is not filled in there (the \
             prompt is read on stdin, and only {{model}} is replaced)"
        ));
        agent.self_review_runner = builtin_review_runner(name).map(str::to_string);
    }
    let builtin = builtin_commands(name);
    for (index, role, field, template) in [
        (0, Role::Worker, "runner", Some(&agent.runner)),
        (
            1,
            Role::Worker,
            "resumeRunner",
            agent.resume_runner.as_ref(),
        ),
        (2, Role::Hub, "hubRunner", agent.hub_runner.as_ref()),
        (
            3,
            Role::Hub,
            "hubResumeRunner",
            agent.hub_resume_runner.as_ref(),
        ),
    ] {
        let Some(template) = template else {
            continue;
        };
        let program = runner::registry_program(template);
        if !template.contains("{args}") && program != "claude" && !agent.args_for(role).is_empty() {
            warnings.push(format!(
                "agents.{name}.{field} has no {{args}}, so its extra arguments are not passed"
            ));
        }
        let own = builtin.is_none_or(|commands| commands[index] != template);
        if !own {
            continue;
        }
        if index % 2 == 1 && !runner::records_session(Some(template), "") {
            warnings.push(format!(
                "agents.{name}.{field} has no {{sessionId}}, so it cannot be resumed"
            ));
        }
        if role == Role::Hub && kind == "claude" && !template.contains("{name}") {
            warnings.push(format!(
                "agents.{name}.{field} has no {{name}}: the hub still runs, but nothing a person \
                 reads will show which session it is"
            ));
        }
    }
    // A worker says so when it is started; a hub has nowhere to say it.
    if agent.model.is_some()
        && let Some(template) = &agent.hub_runner
        && let runner::ModelSlot::Refused(reason) = runner::registry_model_slot(template)
    {
        warnings.push(format!(
            "agents.{name}.model is not passed to a hub: agents.{name}.hubRunner {reason}"
        ));
    }
    agent.capabilities = Capabilities::of(agent);
}

/// Say which models and arguments of `agents` a legacy key switches off.
pub(super) fn warn_switched_off(settings: &Settings, warnings: &mut Vec<String>) {
    for role in [Role::Worker, Role::Hub] {
        if registry_on(settings, role) {
            continue;
        }
        let mut unused = Vec::new();
        for (name, agent) in &settings.agents {
            let role_args = match role {
                Role::Worker => ("workerArgs", &agent.worker_args),
                Role::Hub => ("hubArgs", &agent.hub_args),
            };
            if agent.model.is_some() {
                unused.push(format!("agents.{name}.model"));
            }
            for (field, list) in [("args", &agent.args), role_args] {
                if !list.is_empty() {
                    unused.push(format!("agents.{name}.{field}"));
                }
            }
        }
        if unused.is_empty() {
            continue;
        }
        let set = match role {
            Role::Worker => [&settings.agent_runner, &settings.agent_resume_runner],
            Role::Hub => [&settings.hub_runner, &settings.hub_resume_runner],
        };
        let keys: Vec<&str> = role
            .legacy_keys()
            .into_iter()
            .zip(set)
            .filter_map(|(key, value)| value.as_ref().map(|_| key))
            .collect();
        warnings.push(format!(
            "{} set, so {} not used for {}",
            match keys.as_slice() {
                [one] => format!("{one} is"),
                many => format!("{} are", many.join(" and ")),
            },
            match unused.as_slice() {
                [one] => format!("{one} is"),
                many => format!("{} are", many.join(", ")),
            },
            match role {
                Role::Worker => "workers",
                Role::Hub => "hubs",
            }
        ));
    }
}
