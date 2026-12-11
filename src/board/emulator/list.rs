//! The overview the panel shows: the emulators that run and the AVDs there are.

use super::env::Env;
use crate::infra::avd::{self, Launches};
use serde::Serialize;

/// What the panel is told. Nothing that says how to reach an emulator is in it.
#[derive(Debug, Serialize)]
pub struct Overview {
    pub emulators: Vec<EmulatorRow>,
    pub avds: Vec<AvdRow>,
    /// Whether an emulator program was found at all.
    pub sdk: bool,
}

/// An emulator that runs: the id to name it by, its name, the AVD it runs, its adb serial and whether it can be shown.
#[derive(Debug, Serialize)]
pub struct EmulatorRow {
    pub id: String,
    pub name: String,
    pub avd: Option<String>,
    /// What `adb -s` takes to name it.
    pub serial: Option<String>,
    pub controllable: bool,
}

/// An AVD, whether it runs, is being started or failed to start (the reason).
#[derive(Debug, Serialize)]
pub struct AvdRow {
    pub name: String,
    pub running: bool,
    pub launching: bool,
    pub busy: bool,
    pub failed: Option<String>,
}

/// What the page is told. An AVD that runs needs no note of its start any more, so the table is
/// cleared of it here. An error is the emulators' directory or the AVDs that could not be read.
pub fn overview(env: &Env, launches: &Launches) -> std::io::Result<Overview> {
    let found = env.running()?;
    let running_avds: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
    launches.clear_running(&running_avds);
    // What other processes have under way is part of the answer: where it cannot be listed there is none to give.
    avd::check_claims(&env.claims)?;
    avd::note_up(&env.claims, &running_avds);
    let avds = env
        .avd_names()?
        .into_iter()
        .map(|name| {
            let view = launches.view_shared(&name, &env.claims, &running_avds);
            AvdRow {
                running: running_avds.contains(&name),
                launching: view.launching,
                busy: view.busy,
                failed: view.failed,
                name,
            }
        })
        .collect();
    let emulators = found
        .iter()
        .map(|e| EmulatorRow {
            id: e.id.clone(),
            name: e.name.clone(),
            avd: e.avd.clone(),
            serial: e.adb_serial(),
            controllable: e.controllable(),
        })
        .collect();
    Ok(Overview {
        emulators,
        avds,
        sdk: env.binary.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::super::env::fixture::{dirs, leak};
    use super::*;
    use serde_json::json;

    #[test]
    fn the_overview_names_the_avds_what_runs_and_nothing_of_how_to_reach_it() {
        let d = dirs(8554, true);
        let launches = leak();
        let body = serde_json::to_value(overview(&d.env, launches).unwrap()).unwrap();
        let text = body.to_string();
        assert!(!text.contains("sEcReT") && !text.contains("8554"), "{text}");
        assert_eq!(body["sdk"], true);
        assert_eq!(
            body["emulators"],
            json!([{ "id": "5554-Pixel_9_API_36", "name": "Pixel 9 API 36", "avd": "Pixel_9_API_36", "serial": "emulator-5554", "controllable": true }])
        );
        assert_eq!(
            body["avds"],
            json!([
                { "name": "Pixel_9_API_36", "running": true, "launching": false, "busy": false, "failed": null },
                { "name": "Tablet_API_35", "running": false, "launching": false, "busy": false, "failed": null },
            ])
        );
        assert!(!overview(&dirs(1, false).env, launches).unwrap().sdk);
    }

    #[test]
    fn an_unreadable_emulator_directory_is_an_error_and_a_missing_one_is_none() {
        let mut d = dirs(1, true);
        let file = d.env.logs.parent().unwrap().join("a-file");
        std::fs::write(&file, "x").unwrap();
        d.env.emulators = Some(file);
        assert!(overview(&d.env, leak()).is_err());
        d.env.emulators = Some(d.env.logs.join("none"));
        assert!(overview(&d.env, leak()).unwrap().emulators.is_empty());
    }

    #[test]
    fn an_unreadable_avd_directory_is_an_error_and_a_missing_one_is_none() {
        let mut d = dirs(1, true);
        let file = d.env.logs.parent().unwrap().join("an-avd-file");
        std::fs::write(&file, "x").unwrap();
        d.env.avds = Some(file);
        assert!(overview(&d.env, leak()).is_err());
        d.env.avds = Some(d.env.logs.join("none"));
        assert!(overview(&d.env, leak()).unwrap().avds.is_empty());
    }
}
