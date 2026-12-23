//! Global registry — maps repo names to their graph.db paths.
//!
//! Lives at `~/.travsr/registry.json`. Writes are atomic: JSON is written
//! to a sibling `.registry.json.tmp` then renamed into place so a crash
//! during write never produces a corrupt file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::federation::{RepositoryCatalog, RepositoryId};
use anyhow::Context as _;

/// Path to the global registry file: `~/.travsr/registry.json`.
pub fn registry_path() -> PathBuf {
    home_dir().join(".travsr").join("registry.json")
}

/// Strip the Windows extended-length / verbatim path prefix (`\\?\`) that
/// `std::fs::canonicalize` prepends on Windows, so registry keys and displayed
/// paths read as normal paths (UX-018). Verbatim UNC (`\\?\UNC\server\share`)
/// is rewritten back to its `\\server\share` form. No-op on any path without the
/// prefix, so it is safe to call unconditionally on every platform (a POSIX path
/// never carries it).
pub fn strip_verbatim_prefix(p: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if let Some(rest) = p.strip_prefix(r"\\?\UNC\") {
        Cow::Owned(format!(r"\\{rest}"))
    } else if let Some(rest) = p.strip_prefix(r"\\?\") {
        Cow::Borrowed(rest)
    } else {
        Cow::Borrowed(p)
    }
}

/// Human-facing display name for a registry entry (UX-018): the repo-root
/// basename, with the Windows `\\?\` verbatim prefix stripped. Registry *keys*
/// stay the full canonical repo-root path — unique across `~/proj` vs
/// `/home/user/proj`, which is what dedup relies on — so this is a display-only
/// derivation. #705 screenshotted the current repo listed by its full prefixed
/// path sitting next to a basename-named entry; deriving every Name from the
/// basename makes the column read consistently regardless of how old the entry
/// is. Falls back to the cleaned full path when the key has no final component
/// (e.g. a bare drive root), so it never returns an empty string.
///
/// Splits on both `/` and `\` explicitly rather than via `Path::file_name`,
/// because a registry key is a Windows path even when this runs on Unix (the
/// registry file is portable and the tests exercise Windows paths on every OS),
/// and `Path::file_name` only treats `/` as a separator off Windows.
pub fn display_name(key: &str) -> String {
    let cleaned = strip_verbatim_prefix(key).into_owned();
    cleaned
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or(cleaned)
}

/// Path components of a registry key or a repo name, on either separator.
pub fn path_parts(path: &str) -> Vec<&str> {
    path.split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .collect()
}

/// The components of a relative repo name (`core`, `teamA/core`), which may
/// match the trailing components of a registry key. `None` for a full path,
/// rooted or with a drive, which names one key and must match it whole.
pub fn tail_parts(name: &str) -> Option<Vec<&str>> {
    // A drive is a letter, `:`, then a separator or nothing (`C:`, `C:\x`),
    // not any name with a colon second (`a:b` is a folder name).
    let drive = matches!(name.as_bytes(), [l, b':', rest @ ..]
        if l.is_ascii_alphabetic() && matches!(rest.first(), None | Some(b'/' | b'\\')));
    let full = name.starts_with(['/', '\\']) || drive;
    let parts = path_parts(name);
    (!full && !parts.is_empty()).then_some(parts)
}

/// Outcome of [`unregister_resolving`].
#[derive(Debug, PartialEq, Eq)]
pub enum UnregisterResult {
    /// The entry was found and removed. Carries the registry key that was
    /// removed, which is the repo root the sandbox derived its grants from
    /// (#575).
    Removed(String),
    /// No entry matched by key, cleaned key, or basename.
    NotFound,
    /// A basename matched more than one entry; the caller must disambiguate
    /// with a full path. Carries the colliding entries' cleaned full paths.
    Ambiguous(Vec<String>),
}

/// A registry row: where this repo's `graph.db` lives, plus what the registry
/// knows about the repo ever having been indexed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoEntry {
    pub db_path: PathBuf,
    repository_id: Option<RepositoryId>,
    index_history: IndexHistory,
}

/// What the registry records about a repo's indexing history (#454). The db file
/// cannot answer this on its own: it is created by `SqliteStore::open` at the
/// *start* of `init`, and deleting it takes any evidence stored inside it along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IndexHistory {
    /// Row written before the registry tracked index completions, so whether the
    /// repo was ever indexed is not knowable from the registry.
    Untracked,
    NeverIndexed,
    IndexedAt(u64),
}

/// Index state of one registry entry, as reported by `travsr repos` and the MCP
/// `repos_list` tool (#454).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexStatus {
    /// The graph.db is on disk.
    Indexed,
    /// An index completed at some point and the graph.db has since gone.
    IndexMissing,
    /// Registered, with no index run ever completed for it.
    NotIndexed,
    /// The graph.db is gone and this entry predates index tracking, so the
    /// registry cannot say which of the two cases above it is.
    Unknown,
}

impl IndexStatus {
    /// Machine-facing tag: the CLI `--json` `status` field and the MCP TSV.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Indexed => "indexed",
            Self::IndexMissing => "index_missing",
            Self::NotIndexed => "not_indexed",
            Self::Unknown => "unknown",
        }
    }

    /// Text for the CLI table's `Exists` column, keeping its `yes` / `no (...)`
    /// shape.
    pub fn label(self) -> &'static str {
        match self {
            Self::Indexed => "yes",
            Self::IndexMissing => "no (index deleted)",
            Self::NotIndexed => "no (never indexed)",
            Self::Unknown => "no (unknown)",
        }
    }
}

impl RepoEntry {
    /// Stable catalog identity, with compatibility for legacy registry rows.
    pub fn repository_id(&self) -> RepositoryId {
        self.repository_id
            .clone()
            .unwrap_or_else(|| RepositoryId::local(&self.db_path))
    }

    pub fn index_status(&self) -> IndexStatus {
        if self.db_path.exists() {
            return IndexStatus::Indexed;
        }
        match self.index_history {
            IndexHistory::IndexedAt(_) => IndexStatus::IndexMissing,
            IndexHistory::NeverIndexed => IndexStatus::NotIndexed,
            IndexHistory::Untracked => IndexStatus::Unknown,
        }
    }
}

/// SEC (#507, Windows): mirror the Unix owner-only restriction via `icacls`,
/// following the daemon's graph.db pattern. `/inheritance:r` strips all
/// inherited ACEs; `/grant:r` re-grants to the current user only —
/// `(OI)(CI)F` on directories so children inherit the restriction, plain `F`
/// on files. `USERDOMAIN\USERNAME` avoids ambiguity on domain-joined
/// machines. Best-effort with loud warnings, matching the Unix branches.
#[cfg(windows)]
fn restrict_to_owner_windows(path: &Path) {
    let Some(path_str) = path.to_str() else {
        tracing::warn!(
            path = %path.display(),
            "path is not valid UTF-8, skipping icacls permission restriction"
        );
        return;
    };
    let user = std::env::var("USERNAME").unwrap_or_default();
    if user.is_empty() {
        tracing::warn!(
            path = %path.display(),
            "USERNAME env var not set, skipping permission restriction on Windows"
        );
        return;
    }
    let domain = std::env::var("USERDOMAIN").unwrap_or_default();
    let account = if domain.is_empty() {
        user
    } else {
        format!("{domain}\\{user}")
    };
    let grant = if path.is_dir() {
        format!("{account}:(OI)(CI)F")
    } else {
        format!("{account}:(F)")
    };
    let status = std::process::Command::new("icacls")
        .args([path_str, "/inheritance:r", "/grant:r", &grant])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    match status {
        Ok(s) if s.success() => {}
        Ok(s) => tracing::warn!(
            path = %path.display(),
            exit_code = ?s.code(),
            "icacls failed to restrict permissions, may be readable by other users on this machine"
        ),
        Err(e) => tracing::warn!(
            path = %path.display(),
            err = %e,
            "icacls not available, permissions not restricted on Windows"
        ),
    }
}

/// Register `repo_name → db_path` in the global registry.
///
/// Reads the existing registry (or starts fresh if missing), upserts the
/// entry, and writes back atomically. Parent directory is created if needed.
/// Non-fatal: callers should log and continue on error.
pub fn register(repo_name: &str, db_path: &Path) -> anyhow::Result<()> {
    let (reg_path, _lock) = lock_registry()?;

    // UX-018: normalize away the Windows `\\?\` verbatim prefix so the registry
    // key and stored db path are clean, consistent paths (never a mix of a
    // prefixed and a bare entry for the same repo).
    let repo_name = strip_verbatim_prefix(repo_name).into_owned();
    let db_path = PathBuf::from(strip_verbatim_prefix(&db_path.to_string_lossy()).into_owned());

    let mut repos = read_registry_checked(&reg_path)?;
    // #454: a re-`init` must not erase the record that this repo was indexed
    // before, so the upsert below carries the existing row's history over.
    // #1110: a legacy key for the same graph.db is replaced below, so its
    // history counts too. A stored db path may carry the verbatim prefix.
    let same_repo = |k: &str, entry: &RepoEntry| {
        strip_verbatim_prefix(k).as_ref() == repo_name.as_str()
            || strip_verbatim_prefix(&entry.db_path.to_string_lossy()) == db_path.to_string_lossy()
    };
    let identity_marker = checkout_marker(&db_path);
    let hint = identity_marker
        .as_ref()
        .filter(|path| std::fs::metadata(path).is_ok_and(|meta| meta.len() <= 80))
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|value| RepositoryId::parse(value.trim()));
    let existing = repos
        .iter()
        .filter(|(key, entry)| same_repo(key, entry))
        .min_by_key(|(key, entry)| (entry.repository_id.is_none(), *key))
        .map(|(_, entry)| entry.clone());
    let moved = if existing.is_none() {
        hint.as_ref().and_then(|hint| {
            repos
                .iter()
                .find(|(_, entry)| {
                    entry.repository_id() == *hint
                        && entry
                            .db_path
                            .parent()
                            .and_then(Path::parent)
                            .is_some_and(|root| !root.exists())
                })
                .map(|(key, entry)| (key.clone(), entry.clone()))
        })
    } else {
        None
    };
    let repository_id = existing
        .as_ref()
        .or_else(|| moved.as_ref().map(|(_, entry)| entry))
        .map(RepoEntry::repository_id)
        .unwrap_or_else(|| {
            let local = RepositoryId::local(&db_path);
            let occupied =
                |id: &RepositoryId| repos.values().any(|entry| entry.repository_id() == *id);
            if !occupied(&local) {
                return local;
            }
            for sequence in 1u64.. {
                let id = RepositoryId::from_catalog_key(local.as_str(), &sequence.to_string());
                if !occupied(&id) {
                    return id;
                }
            }
            unreachable!("repository identity space exhausted")
        });
    let index_history = repos
        .iter()
        .filter(|(key, entry)| same_repo(key, entry))
        .map(|(_, entry)| entry.index_history)
        .find(|history| *history != IndexHistory::NeverIndexed)
        .or_else(|| moved.as_ref().map(|(_, entry)| entry.index_history))
        .unwrap_or(IndexHistory::NeverIndexed);
    repos.retain(|key, entry| !same_repo(key, entry));
    if let Some((old, _)) = moved {
        repos.remove(&old);
    }
    if let Some(path) = identity_marker.filter(|path| path.parent().is_some_and(Path::is_dir)) {
        write_checkout_marker(&path, &repository_id)?;
    }
    repos.insert(
        repo_name,
        RepoEntry {
            db_path,
            repository_id: Some(repository_id),
            index_history,
        },
    );
    write_registry_atomic(&reg_path, &repos)?;

    // Explicit unlock is not needed; the lock file drops at end of scope.
    Ok(())
}

fn checkout_marker(db: &Path) -> Option<PathBuf> {
    let parent = db.parent()?;
    (db.file_name()?.to_str()? == "graph.db" && parent.file_name()?.to_str()? == ".travsr")
        .then(|| parent.join("repository.id"))
}

fn write_checkout_marker(path: &Path, id: &RepositoryId) -> anyhow::Result<()> {
    use std::io::Write as _;
    let tmp = path.with_extension(format!("id.{}.tmp", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&tmp)?;
    let result = (|| -> anyhow::Result<()> {
        writeln!(file, "{}", id.as_str())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&tmp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Record that an index run completed for `repo_name` (#454), so a later listing
/// can tell an index that was deleted apart from one that was never built.
///
/// No-op when the repo is not registered. Non-fatal: callers should log and
/// continue on error.
pub fn mark_indexed(repo_name: &str) -> anyhow::Result<()> {
    let (reg_path, _lock) = lock_registry()?;
    let key = strip_verbatim_prefix(repo_name).into_owned();
    let mut repos = read_registry_checked(&reg_path)?;
    let Some(entry) = repos.get_mut(&key) else {
        return Ok(());
    };
    entry.index_history = IndexHistory::IndexedAt(now_secs());
    write_registry_atomic(&reg_path, &repos)
}

/// Create `~/.travsr` owner-only, take the exclusive `registry.lock`, and return
/// the registry path together with the held lock.
///
/// M1: serializes concurrent registry writes. The atomic rename protects against
/// crash-corruption but not against concurrent read-modify-write by two
/// processes, so every writer goes through here.
fn lock_registry() -> anyhow::Result<(PathBuf, std::fs::File)> {
    let reg_path = registry_path();
    let travsr_home = reg_path
        .parent()
        .context("registry path has no parent directory")?;
    std::fs::create_dir_all(travsr_home).context("creating ~/.travsr directory")?;

    // SEC: ~/.travsr/ and registry.json contain repo paths — restrict to owner only.
    // A silent failure here would leave the directory world-readable, so warn loudly.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) =
            std::fs::set_permissions(travsr_home, std::fs::Permissions::from_mode(0o700))
        {
            tracing::warn!(
                path = %travsr_home.display(),
                err = %e,
                "failed to restrict ~/.travsr/ permissions to 0700, directory may be world-readable"
            );
        }
    }
    // SEC (#507): Windows equivalent of the 0o700 restriction above.
    #[cfg(windows)]
    restrict_to_owner_windows(travsr_home);

    let lock_path = travsr_home.join("registry.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open(&lock_path)
        .context("opening registry.lock")?;
    fs2::FileExt::lock_exclusive(&lock_file).context("acquiring registry.lock")?;
    Ok((reg_path, lock_file))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Return all entries from the global registry.
///
/// Returns an empty map if the file does not exist (not an error).
pub fn all_repos() -> anyhow::Result<HashMap<String, PathBuf>> {
    Ok(all_entries()?
        .into_iter()
        .map(|(name, entry)| (name, entry.db_path))
        .collect())
}

/// Load the authoritative local repository catalog.
pub fn catalog() -> anyhow::Result<RepositoryCatalog> {
    Ok(RepositoryCatalog::from_entries(
        all_entries()?.into_iter().map(|(name, entry)| {
            let id = entry.repository_id();
            (name, entry.db_path, id)
        }),
    ))
}

/// Return all entries with their index history, which is what a repo listing
/// needs to report an [`IndexStatus`] rather than a bare "the db file is there"
/// boolean.
pub fn all_entries() -> anyhow::Result<HashMap<String, RepoEntry>> {
    read_registry_checked(&registry_path())
}

/// Remove a single repo entry by name.
///
/// Returns `Ok(true)` if the entry existed and was removed, `Ok(false)` if it
/// was absent or the registry file does not exist. Non-fatal.
pub fn unregister(repo_name: &str) -> anyhow::Result<bool> {
    let (reg_path, _lock) = lock_registry()?;
    let mut repos = read_registry_checked(&reg_path)?;
    if repos.remove(repo_name).is_none() {
        return Ok(false);
    }
    write_registry_atomic(&reg_path, &repos)?;
    Ok(true)
}

/// Remove a repo entry by full registry key **or** its display basename (UX-018).
///
/// Because `repos` now shows the basename as the Name (not the full path), a user
/// or the VS Code webview removes by whatever the list showed them. Resolution is
/// tried most-specific first, so an exact path can always target one entry: the
/// exact registry key, then the verbatim-stripped key (the cleaned path the list
/// displays), then the display basename — the last only when it matches exactly
/// one entry. A basename that collides across several repos returns
/// [`UnregisterResult::Ambiguous`] with their full paths so the caller can re-run
/// with a path. Non-fatal.
pub fn unregister_resolving(name: &str) -> anyhow::Result<UnregisterResult> {
    let (reg_path, _lock) = lock_registry()?;
    let mut repos = read_registry_checked(&reg_path)?;
    // 1. Exact key.
    if repos.remove(name).is_some() {
        write_registry_atomic(&reg_path, &repos)?;
        return Ok(UnregisterResult::Removed(name.to_string()));
    }

    // 2. Cleaned (verbatim-stripped) key — what the list actually printed.
    let target = strip_verbatim_prefix(name).into_owned();
    let clean_matches: Vec<String> = repos
        .keys()
        .filter(|k| strip_verbatim_prefix(k).as_ref() == target.as_str())
        .cloned()
        .collect();
    if clean_matches.len() == 1 {
        repos.remove(&clean_matches[0]);
        write_registry_atomic(&reg_path, &repos)?;
        return Ok(UnregisterResult::Removed(clean_matches[0].clone()));
    }

    // 3. A trailing part of the path, such as the name `repos_list` prints — unambiguous only.
    // A full path that missed steps 1 and 2 is not registered: it never falls
    // through to a different checkout that ends the same way.
    let Some(wanted) = tail_parts(name) else {
        return Ok(UnregisterResult::NotFound);
    };
    let base_matches: Vec<String> = repos
        .keys()
        .filter(|k| path_parts(k).ends_with(&wanted))
        .cloned()
        .collect();
    match base_matches.len() {
        0 => Ok(UnregisterResult::NotFound),
        1 => {
            repos.remove(&base_matches[0]);
            write_registry_atomic(&reg_path, &repos)?;
            Ok(UnregisterResult::Removed(base_matches[0].clone()))
        }
        _ => Ok(UnregisterResult::Ambiguous(
            base_matches
                .iter()
                .map(|k| strip_verbatim_prefix(k).into_owned())
                .collect(),
        )),
    }
}

/// Prune stale entries — those whose `graph.db` no longer exists on disk.
///
/// This is the cleanup for registry pollution: `travsr init` runs in throwaway
/// directories (e.g. tests in `/tmp`) leave entries behind that never get
/// removed when the directory is deleted. Returns the names removed (sorted);
/// empty when the registry is absent or already clean. Only rewrites the file
/// when something was actually pruned.
///
/// O(n) over registry entries, one `stat` per entry.
pub fn prune() -> anyhow::Result<Vec<String>> {
    let (reg_path, _lock) = lock_registry()?;
    let repos = read_registry_checked(&reg_path)?;
    let mut removed: Vec<String> = Vec::new();
    let mut kept: HashMap<String, RepoEntry> = HashMap::new();
    for (name, entry) in repos {
        if entry.db_path.exists() {
            kept.insert(name, entry);
        } else {
            removed.push(name);
        }
    }

    if !removed.is_empty() {
        write_registry_atomic(&reg_path, &kept)?;
        removed.sort();
    }
    Ok(removed)
}

fn read_registry_checked(path: &Path) -> anyhow::Result<HashMap<String, RepoEntry>> {
    let raw = match std::fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
    };
    let value: serde_json::Value =
        serde_json::from_str(&raw).with_context(|| format!("parsing {}", path.display()))?;
    let repos = value
        .get("repos")
        .and_then(serde_json::Value::as_object)
        .context("invalid repository registry")?;
    Ok(repos
        .iter()
        .filter_map(|(name, value)| {
            let entry = parse_entry(value);
            if entry.is_none() {
                tracing::warn!(%name, "skipping invalid registry entry");
            }
            Some((name.clone(), entry?))
        })
        .collect())
}

#[cfg(test)]
fn read_registry(path: &Path) -> Option<HashMap<String, RepoEntry>> {
    let raw = std::fs::read_to_string(path).ok()?;
    let map: serde_json::Value = serde_json::from_str(&raw).ok()?;
    let repos = map.get("repos")?.as_object()?;
    Some(
        repos
            .iter()
            .filter_map(|(k, v)| parse_entry(v).map(|entry| (k.clone(), entry)))
            .collect(),
    )
}

/// A row is either the pre-#454 bare db-path string or `{ db_path, indexed_at? }`.
/// The shape is the only record of whether the writer tracked index completions,
/// so [`entry_to_json`] preserves it rather than upgrading rows in place.
fn parse_entry(value: &serde_json::Value) -> Option<RepoEntry> {
    if let Some(db_path) = value.as_str() {
        return Some(RepoEntry {
            db_path: PathBuf::from(db_path),
            repository_id: None,
            index_history: IndexHistory::Untracked,
        });
    }
    let row = value.as_object()?;
    Some(RepoEntry {
        db_path: PathBuf::from(row.get("db_path")?.as_str()?),
        repository_id: match row.get("repository_id") {
            Some(value) => Some(RepositoryId::parse(value.as_str()?)?),
            None => None,
        },
        index_history: match row.get("indexed_at").and_then(serde_json::Value::as_u64) {
            Some(secs) => IndexHistory::IndexedAt(secs),
            None if row.get("index_history").and_then(serde_json::Value::as_str)
                == Some("untracked") =>
            {
                IndexHistory::Untracked
            }
            None => IndexHistory::NeverIndexed,
        },
    })
}

fn entry_to_json(entry: &RepoEntry) -> serde_json::Value {
    let path = entry.db_path.to_string_lossy();
    if entry.index_history == IndexHistory::Untracked && entry.repository_id.is_none() {
        return serde_json::json!(path);
    }
    let mut row = serde_json::json!({"db_path": path});
    if let Some(id) = &entry.repository_id {
        row["repository_id"] = serde_json::json!(id.as_str());
    }
    if let IndexHistory::IndexedAt(secs) = entry.index_history {
        row["indexed_at"] = serde_json::json!(secs);
    }
    if entry.index_history == IndexHistory::Untracked {
        row["index_history"] = serde_json::json!("untracked");
    }
    row
}

fn write_registry_atomic(path: &Path, repos: &HashMap<String, RepoEntry>) -> anyhow::Result<()> {
    let json_repos: serde_json::Map<String, serde_json::Value> = repos
        .iter()
        .map(|(k, entry)| (k.clone(), entry_to_json(entry)))
        .collect();
    let serialized = serde_json::to_string_pretty(&serde_json::json!({ "repos": json_repos }))
        .context("serializing registry")?;

    let tmp_path = path.with_extension("json.tmp");

    // SEC-2: create the temp file with 0o600 from birth to avoid a TOCTOU window
    // where another local process could open(2) the world-readable umask version
    // between fs::write and the post-rename chmod. On Unix we open via
    // OpenOptions with .mode(0o600); on other platforms we fall back to fs::write.
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp_path)
            .context("opening registry tmp file with 0600")?;
        f.write_all(serialized.as_bytes())
            .context("writing registry tmp file")?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp_path, &serialized).context("writing registry tmp file")?;

    std::fs::rename(&tmp_path, path).context("renaming registry into place")?;

    // Belt-and-suspenders for non-Unix and exotic filesystems that may not
    // preserve permissions across rename. A warn here is fatal-shaped — the
    // file is on disk by now and a failed chmod leaves it readable.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
            tracing::warn!(
                path = %path.display(),
                err = %e,
                "failed to restrict registry.json permissions to 0600, file may be world-readable"
            );
        }
    }
    // SEC (#507): Windows equivalent of the 0o600 restriction above — the
    // registry lists every indexed repo path, same sensitivity as graph.db.
    #[cfg(windows)]
    restrict_to_owner_windows(path);
    Ok(())
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Rust tests run in parallel; HOME is process-global. Serialize all
    // registry tests through this lock so HOME mutations don't race.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn tail_parts_tells_a_drive_from_a_colon_in_a_folder_name() {
        assert_eq!(tail_parts("a:b"), Some(vec!["a:b"]));
        assert_eq!(tail_parts("C:"), None);
        assert_eq!(tail_parts("C:\\src\\core"), None);
        assert_eq!(tail_parts("c:/src/core"), None);
        assert_eq!(tail_parts("teamA/core"), Some(vec!["teamA", "core"]));
    }

    fn with_temp_home(f: impl FnOnce(&Path)) {
        let _guard = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        std::env::set_var("HOME", tmp.path());
        f(tmp.path());
        std::env::remove_var("HOME");
    }

    #[test]
    fn a_malformed_entry_does_not_hide_the_others() {
        with_temp_home(|home| {
            let good = home.join("good");
            let db = good.join(".travsr/graph.db");
            touch_db(&db);
            register(good.to_str().unwrap(), &db).unwrap();
            let path = registry_path();
            let mut raw: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            raw["repos"]["/bad"] =
                serde_json::json!({"db_path": "/bad/.travsr/graph.db", "repository_id": "short"});
            std::fs::write(&path, raw.to_string()).unwrap();
            assert_eq!(all_repos().unwrap().len(), 1);
            let other = home.join("other");
            let other_db = other.join(".travsr/graph.db");
            touch_db(&other_db);
            register(other.to_str().unwrap(), &other_db).unwrap();
            assert_eq!(all_repos().unwrap().len(), 2);
            assert!(prune().is_ok());
            std::fs::write(&path, "{not json").unwrap();
            assert!(all_entries().is_err());
        });
    }

    #[test]
    fn repository_identity_survives_relocation_and_distinguishes_a_copy() {
        use crate::federation::CatalogView;
        with_temp_home(|home| {
            let original = home.join("original");
            let db = original.join(".travsr/graph.db");
            touch_db(&db);
            register(original.to_str().unwrap(), &db).unwrap();
            let id = catalog()
                .unwrap()
                .repository_id(original.to_str().unwrap())
                .unwrap();
            let moved = home.join("moved");
            std::fs::rename(&original, &moved).unwrap();
            let moved_db = moved.join(".travsr/graph.db");
            register(moved.to_str().unwrap(), &moved_db).unwrap();
            let entries = catalog().unwrap();
            assert_eq!(
                entries.repository_id(moved.to_str().unwrap()),
                Some(id.clone())
            );
            assert!(!entries.paths().contains_key(original.to_str().unwrap()));
            let copy = home.join("copy");
            let copy_db = copy.join(".travsr/graph.db");
            touch_db(&copy_db);
            std::fs::copy(
                moved.join(".travsr/repository.id"),
                copy.join(".travsr/repository.id"),
            )
            .unwrap();
            register(copy.to_str().unwrap(), &copy_db).unwrap();
            assert_ne!(
                catalog().unwrap().repository_id(copy.to_str().unwrap()),
                Some(id.clone())
            );
            touch_db(&db);
            register(original.to_str().unwrap(), &db).unwrap();
            assert_ne!(
                catalog().unwrap().repository_id(original.to_str().unwrap()),
                Some(id)
            );
        });
    }

    #[test]
    fn strip_verbatim_prefix_handles_all_forms() {
        // Plain drive-letter verbatim path → prefix removed.
        assert_eq!(
            strip_verbatim_prefix(r"\\?\D:\com.travsr\travsr"),
            r"D:\com.travsr\travsr"
        );
        // Verbatim UNC → rewritten to the normal `\\server\share` form.
        assert_eq!(
            strip_verbatim_prefix(r"\\?\UNC\server\share\proj"),
            r"\\server\share\proj"
        );
        // No prefix (including POSIX paths) → returned untouched.
        assert_eq!(
            strip_verbatim_prefix(r"D:\already\clean"),
            r"D:\already\clean"
        );
        assert_eq!(strip_verbatim_prefix("/home/user/proj"), "/home/user/proj");
    }

    #[test]
    fn register_creates_registry_on_first_call() {
        with_temp_home(|home| {
            let db = home.join("proj/.travsr/graph.db");
            register("my-repo", &db).unwrap();
            assert_eq!(all_repos().unwrap().get("my-repo"), Some(&db));
        });
    }

    #[test]
    fn register_upserts_existing_entry() {
        with_temp_home(|home| {
            let db1 = home.join("old/graph.db");
            let db2 = home.join("new/graph.db");
            register("repo", &db1).unwrap();
            register("repo", &db2).unwrap();
            assert_eq!(all_repos().unwrap().get("repo"), Some(&db2));
        });
    }

    #[test]
    fn register_preserves_other_entries() {
        with_temp_home(|home| {
            register("alpha", &home.join("a/graph.db")).unwrap();
            register("beta", &home.join("b/graph.db")).unwrap();
            assert_eq!(all_repos().unwrap().len(), 2);
        });
    }

    #[test]
    fn all_repos_returns_empty_when_no_registry() {
        with_temp_home(|_| {
            assert!(all_repos().unwrap().is_empty());
        });
    }

    #[test]
    fn unregister_removes_existing_and_reports_absent() {
        with_temp_home(|home| {
            register("alpha", &home.join("a/graph.db")).unwrap();
            register("beta", &home.join("b/graph.db")).unwrap();
            assert!(unregister("alpha").unwrap(), "existing entry → true");
            assert!(!unregister("alpha").unwrap(), "already gone → false");
            assert!(!unregister("never").unwrap(), "never present → false");
            let repos = all_repos().unwrap();
            assert_eq!(repos.len(), 1);
            assert!(repos.contains_key("beta"), "other entries preserved");
        });
    }

    #[test]
    fn unregister_returns_false_when_no_registry() {
        with_temp_home(|_| {
            assert!(!unregister("anything").unwrap());
        });
    }

    #[test]
    fn prune_drops_stale_keeps_live() {
        with_temp_home(|home| {
            // "live" gets a real graph.db on disk; "stale" points at a deleted dir.
            let live_db = home.join("live/.travsr/graph.db");
            std::fs::create_dir_all(live_db.parent().unwrap()).unwrap();
            std::fs::write(&live_db, b"x").unwrap();
            register("live", &live_db).unwrap();
            register("stale", &home.join("gone/.travsr/graph.db")).unwrap();

            let removed = prune().unwrap();
            assert_eq!(removed, vec!["stale".to_string()]);
            let repos = all_repos().unwrap();
            assert_eq!(repos.len(), 1);
            assert!(repos.contains_key("live"));
        });
    }

    #[test]
    fn prune_empty_when_no_registry_or_all_live() {
        with_temp_home(|home| {
            assert!(prune().unwrap().is_empty(), "no registry → empty");
            let live_db = home.join("live/.travsr/graph.db");
            std::fs::create_dir_all(live_db.parent().unwrap()).unwrap();
            std::fs::write(&live_db, b"x").unwrap();
            register("live", &live_db).unwrap();
            assert!(prune().unwrap().is_empty(), "all live → nothing removed");
            assert_eq!(all_repos().unwrap().len(), 1);
        });
    }

    #[test]
    fn display_name_is_the_basename_prefix_stripped() {
        // UX-018: the Name column derives from the repo-root basename with the
        // Windows verbatim prefix removed — the exact case #705 screenshotted.
        assert_eq!(display_name(r"\\?\D:\com.travsr\travsr"), "travsr");
        assert_eq!(display_name(r"C:\Users\me\demoProj"), "demoProj");
        assert_eq!(display_name("/home/user/proj"), "proj");
        // No final component (a bare root) → cleaned full path, never empty.
        assert!(!display_name(r"\\?\D:\").is_empty());
    }

    #[test]
    fn register_migrates_a_pre_existing_verbatim_prefixed_key() {
        // UX-018: an entry stored by an older build under its `\\?\` key must
        // collapse to the single clean key on the next registration, not sit
        // beside a duplicate.
        with_temp_home(|home| {
            let db = home.join("proj/.travsr/graph.db");
            // Simulate the legacy prefixed key already on disk.
            register(r"\\?\D:\proj", &db).unwrap();
            // A fresh registration under the normalized key.
            register(r"D:\proj", &db).unwrap();
            let repos = all_repos().unwrap();
            assert_eq!(repos.len(), 1, "prefixed + clean must collapse to one");
            assert!(repos.contains_key(r"D:\proj"));
            assert!(!repos.contains_key(r"\\?\D:\proj"));
        });
    }

    #[test]
    fn register_migrates_a_legacy_bare_name_key_for_the_same_db() {
        // #1110: an older build keyed `axios` by bare name; the path-keyed
        // registration of the same graph.db must replace it, not list it twice.
        with_temp_home(|home| {
            let db = home.join("axios/.travsr/graph.db");
            let other = home.join("demo/axios/.travsr/graph.db");
            register("axios", &db).unwrap();
            register("/elsewhere/demo/axios", &other).unwrap();
            register("/home/u/axios", &db).unwrap();
            let repos = all_repos().unwrap();
            assert_eq!(repos.len(), 2, "got: {repos:?}");
            assert_eq!(repos.get("/home/u/axios"), Some(&db));
            assert_eq!(repos.get("/elsewhere/demo/axios"), Some(&other));
        });
    }

    #[test]
    fn register_keeps_the_index_history_of_a_replaced_legacy_key() {
        with_temp_home(|home| {
            let db = home.join("axios/.travsr/graph.db");
            register("axios", &db).unwrap();
            mark_indexed("axios").unwrap();
            register("/home/u/axios", &db).unwrap();
            let reg = read_registry(&registry_path()).unwrap();
            assert!(
                matches!(
                    reg["/home/u/axios"].index_history,
                    IndexHistory::IndexedAt(_)
                ),
                "got: {reg:?}"
            );
        });
    }

    #[test]
    fn unregister_resolving_matches_exact_key_and_basename() {
        with_temp_home(|home| {
            register(r"D:\com.travsr\travsr", &home.join("t/graph.db")).unwrap();
            // Removal by basename (what the list now shows) resolves to the key.
            assert_eq!(
                unregister_resolving("travsr").unwrap(),
                UnregisterResult::Removed(r"D:\com.travsr\travsr".to_string())
            );
            assert!(all_repos().unwrap().is_empty());

            // Removal by full key still works.
            register(r"D:\com.travsr\travsr", &home.join("t/graph.db")).unwrap();
            assert_eq!(
                unregister_resolving(r"D:\com.travsr\travsr").unwrap(),
                UnregisterResult::Removed(r"D:\com.travsr\travsr".to_string())
            );

            // Unknown name → NotFound (no registry mutation).
            assert_eq!(
                unregister_resolving("nope").unwrap(),
                UnregisterResult::NotFound
            );
        });
    }

    #[test]
    fn unregister_resolving_reports_ambiguous_basename() {
        with_temp_home(|home| {
            // Two different repos share the basename `travsr`.
            register(r"D:\a\travsr", &home.join("a/graph.db")).unwrap();
            register(r"D:\b\travsr", &home.join("b/graph.db")).unwrap();
            match unregister_resolving("travsr").unwrap() {
                UnregisterResult::Ambiguous(paths) => {
                    assert_eq!(paths.len(), 2, "both colliding paths reported");
                }
                other => panic!("expected Ambiguous, got {other:?}"),
            }
            // Nothing removed on an ambiguous match.
            assert_eq!(all_repos().unwrap().len(), 2);
            assert_eq!(
                unregister_resolving("b/travsr").unwrap(),
                UnregisterResult::Removed(r"D:\b\travsr".to_string())
            );
            assert_eq!(
                all_repos().unwrap().into_keys().collect::<Vec<_>>(),
                vec![r"D:\a\travsr".to_string()]
            );
        });
    }

    /// A relative name removes the one repo whose path ends with it, but a full
    /// path that is not registered removes nothing, even when a registered path
    /// ends with the same components.
    #[test]
    fn unregister_resolving_matches_tails_of_relative_names_only() {
        with_temp_home(|home| {
            register("/mnt/backup/a/core", &home.join("a/graph.db")).unwrap();
            assert_eq!(
                unregister_resolving("/a/core").unwrap(),
                UnregisterResult::NotFound
            );
            assert_eq!(
                unregister_resolving(r"C:\a\core").unwrap(),
                UnregisterResult::NotFound
            );
            assert_eq!(all_repos().unwrap().len(), 1);
            assert_eq!(
                unregister_resolving("a/core").unwrap(),
                UnregisterResult::Removed("/mnt/backup/a/core".to_string())
            );
            assert!(all_repos().unwrap().is_empty());
        });
    }

    /// Write a registry in the pre-#454 shape: values are bare db-path strings.
    fn write_legacy_registry(pairs: &[(&str, &Path)]) {
        let reg = registry_path();
        std::fs::create_dir_all(reg.parent().unwrap()).unwrap();
        let repos: serde_json::Map<String, serde_json::Value> = pairs
            .iter()
            .map(|(k, p)| {
                (
                    (*k).to_string(),
                    serde_json::Value::String(p.to_string_lossy().into_owned()),
                )
            })
            .collect();
        std::fs::write(
            &reg,
            serde_json::to_string_pretty(&serde_json::json!({ "repos": repos })).unwrap(),
        )
        .unwrap();
    }

    fn touch_db(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }

    #[test]
    fn index_status_separates_never_indexed_present_and_deleted() {
        with_temp_home(|home| {
            let present = home.join("present/.travsr/graph.db");
            touch_db(&present);
            register("present", &present).unwrap();
            mark_indexed("present").unwrap();

            let never = home.join("never/.travsr/graph.db");
            register("never", &never).unwrap();

            let deleted = home.join("deleted/.travsr/graph.db");
            touch_db(&deleted);
            register("deleted", &deleted).unwrap();
            mark_indexed("deleted").unwrap();
            std::fs::remove_file(&deleted).unwrap();

            let entries = all_entries().unwrap();
            assert_eq!(
                entries["present"].index_status(),
                IndexStatus::Indexed,
                "db on disk means the index is there"
            );
            assert_eq!(
                entries["never"].index_status(),
                IndexStatus::NotIndexed,
                "registered but no index ever completed"
            );
            assert_eq!(
                entries["deleted"].index_status(),
                IndexStatus::IndexMissing,
                "index completed, then the db was removed"
            );
        });
    }

    #[test]
    fn legacy_row_reports_unknown_only_when_its_db_is_gone() {
        with_temp_home(|home| {
            let present = home.join("present/.travsr/graph.db");
            touch_db(&present);
            write_legacy_registry(&[
                ("present", &present),
                ("gone", &home.join("gone/.travsr/graph.db")),
            ]);

            let entries = all_entries().unwrap();
            assert_eq!(entries["present"].index_status(), IndexStatus::Indexed);
            assert_eq!(
                entries["gone"].index_status(),
                IndexStatus::Unknown,
                "a row predating index tracking must not claim 'never indexed'"
            );
        });
    }

    #[test]
    fn register_preserves_a_recorded_index_across_reregistration() {
        with_temp_home(|home| {
            let db = home.join("proj/.travsr/graph.db");
            register("proj", &db).unwrap();
            mark_indexed("proj").unwrap();
            register("proj", &db).unwrap();

            assert_eq!(
                all_entries().unwrap()["proj"].index_status(),
                IndexStatus::IndexMissing,
                "re-init must not erase the record that this repo was indexed"
            );
        });
    }

    #[test]
    fn rewrites_do_not_invent_index_history_for_legacy_rows() {
        with_temp_home(|home| {
            let live = home.join("live/.travsr/graph.db");
            touch_db(&live);
            write_legacy_registry(&[
                ("live", &live),
                ("stale", &home.join("stale/.travsr/graph.db")),
            ]);
            prune().unwrap();

            let raw = std::fs::read_to_string(registry_path()).unwrap();
            let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
            assert!(
                parsed["repos"]["live"].is_string(),
                "a pruning rewrite must leave an untracked row untracked, got: {raw}"
            );
        });
    }

    #[test]
    fn mark_indexed_is_a_no_op_for_an_unregistered_repo() {
        with_temp_home(|_| {
            mark_indexed("never-registered").unwrap();
            assert!(all_entries().unwrap().is_empty());
        });
    }
}
