//! What the board chose for each role of a repository: the file beside the config, and how it
//! is read.
//!
//! Beside the config and not in the state directory, because the resolver reads it and knows no
//! state root. The board does not edit `config.json`, so its choice is a file of its own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::RoleKey;
use super::resolve::shape_of;

/// The board's choices for one repository, as `resolve_config` read them. The default is "the
/// board chose nothing".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleChoices {
    /// The file they are read from, for what names it.
    pub path: String,
    pub chosen: BTreeMap<RoleKey, String>,
    /// Why the file is there and cannot be used. Fresh starts are refused while it is, since
    /// what was chosen is not known.
    pub unreadable: Option<String>,
}

/// `<config file stem>.roles.json` in the config's own directory. The path is taken as it is,
/// never through the link `config.json` may be.
pub fn role_choices_path(config: &Path) -> PathBuf {
    let mut name = config.file_stem().unwrap_or_default().to_os_string();
    name.push(".roles.json");
    config.with_file_name(name)
}

/// The whole file, empty when there is none. An error when something is there that cannot be
/// read as the choices: a caller that writes must then leave it alone.
pub fn role_choices_document(path: &Path) -> Result<Map<String, Value>, String> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(e) => return Err(e.to_string()),
        Ok(_) => {}
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&text).map_err(|e| format!("not valid JSON: {e}"))?;
    let Value::Object(document) = value else {
        return Err(format!("it is {} and not an object", shape_of(&value)));
    };
    if let Some(repos) = document.get("repos")
        && !repos.is_object()
    {
        return Err(format!("repos is {} and not an object", shape_of(repos)));
    }
    Ok(document)
}

/// The key `nwo` is kept under in `repos`, however it was cased when it was written.
pub fn role_choices_key(repos: &Map<String, Value>, nwo: &str) -> Option<String> {
    repos
        .get_key_value(nwo)
        .or_else(|| repos.iter().find(|(key, _)| key.eq_ignore_ascii_case(nwo)))
        .map(|(key, _)| key.clone())
}

/// What the file says for `nwo`.
pub fn read_role_choices(path: &Path, nwo: &str) -> RoleChoices {
    let mut choices = RoleChoices {
        path: path.to_string_lossy().to_string(),
        ..RoleChoices::default()
    };
    match chosen_for(path, nwo) {
        Ok(chosen) => choices.chosen = chosen,
        Err(why) => choices.unreadable = Some(why),
    }
    choices
}

fn chosen_for(path: &Path, nwo: &str) -> Result<BTreeMap<RoleKey, String>, String> {
    role_choices_of(&role_choices_document(path)?, nwo)
}

/// What `document` chooses for `nwo`, or why its entry cannot be used. The one set of rules for
/// reading the file and for writing into it, so that nothing is written into an entry that
/// would then not be read.
pub fn role_choices_of(
    document: &Map<String, Value>,
    nwo: &str,
) -> Result<BTreeMap<RoleKey, String>, String> {
    let Some(repos) = document.get("repos").and_then(Value::as_object) else {
        return Ok(BTreeMap::new());
    };
    let Some(entry) = role_choices_key(repos, nwo).and_then(|key| repos.get(&key)) else {
        return Ok(BTreeMap::new());
    };
    let Value::Object(entry) = entry else {
        return Err(format!(
            "the entry of {nwo} is {} and not an object",
            shape_of(entry)
        ));
    };
    let mut chosen = BTreeMap::new();
    for role in RoleKey::ALL {
        match entry.get(role.as_str()) {
            None | Some(Value::Null) => {}
            Some(Value::String(name)) => {
                if !name.trim().is_empty() {
                    chosen.insert(role, name.trim().to_string());
                }
            }
            Some(other) => {
                return Err(format!(
                    "{} of {nwo} is {} and not a string",
                    role.as_str(),
                    shape_of(other)
                ));
            }
        }
    }
    Ok(chosen)
}
