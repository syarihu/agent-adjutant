//! Who is who on one hub's board, for an agent that asks (`adjutant_personas`, `adj personas`).

use std::path::Path;

use serde_json::{Value, json};

use crate::kernel::identity::{linked_worktrees, slug_for};
use crate::mail::hand_over_line;
use crate::registry::{
    Context, Personas, persona_hub_owner, persona_owner_of_worker, persona_sender_owner,
    read_machine_personas, worker_hub_key, worker_status, worker_task,
};

fn named(personas: &Personas, owner: &str) -> Value {
    personas.of(owner).map_or(
        Value::Null,
        |p| json!({ "name": p.name, "nameEn": p.name_en }),
    )
}

/// `named`, and the `character` the person's own set gave it, when there is one: it is how the
/// caller talks to the person, so only `me` carries it and nobody else's is handed out.
fn named_with_character(personas: &Personas, owner: &str) -> Value {
    let mut me = named(personas, owner);
    if let Some(character) = personas.of(owner).and_then(|p| p.character.as_deref()) {
        me["character"] = json!(character);
    }
    me
}

/// The caller's own persona (`me`, from the worktree `cwd` is in), the hub's, and those of the
/// workers running for this hub. Names are for how you speak to somebody: every address stays the
/// worktree and the hub id. Just `{enabled: false}` while the mode is off. Only `me` may carry a
/// `character` (left out when the person's set gave none, as with the built-in set).
///
/// A record or folder that cannot be read is said in `error`, and no names come with it.
pub fn persona_roster(ctx: &Context, cwd: Option<&Path>) -> Value {
    let personas = read_machine_personas(&ctx.state);
    if !personas.enabled {
        let mut off = json!({ "enabled": false });
        if let Some(error) = &personas.error {
            off["error"] = json!(error);
        }
        return off;
    }
    let hub_owner = persona_hub_owner(&ctx.repo.slug);
    // `me` is the caller, worked out from where it stands and how it was started, and never from the
    // hub it asks about: asked from hub A's checkout about hub B, `me` is A and `hub` is B.
    let start = cwd
        .map(Path::to_path_buf)
        .or_else(|| std::env::current_dir().ok());
    let me_owner = start.as_deref().and_then(persona_sender_owner);
    // The code-review hub works from its own directory, which is no checkout, and has no workers.
    if ctx.repo.is_review() {
        let mut out = json!({
            "enabled": true,
            "me": me_owner.map_or(Value::Null, |owner| named_with_character(&personas, &owner)),
            "hub": named(&personas, &hub_owner),
            "workers": [],
        });
        if let Some(error) = &personas.error {
            out["error"] = json!(error);
        }
        return out;
    }
    let mut out = json!({
        "enabled": true,
        "me": me_owner
            .as_deref()
            .map_or(Value::Null, |owner| named_with_character(&personas, owner)),
        "hub": named(&personas, &hub_owner),
    });
    // What the hub said on handing the caller its task, for a worker to answer in kind. Only when
    // the hub asked about is the one that owns the task, as it is that hub the line is given to.
    let handed = me_owner.as_deref().and_then(|owner| {
        let (slug, _) = owner.strip_prefix("task:")?.split_once('/')?;
        hand_over_line(&ctx.state, slug, owner)
            .ok()
            .flatten()
            .filter(|_| slug == ctx.repo.slug)
    });
    if let Some(line) = handed
        && out["hub"].is_object()
    {
        out["hub"]["handOverLine"] = json!(line);
    }
    // The main checkout can have a running worker of its own (`worker-main`).
    let mut places = vec![ctx.repo.main.clone()];
    match linked_worktrees(&ctx.repo.main) {
        Ok(linked) => places.extend(linked),
        Err(e) => {
            // An empty list would say nobody is working: say that it could not be told.
            out["error"] = json!(format!("cannot list the worktrees: {e}"));
            return out;
        }
    }
    let mut workers = Vec::new();
    for wt in places {
        let path = Path::new(&wt);
        if slug_for(&ctx.repo.nwo, worker_hub_key(path).as_deref()) != ctx.repo.slug
            || !worker_status(path).present
        {
            continue;
        }
        let Some(owner) = persona_owner_of_worker(&ctx.repo.nwo, path) else {
            continue;
        };
        let Some(persona) = personas.of(&owner) else {
            continue;
        };
        workers.push(json!({
            "worktree": wt,
            "task": worker_task(path),
            "name": persona.name,
            "nameEn": persona.name_en,
        }));
    }
    out["workers"] = json!(workers);
    if let Some(error) = &personas.error {
        out["error"] = json!(error);
    }
    out
}
