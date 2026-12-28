# Persona mode

Names and icons for sessions: the pool and its record, keeping them across boards, and the names on messages. The user's side is in [the board guide](../board.md#persona-mode-names-and-icons) and [the configuration guide](../configuration.md#persona-mode-personadir); the routes are in [board routes](board-routes.md).

## The pool and the record

`registry` also keeps persona mode (`registry::persona`): the pool of names and icons (the built-in 50, or the images of the machine's `personaDir` folder with its `personas.json`, read in one place by `kernel::config::persona_dir`), the one record of the machine that says whether the mode is on and which pool item each owner holds, and its operations (`read_personas`, `ensure_personas`, `release_persona`, `rekey_persona`, `retain_personas`, `set_personas_enabled`, and in `record.rs`: `task_persona_records`, `task_persona_record`, `persona_record_keys`). Owners are opaque strings built by callers (`task:<board slug>/<id>`, `hub:<slug>`, `worker:<hex>` kept in a taskless worker's saved session as `personaKey`), never a worktree path, so a name follows the work.

The record is the machine's and not a hub's, so these take a state root, as `others` does. A record that cannot be read is an error and is never rewritten, and a pool that cannot be read assigns nothing and drops nothing.

## Across every board

`board::personas` is persona mode across every board, one file for each: `live_personas` (who is kept and who has a session to be named), `assign_live_personas`, `record_task_personas` (recording each assigned custom persona's record key onto its task record), `sweep_personas` (it notes who holds a name before it reads the boards, so a name given meanwhile is not freed) and `switch_personas`; the page's toggle and the resident's minute round, `jobs::personas` — which records before sweeping and again after assigning — call it.

## On a task record

A record's `personas` lists the record keys (`PoolItem::record_key`) of the custom personas that worked on the task, oldest first, each once; `task::note_persona` appends under the task lock without touching `updated_at`, and `update` never writes it.

## Names on messages, in `mail`

`deliver_from_worker` is the delivery of `adj send` and `adjutant_send`: it adds the `sender-key` header (whom the sender's persona is held under, from its worktree's worker record or saved session, whether or not the mode is on) and leaves `from` as the sender wrote it, since `from` decides the wake; the board reads the header back to show the sender's name, and a message without it shows none.

## The exchange log

`mail` also keeps the exchange log of a hub and its workers (`log_exchange`, `read_exchange`, `sweep_exchanges`), which view an entry belongs to (`exchange_channel`), and the operations that write to it: `deliver_from_worker`, `tell_from_hub` (`adj tell`; gate answers and link notices use `deliver_to_worker` and are not logged), `ack_with_line`, `log_hand_over` (from `lifecycle::worker::start_and_hand_over`) and `enter_phase` (`adj phase --set`). The `adj hook` receiver runs `sweep_exchanges` on the events the conversation logs are swept on, since the registry may not name `mail`.
