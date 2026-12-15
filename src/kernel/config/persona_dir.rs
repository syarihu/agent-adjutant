use super::*;
use serde_json::Value;

/// The `personaDir` setting: the folder of images that replaces the built-in names of persona mode.
///
/// A machine setting, read from the top level of the config file and from nowhere else: it is
/// about how the person's agents look on their board, so no repository entry or `defaults` can
/// override it, and every caller (a launch, the tools, the board's views and rounds, the icon
/// route) answers with the same folder. A leading `~` is expanded. `Ok(None)` for no setting; an
/// error for one that is not a string or not an absolute path, and for a config that cannot be
/// read, so that nothing falls back to the built-in set behind the person's back.
pub fn persona_dir() -> Result<Option<String>, String> {
    let path = config_path();
    let shown = path.to_string_lossy().to_string();
    // Only a file that is not there is "no setting": a config that cannot be read (permissions, a
    // directory in its place) is an error, not the built-in set.
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A link whose target is gone also reads as not found, and that is a config that is
            // there and cannot be read (a dotfiles checkout that moved), not a missing one.
            return match std::fs::symlink_metadata(&path) {
                Ok(_) => Err(format!("cannot read {shown}: it is a link to nothing")),
                Err(e2) if e2.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e2) => Err(format!("cannot read {shown}: {e2}")),
            };
        }
        Err(e) => return Err(format!("cannot read {shown}: {e}")),
    };
    let raw: Value =
        serde_json::from_str(&text).map_err(|e| format!("cannot parse {shown}: {e}"))?;
    persona_dir_of(&raw)
}

pub(super) fn persona_dir_of(raw: &Value) -> Result<Option<String>, String> {
    // A config that is not an object has no top level to read the setting from, and is no more
    // "no setting" than one that cannot be parsed.
    if !raw.is_object() {
        return Err(format!(
            "the config is {} but has to be an object: personaDir cannot be read",
            resolve::shape_of(raw)
        ));
    }
    let value = match raw.get("personaDir") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(text)) => text.trim(),
        Some(other) => {
            return Err(format!(
                "personaDir is {} but has to be a string: no images are read",
                resolve::shape_of(other)
            ));
        }
    };
    if value.is_empty() {
        return Ok(None);
    }
    let expanded = expand_home(value);
    if !expanded.is_absolute() {
        return Err(format!(
            "personaDir {value:?} is a relative path: write an absolute one, or one starting with ~/"
        ));
    }
    Ok(Some(expanded.to_string_lossy().to_string()))
}
