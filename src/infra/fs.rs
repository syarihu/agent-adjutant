use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How many names are tried before a claim gives up. Same-second sends are normal (a
/// worker filing two findings at once), so the counter is not an edge case to skip; a
/// thousand of them in one second is not a collision but a runaway.
pub(crate) const CLAIM_ATTEMPTS: usize = 1000;

pub(crate) fn remove_if_present(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("cannot remove {}: {e}", path.display())),
    }
}

/// Write `text` into `dir` under a name `list` will not return, so the file can be linked
/// into place complete. Staging inside the destination directory rather than in a temporary
/// one is what keeps the link possible: `hard_link` cannot cross a filesystem.
pub(crate) fn stage(dir: &Path, text: &str) -> Result<PathBuf, String> {
    stage_as(dir, text, false, true)
}

/// `stage`, readable by its owner only when `private` (unix; elsewhere the default), calling
/// `sync_all` before returning when `sync`.
fn stage_as(dir: &Path, text: &str, private: bool, sync: bool) -> Result<PathBuf, String> {
    use std::io::Write;
    for attempt in 0..CLAIM_ATTEMPTS {
        // Concurrent stagers are threads as well as processes, so the pid alone is not
        // unique; `create_new` plus a counter settles both.
        let path = dir.join(format!(".staging-{}-{attempt}", std::process::id()));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        match options.open(&path) {
            Ok(mut file) => {
                // A write that fails leaves a file behind — invisible to `list`, so it grows
                // unnoticed, and after a thousand of them nothing can be staged at all.
                // `sync_all` before the caller publishes it when `sync`: the point of writing here
                // and linking there is that the name never points at an incomplete file, and
                // without this that holds for a crash but not for a power cut.
                let written = if sync {
                    file.write_all(text.as_bytes())
                        .and_then(|()| file.sync_all())
                } else {
                    file.write_all(text.as_bytes())
                };
                return match written {
                    Ok(()) => Ok(path),
                    Err(e) => {
                        let _ = std::fs::remove_file(&path);
                        Err(format!("cannot write {}: {e}", path.display()))
                    }
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot write {}: {e}", path.display())),
        }
    }
    Err(format!(
        "cannot stage a file in {} after {CLAIM_ATTEMPTS} tries",
        dir.display()
    ))
}

/// Make an empty file at `path` only if nothing is there: `true` when this call made it,
/// `false` when the name was taken. Any other error goes back so each caller keeps its wording.
pub(crate) fn create_new(path: &Path) -> std::io::Result<bool> {
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e),
    }
}

/// Open the lock file at `path`, making its directory first. Never truncated and never removed:
/// unlinking a lock file while another process holds it open hands the next two callers two
/// different locks. The lock is advisory and released by the system when its holder exits.
pub(crate) fn open_lock(path: &Path) -> Result<std::fs::File, String> {
    parent_dir(path)?;
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))
}

/// Hold the lock at `path` until the returned handle is dropped, waiting for it if need be.
pub(crate) fn lock(path: &Path) -> Result<std::fs::File, String> {
    let file = open_lock(path)?;
    file.lock()
        .map_err(|e| format!("cannot lock {}: {e}", path.display()))?;
    Ok(file)
}

/// A locked file that is unlocked, not just closed, when dropped. A lock belongs to the open
/// file description, so a child another thread is starting keeps a copy between fork and exec
/// and a lock released only by closing outlives the close. Unlocking releases it whatever copies
/// exist.
#[derive(Debug)]
pub(crate) struct UnlockOnDrop(pub(crate) std::fs::File);

impl Drop for UnlockOnDrop {
    fn drop(&mut self) {
        // Nothing to do about a failure: closing the file follows.
        let _ = self.0.unlock();
    }
}

/// How long `try_lock` keeps asking before it believes a lock is held elsewhere: a child
/// between fork and exec gets a copy of every open file descriptor, lock files included,
/// and keeps it until it execs (`O_CLOEXEC` closes it only at exec). So for that window a
/// lock dropped in the parent still looks held, and one attempt would wrongly report "busy".
const RELEASE_GRACE: Duration = Duration::from_millis(500);

/// The pause between attempts while `try_lock` waits for a lock to clear.
const RELEASE_POLL: Duration = Duration::from_millis(10);

/// `lock` without waiting for another process, but allowing for a forked child: `None` only
/// once the lock has stayed held for `RELEASE_GRACE`.
///
/// A child process between fork and exec keeps a copy of every open lock file until it
/// execs, so a lock dropped in the parent can still look held for that brief window. To
/// avoid reporting "busy" prematurely, this retries for up to `RELEASE_GRACE`. A caller
/// must expect this call to take up to that long when the lock is really held elsewhere.
pub(crate) fn try_lock(path: &Path) -> Result<Option<std::fs::File>, String> {
    try_lock_within(path, RELEASE_GRACE)
}

fn try_lock_within(path: &Path, grace: Duration) -> Result<Option<std::fs::File>, String> {
    let file = open_lock(path)?;
    let deadline = Instant::now() + grace;
    loop {
        if try_hold(&file, path)? {
            return Ok(Some(file));
        }
        let now = Instant::now();
        if now >= deadline {
            return Ok(None);
        }
        std::thread::sleep(RELEASE_POLL.min(deadline - now));
    }
}

/// How many times a lock is taken again because its path had been unlinked and made anew.
const LOCK_RETRIES: usize = 5;

/// Whether `path` still names the file `held` is open on. A missing path does not. Where inodes
/// cannot be compared, it is taken to.
fn names(held: &std::fs::File, path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (held.metadata(), std::fs::metadata(path)) {
            (Ok(held), Ok(now)) => held.dev() == now.dev() && held.ino() == now.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (held, path);
        true
    }
}

/// `lock` for a lock file somebody may remove: one that has been unlinked while this waited, or
/// between its `open` and its `lock`, is a lock nobody else is using, so the handle is dropped and
/// the path opened again. Two callers then never hold two different locks for one path.
///
/// The check of the path is unix-only (it compares inodes); elsewhere this is `lock`, and a
/// caller that unlinks lock files must not do it there.
pub(crate) fn lock_checked(path: &Path) -> Result<std::fs::File, String> {
    lock_checked_with(path, || {})
}

/// `lock_checked`, calling `between` after each lock is taken and before the path is checked:
/// where a test replaces the file.
fn lock_checked_with(path: &Path, mut between: impl FnMut()) -> Result<std::fs::File, String> {
    for _ in 0..LOCK_RETRIES {
        let file = lock(path)?;
        between();
        if names(&file, path) {
            return Ok(file);
        }
    }
    Err(format!(
        "cannot lock {}: it keeps being replaced",
        path.display()
    ))
}

/// `try_lock` with the check of `lock_checked`: a lock that was replaced is `None`, as if held.
pub(crate) fn try_lock_checked(path: &Path) -> Result<Option<std::fs::File>, String> {
    try_lock_checked_with(path, || {})
}

fn try_lock_checked_with(
    path: &Path,
    between: impl FnOnce(),
) -> Result<Option<std::fs::File>, String> {
    let Some(file) = try_lock(path)? else {
        return Ok(None);
    };
    between();
    Ok(names(&file, path).then_some(file))
}

/// One attempt to lock a file `open_lock` opened: `false` when another handle holds it.
/// The single-attempt form for callers that poll by themselves, so that they open the file
/// once rather than on every attempt.
pub(crate) fn try_hold(file: &std::fs::File, path: &Path) -> Result<bool, String> {
    match file.try_lock() {
        Ok(()) => Ok(true),
        Err(std::fs::TryLockError::WouldBlock) => Ok(false),
        Err(std::fs::TryLockError::Error(e)) => Err(format!("cannot lock {}: {e}", path.display())),
    }
}

// ── plumbing ─────────────────────────────────────────────────────────

fn render_json<T: Serialize + ?Sized>(value: &T) -> Result<String, String> {
    serde_json::to_string_pretty(value)
        .map(|s| s + "\n")
        .map_err(|e| e.to_string())
}

pub(crate) fn parent_dir(path: &Path) -> Result<&Path, String> {
    let parent = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    Ok(parent)
}

/// Replace whatever is at `path` with `value`, in one step.
///
/// A record is read by a process other than the one writing it, and a reader that catches
/// a half-written file reads no record at all — which for a presence check means a live
/// session reported as absent. Writing beside the record, syncing it and renaming over it
/// means the name never points at a partial file, even after a crash.
pub(crate) fn write_json<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<(), String> {
    write_json_as(path, value, false)
}

/// `write_json` for a record that holds text a person would not paste anywhere: the file is
/// readable by its owner only, from the moment it exists.
pub(crate) fn write_json_private<T: Serialize + ?Sized>(
    path: &Path,
    value: &T,
) -> Result<(), String> {
    write_json_as(path, value, true)
}

fn write_json_as<T: Serialize + ?Sized>(
    path: &Path,
    value: &T,
    private: bool,
) -> Result<(), String> {
    write_text_as(path, &render_json(value)?, private, true)
}

/// Replace whatever is at `path` with `text`, in one step: staged beside it and renamed over it,
/// so a symlink standing at `path` is replaced and never written through.
pub(crate) fn write_text(path: &Path, text: &str) -> Result<(), String> {
    write_text_as(path, text, false, true)
}

/// `write_json_private` for text that is not JSON: a screen kept for a person to read.
pub(crate) fn write_text_private(path: &Path, text: &str) -> Result<(), String> {
    write_text_as(path, text, true, true)
}

/// `write_text_private` without `sync_all`, for display-only logs where a crash losing the last
/// update is acceptable and the rename still keeps the file whole against concurrent readers.
pub(crate) fn write_text_private_no_sync(path: &Path, text: &str) -> Result<(), String> {
    write_text_as(path, text, true, false)
}

/// Append `text` to `path` with `O_APPEND` and without `sync_all`, keeping it readable by its
/// owner only (mode 0600 on unix, both when created and when an existing file has another mode).
/// On unix `O_NOFOLLOW` refuses a symlink standing at `path` so an append never writes through one.
pub(crate) fn append_text_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    parent_dir(path)?;
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // `OpenOptions::mode` applies only on create; tighten an existing file before writing.
        if file
            .metadata()
            .map_err(|e| format!("cannot inspect {}: {e}", path.display()))?
            .permissions()
            .mode()
            & 0o777
            != 0o600
        {
            file.set_permissions(std::fs::Permissions::from_mode(0o600))
                .map_err(|e| format!("cannot set permissions on {}: {e}", path.display()))?;
        }
    }
    file.write_all(text.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn write_text_as(path: &Path, text: &str, private: bool, sync: bool) -> Result<(), String> {
    let parent = parent_dir(path)?;
    let staged = stage_as(parent, text, private, sync)?;
    std::fs::rename(&staged, path).map_err(|e| {
        let _ = std::fs::remove_file(&staged);
        format!("cannot write {}: {e}", path.display())
    })
}

/// `write_json` for a file somebody else owns and may have tightened: the new one takes the old
/// one's permission bits (unix), so a `0600` file does not come back `0644`.
pub(crate) fn replace_json(path: &Path, value: &Value) -> Result<(), String> {
    let parent = parent_dir(path)?;
    let staged = stage(parent, &render_json(value)?)?;
    let finish = || -> Result<(), String> {
        #[cfg(unix)]
        if let Ok(old) = std::fs::metadata(path) {
            std::fs::set_permissions(&staged, old.permissions())
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        }
        std::fs::rename(&staged, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
    };
    finish().inspect_err(|_| {
        let _ = std::fs::remove_file(&staged);
    })
}

pub(crate) enum CreateError {
    /// The name already exists. Not a failure — an answer.
    Taken,
    Failed(String),
}

/// Write `value` at `path` only if nothing is there, and say which of the two happened.
pub(crate) fn create_new_json(path: &Path, value: &Value) -> Result<(), CreateError> {
    let parent = parent_dir(path).map_err(CreateError::Failed)?;
    let text = render_json(value).map_err(CreateError::Failed)?;
    let staged = stage(parent, &text).map_err(CreateError::Failed)?;
    let result = match std::fs::hard_link(&staged, path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Err(CreateError::Taken),
        Err(e) => Err(CreateError::Failed(format!(
            "cannot write {}: {e}",
            path.display()
        ))),
    };
    let _ = std::fs::remove_file(&staged);
    result
}

/// Whether anything at all is at `path`, a symlink included — with "cannot tell" kept apart.
///
/// `symlink_metadata` rather than `try_exists`: `try_exists` follows a symlink, so one whose
/// target has gone answers "nothing here", and "nothing here" is the answer each caller goes
/// on to act on. Asked about the link itself, the answer is that something is there — and the
/// read that follows fails, which is the "there and cannot be read" each caller already has.
pub(crate) fn record_exists(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

pub(crate) fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()
}

/// How long after a file's latest timestamp metadata alone may be trusted.
/// Filesystems with coarse timestamp granularity (up to 1–2 s) can stamp two writes with the
/// same modified time, so files newer than this margin are re-read (the "racy clean" rule).
pub(crate) const RACY_MARGIN: Duration = Duration::from_secs(2);

/// File identity and timestamps used to check whether a cached read may still be current.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    ino: u64,
    #[cfg(unix)]
    ctime: i64,
    #[cfg(unix)]
    ctime_nsec: i64,
    #[cfg(unix)]
    mtime: i64,
    #[cfg(unix)]
    mtime_nsec: i64,
}

impl FileStamp {
    /// Snapshot a regular file's identity and timestamps. Returns `None` for non-files or
    /// filesystems that do not report modification times, so callers fail closed and re-read.
    pub(crate) fn from_metadata(meta: &std::fs::Metadata) -> Option<Self> {
        if !meta.is_file() {
            return None;
        }
        Self::from_any_metadata(meta)
    }

    /// Snapshot a directory's identity and timestamps. Returns `None` for non-directories or
    /// filesystems that do not report modification times, so callers fail closed and re-read.
    pub(crate) fn from_dir_metadata(meta: &std::fs::Metadata) -> Option<Self> {
        if !meta.is_dir() {
            return None;
        }
        Self::from_any_metadata(meta)
    }

    /// Whether both stamps name the same filesystem entry (`dev` and `ino` on Unix), ignoring
    /// content length and timestamps so callers can tell a replaced directory from one whose
    /// entries were merely updated.
    pub(crate) fn same_identity(&self, other: &Self) -> bool {
        #[cfg(unix)]
        {
            self.dev == other.dev && self.ino == other.ino
        }
        #[cfg(not(unix))]
        {
            self == other
        }
    }

    fn from_any_metadata(meta: &std::fs::Metadata) -> Option<Self> {
        let modified = meta.modified().ok()?;
        Some(Self {
            len: meta.len(),
            modified,
            #[cfg(unix)]
            dev: {
                use std::os::unix::fs::MetadataExt;
                meta.dev()
            },
            #[cfg(unix)]
            ino: {
                use std::os::unix::fs::MetadataExt;
                meta.ino()
            },
            #[cfg(unix)]
            ctime: {
                use std::os::unix::fs::MetadataExt;
                meta.ctime()
            },
            #[cfg(unix)]
            ctime_nsec: {
                use std::os::unix::fs::MetadataExt;
                meta.ctime_nsec()
            },
            #[cfg(unix)]
            mtime: {
                use std::os::unix::fs::MetadataExt;
                meta.mtime()
            },
            #[cfg(unix)]
            mtime_nsec: {
                use std::os::unix::fs::MetadataExt;
                meta.mtime_nsec()
            },
        })
    }

    /// Whether the file was already at least `margin` older than `observed_at` when read.
    /// Checking both `modified` and (on Unix) `ctime` prevents trusting metadata when two writes
    /// can land inside the same coarse filesystem timestamp tick, or when a file is rewritten in
    /// place while preserving `mtime`.
    pub(crate) fn is_clean_at(&self, observed_at: SystemTime, margin: Duration) -> bool {
        let old_enough =
            |t: SystemTime| observed_at.duration_since(t).is_ok_and(|age| age >= margin);
        if !old_enough(self.modified) {
            return false;
        }
        #[cfg(unix)]
        {
            let Some(ctime) = unix_time(self.ctime, self.ctime_nsec) else {
                return false;
            };
            if !old_enough(ctime) {
                return false;
            }
            let Some(mtime) = unix_time(self.mtime, self.mtime_nsec) else {
                return false;
            };
            if !old_enough(mtime) {
                return false;
            }
        }
        true
    }
}

#[cfg(unix)]
fn unix_time(secs: i64, nsec: i64) -> Option<SystemTime> {
    let nanos = u32::try_from(nsec).ok().filter(|&n| n < 1_000_000_000)?;
    if secs >= 0 {
        UNIX_EPOCH.checked_add(Duration::new(secs as u64, nanos))
    } else {
        UNIX_EPOCH
            .checked_sub(Duration::from_secs(secs.unsigned_abs()))?
            .checked_add(Duration::from_nanos(u64::from(nanos)))
    }
}

/// Result of reading and parsing one JSON file along with its metadata stamp.
pub(crate) struct StampedRead<T> {
    pub(crate) stamp: Option<FileStamp>,
    pub(crate) clean: bool,
    /// Monotonic instant captured before opening the file, used to prevent a slower concurrent
    /// reader from overwriting a newer reader's cache entry without relying on wall-clock order.
    pub(crate) started_at: Instant,
    pub(crate) value: Option<T>,
}

/// One matching directory entry produced by `scan_json_dir_cached`.
pub(crate) enum ScanItem<T> {
    /// File metadata matched a clean cached entry, so the file was not opened or parsed.
    Hit { name: OsString, stamp: FileStamp },
    /// File was read and parsed from disk.
    Read {
        name: OsString,
        read: StampedRead<T>,
    },
}

/// Read a single regular UTF-8 JSON file, recording `observed_at` before opening so any
/// concurrent or same-tick write makes `clean` false. Returns `None` on I/O errors or non-files.
pub(crate) fn read_json_stamped<T>(
    path: &Path,
    margin: Duration,
    parse: impl FnOnce(&str) -> Option<T>,
) -> Option<StampedRead<T>> {
    use std::io::Read;
    let started_at = Instant::now();
    let observed_at = SystemTime::now();
    let mut file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = FileStamp::from_metadata(&meta);
    let mut text = String::new();
    file.read_to_string(&mut text).ok()?;
    let value = parse(&text);
    let clean = stamp.is_some_and(|s| s.is_clean_at(observed_at, margin));
    Some(StampedRead {
        stamp,
        clean,
        started_at,
        value,
    })
}

/// Scan `dir` for `.json` files whose stem passes `wanted`, avoiding opening or parsing files
/// whose current metadata matches a clean entry in `known`.
pub(crate) fn scan_json_dir_cached<T>(
    dir: &Path,
    wanted: impl Fn(&str) -> bool,
    known: &HashMap<OsString, FileStamp>,
    margin: Duration,
    mut parse: impl FnMut(&str) -> Option<T>,
) -> Vec<ScanItem<T>> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        if !path
            .file_stem()
            .is_some_and(|stem| wanted(&stem.to_string_lossy()))
        {
            continue;
        }
        let name = entry.file_name();
        if let Some(&known_stamp) = known.get(&name)
            && std::fs::metadata(&path)
                .ok()
                .and_then(|meta| FileStamp::from_metadata(&meta))
                == Some(known_stamp)
        {
            items.push(ScanItem::Hit {
                name,
                stamp: known_stamp,
            });
            continue;
        }
        if let Some(read) = read_json_stamped(&path, margin, &mut parse) {
            items.push(ScanItem::Read { name, read });
        }
    }
    items
}

/// Outcome of reading a regular UTF-8 file without following symlinks or blocking on FIFOs.
pub(crate) enum RegularFile {
    Missing,
    Text(String),
    NotRegular,
    TooLarge(u64),
    Error(std::io::Error),
    InvalidUtf8(std::string::FromUtf8Error),
}

/// Read `path` as UTF-8 only when it is a regular file of at most `max_bytes`.
///
/// On Unix, opens with `O_NOFOLLOW | O_NONBLOCK` so a symlink swap or FIFO cannot read another
/// file or block the caller.
pub(crate) fn read_regular_utf8(path: &Path, max_bytes: usize) -> RegularFile {
    use std::io::Read;
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return RegularFile::Missing,
        Err(e) => return RegularFile::Error(e),
    };
    if !meta.file_type().is_file() {
        return RegularFile::NotRegular;
    }
    if meta.len() > max_bytes as u64 {
        return RegularFile::TooLarge(meta.len());
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return RegularFile::Missing,
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return RegularFile::NotRegular,
        Err(e) => return RegularFile::Error(e),
    };
    let meta = match file.metadata() {
        Ok(meta) => meta,
        Err(e) => return RegularFile::Error(e),
    };
    if !meta.file_type().is_file() {
        return RegularFile::NotRegular;
    }
    if meta.len() > max_bytes as u64 {
        return RegularFile::TooLarge(meta.len());
    }
    let mut buf = Vec::new();
    if let Err(e) = file.take(max_bytes as u64 + 1).read_to_end(&mut buf) {
        return RegularFile::Error(e);
    }
    if buf.len() > max_bytes {
        return RegularFile::TooLarge(buf.len() as u64);
    }
    match String::from_utf8(buf) {
        Ok(text) => RegularFile::Text(text),
        Err(e) => RegularFile::InvalidUtf8(e),
    }
}

/// Fork a child, call `let_go` while the child is held between fork and exec, then let the child
/// go on and call `then` while it is still on its way to exec. The child holds a copy of every
/// file this process has open, lock files included, as a pty's child does in that window, so a
/// lock released in `let_go` is still held through that copy when `then` starts, and stays so for
/// about 50 ms. Two pipes make it certain rather than a matter of timing: the child says it has
/// forked through one, and waits on the other until `let_go` has returned (or panicked, which
/// closes it). Returns once the child has ended.
#[cfg(all(test, unix))]
pub(crate) fn let_go_in_a_fork_window(let_go: impl FnOnce(), then: impl FnOnce()) {
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    let (mut forked, said) = std::io::pipe().unwrap();
    let (wait, mut go) = std::io::pipe().unwrap();
    let (said_fd, wait_fd, go_fd) = (said.as_raw_fd(), wait.as_raw_fd(), go.as_raw_fd());
    let forker = std::thread::spawn(move || {
        let pause = libc::timespec {
            tv_sec: 0,
            tv_nsec: 50_000_000,
        };
        let mut command = std::process::Command::new("true");
        // SAFETY: only async-signal-safe calls (close, write, read, nanosleep) between fork and
        // exec, on descriptors that stay open until the spawn returns.
        unsafe {
            command.pre_exec(move || {
                // The child's copy of the writing end, so that a parent that goes away is EOF.
                libc::close(go_fd);
                libc::write(said_fd, b"x".as_ptr().cast(), 1);
                let mut byte = 0u8;
                libc::read(wait_fd, (&raw mut byte).cast(), 1);
                libc::nanosleep(&pause, std::ptr::null_mut());
                Ok(())
            });
        }
        let mut child = command.spawn().unwrap();
        drop((said, wait));
        child.wait().unwrap();
    });
    forked.read_exact(&mut [0u8; 1]).unwrap();
    let_go();
    go.write_all(b"x").unwrap();
    drop(go);
    then();
    forker.join().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_new_answers_false_on_a_taken_name_and_leaves_it_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("claim");
        assert!(create_new(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "");
        std::fs::write(&path, "kept").unwrap();
        assert!(!create_new(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
    }

    #[test]
    fn create_new_hands_other_errors_back() {
        let dir = tempfile::tempdir().unwrap();
        let err = create_new(&dir.path().join("missing").join("claim")).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn try_lock_answers_none_while_another_handle_holds_it_and_takes_it_after() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("deeper").join("a.lock");
        let held = lock(&path).unwrap();
        assert!(try_lock(&path).unwrap().is_none());
        drop(held);
        assert!(try_lock(&path).unwrap().is_some());
        assert!(path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_lock_let_go_while_a_forked_child_has_not_exec_d_yet_is_not_busy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.lock");
        let held = lock(&path).unwrap();
        let mut taken = None;
        let_go_in_a_fork_window(
            || drop(held),
            || taken = Some(try_lock(&path).unwrap().is_some()),
        );
        assert_eq!(taken, Some(true));
    }

    #[test]
    fn a_lock_really_held_elsewhere_is_reported_busy_only_after_the_grace() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.lock");
        let _held = lock(&path).unwrap();
        let start = Instant::now();
        assert!(try_lock(&path).unwrap().is_none());
        assert!(start.elapsed() >= RELEASE_GRACE);
        assert!(try_lock_within(&path, Duration::ZERO).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_lock_whose_path_was_replaced_after_it_was_taken_is_taken_again_on_the_new_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.lock");
        let mut replaced = 0;
        let got = lock_checked_with(&path, || {
            // Once: as a sweep that unlinked the path just after this took the old file.
            if replaced == 0 {
                std::fs::remove_file(&path).unwrap();
                drop(open_lock(&path).unwrap());
            }
            replaced += 1;
        })
        .unwrap();
        assert_eq!(replaced, 2);
        assert!(names(&got, &path));
        assert!(try_lock(&path).unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn a_try_lock_on_a_path_that_was_replaced_is_not_a_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.lock");
        let replaced = try_lock_checked_with(&path, || {
            std::fs::remove_file(&path).unwrap();
            drop(open_lock(&path).unwrap());
        })
        .unwrap();
        assert!(replaced.is_none());
        assert!(try_lock_checked(&path).unwrap().is_some());
        // And a path that is gone is not the file that was locked either.
        let gone = try_lock_checked_with(&path, || std::fs::remove_file(&path).unwrap()).unwrap();
        assert!(gone.is_none());
    }

    #[test]
    fn open_lock_leaves_what_is_in_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.lock");
        std::fs::write(&path, "kept").unwrap();
        drop(open_lock(&path).unwrap());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
    }

    #[test]
    fn write_json_writes_a_typed_record_as_pretty_json() {
        #[derive(Serialize)]
        struct Record {
            id: String,
            count: u32,
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record.json");
        let record = Record {
            id: "a".into(),
            count: 2,
        };
        write_json(&path, &record).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            serde_json::to_string_pretty(&record).unwrap() + "\n"
        );
        let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
        assert_eq!(names.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn replace_json_keeps_the_mode_of_the_file_it_replaces() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, "{}").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        replace_json(&path, &serde_json::json!({ "a": 1 })).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn append_text_private_creates_0600_appends_and_refuses_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("log.jsonl");
        append_text_private(&path, "first\n").unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        append_text_private(&path, "second\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "first\nsecond\n");

        // An existing file with wider permissions is tightened to 0600 on append.
        let wide = dir.path().join("wide.jsonl");
        std::fs::write(&wide, "old\n").unwrap();
        std::fs::set_permissions(&wide, std::fs::Permissions::from_mode(0o644)).unwrap();
        append_text_private(&wide, "new\n").unwrap();
        assert_eq!(
            std::fs::metadata(&wide).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read_to_string(&wide).unwrap(), "old\nnew\n");

        let target = dir.path().join("target.txt");
        std::fs::write(&target, "untouched\n").unwrap();
        let link = dir.path().join("link.jsonl");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(append_text_private(&link, "injected\n").is_err());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched\n");
    }

    #[cfg(unix)]
    #[test]
    fn write_text_private_no_sync_sets_0600_and_replaces_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target.txt");
        std::fs::write(&target, "untouched\n").unwrap();
        let link = dir.path().join("log.jsonl");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        write_text_private_no_sync(&link, "replaced\n").unwrap();
        assert!(!std::fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(
            std::fs::metadata(&link).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "replaced\n");
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched\n");
    }

    #[test]
    fn file_stamp_rejects_recent_or_future_timestamps_and_checks_ctime() {
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let old = now - Duration::from_secs(10);
        let recent = now - Duration::from_millis(500);
        let future = now + Duration::from_secs(5);
        let make = |modified: SystemTime, ctime_secs: i64| FileStamp {
            len: 42,
            modified,
            #[cfg(unix)]
            dev: 1,
            #[cfg(unix)]
            ino: 2,
            #[cfg(unix)]
            ctime: ctime_secs,
            #[cfg(unix)]
            ctime_nsec: 0,
            #[cfg(unix)]
            mtime: modified
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
            #[cfg(unix)]
            mtime_nsec: 0,
        };

        assert!(make(old, 9_990).is_clean_at(now, Duration::from_secs(2)));
        assert!(!make(recent, 9_990).is_clean_at(now, Duration::from_secs(2)));
        // Clock stepped backward: fails closed.
        assert!(!make(future, 9_990).is_clean_at(now, Duration::from_secs(2)));
        #[cfg(unix)]
        {
            // Old mtime but recent ctime (e.g. in-place rewrite with preserved mtime).
            assert!(!make(old, 9_999).is_clean_at(now, Duration::from_secs(2)));
            // Invalid ctime_nsec fails closed.
            let mut bad = make(old, 9_990);
            bad.ctime_nsec = 1_500_000_000;
            assert!(!bad.is_clean_at(now, Duration::from_secs(2)));
        }
    }

    #[test]
    fn file_stamp_distinguishes_files_from_dirs_and_checks_identity() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        let sub = dir.path().join("sub");
        std::fs::write(&file, "a").unwrap();
        std::fs::create_dir(&sub).unwrap();

        let file_meta = std::fs::symlink_metadata(&file).unwrap();
        let dir_meta = std::fs::symlink_metadata(&sub).unwrap();

        assert!(FileStamp::from_metadata(&file_meta).is_some());
        assert!(FileStamp::from_metadata(&dir_meta).is_none());
        assert!(FileStamp::from_dir_metadata(&file_meta).is_none());

        let before = FileStamp::from_dir_metadata(&dir_meta).unwrap();
        // Adding a child inside the directory changes its timestamps, not its identity.
        std::fs::write(sub.join("child"), "x").unwrap();
        let after_child =
            FileStamp::from_dir_metadata(&std::fs::symlink_metadata(&sub).unwrap()).unwrap();
        assert!(before.same_identity(&after_child));

        #[cfg(unix)]
        {
            let other = dir.path().join("other");
            std::fs::create_dir(&other).unwrap();
            let other_stamp =
                FileStamp::from_dir_metadata(&std::fs::symlink_metadata(&other).unwrap()).unwrap();
            assert!(!before.same_identity(&other_stamp));
        }
    }

    #[test]
    fn scan_json_dir_cached_skips_clean_hits_and_rereads_changed_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("item.json");
        std::fs::write(&path, r#"{"v":1}"#).unwrap();

        let mut parses = 0usize;
        let first = scan_json_dir_cached(
            dir.path(),
            |_| true,
            &HashMap::new(),
            Duration::ZERO,
            |text| {
                parses += 1;
                serde_json::from_str::<Value>(text).ok()
            },
        );
        assert_eq!(parses, 1);
        let (name, stamp) = match &first[0] {
            ScanItem::Read { name, read } => {
                assert_eq!(read.value.as_ref().unwrap()["v"], 1);
                (name.clone(), read.stamp.unwrap())
            }
            ScanItem::Hit { .. } => panic!("expected Read"),
        };

        let known = HashMap::from([(name.clone(), stamp)]);
        let second = scan_json_dir_cached(
            dir.path(),
            |_| true,
            &known,
            Duration::ZERO,
            |text| {
                parses += 1;
                serde_json::from_str::<Value>(text).ok()
            },
        );
        assert_eq!(parses, 1, "unchanged clean file must not be parsed again");
        assert!(matches!(&second[0], ScanItem::Hit { .. }));

        // Rewrite in place with identical byte length and pinned mtime.
        let fixed_mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, r#"{"v":2}"#).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(fixed_mtime)
            .unwrap();
        let third = scan_json_dir_cached(
            dir.path(),
            |_| true,
            &known,
            Duration::ZERO,
            |text| {
                parses += 1;
                serde_json::from_str::<Value>(text).ok()
            },
        );
        // On Unix ctime detects the rewrite even with identical len and mtime; if a filesystem
        // somehow kept ctime identical too, a non-zero margin catches it (tested in record_cache).
        if cfg!(unix) {
            assert_eq!(parses, 2);
            match &third[0] {
                ScanItem::Read { read, .. } => assert_eq!(read.value.as_ref().unwrap()["v"], 2),
                ScanItem::Hit { .. } => panic!("expected Read after same-length rewrite"),
            }
        }
    }
}
