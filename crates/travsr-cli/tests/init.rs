use std::process::Command as StdCommand;

use assert_cmd::Command;
use travsr_store::SqliteStore;

fn git_init(dir: &std::path::Path) {
    StdCommand::new("git")
        .args(["-c", "init.defaultBranch=main", "init", "-q"])
        .current_dir(dir)
        .status()
        .expect("git init failed");
    StdCommand::new("git")
        .args(["config", "user.email", "test@test.com"])
        .current_dir(dir)
        .status()
        .expect("git config email failed");
    StdCommand::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(dir)
        .status()
        .expect("git config name failed");
}

fn travsr_init(dir: &std::path::Path) -> assert_cmd::assert::Assert {
    Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        // init installs language tools and starts a daemon; tests want neither.
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .current_dir(dir)
        .arg("init")
        .assert()
}

fn travsr_status(dir: &std::path::Path) -> assert_cmd::assert::Assert {
    Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .current_dir(dir)
        .arg("status")
        .assert()
}

#[test]
fn init_creates_db_in_git_repo() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ts-small/a.ts"),
        tmp.path().join("a.ts"),
    )
    .unwrap();

    travsr_init(tmp.path()).success();

    let db_path = tmp.path().join(".travsr/graph.db");
    assert!(db_path.exists(), ".travsr/graph.db must be created");

    let store = SqliteStore::open(&db_path).unwrap();
    assert!(
        store.node_count().unwrap() > 0,
        "graph must contain at least one node"
    );
}

fn meta(db_path: &std::path::Path, key: &str) -> Option<String> {
    SqliteStore::open(db_path).unwrap().get_meta(key).unwrap()
}

fn indexed_paths(db_path: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = SqliteStore::open(db_path)
        .unwrap()
        .get_all_file_hashes()
        .unwrap()
        .into_keys()
        .collect();
    v.sort();
    v
}

/// RFC-031 D1: a folder with no VCS is indexed in plain mode. There is nothing
/// to hook, so none is installed (and no `.git` is invented), and the index
/// records how it stays fresh.
#[test]
fn init_in_a_plain_folder_indexes_it_and_installs_no_hooks() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ts-small/a.ts"),
        tmp.path().join("a.ts"),
    )
    .unwrap();

    let out = travsr_init(tmp.path()).success();
    let stderr = String::from_utf8_lossy(&out.get_output().stderr).to_string();
    assert!(
        stderr.contains("plain mode"),
        "init must say it is in plain mode so nobody expects git hooks, got: {stderr}"
    );

    let db_path = tmp.path().join(".travsr/graph.db");
    let store = SqliteStore::open(&db_path).unwrap();
    assert!(
        store.node_count().unwrap() > 0,
        "plain folder must be indexed"
    );
    assert!(
        !tmp.path().join(".git").exists(),
        "plain mode must not create a .git or install hooks"
    );
    assert_eq!(meta(&db_path, "vcs").as_deref(), Some("none"));
    let rev = meta(&db_path, "last_commit").unwrap_or_default();
    assert!(
        rev.starts_with("plain-"),
        "plain mode stamps a revision marker in place of a commit, got {rev:?}"
    );
}

/// The revision marker moves when the tree does and holds still when it does
/// not. If it moved on every run, Phase B would re-run whole-project analysis on
/// every `travsr init`; if it never moved, an edit would never refresh it.
#[test]
fn plain_init_revision_holds_when_nothing_changed_and_moves_when_a_file_does() {
    let tmp = tempfile::tempdir().unwrap();
    let a = tmp.path().join("a.ts");
    std::fs::write(&a, "export function a() { return 1; }\n").unwrap();
    let db_path = tmp.path().join(".travsr/graph.db");

    travsr_init(tmp.path()).success();
    let first = meta(&db_path, "last_commit").unwrap();

    travsr_init(tmp.path()).success();
    assert_eq!(
        meta(&db_path, "last_commit").unwrap(),
        first,
        "an unchanged tree must keep its revision"
    );

    std::fs::write(
        &a,
        "export function a() { return 2; }\nexport function b() {}\n",
    )
    .unwrap();
    travsr_init(tmp.path()).success();
    let third = meta(&db_path, "last_commit").unwrap();
    assert_ne!(third, first, "an edited file must move the revision");
    assert!(third.starts_with("plain-"));
}

/// RFC-031 D2: the folder's own `.gitignore` applies without git, and a
/// `.gitignore` in a folder above it does not (it would silently drop files the
/// folder's own rules never mention, and the watcher does not read it either).
#[test]
fn plain_init_uses_the_folders_own_gitignore_but_not_a_parents() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("outer/ws");
    std::fs::create_dir_all(ws.join("generated")).unwrap();
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::write(tmp.path().join("outer/.gitignore"), "from_parent.ts\n").unwrap();
    std::fs::write(ws.join(".gitignore"), "generated/\n").unwrap();
    let body = "export function f() { return 1; }\n";
    for rel in ["generated/g.ts", "from_parent.ts", "src/a.ts"] {
        std::fs::write(ws.join(rel), body).unwrap();
    }

    travsr_init(&ws).success();

    let paths = indexed_paths(&ws.join(".travsr/graph.db"));
    assert!(paths.contains(&"src/a.ts".to_string()), "{paths:?}");
    assert!(
        paths.contains(&"from_parent.ts".to_string()),
        "a .gitignore above the folder must not apply: {paths:?}"
    );
    assert!(
        !paths.contains(&"generated/g.ts".to_string()),
        "the folder's own .gitignore must apply without git: {paths:?}"
    );
}

/// Inside a git repo nothing changes: hooks are installed and the mode is
/// recorded as git, which is what lets a later `travsr init` re-classify a
/// folder that gained or lost its `.git`.
#[test]
fn init_in_a_git_repo_records_git_and_installs_hooks() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();

    travsr_init(tmp.path()).success();

    assert_eq!(
        meta(&tmp.path().join(".travsr/graph.db"), "vcs").as_deref(),
        Some("git")
    );
    assert!(
        tmp.path().join(".git/hooks/post-commit").exists(),
        "git repos keep their hooks"
    );
}

/// A folder that was indexed in plain mode and then `git init`ed is a git repo
/// the next time `travsr init` runs: hooks appear and the mode flips.
#[test]
fn re_running_init_after_git_init_switches_a_plain_folder_to_git() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();
    let db_path = tmp.path().join(".travsr/graph.db");

    travsr_init(tmp.path()).success();
    assert_eq!(meta(&db_path, "vcs").as_deref(), Some("none"));

    git_init(tmp.path());
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c1"]);
    travsr_init(tmp.path()).success();

    assert_eq!(meta(&db_path, "vcs").as_deref(), Some("git"));
    assert!(tmp.path().join(".git/hooks/post-commit").exists());
    assert!(
        !meta(&db_path, "last_commit")
            .unwrap_or_default()
            .starts_with("plain-"),
        "a git repo stamps a real commit, not a plain-mode marker"
    );
}

fn travsr_init_with_home(dir: &std::path::Path, home: &std::path::Path) -> (bool, String) {
    let out = Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("HOME", home)
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .current_dir(dir)
        .arg("init")
        .output()
        .unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

/// Indexing a home directory is never what the user meant, and a plain-mode root
/// has no `.git` to bound it. `HOME` is how `dirs` finds it on unix only.
#[cfg(unix)]
#[test]
fn init_refuses_the_home_directory() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("a.ts"), "export const a = 1;\n").unwrap();

    let (ok, out) = travsr_init_with_home(home.path(), home.path());

    assert!(!ok, "init in $HOME must be refused");
    assert!(out.contains("home directory"), "got: {out}");
    assert!(
        !home.path().join(".travsr").exists(),
        "a refused init must write nothing"
    );
}

/// A dotfiles repo at `~` would make `travsr init` in `~/code/ws` resolve to `~`
/// and index the whole home directory, so a folder below it is refused too.
#[cfg(unix)]
#[test]
fn init_refuses_a_folder_below_a_git_repo_at_home() {
    let home = tempfile::tempdir().unwrap();
    git_init(home.path());
    let ws = home.path().join("code/ws");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("a.ts"), "export const a = 1;\n").unwrap();

    let (ok, out) = travsr_init_with_home(&ws, home.path());

    assert!(!ok, "init below a git repo at $HOME must be refused");
    assert!(out.contains("home directory"), "got: {out}");
    assert!(!home.path().join(".travsr").exists());
    assert!(!ws.join(".travsr").exists());
}

#[test]
fn init_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ts-small/a.ts"),
        tmp.path().join("a.ts"),
    )
    .unwrap();

    travsr_init(tmp.path()).success();
    let db_path = tmp.path().join(".travsr/graph.db");
    let count_after_first = SqliteStore::open(&db_path).unwrap().node_count().unwrap();

    travsr_init(tmp.path()).success();
    let count_after_second = SqliteStore::open(&db_path).unwrap().node_count().unwrap();

    assert_eq!(
        count_after_first, count_after_second,
        "node count must be stable across repeated init runs"
    );
}

#[test]
fn init_skips_node_modules() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    // A .gitignore that excludes node_modules is how the ignore crate knows to skip it.
    std::fs::write(tmp.path().join(".gitignore"), "node_modules/\n").unwrap();
    std::fs::create_dir_all(tmp.path().join("node_modules")).unwrap();
    std::fs::write(
        tmp.path().join("node_modules/index.ts"),
        "export const x = 1;",
    )
    .unwrap();

    travsr_init(tmp.path()).success();

    let store = SqliteStore::open(&tmp.path().join(".travsr/graph.db")).unwrap();
    assert_eq!(
        store.node_count().unwrap(),
        0,
        "node_modules must be excluded from indexing"
    );
}

#[test]
fn status_reports_counts_after_init() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ts-small/a.ts"),
        tmp.path().join("a.ts"),
    )
    .unwrap();

    travsr_init(tmp.path()).success();

    let output = travsr_status(tmp.path()).success().get_output().clone();
    let stdout = String::from_utf8_lossy(&output.stdout);

    assert!(stdout.contains("nodes:"), "status must report node count");

    let nodes: u64 = stdout
        .split("nodes:")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .and_then(|s| s.trim_end_matches('|').parse().ok())
        .expect("could not parse node count from status output");

    assert!(nodes > 0, "status must report at least one node after init");
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap_or_else(|_| panic!("git {args:?} failed to spawn"));
    assert!(status.success(), "git {args:?} exited non-zero");
}

/// TEST-1: covers `travsr hook-run --from-hook` end-to-end. This is the path
/// every developer commit takes after the security fix in hook.rs, so it must
/// have explicit coverage.
#[test]
fn hook_run_from_hook_reindexes_changed_file() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    // Initial commit + travsr init so a baseline graph exists.
    std::fs::write(tmp.path().join("svc.ts"), "export function foo() {}").unwrap();
    git(tmp.path(), &["add", "svc.ts"]);
    git(tmp.path(), &["commit", "-q", "-m", "initial"]);
    travsr_init(tmp.path()).success();

    let db_path = tmp.path().join(".travsr/graph.db");
    let count_before = SqliteStore::open(&db_path).unwrap().node_count().unwrap();
    assert!(count_before > 0, "initial graph must have nodes");

    // Second commit adds a new function; --from-hook must pick it up via
    // `git diff-tree HEAD` and reindex svc.ts.
    std::fs::write(
        tmp.path().join("svc.ts"),
        "export function foo() {}\nexport function bar() {}",
    )
    .unwrap();
    git(tmp.path(), &["add", "svc.ts"]);
    git(tmp.path(), &["commit", "-q", "-m", "add bar"]);

    Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .current_dir(tmp.path())
        .args(["hook-run", "--from-hook"])
        .assert()
        .success();

    let count_after = SqliteStore::open(&db_path).unwrap().node_count().unwrap();
    assert!(
        count_after > count_before,
        "hook-run --from-hook must reindex the changed file and add nodes for bar() \
         (before={count_before}, after={count_after})"
    );
}

/// Item C (dogfooding): `travsr init` must install a post-commit hook that
/// `exec`s the SAME binary that ran init (an absolute path), never bare
/// `travsr`. On a dogfooding box a bare hook resolves to the npm-global wrapper
/// (often stale) and reindexes a fresh daemon's graph with old behavior.
#[test]
fn init_hook_pins_installing_binary_not_bare_travsr() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::write(tmp.path().join("svc.ts"), "export function foo() {}").unwrap();
    git(tmp.path(), &["add", "svc.ts"]);
    git(tmp.path(), &["commit", "-q", "-m", "initial"]);

    travsr_init(tmp.path()).success();

    let hook = tmp.path().join(".git/hooks/post-commit");
    let body = std::fs::read_to_string(&hook).expect("post-commit hook must be installed");

    let bin = assert_cmd::cargo::cargo_bin("travsr");
    let bin = bin.to_str().unwrap();
    assert!(
        body.contains(bin),
        "hook must embed the installing binary's absolute path ({bin}), got:\n{body}"
    );
    assert!(body.contains("hook-run --from-hook"));
    assert!(
        !body.contains("exec travsr hook-run"),
        "hook must not invoke bare `travsr`, got:\n{body}"
    );
}

/// BUG-1 regression: `git diff-tree HEAD` on a merge commit returns nothing
/// without `--first-parent`. This test creates a branch, modifies a file, and
/// merges back — the resulting merge commit's hook-run must still reindex the
/// merged file.
#[test]
fn hook_run_from_hook_reindexes_after_merge_commit() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    // Baseline on main.
    std::fs::write(tmp.path().join("svc.ts"), "export function foo() {}").unwrap();
    git(tmp.path(), &["add", "svc.ts"]);
    git(tmp.path(), &["commit", "-q", "-m", "initial"]);
    travsr_init(tmp.path()).success();

    let db_path = tmp.path().join(".travsr/graph.db");
    let count_before = SqliteStore::open(&db_path).unwrap().node_count().unwrap();

    // Create a feature branch with a new function, then merge back to main
    // with --no-ff to force a merge commit (so we exercise the multi-parent path).
    git(tmp.path(), &["checkout", "-q", "-b", "feature"]);
    std::fs::write(
        tmp.path().join("svc.ts"),
        "export function foo() {}\nexport function bar() {}",
    )
    .unwrap();
    git(tmp.path(), &["add", "svc.ts"]);
    git(tmp.path(), &["commit", "-q", "-m", "add bar on feature"]);
    git(tmp.path(), &["checkout", "-q", "main"]);
    git(
        tmp.path(),
        &["merge", "--no-ff", "-q", "-m", "merge feature", "feature"],
    );

    // HEAD is now a merge commit with two parents. --from-hook must still
    // see svc.ts and reindex it.
    Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .current_dir(tmp.path())
        .args(["hook-run", "--from-hook"])
        .assert()
        .success();

    let count_after = SqliteStore::open(&db_path).unwrap().node_count().unwrap();
    assert!(
        count_after > count_before,
        "hook-run --from-hook must reindex files brought in by a merge commit \
         (--first-parent semantics; before={count_before}, after={count_after})"
    );
}

// ── #811: `init --semantic --force` reconciles `ref_resolution_state` ─────────

/// The issue's own measurement, verbatim, against the on-disk database.
fn raw_pending_count(db_path: &std::path::Path) -> i64 {
    rusqlite::Connection::open(db_path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM ref_resolution_state WHERE state = 'pending'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

fn raw_has_row(db_path: &std::path::Path, src: travsr_core::NodeId, line: u32, name: &str) -> bool {
    rusqlite::Connection::open(db_path)
        .unwrap()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM ref_resolution_state \
             WHERE src = ?1 AND ref_line = ?2 AND name = ?3)",
            rusqlite::params![src.0 as i64, line as i64, name],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        != 0
}

fn raw_edge_site_exists(db_path: &std::path::Path, src: travsr_core::NodeId, line: u32) -> bool {
    rusqlite::Connection::open(db_path)
        .unwrap()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM edge_sites WHERE src = ?1 AND line = ?2)",
            rusqlite::params![src.0 as i64, line as i64],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        != 0
}

fn travsr_init_semantic(dir: &std::path::Path, force: bool) {
    let mut cmd = Command::cargo_bin("travsr").unwrap();
    cmd.env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .current_dir(dir)
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .args(["init", "--semantic"]);
    if force {
        cmd.arg("--force");
    }
    cmd.assert().success();
}

fn pending(src: travsr_core::NodeId, line: u32, name: &str) -> travsr_store::RefResolution {
    travsr_store::RefResolution {
        src,
        ref_line: line,
        ref_col: 0,
        name: name.to_string(),
        state: "pending",
        resolved_dst: None,
    }
}

/// #811 at the binary boundary: `travsr init --semantic --force` must leave
/// `ref_resolution_state` consistent with the graph it just rebuilt.
///
/// The daemon crate reproduces the issue through the live lane itself; here the
/// stale state is seeded the way a pre-fix session leaves it, so the test
/// exercises the shipped CLI rather than library entry points. `notify()` on
/// line 4 is a call the rebuilt graph resolves (the parameter shadows a unique
/// repo-wide function, which the live lane refuses but Phase B's resolver does
/// not), `frobnicate()` on line 5 resolves to nothing, and a third row hangs off
/// a node id that does not exist.
#[test]
fn init_semantic_force_reconciles_stale_pending_refs() {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::create_dir_all(tmp.path().join("src")).unwrap();
    std::fs::write(
        tmp.path().join("src/billing.ts"),
        "export class Billing {\n  charge(): void {}\n}\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("src/notify.ts"),
        "export function notify(): void {}\n",
    )
    .unwrap();
    std::fs::write(
        tmp.path().join("src/caller.ts"),
        "import { Billing } from \"./billing\";\n\
         export function run(bill: Billing, notify: () => void): void {\n\
         \x20 bill.charge();\n\
         \x20 notify();\n\
         \x20 frobnicate();\n\
         }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "seed"]);

    // A fresh, complete index.
    travsr_init_semantic(tmp.path(), false);
    let db_path = tmp.path().join(".travsr/graph.db");
    let (corpus, run) = {
        let store = SqliteStore::open(&db_path).unwrap();
        let corpus = store.get_meta("corpus").unwrap().unwrap_or_default();
        let run = store
            .enclosing_definition_at(&corpus, "src/caller.ts", 4)
            .unwrap()
            .expect("`run` must enclose line 4");
        (corpus, run)
    };
    assert!(
        raw_edge_site_exists(&db_path, run, 4),
        "precondition: Phase B must record a call site for `notify()`"
    );
    assert!(
        !raw_edge_site_exists(&db_path, run, 5),
        "precondition: nothing may resolve `frobnicate()`"
    );
    assert_eq!(
        raw_pending_count(&db_path),
        0,
        "precondition: a clean index"
    );

    // The state a pre-fix session leaves behind.
    let ghost = travsr_core::NodeId(0xDEAD_BEEF);
    {
        let mut store = SqliteStore::open(&db_path).unwrap();
        store
            .replace_ref_resolution_states(
                &corpus,
                "src/caller.ts",
                &[pending(run, 4, "notify"), pending(run, 5, "frobnicate")],
            )
            .unwrap();
        store
            .upsert_ref_resolution_states(&[pending(ghost, 1, "gone")])
            .unwrap();
    }
    assert_eq!(
        raw_pending_count(&db_path),
        3,
        "precondition: the stale state is in place"
    );
    let refs_before = ref_edge_count(&db_path);

    // The command the issue names.
    travsr_init_semantic(tmp.path(), true);

    // Graph state is correct...
    let store = SqliteStore::open(&db_path).unwrap();
    assert_eq!(
        store.get_meta("phase_b_commit").unwrap(),
        store.get_meta("last_commit").unwrap(),
        "Phase B must be current after --semantic"
    );
    assert_eq!(store.count_edges_with_provenance("live").unwrap(), 0);
    assert_eq!(
        ref_edge_count(&db_path),
        refs_before,
        "a rebuild of an unchanged tree must reproduce the same ref edges"
    );
    assert!(
        raw_edge_site_exists(&db_path, run, 4),
        "the rebuilt graph resolves line 4 again"
    );
    // ...and the table agrees with it.
    assert!(
        !raw_has_row(&db_path, run, 4, "notify"),
        "a pending row with a call site beside it must not survive `init --semantic --force` (#811)"
    );
    assert!(
        !raw_has_row(&db_path, ghost, 1, "gone"),
        "the orphan must be purged"
    );
    assert!(
        raw_has_row(&db_path, run, 5, "frobnicate"),
        "the genuine unresolved reference must remain pending"
    );
    assert_eq!(raw_pending_count(&db_path), 1);
    assert_eq!(store.pending_ref_count().unwrap(), 1);
    drop(store);

    // A second rebuild is stable: nothing reintroduced, nothing more removed.
    travsr_init_semantic(tmp.path(), true);
    assert_eq!(raw_pending_count(&db_path), 1);
    assert!(raw_has_row(&db_path, run, 5, "frobnicate"));
    assert_eq!(ref_edge_count(&db_path), refs_before);
}

/// The `ref/*` edges only. Repeated `--force` passes are not byte-stable on
/// Phase A's speculative import `resolves-to` edges (a pre-existing property of
/// the purge-and-restage path, unrelated to #811), so the graph invariant this
/// test holds the reconcile to is the semantic edge set it is keyed on.
fn ref_edge_count(db_path: &std::path::Path) -> usize {
    SqliteStore::open(db_path)
        .unwrap()
        .all_edges()
        .unwrap()
        .iter()
        .filter(|(_, _, kind, _)| kind.starts_with("ref/"))
        .count()
}

// ── #893: `travsr init` must fence `.travsr/` off from git ────────────────────

/// `git` that is expected to fail, returning combined output for assertions.
fn git_try(dir: &std::path::Path, args: &[&str]) -> (bool, String) {
    let out = StdCommand::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|_| panic!("git {args:?} failed to spawn"));
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), combined)
}

/// `travsr init` with `HOME` pointed at an empty directory, so the `connect`
/// step detects no AI tool and writes no `.gitignore` block of its own. Without
/// this the assertions below would depend on what the developer running the
/// suite happens to have installed.
fn travsr_init_isolated(dir: &std::path::Path, home: &std::path::Path) -> String {
    let out = Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .env("HOME", home)
        .current_dir(dir)
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .arg("init")
        .assert()
        .success()
        .get_output()
        .clone();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// #893 A1: the issue's repro, verbatim. `travsr init` writes `.travsrignore`
/// but used to say nothing about `.gitignore`, so the next `git add -A` committed
/// `graph.db` and its WAL. The WAL changes on every read, which leaves the
/// working tree permanently dirty and makes `git revert` — and every other
/// operation that needs a clean tree — refuse to run, forever.
#[test]
fn init_gitignores_travsr_dir_so_revert_keeps_working() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c1"]);

    travsr_init_isolated(tmp.path(), home.path());

    std::fs::write(
        tmp.path().join("b.ts"),
        "export function b() { return 2; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c2"]);

    // The direct symptom: git must not be holding the graph.
    let (_, tracked) = git_try(tmp.path(), &["ls-files", "--", ".travsr"]);
    assert!(
        tracked.trim().is_empty(),
        "`git add -A` after `travsr init` must not stage anything under .travsr/, got:\n{tracked}"
    );

    // The consequence the issue reports: with the graph committed, the WAL keeps
    // the tree dirty and this aborts with "local changes would be overwritten".
    let (ok, out) = git_try(tmp.path(), &["revert", "--no-edit", "HEAD"]);
    assert!(
        ok,
        "git revert must still work after `travsr init`, got:\n{out}"
    );
}

/// #893 A1, the other half: a `.gitignore` entry has no effect on a path git
/// already tracks, so for a repo that committed `.travsr/` before this scaffold
/// existed the entry alone fixes nothing. `travsr init` must say so and name the
/// command that recovers, rather than reporting success over a repo that is
/// still deadlocked. It must not untrack the files itself — that rewrites the
/// user's index, which init has no mandate to do.
#[test]
fn init_reports_an_already_tracked_travsr_dir_instead_of_untracking_it() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c1"]);
    travsr_init_isolated(tmp.path(), home.path());

    // The state a pre-fix repo is already in.
    std::fs::write(tmp.path().join(".travsr/daemon.lock"), "").unwrap();
    git(tmp.path(), &["add", "-f", ".travsr"]);
    git(tmp.path(), &["commit", "-q", "-m", "oops"]);

    let combined = travsr_init_isolated(tmp.path(), home.path());
    assert!(
        combined.contains("git rm --cached -- ") && combined.contains(".travsr/daemon.lock"),
        "init over a repo that already tracks .travsr/ must name the recovery command, got:\n{combined}"
    );
    assert!(
        !combined.contains("git rm -r --cached .travsr"),
        "the recovery command must name files, not the whole directory (config.toml may stay), got:\n{combined}"
    );

    let (_, tracked) = git_try(tmp.path(), &["ls-files", "--", ".travsr"]);
    assert!(
        !tracked.trim().is_empty(),
        "init must not rewrite the user's index on their behalf"
    );
}

/// #893 A1: the entry is appended once. `git check-ignore` reports an already
/// *tracked* path as not-ignored regardless of the rules in force, so an
/// idempotency guard that forgets `--no-index` appends a duplicate on every
/// re-init of exactly the repos this fix exists to help.
#[test]
fn init_appends_the_gitignore_entry_only_once() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c1"]);

    travsr_init_isolated(tmp.path(), home.path());
    git(tmp.path(), &["add", "-f", ".travsr"]);
    travsr_init_isolated(tmp.path(), home.path());
    travsr_init_isolated(tmp.path(), home.path());

    let gi = std::fs::read_to_string(tmp.path().join(".gitignore")).unwrap();
    assert_eq!(
        gi.lines().filter(|l| l.trim() == "/.travsr/*").count(),
        1,
        "repeated `travsr init` must not stack duplicate entries, got:\n{gi}"
    );
    assert_eq!(
        gi.lines()
            .filter(|l| l.starts_with("# travsr-local:begin"))
            .count(),
        1,
        "repeated `travsr init` must keep exactly one managed block, got:\n{gi}"
    );
}

// ── #893: `git reset --hard` must not be papered over by the next commit ──────

/// #893 A2: git fires no hook for `git reset --hard`, so with no daemon running
/// the graph keeps the discarded commit's files. `travsr status` did notice
/// (`last_commit` != HEAD) — but the next unrelated commit reindexed only its
/// own diff and then stamped `last_commit` to HEAD, so the two agreed again, the
/// drift note vanished, and the ghost stayed. `travsr ask` answered with it at
/// `confidence: exact`.
#[test]
fn hook_run_after_reset_hard_prunes_the_discarded_file() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    git_init(tmp.path());

    // The issue's A2 repro writes this itself. Keep it, so this test isolates
    // the reset defect instead of also depending on the A1 scaffold above: with
    // `.travsr/` committed, the `git reset --hard` below deletes the graph and
    // the failure is a missing database rather than a ghost node.
    std::fs::write(tmp.path().join(".gitignore"), ".travsr/\n").unwrap();
    std::fs::write(
        tmp.path().join("keep.ts"),
        "export function keep() { return 1; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c1"]);
    travsr_init_isolated(tmp.path(), home.path());

    let before = StdCommand::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    let before = String::from_utf8_lossy(&before.stdout).trim().to_string();

    std::fs::write(
        tmp.path().join("gone.ts"),
        "export function gone() { return 2; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c2"]);

    git(tmp.path(), &["reset", "--hard", "-q", &before]);
    assert!(
        !tmp.path().join("gone.ts").exists(),
        "precondition: the reset removed the file from disk"
    );

    // The unrelated commit that used to silence the still-true drift note.
    std::fs::write(
        tmp.path().join("other.ts"),
        "export function other() { return 3; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c3"]);
    Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .env("HOME", home.path())
        .current_dir(tmp.path())
        .args(["hook-run", "--from-hook"])
        .assert()
        .success();

    // The issue's own measurement.
    let out = Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1") // UX-017: don't pollute the real registry
        .env("HOME", home.path())
        .current_dir(tmp.path())
        .arg("fsck")
        .assert()
        .success()
        .get_output()
        .clone();
    let fsck = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        !fsck.contains("gone.ts"),
        "the file the reset discarded must not survive as a ghost, got:\n{fsck}"
    );

    // And the commit that *did* reconcile is still allowed to claim freshness,
    // so `travsr status` does not nag after every commit.
    let store = SqliteStore::open(&tmp.path().join(".travsr/graph.db")).unwrap();
    let head = StdCommand::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert_eq!(
        store.get_meta("last_commit").unwrap().unwrap_or_default(),
        String::from_utf8_lossy(&head.stdout).trim(),
        "a reconciled tree must still stamp HEAD"
    );

    // The fast path must survive: a commit on top of an ancestor marker still
    // reindexes only its own diff, so this fix costs nothing on the common path.
    std::fs::write(
        tmp.path().join("more.ts"),
        "export function more() { return 4; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c4"]);
    assert!(travsr_daemon::commit_is_ancestor_of_head(
        tmp.path(),
        &SqliteStore::open(&tmp.path().join(".travsr/graph.db"))
            .unwrap()
            .get_meta("last_commit")
            .unwrap()
            .unwrap_or_default()
    ));
}

#[test]
fn allow_unsandboxed_lsif_is_recorded_for_the_daemon() {
    // The daemon is a separate process and never sees init's flags, so the
    // grant must land in lang.toml, where the daemon reads it.
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::write(tmp.path().join("lib.rs"), "fn a() {}\n").unwrap();
    let lang_toml = tmp.path().join("lang.toml");

    Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("TRAVSR_LANG_TOML", &lang_toml)
        .current_dir(tmp.path())
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .args(["init", "--allow-unsandboxed-lsif"])
        .assert()
        .success();

    let toml: toml::Value = toml::from_str(&std::fs::read_to_string(&lang_toml).unwrap()).unwrap();
    let granted: Vec<&str> = toml["unsandboxed_consent"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["language"].as_str())
        .collect();
    assert_eq!(granted, ["rust"]);
}

fn ts_repo() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::write(
        tmp.path().join("a.ts"),
        "export function helper() { return 1 }\nexport function main() { return helper() }\n",
    )
    .unwrap();
    tmp
}

#[test]
fn init_json_is_one_object_and_never_reads_stdin() {
    let tmp = ts_repo();
    let out = StdCommand::new(assert_cmd::cargo::cargo_bin("travsr"))
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .env("TRAVSR_LANG_TOML", tmp.path().join("lang.toml"))
        .current_dir(tmp.path())
        .args(["init", "--json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("stdout is one JSON object");
    // Existing keys stay for scripts and the VS Code extension.
    for key in ["files_indexed", "nodes_written", "phase_b", "db_path"] {
        assert!(v.get(key).is_some(), "missing {key}");
    }
    let ts = v["languages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["language"] == "typescript")
        .expect("typescript listed");
    assert!(ts["state"].is_string());
    assert!(["installed", "skipped"].contains(&v["search_ranking"].as_str().unwrap()));
    assert_eq!(v["keeping_fresh"], "not_started", "CI is set");
    assert_eq!(v["next"], "Ready. Ask your AI about this code.");
    assert!(
        v["one_step"].is_array(),
        "tools needing a step of the user's own"
    );

    // `next` is the line the text summary ends with, so a re-run with nothing
    // to do says so here too.
    let again = StdCommand::new(assert_cmd::cargo::cargo_bin("travsr"))
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .env("TRAVSR_LANG_TOML", tmp.path().join("lang.toml"))
        .current_dir(tmp.path())
        .args(["init", "--json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&again.stdout).unwrap();
    assert_eq!(v["next"], "Ready. Nothing changed since the last run.");
}

// #1133: index a repo from another directory, and name the registry key.
#[test]
fn init_path_indexes_that_dir_and_reports_repo() {
    let tmp = ts_repo();
    let elsewhere = tempfile::tempdir().unwrap();
    let out = StdCommand::new(assert_cmd::cargo::cargo_bin("travsr"))
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .env("TRAVSR_LANG_TOML", tmp.path().join("lang.toml"))
        .current_dir(elsewhere.path())
        .args(["init", "--json", "--path"])
        .arg(tmp.path())
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    // `repo` is the cwd as the OS reports it (a Windows 8.3 short name, no
    // `\\?\`), so compare the directories, not the spellings.
    let root = tmp.path().canonicalize().unwrap();
    let repo = std::path::Path::new(v["repo"].as_str().unwrap());
    assert_eq!(repo.canonicalize().unwrap(), root);
    assert!(root.join(".travsr/graph.db").is_file());
    assert!(!elsewhere.path().join(".travsr").exists());

    let missing = StdCommand::new(assert_cmd::cargo::cargo_bin("travsr"))
        .current_dir(elsewhere.path())
        .args(["init", "--path"])
        .arg(elsewhere.path().join("missing"))
        .output()
        .unwrap();
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("cannot index --path"));
}

/// Stops the repo's daemon when dropped, so a failed assert never leaks one.
struct StopDaemon<'a>(&'a std::path::Path);
impl Drop for StopDaemon<'_> {
    fn drop(&mut self) {
        let _ = Command::cargo_bin("travsr")
            .unwrap()
            .env("TRAVSR_DISABLE_REGISTRY", "1")
            .current_dir(self.0)
            .args(["daemon", "stop"])
            .output();
    }
}

#[test]
fn init_outside_ci_keeps_a_daemon_running_without_a_terminal() {
    let tmp = ts_repo();
    let _stop = StopDaemon(tmp.path());
    let out = StdCommand::new(assert_cmd::cargo::cargo_bin("travsr"))
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env_remove("CI")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .env("TRAVSR_LANG_TOML", tmp.path().join("lang.toml"))
        .current_dir(tmp.path())
        .args(["init", "--json"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["keeping_fresh"], "started");
    let status = Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .current_dir(tmp.path())
        .args(["daemon", "status"])
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&status.stdout).contains("daemon: running"),
        "{}",
        String::from_utf8_lossy(&status.stdout)
    );
}

/// Plan S7 / G2: a machine with Claude Code installed for the user (only
/// `~/.claude`, nothing in the repo) gets this project wired by `init` alone,
/// through the project's own `.mcp.json`, and is never told to edit PATH: the
/// config carries the absolute path.
///
/// Not on Windows: `dirs::home_dir` asks Windows for the profile folder and
/// ignores `HOME`, so the test cannot give it a home with `.claude` in it.
#[cfg(not(windows))]
#[test]
fn init_wires_claude_code_from_a_home_marker_without_a_path_note() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(home.path().join(".claude")).unwrap();
    // Codex keeps its servers in a global file travsr never writes.
    std::fs::create_dir(home.path().join(".codex")).unwrap();
    git_init(tmp.path());
    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();

    let out = Command::cargo_bin("travsr")
        .unwrap()
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .env("HOME", home.path())
        .env("TRAVSR_LANG_TOML", home.path().join("lang.toml"))
        .current_dir(tmp.path())
        .arg("init")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let mcp: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(tmp.path().join(".mcp.json"))
            .unwrap_or_else(|e| panic!("init must write .mcp.json ({e}):\n{text}")),
    )
    .unwrap();
    assert!(
        mcp["mcpServers"]["travsr"]["command"].is_string(),
        "the project config must carry the travsr server: {mcp}"
    );
    assert!(!text.contains("PATH"), "no PATH instruction (G2):\n{text}");
    assert!(
        text.contains("Codex needs one step from you: run `travsr connect --tool codex`"),
        "{text}"
    );
}

/// Setup output stays hidden unless an install fails. Here every download is
/// refused, so the install fails and `init` shows what it printed, then carries
/// on offline and still finishes.
///
/// Not on Windows: there is no scip-go download there, only `go install`,
/// which needs a newer Go than the runner may have (then nothing installs).
#[cfg(not(windows))]
#[test]
fn a_failed_language_install_shows_its_output_and_init_finishes() {
    // Go's tools install only where Go is: without it, Go reads "needs Go
    // toolchain" and no install runs to fail.
    let go = StdCommand::new("go").arg("version").output();
    if !go.is_ok_and(|o| o.status.success()) {
        eprintln!("SKIP: go not available");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::write(
        tmp.path().join("main.go"),
        "package main\n\nfunc main() {}\n",
    )
    .unwrap();
    // A Go project, so there is something to set up (no go.mod reads "needs go.mod").
    std::fs::write(
        tmp.path().join("go.mod"),
        "module example.com/m\n\ngo 1.21\n",
    )
    .unwrap();
    let out = StdCommand::new(assert_cmd::cargo::cargo_bin("travsr"))
        .env("TRAVSR_DISABLE_REGISTRY", "1")
        .env("CI", "1")
        .env_remove("TRAVSR_SKIP_DOWNLOAD")
        .env("HOME", home.path())
        .env("TRAVSR_LANG_TOML", home.path().join("lang.toml"))
        .env("TRAVSR_LANG_RELEASES_BASE", "http://127.0.0.1:9")
        .env("TRAVSR_LANG_API_URL", "http://127.0.0.1:9")
        .env("HTTPS_PROXY", "http://127.0.0.1:9")
        .current_dir(tmp.path())
        .arg("init")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("Could not get the language tools for Go. What went wrong:"),
        "{stderr}"
    );
    assert!(
        stderr.contains("  error:"),
        "the install's own output: {stderr}"
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Ready"));
}

// ── #1000: allow-list managed block, only .travsr/config.toml is committable ──

const LOCAL_BLOCK: &str = "# travsr-local:begin (travsr runtime files, managed by `travsr init`)\n/.travsr/*\n!/.travsr/config.toml\n# travsr-local:end\n";
const LEGACY_COMMENT: &str =
    "# travsr local code graph. Never commit it, the WAL file changes on every read.";

/// A committed repo with one source file, ready for `travsr init`.
fn committed_repo() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    git_init(tmp.path());
    std::fs::write(
        tmp.path().join("a.ts"),
        "export function a() { return 1; }\n",
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "c1"]);
    tmp
}

fn read_gi(dir: &std::path::Path) -> Vec<u8> {
    std::fs::read(dir.join(".gitignore")).unwrap_or_default()
}

fn is_ignored(dir: &std::path::Path, rel: &str) -> bool {
    StdCommand::new("git")
        .args(["check-ignore", "--no-index", "-q", "--", rel])
        .current_dir(dir)
        .status()
        .unwrap()
        .success()
}

#[test]
fn init_writes_the_exact_allow_list_block_and_rerun_is_byte_identical() {
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(
        String::from_utf8(read_gi(tmp.path())).unwrap(),
        LOCAL_BLOCK,
        "fresh repo must get exactly the managed block"
    );
    let first = read_gi(tmp.path());
    travsr_init_isolated(tmp.path(), home.path());
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(
        first,
        read_gi(tmp.path()),
        "re-running init must not change .gitignore"
    );
}

#[test]
fn every_runtime_file_is_ignored_and_only_config_toml_is_committable() {
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    travsr_init_isolated(tmp.path(), home.path());

    let inventory = [
        "graph.db",
        "graph.db-wal",
        "graph.db-shm",
        "init.lock",
        "daemon.lock",
        "daemon-restart.lock",
        "daemon-start.err",
        "daemon-abc.sock",
        "daemon.log.2026-01-01",
        "embed.db",
        "embed.db-wal",
        "x.hnsw.usearch",
        "x-docs.hnsw.usearch",
        "embed.toml",
        "embed.lock",
        "embed.lock.info",
        "embed.cancel",
        "guard-sessions.json",
    ];
    for f in inventory {
        let rel = format!(".travsr/{f}");
        assert!(is_ignored(tmp.path(), &rel), "{rel} must be ignored");
    }
    assert!(
        !is_ignored(tmp.path(), ".travsr/config.toml"),
        "config.toml must stay committable"
    );
    // A same-named path nested elsewhere is not swept up by the anchored rule.
    assert!(!is_ignored(tmp.path(), "vendor/.travsr/config.toml"));

    // Materialize every inventory file plus config.toml, then `git add -A`.
    let dir = tmp.path().join(".travsr");
    for f in inventory {
        std::fs::write(dir.join(f), "x").unwrap();
    }
    std::fs::write(dir.join("config.toml"), "# team\n").unwrap();
    git(tmp.path(), &["add", "-A"]);
    let (_, staged) = git_try(tmp.path(), &["ls-files", "--", ".travsr"]);
    assert_eq!(staged.trim(), ".travsr/config.toml", "got:\n{staged}");
    // The real graph.db is on disk too and must not be staged.
    assert!(dir.join("graph.db").exists());
}

#[test]
fn legacy_pair_is_replaced_in_place_and_user_lines_survive_byte_for_byte() {
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    let before = "target/\n*.log  \n\n  # indented comment\n";
    let after = "\n!keep.log\nnode_modules/\n";
    std::fs::write(
        tmp.path().join(".gitignore"),
        format!("{before}{LEGACY_COMMENT}\n/.travsr/\n{after}"),
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "legacy"]);

    travsr_init_isolated(tmp.path(), home.path());
    let got = String::from_utf8(read_gi(tmp.path())).unwrap();
    assert_eq!(got, format!("{before}{LOCAL_BLOCK}{after}"));
    assert!(!got.contains(LEGACY_COMMENT));
    assert!(is_ignored(tmp.path(), ".travsr/graph.db"));
    assert!(!is_ignored(tmp.path(), ".travsr/config.toml"));

    let again = read_gi(tmp.path());
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(again, read_gi(tmp.path()));
}

#[test]
fn a_users_own_travsr_rule_is_left_alone() {
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    let mine = "node_modules/\n/.travsr/\n";
    std::fs::write(tmp.path().join(".gitignore"), mine).unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "mine"]);
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(String::from_utf8(read_gi(tmp.path())).unwrap(), mine);
}

#[test]
fn malformed_markers_leave_gitignore_untouched() {
    let cases = [
        "a\n# travsr-local:begin (x)\n/.travsr/*\n",
        "a\n# travsr-local:end\n",
        "a\n# travsr-local:end\n# travsr-local:begin (x)\n",
        &format!("a\n{LOCAL_BLOCK}{LOCAL_BLOCK}"),
    ];
    for (i, content) in cases.iter().enumerate() {
        let tmp = committed_repo();
        let home = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join(".gitignore"), content).unwrap();
        git(tmp.path(), &["add", "-A"]);
        git(tmp.path(), &["commit", "-q", "-m", "m"]);
        travsr_init_isolated(tmp.path(), home.path());
        assert_eq!(
            String::from_utf8(read_gi(tmp.path())).unwrap(),
            *content,
            "case {i} must be untouched"
        );
    }
}

#[test]
fn crlf_and_missing_trailing_newline_are_preserved() {
    // CRLF, appended block
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(".gitignore"), "a\r\nb\r\n").unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "m"]);
    travsr_init_isolated(tmp.path(), home.path());
    let got = String::from_utf8(read_gi(tmp.path())).unwrap();
    assert_eq!(
        got.matches("\r\n").count(),
        got.matches('\n').count(),
        "mixed EOLs:\n{got:?}"
    );
    assert!(got.contains("/.travsr/*\r\n!/.travsr/config.toml\r\n"));
    assert!(is_ignored(tmp.path(), ".travsr/graph.db"));
    let again = read_gi(tmp.path());
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(again, read_gi(tmp.path()));

    // CRLF, legacy pair at EOF without trailing newline
    let tmp = committed_repo();
    std::fs::write(
        tmp.path().join(".gitignore"),
        format!("a\r\n{LEGACY_COMMENT}\r\n/.travsr/"),
    )
    .unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "m"]);
    travsr_init_isolated(tmp.path(), home.path());
    let got = String::from_utf8(read_gi(tmp.path())).unwrap();
    assert_eq!(
        got.matches("\r\n").count(),
        got.matches('\n').count(),
        "mixed EOLs:\n{got:?}"
    );
    assert!(got.starts_with("a\r\n# travsr-local:begin"));
    assert!(got.ends_with("# travsr-local:end"));

    // LF, no trailing newline, appended block
    let tmp = committed_repo();
    std::fs::write(tmp.path().join(".gitignore"), "node_modules/").unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "m"]);
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(
        String::from_utf8(read_gi(tmp.path())).unwrap(),
        format!("node_modules/\n\n{LOCAL_BLOCK}")
    );
}

#[test]
fn local_block_and_connect_block_coexist_and_neither_duplicates() {
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join(".claude")).unwrap();
    travsr_init_isolated(tmp.path(), home.path());

    let connect = || {
        Command::cargo_bin("travsr")
            .unwrap()
            .env("TRAVSR_DISABLE_REGISTRY", "1")
            .env("HOME", home.path())
            .current_dir(tmp.path())
            .arg("connect")
            .assert()
            .success();
    };
    connect();
    let gi = String::from_utf8(read_gi(tmp.path())).unwrap();
    assert_eq!(gi.matches("# travsr-local:begin").count(), 1, "{gi}");
    assert_eq!(gi.matches("# travsr-local:end").count(), 1, "{gi}");
    assert_eq!(gi.matches("# travsr:begin").count(), 1, "{gi}");
    assert_eq!(gi.matches("# travsr:end").count(), 1, "{gi}");
    assert!(gi.contains(LOCAL_BLOCK), "{gi}");
    assert!(gi.contains("/.mcp.json"), "{gi}");

    // Re-run both in either order: nothing moves.
    connect();
    assert_eq!(gi.as_bytes(), read_gi(tmp.path()).as_slice());
    travsr_init_isolated(tmp.path(), home.path());
    assert_eq!(gi.as_bytes(), read_gi(tmp.path()).as_slice());
    assert!(is_ignored(tmp.path(), ".mcp.json"));
    assert!(is_ignored(tmp.path(), ".travsr/graph.db"));
    assert!(!is_ignored(tmp.path(), ".travsr/config.toml"));
}

#[test]
fn tracked_config_toml_alone_draws_no_warning_and_tracked_graph_only_a_note() {
    let tmp = committed_repo();
    let home = tempfile::tempdir().unwrap();
    travsr_init_isolated(tmp.path(), home.path());
    std::fs::write(tmp.path().join(".travsr/config.toml"), "# team\n").unwrap();
    git(tmp.path(), &["add", "-A"]);
    git(tmp.path(), &["commit", "-q", "-m", "config"]);
    let (_, tracked) = git_try(tmp.path(), &["ls-files", "--", ".travsr"]);
    assert_eq!(tracked.trim(), ".travsr/config.toml");

    let out = travsr_init_isolated(tmp.path(), home.path());
    assert!(
        !out.contains("git tracks") && !out.contains("is committed"),
        "a tracked config.toml alone must not warn, got:\n{out}"
    );

    // graph.db alone is the documented opt-in: a quiet note, no untrack advice.
    git(tmp.path(), &["add", "-f", ".travsr/graph.db"]);
    git(tmp.path(), &["commit", "-q", "-m", "graph"]);
    let (_, index_before) = git_try(tmp.path(), &["ls-files", "-s", "--", ".travsr"]);
    let out = travsr_init_isolated(tmp.path(), home.path());
    assert!(out.contains("note: .travsr/graph.db is committed"), "{out}");
    assert!(
        !out.contains("warning: git tracks") && !out.contains("git rm --cached"),
        "a deliberate graph.db opt-in must not be told to undo it, got:\n{out}"
    );
    let (_, index_after) = git_try(tmp.path(), &["ls-files", "-s", "--", ".travsr"]);
    assert_eq!(index_before, index_after, "init must not touch the index");

    // Opt-in plus a genuinely accidental file: the warning names only the latter.
    std::fs::write(tmp.path().join(".travsr/daemon.lock"), "").unwrap();
    git(tmp.path(), &["add", "-f", ".travsr/daemon.lock"]);
    git(tmp.path(), &["commit", "-q", "-m", "lock"]);
    let out = travsr_init_isolated(tmp.path(), home.path());
    assert!(
        out.contains("git rm --cached -- .travsr/daemon.lock"),
        "{out}"
    );
    assert!(
        !out.contains("git rm --cached -- .travsr/graph.db")
            && !out.contains(".travsr/daemon.lock .travsr/graph.db")
            && !out.contains("git rm --cached -- .travsr/config.toml"),
        "graph.db and config.toml must stay out of the untrack command, got:\n{out}"
    );
}
