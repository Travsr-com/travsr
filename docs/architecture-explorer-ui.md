# Localhost architecture explorer

## Audit

The existing frontend is served by the CLI's Axum server. HTML, CSS and JavaScript are embedded in the binary. The repository graph is the VS Code extension's Cytoscape view, connected through a browser host adapter. All other screens use the common browser shell and the same query contracts as the CLI and MCP server. Keeping this architecture avoids a second graph renderer, a package installation step and a separate client build.

| Route | Existing workflow | Explorer integration |
| --- | --- | --- |
| /system | Federated repository graph and system tool queries | Expandable groups, search, evidence inspection and repository navigation |
| /, /health | Index diagnostics, daemon status, language coverage and maintenance actions | Shared navigation and repository selection, linked from the inspector |
| /architecture | Repository architecture report and rules | Shared navigation |
| /graph | Repository overview, file and symbol graphs, exports | Existing renderer and workflows, linked from the inspector |
| /callers | Symbol caller search | Inspector shortcut from symbols |
| /dependencies | File dependency and transitive dependency search | Inspector shortcut from files and symbols |
| /blast | Change-impact analysis | Inspector shortcut and federated query mode |
| /context | MCP context retrieval and token budgeting | Shared navigation and federated query mode |
| /path | Execution path between symbols | Shared navigation and federated query mode |
| /changes | Working-tree changes and impact | Shared navigation |
| /terminal | Allowlisted CLI commands and guarded actions | Shared navigation |
| /repos | Repository inventory and management | Shared navigation |

The former system view displayed the manifest graph, but searching replaced its entire graph. Manifest inspection was a list beneath the canvas, and cross-repository occurrences were unavailable as graph edges. Repository-level overview responses already aggregate file relationships into directory regions. The overview's root-level pseudo-package previously had no matching path prefix for drill-down.

## Implementation plan

1. Standardize the navigation surface, typography, controls, scope indication and responsive breakpoints across the embedded pages.
2. Use the existing Cytoscape renderer for the system explorer, with a repository tree, central graph and contextual inspector. Keep the root repository graph visible and load its children only when requested.
3. Extend the existing system graph query with repository, overview prefix, depth and provenance parameters. Add exact-file definition graphs using the read-only store and indexed edge reader. Support root-level files in the existing package drill.
4. Retain the catalog's repository identities. Qualify child IDs within the expanded hierarchy and keep directed dependency edges visible. Use the federated connection endpoint to display compiler-resolved references and source-syntax candidates with different styles. Show manifest version and provider commit.
5. Use the existing source endpoint for line previews, report source/index hash drift, and link to the existing repository analysis tools.
6. Validate real repositories and the isolated federation workspace, check browser responsiveness, and build the optimized CLI.

Browser access remains constrained by the same catalog scope that the CLI selects with `--global` or `--workspace`. The existing loopback host checks, CSP, source path confinement and action token apply to the explorer.

## Initial release verification

Headless Chrome at 1440 × 900 and 390 × 844 was used with the initial optimized build. timings are individual local observations, not a benchmark distribution.

| Observation | Result |
| --- | --- |
| Global repository graph HTTP request | 118 ms, 10 repositories, 1 manifest dependency |
| Initial global browser render after navigation | 327 ms |
| LoadBalancer → Rate-Limiter connection | 118 ms, 6 source-level occurrences |
| LoadBalancer expansion | 154 ms |
| LoadBalancer main.go definition query | 24 ms, 17 nodes, 11 edges |
| Four-repository fixture | 7 ms, 4 repositories, 3 dependencies |
| Gateway → auth connection | 11 ms, 1 compiler-resolved call |
| Travsr expansion | 762 ms, 74 visible nodes, 92 relationships |
| Mobile layout | 390 px viewport and document width, 364 px graph canvas |
| Existing routes | All 11 repository and analysis routes loaded |
| JavaScript exceptions | 0 |

The system reported partial coverage for the real registered repositories. The fixture provided an independent verified compiler-resolved relationship. The Go connection provided source-level candidates, which retain their own provenance.

## Optimized build verification

The later browser pass exercised actual repository tree expansion through file definitions, source inspection, browser back and forward navigation, symbol graph search, evidence filtering, zoom and fit controls, light and dark themes, and a federated execution path. It also loaded all legacy routes at desktop and mobile sizes. A tablet viewport of 768 × 1024 and a mobile viewport of 390 × 844 both had no horizontal document overflow. The source endpoint rejected a repository traversal request with HTTP 400.

| Observation | Result |
| --- | --- |
| System render after navigation | 317 ms, 10 repos, 8 disconnected |
| LoadBalancer expansion | 153 ms |
| Exact main.go definitions | 21 ms, 17 nodes, 11 edges |
| Federated execution path | 4 of 4 path symbols visible, gateway → auth → policy → audit |
| Travsr expansion | 652 ms, 75 nodes, 93 relationships |
| Kubernetes expansion alongside Travsr | 4,261 ms, 204 nodes, 969 relationships |
| All 11 analysis routes on mobile | Document width 390 px |
| Browser JavaScript exceptions | 0 |

The Kubernetes render indicates that dense graphs remain substantially more expensive than the typical repository overview. The explorer loads groups progressively and uses bounded query results. The current force-directed layout is synchronous, so very dense graphs may briefly delay interaction. The UI exposes fit, zoom, evidence filtering and selected-node focus controls.

Automated Rust checks passed with 21 UI server tests, 3 federation tests, 5 overview tests and the exact-file/root drill regression test. The loopback port test required local networking permission. No repository was reindexed or modified for these checks.

The optimized build is produced with:

```sh
cargo build --release -p travsr-cli --offline
target/release/travsr ui --global --port 7339
```

For a workspace, launch with `--workspace <workspace-directory>`. Catalog scope remains a launch-time boundary. Switching between unrestricted and workspace-restricted catalogs uses a separately scoped server. The explorer does not implement a hosted repository picker.

The final responsive layout reserves room for the minimap and refits after canvas size changes. For dense graphs on narrow mobile screens, it centers the selected node and its visible neighborhood, while Fit restores the complete graph. This behavior was checked on the 99-node LoadBalancer symbol-search view. Direct graph node and edge clicks opened their corresponding inspector panels.

The final embedded optimized binary passed the browser script again. Global first render was 304 ms, LoadBalancer expansion 160 ms, exact main.go definition retrieval 26 ms, Travsr expansion 629 ms, and Kubernetes expansion 4,233 ms. The selected mobile neighborhood had seven visible nodes within the 99-node search graph. The Rust workspace execution path still displayed all four steps, all mobile route widths remained 390 px, and Chrome reported zero JavaScript exceptions.

## Federated MCP follow-up

The [federated architecture intelligence contract](architecture-intelligence-mcp.md) documents the shared MCP, CLI and HTTP connection queries, the isolated verification workspace and a recipe for recreating its four independent Git repositories. The [verification report](benchmarks/architecture-federation-evidence.md) captures the architecture retrieved by an initialized MCP client, observed coverage gaps, regression results and before-and-after performance measurements.
