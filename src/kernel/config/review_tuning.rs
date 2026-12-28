//! `reviewModel` and `reviewReasoningEffort`: which model reads the diff in a self-review round,
//! and how hard it reasons, one value per review engine.
//!
//! Both are objects keyed by engine rather than one key per engine, so a new engine is a new key
//! inside them, not two more settings. `reviewModel` takes `claude`, `codex` and `agy`;
//! `reviewReasoningEffort` takes `claude` and `codex` only, since agy's reasoning level is part
//! of its model name. They are merged per engine across `defaults` and the repository entry: a
//! repository can set its Claude model and still inherit the codex one. Nothing is filled in when
//! an engine has no value, so the reviewer then runs on whatever its own default is, as it did
//! before the settings existed.

use serde_json::{Map, Value};

use super::resolve::shape_of;
use crate::kernel::runner::check_model;

/// The repository-level keys this module owns.
pub const REVIEW_TUNING_KEYS: [&str; 2] = ["reviewModel", "reviewReasoningEffort"];

/// The engines a model can be given for, as `adj review-engine` names them.
pub const MODEL_ENGINES: [&str; 3] = ["claude", "codex", "agy"];

/// The engines a reasoning effort can be given for.
pub const EFFORT_ENGINES: [&str; 2] = ["claude", "codex"];

/// The engines `key` takes a value for.
fn engines_of(key: &str) -> &'static [&'static str] {
    match key {
        "reviewModel" => &MODEL_ENGINES,
        _ => &EFFORT_ENGINES,
    }
}

/// What the `Agent` tool's `effort` parameter takes. Fixed, unlike codex's list below: the
/// Claude reviewer is started through that one parameter, and a value outside it is refused
/// by the tool rather than by anything adjutant could correct.
pub const CLAUDE_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// The model and reasoning effort for one engine's review. `None` means "pass nothing".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewTuning {
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    /// One line per configured value that was refused. A refused value is not used, and the
    /// line is what `adj review-engine` tells the worker in its place.
    pub refused: Vec<String>,
}

/// `ReviewTuning` for each engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewTunings {
    pub claude: ReviewTuning,
    pub codex: ReviewTuning,
    pub agy: ReviewTuning,
}

impl ReviewTunings {
    /// The tuning for an engine by the name `adj review-engine` gives it.
    pub fn for_engine(&self, engine: &str) -> Option<&ReviewTuning> {
        match engine {
            "claude" => Some(&self.claude),
            "codex" => Some(&self.codex),
            "agy" => Some(&self.agy),
            _ => None,
        }
    }

    fn for_engine_mut(&mut self, engine: &str) -> Option<&mut ReviewTuning> {
        match engine {
            "claude" => Some(&mut self.claude),
            "codex" => Some(&mut self.codex),
            "agy" => Some(&mut self.agy),
            _ => None,
        }
    }
}

/// A value the merge dropped, for `read_review_tunings` to carry into `refused`: the engine
/// it was for, or `None` when the whole key was dropped and so every engine lost it.
pub(super) type MergeNotice = (Option<String>, String);

/// Merge `key` per engine, the entry over `defaults`, and write the result into `resolved`
/// (removing the key when no engine has a value). A `null` for an engine in the entry clears
/// the value `defaults` gave it. A level that is not an object, a value that is neither a
/// string nor `null`, and an engine name `key` does not take are reported and ignored, leaving
/// what the level below gave standing. All but the unknown engine name also go to `notices`, so
/// `adj review-engine` can say why a value it was given is not passed.
pub(super) fn merge_review_tuning(
    key: &str,
    defaults: &Map<String, Value>,
    entry: &Map<String, Value>,
    resolved: &mut Map<String, Value>,
    warnings: &mut Vec<String>,
    notices: &mut Vec<MergeNotice>,
) {
    let mut merged = Map::new();
    for (place, level) in [("defaults.", defaults), ("", entry)] {
        let Some(value) = level.get(key) else {
            continue;
        };
        let map = match value {
            Value::Null => continue,
            Value::Object(map) => map,
            other => {
                let line = format!(
                    "{place}{key} is {} but has to be an object keyed by engine ({}): ignored",
                    shape_of(other),
                    engines_of(key).join(", ")
                );
                warnings.push(line.clone());
                notices.push((None, line));
                continue;
            }
        };
        for (engine, value) in map {
            // Blank is unset, so it leaves an inherited value standing; only `null` clears it.
            let blank = value.as_str().is_some_and(|text| text.trim().is_empty());
            if key == "reviewReasoningEffort" && engine == "agy" {
                if !blank && !value.is_null() {
                    let line = format!(
                        "{place}{key}.agy is ignored: agy's reasoning level is part of its model \
                         name, so set reviewModel.agy (such as gemini-4-hydrogen-high)"
                    );
                    warnings.push(line.clone());
                    notices.push((Some(engine.clone()), line));
                }
                continue;
            }
            if !engines_of(key).contains(&engine.as_str()) {
                warnings.push(format!(
                    "{place}{key}.{engine} is not a review engine of {key} ({}): ignored",
                    engines_of(key).join(", ")
                ));
                continue;
            }
            if blank {
                continue;
            }
            match value {
                Value::Null => {
                    merged.remove(engine);
                }
                Value::String(_) => {
                    merged.insert(engine.clone(), value.clone());
                }
                other => {
                    let line = format!(
                        "{place}{key}.{engine} is {} but has to be a string: ignored",
                        shape_of(other)
                    );
                    warnings.push(line.clone());
                    notices.push((Some(engine.clone()), line));
                }
            }
        }
    }
    if merged.is_empty() {
        resolved.remove(key);
    } else {
        resolved.insert(key.to_string(), Value::Object(merged));
    }
}

/// Read the merged `reviewModel` and `reviewReasoningEffort` out of the resolved config.
///
/// A blank string is the same as absent. A model name `check_model` refuses, or an effort the
/// engine cannot take, is reported in `warnings` and kept in that engine's `refused`, so the
/// review that would have used it says so too. `notices` from the merge go into `refused` as
/// they are (they are in `warnings` already).
pub(super) fn read_review_tunings(
    resolved: &Map<String, Value>,
    notices: Vec<MergeNotice>,
    warnings: &mut Vec<String>,
) -> ReviewTunings {
    let mut tunings = ReviewTunings::default();
    for (engine, line) in notices {
        match engine {
            Some(engine) => {
                if let Some(tuning) = tunings.for_engine_mut(&engine) {
                    tuning.refused.push(line);
                }
            }
            None => {
                tunings.claude.refused.push(line.clone());
                tunings.codex.refused.push(line.clone());
                tunings.agy.refused.push(line);
            }
        }
    }
    for key in REVIEW_TUNING_KEYS {
        let Some(map) = resolved.get(key).and_then(Value::as_object) else {
            continue;
        };
        for (engine, value) in map {
            let Some(tuning) = tunings.for_engine_mut(engine) else {
                continue;
            };
            let text = match value {
                Value::String(text) => text.trim(),
                other => {
                    let line = format!(
                        "{key}.{engine} is {} but has to be a string: ignored",
                        shape_of(other)
                    );
                    warnings.push(line.clone());
                    tuning.refused.push(line);
                    continue;
                }
            };
            if text.is_empty() {
                continue;
            }
            let checked = if key == "reviewModel" {
                check_model(text)
            } else {
                check_effort(engine, text)
            };
            match checked {
                Ok(()) if key == "reviewModel" => tuning.model = Some(text.to_string()),
                Ok(()) => tuning.reasoning_effort = Some(text.to_string()),
                Err(why) => {
                    let line = format!("{key}.{engine} is ignored: {why}");
                    warnings.push(line.clone());
                    tuning.refused.push(line);
                }
            }
        }
    }
    tunings
}

/// A reasoning effort `engine` can be given. Claude's is the `Agent` tool's fixed list. Codex's
/// list has changed between releases, so any lowercase word is passed on and codex itself is
/// left to refuse one it does not know; the check is only that it is one word that cannot be
/// read as anything but a value on the command line.
fn check_effort(engine: &str, effort: &str) -> Result<(), String> {
    if engine == "claude" {
        if CLAUDE_EFFORTS.contains(&effort) {
            return Ok(());
        }
        return Err(format!(
            "{effort:?} is not one of {}",
            CLAUDE_EFFORTS.join(", ")
        ));
    }
    if (1..=16).contains(&effort.len()) && effort.chars().all(|c| c.is_ascii_lowercase()) {
        Ok(())
    } else {
        Err(format!(
            "{effort:?} has to be 1 to 16 lowercase letters (such as low, medium, high)"
        ))
    }
}
