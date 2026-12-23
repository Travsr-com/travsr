<p align="center">
  <a href="https://travsr.com"><img src="docs/assets/logo.svg" width="180" height="180" alt="Travsr"/></a>
</p>

<h1 align="center">travsr</h1>

<p align="center"><b>The code graph that lives next to git.</b></p>

<p align="center">
  <a href="https://github.com/Travsr-com/travsr/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/Travsr-com/travsr/ci.yml?branch=master&style=flat-square&logo=githubactions&logoColor=white&label=CI" alt="CI"/></a>
  <a href="https://github.com/Travsr-com/travsr/releases/latest"><img src="https://img.shields.io/github/v/release/Travsr-com/travsr?style=flat-square&logo=github&label=release&color=blue" alt="Latest release"/></a>
  <a href="https://www.npmjs.com/package/@travsr.com/travsr"><img src="https://img.shields.io/npm/v/%40travsr.com%2Ftravsr?style=flat-square&logo=npm&logoColor=white&label=npm" alt="npm"/></a>
  <a href="https://marketplace.visualstudio.com/items?itemName=travsr.travsr-vscode"><img src="https://img.shields.io/badge/vs%20code-extension-007ACC?style=flat-square&logo=visualstudiocode&logoColor=white" alt="VS Code extension"/></a>
  <a href="#build-from-source"><img src="https://img.shields.io/badge/rust-1.90%2B-B7410E?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.90+"/></a>
  <a href="https://modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP-stdio%20%2B%20SSE-1f6feb?style=flat-square" alt="MCP"/></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-blue?style=flat-square" alt="Apache 2.0"/></a>
</p>

<p align="center">
  <a href="#quickstart">Quickstart</a> ·
  <a href="#mcp-tools">MCP tools</a> ·
  <a href="#cli-commands">CLI</a> ·
  <a href="#vs-code-extension">VS Code</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="SECURITY.md">Security</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

> Source code is a deterministic graph, not unstructured text. Travsr builds
> that graph on every commit and exposes it via MCP so AI agents traverse real
> edges instead of guessing from vector chunks.

## Why travsr

- **Graph, not chunks.** Tree-sitter and LSIF build real call, import and reference edges, so an answer names the callers rather than the files that read similarly.
- **Always fresh.** A post-commit hook and a file watcher re-index only what changed, so the graph tracks HEAD instead of the last time someone rebuilt an index.
- **Local by default.** The graph is a SQLite file in your repo. Nothing leaves the machine unless you opt in.
- **Works with the tools you already use.** One MCP server serves every repo you have indexed, and `travsr connect` wires up Claude Code, Cursor, VS Code Copilot, Codex, Gemini CLI, Windsurf, Zed, Antigravity, OpenCode and Kilo Code for you.

---

## Quickstart

```bash
# 1. Install (either one)
curl -fsSL https://travsr.com/install.sh | sh   # shell installer, no Node needed
npm install -g @travsr.com/travsr               # npm

# 2. Set up your project (any git repository)
cd your-project
travsr init
```

`travsr init` reads your code, gets the language tools it needs, traces calls,
keeps the index fresh on every commit, and connects the AI tools it finds
(Claude Code, Cursor, and others). It asks no questions, and its last line
starts with `Ready.`; any language that needs something installed first is
listed after it with the one thing to do.

The shell installer supports `--version <tag>` to install a specific release
instead of latest stable (e.g. `sh -s -- --version v1.4.0`), `--system`
(installs to `/usr/local/bin`, e.g.
`curl -fsSL https://travsr.com/install.sh | sh -s -- --system`, since a piped
script can only take flags via `sh -s --`), and `TRAVSR_INSTALL_DIR` to
override the default `~/.local/bin`. If `travsr.com` is unreachable, use the
GitHub fallback URL:
`https://github.com/Travsr-com/travsr/releases/latest/download/install.sh`.
See [SECURITY.md](SECURITY.md) for what the script verifies before installing.

### Other tools

Claude Desktop reads one config for every project, so it is set up by hand once.
Add to `~/Library/Application Support/Claude/claude_desktop_config.json` (macOS)
or `%APPDATA%\Claude\claude_desktop_config.json` (Windows):

```json
{
  "mcpServers": {
    "travsr": {
      "command": "travsr",
      "args": ["mcp", "--stdio", "--global"]
    }
  }
}
```

Restart Claude Desktop. Ask: *"Who calls PaymentService.charge?"*

> **No `cwd` needed.** `--global` reads `~/.travsr/registry.json` which
> `travsr init` populates automatically. Every repo you init becomes
> immediately available, no config changes required.

---

## Release channels

Every release ships to three npm dist-tags. `^`-range installs never resolve to
a pre-release, so `latest` is always what you get unless you opt in explicitly:

```bash
npm i -g @travsr.com/travsr@latest   # stable (default if you omit the tag)
npm i -g @travsr.com/travsr@rc       # release candidate, final gates in flight
npm i -g @travsr.com/travsr@beta     # earliest builds, opt-in testing only
```

A `beta` and its later-promoted `rc`/`latest` releases are byte-identical
binaries: promotion re-publishes the same signed artifact under a new tag
rather than rebuilding, so what you tested on `beta` is exactly what ships to
`latest`. Every tarball is cosign-signed and SLSA-attested regardless of
channel; see [SECURITY.md](SECURITY.md) for verification steps.

The channels move independently, so `beta` can be newer than `rc` in content
while sorting below it under semver. `v1.0.0-beta.2` was a fresh build cut
after `v1.0.0-rc.1` rather than a promotion of it, and `v1.0.0` was promoted
from that beta rather than from rc.1, so the stable bits are the ones the beta
channel tested. `travsr --version` reports the bare version, for example `1.4.0`.

---

## Multi-repo support

Travsr maintains a global registry at `~/.travsr/registry.json`. Every
`travsr init` call registers that repo automatically.

```bash
# Init each repo once
cd ~/projects/repo-a && travsr init
cd ~/projects/repo-b && travsr init
cd ~/projects/task-manager && travsr init

# See all registered repos
travsr repos
```

```
| Name         | DB Path                                           | Exists |
| repo-a       | /Users/you/projects/repo-a/.travsr/graph.db      | yes    |
| repo-b       | /Users/you/projects/repo-b/.travsr/graph.db      | yes    |
| task-manager | /Users/you/projects/task-manager/.travsr/graph.db | yes   |
```

The single `--global` MCP server serves all of them. When you ask about a
symbol, it searches all registered repos and prefixes results with
`[repo-name]` so you always know which codebase the answer came from.

### A folder of repos (workspace)

Run `travsr init` in a folder that is not a git repo but holds repos below it,
and travsr lists the repos it found and asks before changing them (`--yes`
skips the prompt, `--dry-run` only lists them). Each repo is then initialized
exactly as `travsr init` inside it would be: its own `.travsr/graph.db`, git
hooks and registry entry. The folder gets `.travsr/workspace.toml` listing the
members, and one MCP server for all of them, `travsr mcp --stdio --workspace
<folder>`. It works like `--global` limited to those repos: pass `repo` to ask
one of them, or leave it out to search all of them. Run `travsr init` there
again after cloning another repo and the running server picks it up.

Each member retains its own index. Workspace and global queries qualify graph
identities by checkout and connect a repository to another registered checkout
it declares as a dependency: by path in Cargo, npm, Python (including
`[tool.uv.sources]`), C# `ProjectReference`, PHP `composer.json` and Dart
`pubspec.yaml`; by exact `groupId:artifactId` and version in Maven; and for Go
modules when the module path, Git origin, release tag and indexed commit agree.
Ruby, Gradle, sbt, Swift and C/C++ dependencies are not connected yet.

Calls across repositories are compiler-resolved for Rust. For Go, TypeScript,
JavaScript and Python they are source-syntax candidates (an import of the
dependency plus a call through it), labeled `[source candidate]`. Other
languages get the repository edge only. The system graph distinguishes
manifest dependencies from calls. Repositories can live anywhere:

```bash
travsr workspace create ~/systems/my-system
travsr workspace add ~/projects/frontend --workspace ~/systems/my-system
travsr workspace add ~/services/backend --workspace ~/systems/my-system
travsr graph --workspace ~/systems/my-system --format json
travsr ui --workspace ~/systems/my-system --open
```

Use `travsr workspace clone <git-url> <destination> --workspace <dir>` to clone
and index a Git repository, optionally with `--revision <commit-or-ref>`.
`travsr graph --global` and the browser's System graph page show all registered
repositories; `travsr mcp --stdio --global` exposes the same scope.

`travsr status` in the folder reports each member; commands that act on one
index (`fsck`, `embed`, `daemon`) ask you to run them inside a member. Linked
worktrees are listed but not initialized, and source files outside every
member are not indexed.

### A folder without git (plain mode)

`travsr init` in a folder with no git repo and no repos below it indexes the
folder itself. Without git hooks, the file watcher keeps it fresh while the
daemon runs, and the whole folder is re-scanned each time the daemon starts, so
edits made while it was stopped are caught up. `.gitignore` files in the folder
are honored; one in a folder above it is not. `travsr status` shows
`freshness: watcher`. Your home directory and `/` are refused.

---

## Works with Every MCP-Compatible AI Tool

Travsr speaks [MCP](https://modelcontextprotocol.io), the open standard for
connecting AI agents to tools.

### Claude Desktop / global mode

```json
{
  "mcpServers": {
    "travsr": {
      "command": "travsr",
      "args": ["mcp", "--stdio", "--global"]
    }
  }
}
```

### Cursor

Add to `~/.cursor/mcp.json` (global) or `.cursor/mcp.json` (per-project):

```json
{
  "mcpServers": {
    "travsr": {
      "command": "travsr",
      "args": ["mcp", "--stdio", "--global"]
    }
  }
}
```

### GitHub Copilot (VS Code)

Requires VS Code 1.99+. Add to `.vscode/mcp.json` in your project:

```json
{
  "servers": {
    "travsr": {
      "type": "stdio",
      "command": "travsr",
      "args": ["mcp", "--stdio", "--global"]
    }
  }
}
```

### Cline (VS Code extension)

In the Cline extension settings → **MCP Servers** → Add server:

```json
{
  "travsr": {
    "command": "travsr",
    "args": ["mcp", "--stdio", "--global"],
    "disabled": false
  }
}
```

### Continue.dev

Add to `~/.continue/config.json` under `mcpServers`:

```json
{
  "mcpServers": [
    {
      "name": "travsr",
      "command": "travsr",
      "args": ["mcp", "--stdio", "--global"]
    }
  ]
}
```

### Single-repo mode

If you prefer to point at one specific repo, use `--db`:

```bash
travsr mcp --stdio --db /path/to/repo/.travsr/graph.db
```

Or omit both flags and run from inside the repo; travsr discovers the db
from the current git root.

---

## MCP Tools

All tool responses are wrapped in a `<travsr-data>` envelope and structurally
sanitized before being returned: control characters are stripped, `<` and `>`
are escaped so the envelope cannot be forged, and the payload is truncated to a
byte ceiling. That is a structural guarantee, not a semantic one. File paths,
documentation headings and source comments are author-controlled text, so treat
returned content as untrusted data rather than as instructions.

In global mode, tools that accept a `file` or `symbol` argument also accept
an optional `repo` parameter to target a specific registered repo. Omitting
`repo` searches all registered repos, with one exception: the observability
tools (`get_index_status`, `get_daemon_logs`, `get_graph_health`) never
aggregate across repos. Supply `repo` when more than one repo is registered,
or the call returns an ambiguity error naming `repos_list`.

**Query tools** (available in both single-repo and global mode):

| Tool | Description |
|---|---|
| `get_dependencies(file)` | All imports/dependencies of a file |
| `get_callers(symbol)` | All nodes with an incoming edge to a symbol |
| `find_references(symbol, path?)` | Every use site of a symbol as `path:line`, across every indexed language; `path` scopes an overloaded name to a file, directory, or path fragment |
| `find_pattern(pattern, scope?, fixed?)` | Graph-scoped textual/regex search (`git grep`-style), optionally confined to a path prefix or to files importing a symbol |
| `get_blast_radius(file)` | Files transitively affected if the given file changes |
| `search_symbol(name)` | Symbol definitions matching a name across the graph |
| `get_repo_map` | Structural overview of the indexed repository |
| `get_execution_path(source, sink)` | Lowest-cost execution path between two symbols, plus nearby context |
| `get_context(query, token_budget)` | PPR traversal ranked by relevance, budget-capped by knapsack |
| `get_graph_stats` | Node/edge counts, schema version, last-indexed SHA |
| `get_graph_json(query, direction, depth)` | Subgraph as structured JSON for graph renderers |
| `get_snippets(symbol)` | Source snippets for a symbol with file and line context |
| `get_lang_status` | Phase B indexer status for each language in the repo |
| `repo_languages` | Languages detected in the indexed repository |
| `get_index_status` | Index freshness/completeness: staleness, Phase A/B state, semantic readiness |
| `get_daemon_logs(tail, level)` | Recent daemon log entries, parsed and sanitized (read-only) |
| `get_graph_health` | Read-only graph integrity report: ghost paths, orphan edges, lexical parity |

**Repo management tools** (global mode):

| Tool | Description |
|---|---|
| `repos_list` | List all globally registered repos |
| `repos_remove(repo)` | Remove a repo from the global registry |
| `repos_prune` | Remove registry entries whose db path no longer exists |

**Synonym tools** (query expansion):

| Tool | Description |
|---|---|
| `synonym_add(term, alias)` | Add a single term/alias pair |
| `synonym_set(term, aliases)` | Replace all aliases for a term atomically |
| `synonym_remove(term, alias)` | Remove one term/alias pair |
| `synonym_remove_term(term)` | Remove all aliases for a term |
| `synonym_list` | List all configured synonyms |
| `synonym_reset` | Clear all synonyms |

In global mode, tools that accept a `file` or `symbol` argument also accept an optional `repo` parameter to target a specific registered repo. Omitting `repo` searches all registered repos.

---

## CLI Commands

```
travsr init                          Index the repo, install git hook, register globally
travsr init --no-connect             Index the repo without wiring detected AI tools to Travsr
travsr init --path <dir> --json      Index another directory; the summary's `repo` is its registry key
travsr connect                       Detect installed AI coding tools and wire each to the Travsr MCP server
travsr connect --print               Show what connect would write, without touching the filesystem
travsr connect --remove              Undo a previous connect run
travsr init --guard[=strict]         Also install the Claude Code PreToolUse guard (advisory, or blocking)
travsr connect --guard[=strict]      Install the guard without re-indexing (--remove takes it back out)
travsr guard                         The hook handler itself: reads a hook payload on stdin, writes a decision
travsr guard --explain               Say on stderr why the guard decided what it did
travsr daemon start/stop/status      Start, stop, or check the background daemon
travsr daemon restart                Stop the running daemon and start a fresh one
travsr daemon stop-embed             Pause background embedding (resume-embed to undo)
travsr daemon logs                   Print daemon log entries (--follow, --level, --since, --json)
travsr daemon lsp                    Show the last diagnostics overlay the editor extension reported
travsr repos                         List registered repos (--json, --prune, --remove <name>)
travsr status                        Show node/edge counts, schema version, last-indexed SHA
travsr fsck                          Report ghost nodes and orphan edges (add --fix to repair)
travsr config get/set/unset <key>    Inspect or change a layered config key (global, or --repo for this repo)
travsr config list                   Every registered config key, its value, and where it came from
travsr ask <query>                   Graph-grounded answer for a question, or a bare symbol name
travsr ask --examples                What you can ask, with runnable examples from your own index
travsr ask --cmds                    Every command travsr supports, grouped by what it is for
travsr explain <symbol>              Why a query scored the way it did: a diagnostic for tuning search
travsr references <symbol>           Every use site of a symbol as path:line (add --format json)
travsr pattern <regex>               Graph-scoped text search for what the graph does not model
travsr index                         Index without installing hooks or registering the repo
travsr graph <query>                 Show dependency graph for a symbol or file
travsr graph --all                   Show graph for the entire indexed repository
travsr graph --global                Show the registered repository dependency graph
travsr graph --workspace <dir>       Show the dependency graph of a workspace
travsr workspace --help              Create, add, clone, remove, or list repository collections
travsr mcp --stdio                   Start the MCP stdio server (single-repo, cwd-based)
travsr mcp --stdio --global          Start the MCP stdio server (all registered repos)
travsr mcp --stdio --workspace <dir> Start the MCP stdio server (the repos of one workspace)
travsr mcp --stdio --db <path>       Start the MCP stdio server (explicit db path)
travsr serve                         Serve MCP over HTTP/SSE with bearer-token auth (loopback by default)
travsr ui                            Browse the graph in a web browser at http://localhost:7330 (--open, --port)
travsr lang list                     Per-language analysis status, prerequisites, and this repo's state
travsr lang status [language]        Alias of `lang list`; name a language to see only that row
travsr lang install <language>       Set up full cross-file analysis for a language, and enable this repo
travsr lang detect                   Scan the repo and install what it finds (--yes to skip prompts)
travsr lang remove <language>        Unregister a language analyzer
travsr lang allow-unsandboxed <lang> Windows only: permit a language whose build tooling cannot run
                                     inside isolation (Java, Scala) to run with your own privileges
travsr synonym add <term> <alias>    Add a query synonym
travsr synonym list                  List all configured synonyms
travsr synonym set <term> <aliases>  Replace every alias for a term at once
travsr synonym remove <term>         Remove a synonym term
travsr synonym reset                 Clear every configured synonym
travsr embed list                    List available embedding models
travsr embed init                    Initialize the embedding index for this repo
travsr embed status                  Show embedding index status
travsr embed reindex                 Fill in missing embeddings (--rebuild to re-embed everything)
travsr embed switch <model>          Switch to a different embedding model
travsr embed reconfigure             Change the reindex worker budget/priority and apply it immediately
travsr embed gc                      Reclaim disk space held by inactive embedding models (dry-run; add --apply)
travsr embed calibrate               Re-measure semantic floors on the existing index without re-embedding
travsr rerank install                Download the cross-encoder reranker model
travsr rerank status                 Show whether the reranker model is installed
```

**AI tool auto-wiring.** `travsr init` (unless run with `--no-connect`) and
`travsr connect` detect installed AI coding tools, Claude Code, Cursor, VS Code
Copilot, Gemini CLI, Antigravity, Codex, Windsurf, Zed, OpenCode, and Kilo Code, and for each one
register the `travsr mcp --stdio` server. Pass `--rules` to also write an
always-on rules file telling the agent to query Travsr before grep or a raw
file read; it is opt-in because an agent re-reads it on every turn of every
conversation, while MCP already hands the model every tool name, description
and schema before the conversation starts. Generated files are
local and git-ignored by default (a committed MCP server definition is a
clone-and-run-arbitrary-command vector), written only into files a strict-JSON
check confirms Travsr already owns or that don't exist yet, so an existing
hand-authored config is skipped rather than clobbered. Pass `--commit` to
opt into committing the generated files instead, `--tool <id>` to wire a
single tool, `--print` to preview without writing, or `--remove` to undo a
previous run.

### The PreToolUse guard (Claude Code only)

Wiring the MCP server makes the graph *reachable*. It does not make an agent
use it: the pull toward `Grep`, `Read` and `bash: rg` is strong, and a rules
file is read once per turn and skimmed. `travsr init --guard` installs a
`PreToolUse` hook that runs at the exact moment the agent reaches for text
search, and either names the Travsr call that answers the same question or
refuses and names it.

```bash
travsr init --guard              # advisory: never blocks, attaches the redirect
travsr init --guard=strict       # strict: denies reads the graph can answer
travsr connect --guard[=strict]  # same, without re-indexing
travsr connect --remove          # take the hook back out
```

**Advisory** decides nothing. It hands the agent the replacement and leaves the
call alone, so the nudge lands where it is load-bearing:

> Travsr has indexed this repository and holds `charge_payment`. It can answer
> this structurally: call `find_references(symbol="charge_payment")` for every
> use site, or `get_callers(symbol="charge_payment")` for the callers, instead
> of Grep.

**Strict** denies that call instead, with the same replacement in the refusal,
and leaves everything else alone. It is the mode that makes the graph
non-optional.

**The guard never approves anything on your behalf.** A refusal is the only
decision it ever emits. It has no opinion on which paths you are willing to
have read, only on which reads the graph can replace, so every other outcome
leaves your own permission rules in force rather than spending them.

The level is stored in `.travsr/config.toml` as `guard.mode`, so `travsr guard`
and the installed hook can never disagree about policy: the hook entry only
names the binary to run. Change it at any time without touching
`.claude/settings.json`:

```bash
travsr config set guard.mode strict --repo
```

**What the guard inspects.** `Grep`, `Glob`, a whole-file `Read`, and `Bash`
invocations of `grep`, `rg`, `find`, `ag`, `ack` and `ls -R`. A `Bash` command
is recognised only when the entire command line is one of those programs and
nothing else: a pipeline, a `&&` chain, a redirect or a command substitution is
passed through untouched, and so is a program that merely spells one of those
names inside its own (`my-rg-wrapper`). Everything outside that set reaches the
guard and leaves it with no decision at all, so your own permission settings
still apply to it.

**What it never blocks.** The guard only ever refuses a read the graph can
actually replace, so it cannot become an outage:

- no `.travsr/graph.db`, or one that is locked or will not open
- an index that does not describe your current `HEAD`, or a `HEAD` it cannot
  resolve
- a path the index does not carry: untracked, ignored, vendored, binary, a
  lockfile, a `.md`, a config file
- a symbol the graph has never heard of, which is exactly when `grep` is the
  right tool
- a regex rather than a symbol name, a ranged `Read`, or any file discovery
  (`Glob`, `find`, `ls -R`): the graph indexes code files only, so it cannot
  faithfully answer a question about the whole tree
- its own failure, or a decision that exceeds its 200 ms deadline

**Why did it (not) block?** `travsr guard --explain` prints the one-line reason
behind the decision on stderr, leaving stdout (the decision channel) untouched,
so it is safe to leave on in the installed hook:

```bash
travsr guard --explain
# travsr guard: index is at a1b2c3d, HEAD is at 9f8e7d6
```

The deadline is a hard bound, not a target. `TRAVSR_GUARD_DEADLINE_MS` raises it
for one command if you need to tell "the graph cannot answer this" apart from
"the guard ran out of time" on a slow filesystem; raising it can only make the
guard slower, never more permissive.

**Strict mode always lets you back out.** At most one redirect per symbol per
session: a repeat search for the same term is allowed, and so is any search for
a symbol you have already asked Travsr about. So "query the graph, get nothing,
grep to confirm" works, and the guard can never hold an agent in a loop.

**Turning it off.**

```bash
travsr config set guard.mode off --repo   # this repo, until you turn it back on
travsr connect --remove                   # remove the hook and clear the level
```

`TRAVSR_GUARD=off` is the escape hatch. It is read by the guard process, which
the agent launches, so set it in the environment you start Claude Code from and
it holds for that whole session:

```bash
TRAVSR_GUARD=off claude
```

**Claude Code only.** This is enforcement, and enforcement needs a pre-tool
contract to hook into. Claude Code is the only host Travsr wires that has one.
Cursor, Copilot, Gemini CLI, Antigravity, Codex, Windsurf, Zed, OpenCode and Kilo Code get the MCP
wiring and the optional `--rules` guidance, and nothing here changes that:
they are not enforced, and this section does not claim otherwise.

`.claude/settings.json` is yours: the hook is merged into it, every other key
and every other hook is preserved, re-running never duplicates the entry, a
file that is not strict JSON is skipped rather than rewritten, and `--remove`
takes out the travsr entry and nothing else. It is not git-ignored, because it
is a shared, committed file.

**GPU acceleration (optional).** `travsr embed init` installs a CPU-only sidecar
by default, which works everywhere with nothing to set up. Set
`TRAVSR_EMBED_ACCEL` to install a hardware-accelerated build instead:

| Value | Effect |
|---|---|
| `off` *(default)* | CPU build |
| `auto` | picks an accelerated build only where it needs no host setup (currently DirectML on Windows x86_64) |
| `directml` | Windows x86_64. Any DX12 GPU: Intel, AMD or NVIDIA |
| `cuda` | Linux x86_64 + NVIDIA. Requires a host CUDA runtime, cuDNN and glibc 2.38+ |

```bash
TRAVSR_EMBED_ACCEL=auto travsr embed init
```

This works whether or not a sidecar is already installed: if the installed one
has no accelerator, it is reinstalled rather than reported as ready. No
`--reinstall` needed, and re-running the same command afterwards is a no-op.

`auto` never selects CUDA, because that build needs a host CUDA runtime the
installer cannot verify. Accelerated builds also install the ONNX Runtime
libraries they load; if the GPU turns out to be unusable at run time the sidecar
logs why and falls back to its CPU engine, so a wrong guess costs speed, not
function. macOS needs none of this, its default build already uses CoreML, and
Linux aarch64 has no accelerated build at all.

### travsr graph

Visualise the dependency graph from any symbol or file as an ASCII tree,
Graphviz DOT, or structured JSON.

```bash
# ASCII tree (default): what does extension.ts import and define?
travsr graph extension.ts

# Who calls PaymentService.charge?
travsr graph PaymentService.charge --direction callers

# Both directions, depth 2
travsr graph service.ts --direction both --depth 2

# Render as SVG (requires graphviz: brew install graphviz)
travsr graph extension.ts --format dot | dot -Tsvg -o graph.svg && open graph.svg

# Machine-readable JSON for AI tools
travsr graph extension.ts --format json

# Whole-repository graph
travsr graph --all --format dot | dot -Tsvg -o repo.svg && open repo.svg
travsr graph --all --format json
```

**Flags:**

| Flag | Default | Description |
|---|---|---|
| `--direction` | `deps` | `deps` · `callers` · `both` |
| `--depth` | `3` | Maximum traversal depth |
| `--format` | `tree` | `tree` · `dot` · `json` |
| `--all` | (none) | Dump the entire indexed graph (mutually exclusive with `<query>`) |

**JSON output schema** (`--format json`):

```json
{
  "schema_version": 1,
  "summary": {
    "mode": "query",
    "root": "file",
    "root_path": "src/index.ts",
    "total_nodes": 6,
    "total_edges": 5,
    "kinds": { "file": 1, "function": 2, "import": 2, "variable": 1 }
  },
  "nodes": [
    { "id": "...", "signature": "fn:activate", "label": "activate", "kind": "function",
      "path": "src/index.ts", "language": "typescript", "depth_from_seed": 1 }
  ],
  "edges": [
    { "from_id": "...", "to_id": "...", "from": "file", "to": "activate", "kind": "defines/binding" }
  ]
}
```

### travsr ui

Browse an indexed repository in your web browser, without an editor or an AI
tool. Run it inside a repository you have run `travsr init` in:

```bash
travsr ui            # prints http://localhost:7330/
travsr ui --open     # also opens it in your default browser
travsr ui --port 0   # pick any free port
```

The pages are the VS Code extension's, for the current repository or any other
registered one:

- **Search (Ctrl+K, or Cmd+K on macOS), on every page:** find a symbol, an
  indexed file or a page and open it where you want: a symbol in Graph,
  Callers, References, Context or Path, a file in Graph, Dependencies, Blast
  radius or your editor. Recent picks come first.
- **Health:** the extension's Health page: verdict, metric tiles, daemon,
  index freshness, sidecars, storage and integrity, languages, repositories,
  recent activity and the daemon log with its filters. Until a repository
  is indexed, watched by the daemon and connected to your AI tools, a
  "Getting started" checklist at the top runs each step with one click
  (semantic search is the optional fourth).
- **Architecture:** how the repository is put together, from the
  `get_architecture_brief` facts agents get: components stacked in layers
  from foundation to entry point, dependency cycles, the dependency edges by
  weight, and what each component owns. Click a component to see what it
  depends on and what depends on it.
- **Changes:** what your uncommitted work touches. The working tree is
  compared with the commit the index describes; each edit is mapped to the
  indexed symbols it overlaps, with their callers, each file's blast radius on
  demand, and the architecture rules the current state breaks (checked over
  every edge, uncommitted ones included).
- **Graph:** the extension's graph view itself (repo map, symbol graph, blast
  view, definition peek, DOT/JSON/PNG export). Right-click a symbol for its
  callers, references, context or blast radius, or to start or end an
  execution path there.
- **Callers**, **Dependencies**, **Blast radius**, **Repos:** the extension's
  panels of the same names. The lookup boxes suggest matching symbols or
  indexed files as you type.
- **Path:** the extension's Show Execution Path. Name a source and a sink
  symbol and see the lowest-cost call chain between them as numbered steps,
  with the symbols near it, and **Show on graph** to draw it on the Graph
  page. An ambiguous name lists its candidates to pick from.
- **Context:** the extension's Context Explorer. Ask a question in plain words
  or name a symbol, and see what `get_context` hands an agent for it: the
  symbols picked and why, each one's relevance, the tokens used against the
  budget, the retrieval confidence, and optionally the code. **Copy for chat**
  copies the exact text an agent receives. Fast with the daemon running; from a
  cold read-only open of a large index it can take a minute or more.
- **Terminal:** run the read-only CLI commands from the page and see their
  own output, as in a shell, with symbols and file:line links: `ask`,
  `graph`, `references`, `pattern`, `explain`, `status` and `invariants`,
  each with its read-only options as fields. Only these run, as this same
  binary with no shell, and only after a read-only open of the index
  succeeds. `fsck` is not offered: even its report mode opens the index
  writable. Up and Down in a box step through what you ran from it before;
  each result has a rerun button; the log survives a reload of the tab; and a
  filter shows only the output lines containing some text.

Every graph answer is the text the matching MCP tool (`search_symbol`,
`get_callers`, `get_dependencies`, `get_blast_radius`, `get_graph_json`, ...)
returns for the same arguments, and the Health page runs the same read-only
CLI commands the extension runs (`daemon status`, `lang list --json`, ...).
Graph queries go to the repository's running daemon, as `travsr status` does;
with no daemon running they read the index directly, read-only, and the page
says so. Reading never writes the index: one that needs a schema upgrade is
reported with the command to run (`travsr init`) instead of being migrated.

The action buttons run their command in the selected repository, after you
confirm, and show its output: Start / Stop / Restart daemon, Reindex and Set up
again (`travsr init`), Full rebuild (`init --force`), Run fsck and Compact
(`fsck`, `fsck --fix`), Register all (`connect`), Disable a language
(`lang remove`), the Sidecars Install and Change model (`embed init`,
`embed list`), and on the Repos page Prune stale and remove an entry. Only
that fixed list runs, one at a time, and only from a page this server served:
each request carries a per-session token other websites cannot read, and a
request from another origin is refused. With `--allow-remote` the buttons copy
the command instead and nothing runs.
"Open in editor" links open the file in VS Code when it is installed.

Open pages redraw themselves when the index changes (after a commit, a save
the daemon picks up, or a `travsr init`), as the extension's panels do. The
strip at the top says `live`, `index changing...` while a reindex is still
writing, and `updating...` while the page redraws.

**Security.** The server binds `127.0.0.1` and only answers requests addressed
to a loopback name, so a web page on another site cannot reach it through DNS
rebinding. It has no login: binding any other address needs
`--host <ip> --allow-remote`, and anyone who can reach that port can then read
the graph and the source of every indexed file (never a file outside the index,
such as a gitignored `.env`). Stop it with Ctrl-C. If the port is taken, `travsr ui` says so and
exits; pass `--port` to pick another.

---

## VS Code Extension

Install the **Travsr** extension from the VS Code Marketplace (`travsr.travsr-vscode`).

The extension connects to your local Travsr daemon over MCP and adds:

- **Status bar**: daemon connection state and indexed node count
- **Code lens**: inline "N callers" annotations on function definitions, escalating to a warning before you edit a high-blast file
- **Hover**: dependency list on import statements
- **Graph panel**: interactive dependency graph rendered with Cytoscape.js; kind filtering, two-hop traversal, node search, and an overlay of the diagnostics your language extensions report; open via the Travsr sidebar or the command palette (`Travsr: Show Graph`)
- **Context Explorer**: graph-ranked context for a natural-language query, grouped by how each result matched
- **Languages panel**: which languages have full cross-file analysis here and in this repository, what each one still needs, and a one-click install
- **Health panel** (`Travsr: Health`): one verdict for the repository (healthy, stale, degraded, not running, no graph yet), each problem carrying the command that fixes it, plus a searchable daemon log with severity filters, a per-day file picker, and optional auto-refresh
- **Repository picker**: choose which of several open repos an action targets, shown in the status bar
- **Copy Graph Context for Chat**: put the graph-ranked context for the current symbol on the clipboard, for a chat that is not wired to MCP

The extension uses your installed `travsr` binary, resolved from `travsr.binaryPath`, then `~/.travsr/bin`, then PATH, and offers to download a verified release build if none of those resolve. Set `travsr.binaryPath` in VS Code settings to pin it. The Languages panel needs the language-status fields a v1.0.0 or later binary reports; an older one is detected and named rather than rendered as a table of gaps.

---

## Storage Backend

| Backend | Flag | Notes | Status |
|---|---|---|---|
| SQLite + WAL | _(default)_ | Zero setup, works everywhere | Available |

SQLite + WAL is the storage backend and requires no additional dependencies.
Kùzu was previously offered as an optional backend but was dropped
(see `docs/adrs/ADR-018-drop-kuzu-backend.md`). RocksDB remains a possible future
hyperscale backend.

---

## How It Works

```
git init && travsr init
  └─▶ walks every tracked file in a supported language (respects .gitignore)
        └─▶ Tree-sitter parses each file
              └─▶ Nodes + edges → .travsr/graph.db (SQLite WAL)
                    └─▶ post-commit hook installed
                          └─▶ repo registered in ~/.travsr/registry.json

git commit
  └─▶ post-commit hook fires
        └─▶ travsr hook-run <changed files>
              └─▶ SHA-256 delta: only re-indexes changed files
                    └─▶ graph.db updated, last_commit SHA recorded
```

**Graph stays current via the post-commit hook.** Every committed change is
re-indexed automatically. The graph is also fully queryable immediately after
`travsr init`, before any commit.

**Language support.** Tree-sitter parsing, which gives definitions, imports and
file structure, covers 16 languages with no setup: TypeScript / TSX,
JavaScript / JSX, Python, Rust, Go, Java, Kotlin, Scala, C#, C, C++,
Objective-C, Swift, Ruby, PHP and Dart.

Full cross-file analysis, which adds call and reference edges across files, is
bundled for **TypeScript, JavaScript, Python and Rust**: nothing to install,
though the TypeScript and Python analyzers need Node.js on PATH. Every other
language installs its analyzer with `travsr lang install <language>`, and
`travsr lang list` shows what each one still needs.

### Retrieval algorithms

| Algorithm | When used | Status |
|---|---|---|
| BFS depth-3 | `get_dependencies` / `get_callers` queries | Available |
| Personalized PageRank (PPR) | `get_context` and deep traversal | Available |
| PPR weighted | Score-aware PPR variant | Available |
| 0-1 Knapsack | Token budget cap on `get_context` results | Available |
| Shortest path + λ-corridor | `get_execution_path`: lowest-cost path between two symbols, padded with nodes within λ=0.5 of that cost | Available |
| k-core decomposition | Buried-middle recovery | Available |
| BM25 | Full-text ranked retrieval | Available |
| RBAC | Role-based access filtering on graph queries | Available |

`get_context` and `ask` also search your Markdown documentation (ADRs, RFCs,
design docs) alongside code by default, so a query can surface the
*rationale* behind code, not just the code itself. Turn it off with
`travsr config set docs.enabled false`.

What a doc match sends to the model is the citation `path § Heading Trail:lines`,
never the prose body, and every Markdown file in the repo is in scope except
the quality exclusions (changelogs, licences, generated output). Two
consequences worth knowing before leaving it on: a file path or a heading such
as `## Failover for customer-db-prod` is readable text that now leaves the
machine by default, and both are written by whoever authored the file, which
may be a vendored dependency's README or a branch you are reviewing, so the
model should treat them as data rather than as instructions.

### Edge kinds

| Kind | Meaning |
|---|---|
| `depends` | File imports another module |
| `defines/binding` | File or class defines a symbol (function, method, variable) |
| `ref/call` | Call-site reference |
| `ref/field` | Field read (`x.foo`), a use site that is not a call, so it stays out of the call graph `get_callers` and `get_blast_radius` traverse |
| `exports` | Symbol exported from a module |

### Security

All MCP tool outputs are passed through a sanitization pipeline before being
returned to the client:

1. Truncated to a safe maximum length
2. C0/C1 control characters stripped
3. `<` and `>` escaped to prevent XML/HTML injection in tool descriptions
4. Wrapped in a `<travsr-data>` structural envelope

Path traversal and argument injection are rejected at the tool dispatch layer
(`../`, `..\\`, absolute paths, null bytes, `%`-encoded traversal sequences).

**Release artifact signing:** Every release tarball is signed with
[cosign keyless signing](https://docs.sigstore.dev) using the GitHub Actions
OIDC token. SLSA v1.0 provenance is attached to every release via GitHub
attestations. See [SECURITY.md](SECURITY.md) for verification instructions.

**Supply chain auditing:** All Rust dependencies are audited on every CI run
with [cargo-deny](https://github.com/EmbarkStudios/cargo-deny) (CVE advisories,
license policy, banned crates). A nightly OSV scan checks for new CVEs against
`Cargo.lock` and `package-lock.json`.

---

## Build from Source

```bash
git clone https://github.com/Travsr-com/travsr
cd travsr

# Build (SQLite backend)
cargo build --release   # requires Rust 1.90+

# Override the npm-installed binary with a local build
cp target/release/travsr $(which travsr)
# or
export TRAVSR_BINARY=/path/to/travsr/target/release/travsr
```

**Platform support:** macOS (x86\_64 + arm64), Linux (x86\_64 + aarch64), Windows (x86\_64).
Pre-built binaries are available on the [Releases](https://github.com/Travsr-com/travsr/releases) page.

**MSRV:** Rust 1.90 (verified in CI on every commit).

---

## Troubleshooting

- **`not inside a git repository or a folder travsr init has indexed`**
  Run `travsr init` in the folder first. Git is optional: without it the folder is indexed in plain mode.

- **`not initialized: run travsr init`**
  Run `travsr init` in the repo root before using `graph`, `ask`, `status`, or `mcp`.

- **MCP server returns empty results in `--global` mode**
  Run `travsr repos` to verify the repo is registered and `Exists` shows `yes`.
  If missing, re-run `travsr init` in that repo.

- **Stale entries in `travsr repos` (Exists = no)**
  Safe to ignore; they are skipped automatically. They appear when a repo
  was deleted or moved after being indexed.

- **Binary not found after npm install?**
  Set `TRAVSR_BINARY=/path/to/travsr` to use a local build instead.

- **Corporate proxy blocks the postinstall download?**
  Same: set `TRAVSR_BINARY` to skip the remote fetch.

---

## Changelog

See [CHANGELOG.md](CHANGELOG.md) for the full release history.

---

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Issues and PRs welcome. Licensed under Apache 2.0.
