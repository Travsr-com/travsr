//! travsr-indexer — Tree-sitter + LSIF parsing pipeline.
//!
//! Turns source files on disk into `travsr-core::Node` / `Edge` records.
//! Sprint 1 supports TypeScript and TSX via tree-sitter.
//! Sprint 2 adds SHA-256 file hashing and repo-relative VName paths.

#![forbid(unsafe_code)]

// Parser modules now live in travsr-analysis (RFC-017).
// Re-export the bridge modules so callers (travsr-daemon) still compile.
pub use travsr_analysis::phase_b_dart;
pub use travsr_analysis::phase_b_python;
pub use travsr_analysis::phase_b_rust;
pub use travsr_analysis::phase_b_typescript;

pub mod callsite;
pub mod ffi; // thin re-export wrapper → travsr_analysis::ffi
mod ffi_resolver;
mod hash;
pub mod lsif;
pub mod ra_runner;
pub mod runner;
pub mod sandbox;
pub mod scip_unifier;

use std::path::Path;

use travsr_core::{EdgeKind, Language};

// ParseOutput and FfiMarker are now owned by travsr-analysis.
pub use ffi::{FfiMarker, FfiMarkerKind};
pub use ffi_resolver::FfiConfig;
pub use hash::{hash_bytes, hash_file};
pub use lsif::ingest as ingest_lsif;
pub use lsif::{
    ingest_g2 as ingest_lsif_g2, ingest_g2_from_reader as ingest_lsif_g2_from_reader,
    ingest_raw_from_reader as ingest_lsif_raw_from_reader, ingest_rust, ingest_rust_positional,
    ingest_rust_positional_from_reader, ingest_rust_raw, ingest_rust_raw_from_reader, ingest_scip,
    LsifG2Output,
};
pub use ra_runner::run_ra_lsif;
pub use runner::{
    bundled_lsif_emitter_available, emitter_missing, run_lsif_emitter, run_lsif_emitter_with_root,
    run_lsif_py_emitter, run_scip_python, synthesize_js_tsconfig, EmitterNotFound, JS_EXTENSIONS,
};
pub use travsr_analysis::ParseOutput;
pub use travsr_core::{Edge, Node};
pub use travsr_error::IndexError;

/// Public bridge for travsr-plugin-host wrappers (RFC-011 P5-S2).
pub fn typescript_parse(
    corpus: &str,
    path: &std::path::Path,
    vname_path: &str,
) -> anyhow::Result<ParseOutput> {
    travsr_analysis::typescript::parse(corpus, path, vname_path)
}
pub fn rust_parse(
    corpus: &str,
    path: &std::path::Path,
    vname_path: &str,
) -> anyhow::Result<ParseOutput> {
    travsr_analysis::rust::parse(corpus, path, vname_path)
}
pub fn python_parse(
    corpus: &str,
    path: &std::path::Path,
    vname_path: &str,
) -> anyhow::Result<ParseOutput> {
    travsr_analysis::python::parse(corpus, path, vname_path)
}
pub fn go_parse(
    corpus: &str,
    path: &std::path::Path,
    vname_path: &str,
) -> anyhow::Result<ParseOutput> {
    travsr_analysis::go::parse(corpus, path, vname_path)
}

/// Native Phase B for Dart: calls travsr-dart-index-emitter directly.
/// Bypasses the travsr-lang-dart sidecar to avoid a Dart AOT SIGABRT that
/// occurs when the emitter is a nested subprocess of the sandboxed sidecar.
///
/// "Native" here means "run as a direct child of the daemon" — NOT the catalog's
/// `native_phase_b` flag, which is `false` for Dart (catalog.rs). That flag marks
/// the in-process LSIF path (Rust/TS/JS/Python); Dart instead runs a first-party
/// SCIP emitter (an external Dart AOT binary) whose output goes through the
/// shared SCIP-unifier path, same as Kotlin/Swift/Obj-C.
pub fn phase_b_native_dart(
    corpus: &str,
    root: &std::path::Path,
) -> anyhow::Result<(
    Vec<travsr_core::Node>,
    Vec<travsr_core::Edge>,
    Vec<travsr_core::ScipRef>,
)> {
    phase_b_dart::extract_native_phase_b(corpus, root)
}

/// Native Phase B for Rust: Cargo.toml dep graph + tree-sitter call edges.
/// Zero external-tool downloads. LSIF enrichment is merged by the caller.
///
/// Returns `(nodes, edges, unresolved_calls)`. Cross-crate bare calls are in
/// `unresolved_calls`; the daemon resolves them using Phase A store nodes.
///
/// `files`: pre-walked `(abs_path, vname_path)` pairs (P6 — #329).
/// Pass `None` to fall back to a local directory walk.
pub fn phase_b_native_rust(
    corpus: &str,
    root: &std::path::Path,
    files: Option<&[(std::path::PathBuf, String)]>,
) -> anyhow::Result<phase_b_rust::NativePhaseB> {
    phase_b_rust::extract_native_phase_b(corpus, root, files)
}

/// Native Phase B for TypeScript: tree-sitter call + inheritance edges.
/// Zero external-tool downloads. LSIF enrichment is merged by the caller.
///
/// Returns `(nodes, edges, unresolved_calls)`. E4: call sites are `UnresolvedCall`s
/// (receiver type recovered where possible) resolved fail-closed by the daemon
/// against Phase A store nodes — no same-file leaf guesses that dangle cross-file.
///
/// `files`: pre-walked `(abs_path, vname_path)` pairs (P6 — #329).
/// Pass `None` to fall back to a local directory walk.
pub fn phase_b_native_typescript(
    corpus: &str,
    root: &std::path::Path,
    files: Option<&[(std::path::PathBuf, String)]>,
) -> anyhow::Result<(
    Vec<travsr_core::Node>,
    Vec<travsr_core::Edge>,
    Vec<travsr_core::UnresolvedCall>,
)> {
    phase_b_typescript::extract_native_phase_b(corpus, root, files)
}

/// Native Phase B for Python: tree-sitter call + inheritance edges.
/// Zero external-tool downloads. LSIF enrichment is merged by the caller.
///
/// Returns `(nodes, edges, unresolved_calls)`. E4: call sites are `UnresolvedCall`s
/// (receiver type recovered where possible) resolved fail-closed by the daemon
/// against Phase A store nodes — no same-file leaf guesses that dangle cross-file.
///
/// `files`: pre-walked `(abs_path, vname_path)` pairs (P6 — #329).
/// Pass `None` to fall back to a local directory walk.
pub fn phase_b_native_python(
    corpus: &str,
    root: &std::path::Path,
    files: Option<&[(std::path::PathBuf, String)]>,
) -> anyhow::Result<(
    Vec<travsr_core::Node>,
    Vec<travsr_core::Edge>,
    Vec<travsr_core::UnresolvedCall>,
)> {
    phase_b_python::extract_native_phase_b(corpus, root, files)
}

/// Resolve relative imports in `nodes` to `resolves-to` edges.
///
/// For each import node whose module specifier starts with `./` or `../`,
/// computes the target file's repo-relative vname path and emits an edge:
///   `import:./foo  --[resolves-to]-->  file:foo.ts`
///
/// Both `.ts` and `.tsx` candidates are emitted; only the one whose file node
/// was actually indexed will be reachable during graph traversal. Package
/// imports (e.g. `"vscode"`) are silently skipped.
///
/// `corpus` must match the corpus used when the file nodes were created so
/// that the target `NodeId`s resolve correctly (ARCH-102).
///
/// Call this after [`Indexer::parse_file_with_vname`] and persist the
/// returned edges alongside the parse output.
pub fn link_imports(nodes: &[Node], vname_path: &str, corpus: &str) -> Vec<Edge> {
    link_imports_aliased(nodes, vname_path, corpus, &[])
}

/// Like [`link_imports`] but also resolves tsconfig `paths` aliases. `aliases`
/// is a list of `(prefix, base)` pairs where `prefix` is the alias head with
/// its trailing slash (e.g. `"@/"`) and `base` is the repo-root-relative
/// replacement directory with its trailing slash (e.g. `"src/"`). An aliased
/// specifier such as `@/lib/auth` resolves against the repo root; relative
/// specifiers resolve against the importer's directory exactly as before.
///
/// Aliases come from [`parse_tsconfig_path_aliases`]; passing `&[]` reproduces
/// the relative-only behaviour of [`link_imports`].
pub fn link_imports_aliased(
    nodes: &[Node],
    vname_path: &str,
    corpus: &str,
    aliases: &[(String, String)],
) -> Vec<Edge> {
    let parent = match std::path::Path::new(vname_path).parent() {
        Some(p) => p,
        None => return Vec::new(),
    };

    // #610: only `ts`/`tsx` used to be tried, so no JavaScript import ever
    // resolved — `./animal` from a `.js` file produced candidates for
    // `animal.ts` and `animal.tsx`, neither of which exists in a JS project.
    // That broke JS dependency traversal for *both* module styles, not only
    // CommonJS.
    //
    // Candidates are scoped by the importer's own extension rather than
    // emitting the whole family for everyone: each one is a speculative edge
    // whose target node may never be created, and `fsck` counts those as
    // orphans. A TypeScript file still gets `js` too, since `allowJs` interop
    // is common in real projects. (Loop-invariant: computed once here.)
    let importer_ext = std::path::Path::new(vname_path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let candidates: &[&str] = match importer_ext {
        "js" | "jsx" | "mjs" | "cjs" => &["js", "jsx", "mjs", "cjs"],
        _ => &["ts", "tsx", "js"],
    };

    let mut edges = Vec::new();

    for node in nodes {
        if node.kind != "import" {
            continue;
        }
        let Some(module) = node.vname.signature.strip_prefix("import:") else {
            continue;
        };

        // Resolve to a repo-relative path with no extension. Relative specifiers
        // (`./x`, `../x`) resolve against the importer's directory; a tsconfig
        // `paths` alias (`@/x`) resolves against the repo root. Anything else
        // (bare package imports like `react`) does not point at a project file.
        let normalized = if module.starts_with("./") || module.starts_with("../") {
            normalize_vname_path(&parent.join(module))
        } else if let Some(rewritten) = rewrite_import_alias(module, aliases) {
            normalize_vname_path(std::path::Path::new(&rewritten))
        } else {
            continue;
        };

        for ext in candidates.iter().copied() {
            let candidate = normalized.with_extension(ext);
            let candidate_str = candidate.to_string_lossy().replace('\\', "/");
            let target = travsr_analysis::emit::file_node(corpus, &candidate_str);
            edges.push(travsr_analysis::emit::resolves_to_edge(node.id, target.id));
        }
    }

    edges
}

/// Rewrite a tsconfig-aliased module specifier to a repo-root-relative path, or
/// `None` when no alias prefix matches. With `("@/", "src/")`, `@/lib/auth`
/// becomes `src/lib/auth`.
///
/// When several alias prefixes match (e.g. both `@/` and `@/components/` for
/// `@/components/Button`), the longest prefix wins, so a more specific alias is
/// never shadowed by a less specific one. Distinct prefixes that both match a
/// given specifier always differ in length, so the winner is unambiguous and
/// the result does not depend on the order of `aliases`.
fn rewrite_import_alias(module: &str, aliases: &[(String, String)]) -> Option<String> {
    aliases
        .iter()
        .filter_map(|(prefix, base)| {
            module
                .strip_prefix(prefix.as_str())
                .map(|rest| (prefix.len(), format!("{base}{rest}")))
        })
        .max_by_key(|(prefix_len, _)| *prefix_len)
        .map(|(_, rewritten)| rewritten)
}

/// Normalize a JSONC string (the tsconfig dialect: `//` line comments, `/* */`
/// block comments, and trailing commas) into strict JSON that `serde_json` can
/// parse. String literals are copied verbatim, including comment-looking and
/// comma substrings and escaped quotes, so only structural tokens are touched.
/// A malformed result still parses to nothing downstream, so this never widens
/// what counts as a valid config; it only stops rejecting legal tsconfig.
fn strip_jsonc(input: &str) -> String {
    let b = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    let mut in_string = false;

    // Advance `j` past spaces, line comments and block comments; used both as
    // the main scan's comment skipper and the trailing-comma lookahead.
    fn skip_gap(b: &[u8], mut j: usize) -> usize {
        loop {
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            if j + 1 < b.len() && b[j] == b'/' && b[j + 1] == b'/' {
                j += 2;
                while j < b.len() && b[j] != b'\n' {
                    j += 1;
                }
            } else if j + 1 < b.len() && b[j] == b'/' && b[j + 1] == b'*' {
                j += 2;
                while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') {
                    j += 1;
                }
                j = (j + 2).min(b.len());
            } else {
                return j;
            }
        }
    }

    while i < b.len() {
        let c = b[i];
        if in_string {
            out.push(c);
            if c == b'\\' && i + 1 < b.len() {
                out.push(b[i + 1]);
                i += 2;
                continue;
            }
            if c == b'"' {
                in_string = false;
            }
            i += 1;
        } else if c == b'"' {
            in_string = true;
            out.push(c);
            i += 1;
        } else if c == b'/' && i + 1 < b.len() && (b[i + 1] == b'/' || b[i + 1] == b'*') {
            i = skip_gap(b, i);
        } else if c == b','
            && b.get(skip_gap(b, i + 1))
                .is_some_and(|&n| n == b'}' || n == b']')
        {
            // Trailing comma before the next `}`/`]`: drop it.
            i += 1;
        } else {
            out.push(c);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Read `{repo_root}/tsconfig.json` (or `jsconfig.json` when no tsconfig is
/// present) and return its `compilerOptions.paths` wildcard aliases as
/// `(prefix, base)` pairs, resolved against `baseUrl` (default `"."`). Only the
/// common single-target wildcard form is handled:
///
/// ```text
/// "paths": { "@/*": ["./src/*"] }   baseUrl "."   ->   ("@/", "src/")
/// ```
///
/// `jsconfig.json` is the JavaScript convention for the same schema (a JS
/// `create-next-app` ships one and no tsconfig), so a JS-only repo gets alias
/// resolution too. tsconfig wins when both exist.
///
/// Returns empty on a missing, unreadable, or malformed config, or one with
/// no `paths`. Non-wildcard and multi-target entries are skipped. The config is
/// read as JSONC (comments and trailing commas tolerated), matching how
/// TypeScript's own loader reads tsconfig and the LSIF emitter's
/// `ts.readConfigFile`; without that a hand-written tsconfig would resolve
/// aliases for call edges (the emitter) but not for file import edges (here).
pub fn parse_tsconfig_path_aliases(repo_root: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(repo_root.join("tsconfig.json"))
        .or_else(|_| std::fs::read_to_string(repo_root.join("jsconfig.json")))
    else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&strip_jsonc(&text)) else {
        return Vec::new();
    };
    let opts = &json["compilerOptions"];
    let base_url = opts["baseUrl"].as_str().unwrap_or(".");
    let Some(paths) = opts["paths"].as_object() else {
        return Vec::new();
    };

    let mut aliases = Vec::new();
    for (key, targets) in paths {
        let (Some(key_prefix), Some(first_target)) = (
            key.strip_suffix('*'),
            targets
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.as_str()),
        ) else {
            continue;
        };
        let Some(target_prefix) = first_target.strip_suffix('*') else {
            continue;
        };
        let joined = normalize_vname_path(&Path::new(base_url).join(target_prefix));
        let mut base = joined.to_string_lossy().replace('\\', "/");
        if !base.is_empty() && !base.ends_with('/') {
            base.push('/');
        }
        aliases.push((key_prefix.to_string(), base));
    }
    aliases
}

/// Resolve within-crate Rust `use` paths and file-module declarations to
/// `resolves-to` edges.
///
/// For `use self::foo::bar` / `use super::baz`, emits:
/// ```text
/// use:self::foo::bar  --[resolves-to]-->  file:dir/foo/bar.rs
/// use:self::foo::bar  --[resolves-to]-->  file:dir/foo/bar/mod.rs
/// ```
///
/// For `filemod:foo` (from `mod foo;` declarations), emits:
/// ```text
/// filemod:foo  --[resolves-to]-->  file:dir/foo.rs
/// filemod:foo  --[resolves-to]-->  file:dir/foo/mod.rs
/// ```
///
/// Both candidate paths are always emitted; only the one whose `file:` node was
/// actually indexed will be reachable during graph traversal.
///
/// `crate::` paths resolve against the crate root's directory (#1130): `src/`,
/// `src/bin/` for a binary, or the `tests/`, `examples/` or `benches/`
/// directory a file sits in, taken from `vname_path` here and from the nearest
/// `Cargo.toml` by [`link_imports_rust_fs`]. External crate paths (e.g. `use std::fmt`, `use
/// tokio::Runtime`) are silently skipped: cross-crate resolution is provided by
/// LSIF. Wildcard imports (`use foo::*`) are also skipped.
///
/// The last segment of a path may be a module or an item in one
/// (`use super::files::CLI_SLOT_WAIT` is a constant in `files.rs`), so both
/// readings are emitted as candidates. Paths resolve from the *module's*
/// directory: an ordinary `foo.rs` keeps its submodules in `foo/` and its
/// parent's items beside it, while `mod.rs`, `lib.rs` and `main.rs` are their
/// directory's module (#1130: `super::` from `ui/terminal.rs` used to resolve
/// one directory too high, so no Rust `use` ever reached a file).
///
/// `corpus` must match the corpus used when file nodes were indexed (ARCH-102).
///
/// Call this after [`Indexer::parse_file_with_vname`] for `.rs` files and
/// persist the returned edges alongside the parse output.
pub fn link_imports_rust(nodes: &[Node], vname_path: &str, corpus: &str) -> Vec<Edge> {
    link_rust(nodes, vname_path, corpus, None, &[])
}

/// [`link_imports_rust`] with the repository on disk: the crate a file belongs
/// to is taken from the nearest `Cargo.toml` above it instead of guessed from
/// the path, so a package nested under a top-level `src/` (rust-lang/rust's
/// `src/tools/clippy/tests/ui.rs`) and a multi-file test or binary
/// (`tests/foo/main.rs`) resolve against their own crate root. Paths with no
/// manifest above them fall back to the path-only rules.
pub fn link_imports_rust_fs(
    nodes: &[Node],
    vname_path: &str,
    corpus: &str,
    repo_root: &Path,
    crates: &[(String, std::path::PathBuf)],
) -> Vec<Edge> {
    link_rust(nodes, vname_path, corpus, Some(repo_root), crates)
}

/// The library crates of a Cargo workspace, as `(identifier, src dir)` pairs
/// for [`link_imports_rust_fs`] (#1120): a member's `[lib] name`, else its
/// package name with `-` read as `_`, mapped to its repo-relative `src/`.
/// Members come from the root manifest's `[workspace] members`, as exact paths
/// or a trailing `dir/*`, less `[workspace] exclude`; only members with a lib
/// root on disk (`[lib] path`, else `src/lib.rs`) are importable.
/// Empty without a root `Cargo.toml`. Read once per batch, like
/// [`parse_tsconfig_path_aliases`].
pub fn rust_workspace_crates(repo_root: &Path) -> Vec<(String, std::path::PathBuf)> {
    let read = |dir: &Path| -> Option<toml::Value> {
        let text = std::fs::read_to_string(repo_root.join(dir).join("Cargo.toml")).ok()?;
        toml::from_str(&text).ok()
    };
    let Some(root) = read(Path::new("")) else {
        return Vec::new();
    };
    let mut dirs: Vec<std::path::PathBuf> = vec![std::path::PathBuf::new()];
    let list = |key: &str| -> Vec<String> {
        root.get("workspace")
            .and_then(|w| w.get(key))
            .and_then(|m| m.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|m| m.as_str())
                    .map(|m| m.trim_end_matches('/').to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let exclude = list("exclude");
    for m in &list("members") {
        match m.strip_suffix("/*") {
            Some(parent) => {
                let Ok(entries) = std::fs::read_dir(repo_root.join(parent)) else {
                    continue;
                };
                let mut subs: Vec<_> = entries
                    .filter_map(|e| e.ok())
                    .map(|e| Path::new(parent).join(e.file_name()))
                    .collect();
                subs.sort();
                dirs.extend(subs);
            }
            None => dirs.push(std::path::PathBuf::from(m)),
        }
    }
    dirs.retain(|d| !exclude.iter().any(|e| Path::new(e) == d));
    let mut out = Vec::new();
    for dir in dirs {
        let Some(manifest) = read(&dir) else {
            continue;
        };
        let lib = dir.join(
            manifest
                .get("lib")
                .and_then(|l| l.get("path"))
                .and_then(|p| p.as_str())
                .unwrap_or("src/lib.rs"),
        );
        if !repo_root.join(&lib).is_file() {
            continue;
        }
        let name = manifest
            .get("lib")
            .and_then(|l| l.get("name"))
            .or_else(|| manifest.get("package").and_then(|p| p.get("name")))
            .and_then(|n| n.as_str());
        if let Some(name) = name {
            let src = lib.parent().unwrap_or(&dir);
            out.push((name.replace('-', "_"), normalize_vname_path(src)));
        }
    }
    out
}

fn link_rust(
    nodes: &[Node],
    vname_path: &str,
    corpus: &str,
    repo: Option<&Path>,
    crates: &[(String, std::path::PathBuf)],
) -> Vec<Edge> {
    let file = Path::new(vname_path);
    let Some(dir) = file.parent() else {
        return Vec::new();
    };
    let crate_root = crate_root_dir(file, repo);
    let module = RustModule {
        file,
        self_dir: rust_module_dir(file, dir, crate_root.as_deref()),
        crate_root,
        crates,
        child_mods: nodes
            .iter()
            .filter_map(|n| n.vname.signature.strip_prefix("filemod:"))
            .collect(),
    };

    let mut edges = Vec::new();
    let mut link = |from, path: &str| {
        let target_id = rust_file_node_id(corpus, path);
        edges.push(Edge::new(from, target_id, EdgeKind::ResolvesTo));
    };

    for node in nodes {
        match node.kind.as_str() {
            "import" => {
                let Some(path) = node.vname.signature.strip_prefix("use:") else {
                    continue;
                };
                // Wildcards (`use foo::*`) cannot resolve to a specific file.
                if path.ends_with("::*") || path == "*" {
                    continue;
                }
                for candidate in resolve_rust_use(path, &module) {
                    link(node.id, &candidate);
                }
            }
            "file-module" => {
                // `mod foo;`: resolve to foo.rs / foo/mod.rs in the declaring
                // module's directory (`bar.rs` keeps it in `bar/`, #1130).
                let Some(name) = node.vname.signature.strip_prefix("filemod:") else {
                    continue;
                };
                let base = normalize_vname_path(&module.self_dir.join(name));
                for candidate in rust_candidate_paths(&base) {
                    link(node.id, &candidate);
                }
            }
            _ => {}
        }
    }

    edges
}

/// What `use` resolution needs to know about the importing file, worked out
/// once per file.
struct RustModule<'a> {
    file: &'a Path,
    /// The directory holding this module's children ([`rust_module_dir`]).
    self_dir: std::path::PathBuf,
    /// The directory `crate::` resolves against ([`crate_root_dir`]).
    crate_root: Option<std::path::PathBuf>,
    /// The workspace's library crates ([`rust_workspace_crates`]).
    crates: &'a [(String, std::path::PathBuf)],
    /// The modules this file declares with `mod foo;`.
    child_mods: Vec<&'a str>,
}

/// Resolve a within-crate Rust `use` path to candidate repo-relative file
/// paths. Empty for external crates and wildcards.
///
/// Starting directory (the module's own, see [`link_imports_rust`]):
/// - `self::`  : the module's directory (`{dir}` for `mod.rs`/`lib.rs`/
///   `main.rs`, `{dir}/{stem}` for `{stem}.rs`);
/// - `super::` : one module up per `super` (`{dir}`'s parent for `mod.rs`-like
///   files, `{dir}` for `{stem}.rs`);
/// - `crate::` : the crate root's directory ([`crate_root_dir`]), skipped when
///   the path is in no crate layout.
///
/// Then the remaining segments, read twice: all of them as modules
/// (`super::files` -> `files`), and all but the last, which is then an item
/// (`super::files::CONST` -> `files`). Deeper prefixes are not emitted, so a
/// nested path does not also link every enclosing module. With one segment
/// the item reading names the starting module itself (`use super::ApiError`
/// is an item of `ui.rs` or `ui/mod.rs`; `use crate::Config` one of `lib.rs`
/// or `main.rs`), so that module's file is the candidate.
fn resolve_rust_use(use_path: &str, module: &RustModule<'_>) -> Vec<String> {
    let (base, rest) = if let Some(rest) = use_path.strip_prefix("self::") {
        (module.self_dir.clone(), rest)
    } else if use_path.starts_with("super::") {
        let mut base = module.self_dir.clone();
        let mut rest = use_path;
        while let Some(stripped) = rest.strip_prefix("super::") {
            match base.parent() {
                Some(p) => base = p.to_path_buf(),
                None => return Vec::new(),
            }
            rest = stripped;
        }
        (base, rest)
    } else if let Some(rest) = use_path.strip_prefix("crate::") {
        match &module.crate_root {
            Some(root) => (root.clone(), rest),
            None => return Vec::new(),
        }
    } else {
        // A sibling workspace crate (`kestrel_store::Store`, #1120) resolves as
        // `crate::` inside that crate, and a module this file declares
        // (`mod ffi; use ffi::X;`, Rust 2018) as `self::`. Any other bare
        // identifier (`std::`, `serde::`) is not in this repo.
        let (head, rest) = use_path.split_once("::").unwrap_or((use_path, ""));
        if !rest.is_empty() && module.child_mods.contains(&head) {
            return resolve_rust_use(&format!("self::{use_path}"), module);
        }
        let Some((_, src)) = module.crates.iter().find(|(name, _)| name == head) else {
            return Vec::new();
        };
        let sibling = RustModule {
            file: module.file,
            self_dir: src.clone(),
            crate_root: Some(src.clone()),
            crates: &[],
            child_mods: Vec::new(),
        };
        return resolve_rust_use(&format!("crate::{rest}"), &sibling);
    };
    if rest.is_empty() {
        return Vec::new();
    }
    let segments: Vec<&str> = rest.split("::").filter(|s| !s.is_empty()).collect();
    let mut out: Vec<String> = Vec::new();
    let mut push = |p: String| {
        if !out.contains(&p) {
            out.push(p);
        }
    };
    for take in [segments.len(), segments.len().saturating_sub(1)] {
        if take == 0 {
            for p in module_files(&base, module) {
                push(p);
            }
            continue;
        }
        let mut path = base.clone();
        for seg in &segments[..take] {
            path.push(seg);
        }
        for p in rust_candidate_paths(&normalize_vname_path(&path)) {
            push(p);
        }
    }
    out
}

/// The files that can hold the module whose children live in `dir`.
///
/// At the crate root that is the crate's root file: `lib.rs` or `main.rs` in
/// `src/`, `main.rs` in a multi-file binary, test, example or bench. A flat
/// `tests/foo.rs` (or `src/bin/foo.rs`) is its own crate root, so a path back
/// to it from that file names nothing new, and from a module of it the root
/// file is not known; both give nothing. Anywhere else it is `{dir}.rs` or
/// `{dir}/mod.rs`. The importing file itself is never a candidate.
fn module_files(dir: &Path, module: &RustModule<'_>) -> Vec<String> {
    let dir = normalize_vname_path(dir);
    let files: Vec<String> = if module.crate_root.as_deref() == Some(dir.as_path()) {
        let last = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if root_dir_holds_crate_roots(&dir) {
            Vec::new()
        } else if last == "src" {
            let roots: Vec<String> = ["lib.rs", "main.rs"]
                .iter()
                .map(|f| slash_path(&dir.join(f)))
                .collect();
            // From `lib.rs` or `main.rs` itself, `crate::` names that file;
            // the other root is a different crate (review of #1132).
            if roots.contains(&slash_path(module.file)) {
                Vec::new()
            } else {
                roots
            }
        } else {
            vec![slash_path(&dir.join("main.rs"))]
        }
    } else if dir.as_os_str().is_empty() {
        Vec::new()
    } else {
        rust_candidate_paths(&dir).to_vec()
    };
    let me = slash_path(module.file);
    files.into_iter().filter(|f| *f != me).collect()
}

fn slash_path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// The directory that holds a Rust file's child modules: its own directory for
/// `mod.rs`, `lib.rs`, `main.rs`, `build.rs` and any other crate root (a flat
/// `tests/foo.rs`, `src/bin/foo.rs`), else `{dir}/{stem}` (Rust 2018 module
/// layout: `bar.rs` keeps `mod foo;` in `bar/foo.rs`).
fn rust_module_dir(file: &Path, dir: &Path, crate_root: Option<&Path>) -> std::path::PathBuf {
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let is_crate_root = matches!(stem, "lib" | "main")
        || file.file_name().is_some_and(|n| n == "build.rs")
        || crate_root.is_some_and(|root| root == dir && root_dir_holds_crate_roots(root));
    if stem == "mod" || is_crate_root {
        dir.to_path_buf()
    } else {
        dir.join(stem)
    }
}

/// Whether every `.rs` directly in `dir` is a crate root of its own: an
/// integration test, example or bench, or a `src/bin` binary. Not `src/`,
/// where only `lib.rs` / `main.rs` are (review of #1132).
fn root_dir_holds_crate_roots(dir: &Path) -> bool {
    let last = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    matches!(last, "tests" | "examples" | "benches")
        || (last == "bin"
            && dir
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|n| n == "src"))
}

/// The directory `crate::` paths resolve against for a repo-relative Rust
/// path, or `None` when it is in no recognisable crate layout.
///
/// With the repository on disk (`repo`), the package is the nearest directory
/// above the file holding a `Cargo.toml`, and the file's place in it decides,
/// as Cargo does: `tests/`, `examples/` or `benches/` (or a subdirectory of
/// one with its own `main.rs`), `src/bin/` (likewise), else `src/`.
///
/// Without one, or with no manifest above the file, the path alone decides:
/// - a `tests/`, `examples/` or `benches/` directory that is not inside `src/`
///   (each file there is its own crate, rooted in that directory);
/// - `src/bin/` for a binary there;
/// - otherwise the last `src/`;
/// - and for a `main.rs` directly in a subdirectory of one of the first two,
///   that subdirectory (`src/bin/tool/main.rs`, `tests/foo/main.rs`).
///
/// The path alone cannot tell a package nested under a top-level `src/` from a
/// module inside a crate's `src/`, which is why the daemon uses the manifest.
fn crate_root_dir(file: &Path, repo: Option<&Path>) -> Option<std::path::PathBuf> {
    if let Some(root) = repo.and_then(|repo| crate_root_from_manifest(file, repo)) {
        return Some(root);
    }
    let root = crate_root_from_path(file)?;
    let dir = file.parent()?;
    let is_subdir_main = file.file_name().is_some_and(|n| n == "main.rs")
        && dir.parent() == Some(root.as_path())
        && root_dir_holds_crate_roots(&root);
    Some(if is_subdir_main {
        dir.to_path_buf()
    } else {
        root
    })
}

fn crate_root_from_manifest(file: &Path, repo: &Path) -> Option<std::path::PathBuf> {
    let dir = file.parent()?;
    let package = dir
        .ancestors()
        .find(|d| repo.join(d).join("Cargo.toml").is_file())?;
    let rel = dir.strip_prefix(package).ok()?;
    let comps: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
    let has_main = |sub: &Path| repo.join(sub).join("main.rs").is_file();
    // `{base}/{name}/main.rs` is a crate of its own; anything else under
    // `{base}` belongs to the crate rooted in `{base}`.
    let multi_file = |base: std::path::PathBuf, sub: Option<&&str>| match sub {
        Some(name) if has_main(&base.join(name)) => base.join(name),
        _ => base,
    };
    match comps.as_slice() {
        [] if file.file_name().is_some_and(|n| n == "build.rs") => Some(package.to_path_buf()),
        [layout, rest @ ..] if matches!(*layout, "tests" | "examples" | "benches") => {
            Some(multi_file(package.join(layout), rest.first()))
        }
        ["src", "bin", rest @ ..] => {
            Some(multi_file(package.join("src").join("bin"), rest.first()))
        }
        ["src", ..] => Some(package.join("src")),
        _ => None,
    }
}

fn crate_root_from_path(file: &Path) -> Option<std::path::PathBuf> {
    let comps: Vec<_> = file
        .parent()
        .map(|p| p.components().collect())
        .unwrap_or_default();
    let name = |i: usize| comps[i].as_os_str().to_str().unwrap_or("");
    let first_src = (0..comps.len()).find(|&i| name(i) == "src");
    // A tests/examples/benches directory beside src/, not a module inside it.
    let crate_dir = (0..comps.len()).rev().find(|&i| {
        matches!(name(i), "tests" | "examples" | "benches") && first_src.map_or(true, |s| i < s)
    });
    let last_src = (0..comps.len()).rev().find(|&i| name(i) == "src");
    let end = match (crate_dir, last_src) {
        (Some(t), _) => t,
        (None, Some(s)) if s + 1 < comps.len() && name(s + 1) == "bin" => s + 1,
        (None, Some(s)) => s,
        (None, None) => return None,
    };
    Some(comps[..=end].iter().collect())
}

/// Returns the two candidate repo-relative file paths for a Rust module:
/// `{base}.rs` (flat file) and `{base}/mod.rs` (directory module).
fn rust_candidate_paths(base: &std::path::Path) -> [String; 2] {
    let flat = base
        .with_extension("rs")
        .to_string_lossy()
        .replace('\\', "/");
    let dir_mod = base.join("mod.rs").to_string_lossy().replace('\\', "/");
    [flat, dir_mod]
}

/// NodeId for a Rust `file:` node — must match the VName emitted by
/// `rust_file_node()` in rust.rs (language="rust", root="", signature="file").
/// If either side changes, the ResolvesTo edges produced here will point to
/// the wrong NodeId and traversal will silently miss cross-file links.
fn rust_file_node_id(corpus: &str, path: &str) -> travsr_core::NodeId {
    travsr_core::VName::new(corpus, "", path, "rust", "file").id()
}

/// Resolve Python import statements in `nodes` to `ResolvesTo` edges.
///
/// For each `import` node, converts the signature specifier to one or two
/// candidate repo-relative file paths and emits `ResolvesTo` edges:
/// ```text
/// import:os         --[resolves-to]-->  os.py
/// import:os         --[resolves-to]-->  os/__init__.py
/// import:.utils     --[resolves-to]-->  {dir}/utils.py          (relative, level 1)
/// import:..pkg      --[resolves-to]-->  {parent_dir}/pkg.py     (relative, level 2)
/// import:.          --[resolves-to]-->  {dir}/__init__.py        (bare dot)
/// ```
///
/// Both `.py` and `/__init__.py` candidates are always emitted; only the one
/// whose `file:` node was indexed will be reachable in the graph. Third-party
/// imports (stdlib, site-packages) produce dangling edges that are harmless —
/// use [`link_imports_python_fs`] to filter them out when `repo_root` is available.
///
/// `corpus` must match the corpus used when file nodes were indexed (ARCH-102).
pub fn link_imports_python(nodes: &[Node], vname_path: &str, corpus: &str) -> Vec<Edge> {
    let dir = match Path::new(vname_path).parent() {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut edges = Vec::new();
    for node in nodes {
        if node.kind != "import" {
            continue;
        }
        let Some(spec) = node.vname.signature.strip_prefix("import:") else {
            continue;
        };
        for candidate in py_resolve_import_candidates(spec, dir) {
            edges.push(Edge::new(
                node.id,
                py_file_node_id(corpus, &candidate),
                EdgeKind::ResolvesTo,
            ));
        }
    }
    edges
}

/// Filesystem-aware variant of [`link_imports_python`] that filters out edges
/// whose target file does not exist under `repo_root`.
///
/// This eliminates dangling edges for stdlib and third-party imports without
/// inspecting site-packages. The heuristic: if neither `{repo_root}/{mod}.py`
/// nor `{repo_root}/{mod}/__init__.py` exists on disk, the import is external.
///
/// `repo_root` is always available in `travsr-daemon`; use this variant there.
/// Use the pure [`link_imports_python`] in tests or when FS access is undesirable.
pub fn link_imports_python_fs(
    nodes: &[Node],
    vname_path: &str,
    corpus: &str,
    repo_root: &std::path::Path,
) -> Vec<Edge> {
    let dir = match Path::new(vname_path).parent() {
        Some(p) => p,
        None => return Vec::new(),
    };
    let mut edges = Vec::new();
    for node in nodes {
        if node.kind != "import" {
            continue;
        }
        let Some(spec) = node.vname.signature.strip_prefix("import:") else {
            continue;
        };
        for candidate in py_resolve_import_candidates(spec, dir) {
            if repo_root.join(&candidate).exists() {
                edges.push(Edge::new(
                    node.id,
                    py_file_node_id(corpus, &candidate),
                    EdgeKind::ResolvesTo,
                ));
            }
        }
    }
    edges
}

/// Compute candidate repo-relative file paths for a Python import specifier.
///
/// Absolute (`"os.path"`) → `["os/path.py", "os/path/__init__.py"]`
/// Relative (`".utils"`)  → `["{dir}/utils.py", "{dir}/utils/__init__.py"]`
/// Bare dot (`"."`)       → `["{dir}/__init__.py"]`
fn py_resolve_import_candidates(spec: &str, dir: &std::path::Path) -> Vec<String> {
    if spec.starts_with('.') {
        py_resolve_relative_candidates(spec, dir)
    } else {
        py_resolve_absolute_candidates(spec)
    }
}

fn py_resolve_absolute_candidates(spec: &str) -> Vec<String> {
    let base: std::path::PathBuf = spec.split('.').collect();
    let flat = base
        .with_extension("py")
        .to_string_lossy()
        .replace('\\', "/");
    let pkg = base
        .join("__init__.py")
        .to_string_lossy()
        .replace('\\', "/");
    vec![flat, pkg]
}

fn py_resolve_relative_candidates(spec: &str, dir: &std::path::Path) -> Vec<String> {
    let level = spec.chars().take_while(|&c| c == '.').count();
    let module_part = &spec[level..];

    // Level 1 = same package (dir), level 2 = parent, etc.
    let mut anchor = dir.to_path_buf();
    for _ in 0..level.saturating_sub(1) {
        anchor = match anchor.parent() {
            Some(p) => p.to_path_buf(),
            None => return Vec::new(),
        };
    }

    if module_part.is_empty() {
        // `from . import X` → the package __init__.py
        let pkg = normalize_vname_path(&anchor.join("__init__.py"))
            .to_string_lossy()
            .replace('\\', "/");
        vec![pkg]
    } else {
        let segments: std::path::PathBuf = module_part.split('.').collect();
        let base = normalize_vname_path(&anchor.join(segments));
        let flat = base
            .with_extension("py")
            .to_string_lossy()
            .replace('\\', "/");
        let pkg = base
            .join("__init__.py")
            .to_string_lossy()
            .replace('\\', "/");
        vec![flat, pkg]
    }
}

/// NodeId for a Python `file:` node — must match the VName emitted by
/// `python::py_file_node` (language="python", root="", signature="file").
/// If either side changes, ResolvesTo edges produced here will point to the
/// wrong NodeId and traversal will silently miss cross-file links.
fn py_file_node_id(corpus: &str, path: &str) -> travsr_core::NodeId {
    travsr_core::VName::new(corpus, "", path, "python", "file").id()
}

/// Resolve Go import paths in `nodes` to `ResolvesTo` edges.
///
/// Go import paths are module-qualified (e.g. `"github.com/foo/bar"`). Without
/// a full module graph, we cannot reliably map them to local file paths — that
/// is deferred to Phase 4 (Go LSIF). This function handles only the two
/// resolvable cases:
///
/// 1. **Same-module imports** — when `module_root` is `Some((module_path, repo_root))`,
///    an import whose path starts with `module_path` is mapped to a local
///    directory:
///    ```text
///    import:github.com/foo/bar/pkg/util
///      --[resolves-to]-->  pkg/util/{any}.go   (represented as pkg/util/ dir node)
///    ```
///    Actually we emit two candidate `file:` edges using `{rel_dir}` ↔ no single
///    file is canonical, so we emit a ResolvesTo edge to every `*.go` file node
///    we have indexed under that directory — this is approximated as an edge to
///    a synthetic `file:` node whose path is `{rel_dir}` (a dir placeholder that
///    never matches a real indexed node but is harmless).
///
/// 2. **Relative imports** — Go does not support relative imports (`./foo`) in
///    module mode; this case does not arise in practice.
///
/// `cgo` pseudo-package (`import:C`) is always skipped — it was already filtered
/// by the parser.
///
/// **DEBT-018:** Full cross-module resolution requires go.mod parsing and is
/// deferred to Phase 4 Go LSIF sprint.
///
/// `corpus` must match the corpus used when file nodes were indexed (ARCH-102).
pub fn link_imports_go(
    nodes: &[Node],
    _vname_path: &str,
    corpus: &str,
    module_root: Option<(&str, &str)>,
) -> Vec<Edge> {
    let mut edges = Vec::new();

    for node in nodes {
        if node.kind != "import" {
            continue;
        }
        let Some(import_path) = node.vname.signature.strip_prefix("import:") else {
            continue;
        };
        // Skip cgo (already filtered by parser, but defensive).
        if import_path == "C" {
            continue;
        }
        // If we have a module root, attempt same-module resolution.
        if let Some((module_path, _repo_root)) = module_root {
            if let Some(rel) = import_path.strip_prefix(module_path) {
                // Strip leading slash separator.
                let rel = rel.trim_start_matches('/');
                if !rel.is_empty() {
                    // Emit a ResolvesTo edge to a synthetic directory placeholder.
                    // The daemon can use this to scope BFS traversal to all .go
                    // files under the directory once LSIF is wired (Phase 4).
                    let target_id = travsr_core::VName::new(corpus, "", rel, "go", "file").id();
                    edges.push(Edge::new(node.id, target_id, EdgeKind::ResolvesTo));
                }
            }
        }
        // stdlib and third-party imports produce no edges — dangling refs would
        // be harmless but add noise. Phase 4 LSIF provides semantic resolution.
    }

    edges
}

/// Emit intra-package co-file `Depends` edges for Go.
///
/// In Go, files within the same package share the namespace without import
/// statements. Each file parsed by `go::parse` emits a `go-pkg` node whose
/// VName path is the parent directory — so every file in `strategies/` produces
/// the same `go-pkg` NodeId regardless of which file is being parsed.
///
/// This function groups `file` nodes that share a `go-pkg` node (via
/// `DefinesBinding` edges) and emits `file_B --Depends--> file_A` for every
/// ordered pair (B ≠ A). Blast-radius Phase 1 follows these `Depends` edges
/// during reverse BFS, so all co-package siblings appear in the affected set.
///
/// Call this once, after ALL Go files in the repo have been parsed, so that
/// the complete package group is visible.
///
/// # DEBT-024
/// Incremental reindex (`reindex_files`) does not call this function — the same
/// limitation as FFI resolution. A full `travsr init` is required after adding
/// or removing a `.go` file from a package to refresh co-package edges.
///
/// # Complexity
/// O(N + E) where N = nodes, E = edges in the slice.
pub fn link_go_copackage_edges(nodes: &[Node], edges: &[Edge]) -> Vec<Edge> {
    use std::collections::HashMap;

    // Index node kind by NodeId — O(N).
    let kind_of: HashMap<travsr_core::NodeId, &str> =
        nodes.iter().map(|n| (n.id, n.kind.as_str())).collect();

    // Build pkg_node_id → Vec<file_node_id> from DefinesBinding edges — O(E).
    let mut pkg_to_files: HashMap<travsr_core::NodeId, Vec<travsr_core::NodeId>> = HashMap::new();
    for edge in edges {
        if edge.kind != EdgeKind::DefinesBinding {
            continue;
        }
        if kind_of.get(&edge.src).copied() != Some("file") {
            continue;
        }
        if kind_of.get(&edge.dst).copied() != Some("go-pkg") {
            continue;
        }
        pkg_to_files.entry(edge.dst).or_default().push(edge.src);
    }

    // Emit all ordered pairs for groups with ≥2 files — O(F²) where F = files per pkg.
    // F is typically small (< 30 for realistic packages), so the quadratic factor is fine.
    let mut result: Vec<Edge> = Vec::new();
    for file_ids in pkg_to_files.values() {
        if file_ids.len() < 2 {
            continue;
        }
        for &b in file_ids {
            for &a in file_ids {
                if a != b {
                    result.push(Edge::new(b, a, EdgeKind::Depends));
                }
            }
        }
    }
    result
}

/// Normalize a logical path by resolving `.` and `..` components without
/// touching the filesystem. Returns a relative path with no redundant segments.
fn normalize_vname_path(path: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in path.components() {
        match component {
            Component::Normal(s) => parts.push(s.to_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    parts.iter().collect()
}

/// Streaming indexer that walks a repository and emits graph records.
///
/// The `corpus` field is the canonical repo identifier (ARCH-102) baked into
/// every `VName` this indexer produces. Use [`Indexer::with_corpus`] to set it;
/// [`Indexer::new`] defaults to an empty string for backward compatibility.
#[derive(Debug, Default)]
pub struct Indexer {
    corpus: String,
    ffi_config: ffi_resolver::FfiConfig,
    /// Extra `docs.exclude` path-substring patterns (#376 §3.3), additive to
    /// `markdown`'s built-in default exclusion list. Empty unless a caller
    /// opts in via [`Indexer::with_doc_excludes`] — travsr-indexer has no
    /// dependency on travsr-config (see CLAUDE.md's crate dependency rules),
    /// so resolving the config layer is the caller's job; this is just where
    /// the resolved value is threaded through to the markdown parser.
    doc_excludes: Vec<String>,
}

impl Indexer {
    /// Create an indexer with an empty corpus (backward-compatible default).
    pub fn new() -> Self {
        Self {
            corpus: String::new(),
            ffi_config: ffi_resolver::FfiConfig::default(),
            doc_excludes: Vec::new(),
        }
    }

    /// Create an indexer stamped with the given canonical corpus identifier.
    /// See `travsr_core::canonical_corpus` and `docs/rfcs/ARCH-102`.
    pub fn with_corpus(corpus: impl Into<String>) -> Self {
        Self {
            corpus: corpus.into(),
            ffi_config: ffi_resolver::FfiConfig::default(),
            doc_excludes: Vec::new(),
        }
    }

    /// Override the FFI resolver configuration (RFC-005).
    ///
    /// Call this after [`Indexer::with_corpus`] (or on a value from [`Indexer::new`])
    /// to control the emit threshold or enable/disable FFI resolution.
    pub fn with_ffi_config(mut self, cfg: ffi_resolver::FfiConfig) -> Self {
        self.ffi_config = cfg;
        self
    }

    /// Add extra path-substring patterns (`docs.exclude`, #376 §3.3) to the
    /// markdown chunker's built-in exclusion list. Case-insensitive substring
    /// match against the repo-relative path, same semantics as the built-in
    /// patterns in `travsr_analysis::markdown`.
    pub fn with_doc_excludes(mut self, patterns: Vec<String>) -> Self {
        self.doc_excludes = patterns;
        self
    }

    /// Parse a single source file into nodes and edges.
    ///
    /// Uses the file's own path string as the VName path. Callers that need
    /// repo-relative VName paths (e.g. the daemon) should use
    /// [`parse_file_with_vname`] instead.
    pub fn parse_file(&self, path: &Path) -> Result<ParseOutput, IndexError> {
        let vname_path = path.to_string_lossy().replace('\\', "/");
        self.parse_file_with_vname(path, &vname_path)
    }

    /// Parse `abs_path` using `vname_path` as the stable, repo-relative path
    /// stored in every emitted VName (closes DEBT-012).
    ///
    /// FFI markers are collected into `ParseOutput.ffi_markers` but NOT resolved
    /// here — resolution requires markers from multiple files. Call
    /// [`Indexer::resolve_ffi_edges`] after parsing all files in the batch.
    pub fn parse_file_with_vname(
        &self,
        abs_path: &Path,
        vname_path: &str,
    ) -> Result<ParseOutput, IndexError> {
        let ext = abs_path.extension().and_then(|e| e.to_str()).unwrap_or("");
        let map_err = |e: anyhow::Error| IndexError::Parse {
            file: abs_path.to_string_lossy().into_owned(),
            message: e.to_string(),
        };
        let mut output = match Language::from_extension(ext) {
            Some(Language::TypeScript) => {
                travsr_analysis::typescript::parse(&self.corpus, abs_path, vname_path)
                    .map_err(map_err)?
            }
            Some(Language::Rust) => {
                travsr_analysis::rust::parse(&self.corpus, abs_path, vname_path).map_err(map_err)?
            }
            Some(Language::Python) => {
                travsr_analysis::python::parse(&self.corpus, abs_path, vname_path)
                    .map_err(map_err)?
            }
            Some(Language::Go) => {
                travsr_analysis::go::parse(&self.corpus, abs_path, vname_path).map_err(map_err)?
            }
            Some(Language::Json | Language::Yaml | Language::Toml | Language::Xml) => {
                travsr_analysis::data_format::parse(&self.corpus, abs_path, vname_path)
                    .map_err(map_err)?
            }
            Some(Language::Markdown) => travsr_analysis::markdown::parse(
                &self.corpus,
                abs_path,
                vname_path,
                &self.doc_excludes,
            )
            .map_err(map_err)?,
            // A name-recognized manifest whose extension is unmapped or absent
            // (`go.mod`, `*.csproj`) still routes to the data-format parser, which
            // dispatches by filename. Other future languages (#[non_exhaustive])
            // are silently skipped until their parsers ship.
            _ => {
                let file_name = Path::new(vname_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("");
                if travsr_core::is_manifest_file(file_name) {
                    travsr_analysis::data_format::parse(&self.corpus, abs_path, vname_path)
                        .map_err(map_err)?
                } else {
                    ParseOutput::default()
                }
            }
        };

        // Collect per-language FFI call-site markers (RFC-005 §3).
        match Language::from_extension(ext) {
            Some(Language::TypeScript) => {
                let napi_markers = travsr_analysis::typescript::collect_napi_dts_markers(
                    &self.corpus,
                    abs_path,
                    vname_path,
                    &output.nodes,
                );
                output.ffi_markers.extend(napi_markers);
            }
            Some(Language::Python) => {
                let pyo3_markers = travsr_analysis::python::collect_pyo3_pyi_markers(
                    &self.corpus,
                    abs_path,
                    vname_path,
                    &output.nodes,
                );
                output.ffi_markers.extend(pyo3_markers);
            }
            _ => {}
        }

        Ok(output)
    }

    /// Resolve cross-language FFI edges from markers accumulated across multiple files.
    ///
    /// This is the correct entry point for RFC-005 resolution: call this after
    /// parsing all files in a batch so markers from both sides of each FFI boundary
    /// are present (e.g. Rust `NapiExport` and TypeScript `NapiCall`).
    pub fn resolve_ffi_edges(&self, markers: &[crate::ffi::FfiMarker]) -> Vec<Edge> {
        if markers.is_empty() {
            return Vec::new();
        }
        let resolver = ffi_resolver::Resolver::build_from_markers(markers);
        let edges = resolver.resolve(markers, &self.ffi_config);
        if !edges.is_empty() {
            tracing::info!(
                count = edges.len(),
                "ffi_resolver: emitted cross-language edges (repo-level pass)"
            );
        }
        edges
    }

    /// Resolve Cargo workspace-inherited dependency versions (A2) from markers
    /// accumulated across the batch. A member's `{ workspace = true }` entry
    /// (`Consumer`) is matched against the workspace root's
    /// `[workspace.dependencies]` (`Provider`) so its edge targets the versioned
    /// `pkg:name@version` node — the very node the root emits, since both build
    /// it through [`cargo_package_node`]. Unresolved consumers (the root is not
    /// in this batch, e.g. a single-file incremental reindex) fall back to
    /// `@workspace` so the edge is never dangling.
    ///
    /// Returns nodes *and* edges: the target node is re-emitted for an idempotent
    /// upsert so it exists even when the root is written in a separate pass.
    pub fn resolve_workspace_deps(
        &self,
        markers: &[travsr_analysis::data_format::WorkspaceDepMarker],
    ) -> (Vec<Node>, Vec<Edge>) {
        use travsr_analysis::data_format::{cargo_package_node, WorkspaceDepMarker};
        let mut versions: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for m in markers {
            if let WorkspaceDepMarker::Provider { name, version } = m {
                versions.insert(name.as_str(), version.as_str());
            }
        }
        let mut nodes = Vec::new();
        let mut edges = Vec::new();
        for m in markers {
            if let WorkspaceDepMarker::Consumer { member_file, name } = m {
                let ver = versions.get(name.as_str()).copied().unwrap_or("workspace");
                let node = cargo_package_node(name, ver);
                edges.push(Edge::new(
                    *member_file,
                    node.id,
                    EdgeKind::ExternalDependency,
                ));
                nodes.push(node);
            }
        }
        (nodes, edges)
    }
}
