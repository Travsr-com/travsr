//! Config-driven Phase A plugin using tree-sitter.
//!
//! `GenericTreeSitterPlugin` wraps a `travsr_analysis::generic::LanguageConfig`
//! and implements the `Plugin` trait. The core parse logic lives in
//! `travsr_analysis::generic::parse_with_config`; this wrapper adds the
//! pre-compiled query cache so the query string is only compiled once per
//! language per process rather than once per file.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use travsr_core::Language;
use travsr_plugin_protocol::{InvokeRequest, InvokeResponse, ParseRequest, ParseResponse, Plugin};
use tree_sitter::Query;

pub use travsr_analysis::generic::LanguageConfig;

use crate::plugins::parse_output_to_response;

/// A Phase A plugin driven entirely by a `LanguageConfig` — no per-language
/// Rust logic required. Phase B always returns empty (language-specific
/// invokers live in dedicated plugin crates).
///
/// Shares one compiled `Query` per language across every instance, so the
/// query string is compiled once per process (not per file or per plugin).
pub struct GenericTreeSitterPlugin {
    config: &'static LanguageConfig,
    grammar: tree_sitter::Language,
    compiled_query: Arc<Query>,
}

impl GenericTreeSitterPlugin {
    /// Construct from a config. The grammar is obtained via `config.get_grammar()`.
    /// Panics at startup if the query string is invalid — misconfiguration
    /// should be caught at development time, not silently at runtime.
    pub fn new(config: &'static LanguageConfig) -> Self {
        let grammar = (config.get_grammar)();
        // Compiling every language's query dominated a daemon save: the daemon
        // builds a fresh `PluginIndexer` per reindex, so it paid this per file
        // (#1002). Compile once per language and share it.
        static COMPILED: OnceLock<Mutex<HashMap<&'static str, Arc<Query>>>> = OnceLock::new();
        let mut compiled = COMPILED
            .get_or_init(Default::default)
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let compiled_query =
            Arc::clone(compiled.entry(config.language.as_str()).or_insert_with(|| {
                Arc::new(Query::new(&grammar, config.queries).unwrap_or_else(|e| {
                    panic!(
                        "invalid tree-sitter query for language {:?}: {e}",
                        config.language.as_str()
                    )
                }))
            }));
        Self {
            config,
            grammar,
            compiled_query,
        }
    }
}

impl Plugin for GenericTreeSitterPlugin {
    fn language(&self) -> Language {
        self.config.language
    }
    fn extensions(&self) -> &[&str] {
        self.config.extensions
    }
    fn supports_phase_b(&self) -> bool {
        false
    }

    fn parse(&self, req: &ParseRequest) -> ParseResponse {
        match travsr_analysis::generic::parse_with_config(
            self.config,
            &self.grammar,
            Some(&self.compiled_query),
            &req.corpus,
            &req.path,
            &req.vname_path,
        ) {
            Ok(out) => parse_output_to_response(out),
            Err(e) => {
                tracing::warn!(
                    "{} parse {}: {e}",
                    self.config.language.as_str(),
                    req.path.display()
                );
                ParseResponse::default()
            }
        }
    }

    fn invoke_phase_b(&self, _req: &InvokeRequest) -> InvokeResponse {
        InvokeResponse::default()
    }
}
