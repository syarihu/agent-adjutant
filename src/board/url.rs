use std::path::Path;

use serde::Serialize;

use super::stored_token;

use crate::registry::{Served, live_resident, note_board, served};

pub const DEFAULT_APP_NAME: &str = "adj";
pub const MAX_APP_NAME_CHARS: usize = 64;

/// Sanitize a user-supplied app name (for the manifest query string, saved phone panel name,
/// and computer-name suggestion). Never falls back to any machine name, repo name, or path.
pub fn sanitize_app_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(MAX_APP_NAME_CHARS)
        .collect();
    let trimmed = cleaned.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn percent_encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

pub fn board_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/#token={token}")
}

/// Board URL with an optional sanitized app name in the fragment so the phone can start with it
/// without putting it in the server request, HTML, or default manifest.
pub fn board_url_with_name(port: u16, token: &str, app_name: Option<&str>) -> String {
    let base = board_url(port, token);
    match app_name.and_then(sanitize_app_name) {
        Some(name) if name != DEFAULT_APP_NAME => {
            format!("{base}&name={}", percent_encode_component(&name))
        }
        _ => base,
    }
}

/// The same board as the resident server serves it: under a path of its own.
pub fn resident_board_url(port: u16, slug: &str, token: &str) -> String {
    format!("http://127.0.0.1:{port}/b/{slug}/#token={token}")
}

/// A running board as `adj config` and `adjutant_config` report it: where it is, and whether
/// the resident server serves it.
#[derive(Serialize)]
pub struct BoardAt {
    url: String,
    resident: bool,
}

/// The board serving `repo`'s hub, or `None` when nothing does (`null` in the report).
/// Whoever started it, the token is the one every board on this machine shares.
pub fn located(root: &Path, repo: &crate::kernel::identity::RepoInfo) -> Option<BoardAt> {
    let token = stored_token(root)?;
    match served(root, repo)? {
        Served::Resident(port) => Some(BoardAt {
            url: resident_board_url(port, &repo.slug, &token),
            resident: true,
        }),
        Served::Dedicated(port) => Some(BoardAt {
            url: board_url(port, &token),
            resident: false,
        }),
    }
}

/// Where the resident server serves `repo`'s board, when a resident is live.
pub fn resident_url(root: &Path, repo: &crate::kernel::identity::RepoInfo) -> Option<String> {
    let (_, port) = live_resident(root)?;
    let token = stored_token(root)?;
    note_board(root, repo);
    Some(resident_board_url(port, &repo.slug, &token))
}
