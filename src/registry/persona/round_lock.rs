use super::super::store::personas_round_lock_path;
use super::*;

/// Take the right to run a round of the persona job on this state directory, without waiting for
/// it: `None` when another process holds it, and that one is doing the round. Let go by dropping it.
pub fn try_persona_round(root: &Path) -> Result<Option<std::fs::File>, String> {
    crate::infra::fs::try_lock(&personas_round_lock_path(root))
}
