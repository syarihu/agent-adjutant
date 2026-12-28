//! `selfReview`: the skill or custom agent a repository has its workers' self-review done by.
//!
//! Unlike `reviewModel`, it is taken whole from the most specific level that has a usable value:
//! merged per key, a repository's `agent` over a default `skill` would read as naming both.

use serde_json::{Map, Value, json};

use super::resolve::shape_of;

/// The repository-level key this module owns.
pub const SELF_REVIEW_KEY: &str = "selfReview";

const MAX_NAME_CHARS: usize = 128;

/// What does the review in place of the engine's usual reviewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelfReview {
    /// A skill, with the free text it is given.
    Skill { name: String, args: Option<String> },
    /// A custom agent of the worker's own program.
    Agent { name: String },
}

impl SelfReview {
    fn to_value(&self) -> Value {
        match self {
            SelfReview::Skill { name, args: None } => json!({"skill": name}),
            SelfReview::Skill {
                name,
                args: Some(args),
            } => json!({"skill": name, "args": args}),
            SelfReview::Agent { name } => json!({"agent": name}),
        }
    }
}

/// The settled `selfReview`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SelfReviewSetting {
    pub named: Option<SelfReview>,
    /// One line per value that was not used, for `adj review-engine` to repeat.
    pub refused: Vec<String>,
}

/// Settle `selfReview`, the entry over `defaults`, and write the result into `resolved`
/// (removing the key when nothing is named). A `null` in the entry clears the default.
pub(super) fn merge_self_review(
    defaults: &Map<String, Value>,
    entry: &Map<String, Value>,
    resolved: &mut Map<String, Value>,
    warnings: &mut Vec<String>,
) -> SelfReviewSetting {
    let mut setting = SelfReviewSetting::default();
    for (place, level) in [("defaults.", defaults), ("", entry)] {
        match level.get(SELF_REVIEW_KEY) {
            None => {}
            Some(Value::Null) => setting.named = None,
            Some(value) => {
                let key = format!("{place}{SELF_REVIEW_KEY}");
                if let Some(named) = read_level(&key, value, warnings, &mut setting.refused) {
                    setting.named = Some(named);
                }
            }
        }
    }
    match &setting.named {
        Some(named) => resolved.insert(SELF_REVIEW_KEY.to_string(), named.to_value()),
        None => resolved.remove(SELF_REVIEW_KEY),
    };
    setting
}

/// What one level names; `None` leaves the level below standing.
fn read_level(
    key: &str,
    value: &Value,
    warnings: &mut Vec<String>,
    refused: &mut Vec<String>,
) -> Option<SelfReview> {
    let mut refuse = |line: String| {
        warnings.push(line.clone());
        refused.push(line);
    };
    let Value::Object(map) = value else {
        refuse(format!(
            "{key} is {} but has to be an object with skill or agent: ignored",
            shape_of(value)
        ));
        return None;
    };
    let unknown: Vec<&String> = map
        .keys()
        .filter(|k| !matches!(k.as_str(), "skill" | "agent" | "args"))
        .collect();
    let set = |field: &str| {
        map.get(field)
            .filter(|v| !v.is_null() && !v.as_str().is_some_and(|s| s.trim().is_empty()))
    };
    let (skill, agent, args) = (set("skill"), set("agent"), set("args"));
    let level = match (skill, agent) {
        (Some(_), Some(_)) => {
            refuse(format!("{key} has both skill and agent: ignored"));
            None
        }
        (None, None) => {
            if args.is_some() {
                refuse(format!("{key}.args has no skill to go to: ignored"));
            }
            None
        }
        (Some(name), None) => {
            match check_name(name) {
                Ok(name) => {
                    let args = args.and_then(|args| match args {
                    Value::String(text)
                        if !text
                            .chars()
                            .any(|c| c.is_control() && !matches!(c, '\n' | '\t')) =>
                    {
                        Some(text.clone())
                    }
                    Value::String(_) => {
                        refuse(format!("{key}.args has control characters other than newline and tab: ignored"));
                        None
                    }
                    other => {
                        refuse(format!(
                            "{key}.args is {} but has to be a string: ignored",
                            shape_of(other)
                        ));
                        None
                    }
                });
                    Some(SelfReview::Skill { name, args })
                }
                Err(why) => {
                    refuse(format!("{key}.skill {why}: ignored"));
                    None
                }
            }
        }
        (None, Some(name)) => match check_name(name) {
            Ok(name) => {
                if args.is_some() {
                    refuse(format!("{key}.args goes with skill, not agent: ignored"));
                }
                Some(SelfReview::Agent { name })
            }
            Err(why) => {
                refuse(format!("{key}.agent {why}: ignored"));
                None
            }
        },
    };
    for name in unknown {
        warnings.push(format!(
            "{key}.{name} is not a key of {SELF_REVIEW_KEY} (skill, agent, args): ignored"
        ));
    }
    level
}

fn check_name(value: &Value) -> Result<String, String> {
    let Value::String(name) = value else {
        return Err(format!("is {} but has to be a string", shape_of(value)));
    };
    if name.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("has whitespace or control characters".to_string());
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return Err(format!("is longer than {MAX_NAME_CHARS} characters"));
    }
    Ok(name.clone())
}
