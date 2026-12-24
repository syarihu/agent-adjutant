//! In-process cache for the task records, gate records, and answered plan gates read by
//! `/api/state`, the resident server's board index, and discovery passes of background jobs.
//!
//! Only read models and "is there work to do?" scans use this cache. Writers (`task::update`,
//! `task::edit`, `gate::answer`, `gate::decide`, etc.), explicit refresh actions, and any job
//! step that acts on a task never consult it and continue reading directly from disk.
//!
//! Freshness is checked against `FileStamp` (`len`, `modified`, and on Unix `dev`, `ino`,
//! `ctime`, and `mtime`) together with a racy-clean margin (`infra::fs::RACY_MARGIN`) so that
//! same-length rewrites and two writes landing in the same coarse timestamp tick are re-read.
//! Deleted, filtered-out, or unreadable files are dropped on the scan that notices them, and
//! total entries across all shelves and hubs are bounded by LRU eviction.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::gate;
use crate::infra::fs::{FileStamp, RACY_MARGIN, ScanItem, StampedRead};
use crate::task;

use super::view::{CachedTask, RecordCard};

/// Total cached records kept across all hubs and shelves.
///
/// A long-history board holds roughly 400 files (tasks, gate records, answered plan gates), so
/// 4096 entries covers around 10 such boards inside one resident server while keeping memory
/// bounded because diff bodies and archived task text are stripped before caching. Every registered
/// board — including finished parent-task hubs and unopened boards — now scans its task records
/// through this shared bound; once total cached files across all boards and shelves exceed 4096,
/// full-board sweeps will evict entries across shelves and re-read them on subsequent passes.
pub const DEFAULT_MAX_ENTRIES: usize = 4096;

#[derive(Clone)]
struct Entry<T> {
    stamp: FileStamp,
    clean: bool,
    started_at: Instant,
    access: u64,
    /// `None` caches a successfully read file that did not parse (or was filtered out after
    /// parsing, such as a rejected plan gate) so polls do not re-parse it until it changes.
    value: Option<T>,
}

#[derive(Clone, Copy)]
enum Shelf {
    Tasks,
    Records,
    AnsweredPlans,
}

/// Logical directory key. Including `state_dir` ensures two state roots with the same hub slug
/// can never serve each other's cached entries even when sharing a `RecordCache`.
type DirKey = (PathBuf, String);

type ShelfMap<T> = HashMap<DirKey, HashMap<OsString, Entry<T>>>;

#[derive(Default)]
struct CacheInner {
    access: u64,
    total: usize,
    tasks: ShelfMap<CachedTask>,
    records: ShelfMap<RecordCard>,
    answered_plans: ShelfMap<gate::Gate>,
}

impl CacheInner {
    fn evict_if_needed(&mut self, max_entries: usize) {
        if self.total <= max_entries {
            return;
        }
        let excess = self.total - max_entries;
        // Pick the eviction cutoff in O(total) without cloning keys for surviving entries.
        let mut accesses: Vec<u64> = Vec::with_capacity(self.total);
        for map in self.tasks.values() {
            accesses.extend(map.values().map(|e| e.access));
        }
        for map in self.records.values() {
            accesses.extend(map.values().map(|e| e.access));
        }
        for map in self.answered_plans.values() {
            accesses.extend(map.values().map(|e| e.access));
        }
        let nth = excess
            .saturating_sub(1)
            .min(accesses.len().saturating_sub(1));
        accesses.select_nth_unstable(nth);
        let cutoff = accesses[nth];

        let mut victims: Vec<(u64, Shelf, DirKey, OsString)> = Vec::with_capacity(excess);
        for (dir_key, dir) in &self.tasks {
            for (name, entry) in dir {
                if entry.access <= cutoff {
                    victims.push((entry.access, Shelf::Tasks, dir_key.clone(), name.clone()));
                }
            }
        }
        for (dir_key, dir) in &self.records {
            for (name, entry) in dir {
                if entry.access <= cutoff {
                    victims.push((entry.access, Shelf::Records, dir_key.clone(), name.clone()));
                }
            }
        }
        for (dir_key, dir) in &self.answered_plans {
            for (name, entry) in dir {
                if entry.access <= cutoff {
                    victims.push((
                        entry.access,
                        Shelf::AnsweredPlans,
                        dir_key.clone(),
                        name.clone(),
                    ));
                }
            }
        }
        victims.sort_unstable_by_key(|(access, _, _, _)| *access);
        for (_, shelf, dir_key, name) in victims.into_iter().take(excess) {
            let removed = match shelf {
                Shelf::Tasks => remove_entry(&mut self.tasks, &dir_key, &name),
                Shelf::Records => remove_entry(&mut self.records, &dir_key, &name),
                Shelf::AnsweredPlans => remove_entry(&mut self.answered_plans, &dir_key, &name),
            };
            if removed {
                self.total = self.total.saturating_sub(1);
            }
        }
    }
}

fn remove_entry<T>(map: &mut ShelfMap<T>, dir_key: &DirKey, name: &OsStr) -> bool {
    let Some(dir) = map.get_mut(dir_key) else {
        return false;
    };
    let removed = dir.remove(name).is_some();
    if dir.is_empty() {
        map.remove(dir_key);
    }
    removed
}

fn snapshot_clean<T>(map: &ShelfMap<T>, dir_key: &DirKey) -> HashMap<OsString, FileStamp> {
    let Some(dir) = map.get(dir_key) else {
        return HashMap::new();
    };
    dir.iter()
        .filter(|(_, entry)| entry.clean)
        .map(|(name, entry)| (name.clone(), entry.stamp))
        .collect()
}

fn commit_scan<T: Clone>(
    inner_total: &mut usize,
    next_access: &mut u64,
    map: &mut ShelfMap<T>,
    dir_key: &DirKey,
    items: Vec<ScanItem<T>>,
) -> (Vec<Option<T>>, Vec<(OsString, usize)>) {
    let old = map.remove(dir_key).unwrap_or_default();
    let old_len = old.len();
    let mut new_dir: HashMap<OsString, Entry<T>> = HashMap::with_capacity(items.len());
    let mut out: Vec<Option<T>> = Vec::with_capacity(items.len());
    let mut reread: Vec<(OsString, usize)> = Vec::new();

    let mut bump = || {
        *next_access = next_access.wrapping_add(1);
        *next_access
    };

    for item in items {
        match item {
            ScanItem::Hit { name, stamp } => {
                if let Some(mut entry) = old.get(&name).cloned()
                    && entry.clean
                    && entry.stamp == stamp
                {
                    entry.access = bump();
                    out.push(entry.value.clone());
                    new_dir.insert(name, entry);
                } else {
                    let idx = out.len();
                    out.push(None);
                    reread.push((name, idx));
                }
            }
            ScanItem::Read { name, read } => {
                if let Some(prev) = old.get(&name)
                    && prev.started_at > read.started_at
                {
                    let mut kept = prev.clone();
                    kept.access = bump();
                    out.push(kept.value.clone());
                    new_dir.insert(name, kept);
                    continue;
                }
                out.push(read.value.clone());
                if let Some(stamp) = read.stamp {
                    new_dir.insert(
                        name,
                        Entry {
                            stamp,
                            clean: read.clean,
                            started_at: read.started_at,
                            access: bump(),
                            value: read.value,
                        },
                    );
                }
            }
        }
    }

    let new_len = new_dir.len();
    *inner_total = inner_total.saturating_sub(old_len) + new_len;
    if !new_dir.is_empty() {
        map.insert(dir_key.clone(), new_dir);
    }
    (out, reread)
}

fn commit_reread<T: Clone>(
    inner_total: &mut usize,
    next_access: &mut u64,
    map: &mut ShelfMap<T>,
    dir_key: &DirKey,
    name: OsString,
    read: StampedRead<T>,
) -> Option<T> {
    let dir = map.entry(dir_key.clone()).or_default();
    if let Some(prev) = dir.get(&name)
        && prev.started_at > read.started_at
    {
        return prev.value.clone();
    }
    let result = read.value.clone();
    if let Some(stamp) = read.stamp {
        *next_access = next_access.wrapping_add(1);
        let existed = dir
            .insert(
                name,
                Entry {
                    stamp,
                    clean: read.clean,
                    started_at: read.started_at,
                    access: *next_access,
                    value: read.value,
                },
            )
            .is_some();
        if !existed {
            *inner_total += 1;
        }
    }
    if dir.is_empty() {
        map.remove(dir_key);
    }
    result
}

/// Stat-validated, LRU-bounded cache of projected records read by `/api/state`, the resident
/// server's board index, and background discovery scans.
pub struct RecordCache {
    max_entries: usize,
    margin: Duration,
    inner: Mutex<CacheInner>,
}

impl Default for RecordCache {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_ENTRIES, RACY_MARGIN)
    }
}

impl RecordCache {
    pub fn new(max_entries: usize, margin: Duration) -> Self {
        Self {
            max_entries,
            margin,
            inner: Mutex::new(CacheInner::default()),
        }
    }

    pub(crate) fn tasks(&self, state_dir: &Path, slug: &str) -> Vec<CachedTask> {
        let mut items = self.load_map(
            state_dir,
            slug,
            |inner| &mut inner.tasks,
            |known| task::list_cached(state_dir, slug, known, self.margin, CachedTask::of),
            |name| task::read_cached_by_name(state_dir, slug, name, self.margin, CachedTask::of),
        );
        items.sort_by(|a, b| {
            a.task
                .order
                .cmp(&b.task.order)
                .then_with(|| a.task.created_at.cmp(&b.task.created_at))
        });
        items
    }

    pub(crate) fn records(&self, state_dir: &Path, slug: &str) -> Vec<RecordCard> {
        let mut items = self.load_map(
            state_dir,
            slug,
            |inner| &mut inner.records,
            |known| {
                gate::list_cached(
                    state_dir,
                    slug,
                    gate::Shelf::Record,
                    known,
                    self.margin,
                    |g| Some(RecordCard::of(&g)),
                )
            },
            |name| {
                gate::read_cached_by_name(
                    state_dir,
                    slug,
                    gate::Shelf::Record,
                    name,
                    self.margin,
                    |g| Some(RecordCard::of(&g)),
                )
            },
        );
        items.sort_by(|a, b| a.gate.opened_at.cmp(&b.gate.opened_at));
        items
    }

    pub(crate) fn answered_plans(&self, state_dir: &Path, slug: &str) -> Vec<gate::Gate> {
        let keep_approved = |g: gate::Gate| {
            (g.kind == gate::Kind::Plan
                && matches!(g.decision.as_deref(), Some("approve" | "choice")))
            .then_some(g)
        };
        let mut items = self.load_map(
            state_dir,
            slug,
            |inner| &mut inner.answered_plans,
            |known| {
                gate::list_of_kind_cached(
                    state_dir,
                    slug,
                    gate::Shelf::Answered,
                    gate::Kind::Plan,
                    known,
                    self.margin,
                    keep_approved,
                )
            },
            |name| {
                gate::read_cached_by_name(
                    state_dir,
                    slug,
                    gate::Shelf::Answered,
                    name,
                    self.margin,
                    keep_approved,
                )
            },
        );
        items.sort_by(|a, b| a.opened_at.cmp(&b.opened_at));
        items
    }

    fn load_map<T: Clone>(
        &self,
        state_dir: &Path,
        slug: &str,
        pick: fn(&mut CacheInner) -> &mut ShelfMap<T>,
        scan: impl FnOnce(&HashMap<OsString, FileStamp>) -> Vec<ScanItem<T>>,
        reread: impl Fn(&OsStr) -> Option<StampedRead<T>>,
    ) -> Vec<T> {
        let dir_key: DirKey = (state_dir.to_path_buf(), slug.to_string());
        let known = match self.inner.lock() {
            Ok(mut inner) => snapshot_clean(pick(&mut inner), &dir_key),
            Err(_) => HashMap::new(),
        };

        // Filesystem I/O and JSON parsing run outside the cache lock.
        let items = scan(&known);

        let (mut out, pending) = {
            let Ok(mut inner) = self.inner.lock() else {
                // Poisoned mutex: return the scanned values without caching.
                return items
                    .into_iter()
                    .filter_map(|item| match item {
                        ScanItem::Read { read, .. } => read.value,
                        ScanItem::Hit { name, .. } => reread(&name).and_then(|r| r.value),
                    })
                    .collect();
            };
            let inner = &mut *inner;
            let result = commit_scan_with(inner, pick, &dir_key, items);
            inner.evict_if_needed(self.max_entries);
            result
        };

        for (name, idx) in pending {
            let Some(read) = reread(&name) else {
                continue;
            };
            let value = if let Ok(mut inner) = self.inner.lock() {
                let inner = &mut *inner;
                let value = commit_reread_with(inner, pick, &dir_key, name, read);
                inner.evict_if_needed(self.max_entries);
                value
            } else {
                read.value
            };
            out[idx] = value;
        }

        out.into_iter().flatten().collect()
    }

    #[cfg(test)]
    pub(crate) fn entry_count(&self) -> usize {
        self.inner.lock().unwrap().total
    }

    #[cfg(test)]
    pub(crate) fn has_task(&self, slug: &str, name: &str) -> bool {
        self.inner
            .lock()
            .unwrap()
            .tasks
            .iter()
            .any(|((_, s), dir)| s == slug && dir.contains_key(OsStr::new(name)))
    }

    #[cfg(test)]
    pub(crate) fn has_record(&self, slug: &str, name: &str) -> bool {
        self.inner
            .lock()
            .unwrap()
            .records
            .iter()
            .any(|((_, s), dir)| s == slug && dir.contains_key(OsStr::new(name)))
    }

    #[cfg(test)]
    pub(crate) fn has_plan(&self, slug: &str, name: &str) -> bool {
        self.inner
            .lock()
            .unwrap()
            .answered_plans
            .iter()
            .any(|((_, s), dir)| s == slug && dir.contains_key(OsStr::new(name)))
    }
}

/// Read `slug`'s task records through `cache` when provided, or directly from disk when `None`.
///
/// Returned tasks keep `task::list`'s `(order, created_at)` ordering. When cached, all tasks drop
/// derived card keys from `extra` (see `CachedTask::of`), and finished tasks also omit
/// `instruction`, `issue_snapshot`, and `plan`; callers must only pass `Some(cache)` when they do
/// not read those fields.
pub(crate) fn tasks_or_list(
    cache: Option<&RecordCache>,
    state_dir: &Path,
    slug: &str,
) -> Vec<task::Task> {
    match cache {
        Some(cache) => cache
            .tasks(state_dir, slug)
            .into_iter()
            .map(|c| c.task)
            .collect(),
        None => task::list(state_dir, slug),
    }
}

fn commit_scan_with<T: Clone>(
    inner: &mut CacheInner,
    pick: fn(&mut CacheInner) -> &mut ShelfMap<T>,
    dir_key: &DirKey,
    items: Vec<ScanItem<T>>,
) -> (Vec<Option<T>>, Vec<(OsString, usize)>) {
    let mut total = inner.total;
    let mut access = inner.access;
    let result = commit_scan(&mut total, &mut access, pick(inner), dir_key, items);
    inner.total = total;
    inner.access = access;
    result
}

fn commit_reread_with<T: Clone>(
    inner: &mut CacheInner,
    pick: fn(&mut CacheInner) -> &mut ShelfMap<T>,
    dir_key: &DirKey,
    name: OsString,
    read: StampedRead<T>,
) -> Option<T> {
    let mut total = inner.total;
    let mut access = inner.access;
    let result = commit_reread(&mut total, &mut access, pick(inner), dir_key, name, read);
    inner.total = total;
    inner.access = access;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn make_task(id: &str, title: &str, status: task::Status) -> task::Task {
        let mut t = task::Task::new(
            id.to_string(),
            task::Kind::Start,
            title.to_string(),
            task::DoneWhen::Pr,
            "20261201T000000Z",
        );
        t.status = status;
        t
    }

    fn write_task(root: &Path, slug: &str, task: &task::Task) -> std::path::PathBuf {
        let path = root
            .join("tasks")
            .join(slug)
            .join(format!("{}.json", task.id));
        crate::infra::fs::write_json(&path, task).unwrap();
        path
    }

    fn make_gate(id: &str, kind: gate::Kind, task_id: &str) -> gate::Gate {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "kind": kind,
            "worktree": "/tmp/wt",
            "title": id,
            "task": task_id,
            "wait": kind == gate::Kind::Plan,
            "openedAt": "20261201T000000Z",
        }))
        .unwrap()
    }

    fn write_json_file(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn cache_reflects_add_rewrite_same_length_rewrite_and_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let slug = "acme-widget";
        let cache = RecordCache::default();

        // Add
        let t1 = make_task("t1", "Alpha", task::Status::Queued);
        let p1 = write_task(tmp.path(), slug, &t1);
        let first = cache.tasks(tmp.path(), slug);
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].task.title, "Alpha");
        assert!(cache.has_task(slug, "t1.json"));

        // Rewrite (different content and length) via atomic save_at
        let t1_v2 = make_task("t1", "Alpha updated", task::Status::Dispatched);
        write_task(tmp.path(), slug, &t1_v2);
        let second = cache.tasks(tmp.path(), slug);
        assert_eq!(second[0].task.title, "Alpha updated");
        assert_eq!(second[0].task.status, task::Status::Dispatched);

        // Rewrite in place with identical byte length and pinned mtime
        let t1_v3 = make_task("t1", "Bravo updated", task::Status::Dispatched);
        let text_v2 = serde_json::to_string_pretty(&t1_v2).unwrap();
        let text_v3 = serde_json::to_string_pretty(&t1_v3).unwrap();
        assert_eq!(text_v2.len(), text_v3.len());
        let old_mtime = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        write_json_file(&p1, &text_v2);
        std::fs::File::options()
            .write(true)
            .open(&p1)
            .unwrap()
            .set_modified(old_mtime)
            .unwrap();
        assert_eq!(cache.tasks(tmp.path(), slug)[0].task.title, "Alpha updated");

        write_json_file(&p1, &text_v3);
        std::fs::File::options()
            .write(true)
            .open(&p1)
            .unwrap()
            .set_modified(old_mtime)
            .unwrap();
        assert_eq!(cache.tasks(tmp.path(), slug)[0].task.title, "Bravo updated");

        // Add second task
        let t2 = make_task("t2", "Charlie", task::Status::Queued);
        write_task(tmp.path(), slug, &t2);
        assert_eq!(cache.tasks(tmp.path(), slug).len(), 2);

        // Delete first task: removed from results AND evicted from cache immediately
        std::fs::remove_file(&p1).unwrap();
        let after_delete = cache.tasks(tmp.path(), slug);
        assert_eq!(after_delete.len(), 1);
        assert_eq!(after_delete[0].task.id, "t2");
        assert!(!cache.has_task(slug, "t1.json"));
        assert!(cache.has_task(slug, "t2.json"));
    }

    #[test]
    fn cache_rereads_two_writes_with_identical_stamp_when_entry_is_racy() {
        // Simulate a coarse filesystem where two writes share identical dev/ino/len/mtime/ctime.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t1.json");
        let t_v1 = make_task("t1", "First", task::Status::Queued);
        let t_v2 = make_task("t1", "Secnd", task::Status::Queued);
        let text_v1 = serde_json::to_string(&t_v1).unwrap();
        let text_v2 = serde_json::to_string(&t_v2).unwrap();
        assert_eq!(text_v1.len(), text_v2.len());
        std::fs::write(&path, &text_v1).unwrap();
        let stamp = FileStamp::from_metadata(&std::fs::metadata(&path).unwrap()).unwrap();

        let mut total = 0;
        let mut access = 0;
        let mut map: ShelfMap<CachedTask> = HashMap::new();
        let dir_key: DirKey = (dir.path().to_path_buf(), "s".to_string());
        let name = OsString::from("t1.json");

        // First read recorded as racy (`clean = false`), as happens inside `RACY_MARGIN`.
        let (out1, reread1) = commit_scan(
            &mut total,
            &mut access,
            &mut map,
            &dir_key,
            vec![ScanItem::Read {
                name: name.clone(),
                read: StampedRead {
                    stamp: Some(stamp),
                    clean: false,
                    started_at: Instant::now(),
                    value: Some(CachedTask::of(t_v1)),
                },
            }],
        );
        assert!(reread1.is_empty());
        assert_eq!(out1[0].as_ref().unwrap().task.title, "First");

        // Because `clean` is false, the next snapshot MUST omit `t1.json` even though the stamp
        // is completely unchanged.
        let known = snapshot_clean(&map, &dir_key);
        assert!(known.is_empty(), "racy entry must not be trusted as clean");

        // Second write at the exact same stamp is therefore re-read and replaces the entry.
        let (out2, _) = commit_scan(
            &mut total,
            &mut access,
            &mut map,
            &dir_key,
            vec![ScanItem::Read {
                name,
                read: StampedRead {
                    stamp: Some(stamp),
                    clean: true,
                    started_at: Instant::now(),
                    value: Some(CachedTask::of(t_v2)),
                },
            }],
        );
        assert_eq!(out2[0].as_ref().unwrap().task.title, "Secnd");
        assert!(snapshot_clean(&map, &dir_key).contains_key(OsStr::new("t1.json")));
    }

    #[test]
    fn cache_isolates_different_state_dirs_sharing_the_same_slug() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let slug = "acme-widget";
        write_task(
            dir_a.path(),
            slug,
            &make_task("t1", "From A", task::Status::Queued),
        );
        write_task(
            dir_b.path(),
            slug,
            &make_task("t1", "From B", task::Status::Queued),
        );

        let cache = RecordCache::new(16, Duration::ZERO);
        assert_eq!(cache.tasks(dir_a.path(), slug)[0].task.title, "From A");
        assert_eq!(cache.tasks(dir_b.path(), slug)[0].task.title, "From B");
        assert_eq!(cache.tasks(dir_a.path(), slug)[0].task.title, "From A");
    }

    #[test]
    fn cache_skips_corrupt_records_and_picks_up_fixes() {
        let tmp = tempfile::tempdir().unwrap();
        let slug = "acme-widget";
        let cache = RecordCache::default();
        let task_path = tmp.path().join("tasks").join(slug).join("bad.json");

        write_json_file(&task_path, "{broken json");
        assert!(cache.tasks(tmp.path(), slug).is_empty());
        assert!(cache.has_task(slug, "bad.json"));

        // Fix the file: must appear immediately.
        write_json_file(
            &task_path,
            &serde_json::to_string(&make_task("bad", "Fixed", task::Status::Queued)).unwrap(),
        );
        let fixed = cache.tasks(tmp.path(), slug);
        assert_eq!(fixed.len(), 1);
        assert_eq!(fixed[0].task.title, "Fixed");

        // Corrupt a previously valid file: must disappear immediately.
        write_json_file(&task_path, "{still broken");
        assert!(cache.tasks(tmp.path(), slug).is_empty());

        // Delete the file: cache entry is dropped.
        std::fs::remove_file(&task_path).unwrap();
        assert!(cache.tasks(tmp.path(), slug).is_empty());
        assert!(!cache.has_task(slug, "bad.json"));
    }

    #[test]
    fn cache_bounds_total_entries_with_lru_eviction() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = RecordCache::new(3, Duration::ZERO);

        for i in 0..2 {
            write_task(
                tmp.path(),
                "hub-a",
                &make_task(&format!("a{i}"), "A", task::Status::Queued),
            );
            write_task(
                tmp.path(),
                "hub-b",
                &make_task(&format!("b{i}"), "B", task::Status::Queued),
            );
        }

        // Load hub-a (2 entries), then hub-b (2 more -> total 4, capped to 3).
        assert_eq!(cache.tasks(tmp.path(), "hub-a").len(), 2);
        assert_eq!(cache.tasks(tmp.path(), "hub-b").len(), 2);
        assert_eq!(cache.entry_count(), 3);
        assert!(cache.has_task("hub-b", "b0.json"));
        assert!(cache.has_task("hub-b", "b1.json"));
        // Only one of hub-a's entries remains (LRU dropped the earliest accessed).
        let remaining_a = usize::from(cache.has_task("hub-a", "a0.json"))
            + usize::from(cache.has_task("hub-a", "a1.json"));
        assert_eq!(remaining_a, 1);

        // Deleted directory entries clear immediately too.
        std::fs::remove_dir_all(tmp.path().join("tasks").join("hub-b")).unwrap();
        assert!(cache.tasks(tmp.path(), "hub-b").is_empty());
        assert!(!cache.has_task("hub-b", "b0.json"));
        assert_eq!(cache.entry_count(), 1);
    }

    #[test]
    fn cache_strips_heavy_text_and_filters_unapproved_plans() {
        let tmp = tempfile::tempdir().unwrap();
        let slug = "acme-widget";
        let cache = RecordCache::default();

        // Finished task drops instruction/snapshot/plan while keeping title and checkpoint.
        let mut done = make_task("t-done", "Finished title", task::Status::Done);
        done.instruction = Some("long instruction".to_string());
        done.checkpoint = Some(task::Checkpoint {
            worktree: Some("/tmp/wt".to_string()),
            ..task::Checkpoint::default()
        });
        write_task(tmp.path(), slug, &done);
        let cached_tasks = cache.tasks(tmp.path(), slug);
        assert_eq!(cached_tasks.len(), 1);
        assert!(cached_tasks[0].text_omitted);
        assert!(cached_tasks[0].task.instruction.is_none());
        assert_eq!(cached_tasks[0].task.title, "Finished title");
        assert!(cached_tasks[0].task.checkpoint.is_some());

        // Gate record drops diff body and keeps diff_size.
        let mut rec = make_gate("20261201T000001Z-diff-record", gate::Kind::Diff, "t-live");
        rec.diff = Some("diff --git a/x b/x\n+hello\n".to_string());
        let expected_size = rec.diff.as_ref().unwrap().len();
        write_json_file(
            &tmp.path()
                .join("gates")
                .join(slug)
                .join("records")
                .join(format!("{}.json", rec.id)),
            &serde_json::to_string(&rec).unwrap(),
        );
        let cached_records = cache.records(tmp.path(), slug);
        assert_eq!(cached_records.len(), 1);
        assert!(cached_records[0].gate.diff.is_none());
        assert_eq!(cached_records[0].diff_size, Some(expected_size));
        assert!(cache.has_record(slug, &format!("{}.json", rec.id)));

        // Answered plans keep only approve/choice.
        let mut approved = make_gate("20261201T000002Z-plan", gate::Kind::Plan, "t-live");
        approved.decision = Some("approve".to_string());
        let mut changes = make_gate("20261201T000003Z-plan", gate::Kind::Plan, "t-live");
        changes.decision = Some("changes".to_string());
        let ans_dir = tmp.path().join("gates").join(slug).join("answered");
        write_json_file(
            &ans_dir.join(format!("{}.json", approved.id)),
            &serde_json::to_string(&approved).unwrap(),
        );
        write_json_file(
            &ans_dir.join(format!("{}.json", changes.id)),
            &serde_json::to_string(&changes).unwrap(),
        );
        let cached_plans = cache.answered_plans(tmp.path(), slug);
        assert_eq!(cached_plans.len(), 1);
        assert_eq!(cached_plans[0].id, approved.id);
        assert!(cache.has_plan(slug, &format!("{}.json", changes.id)));
    }
}
