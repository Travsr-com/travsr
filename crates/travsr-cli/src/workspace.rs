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
                // Source only: the JSON and Markdown `travsr connect` writes
                // here (`.mcp.json`, `CLAUDE.md`) are not code left unindexed.
                .is_some_and(|l| !l.is_phase_a_only())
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
    pub allow_unsandboxed_lsif: bool,
    pub json: bool,
    pub yes: bool,
    pub dry_run: bool,
    pub no_connect: bool,
    pub guard: Option<crate::guard::GuardMode>,
}

/// Initialize `root` as a workspace when it has member repos below it.
/// `Ok(false)` means there are none and nothing was done, so the caller falls
/// through to plain mode (D1).
pub fn init(root: &Path, opts: &Opts) -> anyhow::Result<bool> {
    let mut d = discover(root);
    let manifest = root.join(travsr_store::workspace::MANIFEST);
    let managed = travsr_store::workspace::is_managed(root)?;
    let excluded = travsr_store::workspace::excluded_members(root)?;
    // Linked worktrees count: the plain fallback would index each one in full.
    let found_repos = !d.members.is_empty() || !d.worktrees.is_empty();
    d.members.retain(|member| {
        !excluded.contains(&member.canonicalize().unwrap_or_else(|_| member.clone()))
    });
    if managed {
        d.members.clear();
    }
    let discovered: Vec<String> = d.members.iter().map(|member| rel(root, member)).collect();
    let explicit = travsr_store::workspace::explicit_members(root)?;
    for member in explicit {
        // A folder that is gone is dropped from the manifest below, not initialized.
        if member.is_dir()
            && !excluded.contains(&member)
            && !d
                .members
                .iter()
                .any(|m| m.canonicalize().ok().as_ref() == Some(&member))
        {
            d.members.push(member);
        }
    }
    // Repos that were all removed with `travsr workspace remove` leave an
    // empty workspace, not a plain folder that would index them anyway.
    if (managed || found_repos) && d.members.is_empty() {
        let gone = gone_members(root);
        if !opts.dry_run && !gone.is_empty() {
            travsr_store::workspace::write_manifest(root, &discovered)?;
            if !opts.quiet {
                eprintln!(
                    "No longer found, so dropped from the workspace: {}.",
                    gone.join(", ")
                );
            }
        }
        if !opts.quiet && !managed && !manifest.is_file() {
            for w in &d.worktrees {
                eprintln!("  {} (linked worktree, skipped)", rel(root, w));
            }
            eprintln!(
                "{} holds only linked worktrees, so nothing was indexed; run `travsr init` \
                 inside one to index it",
                root.display()
            );
        } else if !opts.quiet {
            eprintln!(
                "{} is a workspace with no repos yet; add one with `travsr workspace add <path>`",
                root.display()
            );
        }
        return Ok(true);
    }
    if d.members.is_empty() {
        // A workspace whose repos are all gone becomes a plain folder; a
        // manifest left behind would hide its plain index from every command.
        if !opts.dry_run && manifest.is_file() {
            std::fs::remove_file(&manifest)
                .with_context(|| format!("removing {}", manifest.display()))?;
        }
        // A plain folder inside a workspace is not one of its members.
        if let Some(ws) = root
            .parent()
            .and_then(travsr_store::workspace::find_workspace_root)
        {
            let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
            let member = travsr_store::workspace::read_members(&ws)
                .is_ok_and(|members| members.contains(&canonical));
            if !opts.quiet && !member {
                eprintln!(
                    "{} is inside the workspace {}, which serves only its members; add it \
                     with `travsr workspace add {} --workspace {}` once it is indexed",
                    root.display(),
                    ws.display(),
                    root.display(),
                    ws.display()
                );
            }
        }
        return Ok(false);
    }
    // A folder inside a workspace would become a second, nested workspace, and
    // `status` here already reports the enclosing one.
    if let Some(ws) = root
        .parent()
        .and_then(travsr_store::workspace::find_workspace_root)
    {
        anyhow::bail!(
            "{} is inside the workspace {}; run `travsr init` there to pick up its repos",
            root.display(),
            ws.display()
        );
    }
    if opts.json {
        anyhow::bail!(
            "{} is a folder of git repos, and `--json` reports one index; run \
             `travsr init --json` inside each repo",
            root.display()
        );
    }
    // An index of the folder itself, from a `travsr init` here before it held
    // repos, would keep indexing every member's files a second time.
    let plain_index = root.join(".travsr/graph.db").is_file() && !manifest.is_file();
    // The list is what a prompt or a dry run asks about, so `--quiet` keeps it then.
    if !opts.quiet || opts.dry_run || !opts.yes {
        print_plan(root, &d, plain_index);
    }
    if opts.dry_run {
        return Ok(true);
    }
    if !opts.yes && !confirm()? {
        anyhow::bail!("cancelled; nothing was changed");
    }

    let exe = std::env::current_exe().context("finding current exe path")?;
    // Registered first: an unreadable registry then stops init before the
    // folder's own index is deleted.
    if std::env::var("TRAVSR_DISABLE_REGISTRY").as_deref() != Ok("1") {
        for member in &d.members {
            let canonical = member.canonicalize()?;
            travsr_store::registry::register(
                &canonical.to_string_lossy(),
                &canonical.join(".travsr/graph.db"),
            )?;
        }
    }
    if plain_index {
        retire_plain_index(root, &exe)?;
    }
    let mut failed = Vec::new();
    for m in &d.members {
        let name = rel(root, m);
        if !opts.quiet {
            eprintln!("\n{name}:");
        }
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
        if opts.allow_unsandboxed_lsif {
            cmd.arg("--allow-unsandboxed-lsif");
        }
        if !cmd.status().is_ok_and(|s| s.success()) {
            failed.push(name);
        }
    }

    let members = &d.members;
    let gone = gone_members(root);
    travsr_store::workspace::write_manifest(root, &discovered)?;
    if !opts.quiet && !gone.is_empty() {
        eprintln!(
            "\nNo longer found, so dropped from the workspace: {}. Their indexes stay \
             registered; `travsr repos --prune` forgets them.",
            gone.join(", ")
        );
    }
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
    if !opts.quiet {
        eprintln!(
            "\nWorkspace ready: {} repo{}. `travsr status` here reports each one.",
            members.len(),
            if members.len() == 1 { "" } else { "s" }
        );
    }
    Ok(true)
}

/// Members the manifest lists whose folder is gone (RFC-031 Q3).
fn gone_members(root: &Path) -> Vec<String> {
    if !root.join(travsr_store::workspace::MANIFEST).is_file() {
        return Vec::new();
    }
    travsr_store::workspace::read_members(root)
        .unwrap_or_default()
        .iter()
        .filter(|m| !m.is_dir())
        .map(|m| rel(root, m))
        .collect()
}

/// What a workspace init is about to do, for the prompt or a dry run.
fn print_plan(root: &Path, d: &Discovery, plain_index: bool) {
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
    if plain_index {
        eprintln!(
            "This folder's own index (plain mode) is retired: its daemon is stopped and its \
             graph.db removed, since each repo is indexed on its own."
        );
    }
}

/// Stop the daemon of `root`'s plain-mode index, drop its registry entry, and
/// delete its graph, before `root` becomes a workspace. `travsr daemon stop`
/// also removes its Windows auto-start task.
fn retire_plain_index(root: &Path, exe: &Path) -> anyhow::Result<()> {
    let stopped = std::process::Command::new(exe)
        .args(["daemon", "stop"])
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success());
    if !stopped {
        anyhow::bail!(
            "could not stop the daemon serving {}'s own index; run `travsr daemon stop` there, \
             then `travsr init` again",
            root.display()
        );
    }
    // Matched by graph.db, as `register` does, since the key may spell `root` differently.
    let db = std::fs::canonicalize(root.join(".travsr/graph.db")).ok();
    for (key, path) in travsr_store::registry::all_repos().unwrap_or_default() {
        if db.is_some() && std::fs::canonicalize(&path).ok() == db {
            let _ = travsr_store::registry::unregister(&key);
        }
    }
    // `repository.id` too: a later `register` here would read it as this
    // retired index's identity and treat the folder as that repo moved.
    for name in ["graph.db", "graph.db-wal", "graph.db-shm", "repository.id"] {
        let path = root.join(".travsr").join(name);
        if path.exists() {
            std::fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
        }
    }
    Ok(())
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
    let noun = if members.len() == 1 { "repo" } else { "repos" };
    println!("workspace: {} ({} {noun})", root.display(), members.len());
    for m in &members {
        println!("\n{}:", rel(root, m));
        if !m.is_dir() {
            println!("missing; run `travsr init` in the workspace folder to drop it");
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

#[derive(Debug, clap::Subcommand)]
pub enum WorkspaceAction {
    /// Create a workspace manifest in a directory.
    Create { directory: PathBuf },
    /// Add an initialized repository by path.
    Add {
        repository: PathBuf,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    /// Clone and index a Git repository before adding it to the workspace.
    Clone {
        remote: String,
        destination: PathBuf,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
        #[arg(long)]
        revision: Option<String>,
    },
    /// Remove a member from a workspace.
    Remove {
        repository: PathBuf,
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
    /// List member repositories.
    List {
        #[arg(long, default_value = ".")]
        workspace: PathBuf,
    },
}

pub fn run(action: WorkspaceAction) -> anyhow::Result<()> {
    use travsr_store::workspace as store;
    match action {
        WorkspaceAction::Create { directory } => {
            anyhow::ensure!(
                !directory.join(store::MANIFEST).exists(),
                "workspace already exists"
            );
            // `init` makes a workspace only of a folder that is not a repo, and
            // the retirement below would delete a git repo's own index.
            anyhow::ensure!(
                !directory.join(".git").exists(),
                "{} is a git repository; create the workspace in the folder that holds its repos",
                directory.display()
            );
            let absolute = if directory.is_absolute() {
                directory.clone()
            } else {
                std::env::current_dir()?.join(&directory)
            };
            // The roots `init` refuses (home, `/`, a folder holding home), and
            // a folder inside a repo or indexed folder, which every command
            // resolves to that root instead of the workspace.
            let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
            let root = crate::repo::find_root_for_init(&absolute)?;
            anyhow::ensure!(
                canon(&root) == canon(&absolute),
                "{} is inside {}, which travsr indexes as one repo or folder; create the \
                 workspace in a folder outside it",
                directory.display(),
                root.display()
            );
            // As in `init`: a second workspace inside one.
            if let Some(ws) = absolute.parent().and_then(store::find_workspace_root) {
                anyhow::bail!(
                    "{} is inside the workspace {}; add its repos there with \
                     `travsr workspace add <path>`",
                    directory.display(),
                    ws.display()
                );
            }
            // As `init` does: the manifest would hide the folder's own index
            // from every command while its daemon kept indexing the folder.
            if directory.join(".travsr/graph.db").is_file() {
                let exe = std::env::current_exe().context("finding current exe path")?;
                retire_plain_index(&directory, &exe)?;
                eprintln!(
                    "Retired {}'s own index; its repos are indexed as workspace members.",
                    directory.display()
                );
            }
            store::create(&directory)?;
        }
        WorkspaceAction::Add {
            repository,
            workspace,
        } => {
            store::read_members(&workspace)?;
            store::add_member(&workspace, &repository)?;
        }
        WorkspaceAction::Clone {
            remote,
            destination,
            workspace,
            revision,
        } => {
            store::read_members(&workspace)?;
            anyhow::ensure!(!destination.exists(), "clone destination already exists");
            anyhow::ensure!(
                std::process::Command::new("git")
                    .args(["clone", "--", &remote])
                    .arg(&destination)
                    .status()?
                    .success(),
                "git clone failed"
            );
            if let Some(revision) = revision {
                // A fresh clone has only the default branch locally; any other
                // branch is `origin/<name>`.
                let resolve = |spec: String| {
                    std::process::Command::new("git")
                        .args(["rev-parse", "--verify", "--end-of-options"])
                        .arg(format!("{spec}^{{commit}}"))
                        .current_dir(&destination)
                        .output()
                };
                let mut commit = resolve(revision.clone())?;
                if !commit.status.success() {
                    commit = resolve(format!("origin/{revision}"))?;
                }
                anyhow::ensure!(
                    commit.status.success(),
                    "could not resolve revision {revision:?} in {}; check it out there, \
                     then run `travsr init` in it and `travsr workspace add` it",
                    destination.display()
                );
                let commit = std::str::from_utf8(&commit.stdout)?.trim();
                anyhow::ensure!(
                    !commit.is_empty() && commit.bytes().all(|c| c.is_ascii_hexdigit()),
                    "invalid resolved commit"
                );
                anyhow::ensure!(
                    std::process::Command::new("git")
                        .args(["checkout", "--detach", commit])
                        .current_dir(&destination)
                        .status()?
                        .success(),
                    "git checkout failed"
                );
            }
            let exe = std::env::current_exe()?;
            anyhow::ensure!(
                std::process::Command::new(exe)
                    .args(["init", "--no-connect"])
                    .current_dir(&destination)
                    .status()?
                    .success(),
                "repository cloned but index failed; run travsr init in the checkout"
            );
            store::add_member(&workspace, &destination)?;
        }
        WorkspaceAction::Remove {
            repository,
            workspace,
        } => {
            store::read_members(&workspace)?;
            let repository = if repository.is_absolute() {
                repository
            } else {
                std::env::current_dir()?.join(repository)
            };
            store::remove_member(&workspace, &repository)?;
        }
        WorkspaceAction::List { workspace } => {
            for member in store::read_members(&workspace)? {
                println!("{}", member.display());
            }
        }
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
        // What `travsr connect` writes here is not loose source.
        std::fs::write(root.join(".mcp.json"), "{}").unwrap();
        std::fs::write(root.join("CLAUDE.md"), "# rules").unwrap();

        let d = discover(root);
        assert_eq!(d.members, vec![root.join("alpha"), root.join("group/beta")]);
        assert_eq!(d.worktrees, vec![root.join("wt")]);
        assert_eq!(d.loose_files, 1);
    }

    fn opts() -> Opts {
        Opts {
            quiet: true,
            force: false,
            jobs: None,
            allow_unsandboxed_lsif: false,
            json: false,
            yes: true,
            dry_run: false,
            no_connect: true,
            guard: None,
        }
    }

    /// A former workspace with no repos left falls through to plain mode, and
    /// its manifest goes, or every command there would ask for a member.
    #[test]
    fn init_without_members_drops_a_stale_manifest() {
        let tmp = tempfile::tempdir().unwrap();
        travsr_store::workspace::write_manifest(tmp.path(), &["gone".to_string()]).unwrap();
        let dry = Opts {
            dry_run: true,
            ..opts()
        };
        assert!(!init(tmp.path(), &dry).unwrap());
        assert!(tmp.path().join(travsr_store::workspace::MANIFEST).is_file());
        assert!(!init(tmp.path(), &opts()).unwrap());
        assert!(!tmp.path().join(travsr_store::workspace::MANIFEST).exists());
    }

    /// Repos all removed with `workspace remove` leave an empty workspace: the
    /// manifest and its exclusions stay, and init does not fall to plain mode.
    #[test]
    fn init_keeps_a_workspace_whose_repos_are_all_removed() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("a/.git")).unwrap();
        travsr_store::workspace::write_manifest(tmp.path(), &["a".to_string()]).unwrap();
        travsr_store::workspace::remove_member(tmp.path(), &tmp.path().join("a")).unwrap();
        assert!(init(tmp.path(), &opts()).unwrap());
        assert!(tmp.path().join(travsr_store::workspace::MANIFEST).is_file());
        assert!(!tmp.path().join(".travsr/graph.db").exists());
    }

    /// `workspace create` in a git repo is refused and leaves its index alone.
    #[test]
    fn workspace_create_refuses_a_git_repo() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join(".git")).unwrap();
        std::fs::create_dir_all(tmp.path().join(".travsr")).unwrap();
        std::fs::write(tmp.path().join(".travsr/graph.db"), "").unwrap();
        let err = run(WorkspaceAction::Create {
            directory: tmp.path().to_path_buf(),
        })
        .unwrap_err();
        assert!(err.to_string().contains("is a git repository"), "{err}");
        assert!(tmp.path().join(".travsr/graph.db").is_file());
        assert!(!tmp.path().join(travsr_store::workspace::MANIFEST).exists());
    }

    /// A repo added with `workspace add` and then deleted does not fail `init`,
    /// which drops it from the manifest as `status` says it will.
    #[test]
    fn init_drops_an_explicit_member_whose_folder_is_gone() {
        let tmp = tempfile::tempdir().unwrap();
        let gone = tmp.path().join("gone").to_string_lossy().replace('\\', "/");
        let manifest = tmp.path().join(travsr_store::workspace::MANIFEST);
        std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        std::fs::write(
            &manifest,
            format!("members = []\nexplicit_members = [\"{gone}\"]\nmanaged = true\n"),
        )
        .unwrap();
        assert!(init(tmp.path(), &opts()).unwrap());
        assert!(travsr_store::workspace::explicit_members(tmp.path())
            .unwrap()
            .is_empty());
        assert!(gone_members(tmp.path()).is_empty());
    }

    /// A member whose folder is gone is named, so its index can be pruned.
    #[test]
    fn gone_members_lists_only_missing_folders() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("alpha/.git")).unwrap();
        travsr_store::workspace::write_manifest(
            tmp.path(),
            &["alpha".to_string(), "gamma".to_string()],
        )
        .unwrap();
        assert_eq!(gone_members(tmp.path()), vec!["gamma".to_string()]);
    }

    /// A folder of repos inside a workspace is not made a nested workspace.
    #[test]
    fn init_refuses_a_nested_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("group/beta/.git")).unwrap();
        travsr_store::workspace::write_manifest(tmp.path(), &["group/beta".to_string()]).unwrap();
        let group = tmp.path().join("group");
        let err = init(&group, &opts()).unwrap_err();
        assert!(
            err.to_string().contains(&tmp.path().display().to_string()),
            "{err}"
        );
        assert!(!group.join(travsr_store::workspace::MANIFEST).exists());
    }

    /// `--json` reports one index, so a workspace root refuses it up front.
    #[test]
    fn init_refuses_json_at_a_workspace_root() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("alpha/.git")).unwrap();
        let json = Opts {
            json: true,
            ..opts()
        };
        let err = init(tmp.path(), &json).unwrap_err();
        assert!(err.to_string().contains("--json"), "{err}");
        assert!(!tmp.path().join(travsr_store::workspace::MANIFEST).exists());
    }

    #[test]
    fn discover_finds_nothing_in_a_plain_folder() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.ts"), "export const a = 1;").unwrap();
        assert!(discover(tmp.path()).members.is_empty());
    }
}
