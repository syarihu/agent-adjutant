//! Which agent does each role of a repository, for the board's settings screen.
//!
//! Everything about precedence is worked out here, by the resolver the starts use, so that the
//! page only words what it is given. What the choice of the board leaves behind is asked of the
//! same resolver with no choices at all.

use serde::Serialize;

use crate::kernel::agents::{
    Role, default_command, program_of_process, registry_on, role_agent, role_agent_refusal,
    role_refusal,
};
use crate::kernel::config::{
    OlderKey, RoleKey, RoleSource, Settings, config_path, resolve_config,
    resolve_config_without_choices, role_choices_path,
};
use crate::task::{review_engine_refusal, standing_review_line};

/// Everything the settings section shows of one repository.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RolesView {
    pub repository: String,
    /// The file the board's choices are saved in.
    pub path: String,
    /// Why that file cannot be read. Nothing new is started while it is so.
    pub unreadable: Option<String>,
    pub roles: Vec<RoleView>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleView {
    /// `hub`, `worker` or `selfReview`.
    pub role: &'static str,
    /// The agent the board chose, `None` when it chose none.
    pub board: Option<String>,
    pub current: InForce,
    /// What the role would come to with no choice of the board's.
    pub without_board: InForce,
    pub options: Vec<RoleOption>,
}

/// What a fresh start of a role runs, and where that is said.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InForce {
    /// The registered agent (or `auto`, or the value of `reviewEngine`); `None` where an older
    /// command key runs the role and no agent is involved.
    pub agent: Option<String>,
    /// The command line it runs, placeholders and all. `None` for a self-review the worker does
    /// as its procedure says, and for a choice that cannot be used.
    pub command: Option<String>,
    pub program: Option<String>,
    /// `None` is what is built in.
    pub source: Option<RoleSource>,
    /// The older key that has its say, when it is one of them that does.
    pub older_key: Option<&'static str>,
    /// The older keys that are set and not in effect.
    pub set_aside: Vec<OlderKey>,
    /// Why a start would be refused.
    pub refusal: Option<String>,
}

/// One agent a role can be given.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleOption {
    pub name: String,
    pub registered: bool,
    /// Why it cannot do this role.
    pub refusal: Option<String>,
}

/// The settings of `nwo` as a start would read them now.
pub fn roles(nwo: &str) -> Result<RolesView, String> {
    let settings = resolve_config(nwo)?.settings;
    let without = resolve_config_without_choices(nwo)?.settings;
    Ok(RolesView {
        repository: nwo.to_string(),
        path: role_choices_path(&config_path())
            .to_string_lossy()
            .to_string(),
        unreadable: settings.roles.unreadable.clone(),
        roles: RoleKey::ALL
            .iter()
            .map(|role| {
                let board = settings
                    .roles
                    .get(*role)
                    .filter(|choice| choice.source == RoleSource::Board)
                    .map(|choice| choice.name.clone());
                RoleView {
                    role: role.as_str(),
                    current: in_force(&settings, *role),
                    without_board: in_force(&without, *role),
                    options: options(&settings, *role, board.as_deref()),
                    board,
                }
            })
            .collect(),
    })
}

fn in_force(settings: &Settings, role: RoleKey) -> InForce {
    let choice = settings.roles.get(role);
    let older = match choice {
        Some(_) => None,
        None => settings.roles.older.get(&role),
    };
    let mut out = InForce {
        agent: None,
        command: None,
        program: None,
        source: choice.map(|c| c.source).or(older.map(|o| o.level)),
        older_key: older.map(|o| o.key),
        set_aside: choice.map(|c| c.set_aside.clone()).unwrap_or_default(),
        refusal: role_refusal(settings, role).err(),
    };
    // A choice that names nothing that can run has no command to show. An unreadable file
    // refuses too, and says nothing about the command.
    let unusable = choice.is_some() && out.refusal.is_some() && settings.roles.unreadable.is_none();
    match role {
        RoleKey::Hub | RoleKey::Worker => {
            let session = match role {
                RoleKey::Hub => Role::Hub,
                _ => Role::Worker,
            };
            out.agent =
                registry_on(settings, session).then(|| role_agent(settings, session).to_string());
            if !unusable {
                let command = default_command(settings, session);
                out.program = Some(command.program());
                out.command = Some(command.template);
            }
        }
        RoleKey::SelfReview => {
            let agent = match (choice, older) {
                (Some(choice), _) => choice.name.clone(),
                (None, Some(_)) => settings.review_engine.as_str().to_string(),
                (None, None) => "auto".to_string(),
            };
            if choice.is_none() && out.refusal.is_none() {
                out.refusal = review_engine_refusal(&settings.review_engine);
            }
            if !unusable {
                out.command = review_command_of(settings, &agent);
            }
            out.agent = Some(agent);
        }
    }
    out
}

/// The command the self-review by `agent` runs for the worker these settings start, where it is
/// done by one.
fn review_command_of(settings: &Settings, agent: &str) -> Option<String> {
    let program = default_command(settings, Role::Worker).program();
    standing_review_line(
        agent,
        program_of_process(&program).map(|program| program.name),
        &settings.agents,
        settings.roles.self_review.is_some(),
        settings.roles.worker.is_some(),
    )
    .map(|line| line.template.to_string())
}

fn options(settings: &Settings, role: RoleKey, board: Option<&str>) -> Vec<RoleOption> {
    let mut names: Vec<&str> = Vec::new();
    if role == RoleKey::SelfReview {
        names.push("auto");
    }
    names.extend(settings.agents.keys().map(String::as_str));
    // What the board chose is listed even when it is no longer registered.
    if let Some(chosen) = board
        && !names.contains(&chosen)
    {
        names.push(chosen);
    }
    names
        .into_iter()
        .map(|name| RoleOption {
            name: name.to_string(),
            registered: name == "auto" && role == RoleKey::SelfReview
                || settings.agents.contains_key(name),
            refusal: role_agent_refusal(settings, role, name),
        })
        .collect()
}
