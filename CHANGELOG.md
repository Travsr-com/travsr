# Changelog

All notable changes to Travsr are documented here.

---

## Unreleased

### Upgrading

- **Building from source needs Rust 1.90 (was 1.88).** tree-sitter 0.27 and tree-sitter-language 0.1.9 declare 1.90. rusqlite 0.41, which bundles the SQLite that fixes RUSTSEC-2026-0459, already needed 1.89. Prebuilt binaries and npm installs are unaffected.
- **Building from source needs Rust 1.89 (was 1.88).** rusqlite 0.41, which bundles the SQLite that fixes RUSTSEC-2026-0459, declares 1.89; every rusqlite release with the fix does. Prebuilt binaries and npm installs are unaffected.
- **Run `travsr init` once in each repository (index format v4 to v7, #1130, #1120).** Rust `use` paths now link to the files they name, including a sibling workspace crate's (`use kestrel_store::Store` to `crates/kestrel-store/src/lib.rs`) and a child module the file declares (`mod ffi; use ffi::X;`), and the edges are written only when a file is re-parsed, so an existing index would keep no Rust import links for any file left unchanged. Until `travsr init` rebuilds it, the watcher and the commit hook skip reindexing that index, queries keep answering from the old graph, and `travsr status` warns that the index was built with an older format and asks for `travsr init`.
- **Run `travsr init` once in each repository (index format v4 to v5, #1130).** Rust `use` paths now link to the files they name, and the edges are written only when a file is re-parsed, so an existing index would keep no Rust import links for any file left unchanged. Until `travsr init` rebuilds it, the watcher and the commit hook skip reindexing that index, queries keep answering from the old graph, and `travsr status` warns that the index was built with format v4 and asks for `travsr init`.
- **TypeScript and JavaScript call tracing needs Node 20.16 or later (#1094).** The TS emitter now runs on TypeScript 7, whose compiler is a native program the emitter drives through its API, and that API needs Node 20.16. Release archives carry the compiler for their own platform, which makes the download about 9 MB larger (about 11 MB compressed in all).
- **Update the VS Code extension together with the binary (#1116).** Result rows now separate kind from path with ` @ ` instead of an em-dash (`fn:run (function) @ src/a.rs:1`). The new extension reads both forms, but an extension from before this release reads only the em-dash form, so with a new binary its context, snippet, caller and hover views come up empty until it is updated. Git hooks are unaffected: new hooks carry the old marker line as well, so an older `travsr` binary still recognises them as its own.

### Added

- **`travsr init` works in a folder without git (#1002, RFC-031).** Outside any git repo, init indexes the folder itself ("plain mode") instead of erroring. No git hooks are installed; the file watcher keeps the index fresh while the daemon runs, the whole folder is re-scanned whenever the daemon starts, after the watcher dropped events and after an ignore file changed, and semantic analysis reruns after a re-scan or a save that changed a file. The folder's own `.gitignore` is honored, one above it is not. `travsr status` shows `freshness: watcher`, and `init --guard` applies there too. The home directory and `/` are refused, as is a folder below a git repo at the home directory (a dotfiles repo), which would otherwise index all of it.
- **`travsr init` in a folder of repos makes a workspace (#1002, RFC-031).** In a folder that is not a repo but holds git repos, init lists them, asks first (`--yes`, `--dry-run`), initializes each exactly as `travsr init` inside it would, and writes `.travsr/workspace.toml`. Graphs are not merged, so each repo's node ids match a standalone init. `travsr mcp --workspace <folder>` serves the members like `--global` limited to them, and picks up a member added by re-running init without a restart; `travsr connect` at the folder writes that command, and a plain `travsr mcp --stdio` there (as an editor runs it) serves the workspace too. `travsr status` there reports each member, and the `init --guard` hook checks each member's graph. Init in a folder inside a workspace is refused rather than making a second, nested workspace; a member whose folder is gone is dropped from the manifest and named, with a `travsr repos --prune` hint. `--global` and `--workspace` now also serve `get_architecture_brief`, `get_subsystem_brief`, `check_invariants` and `repo_languages`, with `repo` required.
- **Repositories connect across `--global` and `--workspace` (RFC-031 Amendment 1, refs #670).** Each repo keeps its own index, and a query over several now links them. A dependency on another registered checkout becomes a repository edge when the consumer declares it by path or by an exact identity: Cargo path or version requirements (a crate's `version.workspace = true` included), npm `file:`/`link:`, Python path dependencies and `[tool.uv.sources]`, C# `ProjectReference`, PHP `composer.json` path repositories, Dart `pubspec.yaml` path dependencies, Maven `groupId:artifactId` at the exact version of exactly one registered `pom.xml`, and Go modules when the module path, Git origin, release tag and indexed commit agree. Ruby (`Gemfile` is not indexed), Gradle, sbt, Swift and C/C++ builds get no repository edge yet. Calls across repositories come in two strengths. Rust calls are compiler-resolved: `get_callers`, `find_references`, `get_execution_path`, `get_context`, `get_graph_json` and `get_blast_radius` with `analysis: semantic` use them, each only while the provider's file still matches what was analyzed, and when it changes the consumer's daemon reruns its semantic analysis once. A provider registered after the consumer was indexed is picked up the same way, once its own index is complete. Go, TypeScript, JavaScript and Python calls are source-syntax candidates: an import of the dependency's package plus a call through that binding, matched by name to a definition in the provider's package and labeled `[source candidate]` in `get_callers` and `find_references` and on the System page. Other languages have repository edges only. Repositories get a stable id kept in `.travsr/repository.id` and the registry.
- **`travsr workspace` manages a set of repositories wherever they live (RFC-031 Amendment 1).** `create`, `add <path>`, `clone <git-url> <dest>` (indexes the clone, optionally at `--revision`), `remove` and `list` edit the workspace's `.travsr/workspace.toml`. `travsr graph --global` and `travsr graph --workspace <dir>` print the repository dependency graph, and `travsr ui --global` / `--workspace <dir>` add a System page (`/system`) that draws it, expands a repository into its folders and files, and shows each cross-repository edge with its evidence.
- **`travsr ui` can stop when the process that started it exits (#1060).** With `TRAVSR_UI_EXIT_ON_STDIN_EOF=1` set, `travsr ui` also stops when its stdin reaches end of file, which the operating system causes when the parent exits for any reason, a crash or force-kill included. The VS Code extension sets it and holds the pipe open, so a server it started does not keep running after the editor dies. Off by default, so a terminal `travsr ui` with stdin redirected is unaffected. An environment variable rather than a flag, so an older binary ignores it.
- **`travsr ui` first-run guide on Health (#1082 A7).** A "Getting started" checklist (index, start the daemon, connect AI tools, then optionally semantic search) shows each step's state and runs the next one from its button; it disappears once the three required steps are done. Hiding it leaves a "Show getting started" link in its place while a step remains, which brings it back. The Health page's Agent connections section reads the same data: one row per AI tool found, connected, not connected, or needing a step in its own settings, instead of a fixed "see CLI". `travsr connect --print --json` now also reports, per tool, whether the config `connect` writes for it already names travsr (`connected`; `null` for a tool that needs a step in its own settings).
- **`travsr ui` Terminal page: history, rerun, kept log, filter (#1082 A6).** Up and Down in a text box step through what was run from it (last 30 per box, kept in the browser); each result has a rerun button that runs exactly the same command again; the log is kept for the tab across reloads and page changes (last 20 results, the first 200 KB of each output); a filter box shows only the output lines containing some text, with a per-result count; "clear log" empties it.
- **`travsr ui` Graph right-click menu (#1082 A5).** Right-click a symbol on the Graph page for Callers, References, Context, its file's blast radius, Path from here / Path to here (the second draws the path on the graph) and Open in editor; a file node offers Dependencies, Blast radius and its file graph. The extension's graph.js runs unchanged; the menu is a separate script.
- **`travsr ui` inline code preview (#1082 A4).** A "code" button beside each location on the Callers, Path, Context and Changes pages opens the lines around it in place, the definition marked. `GET /api/source` takes an optional `symbol=` and finds the line (and the definition's end) from the index when the page has only a name, as for the Path page's steps; it still serves only files the index holds.
- **`travsr ui` search from any page (#1082 A3).** Ctrl+K (Cmd+K on macOS), or the Search button in the strip, opens one box over symbols, indexed files and pages. Each result lists where it can open (a symbol in Graph, Callers, References, Context, or as either end of a Path; a file in Graph, Dependencies, Blast radius or the editor); Enter takes the first, Left and Right pick another. Recent picks are kept per repository.
- **`travsr ui` Changes page (#1082 A1).** Shows what the uncommitted work touches: the files changed since the commit the index describes (diffed against that commit, so line numbers match the index), the indexed symbols each edit overlaps (innermost only), their callers, each file's blast radius on demand, and the architecture rules the current state breaks, checked over every edge including the live overlay. Read-only `GET /api/changes` (bounded `git diff` / `git ls-files`, read-only SQLite).
- **`travsr ui` shows the VS Code extension's pages in a web browser (#1036).** It serves `http://localhost:7330/` with the extension's Health, Architecture, Graph, Callers, Dependencies, Blast radius, Path, Context, Terminal and Repos pages and a repo picker, in the travsr.com palette. The Context page is the extension's Context Explorer: what get_context hands an agent for a question, with each symbol's reason and relevance, tokens used against the budget, retrieval confidence, optional code and a copy-for-chat button. The Architecture page draws get_architecture_brief: components in layers, dependency cycles, weighted edges and what each component owns, with a component selected to show what it depends on and what depends on it. The Path page shows the lowest-cost call chain between two symbols (get_execution_path) as steps and on the Graph page (?from=&to=), with an ambiguous name's candidates to pick from. The Terminal page runs the read-only CLI commands (ask, graph, references, pattern, explain, status, invariants) and shows their own output with clickable symbols and paths; only those commands, with read-only options, as this binary with no shell. Lookup boxes suggest symbols or indexed files as you type (files from a read-only GET /api/files). The Graph page is the extension's own graph view, run unchanged; the others reproduce its webviews on the same design tokens, light and dark. Answers come from the same MCP tool code agents call and the same read-only CLI commands the extension runs, graph queries routed through the repository's daemon like `travsr status` (or read from the index when no daemon runs). Index diagnostics that shell out to git are answered from a direct open of the index and refused by the daemon, so they never hold up its control pipe. Everything is compiled into the binary. Action buttons (start/stop/restart the daemon, reindex, full rebuild, fsck, connect, set up or list embeddings, disable a language, prune or remove registry entries) run their command after a confirm and show its output; only that fixed list runs, one at a time, from POST /api/action guarded by a per-session token and an Origin check, and never under `--allow-remote`, where the buttons copy the command instead. Open pages redraw when the index changes, like the extension's graph.db watcher, by polling a content fingerprint of the index (commit markers, row counts and the newest file reindex time, read over a read-only connection that never writes, never through the daemon) and acting once it settles. The definition peek serves only files the index holds. The server binds loopback only and rejects non-loopback `Host` headers against DNS rebinding; another address needs `--allow-remote`. A port already in use is reported with a `--port` hint.

### Changed

- **`repos_list` tells same-named checkouts apart.** Two registered repos with the same folder name (`team-a/api`, `team-b/api`) are listed by the shortest end of their path that differs instead of both as `api`, and every `repo` argument, `repos_remove` included, accepts any trailing part of a path. A bare name that matches several is still refused as ambiguous.
- **An unreadable `~/.travsr/registry.json` is no longer replaced.** A registry file that is not valid JSON used to be overwritten by the next `travsr init`, losing every other repo's entry; it is now left as it is, and `travsr init` warns that it indexed the repo but could not register it. A single damaged entry is still skipped, as before.
- **`travsr init` now lets a team commit `.travsr/config.toml` (#1000).** The `.gitignore` entry is a managed block (`# travsr-local:begin` ... `# travsr-local:end`) that ignores everything under `.travsr/` except `config.toml`, so team settings can be shared while the graph, locks, logs, embeddings and guard sessions stay local. A repo with the old `/.travsr/` entry is migrated in place on the next `travsr init`; any rule of your own is left alone, and a damaged block is left untouched with a warning. The warning for runtime files git already tracks now names those files and suggests `git rm --cached -- <files>` instead of untracking the whole folder. `graph.db` stays ignored because every reindex rewrites it and a committed copy stops `git pull`; `git add -f .travsr/graph.db` opts in. See ADR-020 and `travsr ask "can my team commit the .travsr folder?"`.
- **Ctrl-C on `travsr ui` now also stops the page's running commands (#1126).** Each page command runs in a process group of its own on macOS and Linux, so the terminal's Ctrl-C no longer reaches it directly; `travsr ui` stops it on Ctrl-C as it does on SIGTERM or a closed stdin. Before, Ctrl-C reached the commands through the terminal's process group.

### Fixed

- **Rust `use` paths reach the files they name, so the file-level graph has Rust edges (#1130).** `super::` resolved one directory too high and no Rust `use` linked to a file. Paths now resolve from the module's own directory (`bar.rs` keeps its children in `bar/`), `crate::` from the crate's root (`src/`, `src/bin/`, an integration test, example or bench, or a multi-file one's own subdirectory, found from the nearest `Cargo.toml`), and a single segment (`use super::ApiError`) links the enclosing module's file. The file graph follows `mod` declarations too.
- **Stopping `travsr ui` no longer leaves its page commands running (#1119).** A Terminal page command or the Health page's `lang list` (which can run for minutes) was left running after the server stopped, because SIGTERM, or TerminateProcess on Windows, ended `travsr ui` before any cleanup ran. `travsr ui` now handles SIGTERM like a closed stdin: it stops the commands the page started, then shuts down gracefully, exiting with code 0. A closed stdin now also stops those commands at once instead of after the 5 s grace. The Health page's commands are tracked too. Each command runs in a process group of its own on macOS and Linux, so stopping it also stops anything it started, and Ctrl-C stops it too. SIGTERM is taken over before the server prints its address, so a stop that arrives during startup is graceful as well. Commands from the action buttons (`init`, `fsck --fix`) are still left to finish on purpose.
- **Calls in a burst of saved files are traced right away (RFC-031).** When 64 or more files changed at once (a formatter, a codemod, an unzip), they were indexed as one batch but their calls were left untraced until the next commit. They are now traced as single saves are.
- **Renaming a file or folder keeps the index right (RFC-031).** On macOS a renamed file stayed indexed under its old name. A renamed file older than the daemon was never indexed under its new name. A renamed folder, or one moved in from outside, indexed none of its files and left the old ones in place. A git repo caught up at its next commit; a folder without git did not until the daemon restarted. All of these now update as they happen.
- **Background semantic indexing runs one analyzer per machine at a time (#1118).** Each worktree runs its own daemon, and several commits at once started several analyzers together (`rust-analyzer lsif` alone takes 1.5 to 2.4 GB), which could exhaust memory on a small machine. A daemon now waits for another repository's run to finish, logging a `phase_b.wait` event, and goes ahead anyway after 10 minutes or when the lock file cannot be locked at all. `travsr init` runs its own analysis outside this lock.
- **`url` is updated to 2.5.9, which keeps `cargo-deny` green.** RUSTSEC-2026-0592 reports a stack overflow in `Url::origin()` on nested `blob:` URLs in `url` 2.5.8, and 2.5.9 is the patched release (it also pulls `form_urlencoded` 1.2.3, which it requires) in both the root and `fuzz/` lockfiles.
- **`cargo-deny` is green again.** A new advisory (RUSTSEC-2026-0543) marks `chrono` unmaintained, with no patched release; it is now an accepted ignore in `deny.toml` and `osv-scanner.toml`, noted as a future jiff or time migration (`travsr-cli` only, log-time formatting and `--since`).
- **JS/TS calls are no longer linked to an unrelated same-named function in another part of the repository (#1082 B7).** Two changes to how tree-sitter call sites are resolved. A bare call to a variable the file itself declares (a `const` helper inside a function or IIFE, which has no node of its own) is no longer sent out to be matched by name elsewhere. And a JS/TS bare call whose only candidate sits in another component (`crates/<x>`, `packages/<y>`, or another top-level folder) that the caller does not import is treated as a name collision and dropped, since ES modules have no implicit cross-file scope. On this repository that removed all 9 such edges (for example the browser's `fetch` in the `travsr ui` assets linked to `fetch` in the npm installer script), the kind that once made `travsr invariants` report a dependency cycle that did not exist. Parameters keep Phase B's recall-biased resolution (#811).
- **`travsr init` no longer downloads scip-java for a Maven project on Windows, and shows download progress everywhere (#1082 B6).** The Windows Java driver builds Gradle projects only, yet a `pom.xml` counted as a Java project there, so `init` fetched scip-java (86 MB) for a run that could only fail. On Windows only a Gradle build counts now, and status says so ("needs a Gradle build ... on Windows Java calls are traced through Gradle only"). Analyzer downloads also report progress when stderr is not a terminal (`travsr ui`, an editor's output, CI): the size up front, then a line at each tenth.
- **`travsr ask` is no longer slower with a daemon running (#1082 B1).** Three causes. A read-only open of the index (every `ask` makes one for its Phase B note) checkpointed the WAL when dropped, which waited out the 5 s busy timeout while a daemon held the database. The same drop also moved the daemon's `data_version`, which keys its query cache, so asking the same question again never hit the cache. And the CLI waited at most 20 s for a daemon answer, so a slow `ask` was computed twice, once by the daemon and again from a direct open while the daemon was still on it. A read-only store no longer checkpoints, and a daemon query now gets 90 s (other control messages keep 15 s). Measured on a debug build: a repeated `ask` went from a 20 to 40 s recompute to 0.8 s, and a new one from double the daemon's time to the daemon's own.
- **`travsr ui` symbol suggestions no longer wait behind a busy daemon (#1082 B2).** The server sends one query at a time to a repository's daemon, so suggestions queued for up to 5 s behind a slow query from another panel (a Context or Architecture read). A suggestion lookup now uses the daemon only when it is free and otherwise answers at once from a read-only open of the index.
- **The daemon log names what asked it to shut down (#1082 B4).** A control-pipe shutdown now carries a reason (`daemon stop`, `daemon restart`, or `version skew (daemon X, client Y)`), the requesting process id and its version, logged on receipt and on the final line: `travsr daemon shutting down (control pipe: daemon stop, from pid 4242 (travsr 1.4.0+...))`. Wire compatible both ways: an older client's bare shutdown still works (logged as an unknown requester), and an older daemon ignores the new fields.
- **PR CI no longer fails on an expiring advisory ignore for a crate the build stopped using.** `osv-scanner.toml` and `deny.toml` still ignored RUSTSEC-2026-0173 (`proc-macro-error2`, unmaintained), with the OSV entry set to lapse on 2026-11-30, so `check-advisory-expiry.sh` failed every pull request from 2026-11-15 on. The crate has not been in `Cargo.lock` since tabled 0.22 (#959), whose `tabled_derive` 0.12 dropped it, which also removes the E0365 future-incompatibility (rust-lang/rust#127909) that the expiry was guarding against. Both ignores are removed rather than extended.
- **A daemon left over from an older binary is replaced for every repository, not only the first one a process queries (#1082 B3).** The version check before a daemon-routed query ran once per process, so `travsr ui` (which switches between repositories) and a long-running `travsr mcp` serving several kept answering from the other repositories' stale daemons. It now runs once per repository.

---

## v1.4.0 - 2026-11-01

> Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> A fresh build from `master`, carrying everything merged since `v1.3.0`.

### Upgrading from 1.3.0

Run `travsr init` once in every repository after upgrading. The index
signature format moves from v3 to v4 (enum members are now indexed as
`variant:Enum.Member` nodes), and an older index is not updated in place: the
commit hook skips it until it is rebuilt, and `travsr status` warns
"this index was built with an older version of travsr". This applies to every
existing index, not only repositories that define enums. Identifier lookups now
match by prefix instead of substring by default (see Changed). No config key
changes.

### Added

- **`travsr ui` opens the VS Code extension's pages in a browser (#1036).** Health, repo map, graph, Callers, Dependencies, Blast radius, Execution path, Architecture, a Context explorer and a Terminal page for read-only commands such as `travsr ask` and `travsr graph`, all served locally from the CLI. Pages redraw when the index changes, the graph search box suggests symbols, and action buttons run their commands from the page behind an in-page confirmation dialog. The fallback that talks to the index directly never writes.
- **`travsr connect` configures Open Code and Kilo Code (#999).** The entry it writes points at the running binary's path.
- **Enum members are first-class graph nodes.** The tree-sitter, TypeScript and Python indexers emit `variant:Enum.Member` nodes and references to members resolve to them.
- **`get_architecture_brief` includes manifest-declared edges (#1047).**
- **`find_pattern` shows context lines and marks test files (#1050), and `get_snippets` notes unresolved names and takes a path hint (#1052).**
- **A long-lived `mcp --stdio` server warns when it is older than the binary on disk (#1049).**
- **Every MCP tool call is checked against its advertised input schema (#1009).** String integers and booleans are converted before dispatch and negative values are rejected.

### Changed

- **Identifier lookups default to prefix matching, not substring (#1055).** Pass a substring pattern explicitly if you relied on the old behavior.
- **The blast radius is capped at 500 files by default and keeps the nearest files when cut.** The response names the files a loose path resolved to, says when a loose name search may have missed files, and the VS Code extension shows `N+` when it was cut at `max_files`.
- **MCP responses are no longer truncated at 4 KB.**
- **`get_graph_json` is bounded at its node cap and charges its header and returned JSON to `token_budget` (#1054).**
- **Dependency updates:** rusqlite 0.40, scip 0.10, tabled 0.22, dirs 7, tokenizers 0.23.2, zip 9 and refreshed rustls crates, which also clear RUSTSEC-2026-0367, -0368, -0369, -0385 and -0386.

### Fixed

- **A daemon whose binary was deleted could not be replaced, and a stale daemon could be replaced from the wrong path.** Any client can now replace a daemon whose binary is gone, and only from the binary path it runs.
- **Blast radius marked an import resolved before its edges were read, and re-walked imports that had already resolved.**
- **Phase B documents outside the repo (absolute and Windows parent-relative or drive paths) could land in the graph.** They are now kept out, and untracked files are pruned at commit and ranked below tracked ones in name lookups (#1063).
- **Go imports of modules checked in under a subdirectory did not resolve.**
- **`get_subsystem_brief` entries and width cut, `get_graph_json` overview ghost imports, and callers of a file with several definitions were wrong (#1061, #1054).**
- **`ask` and `get_context` ranking fixes.** A bare name that exists only as an import alias is now grounded, the definition the query names is budgeted before the PPR knapsack and labeled exact, anchor noise is dropped from the pool, and an `impl` no longer triggers the bare name rule.
- **The VS Code extension returned MCP tool errors as data.** They now show as warnings.
- **Release and CI hardening.** The release preflight requires the tagged commit to be on the default branch, release sanity runs from `release.yml`, and Actions cache use and superseded-run cancellation were tightened.

## v1.3.0 - 2026-10-13

> Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> A fresh build from `master`, carrying everything merged since `v1.2.1`.
> Ships alongside VS Code extension 0.12.1, which offers this release when no
> `travsr` binary resolves.

### Upgrading from 1.2.1

The index format is unchanged. In a TypeScript or Python repository, run
`travsr init --force` once after upgrading to pick up the Next.js tsconfig,
path-alias, JSX reference and Python attribute-type fixes below; any
repository that uses inheritance picks up the new inherited-method call edges
the same way. If Kotlin is already installed, rerun
`travsr lang install kotlin` to replace its launcher with an executable one.

### Added

- **`travsr init` now sets up everything in one command (#940).** It detects the repo's languages, installs their language tools, indexes, traces calls, connects Claude Code and Cursor, and keeps the index fresh in the background afterward. Every surface that reports a language's readiness (`init`, `status`, `lang list`, MCP notes, the VS Code extension) now shares one predicate (`ready`, `needs_toolchain`, `unsupported_os`, `setting_up`, `failed`) instead of three that could disagree, and every line a user or agent reads carries one concrete next step.
- **The daemon restarts itself after a binary upgrade instead of silently running old code (#942).** Upgrading the `travsr` binary (npm, `travsr install`) used to leave the already-running daemon serving queries and reindexing with the old build until someone ran `travsr daemon restart`, with nothing detecting or warning about it. The client now compares the daemon's reported version against its own on every terminal query, `mcp` lazy-start and `init`, and restarts the daemon on a mismatch, treating an older daemon that reports no version at all as skewed too. A lock file single-flights it, so two callers upgrading at the same time cannot race each other's restart.

### Fixed

- **Phase B could go on serving a reference line or a caller edge from a stale earlier run (#975).** The write path only ever upserted occurrence rows keyed by line, so a row left on a since-changed line survived every later Phase B run, `fsck`, and even a fresh `init`, and `find_references`/`get_callers` served it as fact. Each Phase B run now retracts a file's previously recorded occurrence lines and `scip`-labeled caller edges before re-recording them, in the same transaction; a language whose analyzer did not complete this run keeps its last complete result instead of being retracted down to a partial one.
- **`get_callers`, `find_references` and `find_pattern` returned the same empty result for an unknown symbol and for a known one with nothing to report (#975).** Each now says which kind of empty it is: an unresolved name points at `search_symbol`, a known symbol with nothing calling or containing it says so directly, and a search that ran and found nothing is told apart from input the tool rejected outright. The multi-repo variants say the same when no repo answered.
- **The version-skew check above (#942) could not tell two builds of the same version apart (#975).** It compared only the released version number, so a rebuilt binary carrying local changes never restarted the already-running daemon. The binary now also carries a build id, a digest of its own workspace sources, as semver build metadata, and the daemon's own version line reports it.
- **The `get_context` abstain message described a missing capability rather than a missing name match (#975).** It told the caller a query "isn't in this repo" when the pipeline had only established that no symbol name matched.
- **A Next.js `tsconfig.json` with `compilerOptions.plugins` failed TypeScript analysis outright (#944).** Stock `create-next-app` ships that field, which tsserver-only plugins never used for LSIF emission anyway, so every Next.js repo got `semantic: partial` with zero cross-file edges. The field, including one pulled in through `extends`, is now stripped before the config reaches the compiler instead of tripping the SEC-003 guard.
- **`@/*` and other `tsconfig.json` path aliases never resolved to files (#944).** Import linking only followed relative specifiers, so an aliased import dead-ended `get_dependencies` and blast radius at the first hop. Aliases are now rewritten against `compilerOptions.paths` and `baseUrl` before resolution.
- **JSX element usage (`<Foo/>`) was not recorded as a reference (#944).** `find_references` on a component only ever found its import, and `get_callers` reported nothing rendering it. A render site now resolves the tag name as a callee and emits a reference, so the rendering component shows up as a caller.
- **Python did not resolve a call made through a type-annotated instance attribute (#943).** `self.app.add_url_rule(...)` with `app: App` produced no edge in either the committed Phase B pass or the native live resolver, even though the type was explicit; on flask this dropped real edges such as `BlueprintSetupState.add_url_rule -> App.add_url_rule`. Both resolvers now read the annotation, whether from a constructor parameter, an inline `self.attr: App`, or a class-body field, including names imported only under `TYPE_CHECKING`, and resolve through it.
- **A method inherited from a base class produced no call edge (#850, closes #836).** `self.method()`, where `method` is defined on `Bar` in `class Foo(Bar)`, was invisible to `get_callers` and `find_references`, because the resolver modelled a class's own methods but never consulted the inheritance edges Phase B already emits. It now walks the same-file inheritance chain breadth-first and resolves only an exact base method, so it stays fail-closed the same way every other resolution tier already does.
- **`get_execution_path` guessed between ambiguous endpoints instead of saying so (#799, closes #779).** A bare name with several definitions silently took the first match, so two genuinely connected symbols could be reported as having no path between the wrong pair. It now goes through the same tiered resolver `graph` and `search_symbol` already use, and an ambiguous endpoint returns the candidate list, each one a directly re-runnable exact signature, and says which side is ambiguous, rather than reporting "no path found."
- **A repository with its index deleted could not be told apart from one never indexed (#854, closes #454).** The registry recorded only a path, so both cases read as the same boolean. It now stamps a completion time on a successful index, and `travsr repos`, `repos_list` over MCP, and the VS Code repos panel all report `indexed`, `index deleted` or `never indexed` instead of a single `exists` flag. A row written by an older binary with no stamp reports `unknown` rather than guessing, and self-heals on the next `init`.
- **A bundled tool lost its execute bit when `travsr lang install` unpacked it from a zip (#852).** The kotlin-language-server launcher extracted at `0644`, so running it failed with `EACCES` and Kotlin reported "produced no symbols" with no hint about permissions. Zip extraction now restores each entry's mode, masked to `0o755` so no archive can plant a setuid, setgid, sticky, group-write or world-write bit, matching what the tar path already preserved.
- **A plugin built on the SDK kept serving requests after a protocol version mismatch (#856, closes #415).** The host already refused a skewed sidecar, but `travsr-plugin-sdk`, the surface third-party plugin authors build against, only logged the mismatch and kept going; because frame fields are serde-lenient, a skewed frame does not fail to parse, it silently decodes into wrong values. The SDK's own runner now compares versions on the handshake and refuses with a named error before serving any work frame.
- **The warm `ask` answer cache could return a stale result after the embedding sidecar respawned (#855, closes #510).** The cache key was built entirely from on-disk state (`graph.db`/`embed.db` versions and commit markers), but the semantic half of an answer comes from the sidecar's in-memory HNSW index, which can swap in place without touching any of those. The key now also carries the sidecar's serving generation.
- **The docs retrieval lane did not enforce the caller's RBAC scope (#858, item 2 of #525).** Code results already dropped anything an `EdgeFilter` denies; the docs lane entered through the doc-space KNN index instead of an edge traversal, so it was never wired to the same check and could return a denied document's path and heading. Both docs call sites now drop a denied candidate immediately after the KNN lookup, before rerank or budgeting, so a denied node's text is never read.
- **Stale install hints, command names and counts across the CLI, MCP and VS Code extension (#938),** found while auditing the docs site against v1.2.1. npm error messages said `npm install -g travsr` instead of `@travsr.com/travsr`. A Windows `needs_consent` language's suggested remedy named the wrong command. The extension's hover, code lens, rename warning and blast-before-edit over-counted results whenever the index was behind, because the envelope-stripping parser kept the legend row and any trailing server note as results. Show Blast Radius and Show Callers from the command palette could open a panel for `undefined`. Show Execution Path drew the corridor text and envelope tags as graph nodes instead of only the route, and its edges were never drawn because they carried a kind the graph view's filter drops. Objective-C `.m`/`.mm` files now get code lens and hover.
- **Five small Phase B and diagnostics follow-ups (#945):** a CI script locating a target-map literal's closing brace could latch onto an unrelated line and point at the wrong file (#690); `has_embed_db` treated a zero-byte `embed.db` left by an interrupted `embed init` as configured (#908); `rerank_status` reported `ready` with an open circuit breaker, so queries silently fell back to the lexical gate with no visible sign (#868); the Phase B warning classes were hand-restated in three places that could drift apart (#760); and a daemon falling behind during a flood of watch events shed them with no visible count, making "graph stale minutes later" undiagnosable (#809).

### Security

- **`embed gc` could be made to delete a file outside `.travsr/` (#861, item 3 of #525).** A `model_id` read from `embed.db` was formatted directly into a deletion path with no check that it stayed a plain filename, so an id containing `..` escaped the index directory. It is now rejected unless it names a file in that directory.
- **A symlink at `.travsr/embed.lock.info` could redirect a daemon's lock-status write to an arbitrary target (#861, item 4 of #525).** The lock file is repo-local and a clone can ship anything in it; the write now unlinks the path and reopens it exclusively, so a reappearing symlink loses the race instead of being written through.
- **The share tarball installer downloaded and extracted with no integrity check (#857, closes #410).** It predated this repo's consolidated, hash-verified fetch path and built its own unverified HTTP client. It now goes through the same sha256-sidecar verification every other downloaded artifact uses, before a single entry is extracted.
- **`brace-expansion` bumped to 2.1.7** in the VS Code extension's dev dependency tree (GHSA-q2hr-2g5m-vwhr), pulled in transitively through mocha. Build-time only; it does not ship in the published extension.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.2.1...v1.3.0

---

## v1.2.1 - 2026-09-27

> Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> A fresh build from `master`, carrying everything merged since `v1.2.0`.
> Ships alongside VS Code extension 0.12.1, which offers this release when no
> `travsr` binary resolves.

### Added

- **The live lane now covers C, Objective-C, PHP, and Kotlin.** An edit in one of these languages resolves through the live editor server (clangd, Intelephense, kotlin-language-server) between commits instead of waiting for the next one, the same live resolution TypeScript, JavaScript, Python, Rust, Go, Java, C#, Swift, Dart and C++ already had. Ruby and Scala stay off on purpose: ruby-lsp has nothing to resolve an untyped receiver against, and Scala's oracle needs `sbt compile`. Measured against each language's oracle on the live-lane fixture: C and Objective-C score every claim `agree` with clangd live, PHP scores precision 1.0 over 6 verified claims with Intelephense, and Kotlin scores precision 1.0 over 11 verified claims with kotlin-language-server.

### Fixed

- **Several languages purged a file's committed edges on every save, because a real definition had no Phase A node to unify onto.** A Dart abstract getter, a Scala abstract `def` or constructor parameter, an Objective-C pointer-typed property or ivar, a Go interface method spec, a TypeScript interface or abstract method signature, a Swift protocol requirement, and a Swift script's top-level variables all stayed orphans, so the file's node set never matched a fresh parse and the whole file's edges were dropped and never rebuilt until the next commit. Each now gets the node its analyzer's definition unifies onto.
- **C, C++, Go, and Scala had the same failure from the other direction: a definition the analyzer emits with no Phase A twin at all.** scip-clang's per-file namespace definition and scip-go's per-file package definition are now dropped the same way Kotlin's locals already were, an anonymous C `typedef struct` unifies its members onto the same-file field, a C++ destructor is now `method:Animal.~Animal`, and a Scala object's members (owned by a term, not a type) now split correctly so the object and its members both resolve.
- **A C/C++ project below the repository root, or one whose only build marker is `compile_commands.json`, was skipped entirely**, the same class of bug that go.mod and composer.json already had fixes for. A header-only directory (`.h` files are language `c` by extension) no longer counts as a C build root, so scip-clang stopped running against an Objective-C compilation database until timeout. On macOS, `SDKROOT` is now passed into the sandbox, so scip-clang finds libc++ headers and no longer drops every expression touching a standard type.
- **A PHP or Go project below the repository root was skipped**, or ran against the wrong `composer.json`, the same way a nested TypeScript project's `tsconfig.json` was read against the repo root instead of its own directory, and `--root` now only moves emitted paths rather than the file used to resolve the config.
- **A save on a file with no live lane, or no editor attached, lost more edges than the edit itself removed** (Kotlin, Ruby, Scala and C# all went 8 of 8 to 0 of 8 on a one-line comment change), because the store kept only what the live lane re-derived instead of keeping a committed edge whose callee name still appears in the edited body.
- **A top-level reference in a script-style file (`main.swift`, `main.php`) was resolved by the live editor and then silently dropped**, because the live lane attributed it to an enclosing definition the way Phase B does, but a top-level reference has none. It now hangs from the file node instead, the same fallback Phase B already uses.
- **An ambiguous bare call (two same-language definitions sharing a name) was neither resolved nor sent to the editor**, so it was lost in both lanes instead of at least being asked about.
- **A rename could mark an unrelated file's pending reference as resolved**, because the dependent-matching rule crossed language-tagged file extensions (a saved TypeScript `.ts` file could satisfy a plain JavaScript `.js` file's pending reference by name alone). A candidate whose own imports resolve now has to actually import the saved file.
- **Retrieval tie-breaking depended on which directory the repository was checked out into.** Equal-rank name-search matches broke ties on `NodeId`, which hashes the corpus, and the corpus is the checkout's own directory name; ties now break on path and signature instead, so the same query returns the same answer in every checkout.
- TypeScript: a `new` expression is now a call reference in its own right rather than only being reachable through an import specifier; a CommonJS member reached through `module.exports` or a destructured `require` now resolves by retrying the lookup at its declaration's name.
- Python: a method inherited from a base class (`class Dog(Animal)`, `dog.describe()` resolving to `Animal.describe`) is now found by walking the recorded base classes breadth first.
- Java: a constructor call (`new Zoo()`) is now captured as a live target, the same way PHP's already was. Objective-C: a keyword message (`initWithName:volume:`) is now captured and named by its whole selector instead of one target per keyword, none of which matched the method node.
- Rust: a type-qualified call whose leaf is a generic noise name (`Dog::new()`) is no longer dropped by the same filter that correctly drops a bare `new` or `Box::new()`, which has no repo-local target to name.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.2.0...v1.2.1

---

## v1.2.0 - 2026-09-26

> Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> A fresh build from `master`, carrying everything merged since `v1.1.1`.
> Ships alongside VS Code extension 0.12.1, which offers this release when no
> `travsr` binary resolves.

### Added

- **`travsr guard`, a PreToolUse handler that redirects a search to the graph (#916).** Wired into `.claude/settings.json` by `init --guard[=strict]` or `connect --guard[=strict]`, it runs at the moment an agent reaches for text search and either names the Travsr call that answers the same question (advisory) or refuses and names it (strict). It ships inside the binary rather than as a hand-written script, is fail-open by construction (no index, an unreadable payload, a missed deadline, or anything it does not recognise all let the call through), and strict mode is bounded so an agent that queries the graph and still needs to grep can never be blocked twice for the same symbol in a session. A follow-up closed a real gap where advisory mode could still emit the host's auto-approve decision for a whole-file read it had no standing to vouch for (out-of-repo paths, `.env`, lockfiles); advisory now only ever adds context, never a decision.
- **`travsr invariants`, a command that checks declared architecture rules on every commit.** It reads `architecture-invariants.json` from the repository root and evaluates dependency and cycle rules against the graph, exiting non-zero on a violation so it works as a CI gate. A rule naming a component the graph no longer has is reported as VIOLATED rather than skipped, and an unrecognised `--provenance` filter is now rejected instead of silently matching zero edges and reporting a green gate.
- **`get_architecture_brief` and `get_subsystem_brief`, two new MCP tools.** The first returns components, weighted dependency edges, layering and cycles for the whole repository; the second walks the call graph from one entry point and returns who calls in, the spine by depth, and every call that crosses the component boundary. Both share one definition of "component" and one type-detection rule, so they and `get_repo_map` cannot disagree with each other the way three separate implementations used to. Both take a `token_budget` and disclose how many items a capped list dropped rather than truncating mid-line.
- **The Android SDK is granted to Java and Kotlin analyzers, but only for repositories that build with the Android Gradle Plugin (#904).** Previously an AGP build failed with "SDK location not found" and the analyzer produced no symbols with no explanation; now the SDK is read from `ANDROID_HOME`, `ANDROID_SDK_ROOT`, or the IDE's default install location (never from repository content such as `local.properties`, to avoid a repo naming an arbitrary path), and the grant is skipped entirely for a plain Gradle or Maven build so it costs nothing on machines that never touch it. Sidecar diagnostics that used to be logged and dropped now persist and print in `travsr init` and `travsr status`, so a degraded analyzer run says why.

### Fixed

- **`find_references` returned nothing for a duplicated bare name (#810).** A TypeScript or Python function whose name is defined more than once, including a module-private helper called only in its own file, was dropped entirely by the uniqueness gate. A bare call now narrows its candidates to the definition in the caller's own file, then to one in a file the caller imports, before that gate applies.
- **Several Phase B cross-file resolution bugs that produced wrong edges.** A trait or impl that only encloses a required method's definition is no longer treated as its callee (`self.name()` stopped resolving to `trait:Animal`). Scala `var` accessors and Kotlin properties now unify onto the same field Phase A already recorded, instead of being counted as orphan methods. JVM and Kotlin constructors are recognized and unified with their class instead of being silently dropped. A reference to a parameter type, supertype, or generic argument is no longer flagged `is_call: true` in languages whose emitters mark every occurrence that way. Cross-file unification is now scoped to the definition's own language family, so a Scala definition with no Scala counterpart can no longer alias onto an unrelated Ruby method. The Scala analyzer now runs at its `build.sbt` root instead of the repository root, so paths in a `scala/` subdirectory resolve correctly.
- **Two index rebuild bugs that could leave a corrupted or permanently unrecoverable graph (#918).** Rebuilding an older-format index used to fail outright with a UNIQUE constraint violation, because the purge could only see paths the `files` table still tracked; a full purge now clears the graph outright over every table the live schema declares. A rebuild that failed after the purge used to leave the database readable as "up to date, 0 nodes" forever, with no way to recover; the format-skew check now also looks at whether any file hash survived, so the next `travsr init` heals it with no user action required.
- **`get_execution_path` conflated the call chain with its surrounding neighborhood.** The route and the corridor around it are now rendered and labeled separately, and the header counts hops instead of nodes spanned.
- **`get_repo_map` and `get_graph_json`'s overview ranked components by transitive reverse reachability**, which saturates on a funnel-shaped graph (a component with one consumer could outrank one with fifteen). Both now rank by distinct regions with a direct edge in.
- **The graph overview ignored its own `--provenance` filter**, so a caller asking for ratified ground truth was handed the unratified live overlay anyway.

### Release and CI

- Several test flakes and CI-only failures fixed: a guard timeout test that raced its own deadline instead of forcing it, a plugin-host version-probe test that inherited a real subprocess's timing instead of testing the decision logic directly, and a clippy warning from a discarded loop binding.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.1.1...v1.2.0

---

## v1.1.1 - 2026-09-20

> Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> A patch release from `master`, carrying everything merged since `v1.1.0`.
> Ships alongside VS Code extension 0.12.1, which offers this release when no
> `travsr` binary resolves.

### Upgrading from 1.1.0

The index format is unchanged, so an existing index keeps working as is. In a
TypeScript, JavaScript or Python repository, run
`travsr init --semantic --force` once after upgrading to pick up the
cross-file edges the newly bundled analyzers produce (see the first fix below).

### Fixed

- **TypeScript, JavaScript and Python cross-file analysis works in an installed binary (#905).** Their LSIF emitters had never been in a published artifact: every release from `v0.9.0` through `v1.1.0` shipped the `travsr` binary alone, so outside a source checkout those three languages got tree-sitter heuristics only while `travsr lang list` reported them active. The release tarball now carries a `travsr-lib/` directory beside the binary with both emitters bundled, and `install.sh`, the npm postinstall and the VS Code installer all extract it (tolerantly, so `--version` still installs older tarballs). Measured on a clean install outside the monorepo: TypeScript goes from 9 heuristic `ref/call` edges plus a "could not be started" warning to 13 `scip` and 4 `lsif` edges, and Python from 6 heuristic edges with no warning at all to 6 `scip` edges. The tarball grows from 14.8 MB to 16.7 MB.
- **A failed analyzer is reported instead of reading as complete (#905).** With `rust-analyzer lsif` exiting non-zero, `travsr status` still printed `semantic: complete` and nothing anywhere said the language had lost its cross-file edges. An analyzer that ran and failed now downgrades `semantic:` to `partial (incomplete: <lang>)` and names the analyzer, on `init` and `status`. The Rust record is gated on a root `Cargo.toml`, so a directory that merely contains `.rs` files is not flagged.
- **`travsr lang install` no longer claims what it has not checked (#905).** It printed "full cross-file analysis is on" for TypeScript while `travsr status` in the same repository said the analyzer could not be started. The success line is now derived from actually resolving the bundled analyzer; when it is missing, install says so and gives the reinstall remedy. The exit code is unchanged. `lang list` and `lang detect` report `partial` for a bundled analyzer that is not there.
- **`travsr lang status <language>` works (#905).** It exited 2 with `unexpected argument`. `status` is an alias of `list`, which now takes an optional language filter and refuses an unknown language by name.
- **An editor save gets its live resolution targets (#906).** The VS Code extension asks the daemon for live-resolution targets the moment a file is saved, but the daemon's watcher parses that save about a second later, so the request was answered from pre-save state and the save's edges stayed missing until the next commit. The daemon now folds the saved file in before answering, and whichever of the two passes reaches the file second is a genuine no-op. The fix is daemon side, so it holds for any editor.
- **The live lexical floor no longer invents edges across languages or onto the standard library (#909, #815).** Between commits, a bare call was resolved by repo-wide name uniqueness alone, so a Python method calling the builtin `set` got a `ref/call` edge to a Rust `fn:set`, and Rust calls to `std::fs::write` or `std::thread::spawn` resolved to repo-local `fn:write` and `fn:spawn`. The floor now requires the same language on both ends and honours a call's qualifier, and uniqueness is judged on the full candidate set rather than a truncated lookup window. On the #813 recovery harness this removes every wrong edge the lexical and oracle lanes measured, at identical recall.

### Removed

- **The Phase A pyright pass (#909).** It never produced a single edge: `pyright --outputjson` emits diagnostics, not symbols, so the pass spent a subprocess per Python file on an empty result. Python's cross-file analysis is unaffected; it runs through the native Phase B pass and the bundled `travsr-lsif-py` emitter. The Python fuzz target now fuzzes the tree-sitter grammar itself instead of the removed JSON adapter.

### Security

- **esbuild 0.28.2 in both LSIF emitter packages (GHSA-67mh-4wv8-2f99; #910, #917)** and **js-yaml 4.3.2 in the VS Code extension's dev tree (#917).** All three are build-time dependencies; neither ships in the published binary or extension at runtime.

### Release and CI

- **The emitter bundle is built and smoke-tested on Linux, macOS and Windows on every pull request (#905, #907)**, including an old-glibc and a musl image on Linux, since `release.yml` only runs on a tag push. `tree-sitter-python` is now a dev dependency, so the emitter's production tree carries no native addon, and CI asserts that.
- **The Linux test job refreshes its package index before installing bubblewrap (#917).** The runner image's cached index pointed at a bubblewrap build Ubuntu had pulled from the mirrors, which failed every Linux test run with a 404.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.1.0...v1.1.1

---

## v1.1.0 - 2026-09-15

> Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> A fresh build from `master`, carrying everything merged since `v1.0.0`.
> Ships alongside VS Code extension 0.12.0, which offers this release when no
> `travsr` binary resolves.

### Upgrading from 1.0.0: run `travsr init` once in each repository

The index format changes in this release (`SIGNATURE_FORMAT_VERSION` 2 to 3,
#877), because Objective-C methods are now keyed by their whole selector and a
node's identity hashes the format version. An index built by 1.0.0 is not
updated in place: the watcher and the commit hook skip reindexing it, queries
keep answering from the old graph, and `travsr status` prints

```
warning: this index was built with an older version of travsr (format v2, current v3); run `travsr init` to rebuild it
```

Run `travsr init` in each repository once after upgrading. It detects the old
format and rebuilds the graph from scratch. Until then the graph does not
follow new commits or saves.

### Added

- **The daemon's log level is a setting (#897, #896, RFC-029).** `log.level` is a registered config key (`error`, `warn`, `info`, `debug`, `trace`; default `info`; env `TRAVSR_LOG_LEVEL`), so `travsr config get/set/unset/list` manage it. `RUST_LOG` still wins when set. The log now describes itself at every level: the session start line records the level in force, and a daemon exit is logged as `daemon.session.exit`.
- **Live semantic resolution between commits (RFC-027, #795, #814).** A save used to drop the file's committed semantic edges and rebuild from the fresh parse, recovering only the lexically unambiguous subset. Definitions an edit leaves byte-identical now keep their committed edges, only the changed region is re-resolved, and the live overlay reuses SCIP occurrences instead of guessing.
- **JavaScript cross-file analysis without a tsconfig (#844, #833).** A CommonJS or plain JavaScript repository produced zero semantic edges, because the only path that resolves `require()` and ESM imports needed a `tsconfig.json` with `allowJs`. travsr now synthesizes one when the repository has none.
- **Jest and Vitest test callbacks are indexed as tests (#887, #674).** `describe`, `it` and `test` callbacks in JavaScript and TypeScript become `test` and `suite` nodes carrying a test role, so `get_context` and `ask` file them under tests instead of letting them take the top slot.
- **Language analyzers can report degraded runs (#877).** A sidecar's response carries run-scoped diagnostics, and the host logs every one, so an analyzer that produced partial output while knowing it was degraded is heard.
- **`travsr status` names the semantic definitions that did not unify (#840, #825)**, instead of a count with a re-run suggestion that could never change it. Swift extension definitions now unify.
- **`travsr explain` shows the gate inputs** behind an exact-anchor decision (#885).

### Changed

- **`travsr --version` and MCP `serverInfo.version` report the bare version (#782).** The `+<shortsha>` build suffix is gone, so both read `1.1.0`.
- **`travsr ask`'s human table is borderless and drops the redundant Kind column (#839).** The frame roughly tripled the output size on broad queries. `--format json` is unchanged.
- **The scaffolded `.travsrignore` covers more ecosystems (#837, #827):** `Pods/`, `Carthage/` and `.build/` join `vendor/` and `build/`. An `ask` abstention in a repository with no embeddings now suggests `travsr embed init` (#826).
- **The reranker's circuit breaker keeps scores it already computed (#865).** A slow rerank used to discard its finished work and fall back to the lexical gate.
- **The exact knapsack runs at the default token budget (#883, #824).** The cell limit was sized for a 2,000-token budget, so at the shipped 4,096 the exact selection was skipped for most queries.
- **`travsr connect` names Claude Code's one-time approval step (#838, #829)** instead of reporting `ok` for a project-scoped server that is not usable until approved.
- **A read command in a linked worktree says which checkout answered (#863)**, instead of blaming staleness.
- **`get_context` discloses what the documentation lane sends (#884):** file paths and heading text leave the machine by default.
- **A database whose version is current but whose shape is old is reported (#895).** The CLI heals it automatically; MCP cross-repo results exclude it and say so, rather than silently including it.

### Fixed

- **`travsr mcp` run directly in a terminal explains itself instead of hanging (#803, #777).**
- **Exact short-symbol queries are grounded (#791, #778)**, and an exact anchor is grounded when no reranker scored it (#885, #822).
- **`find_references` and `get_callers` agree (#877).** Both read the recorded occurrences; name-matched call edges are marked; `get_callers` no longer truncates at 4 KiB; two definitions sharing a name are disambiguated instead of collapsed.
- **Global mode answers for real repositories (#877).** Twelve structural MCP tools returned nothing when a repository was named, because every registry key is an absolute path.
- **`travsr init --force` keeps every `resolves-to` edge (#877).** An incremental delete removed inbound edges to symbols that survived the re-parse, losing a varying share on each run.
- **Objective-C methods sharing a leading selector keyword no longer collapse into one node (#877)**, and TypeScript barrel re-exports produce a dependency edge.
- **Rust inline format captures count as uses (#864)**, so a constant used only inside `format!("{NAME}")` no longer reports a confident zero.
- **A skipped TypeScript LSIF pass is disclosed (#890, #878)** instead of reporting semantic analysis as complete.
- **Build-driven analyzers run at their build root (#886, #724)**, so a project below the repository root is analysed.
- **Embedding freshness follows file identity (#771, #509).** A deleted and recreated `embed.db` is picked up.
- **`travsr mcp` uses the repository's own embedding backend (#876, #874)**, and the documentation lane measurements and header are corrected (#869, #870).
- **Resolved references are reconciled after every semantic pass (#866, #811)**, and embedding progress counts only embeddable nodes (#867, #862).
- **scip-ruby accessor, operator and DSL symbols reconcile with the parse (#793, #780).**
- **Windows path containment in the TypeScript and Python LSIF emitters (#807, #806).**
- **Seven defects from the dogfooding sweep (#895, #893)**, including a Cargo workspace root whose own dependencies were missing from the graph.

### Security

- **rustls 0.23.45 (RUSTSEC-2026-0285).** TLS 1.3 handshake messages were accepted across encryption level boundaries. The transcript stays authenticated, so an attacker cannot alter or complete a handshake.

### Release and CI

- **Promotion gates run on the tag-push path, and a skipped gate is never accepted (#892, #871).**
- **VS Code extension drift is caught on the release side (#888, #882).** A daily job fails when a CLI release moves past the published extension, and extension publishing checks its version and download pin.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.0.0...v1.1.0

---

## v1.0.0 - 2026-08-23

> First stable 1.0. Install with `npm i -g @travsr.com/travsr` or
> `curl -fsSL https://travsr.com/install.sh | sh`.
>
> This is a promotion, not a rebuild. It republishes the exact signed
> artifacts built for `v1.0.0-beta.2` under the `latest` dist-tag, so the bits
> that ship as stable are byte-for-byte the ones that were beta-tested. There
> is therefore no separate list of changes here: everything in this release is
> the `v1.0.0-beta.2` entry below, which in turn carries all of
> `v1.0.0-rc.1` and `v1.0.0-beta.1`.
>
> Promoted from `v1.0.0-beta.2` rather than from `v1.0.0-rc.1`. The rc.1
> artifacts predate the Windows npm extraction fix, and rc.1's own Windows
> smoke-install job failed at "Verify binary runs" for exactly that reason, so
> its Windows tarball was never verified end to end. beta.2 is the first build
> in the 1.0 train whose smoke install passed on all four target platforms.
>
> Because promotion tags the source commit, `v1.0.0` points at beta.2's
> commit. The release-side repository changes made for this release (the
> extension's `DOWNLOAD_VERSION`, the installer and `SECURITY.md` version
> examples, and this entry) therefore land on `master` after that commit and
> are not in the tagged tree; they ship with the releases that follow. The
> published `v1.0.0` artifacts are unaffected by them.

---

## v1.0.0-beta.2 - 2026-08-23

> Second 1.0 beta, cut from `master` after `v1.0.0-rc.1`. Install with
> `npm i -g @travsr.com/travsr@beta` or `sh -s -- --version v1.0.0-beta.2` via
> the shell installer. It carries everything in `v1.0.0-rc.1` plus the work
> below, so the `beta` channel is ahead of `rc` and `latest` in content while
> sorting below `v1.0.0-rc.1` under semver, which is why an `rc` or `latest`
> install does not pick it up. The next release candidate promotes from here,
> republishing these exact signed artifacts unchanged; see
> [Release channels](README.md#release-channels).

### Added

- **`travsr ask` answers questions about Travsr itself, and two catalogues say what you can ask and what you can run (#746, #700).** `travsr ask "what is this repo written in?"` used to match "repo" against symbol names and return a screen of `var:REPO` hits with scores that made it look like an answer. A question about the tool, or about the repository as a whole, is not a question the graph can answer, so those are now recognised before retrieval and answered in place from a 27-entry catalogue (`crates/travsr-cli/src/faq.txt`): what travsr is, how it differs from vector search, how the two indexing passes and the retrieval pipeline work, install and first run, what the graph actually contains, how MCP and the VS Code extension work, the two logs and their event keys, whether code leaves the machine, and where the data lives. A repository-composition question runs `lang list`, an index question runs `status`, and `travsr: <anything>` is an explicit route that resolves before the repository is even located, since a question about travsr is answerable with no index. Matching is against the catalogue's own questions rather than a parallel phrase list, so a new entry is reachable the moment it is written, and it is strict in one direction on purpose: a query the catalogue cannot fully account for goes to retrieval, because a confident wrong answer to a code search is worse than a missed meta question. `what calls install_hook`, `how does the parser work`, `repo_languages` and `NodeId` are pinned as tests that must still reach retrieval. `travsr ask --examples` lists the question shapes travsr can answer, filled in with the most depended-upon real symbols from your own index so every line runs as printed, and `travsr ask --cmds` prints the whole command surface, subcommands included, grouped by what each is for rather than in declaration order. Both lists are checked against clap at test time, so neither can advertise a command that does not exist, which is exactly what #727 was. An abstention now offers the nearest real symbol, the command matching the intent in the wording, and a text search, instead of "try rephrasing".

- **Live per-language progress while cross-file analysis runs (#755).** `travsr init` printed `Finalizing` and then blocked in the Phase B fan-out with nothing on screen, so a JVM cold start on kotlin or scala looked like a hang and users killed the run. A new `PhaseBLiveness` view marks each language at the start and finish of its work item, a heartbeat thread polls it every 500ms, and the CLI renders it on all three surfaces, for example `semantic: kotlin 1m34s . scala 12s (up to 5m00s per external analyzer, JVM startup is slow on first run) 2m 10s`. The ceiling comes from the transport's real handshake-plus-invoke watchdog rather than being restated by hand, and it is quoted only when something currently running is actually bounded: dart, rust, typescript, javascript and python run in-process with no per-language timeout, and telling a native TypeScript pass that it had passed a limit nothing enforces produces exactly the "it is wedged, kill it" conclusion this signal exists to prevent. A work item that panics unwinds past the normal return path, so the mark is released by a drop guard rather than by the tail, and a dead analyzer can never render as still running with a climbing elapsed. `--json` reports per-language `elapsed_s` and `bounded`, with a null `budget_s` when nothing running is bounded.

- **Struct and class fields are addressable in the graph, and field reads are use sites (#757).** Fields were reachable in 2 of 16 languages: Go emitted them, and Swift emitted them unqualified so they collided across types. Go's scheme, `field:Owner.name` contained by the owning type, is now standard across C, C++, C#, Dart, Java, Kotlin, Objective-C, PHP, Rust, Scala, Swift and TypeScript, including C's anonymous `typedef struct`, C++ unions, and Swift and Kotlin enum bodies, which parse under a different grammar node than their classes and were silently dropped by the first version of the capture. Python and Ruby stay out of scope: their fields are runtime assignments with no declaration node to anchor to. A field read (`x.foo`) now surfaces in `find_references` and `travsr references` as a real `path:line` site, carried on a new `ref/field` edge kind rather than `ref/call`, so field use sites are visible without polluting the call graph `get_callers` and `get_blast_radius` traverse; SCIP languages record theirs the same way. Resolution fails closed on ambiguity: a field read carries no crate or type hint, so two distinct types both named `Config` yielding two `field:Config.active` candidates emits nothing rather than fabricating a use site onto each. Measured on this repository: 1338 `ref/field` occurrences, `references field:SqliteStore.conn` returns 159 sites, and no `ref/call` edge targets a field node.

- **Consent-gated unsandboxed analysis on Windows, for the toolchains isolation cannot host (#743).** Java (Gradle) and Scala (sbt) cannot run inside the Windows AppContainer, so they failed inside it with nothing to show for the attempt. They now run with the user's own privileges after an explicit, persistent grant: `travsr lang allow-unsandboxed <language>` (`--revoke` to undo), which states the trade-off and requires an interactive confirmation or `--yes`, and refuses a silent grant when there is neither. The consent is per-language and machine-local, never repo-resident. Without it the language is skipped honestly and says so, rather than producing a silent zero-node run. The unsandboxed child starts from a cleared environment with an OS-essentials allowlist, so `GITHUB_TOKEN`, `AWS_*`, `SSH_*` and `NPM_TOKEN` never reach Gradle or sbt. macOS and Linux are unchanged. Recorded as ADR-017 Amendment A4 with Principal Security Engineer sign-off.

- **Every language states what it needs before it can work (#743).** A `prerequisites` field on the Phase B catalog ("JDK, Maven or Gradle" for java, "Node.js" for typescript, javascript and python, and so on), ground-truthed by reading each analyzer rather than guessed, surfaced through `travsr lang status`, `lang list --json`, the zero-symbols warning in `travsr status`, MCP `get_lang_status`, and the VS Code Languages and Blast Radius panels. It is platform-aware: the Windows Java driver builds Gradle projects only, and a Maven project fails there with an explicit message, so Windows reports "JDK + Gradle" instead of sending a Maven user to install a build tool that then does not work.

- **`travsr lang install rust` no longer requires rustup.** Rust's only route to full cross-file analysis was `rustup component add rust-analyzer`, which stranded Homebrew, distro, standalone and cargo-only CI installs. A GitHub-release fallback downloads a pinned rust-analyzer (a gzipped single binary on macOS and Linux, a zip on Windows), verified against a vendored sha256 before decompression, with a platform that has no vendored hash refused rather than fetched unverified. The daemon's resolver also searches `~/.travsr/bin`, so a stripped PATH still finds it. The fallback lives in the shared install path, so `lang install`, `lang add`, `lang detect` and the VS Code extension all inherit it.

- **`travsr lang detect --yes`** installs every detected language without prompting, for scripts and for the VS Code "Detect and install" button, which previously spawned `lang detect` with no terminal and therefore only printed a list.

- **`travsr embed reindex --rebuild`** re-embeds the whole index from scratch through the sidecar's re-embed mode, for use after switching models when older vectors may be inconsistent with newer ones. It is rejected in combination with `--phase1`: the sidecar clears the model before re-embedding, so a phase-restricted rebuild would delete every vector and refill only the phase 1 tier, silently dropping the phase 2 index from a command that reads as safe.

- **`travsrAutomation`: a release sanity and regression suite, wired into CI (#742).** The beta.1 release pass was done by hand and found four defects, three of which had already shipped in a tagged artifact; doing it by hand again for rc.1 found a fifth. This is that pass as a stdlib-only Python suite with two modes. `--binary` runs the checks against a local build, so a regression is caught before a tag exists rather than after it ships; `--tag` runs them against a published release, covering artifact checksums and cosign signatures across all five targets, build-id identity, first-run behaviour with no daemon, cross-language resolution, graph traversal, fsck, status honesty, the MCP protocol surface over a hand-rolled stdio client, and smoke coverage of every CLI subcommand. SKIP is a first-class outcome listed in the summary, because a check that did not run must never read as one that passed, and every check names the issue it guards, so a failure names the regression rather than only its own wording. `selftest.py` tests the harness itself, needs no travsr binary and no network, and runs on every pull request.

- **The daemon enforces its log-retention caps while it is running (#765).** `prune` ran once in `Daemon::run` and nowhere else, on the reasoning that daily rotation left no window for files to accumulate. The window was the daemon's own uptime: `rolling::daily` opens a file a day and deletes nothing, so a daemon left up for a month held a month of files with neither `MAX_LOG_FILES` (7) nor `LOG_BUDGET_BYTES` (50 MB) applied since boot. Both caps now re-apply when the day rolls, checked on the existing five-minute tick, and a sweep that actually drops files emits `daemon.log_pruned`, so a log directory that shrank says why.

### Changed

- **MSRV raised from Rust 1.75 to 1.88, and the MSRV job now actually enforces it.** The `time` fix above sets the floor: every `time` release carrying it (0.3.46 and later) declares `rust-version = "1.88.0"`, so 1.88 is the lowest version at which the advisory can be closed at all. `tract-onnx` 0.22 (1.85) and the `icu_*` 2.2 chain (1.86) sit below that and are not the binding constraint. `kstring` is pinned back to 2.0.2, because 2.0.3 raised its own requirement to 1.96 and would otherwise have dictated the workspace floor on its own; 2.0.2 needs only 1.73 and reaches the build solely through `liquid` in tract-linalg's build script. The workspace compiles clean on 1.88 with no source changes.

  The job that was supposed to catch all of this never ran. `dtolnay/rust-toolchain@1.75.0` installs 1.75 and makes it the default toolchain, but the repo root carries a `rust-toolchain.toml` pinning `channel = "stable"`, and a directory override outranks the default. So `cargo check --workspace` in the MSRV job resolved to stable on every run and reported success no matter what the lockfile required. Master today cannot build on 1.85, let alone the 1.75 it advertised, and the job was green throughout. The check step now sets `RUSTUP_TOOLCHAIN`, which outranks the override file, so the job fails when the workspace stops building on its declared MSRV. Anyone bumping MSRV must now update `rust-version`, the installed toolchain, and that env value together.

- **Elevated languages no longer ask for approval (#756).** Java, Kotlin, Scala and C# reach the network while indexing and required a per-user approval recorded in `lang.toml` before they could be installed. That gate is removed for local use: the resolver synthesizes the Elevated sandbox policy directly from the catalog, so the runtime isolation policy is byte-for-byte what it was and only the human approval moment is gone. `travsr lang approve` is removed with it, and `lang list --json` reports `needsApproval` as a constant false while keeping the field for older consumers. ADR-017 Amendment A5 records the two honest caveats rather than presenting the change as cosmetic: the `permitted_hosts` allowlist was never enforced by any shipped sandbox backend, and on macOS the Elevated policy already skips `sandbox-exec`, so removing the consent moment is a genuine security delta. Linux keeps bubblewrap filesystem confinement. An index built before this release that recorded `needs_approval` still reports `partial (not run: java)` rather than a false `complete`, and an existing `[[elevated_approvals]]` block is preserved as an opaque round-trip instead of being deleted on the next save.

- **`travsr connect` writes MCP wiring only; the always-on rules file is now opt-in (#746).** The rules block `connect` wrote into `CLAUDE.md`, `AGENTS.md`, `GEMINI.md` and Cursor's `.mdc` is re-read on every turn of every conversation, and it had reached 2270 characters, roughly 567 tokens per turn, competing with the user's own rules for attention. Most of it was a routing table naming which tool answers which kind of question, which the MCP client already sends: `tools/list` against `travsr mcp --stdio` hands the model all 26 tool names and descriptions, about 1245 tokens, before the conversation starts, so that mapping was being paid for twice. What remains is what a tool schema cannot say, 1076 characters, and it ships only behind `travsr connect --rules`. The trade-off is in the flag's help rather than presented as a free win: without the nudge an agent decides for itself whether to query the graph or grep. A block travsr already wrote is still refreshed by a default run, so existing installs are not stranded on the old body, while a `CLAUDE.md` that exists for its own reasons still never acquires one. A test holds the guidance under a 1200-character budget, because nothing made this cost visible before, which is how it grew.

- **One honest vocabulary for language status, and internal jargon out of every surface a user reads (#740).** Language state was computed and worded in four places that drifted: they disagreed (java "disabled" against "active", cpp "tool missing" against "registered"), overstated "built-in" for languages whose analyzer was not present, leaked "Phase B", "SCIP", "LSIF", "sandbox", "corpus", "PPR" and "RefCall", and printed Windows-impossible remedies such as "install bubblewrap". A single `phase_b::status` module now owns it (active, partial, needs approval, unsupported, with one renderer), the duplicate language catalog in travsr-mcp is deleted, and the VS Code panel renders the computed status verbatim instead of re-deriving it from a `builtin` flag. The same sweep reached the MCP tool descriptions (including `get_execution_path`, which described itself as PCST while the search is Dijkstra plus a lambda-corridor), CLI help and `fsck` output, the extension's Context Explorer legend and blast-radius toggle, and the daemon, indexer and plugin-host tracing lines. Remedies are `cfg!`-gated so every platform's string is compiled and checked rather than only the host's, and tests fail if a banned term or a decorative glyph reappears in a rendered line.

- **`travsr lang list` shows what you can act on, and installing a language enables the repo you are standing in.** The PACKAGE column (npm names nothing installs from any more) and the SANDBOX column (`Standard`/`Elevated` internals) are gone, replaced by a THIS REPO column that mirrors the per-repo gate exactly, so a language can no longer read "active" while full analysis is off for the repo in front of you. `travsr lang install <language>` run inside a repo is itself the consent signal for that repo, so it derives the repo identity the way the daemon does and grants the per-repo trust automatically: no `--corpus` flag to remember, no second command, and no untrusted-repo dead end. The gate that protects repos you never opted into is intact. The legacy `npm install -g @travsr-plugin/<lang>` install path is removed and `lang add` now forwards to `install`, so there is one install path. `lang list --json` gains a stable `repoState` tag per language and a `contract` revision per row, and `travsr status` collapses its one-warning-per-language "not enabled for this repository" output into a single line.

- **Every query surface renders one clean node name (#743).** External and unresolved Phase B nodes are synthesized from the raw compiler symbol so their edge has a destination, and those raw names leaked into output as `scip:{path}:semanticdb maven . . com/demo/Greeter#<init>().` or `sdb:com/demo/Main.g.`, cleaned inconsistently or not at all depending on which surface you asked. travsr-core now owns the single canonical renderer, and the graph tree, dot, JSON and candidate views, `get_callers`, `find_references`, `search_symbol`, `get_context`, `ask`, `get_execution_path`, `get_repo_map`, `get_dependencies`, `get_snippets` and `get_graph_json` all route through it. The SCIP symbol is decoded to the spec rather than by splitting on the first colon, so a path containing spaces or a backticked descriptor name survives. Raw identity is deliberately kept where exact identity is the point: the `travsr index` graph dump and the `explain` diagnostics. Matching logic is untouched, since nodes carry both a raw signature and a clean label.

- **`travsr graph --format json` gains `label` and edge endpoints; `travsr references --format json` returns structured JSON (#700).** The JSON graph keeps `signature` raw, so schema_version 1 readers are unaffected, and adds a clean `label` plus `from_id`/`to_id` on edges, so two endpoints whose labels collapse to the same text stay distinguishable. `references --format json` previously wrapped the human-readable envelope body in an `output` string, which was not machine-readable; it now reports symbol, resolved target, candidates, sites, total and truncated, produced by the same resolver and occurrence store the text path uses so the two cannot disagree. `total` is null rather than 0 when no count was taken, so a genuine zero stays distinguishable from an ambiguous symbol. A symbol that resolves to no definition now says "not found", distinct from a resolved symbol with zero recorded uses.

- **Em-dashes are gone from every string a user reads, and a CI gate holds it (#748).** 474 in the first pass and more after, across error messages, help text, log lines and printed output. Not a character swap: the dash was almost always joining a diagnosis to its consequence, so an imperative on the right takes a semicolon and a continuation takes a comma. Three uses are protocol rather than prose and are deliberately kept, marked at their definition and allowlisted in the gate: the `<sig> (<kind>) ... <path>` node header, which `get_snippets` and four parsers inside the VS Code extension split on, the marker line written into a user's git hooks and matched byte-for-byte to recognise travsr's own, and the single-glyph placeholder for an empty cell. Rewriting the first of those broke the round trip during the sweep and was caught by tests on both sides. `.github/scripts/check-em-dash.sh` matches the literal characters and the `\u{2014}` and `\u{2013}` escape spellings, skips comments, and runs on every pull request, which is what caught the en-dash ranges in the MCP tool descriptions and the error strings in the two LSIF emitter packages that the manual sweep never reached.

- **`travsr embed` reports what it measured, not what it projected (#772).** The interactive "Full" CPU choice now resolves to an explicit 100 percent instead of deferring to whatever `embed.capacity` happened to say, the three `embed status` percentages are clamped to 100 while the raw done and total counts stay as they are, and the projected ETA is removed from both `embed status` and the live reindex bar in favour of measured elapsed time. `embed init` with no backend and no terminal now fails naming both ways to answer, instead of printing a menu and exiting 0 having installed nothing, which reads as success in CI; `--yes` installs the recommended model. `embed list` names the config layer that decided which model is active, so it can no longer read as contradicting `embed status`.

- **The embedding sidecar floor is raised to v1.6.0 (RFC-025, ADR-019).** The re-embed mode and the model.toml key-preserving init both need it, and `embed init` now merges onto an existing `model.toml` rather than clobbering keys it does not own, such as a hand-set `macos_engine`. The floor is a single host constant, so a sidecar at or below v1.5.0 is refused for all embedding, background reindexing included, until it is reinstalled. ADR-019 records that blast radius as an accepted trade-off for consistency, with a per-operation split noted as the escape hatch.

### Fixed

- **Unbounded memory in eight places, found by the #736 RCA (#736, #737).** All of them were portable application logic, so the growth reproduced identically on macOS, Linux and Windows. (1) `ParseCache` had no eviction path at all, so every init worker held a full clone of the parsed graph for the whole run; it is now a byte-budgeted FIFO (64 MB) whose insertion order is a `VecDeque`, and a re-insert credits the existing entry's cost before the budget check so a refresh is charged as a delta rather than evicting neighbours to make room for bytes it is about to release. (2) The indexer's dirty-file channel was unbounded, which defeated the 256-slot watcher backpressure while being fed 100k paths per reindex from inside its own consumer; it is now a bounded `sync_channel` and every producer sheds with `try_send`, which never blocks, so the self-feeding path cannot deadlock, and shed events are recovered by the gc-tick head reconcile. Shedding logs in aggregate, at most one warning per 10s with a count, instead of one per event during exactly the burst the bound exists to absorb. (3) Embed hooks spawned a thread per invocation and abandoned it on every 600ms timeout, so a slow or cold sidecar piled them up behind the sidecar mutex without bound; one long-lived `HookWorker` per hook type replaces that, requests carry the caller's deadline so a slow sidecar does not burn its time producing results nobody can receive, a failed spawn leaves the hook unarmed rather than stalling every caller for 600ms forever, and a worker whose handler panicked reports itself once instead of silently returning empty. (4) `QueryCache` gained a 64 MB byte budget beside its 256-entry cap, since values are whole JSON query results that can legitimately reach 256 MiB. (5) The MCP SSE ring buffer gained a per-session 4 MiB byte budget with an RAII in-flight guard, so a client disconnect can no longer leak an rpc-id entry, and an oversized payload is refused outright rather than buffered after draining the ring. (6) The embed supervisor's respawn swapped the new sidecar inside the `Arc` the injected hooks hold, instead of replacing the `Arc` and orphaning every hook on the dead child. (7) The indexer caps child stdout at 512 MiB with kill and reap on overflow, streams LSIF ingest from any `BufRead` so the full dump is never materialised as a `String`, and no longer leaves zombies behind a kill without a wait. (8) Worker and buffer sizing now reads cgroup v2 and v1 CPU quota and memory limits, so a container gets its real limit rather than the host's core count; the CLI bounds the tokio blocking pool at 4x effective cores, and daemon control connections take a 64-permit semaphore before their blocking work.
- **Daemon runaway memory/CPU after a killed `embed reindex` left stale lock state (#735).** Three defects compounded. (1) The daemon's 60s embed tick had no single-flight guard: a tick body still running when the next tick fired simply overlapped it, and in the crash-residue state (`embed_text_model_id` stale after an interrupted regeneration) every overlapping pass re-ran `clear_all_embed_texts` plus a full-repo parse, undoing the others' progress, so passes and their full-corpus buffers accumulated without bound (the reported ~3 GB/min, with no log line because the skip path only ever logged at debug). The tick body is now single-flighted (`EmbedTickGuard`), and the tick uses `MissedTickBehavior::Delay` so a stalled runtime can no longer replay missed ticks as a burst. (2) The reindex no-progress watchdog opened a fresh read-only SQLite connection to embed.db twice per 500ms poll; against the multi-GB `embed.db-wal` a killed reindex leaves behind (its final `wal_checkpoint(TRUNCATE)` never ran, and a read-only connection cannot truncate it), every open paid full WAL recovery and a heap-built wal-index, silently burning a core. The watchdog now holds one lazily-opened connection per reindex run (`ProgressCounter`), paying recovery at most once. (3) `EmbedOpLock::try_acquire` classified EVERY `try_lock_exclusive` failure as contention and rendered it with whatever pid the (possibly stale) `embed.lock.info` contained, so a non-contention lock failure surfaced as "another embed operation is already running (reindex, pid <dead>)" forever. Only the platform's contended error now classifies as contention; other lock failures surface immediately as hard errors naming the real cause. The info file is now advisory only and honestly lifecycle-managed: it is deleted on clean release (leftover metadata is therefore an honest crash signal), logged and replaced when a free lock is acquired over residue from a dead holder, and, when the lock is genuinely held while the recorded pid is dead, the conflict message says the record is stale instead of naming a process that exited days ago. The OS lock remains the single source of truth, so a held lock is never stolen based on recorded-pid liveness (which would race PID reuse), and a dead holder can never wedge future acquisitions (flock/LockFileEx release on process death).
- **Windows dropped every rust-analyzer edge, silently (#738).** The LSIF path normaliser could not relativize rust-analyzer's forward-slash `file://` URIs (`D:/...`) against the daemon's backslash, `\\?\`-extended repo root, so every resolved reference was dropped fail-closed and no type-resolved semantic edge landed on Windows at all. Both operands are now normalised (verbatim and UNC prefixes stripped, separators unified, drive letter lowercased) and matched with a plain case-sensitive prefix strip, so Unix behaviour is byte-for-byte unchanged. The existing tests masked the bug by pre-normalising the root. On this repository the fix takes ref/call edges from 5,993 to 9,954, of which 9,444 are type-resolved. Two contributing defects from the same investigation are fixed with it: the rust-analyzer version probe now requires a successful exit, so a failing rustup proxy shim is no longer read as available, and a run where rust-analyzer executed but zero references survived resolution is now reported as degraded instead of being invisible.

- **`travsr status` reported a healthy index as permanently stale (#741).** `phase_b_commit == last_commit` with `phase_b_dirty = 1` renders as "stale (run travsr init to refresh)". The daemon's semantic pass cleared that flag when it advanced the marker; the init path stamped the marker and left the flag alone. Init's first pass sets the flag (rewriting a file's nodes drops its ref/call edges), init's semantic pass then rebuilds exactly those edges, so by the time the marker was stamped the flag described a degradation that no longer existed, and since every subsequent `travsr init` repeated the sequence, the remediation the message named was the command that reproduced the state. The graph was correct throughout, which made this a status-honesty bug rather than staleness. The message also now names `travsr init --semantic`, because plain `init` defers the semantic pass to the daemon and genuinely cannot clear the flag, so the old advice could not work even after the fix. Clearing is guarded against a concurrent reindex: `init.lock` serialises two inits but does not exclude the watcher, so a save during the semantic pass could set the flag for an edit init never saw and have it cleared anyway, turning an honest `stale` into a silent false `complete`. A counter bumped whenever a reindex marks dirty now decides, and init logs why it left the flag set.

- **`travsr pattern` failed in any repository that had moved since it was indexed, and blamed the regex for it (#747).** `meta.repo_root` is stamped at index time and named wherever the repo lived then, and `find_pattern` handed it to `git -C`, so a moved checkout, a clone that inherited a copied `.travsr/`, a CI mount at a different point or a renamed home directory all failed identically with `fatal: cannot change to ...` followed by advice about POSIX ERE. The database travels with the repository, so its own location cannot go stale the same way: the root is now derived from the database path (requiring the `<repo>/.travsr/graph.db` shape rather than assuming it, so a fixture database opened elsewhere yields nothing instead of a confident wrong root), and the stored value is preferred only while it still resolves and the derived path is not itself a repository. All seven readers of the key go through the resolver, not just `find_pattern`: `get_context`, `get_snippets`, the call-site expansion in `get_callers`, `get_daemon_logs` (which returned nothing at all from a moved repo), the layered config load (which silently fell back to global and env defaults) and the reranker's snippet text (which scored candidates on empty strings). `reindex_files` re-stamps the key as well as `init`, so the stored value self-corrects. The "use --fixed" hint is now conditional on the failure actually being a bad pattern, matched against the messages git really prints on both glibc and BSD, with quoted spans ignored so a repository path cannot trigger it.

- **A language whose analyzer returned definitions but not one reference was reported as a success (#724).** The zero-output warning was widened for native analyzers, which legitimately emit no new definition nodes because they attach edges to existing tree-sitter nodes. That reasoning does not carry to an external analyzer, where nodes, edges, references and unresolved calls all arrive in one response: definitions with no occurrence of any kind means the tool succeeded and dropped every reference, so no call edge can ever come from it. That is what scip-java was doing, and because the SCIP it returned was full of definitions, nothing warned; the run reported success and the graph gained no Java relationships. Those languages now land in their own bucket with their own message, and the warning is persisted as a `no_references:{lang}` class so it reaches `travsr status` and MCP `get_index_status`, not only the inline progress renderer that the default `init` path never prints. The `zero_nodes` and `needs_consent` classes, which had the same silent-`done` gap on the MCP side, are decoded there too.

- **The VS Code Languages panel rendered a stale binary's output as a table of confident wrong answers (#755).** With `travsr.binaryPath` empty the extension resolves whatever is on PATH, which can be an older npm-bundled build whose `lang list --json` rows omit `status`, `statusLine`, `repoState` and `prerequisites`. The panel read all four, so every row came out Semantic=partial, This repo=undefined and Prerequisites=`-` (which is the claim that the analyzer needs nothing), builtins were offered an Install, and nothing said the binary was old, because both builds self-report `1.0.0`. The gate is therefore field presence rather than a version string: the parser returns the rows and a verdict on their shape together so a caller cannot render one without seeing the other, a field counts as missing only when no row carries it (extra fields from a newer binary are never an error, and empty or error output is not evidence of age), and the panel withholds the rows behind one sentence naming the resolved binary and what it failed to report, with Download and Set-binaryPath buttons. Per-cell lookups degrade to "unknown" with a remedy tooltip instead of asserting a default. `lang list --json` also states a contract revision per row so skew is detectable positively, pinned by a test on each side. Two things surfaced while wiring it up: the panel ran `lang list --json` under the 4s timeout shared with the other read-only calls, and that command sweeps PATH per catalog language and takes about 17s on Windows, so it was being killed mid-flight and its partial output parsed as an empty catalog, meaning the panel claimed no analysis tools existed on exactly the machines slow enough to need the list.

- **Seven smaller correctness and honesty defects folded in from the same end-to-end pass (#755).** `lang install --version` reached only the analyzer, so the wrapper came down at latest and a hash-pinned analyzer then failed, leaving a wrapper version the user never asked for; the pin is now decided before any network work. A language whose analyzer never ran left `graph` and `callers` silently empty while `travsr status` said `partial (not run: php)`, so a per-query degraded note now covers exactly the classes `status` downgrades for. The bad-symbol error for `get_execution_path` hedged "source X and/or sink Y" when only one side had failed, and now names the side that failed, without stating why, so a denied symbol and a nonexistent one stay byte-identical. `travsr graph --budget` no longer prints "N more nodes beyond budget" when the budget was too small to render anything, and a seeded `--budget 1` says the budget fits only the queried symbol. A same-file struct and impl collision, where the only advice offered (a `--path` hint) narrows nothing, now points at the exact signature that resolves uniquely and appends a runnable one to each candidate.

- **A fresh TypeScript index left orphan edges that `fsck` could not explain (#755).** The LSIF emitter and tree-sitter disagreed on the identity of a top-level `const` bound to an arrow function: tree-sitter classifies `const shout = (s) => ...` as `fn:shout`, while the emitter computed `var:shout` because the TypeScript AST binds references to the variable declaration. The ingester builds edges to the identity the emitter reports and tree-sitter owns the nodes, so every reference to an arrow-function const became an edge to a node that was never written. The emitter now mirrors tree-sitter's two rules exactly: a top-level declarator whose initializer is an arrow function or function expression is `fn:`, a generator (`function*`) is not, because tree-sitter parses it as a distinct node kind and writes `var:`, and a non-top-level declarator gets no identity at all, since tree-sitter drops locals entirely and any identity for one guarantees an orphan for every reference to it. An ambient `declare const` gets none for the same reason. The fix recovers edges rather than merely satisfying fsck: the formerly orphaned references now land on `fn:shout` and answer `graph --direction callers`.

- **Windows semantic analysis, across five separate failures.** C# produced zero nodes because the daemon's repo root is canonicalized with the `\\?\` extended-length prefix and scip-dotnet feeds it into `System.Uri`, which reads that as a UNC authority and aborts the whole index before `dotnet restore` runs; the prefix is now stripped once for every external analyzer when building the invocation root. The dotnet SDK root is resolved with a PATHEXT-aware lookup that requires an actual `sdk/` directory, since the old PATH scan never matched `dotnet.exe`. scip-java is a coursier polyglot JAR and stays available on Windows, so the installer writes a `.cmd` that runs it through the JVM, and kotlin-language-server gets a `.cmd` targeting its `.bat` launcher instead of a non-runnable shell script. The AppContainer now grants read and execute on toolchain bin directories (never on module or package caches) so a sandboxed analyzer can run the toolchain it shells out to, and on `~/.travsr/kls`, where kotlin-language-server extracts the jars its launcher execs. Occurrence paths that surfaced as `//?/C:/...` in references are normalised in both slash shapes and at the emitter.

- **The graph webview crashed on ordinary repositories, taking every control with it.** Three independent causes. A node kind that collides with an `Object.prototype` member, `constructor` being common in Java, made the kind-to-style lookups return the inherited value instead of the fallback, so cytoscape was handed the `Object` function as a shape and threw inside the render loop, killing zoom, pan, hover and every button at once; lookups are now own-property only, and unknown or prototype-named kinds fall back safely. On a strict-CSP build, `style-src` had no `unsafe-inline`, so cytoscape's inline styles were blocked and its renderer crashed the same way (`script-src` stays nonce-based). And node ids carrying whitespace, backticks, `#` or brackets, which synthesized external-symbol nodes routinely do, broke the cytoscape selector in both query and overview mode; ids are remapped to safe tokens with edge endpoints rewritten through the same map, while display fields and the ids `exportJson` emits stay real. The hover tooltip element the renderer had always read and styled but never created was also added.

- **`travsr init --force` did not actually re-parse (#757).** The graph purge left the per-file content-hash cache intact, so the hash delta skipped every unchanged file and reported "up to date" over an index an older binary had built, which is why newly added field nodes never appeared after an upgrade. `--force` now clears the hash cache so every file re-parses.

- **The embed lock blamed a process that had exited days earlier (#735, #745).** The contention message read `.travsr/embed.lock.info` and named whatever pid it contained, unchecked, and that file is only written on a successful acquire, so a reindex killed mid-run left it naming a process that no longer exists: the daemon logged a conflict against a dead pid once a minute and told the user to stop something that was not there. The recorded pid was never evidence of the holder, since the OS releases the lock when a process dies, and two opens in the same process conflict with each other, so "another operation" was wrong as well as unhelpful. The message now distinguishes the cases it can actually establish and prescribes only actions it can justify, names `lsof`/`fuser` on Unix and `handle.exe` or Resource Monitor on Windows for finding the real holder, and says nothing about liveness on a platform with no safe probe. Supporting fixes: a pid of 0 no longer reads as alive (`kill(0, ...)` addresses the caller's whole process group, so the check trivially succeeded), 0 and values above `i32::MAX` are treated as a corrupt file rather than a stale pid because travsr cannot have written them, the info file is cleared before the lock is released so a long-lived daemon cannot match its own stale record against a lock somebody else now holds, and the retry path logs its own line instead of emitting the settled conflict message up to 50 times while the caller is still waiting.
- **`npm i -g @travsr.com/travsr` failed to extract the binary on Windows.** `ensure-binary.js` ran `tar -xzf <path>` with an absolute Windows path (`C:\...\node_modules\@travsr.com\travsr\bin\travsr-*.tar.gz`), and GNU tar (the `tar` on PATH in a Git-for-Windows shell) parses the colons in it, both the drive letter and the `@travsr.com` package scope, as a `[user@]host:path` remote-tape spec, so it tried to rsh/ssh into the "host" and failed with `Cannot connect to ...: resolve failed` instead of extracting. `v1.0.0-beta.1`'s and `v1.0.0-rc.1`'s Windows smoke-install jobs both hit this at the same step. tar now runs with its working directory set to the destination and relative file names only, which contain no colons; this works identically under GNU tar and bsdtar (macOS's and stock Windows' `tar.exe`, which notably rejects GNU tar's `--force-local` escape hatch, so that flag was not an option).
- **Every release tag would have failed preflight.** The MSRV bump renamed the `ci.yml` job to match, but `release.yml`'s preflight matches required checks by exact string and still listed `MSRV (rust 1.75)`. No check by that name is produced any more, so the loop marked it MISSING and exited 1, failing every tag on a check that could not go green rather than on a real regression. The MSRV bump instructions now name this list, and the `ci.yml` comment says to grep the old version before bumping, and warns that rationale citing the MSRV needs rereading rather than renumbering.

- **The promote path attached the wrong installer, and could publish a release with none at all (#713, #714).** Promotion checked out the dispatch ref, so it attached master's `install.sh` to the promoted release instead of a snapshot of the tag being promoted; the script now comes from `git show "$FROM_TAG:install.sh"`, matching how every other promoted asset is sourced. Separately, `action-gh-release` skips a listed file that does not exist without failing, so promoting a ref that predates `install.sh` would have published a release with no installer and stayed green, which 404s `travsr.com/install.sh` for everyone (it redirects to `releases/latest/download/install.sh`). Three guards now cover it: the extraction step errors with a readable message before the tag is created, `fail_on_unmatched_files` is on for both release steps, and a post-release assertion downloads the published asset and compares the bytes against the installer the run attached, keyed to the release's own tag.

- **Nothing checked the installer pointer users actually hit (#750).** The per-tag assertion proves the release just cut serves the right installer and says nothing about `releases/latest`, which is what `travsr.com/install.sh` redirects to. This repository had already been bitten there: `latest` sat on v0.11.0 while v1.0.0-rc.1 existed, so the installer being served was months older than the newest release, and nothing noticed. Both the publish and promote jobs now resolve `releases/latest`, assert it names the tag this run published, then fetch the installer through the redirect a user actually follows and compare the bytes, gated on stable releases since a prerelease does not move the pointer. The download, the listing and the comparison all sit inside the retry loop, so a CDN lagging for a moment fails the gate no more than a genuinely bad release passes it.

- **OSV Scan had been red for 76 consecutive nightlies, and would have blocked the promotion to stable.** `osv-scanner` exits non-zero on any finding and knows nothing about `deny.toml`, so the three advisories the project had already triaged failed it on input `cargo-deny` reports as clean. Two of them (`paste` and `proc-macro-error2`, both unmaintained notices with no patched release and no runtime attack surface, being compile-time proc-macros) are now recorded in `osv-scanner.toml` with the same reasoning `deny.toml` carries; the third had a fix and was fixed rather than suppressed. The `proc-macro-error2` entry carries an expiry rather than being permanent, because it is a dated build risk rather than a security one, and both files state where they deliberately diverge so the next maintainer does not "fix" an intentional difference. Relying on a scanner going red as the reminder for an expiring ignore is not enough here: four scheduled workflows were chronically red when this was written, so a fifth would have been invisible for the same reason the original failure went unnoticed for two months. `.github/scripts/check-advisory-expiry.sh` now parses the deadlines and runs on every pull request, warning at 60 days and failing at 14. Two silent-skip bugs in the checker itself were found and fixed while testing it, including a date regex using interval expressions that the runner's `awk` does not support, which made it find no deadlines at all and pass.

- **The new fuzz-lockfile audit was passing without checking.** `fuzz/` pins nightly for cargo-fuzz's sanitizer flags, so cargo-deny's crates-index fetch went looking for a `stable` toolchain, did not find it, and gave up with "unable to check for yanked crates" on every crate while still exiting 0. cargo-deny reads only the manifest and lockfile, so the step now pins `RUSTUP_TOOLCHAIN=stable`, matching the root step above it.

### Security

- **Cleared every open dependency advisory that had an upstream fix (RUSTSEC-2026-0009, GHSA-4w2j-m93h-cj5j).** `time` moves 0.3.41 to 0.3.55, closing the RFC 2822 parser stack-exhaustion DoS. The blocker was not `time` itself but `tract-linalg` 0.21.17, whose build script declared `time = ">=0.3.23, <0.3.42"`; because Cargo unifies a package to a single version across normal and build dependency graphs, that build-only ceiling also held `tracing-appender`'s runtime copy below the fix. `tract-onnx` therefore moves 0.21 to 0.22.3, which relaxes the bound to `^0.3.23`. The new floor is `0.22.2`, not `0.22.0`: RUSTSEC-2026-0217 (integer overflow in `tract_nnef::tensors::read_tensor` giving an out-of-bounds read on model load) is unpatched in 0.22.0 and 0.22.1, so a plain `^0.22` would have reintroduced the very advisory the earlier 0.21.17 pin existed to escape. Separately, `quinn-proto` moves 0.11.14 to 0.11.17 in `fuzz/Cargo.lock`, closing a remotely triggerable memory exhaustion via unbounded out-of-order stream reassembly; the root lockfile was already on the patched 0.11.15.
- **`fuzz/Cargo.lock` is now audited in CI.** `fuzz/` is a deliberately separate workspace (isolated so `cargo-fuzz` can use nightly) with its own lockfile, and the `cargo-deny` job only ever ran against the root manifest, leaving that entire dependency graph unscanned. That gap is how the vulnerable `quinn-proto` above went unnoticed while the root lockfile was already patched. A second `cargo-deny` step now runs with `--manifest-path fuzz/Cargo.toml`, reusing the root `deny.toml`. It checks advisories only, since the fuzz package is unpublished and carries no `license` field. Note that `cargo-deny` alone would not have caught this one: the advisory has no RUSTSEC ID and lives only in the GitHub Advisory Database, so Dependabot remains a necessary second source.
- **`h2` 0.4.14 to 0.4.16 (RUSTSEC-2026-0258).** It accepts and queues empty DATA frames without limit, so an unbounded number can accumulate when streams are not drained, ending in unbounded memory use or a panic on overflow. Low severity, and it reaches the workspace only transitively, through hyper under axum, reqwest and tonic. Lock-only change.

- **The Windows unsandboxed analysis path cannot see the daemon's secrets.** The consent-gated plain child added for Java and Scala starts from a cleared environment with an OS-essentials allowlist, so `GITHUB_TOKEN`, `AWS_*`, `SSH_*` and `NPM_TOKEN` never reach Gradle or sbt. Separately, Scala's repo-root write grant is narrowed to `target/`, `project/target/` and the generated `.travsr-semanticdb.sbt`, with the repo root staying read-only under both bubblewrap and Seatbelt; a Linux security test asserts that a write outside those subpaths is still denied.

- **Three supply-chain and injection gaps in the new release-check harness, found in review before it ever gated a release (#742).** Its archive extraction validated member names but not link targets, so a symlink member pointing at `../../../etc/passwd` passed the check and was created; it now extracts with the data filter, with a hand-rolled name and linkname validation for interpreters older than 3.12. `ci.yml` interpolated `${{ }}` dispatch inputs directly into bash in a job holding a repository token, so a tag of the form `x"; curl ... | sh; #` would have executed as script; every such value is now bound through `env:` and the tag is validated against a git-ref character set before use. And the cosign gate accepted signatures the installer itself would reject: it matched any workflow in the repository on any ref, while `install.sh` and `release.yml` both pin the workflow and the tag ref, so a suite reporting the supply chain as verified was testing something weaker than what users run. The identity is now read out of `install.sh` at runtime and compared, so a tag-grammar change cannot leave this copy behind, and the loop iterates the tarballs rather than the signature bundles, so an artifact that was never signed fails instead of simply not appearing in the list.

### VS Code extension (vscode-v0.11.0)

Full detail in [packages/travsr-vscode/CHANGELOG.md](packages/travsr-vscode/CHANGELOG.md).

- **A chosen active repository for multi-repo workspaces.** With several git repos open, a multi-root workspace or one folder holding siblings, the Languages panel always targeted the first workspace folder, which was wrong or ambiguous and could not see sibling repos nested inside a single folder. Repos are now discovered through the built-in Git extension, the target is picked once and remembered per workspace, and it is shown in a clickable status-bar item, so `lang install`, `lang detect` and `init` all run where you meant them to. Adds the `Travsr: Select Repository` command.
- **The Languages panel tells the truth about what can run here.** Every CLI status is rendered instead of collapsing to "partial": a platform-unsupported language gets a disabled "Not available on <OS>" cell and never an install button, a consent-gated one gets a single "Allow and enable" action, and the Prerequisites column names the tool a language actually needs. The "Detect and install" button installs (it previously spawned a command with no terminal and only printed a list), install and init run under a cancellable progress notification with no wall-clock kill, and a non-zero exit is reported as an error instead of a false success.
- **The daemon log in the stats panel.** It read only the newest rotated file, so shortly after 00:00 UTC "the last 500 lines" was a handful of lines and the rest of the answer sat in yesterday's file, which reads as a daemon that logged almost nothing. A File control now lists the rotated files newest first, labelled with the day and size, and reads the one you pick. An `Auto` control refreshes on a chosen interval (off, 5s, 15s, 30s, 60s, off by default) by swapping only the log rows, so the filter box, severity chip, toggles, selects and scroll position all survive a tick. The `Follow` checkbox it replaces never worked: its timer lived in the document that each refresh replaced, so it polled exactly once.
- **The panels follow the editor theme, not the desktop appearance.** Both webviews and `media/graph.css` put their light palette behind `prefers-color-scheme`, which inside an Electron window resolves from the OS. A light desktop with a dark VS Code theme therefore rendered a linen panel inside a dark editor, and no theme change could fix it, because the theme was never the input. They now key on the theme kind VS Code stamps on the webview body, which is authoritative and updated live, so a theme change repaints without a reload.
- **The graph webview no longer dies on ordinary repositories:** a node kind colliding with an `Object.prototype` member (`constructor`, common in Java), a strict-CSP build blocking cytoscape's inline styles, and node ids carrying whitespace, backticks or brackets each crashed the renderer outright, taking zoom, pan, hover and every button with it.
- **Installs land where they should.** The panel passed `--corpus <folder-basename>` on install while the daemon keys the per-repo gate on the git-remote-derived identity, so the grant landed on a key nothing matched and the repo still read as untrusted after installing through the extension. The guess is gone; the CLI is run with the target repo as its working directory and derives it the same way the terminal does.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.0.0-rc.1...v1.0.0-beta.2

---

## v1.0.0-rc.1 - 2026-08-16

> First 1.0 release candidate. Install with `npm i -g @travsr.com/travsr@rc` or
> `sh -s -- --version v1.0.0-rc.1` via the shell installer. Promotion to
> `latest` republishes this exact signed artifact unchanged; see
> [Release channels](README.md#release-channels).

### Fixed

- **Phase B "produced no symbols" false warning on native languages, and two more beta smoke-test defects (#724, #726, #727).** The zero-node warning was gated on `nodes.is_empty()`, so native Phase B analyzers (Rust, TypeScript, Python) that attach `ref`/`call` edges onto existing Phase A nodes without emitting new definition nodes were reported as broken even though their call graphs were fully queryable. A language now counts as having produced nothing only when nodes, edges, refs, unresolved calls, and positional refs are all empty; the genuine all-zero case (e.g. `scip-ruby` invoked without an input path) still fires. `find_references`'s "available in ~2 minutes" promise, which never resolves without a running daemon, is now backed by a single shared `phase_b_pending_json` helper used by every tool that waits on Phase B (`find_references`, `get_callers`, `get_execution_path`), so the same false ETA cannot resurface on one tool while fixed on another. `travsr lang status` was added as a visible alias of `lang list`, matching every other area's `status` convention (`travsr status`, `daemon status`, `embed status`, `rerank status`) and the project's own docs, which already told agents to run it.
- **Java Phase B silently fails on stock macOS bash (#724).** scip-java's generated `javac` wrapper expands empty arrays under `set -u`, which bash 3.2 (macOS's default `/bin/bash`) treats as an unbound-variable error but bash 4.4+ does not. The Maven compile failed, scip-java exited 1, and Java Phase B produced no call edges, surfacing only as the generic "produced no symbols" warning with no hint at the real cause. When that warning fires for Java on macOS with an old resolved `bash`, `travsr init` and `travsr status` now append the actual cause and fix (`brew install bash`, ahead of `/bin/bash` on PATH).
- **`--version` and the daemon's telemetry both dropped the prerelease suffix (#728).** v1.0.0-beta.1's binary reported `travsr 1.0.0`, indistinguishable from stable 1.0.0 or from a later beta, and daemon session-start logs carried the same ambiguity. `crates/travsr-cli/Cargo.toml` stays pinned to the base version, since `verify-version` in the release workflow ties the tag base to that file, so the release job now exports the full tag as `TRAVSR_RELEASE_VERSION` and the CLI reads it via `option_env!`, falling back to the crate version when unset (local and development builds are unchanged). The injected build id is `<tag base>+<short commit>`, not the raw channel name: promotion republishes the exact same signed bits under a new tag (beta.1 to rc.1 to stable), so baking the channel name in would leave a promoted stable release reporting itself as `1.0.0-beta.1` forever. The base survives promotion unchanged and the commit identifies the actual build.
- **`npm i -g @travsr.com/travsr` could report success on Windows and still leave `travsr` unusable.** The postinstall script (which downloads the native binary) silently did not run on the Windows smoke-install runner, and `bin/travsr.js` dead-ended with "binary not found. Run npm install...". The download/verify/extract logic is now shared between postinstall and a runtime fallback in `bin/travsr.js`, which downloads the binary on first invocation if it is missing, recovering regardless of why postinstall did not run (`--ignore-scripts`, an `allow-scripts` gate, or a flaky network mid-install).

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v1.0.0-beta.1...v1.0.0-rc.1

---

## v1.0.0-beta.1 - 2026-08-16

> First 1.0 beta. Install with `npm i -g @travsr.com/travsr@beta` or
> `sh -s -- --version v1.0.0-beta.1` via the shell installer. Promotion to
> `rc` and `latest` republishes these exact signed artifacts unchanged; see
> [Release channels](README.md#release-channels).

### Added

- **`travsr connect`: auto-wire AI coding tools to the Travsr MCP server (RFC-018, #292).** `travsr init` now detects installed AI coding tools, Claude Code, Cursor, VS Code Copilot, Gemini CLI, Antigravity, Codex, Windsurf, and Zed, and for each one registers the `travsr mcp --stdio` server plus an always-on rules file telling the agent to query Travsr before grep or a raw file read (run standalone as `travsr connect`, or skip it with `travsr init --no-connect`). Generated files are local and git-ignored by default, since a committed MCP server definition is an RCE-on-clone vector, and the server command is the bare `travsr` on PATH rather than an absolute path that would leak a username. Writes are strict-JSON-or-skip: an existing hand-authored config that doesn't parse as the expected shape is left untouched instead of clobbered, and markdown rules files use a single balanced managed block so re-running is idempotent. `--tool <id>` scopes to one tool, `--print` previews without writing, `--remove` undoes a previous run, and `--commit` opts into committing the generated files instead of git-ignoring them. The bundled AI-tool prompt was also rewritten MCP-first (a question-to-tool table, an explicit "always pass repo" section, and edge kinds pulled from the real `EdgeKind` enum) after it was found still steering agents toward a four-command CLI-only world and away from `find_references`.
- **Beta / RC / stable release channels (#480).** `.github/workflows/release.yml` now maps tags `v<version>-beta.N` -> `v<version>-rc.N` -> `v<version>` to npm dist-tags `beta` / `rc` / `latest`. `crates/travsr-cli/Cargo.toml` and `packages/travsr-npm/package.json` stay pinned to the plain stable version for the whole train, so all three channels ship byte-identical binaries; promotion is a `workflow_dispatch` that republishes the already-signed beta/rc artifact rather than rebuilding. A `verify-version` gate ties the pushed tag to the committed `travsr-cli`/npm version, a preflight gate requires green CI on the exact tagged commit, fuzz/OSV/accuracy/AB-eval gates run as `workflow_call` promotion checks, and a post-publish smoke-install job installs from the channel's dist-tag across all four target OSes. `rc -> stable` requires a human approval on the `release` GitHub Environment. This release is the first to ship through it.
- **Cross-encoder relevance reranker (RFC-021, #460).** A new `travsr-rerank` crate runs an in-process fp16 MiniLM-L-6-v2 cross-encoder (via `tract`) that reranks graph-retrieved candidates against the query text before `get_context`/`ask` classify confidence, fixing a "confident salad" failure mode where an off-topic natural-language query whose words happened to collide with real symbol names (e.g. "delete all user accounts" hitting `SqliteStore::delete_file` or a Rust `Drop` impl) returned STRONG-confidence, entirely irrelevant results. A rarity-based exact-anchor bypass keeps genuine symbol lookups deterministic and untouched by the reranker. The daemon auto-fetches the model on start unless `TRAVSR_NO_RERANK` is set (or only the auto-fetch is skipped via `TRAVSR_NO_RERANK_AUTOFETCH`, leaving a manually-installed model active); `travsr rerank install`/`travsr rerank status` manage it directly. The path is fail-open end to end: a missing model, a panic, or a time/token budget overrun falls back to unreranked results rather than failing the query. A per-candidate character cap keeps cost repo-agnostic after a cross-repo Kubernetes (262k nodes) run surfaced a batch-padding cost blowup on long Go snippets.
- **Documentation-prose retrieval lane (RFC-023, #376).** Markdown files are now parsed as first-class graph nodes (heading-scoped chunks with front-matter title extraction, fence elision, and slugified anchors) rather than skipped, so ADRs, RFCs, and design docs become embeddable, FTS-indexed, and RBAC-filtered like code. `get_context`, `ask`, and the `find_references`/`find_pattern` doc lane can now surface the *rationale* behind code, not just the code itself (later turned on by default, see Changed). A built-in exclusion list (CHANGELOGs, templates, vendored app bundles) keeps noise out, overridable via `TRAVSR_DOCS_EXCLUDE`.
- **`search_symbol` exact-match mode (#453, #676).** `search_symbol` accepts a `mode: "exact"` argument to return only exact name matches instead of substring matches, cutting result noise on common short names.
- **Embedding lifecycle commands made real: `travsr embed switch`, `gc`, `reconfigure`, `calibrate` (#524, #481-#483).** `embed switch` now actually writes the repo's `.travsr/embed.toml` by default (`--global` for the machine-wide default) instead of only updating in-memory state, and reports the inactive-vector cost of the switch; `embed status`/`embed list` no longer disagree about which model is active. `embed gc` reclaims `embed.db` rows and HNSW index files held by inactive models, dry-run by default, with `--apply` to actually delete and `--keep <model>` to retain specific ones. `embed reconfigure` changes the reindex worker budget/priority on a running or paused reindex and applies it immediately by cancelling and respawning from partial progress, no re-embedding. `embed calibrate` re-measures the model-relative semantic floors on an existing index without a re-embed. A new cross-process `EmbedOpLock` (a non-blocking flock on `.travsr/embed.lock`) replaces two separate ad-hoc lock acquisitions that could otherwise self-deadlock when the CLI and the daemon's automatic reindex trigger overlapped.
- **VS Code diagnostics overlay plane + `travsr daemon lsp` (#688).** The daemon now holds a "leased" view of live LSP diagnostics reported by the VS Code extension: reports are keyed by editor session (so two windows on one repo don't overwrite each other's view), carry a lease that expires if the window stops renewing or closes, and are sent per-file so the payload scales with breakage rather than repo size. This is a plane beside the graph, never merged into it, since diagnostics depend on which extensions are installed and on unsaved buffer contents and can never be reproduced from the repository alone. `travsr daemon lsp` shows the last overlay the daemon received, answering "is the editor extension actually reaching the daemon, and what did it last see." The VS Code panel gained a JSON log view, a searchable daemon-log tail, and a colour-coded activity feed for what changed.
- **Native Python Phase B semantic indexing (#709).** Python joins Rust and TypeScript with native call-edge extraction that needs no external SCIP tool, plus fuzzy occurrence matching and stricter typo correction in the resolver.
- **Structured daemon logging + `travsr daemon logs` (#347, #348).** The daemon now writes JSON Lines to `.travsr/daemon.log` with stable event keys, correlated by request ID and tagged by repo, instead of free-form prose lines that didn't reconcile with the log file naming the code actually used (`daemon.log.<DATE>`, not `daemon.log`). `travsr daemon logs [-f] [--lines N] [--repo <name>] [--json]` reads the file directly, so it works after a crash without a running daemon, follows rotation with `-f`, and can filter to one repo when several share a log.
- **`curl | sh` one-line installer (#691).** `curl -fsSL https://travsr.com/install.sh | sh` installs the travsr CLI without Node, with `sh -s -- --system` to install to `/usr/local/bin` instead of the default `~/.local/bin`, and `sh -s -- --version v0.11.0` to install a specific release instead of latest stable. SHA256 verification against the release `SHA256SUMS` is mandatory on every install with no bypass; the cosign signature is verified when cosign is on `PATH`, and verification failure aborts the install (unlike the npm postinstall path, which falls back to SHA256-only). Supports Linux, macOS, and Alpine/musl; no Windows build is offered. The script's target map is guarded in CI by `.github/scripts/check-target-maps.mjs` alongside the release build matrix and the two existing installer target maps. The hosted URLs (`travsr.com/install.sh` and the GitHub Releases fallback) go live with this release; the `travsr.com` redirect follows as a separate change.
- **`TRAVSR_EMBED_ACCEL`: install a GPU-accelerated embedding sidecar.** `travsr embed init` installs a CPU-only sidecar by default, which works everywhere with nothing to set up. Set `TRAVSR_EMBED_ACCEL` to `auto` (accelerated only where it needs no host setup, currently DirectML on Windows x86_64), `directml` (Windows x86_64; any DX12 GPU, so Intel, AMD or NVIDIA), or `cuda` (Linux x86_64 + NVIDIA; needs a host CUDA runtime, cuDNN and glibc 2.38+). `auto` never selects CUDA, because that build depends on host libraries the installer cannot verify, and choosing it for someone without them would trade a working CPU install for a broken GPU one. Accelerated builds also install the ONNX Runtime libraries they load, each verified against its own checksum. Setting the variable on a machine that already has a CPU-only sidecar reinstalls it, rather than reporting "ready" and silently keeping the CPU build. A wrong guess costs speed, not function: if the GPU turns out to be unusable at run time the sidecar logs why and falls back to its CPU engine. macOS needs none of this, its default sidecar already uses CoreML.
- The embed catalog's `arch` is now written into the sidecar's `model.toml` as `family`, so the sidecar can pick an engine that is actually able to execute the model's architecture. Previously every model reached the sidecar untagged and defaulted to `bert`, harmless for the five bundled entries, all of which are BERT, and wrong for the first non-BERT model added, which would have been handed to an engine that cannot load its graph.
- `travsr embed init` now refuses a model whose architecture the installed sidecar cannot run, and does so before downloading model files (which reach 1.3 GB) rather than failing partway through a later background reindex.
- **Read-only MCP observability tools (#636): `get_index_status`, `get_daemon_logs`, `get_graph_health`.** `get_index_status` reports schema version, indexed-vs-HEAD staleness, node/edge counts, Phase A/Phase B state (including per-language failed/unavailable/done), and semantic (embeddings/rerank) readiness. `get_daemon_logs` returns recent daemon log entries, parsed and severity-filtered, with home paths and credential-shaped substrings best-effort redacted. `get_graph_health` returns the report-only half of `travsr fsck`: ghost paths, orphan edges, and lexical-index parity, never mutating. All three are strictly read-only, never write `.travsr/daemon.lock`, and never aggregate across repos in global mode (supply `repo` when more than one repo is registered). `get_daemon_logs.source` is always a JSON array (it lists the log files that actually contributed the returned entries), and `get_index_status.phase_b.languages` reports `unavailable`, with an actionable detail, for a language whose sources are present but whose analyzer is not installed or registered for this repo, so `phase_b.state` always reaches a terminal value.

### Fixed

- **`find_references`/`graph`'s `--path` hint only matched a filename suffix (#647, #719).** A directory prefix (`crates/travsr-retrieval`) or an interior fragment (`retrieval`) matched nothing and returned a bare empty result, indistinguishable from a genuine zero-references answer, the same misleading abstention the rest of `find_references` was already hardened against (#299, #450). A shared `path_hint_matches` now accepts whole-path, `/hint` suffix, `hint/` prefix, `/hint/` segment, and bare-word substring forms (the dot check keeps the existing filename boundary guard, so `tools.rs` never bleeds into `mytools.rs`), and `find_references` re-resolves without the hint and reports where a symbol actually is defined when a path hint filters out every match instead of returning nothing.
- **Method-call receiver-type resolution to fix bare-leaf collisions (#529).** Method calls (`recv.method()`) previously resolved to a target purely by unique leaf name, so unrelated methods sharing a name (e.g. `Session::filter` vs. `Iterator::filter`) collided into false `ref/call` edges. The extractor now recovers the receiver's type where syntactically possible (`self`, or a local `let`/parameter binding, peeling references and one `Option`/`Arc`/`Box`/`Rc` layer) and resolves to an exact `fn:T.method` match, to nothing when the receiver type is not in the graph, or falls through to the prior unique-leaf behavior when the type exists but lacks the method. Measured on this repo: false edges into unique-leaf qualified methods dropped from 222 to 181 with a +236 call-site recall win, with zero regressions on the Kubernetes (Go) control graph. A related multi-language pass (N1-N7) qualified config-driven and Java methods as `method:Type.name` with containment edges, migrated Rust methods from `fn:Type.method` to `method:Type.method`, resolved Rust default trait methods, distinguished C#/PHP/Swift struct-vs-class-vs-enum-vs-actor kinds, emitted Go struct fields and C/C++ macros as their own node kinds, and captured Ruby `require`/`require_relative` and TypeScript/JS ES + CommonJS imports as real dependency edges (the latter had none at all: `require()` matched no import query, so CommonJS files contributed nothing for blast radius to traverse).
- **MCP tool correctness: several tools returned a confident-looking wrong or empty answer instead of an error.** `find_pattern` shelled out to `git grep`, invisible to untracked files and anything the graph's own walker indexed that git had not (#448, #600). `get_execution_path` relayed its source-rooted BFS fallback as if it were a real path when source and sink were disconnected, and returned a bare empty envelope on an unresolved endpoint, both read as authoritative "no path exists" answers instead of "could not determine" (#620, #628). `get_graph_json` promoted every bare-name substring match to a hop-0 root instead of resolving exact-first like `get_callers`/`find_references` already did, flooding subgraphs with unrelated symbols (#618, #626). `get_dependencies(file=...)` returned an empty envelope with no hint when passed a symbol name instead of a file path, reading as "this file has no dependencies" (#619, #627). `get_blast_radius` was one-hop instead of transitive for every Phase-2 language (Ruby, Go, Java, Kotlin, Scala, PHP, C#, C/C++, Swift, Dart, Objective-C): the BFS continuation was dead code because Phase 1's queue had already drained before Phase 2 ran (#613, #616). `travsr fsck` reported a clean graph while `ref/call` edges were actually orphaned, since the report path only computed the ghost-node set and the only orphan-detection logic was DELETE-only and gated behind `--fix` (#580, #635); a HEAD-drift reconcile could also leave ghost nodes behind entirely when a deleted file fell outside the tracked-at-HEAD set it re-scanned (#645), and `find_references`/`get_dependencies`/`get_graph_json` now all carry the same HEAD-mismatch note the call-graph tools already had, so a drifted checkout (a linked worktree, or an unreconciled HEAD move) gets a signal instead of confident stale `path:line` output (#661). Symbol ambiguity resolution undercounted results whenever a query returned exactly the display-truncation limit, silently suppressing the "more results exist" notice (#565, #625).
- **`get_repo_map` reworked into a ranked orientation map (#632).** Previously an alphabetical, size-guillotined file dump; now an adaptive directory rollup (splitting large subtrees while keeping small ones whole) ranked by actual dependents, resolved from the two-hop import chain plus `ref/call` edges rather than a manifest or per-language parse, so it stays language-agnostic and stops silently truncating.
- **RFC-022 conceptual retrieval over-abstention (#462, #463, #472, #475).** A conceptual natural-language query could return ~62% off-topic nodes as near-zero-score budget filler; `get_context` now drops structural noise (CI/workflow package nodes, bare file nodes) from the final candidate list and raised its relevance floor from 0.01 to 0.03 (chosen on a richness sweep: this cut removes ~82% off-topic nodes without thinning genuine multi-concept answers), while four separate uncalibrated stages in the seed-selection cascade that were discarding a correctly-ranked top embedding match are now gated on one shared, model-relative recall floor. Swift/Objective-C `find_references`/`get_callers` also stopped missing real matches (#449, #475).
- **CLI/UX polish batch, UX-001 through UX-023 (#707).** Selected fixes from a manual hand-testing pass: `init` nudges to install a language analyzer only for languages that actually need one (excluding built-ins) and suppresses the tip on a no-op re-run; unsandboxed rust-analyzer opt-in and sandbox-unavailable notices downgraded from ERROR to WARN so they stop reading as failures; `init --force` (alias `--rebuild`) added to purge and fully rebuild instead of skipping unchanged files; `init` now reconciles deleted files on every run so ghost nodes are swept without a separate `fsck`; `travsr ask`'s cold-path docs note only fires on a grounded result; `travsr config unset <key> [--repo]` added; and CLI output for `find_pattern` results is no longer HTML-entity escaped.
- **Phase B resilience and status honesty: one crashing sidecar no longer poisons the whole repo (#712).** A single language sidecar that crashed (e.g. the Objective-C libclang dyld crash on a machine without the build host's Xcode path) left `phase_b_commit` pinned behind HEAD forever, so the daemon re-ran Phase B on a loop, `travsr status` reported `semantic: not run` for the whole repo, and `get_callers` / `find_references` warned "building in the background, references available in ~2 minutes" indefinitely, even for languages that had already finished. Phase B now advances the completion marker whenever any language produced results: the healthy languages are complete and queryable at HEAD, the crashed one is recorded, and the loop settles instead of retrying a persistently broken sidecar. `travsr status` reports `partial (crashed: <lang>)` rather than a flat `complete` that contradicts the per-language reality. A language whose analyzer ran but produced zero nodes over its source files (a silent build-free failure, e.g. scip-ruby invoked without an input path) is now surfaced as a warning instead of a zero-node "success", and `write_phase_b_batch` drops edges whose endpoints do not exist so an incomplete sidecar result never leaves the orphan half-edges `travsr fsck` used to flag. `travsr status` reports the actual installed scip-java version (recorded at install time in a `<bin>.version` file) rather than the coursier launcher's meaningless `0.0.0`, and the crash-retry hint points at the working force path (`travsr init --semantic --force`). The MCP server reports its real version in `serverInfo.version` (the crate was pinned to the stale workspace `0.7.0`), `get_lang_status` no longer tells the user to install an analyzer that is already active, and the catalog's scip-ruby fallback uses the correct `--index-file` flag with a positional input path. A macOS end-to-end pass on fastlane extended this: scip-ruby class methods (encoded by Sorbet as the singleton class `<Class:X>`) now unify onto their tree-sitter node instead of orphaning a duplicate that stole the call edges, so `find_references` on a Ruby class method resolves its callers again; the Objective-C sandbox grants libclang the `/Library` read it needs beyond `/Library/Developer`, without which every translation unit failed and the emitter returned an empty index; Phase B sidecar stderr is drained into a bounded ring and logged on crash or a zero-node invoke so a silent analyzer failure is diagnosable instead of swallowed; the "no orphan edges" guarantee is now a store invariant enforced at the Phase A staging-flush promotion as well, closing a dangling tree-sitter `defines` edge from an un-emitted container; `travsr lang install <lang> --reinstall` re-runs the underlying SCIP tool download (not just the wrapper) so the recorded scip-java version is actually refreshed; the embeddings activation tip gates on the repository's active backend rather than the global one; and `travsr init` distinguishes languages that produced symbols from those that ran but produced none, instead of calling both "enabled".
- **`travsr lang install` offered wrappers no travsr-lang release ever shipped (#588).** Every language ended in a raw `404 Not Found` on Windows: `current_target()` returned `x86_64-pc-windows-msvc`, the installer built an asset name from it, and the release matrix had no Windows leg, so `travsr init` offered an interactive setup that could not succeed. The cause was treating a target triple as proof a build existed for it, so two independent questions are now answered separately: what an asset is *named* (the `.exe` rule, which also fixes the missing suffix) and whether a published release actually *contains* it (`WRAPPER_RELEASE_TARGETS` / `MACOS_ONLY_WRAPPERS`). A target travsr does not ship for is refused before any network call, with `travsr lang list`, `travsr lang detect` and `travsr init` reporting "not available on `<target>` yet" and the manual path, instead of printing an install command that cannot work. `travsr lang list --json` gains `availableOnThisPlatform` / `unavailableTarget` so extensions can tell "run the install" from "no build exists". The same gate covers `travsr-lang-objectivec` on Linux, which 404'd for the identical reason and had gone unnoticed. travsr-lang v0.4.0 has since published the Windows wrappers, so `x86_64-pc-windows-msvc` is now a claimed target and Phase B installs on Windows for every language except `objectivec`, which remains Apple-only by design. Languages whose *underlying* analyzer has no Windows build (`scip-clang` for C/C++, `scip-ruby`, and the Swift and Dart index emitters) install the wrapper and report the analyzer as missing, rather than claiming call analysis they cannot perform. A release that genuinely lacks an asset reports the version and platform rather than a bare URL, missing binary and missing checksum stay distinct, and the PATH hint printed after an install uses PowerShell/`setx` on Windows instead of `export`/`~/.zshrc`. A weekly `lang-release-drift` workflow compares every asset name the installer would request against the live travsr-lang release inventory, so the two repos cannot drift apart silently again.
- **Ruby `require` vs `require_relative` false-positive blast radius (#614).** The Ruby analyzer now records which keyword produced an import, emitting `import:gem:<spec>` for a load-path `require` (gem/stdlib/in-repo lib) and `import:<spec>` for an importer-relative `require_relative`, instead of both collapsing to the same signature. `RubyResolver` only resolves the `require_relative` form, so a gem/stdlib `require 'json'` no longer false-matches an unrelated local `json.rb`. Existing indexes need a re-index to clear stale Ruby gem-require false positives.
- **Windows hardening batch (#495, #497, #498-#507).** Twelve Windows issues fixed across the daemon lifecycle (named-pipe response delivery, console detachment, duplicate-daemon startup guard), the plugin sandbox (AppContainer capability-pointer UB, toolchain env forwarding, core-count-scaled Job Object CPU cap, idempotent ACL grants), tool resolution (PATHEXT-aware executable lookup, npm/zip installs), binary upgrades while the daemon runs, and the VS Code extension (PATH auto-detect, honest Windows ARM messaging, validated MCP config export).
- **Windows upgrade note: autostart task migration.** The Task Scheduler auto-start task name now derives from a hash that is stable across travsr builds; previously it changed with every toolchain upgrade, so `travsr daemon stop` could not remove tasks registered by older builds. Tasks registered **before** this change keep their old names and cannot be found by the new scheme: after upgrading, remove them once manually, list with `schtasks /query /fo list | findstr Travsr`, then `schtasks /delete /tn "<name>" /f` for any stale entry. Tasks registered by this version onward are removed by `travsr daemon stop` as normal.

### Changed

- **Documentation-prose retrieval (#376) is on by default (#519).** `get_context`, `ask`, and `find_references`/`find_pattern`'s doc lane now search Markdown documentation (ADRs, RFCs, plans) alongside code by default, surfacing rationale and design docs relevant to a query. All five docs-lane accuracy/regression gates are green on both bench repos (travsr and kubernetes) against merged code. This is an egress change as well as a retrieval-quality one: doc results put Markdown file paths and humanized heading trails (`path § Heading Trail:line-range`, never prose bodies) into an agent's context with no opt-in, and the Markdown exclusion list is quality-driven (`changelog`, `license`, `generated/`), not sensitivity-driven, so `SECURITY.md`, `docs/runbooks/*.md` and internal architecture docs are all in scope. That text is author-controlled, so a vendored dependency's README or an untrusted PR branch can now reach the model by default where it previously needed an explicit opt-in. Turn it off with `travsr config set docs.enabled false`.

### Security

- **`opentelemetry` bumped 0.24 -> 0.32/0.33 line (CVE-2026-48504).** `opentelemetry_sdk` 0.24.1's `BaggagePropagator` did not enforce W3C Baggage size limits before parsing an inbound baggage header, letting an oversized attacker-controlled header cause excessive CPU work and short-lived heap allocations (DoS) (#508).
- **`tract-nnef` bumped to 0.21.16 and `tract-onnx` to 0.21.17 (#494), `crossbeam-epoch` bumped to 0.9.20 (#493), `quinn-proto` bumped to 0.11.15 (#485).** Routine CVE-advisory dependency bumps surfaced by the nightly OSV scan and `cargo-deny`.

### Removed

- **Kùzu storage backend dropped (#457).** The optional, feature-gated Kùzu backend (`--features kuzu`), the `travsr migrate --to kuzu` command and its SQLite→Kùzu migration + integrity manifest, the SQLite/Kùzu parity harness, the nightly Kùzu CI workflow, and the `kuzu` dependency have all been removed. SQLite+WAL is the storage backend for both MVP and production; RocksDB remains a possible future hyperscale backend. See `docs/adrs/ADR-018-drop-kuzu-backend.md`.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.11.0...v1.0.0-beta.1

---

## v0.11.0 - 2026-07-12

### travsr binary

- **`find_references` and `find_pattern` MCP tools.** All-language occurrence search over the graph: locate every use of a symbol, or match a structural pattern, across every indexed language.
- **Graph garbage collection and `fsck`.** Tier 1-2 GC reclaims orphaned nodes and edges, and a new `travsr fsck` command checks and repairs graph integrity.
- **Reindex resource governance.** A new `travsr-config` foundation adds capacity limits, cancellation, and live reconfiguration so large reindex jobs stay within bounded CPU and memory.
- **`get_snippets` duplicate-signature disambiguation.** Four-tier resolution picks the right definition when several symbols share a signature.
- **Evidence-based language edge detection.** `language_has_edge_sites` is now derived from observed edges instead of assumed, improving cross-language accuracy.
- Fixes: LSIF emitter pipe-buffer deadlock and indexer sandbox hardening (#412); six deferred plugin-host / daemon items from PR #364 (#382).

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.10.0...v0.11.0

---

## v0.10.0 - 2026-07-05

### travsr binary

- **Semantic embeddings (RFC-018).** A downloadable embedding plugin sidecar adds vector recall alongside graph traversal. Config-driven model catalog with arctic-embed-m as the recommended model, auto-calibrated model-relative semantic floors, and a cosine oracle (RFC-019) for context-quality checks.
- **RRF fusion retrieval.** `get_context` and `ask` now fuse exact, full-text, and embedding candidates with reciprocal-rank fusion, gated by a score-aware scope check.
- **k-core decomposition.** Shell propagation recovers buried-middle nodes and boosts `get_context` coverage.
- **New analysis crate (RFC-017).** Tree-sitter parsing, AST skeleton building, and snippet extraction moved into `travsr-analysis`, powering the `get_snippets` MCP tool for kind-aware code retrieval.
- **Data-format support.** JSON, YAML, TOML, and XML are now parsed as Phase A nodes (`configures` / `external-dependency` edges).
- **`get_callers` reports exact call-site `path:line`** without a schema change.
- **Git-aware worktree resolution** and a rank penalty for generated / mock code so real definitions surface first.
- **Phase B plugin I/O is bounded** so a wedged language plugin can no longer deadlock indexing.
- **Daemon file logging** to `.travsr/daemon.log` with daily rotation.
- **Relicensed from MIT to Apache-2.0.**
- Fixes: stale Phase 1 embeddings (model.toml migration + file-node eligibility), documentation accuracy pass.

### VS Code extension (vscode-v0.9.0)

- Production parity with the daemon: live graph, blast radius, callers, and Context Explorer over MCP.
- Bundled binary reference updated to v0.10.0.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.9.1...v0.10.0

---

## v0.9.0 - 2026-06-11

### travsr binary

- Add native Phase B semantic indexing for Rust, TypeScript, and Python (no external SCIP tools required)
- Add Phase B support for Kotlin via Kotlin Language Server with ZipBinary install
- Add Phase B support for Swift and Dart: Phase A tree-sitter configs and GithubBinary install
- Add Phase B support for Java: sandbox, resolver, and edge wiring end-to-end
- Add Phase B support for C#: dotnet tools PATH check and toolchain grants
- Add Phase B support for Scala: sbt catalog
- Add `.travsrignore` support for excluding paths during `travsr init`
- Add live progress UI during `travsr init` with parallel batched indexing
- Add branded `--help` logo
- Add blast radius Phase 2 and 3: ImportResolver for 14 languages and Go intra-package co-file edges
- Add Tree-sitter vs Semantic toggle for the blast radius view
- Add `native_phase_b` flag for per-language configuration
- Allow network access in Phase B sandboxes; display live schema version in `travsr status`
- Fix Dart Phase B: bypass sidecar, call emitter directly
- Fix bwrap network isolation enforcement on Linux NativeIpc sandbox
- Fix `bulk_init`: create `_bulk_fts_pending` table before `write_file_graphs_batch`
- Fix generalized co-package pass and Phase B batch writes
- Fix JS/TS file extension handling, Dart sandbox, and Phase B edge writes

### VS Code extension (vscode-v0.8.0)

- Add JavaScript and C# to codelens and hover selectors
- Add Tree-sitter vs Semantic toggle in blast radius webview
- Extend hover and codelens selectors to all 13 indexed languages
- Fix re-index triggering, panel refresh, and test regressions
- Fix stale language list refresh and status bar `.travsr` watcher
- Fix MCP envelope leaking into file lists
- Fix blast radius depth slider and corpus auto-trust
- Update bundled binary reference to v0.9.0

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.8.0...v0.9.0

---

## v0.8.0 - 2026-06-06

### travsr binary

- Add `travsr-ipc` crate: platform-agnostic control plane (Unix socket on macOS/Linux, Named Pipe on Windows)
- Add Windows Named Pipe daemon control: `travsr daemon start/stop/status` now works on Windows
- Add dual-write post-commit hook on Windows: installs both `post-commit` and `post-commit.cmd` so the hook fires from CMD, PowerShell, and Git Bash
- Add Windows Task Scheduler auto-start via `travsr daemon start --autostart`
- Add AppContainer + Job Object sandbox for plugin host processes on Windows
- Add full `CreateProcessW` spawn inside AppContainer for plugin indexers on Windows
- Add CI matrix for elevated AppContainer sandbox tests on Windows
- Fix `lang list` incorrectly showing built-in indexers as disabled on Windows
- Fix `travsr unregister` treating task-not-found as an error instead of a no-op
- Fix `graph.db` file permissions on Windows (restricted via `icacls`)

### VS Code extension (vscode-v0.7.0)

- Add `.exe`-only binary spawn on Windows with `assertExecutableBinary` path validation
- Fix `showLanguages` using a stale binary path captured at activation time
- Fix stale download URLs and `assertExecutableBinary` not being called in `reindexNow`
- Fix `assertExecutableBinary` metacharacter regex on Windows paths
- Update bundled binary reference to v0.8.0

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.6.0...v0.8.0

---

## v0.6.0 - 2026-05-31

This release ships the complete Phase 2 retrieval stack, the VS Code graph panel,
line-number storage for go-to-definition, and a new `get_graph_stats` introspection
tool.

### Retrieval

- **0-1 knapsack token-budget enforcer** (`travsr-retrieval`): Implements RFC-010.
  Given a set of PPR-scored nodes and a token budget, the knapsack solver selects
  the highest-value subgraph that fits the budget. Powers the `get_context` MCP tool
  and `travsr ask`.

- **`get_context` MCP tool**: Full PPR traversal ranked by relevance, budget-capped
  by the knapsack solver. Accepts an optional `token_budget` argument; defaults to
  the workspace-wide constant `MAX_CONTEXT_BUDGET`.

- **`travsr ask` upgraded to PPR + knapsack**: The CLI `ask` command now uses the
  full retrieval pipeline instead of raw BFS. Results are scored by PPR and trimmed
  to the token budget.

### VS Code Extension

- **Cytoscape.js graph panel** (`travsr-vscode`): A `WebviewPanel` rendering the
  live dependency graph for the active file. Supports kind filtering, two-hop import
  traversal, unique file node IDs, and the Travsr brand logo in the titlebar. Open
  via the sidebar or `Travsr: Show Graph` in the command palette.

- **`get_graph_stats` integration**: The status bar node count now reads from the
  `get_graph_stats` MCP tool instead of a stale cached value.

- **Bug fixes** (PR #226): Cache key collision, timer leak, loading state
  inconsistency, duplicate welcome panel, and blast-radius called per-symbol instead
  of per-file.

### MCP

- **`get_graph_stats` tool** (`travsr-mcp`): Returns accurate live node and edge
  counts for the indexed graph. Used by the VS Code status bar.

### Core / Indexer

- **Line numbers stored on nodes** (PR #249, #250): Every non-file, non-import node
  now carries a 1-based `line` field populated by all four Tree-sitter parsers
  (TypeScript, Rust, Python, Go). The `travsr-mcp` and `travsr-vscode` layers
  forward the field to callers. Enables go-to-definition in IDE integrations.

### Daemon / CLI

- **Daemon reliability fixes** (PR #223): Registry guard prevents double-registration
  on concurrent `travsr init` calls; `SKIP_DIRS` now respected during walk; `init`
  totals match actual indexed counts.

- **`travsr index` JSON fixes**: Retry daemon status ping 3x before reporting running;
  include all indexed nodes in JSON output; add `corpus` field to each node entry.

- **`delete_nodes_for_path_prefix`** (`travsr-store`): New store primitive used by
  the daemon when a directory is deleted between commits.

### CI

- **Fuzz corpus seeds** (PR #251): Added missing seed files for `fuzz_go_parser`,
  `fuzz_pcst_session`, and `fuzz_pyright_lsif_parser`; the nightly fuzz job no longer
  fails with empty-corpus errors.

- **Release tag glob fix**: `release.yml` tag pattern no longer matches `vscode-v*`
  tags, preventing spurious binary publish runs on VS Code extension releases.

### Architecture

- **RFC-011 - Two-transport plugin architecture**: Defines how future language plugins
  expose both an in-process tree-sitter path (fast, zero-IPC) and an out-of-process
  LSP/LSIF path (accurate, sandboxed). Adopted in ADR-017.

- **ADR-017 - Unified plugin sandbox trust model**: Establishes the trust boundary
  for out-of-process plugins and the capability set they may request.

- **RFC-008, RFC-009, ADR-009, ADR-010**: Multi-language extension architecture docs
  covering TypeScript, Python, Go, and Rust LSIF integration strategies.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.5.1...v0.6.0

---

## v0.3.1 - 2026-05-21

Security patch release on top of v0.3.0. No new features. Upgrade strongly recommended.

### Security

- **Git hook shell-injection fix**: The `post-commit` hook no longer passes
  git-reported filenames through shell expansion. Previously, a filename
  containing `;`, `$(...)`, or other shell metacharacters could execute
  arbitrary code on every `git commit`. The hook now calls
  `travsr hook-run --from-hook`; the binary reads changed files from git
  directly via `std::process::Command`. No shell involved.

- **File permission hardening**: `graph.db` is now created `0600` (owner
  read/write only). `~/.travsr/` is created `0700`. `registry.json` is
  written `0600`. Prevents other local users from enumerating indexed repos
  or reading derived graph data.

### Fixes

- `travsr-retrieval`: remove redundant closure wrapping `ppr_inner`
  (clippy `redundant_closure_call`).

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.3.0...v0.3.1

---

## v0.3.0 - 2026-05-21

This release closes Phase 2 of the Travsr roadmap. The production Kùzu storage
backend is now available, the security hardening recommended in the Phase 1 audit
is complete, and the graph identity foundation (Kythe VNames, RFC-002) is locked
in for cross-repo support in Phase 3.

⚠️ **Migration required for v0.2.x users:** RFC-002 changes the VName corpus
format. Re-run `travsr init` in each repo; old signatures are rejected by
v0.3.0. The old `.travsr/graph.db` can be deleted safely; `travsr init` rebuilds
it from source.

### Production Storage

- **Kuzu backend** (`--features kuzu`): The production graph engine is now
  available. Build with `cargo build --release --features kuzu` to enable.

- **`travsr migrate --to kuzu`**: Migrate an existing SQLite graph to Kùzu
  with a single command. The migration is idempotent; running it twice is safe.
  SQLite is never deleted; both backends coexist.

- **Migration integrity manifest**: Every migration computes a SHA-256 digest
  of all nodes and edges before and after the copy. A mismatch aborts the
  migration and leaves SQLite intact. The Kùzu store is written to a staging
  path (`graph.kuzu.new`) and atomically renamed only after the manifest matches.

- **Backend-agnostic schema migration framework**: All storage backends now
  share a versioned migration runner. Schema migrations are idempotent and
  version-gated. Re-running migrations on an already-migrated store is a no-op.

### Security

- **Prompt-injection hardening (SEC-001)**: All MCP tool outputs are now
  sanitized before being returned to the client. C0/C1 control characters are
  stripped, `<` and `>` are escaped, output is truncated to a safe maximum
  length, and every response is wrapped in a `<travsr-data>` structural envelope.

- **Path-traversal hardening (SEC-002)**: Path and symbol arguments are now
  validated at the MCP dispatch layer. `../`, `..\`, absolute paths, null bytes,
  and `%`-encoded traversal sequences are rejected before reaching the graph store.

- **Migration integrity verification (SEC-008)**: SHA-256 manifests are
  computed over every node and edge during SQLite→Kùzu migration. Mismatch
  aborts; staging directory is removed; SQLite store is left intact.

- **Git hook shell-injection hardening**: The `post-commit` hook no longer
  passes git-reported filenames through shell expansion. The hook now calls
  `travsr hook-run --from-hook`, which reads changed files from git directly
  via `std::process::Command`. Filenames containing spaces, semicolons, or
  shell metacharacters are handled safely.

- **File permission hardening**: `graph.db` is now created with `0600`
  permissions (owner read/write only). `~/.travsr/` directory is created with
  `0700`, and `registry.json` is written with `0600`. Prevents other local
  users from enumerating indexed repos or reading derived graph data.

### Architecture

- **RFC-002: VName signature format versioning**: VName signatures now include
  a version prefix and domain separator. Signatures from different versions do
  not collide. The corpus meta write is now a hard error; a repo with a
  mismatched or missing corpus identity will not index silently.

- **ARCH-102: Kythe corpus naming convention**: Corpus names are now derived
  deterministically from the git remote URL (or directory name as fallback).
  All repos indexed with v0.3.0+ use the standardized convention.

- **ADR-003: PPR algorithm constants**: The Personalized PageRank constants
  (`α = 0.85`, `ε = 1e-6`) are now defined in a dedicated module with
  compile-time bounds assertions. These will power the Phase 3 traversal engine.

### Quality

- **QA-010: SQLite/Kuzu parity harness**: A property-based test harness verifies
  that SQLite and Kùzu backends return identical results for all graph queries.
  Parity is enforced on every CI run when `--features kuzu` is enabled.

- **QA-012: MCP Phase 2 conformance suite**: The MCP server is now validated
  against the full JSON-RPC envelope spec, sanitization pipeline, and multi-repo
  `repo` argument routing.

### Breaking Changes

- **VName corpus identity (RFC-002)**: Repos indexed with v0.2.x will have a
  mismatched corpus signature under v0.3.0. Run `travsr init` again to re-index
  with the new VName format.

- **`graph.db` and `~/.travsr/` permissions**: These are now created `0600`/`0700`.
  Existing files are updated on the next `travsr init` or `travsr migrate` run.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.2.0...v0.3.0

---

## v0.2.0 - Phase 1 complete

Initial public release. Tree-sitter TypeScript indexer, SQLite graph store,
BFS retrieval, MCP stdio server, `travsr init` / `travsr ask` / `travsr mcp` CLI,
git post-commit hook, SHA-256 delta reindex, global multi-repo registry.

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.1.3...v0.2.0

---

## v0.1.3 - Patch

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.1.2...v0.1.3

## v0.1.2 - Patch

**Full changelog:** https://github.com/Travsr-com/travsr/compare/v0.1.1...v0.1.2

## v0.1.1 - Initial alpha

**Full changelog:** https://github.com/Travsr-com/travsr/releases/tag/v0.1.1
