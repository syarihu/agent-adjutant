//! The bytes of a custom persona's image, for the board to serve.

use super::custom::{MAX_IMAGE_BYTES, image_type, open_image};
use super::pool::{Icon, persona_pool};
use std::io::Read;

/// The image of the pool item `key`, with its content type. `None` when the pool has no such item
/// or its icon is not a file. The file is found through the pool, never through a path from the
/// caller, and read again within the size limit: it may have changed since the pool was listed.
pub fn persona_icon(
    dir: Option<&str>,
    key: &str,
) -> Result<Option<(Vec<u8>, &'static str)>, String> {
    let Some(dir) = dir.map(str::trim).filter(|d| !d.is_empty()) else {
        return Ok(None);
    };
    let pool = persona_pool(Some(dir));
    if let Some(error) = pool.error {
        return Err(error);
    }
    let Some(Icon::File { file }) = pool
        .items
        .into_iter()
        .find(|item| item.key == key)
        .map(|item| item.icon)
    else {
        return Ok(None);
    };
    let dir = crate::infra::paths::expand_home(dir);
    let (handle, _) = open_image(&dir, &file).map_err(|e| e.into_message())?;
    let mut bytes = Vec::new();
    handle
        .take(MAX_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{file}: {e}"))?;
    if bytes.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!("{file} is over 1 MiB"));
    }
    let kind =
        image_type(&file, &bytes).ok_or_else(|| format!("{file} is not a png, jpeg or webp"))?;
    Ok(Some((bytes, kind)))
}
