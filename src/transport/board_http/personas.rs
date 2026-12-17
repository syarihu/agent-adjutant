//! Persona mode over HTTP: its status, the switch, and the images of a custom set.
//!
//! The mode belongs to the machine, so a board and the resident answer the same way from the same
//! record; they differ only in where the `personaDir` setting is read from.

use std::io::Write;
use std::path::Path;

use serde_json::{Value, json};

use crate::infra::http;
use crate::registry::{machine_persona_dir_is_set, machine_persona_icon, read_machine_personas};

/// The longest key looked up: a pool item's key is `file:<name>` or `builtin:<n>`.
const MAX_KEY: usize = 128;

/// `GET /api/personas`: whether the mode is on, why names cannot be shown, and whether the pool is
/// the person's own folder.
pub(super) fn status(root: &Path) -> Value {
    let personas = read_machine_personas(root);
    let mut out = json!({
        "enabled": personas.enabled,
        "custom": machine_persona_dir_is_set(),
    });
    if let Some(error) = &personas.error {
        out["error"] = json!(error);
    }
    if !personas.warnings.is_empty() {
        out["warnings"] = json!(personas.warnings);
    }
    out
}

/// `POST /api/personas {"enabled": true|false}`. Turning it on gives every live session a name
/// at once. When the switch is made but the names could not be handed out (a folder that cannot
/// be read), the answer is 200 with the `error`: the mode is on, and the next round of the board
/// tries again.
pub(super) fn set(root: &Path, body: &[u8]) -> (u16, Value) {
    let input: Value = serde_json::from_slice(body).unwrap_or_default();
    let Some(enabled) = input.get("enabled").and_then(Value::as_bool) else {
        return (400, json!({ "error": "enabled has to be true or false" }));
    };
    match crate::board::personas::switch_personas(root, enabled) {
        Ok(None) => (200, status(root)),
        // Switched, and the names could not all be handed out: the mode is as asked, said beside it.
        Ok(Some(why)) => {
            let mut now = status(root);
            now["error"] = json!(why);
            (200, now)
        }
        // Not switched: the record could not be written, and nothing is said of a mode that was not set.
        Err(e) => (500, json!({ "error": e })),
    }
}

/// `GET /api/personas/icon/<key>`: the image of a pool item of the person's folder. The key is
/// looked up in the pool and no path is ever taken from the request, so only a listed image can
/// be read. 404 for anything else.
pub(super) fn icon(key: &str, out: &mut impl Write) -> std::io::Result<()> {
    if key.is_empty() || key.len() > MAX_KEY {
        return not_found(out);
    }
    match machine_persona_icon(key) {
        Ok(Some((bytes, kind))) => http::respond_with(
            out,
            200,
            kind,
            // `respond_with` already says `no-store` and `nosniff`, once each.
            &[("Content-Security-Policy", "default-src 'none'; sandbox")],
            &bytes,
        ),
        Ok(None) => not_found(out),
        Err(e) => http::json(out, 500, &json!({ "error": e }).to_string()),
    }
}

/// `GET /api/personas/tasks?key=<key>`: the tasks across every hub of this board's repository
/// that record the custom persona named by `key`.
pub(super) fn tasks(
    ctx: &crate::registry::Context,
    key: &str,
    out: &mut impl Write,
) -> std::io::Result<()> {
    match crate::board::view::persona_tasks(ctx, key) {
        Ok(tasks) => http::json(out, 200, &json!({ "tasks": tasks }).to_string()),
        Err(crate::board::view::PersonaTasksError::BuiltIn) => http::json(
            out,
            400,
            &json!({ "error": "built-in personas are not recorded" }).to_string(),
        ),
        Err(crate::board::view::PersonaTasksError::Read(e)) => {
            http::json(out, 500, &json!({ "error": e }).to_string())
        }
    }
}

fn not_found(out: &mut impl Write) -> std::io::Result<()> {
    http::json(
        out,
        404,
        &json!({ "error": "no such persona image" }).to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Sandbox;

    fn png() -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&[0; 8]);
        bytes
    }

    fn served(key: &str) -> (String, Vec<u8>) {
        let mut out = Vec::new();
        icon(key, &mut out).unwrap();
        let split = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        (
            String::from_utf8_lossy(&out[..split]).to_string(),
            out[split..].to_vec(),
        )
    }

    fn sandbox_with_folder(folder: Option<&Path>) -> Sandbox {
        let config = match folder {
            Some(dir) => json!({"personaDir": dir}).to_string(),
            None => "{}".to_string(),
        };
        Sandbox::new(&config)
    }

    #[test]
    fn the_icon_route_serves_a_file_of_the_pool_with_its_type_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("01.png"), png()).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
        let _sandbox = sandbox_with_folder(Some(dir.path()));

        let (head, body) = served("file:01.png");
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(
            head.to_lowercase().contains("content-type: image/png"),
            "{head}"
        );
        let lower = head.to_lowercase();
        assert_eq!(
            lower.matches("x-content-type-options: nosniff").count(),
            1,
            "{head}"
        );
        assert_eq!(lower.matches("cache-control").count(), 1, "{head}");
        assert_eq!(body, png());

        for key in [
            "file:secret.txt",
            "file:../01.png",
            "file:/etc/passwd",
            "../01.png",
            "builtin:3",
            "",
            &"x".repeat(500),
        ] {
            let (head, _) = served(key);
            assert!(head.starts_with("HTTP/1.1 404"), "{key}: {head}");
        }
    }

    #[test]
    fn with_no_folder_set_there_are_no_custom_images_and_a_relative_setting_is_an_error() {
        let _sandbox = sandbox_with_folder(None);
        assert!(served("file:01.png").0.starts_with("HTTP/1.1 404"));
        drop(_sandbox);
        let _sandbox = Sandbox::new(r#"{"personaDir": "faces"}"#);
        let (head, _) = served("file:01.png");
        assert!(head.starts_with("HTTP/1.1 500"), "{head}");
    }

    #[test]
    fn the_switch_wants_a_boolean_and_says_a_pool_that_cannot_be_read_without_undoing_the_switch() {
        let sandbox = sandbox_with_folder(None);
        let root = sandbox.state();
        assert_eq!(set(&root, b"{}").0, 400);
        assert_eq!(set(&root, br#"{"enabled": "yes"}"#).0, 400);
        assert!(!root.join("personas.json").exists());

        let (status, body) = set(&root, br#"{"enabled": true}"#);
        assert_eq!((status, &body["enabled"]), (200, &json!(true)));
        // A record that cannot be written to: not switched, said as a failure and not as a mode.
        std::fs::write(root.join("personas.json"), "{oops").unwrap();
        let (status, body) = set(&root, br#"{"enabled": false}"#);
        assert_eq!(status, 500, "{body}");
        assert!(
            body["error"].as_str().unwrap().contains("personas.json"),
            "{body}"
        );
        assert!(body.get("enabled").is_none());
        assert_eq!(
            std::fs::read_to_string(root.join("personas.json")).unwrap(),
            "{oops"
        );
        drop(sandbox);

        // A folder that is gone: the mode is on, the names wait, and the error is in the answer.
        let gone = tempfile::tempdir().unwrap().path().join("nowhere");
        let sandbox = sandbox_with_folder(Some(&gone));
        let root = sandbox.state();
        let (status, body) = set(&root, br#"{"enabled": true}"#);
        assert_eq!(status, 200);
        assert_eq!(body["enabled"], true);
        assert!(body["error"].is_string());
    }
}
