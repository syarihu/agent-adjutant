use std::path::Path;

use crate::registry::set_personas_enabled;

use super::assign_live_personas;

/// Turn the mode on or off. Turning it on gives every session a persona at once, and a session that
/// had one before gets the same back.
///
/// An error is the switch itself failing: the record could not be written, and the mode is as it
/// was. `Ok(Some(why))` is the switch made and the names not all handed out (a folder that cannot be
/// read): the mode stays on, and the periodic job tries again.
pub fn switch_personas(root: &Path, enabled: bool) -> Result<Option<String>, String> {
    set_personas_enabled(root, enabled)?;
    if enabled {
        match assign_live_personas(root) {
            Err(why) => return Ok(Some(why)),
            Ok(warnings) if !warnings.is_empty() => return Ok(Some(warnings.join("; "))),
            Ok(_) => {}
        }
    }
    Ok(None)
}
