//! Forgetting a failed start once it has been read.

use crate::infra::avd::Launches;
use crate::infra::emulator;

/// What came of asking to forget a start.
#[derive(Debug, PartialEq, Eq)]
pub enum DismissOutcome {
    Dismissed,
    /// The name is not one an AVD can have.
    BadName,
}

pub fn dismiss(launches: &Launches, avd: &str) -> DismissOutcome {
    if !emulator::valid_id(avd) {
        return DismissOutcome::BadName;
    }
    launches.dismiss(avd);
    DismissOutcome::Dismissed
}

#[cfg(test)]
mod tests {
    use super::super::env::fixture::leak;
    use super::*;

    #[test]
    fn a_name_that_no_avd_can_have_is_refused() {
        let launches = leak();
        assert_eq!(dismiss(launches, ""), DismissOutcome::BadName);
        assert_eq!(dismiss(launches, "a b; rm -rf /"), DismissOutcome::BadName);
        assert_eq!(
            dismiss(launches, "Tablet_API_35"),
            DismissOutcome::Dismissed
        );
    }
}
