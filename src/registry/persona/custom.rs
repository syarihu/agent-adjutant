//! The person's own pool: a folder of images, and an optional `personas.json` that names them.

use super::pool::{Icon, Pool, PoolItem};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;

/// At most this many bytes per image, and this many images: a pool is read on every board poll.
pub const MAX_IMAGE_BYTES: u64 = 1024 * 1024;
pub const MAX_IMAGES: usize = 200;
const MAX_ID_CHARS: usize = 64;
const MAX_NAME_CHARS: usize = 32;
/// A character is a few lines of how to talk, and it is sent to an agent on every ask.
const MAX_CHARACTER_CHARS: usize = 400;

/// The content type of an image file of the pool, from its name and then checked against its
/// first bytes. SVG is not in the list on purpose: it can carry script.
pub(super) fn image_type(file: &str, head: &[u8]) -> Option<&'static str> {
    let ext = Path::new(file).extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" if head.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        "jpg" | "jpeg" if head.starts_with(&[0xff, 0xd8, 0xff]) => Some("image/jpeg"),
        "webp" if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" => {
            Some("image/webp")
        }
        _ => None,
    }
}

/// A plain file name, which is all a persona may name: no path, nothing that has to be escaped in
/// a URL path segment.
pub(super) fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// The first bytes of a regular file of the pool (a link is not followed), or why it is not one.
pub(super) fn open_image(dir: &Path, file: &str) -> Result<(std::fs::File, u64), ImageError> {
    if !plain_file_name(file) {
        return Err(ImageError::Invalid(format!(
            "{file} is not a plain file name"
        )));
    }
    let path = dir.join(file);
    let fs = |e: std::io::Error| ImageError::Fs(format!("{file}: {e}"));
    let meta = std::fs::symlink_metadata(&path).map_err(fs)?;
    if !meta.is_file() {
        return Err(ImageError::Invalid(format!("{file} is not a regular file")));
    }
    if meta.len() > MAX_IMAGE_BYTES {
        return Err(ImageError::Invalid(format!("{file} is over 1 MiB")));
    }
    let handle = std::fs::File::open(&path).map_err(fs)?;
    Ok((handle, meta.len()))
}

/// Why an image of the folder cannot be used. An image that is not a usable one (wrong type, too
/// big, a link) is left out of the pool and said; a failure of the file system is not a verdict on
/// the image, so it fails the pool and nobody's assignment changes because of it.
pub(super) enum ImageError {
    Invalid(String),
    Fs(String),
}

impl ImageError {
    pub(super) fn into_message(self) -> String {
        match self {
            ImageError::Invalid(why) | ImageError::Fs(why) => why,
        }
    }
}

pub(super) fn load(dir: &Path) -> Pool {
    match read(dir) {
        Ok(pool) => pool,
        Err(error) => Pool {
            error: Some(error),
            ..Pool::default()
        },
    }
}

fn read(dir: &Path) -> Result<Pool, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("cannot read personaDir {}: {e}", dir.display()))?;
    let mut warnings = Vec::new();
    let names = read_names(dir, &mut warnings)?;
    let mut files: Vec<String> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("cannot read personaDir {}: {e}", dir.display()))?;
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        if file == "personas.json" || file.starts_with('.') {
            continue;
        }
        files.push(file);
    }
    files.sort();
    let mut items = Vec::new();
    for file in files {
        let kind = Path::new(&file)
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        if !matches!(kind.as_deref(), Some("png" | "jpg" | "jpeg" | "webp")) {
            // Other files (and SVG, which can carry script) are not part of the pool.
            if kind.as_deref() == Some("svg") {
                warnings.push(format!("{file}: SVG is not used"));
            }
            continue;
        }
        let mut head = [0u8; 12];
        let checked = open_image(dir, &file).and_then(|(mut handle, _)| {
            let n = handle
                .read(&mut head)
                .map_err(|e| ImageError::Fs(format!("{file}: {e}")))?;
            image_type(&file, &head[..n])
                .ok_or_else(|| ImageError::Invalid(format!("{file} is not a png, jpeg or webp")))
        });
        match checked {
            Ok(_) => {}
            Err(ImageError::Invalid(why)) => {
                warnings.push(why);
                continue;
            }
            Err(ImageError::Fs(why)) => {
                return Err(format!("cannot read an image of personaDir: {why}"));
            }
        }
        if items.len() >= MAX_IMAGES {
            warnings.push(format!("only the first {MAX_IMAGES} images are used"));
            break;
        }
        let stem = Path::new(&file)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&file)
            .to_string();
        let (id, name, name_en, character) = match names.get(&file) {
            Some(listed) => (
                listed.id.clone(),
                listed.name.clone(),
                listed
                    .name_en
                    .clone()
                    .unwrap_or_else(|| listed.name.clone()),
                listed.character.clone(),
            ),
            None => (None, stem.clone(), stem, None),
        };
        items.push(PoolItem {
            key: format!("file:{file}"),
            id,
            name,
            name_en,
            character,
            icon: Icon::File { file },
        });
    }
    if items.is_empty() {
        warnings.push(format!("{} has no usable image", dir.display()));
    }
    Ok(Pool {
        items,
        error: None,
        warnings,
    })
}

/// What `personas.json` says about one image.
struct Listed {
    id: Option<String>,
    name: String,
    name_en: Option<String>,
    character: Option<String>,
}

type Names = HashMap<String, Listed>;

/// A stable persona id: 1 to 64 ASCII letters, digits, `.`, `_` or `-`, never trimmed so a value
/// with spaces is rejected. Cannot contain `:`, so it never collides with `file:` keys.
fn clean_id(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    (!s.is_empty()
        && s.len() <= MAX_ID_CHARS
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
    .then(|| s.to_string())
}

/// A `character` the agent can be given: text of 1 to 400 characters once trimmed, with no control
/// character but a line break or a tab. A Windows line break (`\r\n`) is stored as `\n`; a lone
/// `\r` makes the value unusable, since printed to a terminal it would overwrite the text before
/// it. Newlines are kept, since a few lines is the point.
fn clean_character(v: &Value) -> Option<String> {
    let text = v.as_str()?.replace("\r\n", "\n");
    let text = text.trim();
    (!text.is_empty()
        && text.chars().count() <= MAX_CHARACTER_CHARS
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t')))
    .then(|| text.to_string())
}

/// `personas.json` of the folder: `[{"file", "id", "name", "nameEn", "character"}]`. Absent is
/// fine; one that is there and cannot be parsed is an error, so a typo is not read as "no names".
/// An entry that does not name a plain file, or has no usable name, is skipped and said. An `id`
/// or `character` that is there and not usable is dropped and said, and the entry keeps its name.
fn read_names(dir: &Path, warnings: &mut Vec<String>) -> Result<Names, String> {
    let path = dir.join("personas.json");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A link to nothing also reads as not found: it is a list that is there and cannot be
            // read, and not a folder with no list.
            return match std::fs::symlink_metadata(&path) {
                Ok(_) => Err(format!(
                    "cannot read {}: it is a link to nothing",
                    path.display()
                )),
                Err(e2) if e2.kind() == std::io::ErrorKind::NotFound => Ok(Names::new()),
                Err(e2) => Err(format!("cannot read {}: {e2}", path.display())),
            };
        }
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    let list: Value = serde_json::from_str(&text)
        .map_err(|e| format!("{} is not valid JSON: {e}", path.display()))?;
    let Some(list) = list.as_array() else {
        return Err(format!("{} is not a list", path.display()));
    };
    let clean = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| {
                !s.is_empty()
                    && s.chars().count() <= MAX_NAME_CHARS
                    && !s.chars().any(char::is_control)
            })
            .map(str::to_string)
    };
    let mut names = Names::new();
    let mut seen_ids = HashSet::new();
    for entry in list {
        let Some(file) = entry.get("file").and_then(Value::as_str) else {
            warnings.push("personas.json: an entry has no `file`".to_string());
            continue;
        };
        if !plain_file_name(file) {
            warnings.push(format!("personas.json: {file:?} is not a plain file name"));
            continue;
        }
        let Some(name) = entry.get("name").and_then(clean) else {
            warnings.push(format!("personas.json: {file} has no usable `name`"));
            continue;
        };
        let id = match entry.get("id") {
            None | Some(Value::Null) => None,
            Some(v) => match clean_id(v) {
                Some(id) => {
                    if seen_ids.insert(id.clone()) {
                        Some(id)
                    } else {
                        warnings.push(format!("personas.json: the id {id} is used more than once"));
                        None
                    }
                }
                None => {
                    warnings.push(format!("personas.json: {file} has an unusable `id`"));
                    None
                }
            },
        };
        let character = match entry.get("character") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let character = clean_character(v);
                if character.is_none() {
                    warnings.push(format!("personas.json: {file} has an unusable `character`"));
                }
                character
            }
        };
        names.insert(
            file.to_string(),
            Listed {
                id,
                name,
                name_en: entry.get("nameEn").and_then(clean),
                character,
            },
        );
    }
    Ok(names)
}
