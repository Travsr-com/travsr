use std::path::Path;

use anyhow::Context as _;
use streaming_iterator::StreamingIterator as _;
use travsr_core::{Node, VName};
use tree_sitter::{Parser, Query, QueryCursor};

use crate::emit;
use crate::ParseOutput;

const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024; // 10 MB

const PARSE_TIMEOUT_MICROS: u64 = 5_000_000; // 5 seconds

const _: () = {
    assert!(PARSE_TIMEOUT_MICROS >= 1_000_000);
    assert!(PARSE_TIMEOUT_MICROS <= 30_000_000);
};

// ── Supported Python features (Phase A, Sprint 10 — INDEX-221/222) ───────────
//
// Supported (structural nodes, emitted by this parser):
//   - Top-level function definitions  → kind="function", sig="fn:<name>"
//   - Class definitions               → kind="class",    sig="class:<name>"
//   - Methods (inside class body)     → kind="method",   sig="method:<ClassName>.<name>"
//   - `import X` / `import X as Z`   → kind="import",   sig="import:<module>"
//   - `from X import Y`               → kind="import",   sig="import:<module>"
//   - `from .X import Y` (relative)   → kind="import",   sig="import:.<module>"
//   - `from . import Y` (bare dot)    → kind="import",   sig="import:."
//   - `.pyi` stub files               → parsed identically to `.py`
//
// Known gaps (Phase A):
//   - No ResolvesTo edges from import nodes   → provided by link_imports_python (INDEX-222)
//   - No call/ref edges                       → deferred to Phase B (phase_b_python.rs, travsr-lsif-py)
//   - `from X import Y, Z` multi-name from   → only module X indexed; Y, Z skipped
//   - Nested class definitions               → inner class methods attributed to outer class
//   - Decorator-synthesized members          → @dataclass, @attrs.define not expanded
//   - `__all__` exports                      → not indexed
//   - Conditional imports (`if TYPE_CHECKING`)→ indexed as unconditional
//   - Dynamic attributes (setattr, __slots__)→ not indexed

// Captures: function_definition, class_definition, import_statement, import_from_statement.
// Phase A (Sprint 10): structural definitions only; semantic call/ref edges
// are deferred to Phase B (LSIF, future sprint).
//
// Methods inside a class are captured via @fn.name; the parse() match arm
// checks for an enclosing `class_definition` to qualify the signature as
// `method:ClassName.method_name` vs bare `fn:name`.
const QUERIES: &str = "
(function_definition name: (identifier) @fn.name)
(class_definition name: (identifier) @class.name)
(type_alias_statement left: (type) @type.name)
(import_statement) @import
(import_from_statement) @from_import
";

/// Parse `abs_path` and emit graph records using `vname_path` as the stable
/// VName path (repo-relative, forward-slash).
pub fn parse(corpus: &str, abs_path: &Path, vname_path: &str) -> anyhow::Result<ParseOutput> {
    let file_size = std::fs::metadata(abs_path)
        .with_context(|| format!("stat {}", abs_path.display()))?
        .len();
    if file_size > MAX_FILE_BYTES {
        anyhow::bail!(
            "skipping {}: file is too large ({} bytes > {} byte limit)",
            abs_path.display(),
            file_size,
            MAX_FILE_BYTES
        );
    }

    let source =
        std::fs::read(abs_path).with_context(|| format!("reading {}", abs_path.display()))?;

    let language = tree_sitter::Language::new(tree_sitter_python::LANGUAGE);
    let file_node = py_file_node(corpus, vname_path);
    let file_id = file_node.id;

    let mut output = ParseOutput {
        nodes: vec![file_node],
        edges: vec![],
        ffi_markers: vec![],
        workspace_dep_markers: vec![],
    };

    let mut parser = Parser::new();
    parser
        .set_language(&language)
        .context("loading Python grammar")?;

    let tree = match parser.parse(&source, None) {
        Some(t) => t,
        None => {
            tracing::warn!(
                "parse timed out for {} after {}s, emitting file node only",
                abs_path.display(),
                PARSE_TIMEOUT_MICROS / 1_000_000
            );
            return Ok(output);
        }
    };

    let query = Query::new(&language, QUERIES).context("compiling Python tree-sitter query")?;

    let capture_names: Vec<String> = query
        .capture_names()
        .iter()
        .map(|s| s.to_string())
        .collect();

    let mut cursor = QueryCursor::new();
    let mut iter = cursor.matches(&query, tree.root_node(), source.as_slice());

    // #479: a `def test_*` is a test entry point when it is corroborated by
    // either an enclosing `unittest.TestCase` subclass (the class body is a
    // `@test.scope`) or a pytest-style path (`test_*.py` / `*_test.py` /
    // `conftest.py`). The name alone (`test_connection_pool` in a production
    // module) is never enough (asymmetric-cost rule).
    let mut test_signals = crate::test_role::TestSignals::default();
    let is_test_path = py_is_test_path(vname_path);

    // G2: capture.node is the name identifier; its parent is the definition node
    // (function_definition or class_definition), which has the full declaration span.
    let decl_end_line = |node: tree_sitter::Node<'_>| -> u32 {
        node.parent()
            .map(|p| p.end_position().row as u32 + 1)
            .unwrap_or_else(|| node.start_position().row as u32 + 1)
    };

    while let Some(m) = iter.next() {
        for &capture in m.captures {
            let Some(cap_name) = capture_names.get(capture.index as usize) else {
                continue;
            };

            match cap_name.as_str() {
                "fn.name" => {
                    let text = match capture.node.utf8_text(source.as_slice()) {
                        Ok(t) => t,
                        Err(_) => continue,
                    };
                    let line = capture.node.start_position().row as u32 + 1;
                    let end_line = decl_end_line(capture.node);
                    // capture.node is the identifier; its parent is function_definition.
                    // Pass function_definition so find_parent_class looks at the outer context.
                    let parent_class = capture
                        .node
                        .parent()
                        .and_then(|fd| find_parent_class(fd, source.as_slice()));
                    let (node, src_id) = if let Some(class_name) = parent_class {
                        let class_id = py_class_node(corpus, vname_path, &class_name).id;
                        let n = py_method_node(corpus, vname_path, &class_name, text)
                            .with_line(line)
                            .with_end_line(end_line);
                        (n, class_id)
                    } else {
                        let n = py_fn_node(corpus, vname_path, text)
                            .with_line(line)
                            .with_end_line(end_line);
                        (n, file_id)
                    };
                    output.edges.push(emit::defines_edge(src_id, node.id));
                    output.nodes.push(node);
                    // #479: entry point when `test_*` is corroborated by a
                    // TestCase scope or a pytest path.
                    let is_test_name = text == "test" || text.starts_with("test_");
                    if is_test_name {
                        let in_testcase = capture.node.parent().is_some_and(|fd| {
                            py_enclosing_class_is_testcase(fd, source.as_slice())
                        });
                        if is_test_path || in_testcase {
                            let r = capture.node.start_position().row;
                            test_signals.push_entry_span(r, r);
                        }
                    }
                }
                "class.name" => {
                    let text = match capture.node.utf8_text(source.as_slice()) {
                        Ok(t) => t,
                        Err(_) => continue,
                    };
                    let line = capture.node.start_position().row as u32 + 1;
                    let node = py_class_node(corpus, vname_path, text)
                        .with_line(line)
                        .with_end_line(decl_end_line(capture.node));
                    let class_id = node.id;
                    output.edges.push(emit::defines_edge(file_id, node.id));
                    output.nodes.push(node);
                    // An `Enum`/`Flag` subclass's bare `NAME = value` lines are
                    // its members → `variant:Class.NAME`, contained by the class.
                    if let Some(class_def) = capture.node.parent() {
                        for (name, line) in py_enum_members(class_def, source.as_slice()) {
                            let node = py_variant_node(corpus, vname_path, text, name)
                                .with_line(line)
                                .with_end_line(line);
                            output.edges.push(emit::defines_edge(class_id, node.id));
                            output.nodes.push(node);
                        }
                    }
                    // #479: a `unittest.TestCase` subclass body is a test scope —
                    // its methods (including non-`test_` helpers) are `Support`.
                    if let Some(class_def) = capture.node.parent() {
                        if py_class_is_testcase(class_def, source.as_slice()) {
                            test_signals.push_scope_span(
                                class_def.start_position().row,
                                class_def.end_position().row,
                            );
                        }
                    }
                }
                "type.name" => {
                    // PEP 695 `type X = Y` — the left field is a `type` node whose
                    // text is the alias name (strip `[T]` params like Go strips
                    // generics).
                    let text = match capture.node.utf8_text(source.as_slice()) {
                        Ok(t) => t,
                        Err(_) => continue,
                    };
                    let name = text.split('[').next().unwrap_or(text).trim();
                    if name.is_empty() {
                        continue;
                    }
                    let line = capture.node.start_position().row as u32 + 1;
                    let node = py_type_node(corpus, vname_path, name)
                        .with_line(line)
                        .with_end_line(decl_end_line(capture.node));
                    output.edges.push(emit::defines_edge(file_id, node.id));
                    output.nodes.push(node);
                }
                "import" => {
                    // `import os, sys` — emit one import node per dotted name.
                    for module in extract_import_names(capture.node, source.as_slice()) {
                        let node = py_import_node(corpus, vname_path, &module);
                        output.edges.push(emit::depends_edge(file_id, node.id));
                        output.nodes.push(node);
                    }
                }
                "from_import" => {
                    // `from pathlib import Path` → `pathlib`
                    if let Some(module) =
                        extract_from_import_module(capture.node, source.as_slice())
                    {
                        let node = py_import_node(corpus, vname_path, &module);
                        output.edges.push(emit::depends_edge(file_id, node.id));
                        output.nodes.push(node);
                    }
                }
                _ => {}
            }
        } // for &capture in m.captures
    }

    output.nodes.sort_unstable_by_key(|n| n.id);
    output.nodes.dedup_by_key(|n| n.id);
    output.edges.sort_unstable_by_key(|e| (e.src, e.dst));
    output
        .edges
        .dedup_by(|a, b| a.src == b.src && a.dst == b.dst && a.kind == b.kind);

    // #479: language-agnostic post-pass sets test_role from the collected signals.
    crate::test_role::apply_test_roles(&test_signals, &mut output.nodes);

    Ok(output)
}

/// #479: true when a file's basename is a pytest/unittest test-module name —
/// `test_*.py`, `*_test.py`, or `conftest.py` (also `.pyi` stubs of the same).
fn py_is_test_path(vname_path: &str) -> bool {
    let base = std::path::Path::new(vname_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let stem = base.trim_end_matches(".pyi").trim_end_matches(".py");
    base == "conftest.py" || stem.starts_with("test_") || stem.ends_with("_test")
}

/// #479: true when `class_def` (a `class_definition`) subclasses a `*TestCase`
/// (`unittest.TestCase`, `TestCase`, `IsolatedAsyncioTestCase`, …). Checked by
/// substring on the superclass argument list — decisive, so a plain class named
/// `TestRunner` (no `TestCase` base) is not a scope.
fn py_class_is_testcase(class_def: tree_sitter::Node<'_>, source: &[u8]) -> bool {
    class_def
        .child_by_field_name("superclasses")
        .and_then(|s| s.utf8_text(source).ok())
        .is_some_and(|t| t.contains("TestCase"))
}

/// The members of an `Enum`/`Flag` subclass (`IntEnum`, `StrEnum`, `IntFlag`
/// included): each `NAME = value` statement directly in the class body, with
/// its line. `_sunder_`/`__dunder__` names are settings, not members. Empty for
/// any other class.
fn py_enum_members<'a>(class_def: tree_sitter::Node<'_>, source: &'a [u8]) -> Vec<(&'a str, u32)> {
    let is_enum = class_def
        .child_by_field_name("superclasses")
        .and_then(|s| s.utf8_text(source).ok())
        .is_some_and(|t| t.contains("Enum") || t.contains("Flag"));
    let Some(body) = class_def.child_by_field_name("body").filter(|_| is_enum) else {
        return Vec::new();
    };
    let mut cursor = body.walk();
    body.named_children(&mut cursor)
        .filter(|st| st.kind() == "expression_statement")
        .filter_map(|st| st.named_child(0))
        .filter(|a| a.kind() == "assignment")
        .filter_map(|a| a.child_by_field_name("left"))
        .filter(|l| l.kind() == "identifier")
        .filter_map(|l| Some((l.utf8_text(source).ok()?, l.start_position().row as u32 + 1)))
        .filter(|(name, _)| !name.starts_with('_'))
        .collect()
}

/// #479: walk up from a `function_definition` to the nearest enclosing class and
/// report whether it is a `TestCase` subclass. Stops at a `function_definition`
/// boundary (a nested `def` is a closure, not a method).
fn py_enclosing_class_is_testcase(fn_def: tree_sitter::Node<'_>, source: &[u8]) -> bool {
    let mut current = fn_def.parent();
    while let Some(n) = current {
        match n.kind() {
            "class_definition" => return py_class_is_testcase(n, source),
            "function_definition" => return false,
            _ => {}
        }
        current = n.parent();
    }
    false
}

/// Walk up the AST from a `function_definition` node to find the nearest
/// enclosing `class_definition`. Returns the class name, or `None` if the
/// function is module-level or nested inside another function (closure).
fn find_parent_class(fn_def: tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let mut current = fn_def.parent()?;
    loop {
        match current.kind() {
            "class_definition" => {
                let name_node = current.child_by_field_name("name")?;
                return name_node.utf8_text(source).ok().map(str::to_string);
            }
            // Don't cross a function boundary — nested functions aren't methods.
            "function_definition" => return None,
            _ => {}
        }
        current = current.parent()?;
    }
}

/// Extract the module names from an `import_statement` node.
/// `import os, sys` yields `["os", "sys"]`.
/// `import os.path` yields `["os.path"]`.
fn extract_import_names(node: tree_sitter::Node<'_>, source: &[u8]) -> Vec<String> {
    let mut names = Vec::new();
    for i in 0..node.child_count() {
        let Some(child) = node.child(i as u32) else {
            continue;
        };
        match child.kind() {
            // `dotted_name` covers `os`, `os.path`, etc.
            "dotted_name" => {
                if let Ok(t) = child.utf8_text(source) {
                    names.push(t.to_owned());
                }
            }
            // `aliased_import`: `import os as operating_system` — index by original.
            "aliased_import" => {
                if let Some(name_node) = child.child_by_field_name("name") {
                    if let Ok(t) = name_node.utf8_text(source) {
                        names.push(t.to_owned());
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// Extract the module specifier from a `from X import Y` statement.
///
/// Returns the raw specifier string used as the `import:{spec}` signature:
/// - `from pathlib import Path`  → `Some("pathlib")`
/// - `from .foo import bar`      → `Some(".foo")`
/// - `from . import bar`         → `Some(".")`
/// - `from ..pkg.mod import X`   → `Some("..pkg.mod")`
///
/// The leading-dot prefix on relative specifiers is the resolver's flag in
/// `link_imports_python` (INDEX-222) to switch to relative resolution.
fn extract_from_import_module(node: tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    // tree-sitter-python grammar: `module_name` field holds either a
    // `dotted_name` (absolute) or a `relative_import` node (relative).
    if let Some(module_node) = node.child_by_field_name("module_name") {
        if module_node.kind() == "relative_import" {
            return extract_relative_import_spec(module_node, source);
        }
        return module_node.utf8_text(source).ok().map(str::to_string);
    }
    // Fallback: some grammar versions place `relative_import` as a bare child
    // without a `module_name` field name (e.g. `from . import foo`).
    for i in 0..node.child_count() {
        let Some(child) = node.child(i as u32) else {
            continue;
        };
        if child.kind() == "relative_import" {
            return extract_relative_import_spec(child, source);
        }
    }
    None
}

/// Build the relative import specifier from a `relative_import` AST node.
/// Concatenates the `import_prefix` dots with the optional `dotted_name`.
///
/// `(relative_import (import_prefix ".") (dotted_name "foo"))` → `".foo"`
/// `(relative_import (import_prefix "."))` → `"."`
fn extract_relative_import_spec(rel_node: tree_sitter::Node<'_>, source: &[u8]) -> Option<String> {
    let mut dots = String::new();
    let mut module_part = String::new();
    for i in 0..rel_node.child_count() {
        let Some(child) = rel_node.child(i as u32) else {
            continue;
        };
        match child.kind() {
            "import_prefix" => {
                if let Ok(t) = child.utf8_text(source) {
                    dots.push_str(t);
                }
            }
            "dotted_name" => {
                if let Ok(t) = child.utf8_text(source) {
                    module_part.push_str(t);
                }
            }
            _ => {}
        }
    }
    if dots.is_empty() {
        return None;
    }
    if module_part.is_empty() {
        Some(dots)
    } else {
        Some(format!("{dots}{module_part}"))
    }
}

/// Collect `PyO3Call` FFI markers from a `.pyi` stub file (RFC-005 §3, plan 171g).
///
/// Gate: the file must be a native extension stub, identified by a filename
/// starting with `_` (e.g. `_native.pyi`, `_rust_module.pyi`). This mirrors
/// the Python convention for C-extension modules. Without this gate, every
/// `.pyi` file (including hand-written stubs) would be scanned.
///
/// Emits one `PyO3Call` marker per function definition in the stub.
pub fn collect_pyo3_pyi_markers(
    corpus: &str,
    abs_path: &std::path::Path,
    vname_path: &str,
    nodes: &[Node],
) -> Vec<crate::ffi::FfiMarker> {
    // Only `.pyi` stub files.
    let ext = abs_path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext != "pyi" {
        return Vec::new();
    }

    // Gate: filename must start with `_` (native extension stub convention).
    let filename = abs_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !filename.starts_with('_') {
        return Vec::new();
    }

    let mut markers = Vec::new();
    for node in nodes {
        if node.kind != "function" {
            continue;
        }
        let Some(fn_name) = node.vname.signature.strip_prefix("fn:") else {
            continue;
        };
        if let Some(m) = crate::ffi::FfiMarker::try_new(
            node.id,
            crate::ffi::FfiMarkerKind::PyO3Call,
            fn_name,
            None::<String>,
            None,
            None::<String>,
            corpus,
        ) {
            markers.push(m);
        }
    }

    tracing::debug!(
        file = vname_path,
        count = markers.len(),
        "python: collected pyo3 .pyi markers"
    );
    markers
}

// ── Node constructors ─────────────────────────────────────────────────────────

fn py_file_node(corpus: &str, path: &str) -> Node {
    Node::new(py_vname(corpus, path, "file"), "file")
}

fn py_fn_node(corpus: &str, path: &str, name: &str) -> Node {
    Node::new(py_vname(corpus, path, &format!("fn:{name}")), "function")
}

fn py_method_node(corpus: &str, path: &str, class_name: &str, method: &str) -> Node {
    Node::new(
        py_vname(corpus, path, &format!("method:{class_name}.{method}")),
        "method",
    )
}

fn py_class_node(corpus: &str, path: &str, name: &str) -> Node {
    Node::new(py_vname(corpus, path, &format!("class:{name}")), "class")
}

/// A member of an `Enum` subclass, owner-qualified like a field
/// (`variant:Class.NAME`).
fn py_variant_node(corpus: &str, path: &str, class: &str, member: &str) -> Node {
    Node::new(
        py_vname(corpus, path, &format!("variant:{class}.{member}")),
        "variant",
    )
}

fn py_type_node(corpus: &str, path: &str, name: &str) -> Node {
    Node::new(py_vname(corpus, path, &format!("type:{name}")), "type")
}

fn py_import_node(corpus: &str, path: &str, module: &str) -> Node {
    Node::new(
        py_vname(corpus, path, &format!("import:{module}")),
        "import",
    )
}

fn py_vname(corpus: &str, path: &str, signature: &str) -> VName {
    VName::new(corpus, "", path, "python", signature)
}

/// Locate imports of `module` (or a submodule of it) and calls through their bindings.
pub fn package_uses(source: &[u8], module: &str) -> anyhow::Result<Vec<crate::go::PackageUse>> {
    anyhow::ensure!(
        source.len() <= MAX_FILE_BYTES as usize,
        "Python source exceeds size limit"
    );
    let language = tree_sitter::Language::new(tree_sitter_python::LANGUAGE);
    let mut parser = Parser::new();
    parser.set_language(&language)?;
    let tree = parser
        .parse(source, None)
        .context("parsing Python source")?;
    let text = |node: tree_sitter::Node| node.utf8_text(source).unwrap_or_default();
    let imported = |name: &str| {
        name == module
            || name
                .strip_prefix(module)
                .is_some_and(|rest| rest.starts_with('.'))
    };
    let site = |node: tree_sitter::Node, member: Option<String>, is_call| crate::go::PackageUse {
        line: node.start_position().row as u32 + 1,
        column: node.start_position().column as u32,
        member,
        is_call,
    };
    let mut named = std::collections::HashMap::new();
    let mut namespaces = std::collections::HashSet::new();
    let mut uses = Vec::new();
    let mut calls = Vec::new();
    let mut nodes = vec![tree.root_node()];
    while let Some(node) = nodes.pop() {
        let mut cursor = node.walk();
        nodes.extend(node.named_children(&mut cursor));
        let from = node.kind() == "import_from_statement";
        if from || node.kind() == "import_statement" {
            if from
                && !node
                    .child_by_field_name("module_name")
                    .is_some_and(|name| name.kind() == "dotted_name" && imported(text(name)))
            {
                continue;
            }
            let mut cursor = node.walk();
            let mut found = false;
            for binding in node.children_by_field_name("name", &mut cursor) {
                let (name, alias) = match binding.kind() {
                    "aliased_import" => (
                        binding
                            .child_by_field_name("name")
                            .map(text)
                            .unwrap_or_default(),
                        binding.child_by_field_name("alias").map(text),
                    ),
                    _ => (text(binding), None),
                };
                if from {
                    named.insert(alias.unwrap_or(name), name);
                    found = true;
                } else if imported(name) {
                    namespaces.insert(alias.unwrap_or(name));
                    found = true;
                }
            }
            if found {
                uses.push(site(node, None, false));
            }
        } else if node.kind() == "call" {
            if let Some(function) = node.child_by_field_name("function") {
                calls.push(function);
            }
        }
    }
    for function in calls {
        let member = match function.kind() {
            "identifier" => named.get(text(function)).map(|name| name.to_string()),
            "attribute" => function
                .child_by_field_name("object")
                .filter(|object| namespaces.contains(text(*object)))
                .and(function.child_by_field_name("attribute"))
                .map(|attribute| text(attribute).to_owned()),
            _ => None,
        };
        if let Some(member) = member {
            uses.push(site(function, Some(member), true));
        }
    }
    uses.sort_by_key(|site| (site.line, site.column));
    uses.dedup();
    Ok(uses)
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_uses_follow_import_bindings() {
        let source = b"from sdk import greet, other as alias\nfrom sdk.sub import deep\nimport sdk\nimport sdk.tools as tools\nimport sdkx\nfrom os import path\n\ndef run():\n    greet()\n    alias()\n    deep()\n    sdk.top()\n    tools.make()\n    sdkx.no()\n    path.join()\n";
        let sites = package_uses(source, "sdk").unwrap();
        let members: Vec<_> = sites.iter().filter_map(|s| s.member.as_deref()).collect();
        assert_eq!(members, ["greet", "other", "deep", "top", "make"]);
        assert_eq!(sites.iter().filter(|s| s.member.is_none()).count(), 4);
    }

    fn fixture_path() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/python/simple.py")
    }

    #[test]
    fn oversized_file_returns_err() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.py");
        let big = vec![b'a'; (MAX_FILE_BYTES + 1) as usize];
        std::fs::write(&path, &big).unwrap();
        let result = parse("", &path, "big.py");
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("too large"));
    }

    #[test]
    fn malformed_python_still_emits_file_node() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bad.py");
        std::fs::write(&path, b"def(class(import").unwrap();
        let out = parse("", &path, "bad.py").unwrap();
        assert!(!out.nodes.is_empty());
        assert!(
            out.nodes.iter().any(|n| n.kind == "file"),
            "expected file node even for malformed input"
        );
    }

    #[test]
    fn pep695_type_alias_emitted() {
        // RFC-014 #317: PEP 695 `type X = Y` is a `#` type symbol in SCIP —
        // Phase A must emit a G1-matchable node (type params stripped).
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("aliases.py");
        std::fs::write(
            &path,
            b"type Point = tuple[int, int]\ntype Pair[T] = tuple[T, T]\n",
        )
        .unwrap();
        let out = parse("", &path, "aliases.py").unwrap();
        for name in ["Point", "Pair"] {
            assert!(
                out.nodes
                    .iter()
                    .any(|n| n.vname.signature == format!("type:{name}") && n.kind == "type"),
                "expected type:{name}"
            );
        }
    }

    #[test]
    fn language_field_is_python() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        for node in &out.nodes {
            assert_eq!(node.vname.language, "python");
        }
    }

    #[test]
    fn vname_path_is_respected() {
        let out = parse("", &fixture_path(), "custom/path.py").unwrap();
        for node in &out.nodes {
            assert_eq!(node.vname.path, "custom/path.py");
        }
    }

    #[test]
    fn golden_simple_py_emits_expected_node_kinds() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        let kinds: Vec<&str> = out.nodes.iter().map(|n| n.kind.as_str()).collect();

        assert!(kinds.contains(&"file"), "missing file node");
        assert!(kinds.contains(&"function"), "missing function node");
        assert!(kinds.contains(&"method"), "missing method node");
        assert!(kinds.contains(&"class"), "missing class node");
        assert!(kinds.contains(&"import"), "missing import node");
    }

    #[test]
    fn top_level_fn_has_fn_signature() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "fn:top_level_fn" && n.kind == "function"),
            "expected fn:top_level_fn function node"
        );
    }

    #[test]
    fn method_has_class_qualified_signature() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "method:Animal.__init__" && n.kind == "method"),
            "expected method:Animal.__init__ method node"
        );
    }

    #[test]
    fn class_node_emitted() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "class:Animal" && n.kind == "class"),
            "expected class:Animal class node"
        );
    }

    #[test]
    fn import_nodes_emitted() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        // `import os`
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "import:os" && n.kind == "import"),
            "expected import:os"
        );
        // `from pathlib import Path` → module "pathlib"
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "import:pathlib" && n.kind == "import"),
            "expected import:pathlib from from-import"
        );
    }

    #[test]
    fn file_defines_class_edge() {
        use travsr_core::EdgeKind;
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        let file_id = out.nodes.iter().find(|n| n.kind == "file").unwrap().id;
        let class_id = out
            .nodes
            .iter()
            .find(|n| n.vname.signature == "class:Animal")
            .unwrap()
            .id;
        assert!(
            out.edges.iter().any(|e| e.src == file_id
                && e.dst == class_id
                && e.kind == EdgeKind::DefinesBinding),
            "expected file → class:Animal DefinesBinding edge"
        );
    }

    #[test]
    fn class_defines_method_edge() {
        use travsr_core::EdgeKind;
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        let class_id = out
            .nodes
            .iter()
            .find(|n| n.vname.signature == "class:Animal")
            .unwrap()
            .id;
        let method_id = out
            .nodes
            .iter()
            .find(|n| n.vname.signature == "method:Animal.speak")
            .unwrap()
            .id;
        assert!(
            out.edges.iter().any(|e| e.src == class_id
                && e.dst == method_id
                && e.kind == EdgeKind::DefinesBinding),
            "expected class:Animal → method:Animal.speak DefinesBinding edge"
        );
    }

    #[test]
    fn file_depends_import_edge() {
        use travsr_core::EdgeKind;
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        let file_id = out.nodes.iter().find(|n| n.kind == "file").unwrap().id;
        let import_id = out
            .nodes
            .iter()
            .find(|n| n.vname.signature == "import:os")
            .unwrap()
            .id;
        assert!(
            out.edges
                .iter()
                .any(|e| e.src == file_id && e.dst == import_id && e.kind == EdgeKind::Depends),
            "expected file → import:os Depends edge"
        );
    }

    #[test]
    fn subclass_methods_attributed_to_subclass() {
        let out = parse("", &fixture_path(), "simple.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "method:Dog.speak" && n.kind == "method"),
            "expected method:Dog.speak, overridden method must use subclass name"
        );
    }

    #[test]
    fn relative_import_single_dot_emits_dot_prefix_signature() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mod.py");
        std::fs::write(&path, b"from .utils import helper\n").unwrap();
        let out = parse("", &path, "pkg/mod.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "import:.utils" && n.kind == "import"),
            "expected import:.utils for `from .utils import helper`"
        );
    }

    #[test]
    fn relative_import_double_dot_emits_dot_dot_prefix_signature() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("deep.py");
        std::fs::write(&path, b"from ..pkg import utils\n").unwrap();
        let out = parse("", &path, "pkg/sub/deep.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "import:..pkg" && n.kind == "import"),
            "expected import:..pkg for `from ..pkg import utils`"
        );
    }

    #[test]
    fn relative_bare_dot_import_emits_dot_only_signature() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("__init__.py");
        std::fs::write(&path, b"from . import utils\n").unwrap();
        let out = parse("", &path, "pkg/__init__.py").unwrap();
        assert!(
            out.nodes
                .iter()
                .any(|n| n.vname.signature == "import:." && n.kind == "import"),
            "expected import:. for `from . import utils`"
        );
    }

    #[test]
    fn enum_members_are_variants() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("e.py");
        std::fs::write(
            &path,
            "class Color(str, Enum):\n    _ignore_ = ['X']\n    RED = 'r'\n    GREEN: str = 'g'\n    def label(self):\n        local = 1\n\nclass Plain:\n    A = 1\n",
        )
        .unwrap();
        let out = parse("", &path, "e.py").unwrap();
        crate::generic::assert_variants(
            &out,
            "class:Color",
            &["variant:Color.GREEN", "variant:Color.RED"],
        );
    }
}
