//! A Markdown file in a session's worktree, read for the board's viewer.
//!
//! The page names a session and a path; the root comes from the board's own record of the
//! session, never from the request. What the request may reach is held narrow on purpose: the
//! terminal prints any path an agent writes, and a click on one must not turn the board into a
//! way to read the machine's files.

use std::io::Read;
use std::path::Path;

use crate::board::{Server, settings_now};
use crate::infra::paths::{InsideRefusal, resolve_inside};

use super::sessions::find_session;

/// The most a file may hold. A larger one is refused rather than cut, as half a document is
/// read as the whole of it.
pub const MARKDOWN_MAX_BYTES: u64 = 1 << 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownRead {
    /// Where the file is below the worktree, written with `/`: what the viewer's header shows.
    pub path: String,
    pub text: String,
    /// Seconds since the epoch, when the file system says.
    pub modified: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownRefusal {
    NoSession(String),
    NotFound,
    NotMarkdown,
    /// Not inside the worktree, or inside its `.git` or another checkout in it.
    Outside,
    NotRegular,
    TooLarge,
    NotUtf8,
}

/// `.md` and nothing else (`.markdown` is not offered), whatever the case.
fn names_markdown(name: &str) -> bool {
    name.len() > 3 && name.as_bytes()[name.len() - 3..].eq_ignore_ascii_case(b".md")
}

/// The Markdown file `path` names in the worktree of session `id`. The extension is asked of
/// what was written before the disk is touched, so a path that is not Markdown says nothing
/// about what is there, and again of what it resolves to, so a link cannot dress another file
/// as one.
pub fn session_markdown(
    server: &Server,
    id: &str,
    path: &str,
) -> Result<MarkdownRead, MarkdownRefusal> {
    let settings = settings_now(server);
    let session = find_session(server, &settings, id).map_err(MarkdownRefusal::NoSession)?;
    read_markdown_in(&session.worktree, path)
}

/// `read_markdown` for the worktree as the board records it. That record is text made lossily from what git listed, so a path that was not UTF-8
/// has U+FFFD in it where it did, and it may then name a different directory from the worktree (one really called that). Such a worktree is not
/// opened at all: the answer is the session's own refusal, as for a session with no usable worktree.
fn read_markdown_in(worktree: &str, path: &str) -> Result<MarkdownRead, MarkdownRefusal> {
    if worktree.contains('\u{FFFD}') {
        return Err(MarkdownRefusal::NoSession(
            "the session's worktree path is not valid UTF-8".to_string(),
        ));
    }
    read_markdown(Path::new(worktree), path)
}

fn read_markdown(root: &Path, path: &str) -> Result<MarkdownRead, MarkdownRefusal> {
    // The name is the last component, as it is for the resolved path: `./.md` is no more Markdown than `.md` is.
    let written_name = path.rsplit('/').next().unwrap_or(path);
    if !path.is_empty() && !path.contains('\0') && !names_markdown(written_name) {
        return Err(MarkdownRefusal::NotMarkdown);
    }
    let found = resolve_inside(root, path).map_err(|why| match why {
        InsideRefusal::Empty | InsideRefusal::NotFound => MarkdownRefusal::NotFound,
        InsideRefusal::Outside | InsideRefusal::Git => MarkdownRefusal::Outside,
    })?;
    let resolved_name = found.file.file_name().map(|n| n.to_string_lossy());
    if !resolved_name.is_some_and(|name| names_markdown(&name)) {
        return Err(MarkdownRefusal::NotMarkdown);
    }

    // Opened from the root down, one component at a time and never through a link: `resolve_inside` looked at the path a moment ago, and a
    // directory swapped for a symlink since then would otherwise lead out (`O_NOFOLLOW` on a path only guards its last component).
    // Without waiting, and looked at once it is open: a FIFO named like Markdown would block a blocking open for ever.
    // The name shown above the text must be the file's own: a name that is not UTF-8 would be shown with U+FFFD, which another
    // file may really be called, so such a file is not read.
    let shown = found
        .relative
        .components()
        .map(|c| c.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
        .ok_or(MarkdownRefusal::NotUtf8)?
        .join("/");
    let file = open_below(&found.root, &found.relative).map_err(|_| MarkdownRefusal::NotFound)?;
    let meta = file.metadata().map_err(|_| MarkdownRefusal::NotFound)?;
    if !meta.is_file() {
        return Err(MarkdownRefusal::NotRegular);
    }
    let mut bytes = Vec::new();
    file.take(MARKDOWN_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| MarkdownRefusal::NotFound)?;
    if bytes.len() as u64 > MARKDOWN_MAX_BYTES {
        return Err(MarkdownRefusal::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| MarkdownRefusal::NotUtf8)?;
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs());
    Ok(MarkdownRead {
        path: shown,
        text,
        modified,
    })
}

/// `relative` opened below `root`, a component at a time with `openat` from `/`, each without following a link. Any component that
/// is not a plain name, or that is a link, is a failure.
fn open_below(root: &Path, relative: &Path) -> std::io::Result<std::fs::File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;

    // From `/`, through the root's own components too: the root is canonical (no link in it), so a link swapped in for it or for
    // one of its ancestors after it was resolved is refused like one below it.
    if !root.is_absolute() || relative.components().next().is_none() {
        return Err(std::io::Error::other("no file named"));
    }
    let mut dir: OwnedFd = std::fs::File::open("/")?.into();
    let names: Vec<_> = root
        .components()
        .filter(|c| !matches!(c, Component::RootDir))
        .chain(relative.components())
        .collect();
    for (i, component) in names.iter().enumerate() {
        let Component::Normal(name) = component else {
            return Err(std::io::Error::other("not a plain name"));
        };
        let name = CString::new(name.as_bytes()).map_err(std::io::Error::other)?;
        let last = i + 1 == names.len();
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_CLOEXEC
            | if last {
                libc::O_NONBLOCK
            } else {
                libc::O_DIRECTORY
            };
        // SAFETY: `dir` is an open descriptor and `name` a NUL-terminated string that outlives the call.
        let fd = unsafe { libc::openat(dir.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` was just returned by `openat` and nothing else owns it.
        let opened = unsafe { OwnedFd::from_raw_fd(fd) };
        if last {
            return Ok(std::fs::File::from(opened));
        }
        dir = opened;
    }
    unreachable!("the loop returns at the last component")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worktree() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("docs")).unwrap();
        std::fs::write(dir.path().join("docs/a.md"), "# 見出し\n").unwrap();
        dir
    }

    #[test]
    fn a_markdown_file_is_read_with_its_path_below_the_worktree() {
        let dir = worktree();
        let read = read_markdown(dir.path(), "docs/a.md").unwrap();
        assert_eq!(read.path, "docs/a.md");
        assert_eq!(read.text, "# 見出し\n");
        assert!(read.modified.is_some());
        std::fs::write(dir.path().join("UP.MD"), "x").unwrap();
        assert!(read_markdown(dir.path(), "UP.MD").is_ok());
    }

    #[test]
    fn only_dot_md_is_markdown() {
        let dir = worktree();
        std::fs::write(dir.path().join("b.markdown"), "x").unwrap();
        std::fs::write(dir.path().join("c.txt"), "x").unwrap();
        std::fs::write(dir.path().join(".md"), "x").unwrap();
        for name in [
            "b.markdown",
            "c.txt",
            ".md",
            "./.md",
            "docs/.md",
            "docs/",
            "docs",
        ] {
            assert_eq!(
                read_markdown(dir.path(), name),
                Err(MarkdownRefusal::NotMarkdown),
                "{name}"
            );
        }
    }

    #[test]
    fn a_path_that_is_not_markdown_says_nothing_about_what_is_there() {
        let dir = worktree();
        assert_eq!(
            read_markdown(dir.path(), "none.txt"),
            Err(MarkdownRefusal::NotMarkdown)
        );
        assert_eq!(
            read_markdown(dir.path(), "none.md"),
            Err(MarkdownRefusal::NotFound)
        );
        assert_eq!(
            read_markdown(dir.path(), ""),
            Err(MarkdownRefusal::NotFound)
        );
    }

    #[test]
    fn a_file_outside_the_worktree_is_refused() {
        let dir = worktree();
        let other = tempfile::tempdir().unwrap();
        std::fs::write(other.path().join("x.md"), "x").unwrap();
        assert_eq!(
            read_markdown(dir.path(), other.path().join("x.md").to_str().unwrap()),
            Err(MarkdownRefusal::Outside)
        );
        assert_eq!(
            read_markdown(dir.path(), "../x.md"),
            Err(MarkdownRefusal::NotFound)
        );
    }

    #[test]
    fn a_link_to_a_file_that_is_not_markdown_is_refused() {
        let dir = worktree();
        std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), dir.path().join("l.md")).unwrap();
        assert_eq!(
            read_markdown(dir.path(), "l.md"),
            Err(MarkdownRefusal::NotMarkdown)
        );
    }

    // Only where the file system takes a name that is not UTF-8 (APFS refuses one).
    #[cfg(target_os = "linux")]
    #[test]
    fn a_file_whose_name_is_not_utf8_is_refused_rather_than_shown_under_another_name() {
        use std::os::unix::ffi::OsStrExt;
        let dir = worktree();
        let odd = dir.path().join(std::ffi::OsStr::from_bytes(b"n\xff.md"));
        std::fs::write(&odd, "x").unwrap();
        std::fs::write(dir.path().join("n\u{FFFD}.md"), "y").unwrap();
        std::os::unix::fs::symlink(&odd, dir.path().join("l.md")).unwrap();
        assert_eq!(
            read_markdown(dir.path(), "l.md"),
            Err(MarkdownRefusal::NotUtf8)
        );
    }

    #[test]
    fn a_file_over_the_limit_is_refused_and_one_at_it_is_read() {
        let dir = worktree();
        std::fs::write(
            dir.path().join("at.md"),
            vec![b'a'; MARKDOWN_MAX_BYTES as usize],
        )
        .unwrap();
        std::fs::write(
            dir.path().join("over.md"),
            vec![b'a'; MARKDOWN_MAX_BYTES as usize + 1],
        )
        .unwrap();
        assert!(read_markdown(dir.path(), "at.md").is_ok());
        assert_eq!(
            read_markdown(dir.path(), "over.md"),
            Err(MarkdownRefusal::TooLarge)
        );
    }

    #[test]
    fn text_that_is_not_utf8_and_a_directory_named_like_markdown_are_refused() {
        let dir = worktree();
        std::fs::write(dir.path().join("bad.md"), [0xff, 0xfe, b'a']).unwrap();
        std::fs::create_dir_all(dir.path().join("dir.md")).unwrap();
        assert_eq!(
            read_markdown(dir.path(), "bad.md"),
            Err(MarkdownRefusal::NotUtf8)
        );
        assert_eq!(
            read_markdown(dir.path(), "dir.md"),
            Err(MarkdownRefusal::NotRegular)
        );
    }

    #[test]
    fn a_directory_swapped_for_a_link_after_it_was_resolved_is_not_walked_through() {
        let dir = worktree();
        // The root as `resolve_inside` hands it over: canonical (a temporary directory may sit under a link, as `/var` does).
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("a.md"), "outside").unwrap();
        // What `resolve_inside` saw was `docs/a.md` in a real directory; now `docs` leads out.
        std::fs::remove_dir_all(dir.path().join("docs")).unwrap();
        std::os::unix::fs::symlink(out.path(), dir.path().join("docs")).unwrap();
        assert!(open_below(&root, Path::new("docs/a.md")).is_err());
        // The last component is not followed either, and a plain file is opened.
        std::os::unix::fs::symlink(out.path().join("a.md"), dir.path().join("l.md")).unwrap();
        assert!(open_below(&root, Path::new("l.md")).is_err());
        std::fs::write(dir.path().join("p.md"), "x").unwrap();
        assert!(open_below(&root, Path::new("p.md")).is_ok());
        assert!(open_below(&root, Path::new("../p.md")).is_err());
    }

    #[test]
    fn a_root_reached_through_a_link_is_not_walked_through() {
        let dir = worktree();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        assert!(open_below(&real, Path::new("docs/a.md")).is_ok());
        // The root, or an ancestor of it, swapped for a link after it was resolved: the walk from `/` refuses it.
        let links = tempfile::tempdir().unwrap();
        let link = std::fs::canonicalize(links.path()).unwrap().join("root");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(open_below(&link, Path::new("docs/a.md")).is_err());
        assert!(open_below(Path::new("relative"), Path::new("docs/a.md")).is_err());
    }

    #[test]
    fn a_worktree_path_with_a_replacement_character_is_refused_before_the_disk_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        // A directory really called that, holding a file that would be read if the worktree were opened.
        let odd = dir.path().join("a\u{FFFD}b");
        std::fs::create_dir_all(&odd).unwrap();
        std::fs::write(odd.join("a.md"), "x").unwrap();
        let odd = odd.to_str().unwrap();
        for path in ["a.md", "none.md", "", "x.txt"] {
            assert_eq!(
                read_markdown_in(odd, path),
                Err(MarkdownRefusal::NoSession(
                    "the session's worktree path is not valid UTF-8".to_string()
                )),
                "{path:?}"
            );
        }
        // An ordinary worktree is read as before.
        let ok = dir.path().join("wt");
        std::fs::create_dir_all(&ok).unwrap();
        std::fs::write(ok.join("a.md"), "y").unwrap();
        assert_eq!(
            read_markdown_in(ok.to_str().unwrap(), "a.md").unwrap().text,
            "y"
        );
    }
}
