//! RFC-031 D4: the workspace manifest, `<folder>/.travsr/workspace.toml`.
//!
//! A workspace is a folder of git repos initialized together. Each member keeps
//! its own `.travsr/graph.db` and registry entry; the manifest only lists the
//! members by path relative to the folder, and holds no graph.

use std::path::{Path, PathBuf};

use anyhow::Context as _;

/// Where the manifest lives, relative to the workspace folder.
pub const MANIFEST: &str = ".travsr/workspace.toml";

/// The members listed in `root`'s manifest, as absolute paths. A member whose
/// directory is gone is still listed; callers decide what a missing one means.
pub fn read_members(root: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let path = root.join(MANIFEST);
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let value: toml::Value =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(value
        .get("members")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(|m| root.join(m))
        .collect())
}

/// Write `root`'s manifest listing `members` (paths relative to `root`).
pub fn write_manifest(root: &Path, members: &[String]) -> anyhow::Result<()> {
    let path = root.join(MANIFEST);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let list = members
        .iter()
        .map(|m| format!("  {},\n", toml::Value::String(m.clone())))
        .collect::<String>();
    let text = format!(
        "# Written by `travsr init` (RFC-031). Member repos, relative to this folder.\n\
         # Run `travsr init` here again to pick up newly cloned repos.\nmembers = [\n{list}]\n"
    );
    std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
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
}
