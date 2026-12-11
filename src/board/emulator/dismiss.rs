//! Forgetting a failed start once it has been read.

use super::env::Env;
use crate::infra::avd::Launches;
use crate::infra::emulator;

/// What came of asking to forget a start.
#[derive(Debug, PartialEq, Eq)]
pub enum DismissOutcome {
    Dismissed,
    /// The name is not one an AVD can have.
    BadName,
    /// The emulators' directory could not be read: whether the AVD runs decides what a claim is, and is not known.
    Discovery,
    /// The record of the failed start could not be removed, so it is still there.
    NotForgotten,
}

/// Forget the failed start of `avd`, this process's or another's (the claim it left is removed).
pub fn dismiss(env: &Env, launches: &Launches, avd: &str) -> DismissOutcome {
    if !emulator::valid_id(avd) {
        return DismissOutcome::BadName;
    }
    // Whether the AVD runs decides whether a claim is a failed start, so where that cannot be read nothing is removed.
    let Ok(found) = env.running() else {
        return DismissOutcome::Discovery;
    };
    let running: Vec<String> = found.iter().filter_map(|e| e.avd.clone()).collect();
    if launches.dismiss_shared(avd, &env.claims, &running).is_err() {
        return DismissOutcome::NotForgotten;
    }
    DismissOutcome::Dismissed
}

#[cfg(test)]
mod tests {
    use super::super::env::fixture::{dirs, leak};
    use super::*;

    #[test]
    fn a_record_that_cannot_be_removed_is_said_not_forgotten() {
        let d = dirs(1, true);
        // A directory where the file should be: it cannot be read as a record, and removing it as a file fails.
        std::fs::create_dir_all(d.env.claims.join("Tablet_API_35.json")).unwrap();
        assert_eq!(
            dismiss(&d.env, leak(), "Tablet_API_35"),
            DismissOutcome::NotForgotten
        );
    }

    #[test]
    fn a_name_that_no_avd_can_have_is_refused() {
        let d = dirs(1, true);
        let launches = leak();
        assert_eq!(dismiss(&d.env, launches, ""), DismissOutcome::BadName);
        assert_eq!(
            dismiss(&d.env, launches, "a b; rm -rf /"),
            DismissOutcome::BadName
        );
        assert_eq!(
            dismiss(&d.env, launches, "Tablet_API_35"),
            DismissOutcome::Dismissed
        );
        let mut broken = dirs(1, true);
        let file = broken.env.logs.parent().unwrap().join("a-file");
        std::fs::write(&file, "x").unwrap();
        broken.env.emulators = Some(file);
        assert_eq!(
            dismiss(&broken.env, launches, "Tablet_API_35"),
            DismissOutcome::Discovery
        );
    }
}
