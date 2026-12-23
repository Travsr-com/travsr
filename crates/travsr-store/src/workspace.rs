//! RFC-031 D4: the workspace manifest, `<folder>/.travsr/workspace.toml`.
//!
//! A workspace is a folder of git repos initialized together. Each member keeps
//! its own `.travsr/graph.db` and registry entry; the manifest only lists the
//! members by path relative to the folder, and holds no graph.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context as _;

/// Where the manifest lives, relative to the workspace folder.
pub const MANIFEST: &str = ".travsr/workspace.toml";

#[derive(Default)]
struct Membership {
    discovered: Vec<String>,
    explicit: Vec<String>,
    excluded: Vec<String>,
    managed: bool,
    member_ids: BTreeMap<String, String>,
}

fn read_manifest(root: &Path) -> anyhow::Result<Membership> {
    let path = root.join(MANIFEST);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let strings = |key: &str| -> anyhow::Result<Vec<String>> {
        match value.get(key) {
            None if key != "members" => Ok(Vec::new()),
            Some(toml::Value::Array(items)) => items
                .iter()
                .map(|item| {
                    item.as_str()
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .with_context(|| format!("invalid {key} entry in {}", path.display()))
                })
                .collect(),
            _ => anyhow::bail!("invalid {key} array in {}", path.display()),
        }
    };
    let member_ids = match value.get("member_ids") {
        None => BTreeMap::new(),
        Some(toml::Value::Table(entries)) => entries
            .iter()
            .map(|(path, id)| {
                let id = id
                    .as_str()
                    .and_then(crate::federation::RepositoryId::parse)
                    .context("invalid workspace repository identity")?;
                Ok((path.clone(), id.as_str().to_owned()))
            })
            .collect::<anyhow::Result<_>>()?,
        _ => anyhow::bail!("invalid workspace member_ids table"),
    };
    Ok(Membership {
        member_ids,
        discovered: strings("members")?,
        explicit: strings("explicit_members")?,
        excluded: strings("excluded_members")?,
        managed: value
            .get("managed")
            .and_then(toml::Value::as_bool)
            .unwrap_or(false),
    })
}

fn normalize(root: &Path, member: &str) -> PathBuf {
    let path = root.join(member);
    path.canonicalize().unwrap_or(path)
}

/// How the manifest records `member` (canonical): relative to `root` when it
/// is under it, as `members` is, so the entry survives the folder moving.
fn manifest_entry(root: &Path, member: &Path) -> anyhow::Result<String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let text = |path: &Path| {
        path.to_str()
            .map(str::to_owned)
            .context("repository path is not UTF-8")
    };
    // Only a relative entry takes `/`: a Windows verbatim path (`\\?\C:\...`)
    // with forward slashes is no longer verbatim.
    Ok(match member.strip_prefix(&root) {
        Ok(rel) if !rel.as_os_str().is_empty() => text(rel)?.replace('\\', "/"),
        _ => text(member)?,
    })
}

fn member_locations(membership: &Membership) -> anyhow::Result<BTreeMap<String, PathBuf>> {
    if membership.member_ids.is_empty() {
        return Ok(BTreeMap::new());
    }
    Ok(crate::registry::all_entries()?
        .into_values()
        .filter_map(|entry| {
            let identity = entry.repository_id().as_str().to_owned();
            let root = entry.db_path.parent()?.parent()?.to_path_buf();
            Some((identity, root))
        })
        .collect())
}

fn member_location(
    root: &Path,
    membership: &Membership,
    locations: &BTreeMap<String, PathBuf>,
    member: &str,
) -> PathBuf {
    membership
        .member_ids
        .get(member)
        .and_then(|id| locations.get(id))
        // A registered folder that is gone, as after the workspace moved,
        // falls back to the manifest entry.
        .and_then(|path| path.canonicalize().ok())
        .unwrap_or_else(|| normalize(root, member))
}

/// Read all members, including explicit repositories outside the workspace.
pub fn read_members(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let membership = read_manifest(root)?;
    let locations = member_locations(&membership)?;
    let excluded: std::collections::HashSet<_> = membership
        .excluded
        .iter()
        .map(|m| normalize(root, m))
        .collect();
    let mut seen = std::collections::HashSet::new();
    Ok(membership
        .discovered
        .iter()
        .chain(&membership.explicit)
        .map(|m| member_location(root, &membership, &locations, m))
        .filter(|path| !excluded.contains(path) && seen.insert(path.clone()))
        .collect())
}

/// Return explicitly configured members, including legacy absolute entries.
pub fn explicit_members(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if !root.join(MANIFEST).exists() {
        return Ok(Vec::new());
    }
    let membership = read_manifest(root)?;
    let locations = member_locations(&membership)?;
    Ok(membership
        .explicit
        .iter()
        .chain(
            membership
                .discovered
                .iter()
                .filter(|m| Path::new(m).is_absolute()),
        )
        .map(|m| member_location(root, &membership, &locations, m))
        .collect())
}

/// Whether the workspace was explicitly created as a repository collection.
pub fn is_managed(root: &Path) -> anyhow::Result<bool> {
    if !root.join(MANIFEST).exists() {
        return Ok(false);
    }
    Ok(read_manifest(root)?.managed)
}

/// Return repository paths intentionally removed from discovery.
pub fn excluded_members(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    if !root.join(MANIFEST).exists() {
        return Ok(Vec::new());
    }
    Ok(read_manifest(root)?
        .excluded
        .iter()
        .map(|m| normalize(root, m))
        .collect())
}

/// Create an explicit empty workspace collection.
pub fn create(root: &Path) -> anyhow::Result<()> {
    update_manifest(root, |membership| {
        anyhow::ensure!(!root.join(MANIFEST).exists(), "workspace already exists");
        membership.managed = true;
        Ok(())
    })
}

fn update_manifest(
    root: &Path,
    update: impl FnOnce(&mut Membership) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let path = root.join(MANIFEST);
    let directory = path.parent().context("workspace manifest has no parent")?;
    std::fs::create_dir_all(directory)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(directory.join("workspace.lock"))?;
    fs2::FileExt::lock_exclusive(&lock)?;
    let mut membership = if path.exists() {
        read_manifest(root)?
    } else {
        Membership::default()
    };
    update(&mut membership)?;
    let array = |items: Vec<String>| {
        toml::Value::Array(items.into_iter().map(toml::Value::String).collect())
    };
    let value = toml::Value::Table(toml::map::Map::from_iter([
        ("members".to_owned(), array(membership.discovered)),
        ("explicit_members".to_owned(), array(membership.explicit)),
        (
            "member_ids".to_owned(),
            toml::Value::Table(
                membership
                    .member_ids
                    .into_iter()
                    .map(|(path, id)| (path, toml::Value::String(id)))
                    .collect(),
            ),
        ),
        ("excluded_members".to_owned(), array(membership.excluded)),
        (
            "managed".to_owned(),
            toml::Value::Boolean(membership.managed),
        ),
    ]));
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, toml::to_string_pretty(&value)?)?;
    std::fs::rename(&tmp, &path).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

/// Replace discovered members while preserving explicit membership.
pub fn write_manifest(root: &Path, members: &[String]) -> anyhow::Result<()> {
    update_manifest(root, |membership| {
        membership.explicit.extend(
            membership
                .discovered
                .iter()
                .filter(|m| Path::new(m).is_absolute())
                .cloned(),
        );
        membership.explicit.sort();
        membership.explicit.dedup();
        // An explicit member whose folder is gone is dropped, as `init` reports.
        let locations = member_locations(membership)?;
        let gone: Vec<String> = membership
            .explicit
            .iter()
            .filter(|m| !member_location(root, membership, &locations, m).is_dir())
            .cloned()
            .collect();
        membership.explicit.retain(|m| !gone.contains(m));
        for m in &gone {
            membership.member_ids.remove(m);
        }
        membership.discovered = members.to_vec();
        Ok(())
    })
}

/// Add an indexed repository to a workspace.
pub fn add_member(root: &Path, member: &Path) -> anyhow::Result<()> {
    let member = member
        .canonicalize()
        .with_context(|| format!("locating {}", member.display()))?;
    anyhow::ensure!(
        member.join(".travsr/graph.db").is_file(),
        "{} is not indexed; run travsr init there",
        member.display()
    );
    let member = member
        .to_str()
        .context("repository path is not UTF-8")?
        .to_owned();
    let db = Path::new(&member).join(".travsr/graph.db");
    drop(crate::SqliteStore::open_read_only(&db)?);
    if std::env::var("TRAVSR_DISABLE_REGISTRY").as_deref() != Ok("1") {
        crate::registry::register(&member, &db)?;
        crate::registry::mark_indexed(&member)?;
    }
    let id = if std::env::var("TRAVSR_DISABLE_REGISTRY").as_deref() != Ok("1") {
        crate::registry::all_entries()?
            .get(crate::registry::strip_verbatim_prefix(&member).as_ref())
            .map(|entry| entry.repository_id().as_str().to_owned())
    } else {
        None
    };
    let entry = manifest_entry(root, Path::new(&member))?;
    update_manifest(root, |membership| {
        if let Some(id) = id {
            let previous: Vec<_> = membership
                .member_ids
                .iter()
                .filter(|(path, existing)| *existing == &id && *path != &entry)
                .map(|(path, _)| path.clone())
                .collect();
            membership.explicit.retain(|path| !previous.contains(path));
            for path in previous {
                membership.member_ids.remove(&path);
            }
            membership.member_ids.insert(entry.clone(), id);
        }
        membership
            .excluded
            .retain(|m| normalize(root, m) != Path::new(&member));
        if !membership
            .explicit
            .iter()
            .any(|m| normalize(root, m) == Path::new(&member))
        {
            membership.explicit.push(entry);
        }
        Ok(())
    })
}

/// Remove a member from the workspace manifest without changing its index.
pub fn remove_member(root: &Path, member: &Path) -> anyhow::Result<()> {
    // A deleted member cannot be canonicalized; its nearest existing folder
    // can, so both sides compare in the same spelling.
    fn canon(path: &Path) -> PathBuf {
        path.canonicalize().unwrap_or_else(|_| {
            match (
                path.parent().filter(|p| !p.as_os_str().is_empty()),
                path.file_name(),
            ) {
                (Some(parent), Some(name)) => canon(parent).join(name),
                _ => path.to_path_buf(),
            }
        })
    }
    let member = canon(member);
    update_manifest(root, |membership| {
        let locations = member_locations(membership)?;
        let removed: Vec<_> = membership
            .discovered
            .iter()
            .chain(&membership.explicit)
            .filter(|path| canon(&member_location(root, membership, &locations, path)) == member)
            .cloned()
            .collect();
        let before = membership.discovered.len() + membership.explicit.len();
        membership.discovered.retain(|path| !removed.contains(path));
        membership.explicit.retain(|path| !removed.contains(path));
        for path in removed {
            membership.member_ids.remove(&path);
        }
        anyhow::ensure!(
            before != membership.discovered.len() + membership.explicit.len(),
            "repository is not a workspace member"
        );
        let entry = manifest_entry(root, &member)?;
        if !membership.excluded.contains(&entry) {
            membership.excluded.push(entry);
        }
        Ok(())
    })
}

/// Filter a registry to the canonical members of one workspace.
pub fn scoped_repos(
    root: &Path,
    repos: std::collections::HashMap<String, PathBuf>,
) -> anyhow::Result<std::collections::HashMap<String, PathBuf>> {
    let members: std::collections::HashSet<_> = read_members(root)?.into_iter().collect();
    Ok(repos
        .into_iter()
        .filter(|(_, db)| {
            db.parent().and_then(Path::parent).is_some_and(|root| {
                members.contains(&root.canonicalize().unwrap_or_else(|_| root.to_path_buf()))
            })
        })
        .collect())
}

/// Narrow a catalog while preserving repository identities.
pub fn scoped_catalog(
    root: &Path,
    catalog: crate::federation::RepositoryCatalog,
) -> anyhow::Result<crate::federation::RepositoryCatalog> {
    use crate::federation::CatalogView;
    let paths = scoped_repos(root, catalog.paths().clone())?;
    Ok(catalog.restrict(paths))
}

/// The nearest folder at or above `start` holding a workspace manifest.
pub fn find_workspace_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(MANIFEST).is_file())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_workspace_members_survive_refresh_and_removal() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("collection");
        let outside = tmp.path().join("elsewhere");
        std::fs::create_dir_all(&outside).unwrap();
        create(&root).unwrap();
        update_manifest(&root, |manifest| {
            manifest
                .explicit
                .push(outside.to_string_lossy().into_owned());
            Ok(())
        })
        .unwrap();
        write_manifest(&root, &[]).unwrap();
        assert_eq!(
            read_members(&root).unwrap(),
            vec![outside.canonicalize().unwrap()]
        );
        remove_member(&root, &outside).unwrap();
        assert!(read_members(&root).unwrap().is_empty());
        assert!(is_managed(&root).unwrap());
        assert_eq!(
            excluded_members(&root).unwrap(),
            vec![outside.canonicalize().unwrap()]
        );
    }

    /// An explicit member whose folder is gone is dropped on the next refresh.
    #[test]
    fn refresh_drops_explicit_members_whose_folder_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("collection");
        let (kept, gone) = (tmp.path().join("kept"), tmp.path().join("gone"));
        std::fs::create_dir_all(&kept).unwrap();
        create(&root).unwrap();
        update_manifest(&root, |manifest| {
            for m in [&kept, &gone] {
                manifest.explicit.push(m.to_string_lossy().into_owned());
            }
            Ok(())
        })
        .unwrap();
        write_manifest(&root, &[]).unwrap();
        assert_eq!(
            explicit_members(&root).unwrap(),
            vec![kept.canonicalize().unwrap()]
        );
    }

    #[test]
    fn manifest_round_trips_and_is_found_from_below() {
        let tmp = tempfile::tempdir().unwrap();
        let members = vec!["alpha".to_string(), "group/beta \"q\"".to_string()];
        write_manifest(tmp.path(), &members).unwrap();
        assert_eq!(
            read_members(tmp.path()).unwrap(),
            vec![
                tmp.path().join("alpha"),
                tmp.path().join("group/beta \"q\"")
            ]
        );
        let below = tmp.path().join("alpha/src");
        assert_eq!(find_workspace_root(&below).as_deref(), Some(tmp.path()));
    }

    /// A removed repo stays removed after the workspace folder moves.
    #[test]
    fn exclusions_survive_the_workspace_moving() {
        let tmp = tempfile::tempdir().unwrap();
        let (root, moved) = (tmp.path().join("ws"), tmp.path().join("ws_moved"));
        std::fs::create_dir_all(root.join("alpha")).unwrap();
        write_manifest(&root, &["alpha".to_string()]).unwrap();
        remove_member(&root, &root.join("alpha")).unwrap();
        std::fs::rename(&root, &moved).unwrap();
        assert_eq!(
            excluded_members(&moved).unwrap(),
            vec![moved.join("alpha").canonicalize().unwrap()]
        );
    }

    /// An entry outside the root keeps its spelling: a Windows verbatim path
    /// with `/` is no longer verbatim, and on Unix `\` is a name character.
    #[test]
    fn an_outside_entry_keeps_its_spelling() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("ws");
        let outside = tmp.path().join(if cfg!(windows) {
            "elsewhere"
        } else {
            "else\\where"
        });
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let outside = outside.canonicalize().unwrap();
        assert_eq!(
            manifest_entry(&root, &outside).unwrap(),
            outside.to_str().unwrap()
        );
    }

    /// A member registered at a folder that is gone is found by its entry.
    #[test]
    fn a_gone_registered_location_falls_back_to_the_manifest_entry() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("docs")).unwrap();
        let membership = Membership {
            explicit: vec!["docs".to_string()],
            member_ids: BTreeMap::from([("docs".to_string(), "id".to_string())]),
            ..Membership::default()
        };
        let locations = BTreeMap::from([("id".to_string(), tmp.path().join("old/docs"))]);
        assert_eq!(
            member_location(tmp.path(), &membership, &locations, "docs"),
            tmp.path().join("docs").canonicalize().unwrap()
        );
    }
}
