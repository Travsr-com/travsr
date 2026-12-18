//! RFC-031 D4: `travsr init` at a folder of git repos, a "workspace".
//!
//! Each member is initialized exactly as `travsr init` inside it would be (its
//! own graph, corpus, hooks and registry entry), so a member's node ids are the
//! same whether it is opened alone or through the workspace. The folder gets a
//! manifest listing the members and one MCP server for all of them
//! (`travsr mcp --workspace`). No graph is merged.

use std::io::IsTerminal as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Context as _;

/// How far below the folder discovery looks (RFC-031 Q1's proposed default).
/// Stopping at each `.git` bounds the walk only where there are repos.
const MAX_DEPTH: usize = 3;

#[derive(Debug, Default, PartialEq)]
pub struct Discovery {
    /// Repo roots to initialize.
    pub members: Vec<PathBuf>,
    /// Linked worktrees: listed, never members, since each would index code
    /// another checkout already indexes and duplicate every fan-out result.
    pub worktrees: Vec<PathBuf>,
    /// Source files outside every member, which v1 does not index.
    pub loose_files: usize,
}

/// Walk down from `root`, honoring `.travsrignore` and the hard skip list, and
/// stop at each directory holding a `.git` (directory or gitlink file).
pub fn discover(root: &Path) -> Discovery {
    let found = Arc::new(Mutex::new(Discovery::default()));
    let sink = Arc::clone(&found);
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(false)
        .parents(false)
        .follow_links(false)
        .add_custom_ignore_filename(".travsrignore")
        .max_depth(Some(MAX_DEPTH))
        .filter_entry(move |e| {
            if e.depth() == 0 || !e.file_type().is_some_and(|t| t.is_dir()) {
                return true;
            }
            if travsr_daemon::watcher::SKIP_DIRS
                .iter()
                .any(|s| e.file_name() == *s)
            {
                return false;
            }
            let git = e.path().join(".git");
            if !git.exists() {
                return true;
            }
            let mut d = sink.lock().unwrap_or_else(|p| p.into_inner());
            if is_linked_worktree(&git) {
                d.worktrees.push(e.path().to_path_buf());
            } else {
                d.members.push(e.path().to_path_buf());
            }
            false
        })
        .build();
    let loose = walker
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|x| x.to_str())
                .and_then(travsr_core::Language::from_extension)
                .is_some()
        })
        .count();
    let mut d = std::mem::take(&mut *found.lock().unwrap_or_else(|p| p.into_inner()));
    d.members.sort();
    d.worktrees.sort();
    d.loose_files = loose;
    d
}

/// A gitlink `.git` file that points into another repo's `worktrees/`.
fn is_linked_worktree(git: &Path) -> bool {
    git.is_file()
        && std::fs::read_to_string(git).is_ok_and(|s| s.replace('\\', "/").contains("/worktrees/"))
}

fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

pub struct Opts {
    pub quiet: bool,
    pub force: bool,
    pub jobs: Option<usize>,
    pub yes: bool,
    pub dry_run: bool,
    pub no_connect: bool,
    pub guard: Option<crate::guard::GuardMode>,
}

/// Initialize `root` as a workspace when it has member repos below it.
/// `Ok(false)` means there are none and nothing was done, so the caller falls
/// through to plain mode (D1).
pub fn init(root: &Path, opts: &Opts) -> anyhow::Result<bool> {
    let d = discover(root);
    if d.members.is_empty() {
        return Ok(false);
    }
    eprintln!(
        "{} holds {} git repo{}; initializing it as a workspace of:",
        root.display(),
        d.members.len(),
        if d.members.len() == 1 { "" } else { "s" }
    );
    for m in &d.members {
        eprintln!("  {}", rel(root, m));
    }
    for w in &d.worktrees {
        eprintln!("  {} (linked worktree, skipped)", rel(root, w));
    }
    if d.loose_files > 0 {
        eprintln!(
            "{} source file{} outside these repos {} not indexed.",
            d.loose_files,
            if d.loose_files == 1 { "" } else { "s" },
            if d.loose_files == 1 { "is" } else { "are" }
        );
    }
    eprintln!(
        "Each repo gets travsr's git hooks and a block in its .gitignore, as `travsr init` \
         inside it would. This folder gets .travsr/workspace.toml and one MCP server for all \
         of them."
    );
    if opts.dry_run {
        return Ok(true);
    }
    if !opts.yes && !confirm()? {
        anyhow::bail!("cancelled; nothing was changed");
    }

    let exe = std::env::current_exe().context("finding current exe path")?;
    let mut failed = Vec::new();
    for m in &d.members {
        let name = rel(root, m);
        eprintln!("\n{name}:");
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("init").arg("--no-connect").current_dir(m);
        if opts.quiet {
            cmd.arg("--quiet");
        }
        if opts.force {
            cmd.arg("--force");
        }
        if let Some(n) = opts.jobs {
            cmd.arg("--jobs").arg(n.to_string());
        }
        if !cmd.status().is_ok_and(|s| s.success()) {
            failed.push(name);
        }
    }

    let members: Vec<String> = d.members.iter().map(|m| rel(root, m)).collect();
    travsr_store::workspace::write_manifest(root, &members)?;
    crate::init::maybe_connect(
        root,
        opts.no_connect,
        opts.guard,
        crate::connect::Report::Silent,
    );
    if !failed.is_empty() {
        anyhow::bail!(
            "{} of {} repos failed to initialize: {}",
            failed.len(),
            members.len(),
            failed.join(", ")
        );
    }
    eprintln!(
        "\nWorkspace ready: {} repos. `travsr status` here reports each one.",
        members.len()
    );
    Ok(true)
}

fn confirm() -> anyhow::Result<bool> {
    if !std::io::stdin().is_terminal() {
        anyhow::bail!("pass --yes to continue without a prompt, or --dry-run to only list them");
    }
    eprint!("Continue? [y/N] ");
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .context("reading the answer")?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

/// `travsr status` at a workspace root: each member's own status.
pub fn status(root: &Path, verbose: bool) -> anyhow::Result<()> {
    let members = travsr_store::workspace::read_members(root)?;
    let exe = std::env::current_exe().context("finding current exe path")?;
    println!("workspace: {} ({} repos)", root.display(), members.len());
    for m in &members {
        println!("\n{}:", rel(root, m));
        if !m.is_dir() {
            println!("missing; run `travsr init` here to drop it");
            continue;
        }
        let mut cmd = std::process::Command::new(&exe);
        cmd.arg("status").current_dir(m);
        if verbose {
            cmd.arg("--verbose");
        }
        // Each member prints its own report; one failing is reported in place.
        let _ = cmd.status();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_stops_at_repos_and_skips_linked_worktrees() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        for d in [
            "alpha/.git",
            "group/beta/.git",
            "alpha/nested/.git",
            "node_modules/x/.git",
        ] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::create_dir_all(root.join("wt")).unwrap();
        std::fs::write(
            root.join("wt/.git"),
            "gitdir: /src/alpha/.git/worktrees/wt\n",
        )
        .unwrap();
        std::fs::write(root.join("loose.ts"), "export const x = 1;").unwrap();

        let d = discover(root);
        assert_eq!(d.members, vec![root.join("alpha"), root.join("group/beta")]);
        assert_eq!(d.worktrees, vec![root.join("wt")]);
        assert_eq!(d.loose_files, 1);
    }

    #[test]
    fn discover_finds_nothing_in_a_plain_folder() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.ts"), "export const a = 1;").unwrap();
        assert!(discover(tmp.path()).members.is_empty());
    }
}
