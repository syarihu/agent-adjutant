use super::*;

/// Whether the sweep of the board can see an owner at `slug` (the board of its hub) in the
/// checkout `main`: its board is in the address book, which is where task records are read from,
/// or, for a worker with no task, any board of that checkout is, since the sweep visits every
/// checkout of the address book. A session outside that is given no name, because the sweep would
/// never find it live and would free the name while it runs.
pub fn persona_board_known(
    root: &Path,
    slug: &str,
    main: &str,
    with_task: bool,
) -> Result<bool, String> {
    Ok(super::super::addresses_checked(root)?
        .iter()
        .any(|a| a.slug == slug || (!with_task && Path::new(&a.main) == Path::new(main))))
}
