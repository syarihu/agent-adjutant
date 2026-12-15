//! `adj personas` — who is who while persona mode is on, and the switch for it.

use super::args::PersonasArgs;
use super::*;
use serde_json::Value;

pub fn personas(args: &PersonasArgs) -> Result<(), String> {
    let ctx = context(args.repo.as_deref(), args.hub.as_deref())?;
    if let Some(action) = args.action.as_deref() {
        let enabled = action == "on";
        if let Some(why) = crate::board::personas::switch_personas(&ctx.state, enabled)? {
            eprintln!("adjutant: persona mode is {action}, but names were not all given: {why}");
        }
        if !args.json {
            println!("persona mode is {action}");
            return Ok(());
        }
    }
    let roster = crate::board::personas::ask_personas(&ctx, None);
    if args.json {
        println!("{roster}");
    } else {
        print!("{}", render(&roster));
    }
    Ok(())
}

fn name_of(person: &Value) -> Option<String> {
    let name = person.get("name")?.as_str()?;
    let en = person.get("nameEn").and_then(Value::as_str).unwrap_or("");
    Some(match en.is_empty() || en == name {
        true => name.to_string(),
        false => format!("{name} ({en})"),
    })
}

fn render(roster: &Value) -> String {
    let mut out = String::new();
    if roster["enabled"] != true {
        out.push_str("persona mode is off\n");
    } else {
        out.push_str("persona mode is on\n");
        for (label, key) in [("you", "me"), ("hub", "hub")] {
            if let Some(name) = name_of(&roster[key]) {
                out.push_str(&format!("{label}: {name}\n"));
            }
        }
        if let Some(character) = roster["me"]["character"].as_str() {
            out.push_str("your character:\n");
            for line in character.lines() {
                out.push_str(&format!("  {line}\n"));
            }
        }
        for worker in roster["workers"].as_array().into_iter().flatten() {
            let task = worker["task"].as_str().unwrap_or("-");
            out.push_str(&format!(
                "worker: {} (task {task}) {}\n",
                name_of(worker).unwrap_or_default(),
                worker["worktree"].as_str().unwrap_or("")
            ));
        }
    }
    if let Some(error) = roster["error"].as_str() {
        out.push_str(&format!("not readable: {error}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_roster_reads_as_names_beside_the_addresses_that_stay() {
        let text = render(&json!({
            "enabled": true,
            "me": {"name": "どんぐり", "nameEn": "donguri"},
            "hub": null,
            "workers": [{"worktree": "/wt/a", "task": "t-1", "name": "つらら", "nameEn": "tsurara"}],
        }));
        assert_eq!(
            text,
            "persona mode is on\nyou: どんぐり (donguri)\nworker: つらら (tsurara) (task t-1) /wt/a\n"
        );
        assert_eq!(render(&json!({"enabled": false})), "persona mode is off\n");
    }

    #[test]
    fn the_callers_character_follows_its_name_line_by_line() {
        let text = render(&json!({
            "enabled": true,
            "me": {"name": "くり", "nameEn": "Kuri", "character": "I say \"I\".\nShort and calm."},
            "hub": null,
            "workers": [],
        }));
        assert_eq!(
            text,
            "persona mode is on\nyou: くり (Kuri)\nyour character:\n  I say \"I\".\n  Short and calm.\n"
        );
    }
}
