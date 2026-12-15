//! The bytes of a custom persona's image, for the board to serve.

use super::custom::{MAX_IMAGE_BYTES, image_type, open_image};
use super::pool::{Icon, Pool, persona_pool};
use std::io::Read;
use std::sync::Mutex;
use std::time::SystemTime;

/// What the validated pool of a folder was made from. A page asks for many images at once, and
/// opening the head of every image of the folder for each is the dearest part of serving one, so the
/// pool is kept for as long as the folder, its list and the names in it are as they were. A file
/// repaired or changed in place is seen through its size and time in the listing; the bytes that
/// are served are checked again (size and type) when they are read.
#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    dir: String,
    dir_modified: SystemTime,
    list_modified: Option<SystemTime>,
    /// Each file's name, size and modification time, from the listing: a file repaired, grown or
    /// shrunk in place keeps its name and changes the others.
    files: Vec<(String, u64, Option<SystemTime>)>,
}

static POOL: Mutex<Option<(Stamp, Pool)>> = Mutex::new(None);

fn stamp_of(dir: &str) -> Option<Stamp> {
    let path = crate::infra::paths::expand_home(dir);
    let dir_modified = std::fs::metadata(&path).ok()?.modified().ok()?;
    // A list that is neither there nor absent (it cannot be looked at) is not cached around.
    let list_modified = match std::fs::symlink_metadata(path.join("personas.json")) {
        Ok(meta) => Some(meta.modified().ok()?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => return None,
    };
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&path).ok()? {
        let entry = entry.ok()?;
        let meta = entry.metadata().ok()?;
        files.push((
            entry.file_name().to_string_lossy().to_string(),
            meta.len(),
            meta.modified().ok(),
        ));
    }
    files.sort();
    Some(Stamp {
        dir: dir.to_string(),
        dir_modified,
        list_modified,
        files,
    })
}

fn cached_pool(dir: &str) -> Pool {
    let Some(stamp) = stamp_of(dir) else {
        return persona_pool(Some(dir));
    };
    if let Ok(held) = POOL.lock()
        && let Some((was, pool)) = held.as_ref()
        && *was == stamp
    {
        return pool.clone();
    }
    let pool = persona_pool(Some(dir));
    // A pool that could not be read is not kept: the next request looks again.
    if pool.error.is_none()
        && let Ok(mut held) = POOL.lock()
    {
        *held = Some((stamp, pool.clone()));
    }
    pool
}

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
    let pool = cached_pool(dir);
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
