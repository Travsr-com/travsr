//! Cross-repository relationships derived from indexed manifests.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};
use travsr_analysis::data_format::{manifest_facts, GoRequirement, ManifestFacts};
use travsr_core::{EdgeKind, Node};
use travsr_store::{
    federation::{CatalogView, NodeRef, RepositoryId},
    SqliteStore, Store,
};

#[derive(Debug, Serialize)]
pub(crate) struct Relationship {
    pub source: String,
    pub target: String,
    pub package: String,
    pub manifest: String,
    pub provider_manifest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider_indexed_commit: Option<String>,
}

struct Manifest {
    repo: String,
    relative: String,
    owner_depth: usize,
    facts: ManifestFacts,
    indexed_commit: Option<String>,
    corpus: Option<String>,
}

/// Resolve indexed local path dependencies and verified Go module releases
/// within the supplied scope.
pub(crate) fn relationships(repos: &HashMap<String, PathBuf>) -> (Vec<Relationship>, Vec<String>) {
    relationships_from(repos, None)
}

fn relationships_from(
    repos: &HashMap<String, PathBuf>,
    source: Option<&str>,
) -> (Vec<Relationship>, Vec<String>) {
    let mut manifests = BTreeMap::new();
    let mut unavailable = Vec::new();
    // A registry entry whose index is gone is not a repo this scope holds.
    let mut ordered: Vec<_> = repos.iter().filter(|(_, db)| db.exists()).collect();
    ordered.sort_by_key(|(name, _)| *name);
    for (repo, db) in ordered {
        match read_manifests(repo, db, &mut manifests) {
            Ok(false) => {}
            Ok(true) => unavailable.push(repo.clone()),
            Err(error) => {
                tracing::warn!(%repo, %error, "manifest index unavailable");
                unavailable.push(repo.clone());
            }
        }
    }
    let inherited: Vec<_> = manifests
        .iter()
        .filter(|(_, manifest)| manifest.facts.version_inherited)
        .map(|(path, manifest)| (path.clone(), manifest.repo.clone()))
        .collect();
    for (path, repo) in inherited {
        let version = path
            .parent()
            .into_iter()
            .flat_map(Path::ancestors)
            .find_map(|dir| {
                manifests
                    .get(&dir.join("Cargo.toml"))
                    .filter(|root| root.repo == repo)
                    .and_then(|root| root.facts.workspace_version.clone())
            });
        if let Some(manifest) = manifests.get_mut(&path) {
            manifest.facts.version = version;
        }
    }
    let mut edges = Vec::new();
    let mut seen = HashSet::new();
    for (path, consumer) in &manifests {
        if source.is_some_and(|source| consumer.repo != source) {
            continue;
        }
        let Some(parent) = path.parent() else {
            continue;
        };
        let Some(filename) = path.file_name() else {
            continue;
        };
        for dependency in &consumer.facts.dependencies {
            let locator = parent.join(&dependency.path);
            let Some(provider) = [locator.clone(), locator.join(filename)]
                .into_iter()
                .filter_map(|candidate| candidate.canonicalize().ok())
                .find_map(|candidate| manifests.get(&candidate))
            else {
                continue;
            };
            if consumer.repo == provider.repo || !dependency.matches(&provider.facts) {
                continue;
            }
            let key = (
                &consumer.repo,
                &provider.repo,
                &consumer.relative,
                &provider.relative,
                &dependency.package,
            );
            if seen.insert(key) {
                edges.push(Relationship {
                    source: consumer.repo.clone(),
                    target: provider.repo.clone(),
                    package: dependency.package.clone(),
                    manifest: consumer.relative.clone(),
                    provider_manifest: provider.relative.clone(),
                    version: dependency.version.clone(),
                    provider_commit: None,
                    provider_indexed_commit: provider.indexed_commit.clone(),
                });
            }
        }
        for requirement in &consumer.facts.maven_requirements {
            let mut providers = manifests.values().filter(|provider| {
                provider.repo != consumer.repo
                    && Path::new(&provider.relative).file_name() == Some("pom.xml".as_ref())
                    && provider.facts.package.as_deref() == Some(requirement.module.as_str())
                    && provider.facts.version.as_deref() == Some(requirement.version.as_str())
            });
            let Some(provider) = providers.next() else {
                continue;
            };
            if providers.next().is_some() {
                continue;
            }
            let key = (
                &consumer.repo,
                &provider.repo,
                &consumer.relative,
                &provider.relative,
                &requirement.module,
            );
            if seen.insert(key) {
                edges.push(Relationship {
                    source: consumer.repo.clone(),
                    target: provider.repo.clone(),
                    package: requirement.module.clone(),
                    manifest: consumer.relative.clone(),
                    provider_manifest: provider.relative.clone(),
                    version: Some(requirement.version.clone()),
                    provider_commit: None,
                    provider_indexed_commit: provider.indexed_commit.clone(),
                });
            }
        }
        for requirement in &consumer.facts.go_requirements {
            let mut providers = manifests.iter().filter_map(|(path, provider)| {
                if provider.repo == consumer.repo
                    || provider.facts.package.as_deref() != Some(requirement.module.as_str())
                    || provider.relative != "go.mod"
                {
                    return None;
                }
                verified_go_release(path.parent()?, provider, requirement)
                    .map(|commit| (provider, commit))
            });
            let Some((provider, commit)) = providers.next() else {
                continue;
            };
            if providers.next().is_some() {
                continue;
            }
            let key = (
                &consumer.repo,
                &provider.repo,
                &consumer.relative,
                &provider.relative,
                &requirement.module,
            );
            if seen.insert(key) {
                edges.push(Relationship {
                    source: consumer.repo.clone(),
                    target: provider.repo.clone(),
                    package: requirement.module.clone(),
                    manifest: consumer.relative.clone(),
                    provider_manifest: provider.relative.clone(),
                    version: Some(requirement.version.clone()),
                    provider_commit: Some(commit),
                    provider_indexed_commit: provider.indexed_commit.clone(),
                });
            }
        }
    }
    (edges, unavailable)
}

fn verified_go_release(
    root: &Path,
    provider: &Manifest,
    requirement: &GoRequirement,
) -> Option<String> {
    let corpus = travsr_core::canonical_corpus(&requirement.module);
    if provider.corpus.as_deref() != Some(corpus.as_str()) || !root.join(".git").exists() {
        return None;
    }
    let indexed_commit = provider.indexed_commit.as_deref()?;
    if indexed_commit.len() < 7 || !indexed_commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let git = |args: &[&str]| -> Option<String> {
        let output = std::process::Command::new("git")
            .current_dir(root)
            .args(args)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let origin = git(&["config", "--get", "remote.origin.url"])?;
    if travsr_core::canonical_corpus(&origin) != corpus {
        return None;
    }
    let tag = format!("refs/tags/{}^{{commit}}", requirement.version);
    let commit = git(&["rev-parse", "--verify", &tag])?;
    let head = git(&["rev-parse", "--verify", "HEAD^{commit}"])?;
    if commit != head || crate::tools::short_shas_differ(&commit, indexed_commit) != Some(false) {
        return None;
    }
    Some(commit)
}

fn read_manifests(
    repo: &str,
    db: &Path,
    manifests: &mut BTreeMap<PathBuf, Manifest>,
) -> anyhow::Result<bool> {
    let root = db
        .parent()
        .and_then(Path::parent)
        .ok_or_else(|| anyhow::anyhow!("index has no repository root"))?
        .canonicalize()?;
    let store = SqliteStore::open_read_only(db)?;
    let mut partial = false;
    let indexed_commit = store.get_meta("last_commit")?;
    let corpus = store.get_meta("corpus")?;
    for (relative, hash) in store.package_manifest_hashes()? {
        let manifest = (|| -> anyhow::Result<(PathBuf, Manifest)> {
            let path = root.join(&relative).canonicalize()?;
            anyhow::ensure!(
                path.starts_with(&root),
                "manifest escapes registered repository"
            );
            anyhow::ensure!(
                std::fs::metadata(&path)?.len() <= 4 * 1024 * 1024,
                "manifest exceeds size limit"
            );
            let bytes = std::fs::read(&path)?;
            let actual: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            anyhow::ensure!(actual == hash, "manifest changed since indexing");
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| anyhow::anyhow!("invalid manifest path"))?;
            let facts = manifest_facts(name, std::str::from_utf8(&bytes)?)?;
            Ok((
                path,
                Manifest {
                    repo: repo.to_owned(),
                    relative: relative.clone(),
                    owner_depth: root.components().count(),
                    facts,
                    indexed_commit: indexed_commit.clone(),
                    corpus: corpus.clone(),
                },
            ))
        })();
        match manifest {
            Ok((path, manifest)) => {
                if manifests
                    .get(&path)
                    .map_or(true, |existing| existing.owner_depth < manifest.owner_depth)
                {
                    manifests.insert(path, manifest);
                }
            }
            Err(error) => {
                tracing::debug!(%repo, path = %relative, %error, "manifest unavailable");
                partial = true;
            }
        }
    }
    Ok(partial)
}

pub(crate) fn repository_graph(catalog: &impl CatalogView) -> serde_json::Value {
    let repos = catalog.paths();
    // As in `SemanticGraph::open_for`: an entry whose index is gone is not a repo.
    let mut entries: Vec<_> = repos.iter().filter(|(_, db)| db.exists()).collect();
    entries.sort_by_key(|(name, _)| *name);
    let mut seen = HashSet::new();
    entries.retain(|(name, db)| {
        seen.insert(
            catalog
                .repository_id(name)
                .unwrap_or_else(|| RepositoryId::local(db)),
        )
    });
    let unique: HashMap<_, _> = entries
        .iter()
        .map(|(name, db)| ((*name).clone(), (*db).clone()))
        .collect();
    let (relations, unavailable) = relationships(&unique);
    let ids: HashMap<_, _> = entries
        .iter()
        .map(|(name, db)| {
            (
                name.as_str(),
                catalog
                    .repository_id(name)
                    .unwrap_or_else(|| RepositoryId::local(db)),
            )
        })
        .collect();
    let graph = SemanticGraph::open(catalog);
    let mut compiler_pairs: BTreeMap<_, (usize, usize)> = BTreeMap::new();
    for occurrence in &graph.references {
        let counts = compiler_pairs
            .entry((&occurrence.source.repository, &occurrence.target.repository))
            .or_default();
        counts.0 += 1;
        counts.1 += usize::from(occurrence.is_call);
    }
    let nodes: Vec<_> = entries.into_iter().map(|(name, _)| serde_json::json!({
        "id": ids[name.as_str()].as_str(), "repository_id": ids[name.as_str()].as_str(),
        "repo": name, "label": travsr_store::registry::display_name(name), "kind": "repository",
        "available": !unavailable.contains(name)
    })).collect();
    let mut declared_pairs = HashSet::new();
    let mut edges: Vec<_> = relations
        .iter()
        .map(|relation| {
            let (source, target) = (
                &ids[relation.source.as_str()],
                &ids[relation.target.as_str()],
            );
            declared_pairs.insert((source, target));
            let (references, calls) = compiler_pairs
                .get(&(source, target))
                .copied()
                .unwrap_or_default();
            serde_json::json!({
                "source": source.as_str(), "target": target.as_str(),
                "kind": "package-dependency", "provenance": "manifest", "evidence": relation,
                "compiler_reference_count": references, "compiler_call_count": calls,
            })
        })
        .collect();
    for ((source, target), (references, calls)) in compiler_pairs {
        if declared_pairs.contains(&(source, target)) {
            continue;
        }
        edges.push(serde_json::json!({
            "source": source.as_str(), "target": target.as_str(), "kind": "compiler-dependency", "provenance": "lsif",
            "evidence": {"source": graph.repositories[source].name, "target": graph.repositories[target].name},
            "compiler_reference_count": references, "compiler_call_count": calls,
        }));
    }
    let mut unavailable_repositories = unavailable;
    unavailable_repositories.extend(graph.unavailable);
    unavailable_repositories.sort();
    unavailable_repositories.dedup();
    serde_json::json!({"mode": "repositories", "nodes": nodes, "edges": edges, "partial": !unavailable_repositories.is_empty(), "unavailable_repositories": unavailable_repositories})
}

/// Evidence behind one directed repository edge in the authorized catalog.
pub fn repository_connection(
    catalog: &impl CatalogView,
    consumer: &str,
    provider: &str,
) -> anyhow::Result<serde_json::Value> {
    repository_connection_page(catalog, consumer, provider, &ConnectionQuery::default())
}

#[derive(Default)]
pub(crate) struct ConnectionQuery<'a> {
    pub offset: usize,
    pub limit: Option<usize>,
    pub token_budget: Option<usize>,
    pub evidence: Option<&'a str>,
    pub source_path: Option<&'a str>,
    pub target_symbol: Option<&'a str>,
    pub source_symbol: Option<&'a str>,
    pub target_path: Option<&'a str>,
}

pub(crate) fn repository_connection_page(
    catalog: &impl CatalogView,
    consumer: &str,
    provider: &str,
    query: &ConnectionQuery<'_>,
) -> anyhow::Result<serde_json::Value> {
    let repos = catalog.paths();
    anyhow::ensure!(repos.contains_key(consumer), "unknown source repository");
    anyhow::ensure!(repos.contains_key(provider), "unknown target repository");
    let (relations, manifest_unavailable) = relationships_from(repos, Some(consumer));
    let matching: Vec<_> = relations
        .into_iter()
        .filter(|relation| relation.source == consumer && relation.target == provider)
        .collect();
    let source_id = catalog
        .repository_id(consumer)
        .ok_or_else(|| anyhow::anyhow!("missing repository identity"))?;
    let target_id = catalog
        .repository_id(provider)
        .ok_or_else(|| anyhow::anyhow!("missing repository identity"))?;
    anyhow::ensure!(source_id != target_id, "select two distinct repositories");
    let graph = SemanticGraph::open_for(catalog, Some(&source_id), Some(&target_id));
    let mut sites = Vec::new();
    let mut source_hashes = HashMap::new();
    for reference in graph
        .references
        .iter()
        .filter(|edge| edge.source.repository == source_id && edge.target.repository == target_id)
    {
        let (Some((_, caller)), Some((_, callee))) =
            (graph.node(&reference.source), graph.node(&reference.target))
        else {
            continue;
        };
        source_hashes.insert(caller.vname.path.clone(), reference.source_hash.as_str());
        sites.push(serde_json::json!({
            "evidence": "lsif",
            "kind": if reference.is_call { "call" } else { "reference" },
            "source": {"repo": consumer, "repository_id": source_id.as_str(), "node_id": caller.id.0.to_string(), "path": caller.vname.path, "line": reference.line, "column": reference.column, "definition_line": caller.line, "symbol": travsr_core::display_label(&caller)},
            "target": {"repo": provider, "repository_id": target_id.as_str(), "node_id": callee.id.0.to_string(), "path": callee.vname.path, "line": callee.line, "symbol": travsr_core::display_label(&callee)}
        }));
    }
    let mut incomplete = !graph.unavailable.is_empty() || !manifest_unavailable.is_empty();
    if let (Some(source), Some(target)) = (
        graph.repositories.get(&source_id),
        graph.repositories.get(&target_id),
    ) {
        for relation in matching.iter().filter(|relation| {
            (relation.manifest.ends_with("go.mod") && relation.provider_manifest == "go.mod")
                || relation.manifest.ends_with("package.json")
                || relation.manifest.ends_with("pyproject.toml")
        }) {
            match connection_sites(source, target, relation) {
                Ok((rows, partial)) => {
                    sites.extend(rows);
                    incomplete |= partial;
                }
                Err(error) => {
                    tracing::warn!(%error, "source connection evidence unavailable");
                    incomplete = true;
                }
            }
        }
    }
    for site in &mut sites {
        site["source"]["repository_id"] = serde_json::json!(source_id.as_str());
        for key in ["target", "candidate_definition"] {
            if site[key].is_object() {
                site[key]["repository_id"] = serde_json::json!(target_id.as_str());
            }
        }
    }
    sites.sort_by_cached_key(|site| {
        (
            site["evidence"].as_str().unwrap_or_default().to_owned(),
            site["source"]["path"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            site["source"]["line"].as_u64().unwrap_or(0),
            site["source"]["column"].as_u64().unwrap_or(0),
            site.to_string(),
        )
    });
    sites.dedup();
    sites.retain(|site| {
        query.evidence.map_or(true, |e| site["evidence"] == e)
            && query.source_path.map_or(true, |p| {
                site["source"]["path"]
                    .as_str()
                    .is_some_and(|path| path.starts_with(p))
            })
            && query.source_symbol.map_or(true, |symbol| {
                [
                    &site["source"]["symbol"],
                    &site["source"]["caller"],
                    &site["source"]["node_id"],
                ]
                .into_iter()
                .any(|value| value == symbol)
            })
            && {
                let destinations = [&site["target"], &site["candidate_definition"]]
                    .into_iter()
                    .chain(
                        site["candidate_definitions"]
                            .as_array()
                            .into_iter()
                            .flatten(),
                    );
                if query.target_symbol.is_none() && query.target_path.is_none() {
                    true
                } else {
                    destinations.into_iter().any(|dest| {
                        query.target_symbol.map_or(true, |symbol| {
                            dest["symbol"] == symbol || dest["node_id"] == symbol
                        }) && query.target_path.map_or(true, |path| dest["path"] == path)
                    })
                }
            }
    });
    let total = sites.len();
    let compiler_sites = sites
        .iter()
        .filter(|site| site["evidence"] == "lsif")
        .count();
    let source_sites = total - compiler_sites;
    let coverage: Vec<_> = graph
        .repositories
        .iter()
        .filter(|(id, _)| **id == source_id || **id == target_id)
        .map(|(id, repo)| {
            serde_json::json!({
                "repository_id": id.as_str(), "repo": repo.name,
                "indexed_commit": repo.store.get_meta("last_commit").ok().flatten(),
                "phase_b_commit": repo.store.get_meta("phase_b_commit").ok().flatten(),
                "phase_b_warnings": repo.store.get_meta("phase_b_warnings").ok().flatten(),
                "external_reference_validation_incomplete": graph.unavailable.contains(&repo.name),
            })
        })
        .collect();
    let mut result = serde_json::json!({
        "repository_coverage": coverage,
        "source_repository_id": source_id.as_str(), "target_repository_id": target_id.as_str(),
        "relationships": matching, "sites": [], "total_sites": total,
        "compiler_sites": compiler_sites, "source_candidate_sites": source_sites,
        "partial": incomplete, "unavailable_repositories": graph.unavailable,
        "manifest_unavailable_repositories": manifest_unavailable,
        "coverage_note": "Compiler occurrences are indexed and hash-validated; source candidates are Go, TypeScript, JavaScript and Python syntax evidence from matched dependency declarations. Other languages and unresolved calls may be missing.",
        "offset": query.offset,
    });
    let mut remaining = query
        .token_budget
        .unwrap_or(usize::MAX / 4)
        .saturating_mul(4)
        .saturating_sub(result.to_string().len() + 128);
    let mut page = Vec::new();
    let mut source_text = HashMap::new();
    for mut site in sites
        .into_iter()
        .skip(query.offset)
        .take(query.limit.unwrap_or(100).clamp(1, 1000))
    {
        if site["evidence"] == "lsif" {
            if let (Some(repo), Some(path), Some(line)) = (
                graph.repositories.get(&source_id),
                site["source"]["path"].as_str(),
                site["source"]["line"].as_u64(),
            ) {
                let text = source_text.entry(path.to_owned()).or_insert_with(|| {
                    source_hashes
                        .get(path)
                        .and_then(|hash| indexed_source_text(repo, path, hash))
                });
                let code = text
                    .as_ref()
                    .and_then(|text| text.lines().nth(line.checked_sub(1)? as usize))
                    .map(|line| line.trim().chars().take(400).collect::<String>());
                if code.is_none() {
                    result["partial"] = serde_json::json!(true);
                }
                site["source"]["code"] = serde_json::json!(code);
            }
        }
        let cost = site.to_string().len() + 1;
        if cost > remaining {
            break;
        }
        remaining -= cost;
        page.push(site);
    }
    let next = query.offset.saturating_add(page.len());
    result["truncated"] = serde_json::json!(next < total);
    result["next_offset"] = serde_json::json!((next < total && !page.is_empty()).then_some(next));
    result["budget_exhausted"] = serde_json::json!(
        query.token_budget.is_some()
            && next < total
            && page.len() < query.limit.unwrap_or(100).clamp(1, 1000)
    );
    result["sites"] = serde_json::json!(page);
    Ok(result)
}

fn indexed_source_text(repo: &Repository, relative: &str, expected: &str) -> Option<String> {
    let path = repo.root.join(relative).canonicalize().ok()?;
    if !path.starts_with(&repo.root) || std::fs::metadata(&path).ok()?.len() > 4 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let actual: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if actual != expected
        || repo.store.get_file_hash(relative).ok().flatten().as_deref() != Some(expected)
    {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn connection_sites(
    source: &Repository,
    target: &Repository,
    relation: &Relationship,
) -> anyhow::Result<(Vec<serde_json::Value>, bool)> {
    use std::collections::BTreeSet;
    let consumer_manifest = relation.manifest.as_str();
    let manifest_name = Path::new(consumer_manifest)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let go = manifest_name == "go.mod";
    let module = match manifest_name {
        "pyproject.toml" => relation.package.to_lowercase().replace('-', "_"),
        _ => relation.package.clone(),
    };
    let module = module.as_str();
    let provider_directory = Path::new(&relation.provider_manifest)
        .parent()
        .map(|dir| dir.to_string_lossy().into_owned())
        .unwrap_or_default();
    let packages: HashMap<_, _> = if go {
        target
            .store
            .nodes_by_kind("go-pkg")?
            .into_iter()
            .filter_map(|node| {
                let name = node.vname.signature.rsplit('/').next()?.to_owned();
                // An external test package (`package sdk_test` in `_test.go`)
                // shares its directory with the package and cannot be imported.
                (!name.ends_with("_test")).then_some((node.vname.path, name))
            })
            .collect()
    } else {
        HashMap::new()
    };
    let manifests: Vec<_> = source
        .store
        .package_manifest_hashes()?
        .into_iter()
        .map(|(path, _)| path)
        .filter(|path| {
            Path::new(path)
                .file_name()
                .is_some_and(|name| name == manifest_name)
        })
        .collect();
    let files: BTreeSet<_> = source
        .store
        .nodes_by_kind("import")?
        .into_iter()
        .filter(|node| match manifest_name {
            "go.mod" => node.vname.language == "go",
            "package.json" => matches!(node.vname.language.as_str(), "typescript" | "javascript"),
            _ => node.vname.language == "python",
        })
        .filter_map(|node| {
            let import = node.vname.signature.strip_prefix("import:")?;
            if !go {
                let separator = if manifest_name == "package.json" {
                    '/'
                } else {
                    '.'
                };
                let rest = import.strip_prefix(module)?;
                if !rest.is_empty() && !rest.starts_with(separator) {
                    return None;
                }
                return Some((
                    node.vname.path,
                    module.to_owned(),
                    provider_directory.clone(),
                    String::new(),
                ));
            }
            let directory = match import.strip_prefix(module)? {
                "" => "",
                rest => rest.strip_prefix('/')?,
            };
            let package = packages
                .get(if directory.is_empty() { "." } else { directory })
                .cloned()
                .or_else(|| directory.is_empty().then(String::new))?;
            Some((
                node.vname.path,
                import.to_owned(),
                directory.to_owned(),
                package,
            ))
        })
        .filter(|(file, ..)| {
            manifests
                .iter()
                .filter(|manifest| {
                    Path::new(manifest)
                        .parent()
                        .is_some_and(|dir| Path::new(file).starts_with(dir))
                })
                .max_by_key(|manifest| Path::new(manifest).components().count())
                .is_some_and(|manifest| manifest == consumer_manifest)
        })
        .collect();
    let mut partial = false;
    let mut rows = Vec::new();
    let mut hashes = HashMap::new();
    for (file, import, directory, package) in files {
        let bytes = (|| -> anyhow::Result<Vec<u8>> {
            let path = source.root.join(&file).canonicalize()?;
            anyhow::ensure!(path.starts_with(&source.root), "source escapes repository");
            anyhow::ensure!(
                std::fs::metadata(&path)?.len() <= 4 * 1024 * 1024,
                "source too large"
            );
            let bytes = std::fs::read(path)?;
            let hash: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            anyhow::ensure!(
                source.store.get_file_hash(&file)?.as_deref() == Some(&hash),
                "source changed since indexing"
            );
            Ok(bytes)
        })();
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::debug!(%file, %error, "connection source unavailable");
                partial = true;
                continue;
            }
        };
        // Lossy: the uses are parsed from the bytes, and one file that is not
        // UTF-8 must not cost the relation every other file's sites.
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<_> = text.lines().collect();
        let definitions = source.store.nodes_at_path(&file)?;
        let uses = match manifest_name {
            "go.mod" => travsr_analysis::go::package_uses(&bytes, &import, &package)?,
            "package.json" => travsr_analysis::typescript::package_uses(
                &bytes,
                file.ends_with(".tsx") || file.ends_with(".jsx"),
                &import,
            )?,
            _ => travsr_analysis::python::package_uses(&bytes, &import)?,
        };
        for usage in uses {
            let mut row = serde_json::json!({
                "evidence": "source",
                "kind": if usage.member.is_none() { "import" } else if !usage.is_call { "qualified reference" } else if go { "qualified call" } else { "call" },
                "source": {"repo": source.name, "path": file, "line": usage.line, "column": usage.column, "symbol": usage.member.as_deref().unwrap_or(&import), "code": lines.get(usage.line.saturating_sub(1) as usize).map(|line| line.trim().chars().take(400).collect::<String>())}
            });
            if let Some(caller) = definitions
                .iter()
                .filter(|node| {
                    matches!(node.kind.as_str(), "function" | "method")
                        && node
                            .line
                            .zip(node.end_line)
                            .is_some_and(|(start, end)| start <= usage.line && usage.line <= end)
                })
                .min_by_key(|node| node.end_line.unwrap_or(0) - node.line.unwrap_or(0))
            {
                row["source"]["caller"] = serde_json::json!(travsr_core::display_label(caller));
                row["source"]["node_id"] = serde_json::json!(caller.id.0.to_string());
                row["source"]["definition_line"] = serde_json::json!(caller.line);
            }
            if let Some(member) = usage.member {
                let candidates = target
                    .store
                    .search_nodes_by_name_exact(&member)?
                    .into_iter()
                    .filter(|node| {
                        matches!(
                            node.kind.as_str(),
                            "function" | "method" | "class" | "type" | "interface" | "var"
                        ) && if go {
                            Path::new(&node.vname.path)
                                .parent()
                                .is_some_and(|parent| parent == Path::new(&directory))
                        } else {
                            Path::new(&node.vname.path).starts_with(&directory)
                        } && node.line.is_some()
                    });
                let mut definitions = Vec::new();
                for node in candidates {
                    let valid = target
                        .store
                        .get_file_hash(&node.vname.path)?
                        .is_some_and(|hash| {
                            verified_hash(target, &node.vname.path, &hash, &mut hashes)
                        });
                    if valid {
                        definitions.push(serde_json::json!({"repo": target.name, "path": node.vname.path, "line": node.line, "node_id": node.id.0.to_string(), "symbol": travsr_core::display_label(&node)}));
                    } else {
                        partial = true;
                    }
                }
                definitions.sort_by_cached_key(|node| node.to_string());
                row["candidate_status"] = serde_json::json!(match definitions.len() {
                    0 => "unresolved",
                    1 => "unique_candidate",
                    _ => "ambiguous",
                });
                if definitions.len() == 1 {
                    row["candidate_definition"] = definitions.pop().unwrap();
                } else if !definitions.is_empty() {
                    row["candidate_definitions"] = serde_json::json!(definitions);
                }
            }
            rows.push(row);
        }
    }
    Ok((rows, partial))
}

struct Repository {
    name: String,
    root: PathBuf,
    store: SqliteStore,
}

pub(crate) struct CrossReference {
    pub source: NodeRef,
    pub target: NodeRef,
    pub line: u32,
    pub column: Option<u32>,
    pub is_call: bool,
    source_hash: String,
}

/// Read-only graph over the repositories already authorized for a request.
pub(crate) struct SemanticGraph {
    repositories: BTreeMap<RepositoryId, Repository>,
    pub references: Vec<CrossReference>,
    outgoing: HashMap<NodeRef, Vec<usize>>,
    incoming: HashMap<NodeRef, Vec<usize>>,
    pub(crate) unavailable: Vec<String>,
}

impl SemanticGraph {
    pub fn open(catalog: &impl CatalogView) -> Self {
        Self::open_for(catalog, None, None)
    }

    fn open_for(
        catalog: &impl CatalogView,
        source_filter: Option<&RepositoryId>,
        target_filter: Option<&RepositoryId>,
    ) -> Self {
        let repos = catalog.paths();
        let mut repositories = BTreeMap::new();
        let mut unavailable = Vec::new();
        // A registry entry whose index is gone is not a repo this scope holds.
        for (name, db) in repos.iter().filter(|(_, db)| db.exists()) {
            let Some(root) = db
                .parent()
                .and_then(Path::parent)
                .and_then(|p| p.canonicalize().ok())
            else {
                unavailable.push(name.clone());
                continue;
            };
            match SqliteStore::open_read_only(db) {
                Ok(store) => {
                    repositories.insert(
                        catalog
                            .repository_id(name)
                            .unwrap_or_else(|| RepositoryId::local(db)),
                        Repository {
                            name: name.clone(),
                            root,
                            store,
                        },
                    );
                }
                Err(error) => {
                    tracing::warn!(repo = %name, %error, "semantic graph unavailable");
                    unavailable.push(name.clone());
                }
            }
        }
        let mut graph = Self {
            repositories,
            references: Vec::new(),
            outgoing: HashMap::new(),
            incoming: HashMap::new(),
            unavailable,
        };
        let mut hashes = HashMap::new();
        for (source_id, source) in &graph.repositories {
            if source_filter.is_some_and(|id| id != source_id) {
                continue;
            }
            let (external, manifest_snapshot) = match source.store.external_reference_snapshot() {
                Ok(snapshot) => snapshot,
                Err(error) => {
                    tracing::warn!(repo = %source.name, %error, "external references unavailable");
                    graph.unavailable.push(source.name.clone());
                    continue;
                }
            };
            if !external.is_empty() {
                // Absolute compiler target paths from a copied or moved index may
                // still point into the original checkout.
                if source
                    .store
                    .get_meta("repo_root")
                    .ok()
                    .flatten()
                    .is_some_and(|root| {
                        Path::new(&root).canonicalize().ok().as_ref() != Some(&source.root)
                    })
                {
                    graph.unavailable.push(source.name.clone());
                    continue;
                }
                if let Some(snapshot) = manifest_snapshot {
                    if source.store.package_manifest_hashes().ok().as_ref() != Some(&snapshot)
                        || snapshot
                            .iter()
                            .any(|(path, hash)| !verified_hash(source, path, hash, &mut hashes))
                    {
                        graph.unavailable.push(source.name.clone());
                        continue;
                    }
                } else {
                    graph.unavailable.push(source.name.clone());
                }
            }
            for reference in external {
                let target_path = Path::new(&reference.definition_path);
                let Some((target_id, target)) = graph
                    .repositories
                    .iter()
                    .filter(|(id, repo)| {
                        *id != source_id
                            && repo.root != source.root
                            && target_path.starts_with(&repo.root)
                    })
                    .max_by_key(|(_, repo)| repo.root.components().count())
                else {
                    continue;
                };
                if target_filter.is_some_and(|id| id != target_id) {
                    continue;
                }
                if graph
                    .repositories
                    .iter()
                    .any(|(id, other)| id != target_id && other.root == target.root)
                {
                    graph.unavailable.push(source.name.clone());
                    continue;
                }
                let Ok(path) = target_path.strip_prefix(&target.root) else {
                    continue;
                };
                let Some(path) = path.to_str() else { continue };
                let path = path.replace('\\', "/");
                if !verified_hash(
                    source,
                    &reference.caller_path,
                    &reference.caller_hash,
                    &mut hashes,
                ) || !verified_hash(target, &path, &reference.definition_hash, &mut hashes)
                {
                    graph.unavailable.push(source.name.clone());
                    continue;
                }
                if let Some((manifest, hash)) = &reference.definition_manifest {
                    let Ok(manifest) = Path::new(manifest).strip_prefix(&target.root) else {
                        continue;
                    };
                    if !verified_hash(
                        target,
                        &manifest.to_string_lossy().replace('\\', "/"),
                        hash,
                        &mut hashes,
                    ) {
                        graph.unavailable.push(source.name.clone());
                        continue;
                    }
                }
                let Ok(Some(caller)) = source.store.get_node(reference.caller) else {
                    graph.unavailable.push(source.name.clone());
                    continue;
                };
                if caller.vname.path != reference.caller_path {
                    graph.unavailable.push(source.name.clone());
                    continue;
                }
                let Ok(nodes) = target.store.nodes_at_path(&path) else {
                    graph.unavailable.push(source.name.clone());
                    continue;
                };
                let mut matches = nodes.into_iter().filter(|node| {
                    let name = travsr_core::display_label(node);
                    let name = name.split_once(':').map_or(name.as_ref(), |(_, leaf)| leaf);
                    let leaf = name.rsplit('.').next().unwrap_or(name);
                    leaf == reference.definition_name
                        && node.line == Some(reference.definition_line)
                        && (!reference.is_call
                            || matches!(
                                node.kind.as_str(),
                                "function" | "method" | "class" | "struct"
                            ))
                });
                let Some(callee) = matches.next() else {
                    if reference.is_call {
                        graph.unavailable.push(source.name.clone());
                    }
                    continue;
                };
                if matches.next().is_some() {
                    graph.unavailable.push(source.name.clone());
                    continue;
                }
                graph.references.push(CrossReference {
                    source: NodeRef {
                        repository: source_id.clone(),
                        node: caller.id,
                    },
                    target: NodeRef {
                        repository: target_id.clone(),
                        node: callee.id,
                    },
                    line: reference.caller_line,
                    column: reference.caller_col,
                    is_call: reference.is_call,
                    source_hash: reference.caller_hash,
                });
            }
        }
        graph.references.sort_by(|a, b| {
            (
                &a.source.repository,
                a.source.node,
                &a.target.repository,
                a.target.node,
                a.line,
                a.column,
                a.is_call,
            )
                .cmp(&(
                    &b.source.repository,
                    b.source.node,
                    &b.target.repository,
                    b.target.node,
                    b.line,
                    b.column,
                    b.is_call,
                ))
        });
        graph.references.dedup_by(|a, b| {
            let same = a.source == b.source
                && a.target == b.target
                && a.line == b.line
                && a.column == b.column;
            if same {
                b.is_call |= a.is_call;
            }
            same
        });
        for (index, reference) in graph.references.iter().enumerate() {
            graph
                .outgoing
                .entry(reference.source.clone())
                .or_default()
                .push(index);
            graph
                .incoming
                .entry(reference.target.clone())
                .or_default()
                .push(index);
        }
        graph.unavailable.sort();
        graph.unavailable.dedup();
        graph
    }

    pub fn outgoing(&self, node: &NodeRef) -> impl Iterator<Item = &CrossReference> {
        self.outgoing
            .get(node)
            .into_iter()
            .flatten()
            .map(|index| &self.references[*index])
    }

    pub fn incoming(&self, node: &NodeRef) -> impl Iterator<Item = &CrossReference> {
        self.incoming
            .get(node)
            .into_iter()
            .flatten()
            .map(|index| &self.references[*index])
    }

    pub fn node(&self, reference: &NodeRef) -> Option<(&str, Node)> {
        let repo = self.repositories.get(&reference.repository)?;
        match repo.store.get_node(reference.node) {
            Ok(Some(node)) => Some((&repo.name, node)),
            Ok(None) => None,
            Err(error) => {
                tracing::warn!(repo = %repo.name, %error, "node unavailable");
                None
            }
        }
    }

    pub fn resolve(&self, symbol: &str, path: Option<&str>, repo: Option<&str>) -> Vec<NodeRef> {
        self.repositories
            .iter()
            .filter(|(_, r)| repo.map_or(true, |name| name == r.name))
            .flat_map(|(id, r)| {
                use crate::tools::RefTarget;
                let nodes = match crate::tools::resolve_reference_targets(&r.store, symbol, path) {
                    RefTarget::Unique(node) => vec![node],
                    RefTarget::Family(nodes) | RefTarget::Ambiguous(nodes) => nodes,
                    RefTarget::None => Vec::new(),
                };
                nodes.into_iter().map(|node| NodeRef {
                    repository: id.clone(),
                    node: node.id,
                })
            })
            .collect()
    }

    /// Reference queries keep ambiguous definitions unresolved within each checkout.
    pub fn resolve_unambiguous(
        &self,
        symbol: &str,
        path: Option<&str>,
        repo: Option<&str>,
        relations: &[Relationship],
    ) -> Vec<NodeRef> {
        // Only a repo another one links into can hold a cross-repository
        // target; resolving in the rest repeats the local search for nothing.
        let linked: HashSet<_> = self
            .references
            .iter()
            .map(|reference| &reference.target.repository)
            .collect();
        self.repositories
            .iter()
            .filter(|(id, r)| {
                linked.contains(id) || relations.iter().any(|relation| relation.target == r.name)
            })
            .filter(|(_, r)| repo.map_or(true, |name| name == r.name))
            .flat_map(|(id, r)| {
                use crate::tools::RefTarget;
                let nodes = match crate::tools::resolve_reference_targets(&r.store, symbol, path) {
                    RefTarget::Unique(node) => vec![node],
                    RefTarget::Family(nodes) => nodes,
                    _ => Vec::new(),
                };
                nodes.into_iter().map(|node| NodeRef {
                    repository: id.clone(),
                    node: node.id,
                })
            })
            .collect()
    }

    pub fn reverse_impact(
        &self,
        provider: &str,
        file: &str,
        limit: usize,
    ) -> (Vec<(String, String)>, bool) {
        let Some((id, repository)) = self.repositories.iter().find(|(_, r)| r.name == provider)
        else {
            return (Vec::new(), true);
        };
        let Ok(nodes) = repository.store.nodes_at_path(file) else {
            return (Vec::new(), true);
        };
        let mut queue: VecDeque<_> = nodes
            .into_iter()
            .map(|node| NodeRef {
                repository: id.clone(),
                node: node.id,
            })
            .collect();
        let mut visited = HashSet::new();
        let mut files = std::collections::BTreeSet::new();
        let mut truncated = false;
        while let Some(current) = queue.pop_front() {
            if !visited.insert(current.clone()) {
                continue;
            }
            if visited.len() > 10_000 || files.len() >= limit {
                truncated = true;
                break;
            }
            if &current.repository != id {
                if let Some((repo, node)) = self.node(&current) {
                    if !node.vname.path.is_empty() {
                        files.insert((repo.to_owned(), node.vname.path));
                    }
                }
            }
            if let Some(repository) = self.repositories.get(&current.repository) {
                match repository.store.iter_edges_to(current.node) {
                    Ok(edges) => queue.extend(
                        edges
                            .into_iter()
                            .filter(|edge| edge.kind == EdgeKind::RefCall)
                            .map(|edge| NodeRef {
                                repository: current.repository.clone(),
                                node: edge.src,
                            }),
                    ),
                    Err(error) => {
                        tracing::warn!(
                            repo = %repository.name,
                            %error,
                            "reverse traversal unavailable"
                        )
                    }
                }
            }
            queue.extend(
                self.incoming(&current)
                    .filter(|edge| edge.is_call)
                    .map(|edge| edge.source.clone()),
            );
        }
        (files.into_iter().collect(), truncated)
    }

    pub fn call_provenance(&self, source: &NodeRef, target: &NodeRef) -> String {
        if source.repository != target.repository {
            return "lsif".to_owned();
        }
        self.repositories
            .get(&source.repository)
            .and_then(|repo| {
                repo.store
                    .iter_edges_from_kind(source.node, EdgeKind::RefCall)
                    .ok()
            })
            .and_then(|edges| edges.into_iter().find(|edge| edge.dst == target.node))
            .and_then(|edge| edge.provenance)
            .unwrap_or_else(|| "unclassified".to_owned())
    }

    pub fn call_path(
        &self,
        source: &NodeRef,
        target: &NodeRef,
        filter: &dyn travsr_retrieval::EdgeFilter,
    ) -> Option<Vec<NodeRef>> {
        let allowed = |reference: &NodeRef| {
            self.node(reference)
                .is_some_and(|(_, node)| filter.allow(node.id, node.id, Some(&node.vname.corpus)))
        };
        if !allowed(source) || !allowed(target) {
            return None;
        }
        let mut queue = VecDeque::from([source.clone()]);
        let mut previous: HashMap<NodeRef, Option<NodeRef>> =
            HashMap::from([(source.clone(), None)]);
        while let Some(current) = queue.pop_front() {
            if &current == target {
                let mut path = vec![current];
                while let Some(Some(parent)) = previous.get(path.last()?) {
                    path.push(parent.clone());
                }
                path.reverse();
                return Some(path);
            }
            if previous.len() >= 10_000 {
                return None;
            }
            let repository = self.repositories.get(&current.repository)?;
            let local = match repository
                .store
                .iter_edges_from_kind(current.node, EdgeKind::RefCall)
            {
                Ok(edges) => edges,
                Err(error) => {
                    tracing::warn!(repo = %repository.name, %error, "call traversal unavailable");
                    return None;
                }
            };
            let next = local
                .into_iter()
                .map(|edge| NodeRef {
                    repository: current.repository.clone(),
                    node: edge.dst,
                })
                .chain(
                    self.outgoing(&current)
                        .filter(|edge| edge.is_call)
                        .map(|edge| edge.target.clone()),
                );
            for node in next {
                if !previous.contains_key(&node) && allowed(&node) {
                    previous.insert(node.clone(), Some(current.clone()));
                    queue.push_back(node);
                }
            }
        }
        None
    }
}

fn verified_hash(
    repo: &Repository,
    relative: &str,
    expected: &str,
    cache: &mut HashMap<PathBuf, String>,
) -> bool {
    let Ok(Some(indexed)) = repo.store.get_file_hash(relative) else {
        return false;
    };
    if indexed != expected {
        return false;
    }
    let Ok(path) = repo.root.join(relative).canonicalize() else {
        return false;
    };
    if !path.starts_with(&repo.root) {
        return false;
    }
    if let Some(hash) = cache.get(&path) {
        return hash == expected;
    }
    let Ok(metadata) = std::fs::metadata(&path) else {
        return false;
    };
    if metadata.len() > 4 * 1024 * 1024 {
        return false;
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let valid = hash == expected;
    cache.insert(path, hash);
    valid
}

pub(crate) fn affected_repositories(
    repos: &HashMap<String, PathBuf>,
    provider: &str,
) -> (Vec<String>, Vec<String>) {
    let (relations, unavailable) = relationships(repos);
    let mut visited = HashSet::from([provider.to_owned()]);
    let mut queue = VecDeque::from([provider.to_owned()]);
    let mut affected = Vec::new();
    while let Some(target) = queue.pop_front() {
        for edge in relations.iter().filter(|edge| edge.target == target) {
            if visited.insert(edge.source.clone()) {
                affected.push(edge.source.clone());
                queue.push_back(edge.source.clone());
            }
        }
    }
    affected.sort();
    (affected, unavailable)
}

/// Query-local numeric IDs adapt qualified nodes to the existing PPR implementation.
struct RankGraph<'a> {
    graph: &'a SemanticGraph,
    ids: std::cell::RefCell<(HashMap<NodeRef, travsr_core::NodeId>, Vec<NodeRef>)>,
}

impl<'a> RankGraph<'a> {
    fn new(graph: &'a SemanticGraph) -> Self {
        Self {
            graph,
            ids: std::cell::RefCell::new((HashMap::new(), Vec::new())),
        }
    }

    fn id(&self, reference: NodeRef) -> travsr_core::NodeId {
        let mut ids = self.ids.borrow_mut();
        if let Some(id) = ids.0.get(&reference) {
            return *id;
        }
        let id = travsr_core::NodeId(ids.1.len() as u64);
        ids.0.insert(reference.clone(), id);
        ids.1.push(reference);
        id
    }

    fn reference(&self, id: travsr_core::NodeId) -> Option<NodeRef> {
        self.ids.borrow().1.get(id.0 as usize).cloned()
    }

    fn groups(
        &self,
        ids: &[travsr_core::NodeId],
    ) -> BTreeMap<RepositoryId, Vec<travsr_core::NodeId>> {
        let mut groups: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for reference in ids.iter().filter_map(|id| self.reference(*id)) {
            groups
                .entry(reference.repository)
                .or_default()
                .push(reference.node);
        }
        groups
    }
}

impl travsr_store::GraphReader for RankGraph<'_> {
    fn read_nodes(
        &self,
        ids: &[travsr_core::NodeId],
    ) -> Result<Vec<Node>, travsr_error::StoreError> {
        let mut nodes = Vec::new();
        for (repo, local) in self.groups(ids) {
            for mut node in self.graph.repositories[&repo].store.get_nodes(&local)? {
                node.id = self.id(NodeRef {
                    repository: repo.clone(),
                    node: node.id,
                });
                nodes.push(node);
            }
        }
        Ok(nodes)
    }

    fn read_outgoing(
        &self,
        ids: &[travsr_core::NodeId],
    ) -> Result<Vec<travsr_core::Edge>, travsr_error::StoreError> {
        let mut edges = Vec::new();
        for (repo, local) in self.groups(ids) {
            for mut edge in self.graph.repositories[&repo]
                .store
                .iter_edges_from_batch(&local)?
            {
                edge.src = self.id(NodeRef {
                    repository: repo.clone(),
                    node: edge.src,
                });
                edge.dst = self.id(NodeRef {
                    repository: repo.clone(),
                    node: edge.dst,
                });
                edges.push(edge);
            }
        }
        let mut seen = HashSet::new();
        for node in ids.iter().filter_map(|id| self.reference(*id)) {
            for reference in self
                .graph
                .outgoing(&node)
                .filter(|reference| reference.is_call)
            {
                let source = self.id(reference.source.clone());
                let target = self.id(reference.target.clone());
                if seen.insert((source, target)) {
                    let mut edge = travsr_core::Edge::new(source, target, EdgeKind::RefCall);
                    edge.provenance = Some("lsif".to_owned());
                    edges.push(edge);
                }
            }
        }
        Ok(edges)
    }
}

/// Rank linked code using the same weighted PPR and knapsack used by local retrieval.
pub(crate) fn linked_context(
    repos: &HashMap<String, PathBuf>,
    query: &str,
    budget: usize,
    include_snippets: bool,
    snippet_budget: Option<usize>,
) -> Option<String> {
    use travsr_store::GraphReader;
    let graph = SemanticGraph::open(repos);
    if budget == 0 {
        return None;
    }
    let exact = graph.resolve(query, None, None);
    let distinct_exact: HashSet<_> = exact
        .iter()
        .map(|reference| &reference.repository)
        .collect();
    if graph.references.is_empty() && distinct_exact.len() < 2 {
        return None;
    }
    let rank = RankGraph::new(&graph);
    let weighted: Vec<_> = if exact.is_empty() {
        graph
            .repositories
            .iter()
            .flat_map(|(id, repo)| {
                let seeds = crate::seed::build_seed_set(
                    &repo.store,
                    query,
                    &travsr_retrieval::OpenFilter,
                    Vec::new(),
                    &HashMap::new(),
                    None,
                );
                // Weak seeds are left to the per-repo path, which abstains on
                // them where a single repo would.
                let confidence = match seeds.confidence {
                    crate::seed::Confidence::Exact => 1.0,
                    crate::seed::Confidence::Strong => 0.75,
                    crate::seed::Confidence::Weak | crate::seed::Confidence::None => 0.0,
                };
                let total: f32 = seeds.seeds.iter().map(|seed| seed.weight).sum();
                seeds
                    .ppr_seeds()
                    .into_iter()
                    .filter(move |_| confidence > 0.0 && total > 0.0)
                    .map(|(node, weight)| {
                        (
                            rank.id(NodeRef {
                                repository: id.clone(),
                                node,
                            }),
                            confidence * weight / total,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    } else {
        exact
            .iter()
            .cloned()
            .map(|reference| (rank.id(reference), 1.0))
            .collect()
    };
    if weighted.is_empty() {
        return None;
    }
    let seed_ids: Vec<_> = weighted.iter().map(|(id, _)| *id).collect();
    let ranked = match travsr_retrieval::ppr_weighted(
        &rank,
        &weighted,
        travsr_retrieval::context_candidates(),
        &travsr_retrieval::OpenFilter,
    ) {
        Ok(ranked) => ranked,
        Err(error) => {
            tracing::warn!(%error, "federated ranking failed");
            return None;
        }
    };
    let reached: HashSet<_> = ranked
        .iter()
        .filter_map(|(id, _)| rank.reference(*id))
        .collect();
    if distinct_exact.len() < 2
        && !graph
            .references
            .iter()
            .any(|r| r.is_call && reached.contains(&r.source) && reached.contains(&r.target))
    {
        return None;
    }
    let scores: HashMap<_, _> = ranked.iter().copied().collect();
    let ids: Vec<_> = ranked.iter().map(|(id, _)| *id).collect();
    let nodes = match rank.read_nodes(&ids) {
        Ok(nodes) => nodes,
        Err(error) => {
            tracing::warn!(%error, "federated nodes unavailable");
            return None;
        }
    };
    let mut candidates: Vec<_> = nodes
        .into_iter()
        .filter(|node| !crate::tools::is_noise_seed(node))
        .filter_map(|node| scores.get(&node.id).copied().map(|score| (node, score)))
        .collect();
    candidates.sort_by(|a, b| {
        b.1.total_cmp(&a.1).then_with(|| {
            let left = rank.reference(a.0.id);
            let right = rank.reference(b.0.id);
            left.as_ref()
                .map(|r| (&r.repository, r.node))
                .cmp(&right.as_ref().map(|r| (&r.repository, r.node)))
        })
    });
    let (named, rest): (Vec<_>, _) = candidates
        .into_iter()
        .partition(|(node, _)| seed_ids.contains(&node.id));
    let mut remaining = if include_snippets && snippet_budget.is_none() {
        budget / 2
    } else {
        budget
    };
    let mut selected = travsr_retrieval::knapsack(named, remaining);
    remaining = remaining.saturating_sub(selected.iter().map(travsr_retrieval::token_cost).sum());
    selected.extend(travsr_retrieval::knapsack(rest, remaining));
    let total: usize = selected.iter().map(travsr_retrieval::token_cost).sum();
    let mut snippet_remaining = if include_snippets {
        snippet_budget.unwrap_or(budget.saturating_sub(total))
    } else {
        0
    };
    let mut lines = vec![format!(
        "[retrieval: {} + federated graph]",
        if exact.is_empty() {
            "lexical anchors"
        } else {
            "exact anchors"
        }
    )];
    if !graph.unavailable.is_empty() {
        lines.push(format!(
            "[note: partial repository coverage: {}]",
            crate::tools::repo_short_names(&graph.unavailable, repos)
        ));
    }
    for node in &selected {
        let Some(reference) = rank.reference(node.id) else {
            continue;
        };
        let repo = &graph.repositories[&reference.repository];
        lines.push(format!(
            "[{}] {} ({}) @ {}:{}",
            crate::tools::repo_short_name(&repo.name, repos),
            travsr_core::display_label(node),
            node.kind,
            node.vname.path,
            node.line.unwrap_or(0)
        ));
        if snippet_remaining > 0 {
            if let Some(snippet) = travsr_analysis::snippet::snippet_for_node(node, &repo.root) {
                let cost = snippet
                    .len()
                    .div_ceil(travsr_retrieval::TOKEN_CHARS_PER_TOKEN);
                if cost <= snippet_remaining {
                    snippet_remaining -= cost;
                    lines.push(snippet);
                }
            }
        }
    }
    lines.push(format!("[{} nodes, ~{total} tokens]", selected.len()));
    Some(lines.join("\n"))
}
#[cfg(test)]
mod tests {
    use super::*;
    use travsr_core::{ExternalReference, Node, VName};

    fn hash(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn fixture(root: &Path, name: &str, manifest: &str, symbol: &str) -> (PathBuf, Node) {
        std::fs::create_dir_all(root.join(".travsr")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        let bytes = format!("pub fn {symbol}() {{}}\n");
        std::fs::write(root.join("src/lib.rs"), &bytes).unwrap();
        std::fs::write(root.join("Cargo.toml"), manifest).unwrap();
        let db = root.join(".travsr/graph.db");
        let mut store = SqliteStore::open(&db).unwrap();
        store
            .put_file_hash("src/lib.rs", &hash(bytes.as_bytes()))
            .unwrap();
        store
            .put_file_hash("Cargo.toml", &hash(manifest.as_bytes()))
            .unwrap();
        let node = Node::new(
            VName::new(name, "", "src/lib.rs", "rust", format!("fn:{symbol}")),
            "function",
        )
        .with_line(1)
        .with_end_line(1);
        store.put_node(&node).unwrap();
        (db, node)
    }

    #[test]
    fn npm_and_python_dependencies_list_source_call_candidates() {
        let tmp = tempfile::tempdir().unwrap();
        let index = |root: &Path,
                     name: &str,
                     files: &[(&str, &str)],
                     nodes: &[(&str, &str, &str, &str, u32)]| {
            let db = root.join(".travsr/graph.db");
            std::fs::create_dir_all(db.parent().unwrap()).unwrap();
            let mut store = SqliteStore::open(&db).unwrap();
            for (path, text) in files {
                std::fs::create_dir_all(root.join(path).parent().unwrap()).unwrap();
                std::fs::write(root.join(path), text).unwrap();
                store.put_file_hash(path, &hash(text.as_bytes())).unwrap();
            }
            for (path, language, signature, kind, line) in nodes {
                let vname = VName::new(name, "", *path, *language, *signature);
                let node = Node::new(vname, *kind)
                    .with_line(*line)
                    .with_end_line(*line);
                store.put_node(&node).unwrap();
            }
            db
        };
        let sdk = index(
            &tmp.path().join("sdk"),
            "sdk",
            &[
                ("package.json", r#"{"name":"sdk","version":"1.0.0"}"#),
                ("index.ts", "export function greet() {}\n"),
                (
                    "pyproject.toml",
                    "[project]\nname = \"py-sdk\"\nversion = \"0.1.0\"\n",
                ),
                ("py_sdk/__init__.py", "def hello():\n    pass\n"),
            ],
            &[
                ("index.ts", "typescript", "fn:greet", "function", 1),
                ("py_sdk/__init__.py", "python", "fn:hello", "function", 1),
            ],
        );
        let app = index(
            &tmp.path().join("app"),
            "app",
            &[
                ("package.json", r#"{"name":"app","dependencies":{"sdk":"file:../sdk"}}"#),
                ("src/main.ts", "import { greet } from \"sdk\";\nexport function run() { greet(); }\n"),
                ("pyproject.toml", "[project]\nname = \"app\"\ndependencies = [\"py-sdk\"]\n[tool.uv.sources]\npy-sdk = { path = \"../sdk\" }\n"),
                ("app.py", "from py_sdk import hello\n\ndef main(): hello()\n"),
            ],
            &[
                ("src/main.ts", "typescript", "import:sdk", "import", 1),
                ("src/main.ts", "typescript", "fn:run", "function", 2),
                ("app.py", "python", "import:py_sdk", "import", 1),
                ("app.py", "python", "fn:main", "function", 3),
            ],
        );
        let repos = HashMap::from([("app".to_owned(), app), ("sdk".to_owned(), sdk)]);
        assert_eq!(relationships(&repos).0.len(), 2);
        let details = repository_connection(&repos, "app", "sdk").unwrap();
        let calls: Vec<_> = details["sites"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|site| site["kind"] == "call")
            .map(|site| {
                (
                    site["source"]["caller"].as_str().unwrap().to_owned(),
                    site["candidate_definition"]["path"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                )
            })
            .collect();
        assert_eq!(
            calls,
            [
                ("fn:main".to_owned(), "py_sdk/__init__.py".to_owned()),
                ("fn:run".to_owned(), "index.ts".to_owned())
            ],
            "{details}"
        );
    }

    #[test]
    fn csproj_references_and_maven_coordinates_link_repositories() {
        let tmp = tempfile::tempdir().unwrap();
        let index = |name: &str, files: &[(&str, &str)]| {
            let root = tmp.path().join(name);
            let db = root.join(".travsr/graph.db");
            std::fs::create_dir_all(db.parent().unwrap()).unwrap();
            let mut store = SqliteStore::open(&db).unwrap();
            for (path, text) in files {
                std::fs::write(root.join(path), text).unwrap();
                store.put_file_hash(path, &hash(text.as_bytes())).unwrap();
            }
            (name.to_owned(), db)
        };
        let pom = |artifact: &str, version: &str, dependency: &str| {
            format!("<project><groupId>com.ex</groupId><artifactId>{artifact}</artifactId><version>{version}</version><dependencies>{dependency}</dependencies></project>")
        };
        let needs_sdk = "<dependency><groupId>com.ex</groupId><artifactId>sdk</artifactId><version>1.0</version></dependency>";
        let repos = HashMap::from([
            index(
                "app",
                &[
                    (
                        "App.csproj",
                        r#"<Project><ItemGroup><ProjectReference Include="..\lib\Lib.csproj" /></ItemGroup></Project>"#,
                    ),
                    ("pom.xml", &pom("app", "1.0", needs_sdk)),
                ],
            ),
            index(
                "lib",
                &[
                    ("Lib.csproj", "<Project />"),
                    ("pom.xml", &pom("sdk", "1.0", "")),
                ],
            ),
            index("old", &[("pom.xml", &pom("sdk", "0.9", ""))]),
        ]);
        let mut edges: Vec<_> = relationships(&repos)
            .0
            .into_iter()
            .map(|edge| (edge.source, edge.target, edge.manifest))
            .collect();
        edges.sort();
        assert_eq!(
            edges,
            [
                ("app".to_owned(), "lib".to_owned(), "App.csproj".to_owned()),
                ("app".to_owned(), "lib".to_owned(), "pom.xml".to_owned())
            ]
        );
        let repos = HashMap::from([
            repos
                .get_key_value("app")
                .map(|(k, v)| (k.clone(), v.clone()))
                .unwrap(),
            repos
                .get_key_value("lib")
                .map(|(k, v)| (k.clone(), v.clone()))
                .unwrap(),
            index("copy", &[("pom.xml", &pom("sdk", "1.0", ""))]),
        ]);
        assert!(
            relationships(&repos)
                .0
                .iter()
                .all(|edge| edge.manifest != "pom.xml"),
            "an ambiguous Maven provider links nothing"
        );
    }

    #[test]
    fn federation_preserves_checkout_identity_and_traverses_verified_references() {
        let tmp = tempfile::tempdir().unwrap();
        let a = tmp.path().join("app");
        let b = tmp.path().join("sdk");
        let (app, caller) = fixture(&a, "app", "[package]\nname='app'\nversion='1.0.0'\n[dependencies]\nsdk={path='../sdk',version='1'}", "entry");
        let (sdk, callee) = fixture(
            &b,
            "sdk",
            "[package]\nname='sdk'\nversion='1.0.0'",
            "shared_api",
        );
        let repos = HashMap::from([
            ("app".to_owned(), app.clone()),
            ("sdk".to_owned(), sdk.clone()),
        ]);
        let (relations, unavailable) = relationships(&repos);
        assert_eq!(relations.len(), 1);
        assert!(unavailable.is_empty());
        assert_eq!(affected_repositories(&repos, "sdk").0, vec!["app"]);
        let occurrence = ExternalReference {
            caller: caller.id,
            caller_path: "src/lib.rs".into(),
            caller_hash: hash(&std::fs::read(a.join("src/lib.rs")).unwrap()),
            caller_line: 1,
            caller_col: Some(0),
            definition_manifest: None,
            definition_path: b
                .join("src/lib.rs")
                .canonicalize()
                .unwrap()
                .to_string_lossy()
                .into_owned(),
            definition_hash: hash(&std::fs::read(b.join("src/lib.rs")).unwrap()),
            definition_line: 1,
            definition_name: "shared_api".into(),
            is_call: true,
        };
        SqliteStore::open(&app)
            .unwrap()
            .replace_external_references(std::slice::from_ref(&occurrence))
            .unwrap();
        let graph = SemanticGraph::open(&repos);
        assert_eq!(graph.references.len(), 1);
        let details = repository_connection(&repos, "app", "sdk").unwrap();
        assert_eq!(details["sites"][0]["evidence"], "lsif");
        assert_eq!(details["sites"][0]["source"]["line"], 1);
        assert_eq!(details["sites"][0]["target"]["path"], "src/lib.rs");
        let source = NodeRef {
            repository: RepositoryId::local(&app),
            node: caller.id,
        };
        let target = NodeRef {
            repository: RepositoryId::local(&sdk),
            node: callee.id,
        };
        assert_eq!(
            graph.call_path(&source, &target, &travsr_retrieval::OpenFilter),
            Some(vec![source.clone(), target.clone()])
        );
        let context = linked_context(&repos, "entry", 100, false, None).unwrap();
        assert!(
            context.contains("[app]") && context.contains("[sdk]"),
            "{context}"
        );
        let raw = crate::tools::get_execution_path_global(
            &repos,
            "entry",
            "shared_api",
            None,
            &travsr_retrieval::OpenFilter,
        );
        assert!(raw.contains("[app]") && raw.contains("[sdk]"), "{raw}");
        let raw = crate::tools::get_callers_global(&repos, "shared_api", None, Some("sdk"));
        assert!(raw.contains("[app]"), "{raw}");
        assert!(raw.contains("1 recorded call locations"), "{raw}");
        assert!(!raw.contains("no call to"), "{raw}");
        let raw = crate::tools::find_references_global(&repos, "shared_api", None, Some("sdk"));
        assert!(raw.contains("[app]"), "{raw}");
        assert!(raw.contains("1 recorded reference locations"), "{raw}");
        assert!(!raw.contains("0 recorded reference(s)"), "{raw}");
        // Cross-repository rows carry the short labels local rows do (#1172),
        // also when the registry keys repos by their full path.
        let (app_key, sdk_key) = (
            a.to_string_lossy().into_owned(),
            b.to_string_lossy().into_owned(),
        );
        let full = HashMap::from([(app_key, app.clone()), (sdk_key.clone(), sdk.clone())]);
        let root = format!("[{}", tmp.path().display());
        for raw in [
            crate::tools::get_callers_global(&full, "shared_api", None, Some(&sdk_key)),
            crate::tools::find_references_global(&full, "shared_api", None, Some(&sdk_key)),
            crate::tools::get_execution_path_global(
                &full,
                "entry",
                "shared_api",
                None,
                &travsr_retrieval::OpenFilter,
            ),
            linked_context(&full, "entry", 100, false, None).unwrap(),
        ] {
            assert!(raw.contains("[app]") && !raw.contains(&root), "{raw}");
        }
        let raw = crate::tools::get_graph_json_global(
            &repos,
            None,
            &crate::tools::GraphJsonParams {
                query: "entry",
                ..Default::default()
            },
        );
        let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(
            data["edges"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e["cross_repository"] == true),
            "{raw}"
        );
        assert!(
            SemanticGraph::open(&HashMap::from([("app".into(), app.clone())]))
                .references
                .is_empty()
        );
        // A call and its reference at the same byte location are one occurrence.
        // Two calls on the same line at distinct columns must both survive.
        let mut reference = occurrence.clone();
        reference.is_call = false;
        let mut second_call = occurrence.clone();
        second_call.caller_col = Some(8);
        let mut crate_root = reference.clone();
        crate_root.definition_name = "pub".into();
        SqliteStore::open(&app)
            .unwrap()
            .replace_external_references(&[occurrence.clone(), reference, second_call, crate_root])
            .unwrap();
        let graph = SemanticGraph::open(&repos);
        assert_eq!(graph.references.len(), 2);
        assert!(graph.references.iter().all(|site| site.is_call));
        assert!(graph.unavailable.is_empty(), "{:?}", graph.unavailable);
        let catalog =
            travsr_store::federation::RepositoryCatalog::managed("tenant-a", repos.clone());
        let source_id = catalog.repository_id("app").unwrap();
        let target_id = catalog.repository_id("sdk").unwrap();
        let args = serde_json::json!({"source_repo": source_id.as_str(), "target_repo": target_id.as_str(), "limit": 1, "target_symbol": callee.id.0.to_string()});
        let response =
            crate::browse_global_tool_call(&catalog, "get_repository_connection", args.clone())
                .unwrap();
        let page: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(page["total_sites"], 2);
        assert_eq!(page["compiler_sites"], 2);
        assert_eq!(page["sites"].as_array().unwrap().len(), 1);
        assert_eq!(page["next_offset"], 1);
        // SEC-001: what an MCP client receives is enveloped, never raw source.
        let mcp: serde_json::Value = serde_json::from_str(&crate::server::dispatch_global_tool(
            &catalog,
            serde_json::json!(1),
            serde_json::json!({"name": "get_repository_connection", "arguments": args.clone()}),
            false,
        ))
        .unwrap();
        let text = mcp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.starts_with("<travsr-data>") && text.ends_with("</travsr-data>"),
            "{text}"
        );
        assert!(mcp["result"]["structuredContent"].is_null(), "{mcp}");
        let mut next = args.clone();
        next["offset"] = serde_json::json!(1);
        let page_two: serde_json::Value = serde_json::from_str(
            &crate::browse_global_tool_call(&catalog, "get_repository_connection", next).unwrap(),
        )
        .unwrap();
        assert_ne!(
            page["sites"][0]["source"]["column"],
            page_two["sites"][0]["source"]["column"]
        );
        assert!(page_two["next_offset"].is_null());
        let other_tenant =
            travsr_store::federation::RepositoryCatalog::managed("tenant-b", repos.clone());
        assert!(
            crate::browse_global_tool_call(&other_tenant, "get_repository_connection", args)
                .is_err()
        );
        let copied = tmp.path().join("copy/app");
        let (copy_db, _) = fixture(&copied, "app", "[package]\nname='app'\nversion='1.0.0'\n[dependencies]\nsdk={path='../sdk',version='1'}", "entry");
        let mut copy_store = SqliteStore::open(&copy_db).unwrap();
        copy_store
            .set_meta("repo_root", a.to_str().unwrap())
            .unwrap();
        copy_store
            .replace_external_references(&[occurrence])
            .unwrap();
        drop(copy_store);
        let copied_repos = HashMap::from([("copy".into(), copy_db), ("sdk".into(), sdk.clone())]);
        let copied_graph = SemanticGraph::open(&copied_repos);
        assert!(copied_graph.references.is_empty());
        assert!(copied_graph.unavailable.contains(&"copy".to_owned()));
        std::fs::write(b.join("src/lib.rs"), "pub fn shared_api() { changed(); }").unwrap();
        assert!(SemanticGraph::open(&repos).references.is_empty());
        std::fs::write(a.join("Cargo.toml"), "[package]\nname='app'").unwrap();
        assert!(relationships(&repos).0.is_empty());
    }

    #[test]
    fn go_requirements_resolve_only_matching_indexed_releases() {
        let tmp = tempfile::tempdir().unwrap();
        let provider = tmp.path().join("provider");
        let consumer = tmp.path().join("consumer");
        let module = "github.com/example/Rate-Limiter";
        let git = |root: &Path, args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(root)
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let manifest = format!("module {module}\n");
        std::fs::create_dir_all(&provider).unwrap();
        std::fs::write(provider.join("go.mod"), &manifest).unwrap();
        git(&provider, &["init", "-q"]);
        git(
            &provider,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/example/Rate-Limiter.git",
            ],
        );
        git(&provider, &["add", "go.mod"]);
        git(
            &provider,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "package",
            ],
        );
        git(&provider, &["tag", "v1.1.0"]);
        let commit = git(&provider, &["rev-parse", "HEAD"]);
        let provider_db = provider.join(".travsr/graph.db");
        std::fs::create_dir_all(provider_db.parent().unwrap()).unwrap();
        let mut store = SqliteStore::open(&provider_db).unwrap();
        store
            .put_file_hash("go.mod", &hash(manifest.as_bytes()))
            .unwrap();
        store
            .set_meta("corpus", "github.com/example/rate-limiter")
            .unwrap();
        store.set_meta("last_commit", &commit[..7]).unwrap();
        drop(store);
        std::fs::create_dir_all(&consumer).unwrap();
        let consumer_db = consumer.join(".travsr/graph.db");
        std::fs::create_dir_all(consumer_db.parent().unwrap()).unwrap();
        let write_consumer = |version: &str| {
            let manifest = format!("module example.com/app\nrequire {module} {version}\n");
            std::fs::write(consumer.join("go.mod"), &manifest).unwrap();
            SqliteStore::open(&consumer_db)
                .unwrap()
                .put_file_hash("go.mod", &hash(manifest.as_bytes()))
                .unwrap();
        };
        write_consumer("v1.1.0");
        let repos = HashMap::from([
            ("app".into(), consumer_db.clone()),
            ("sdk".into(), provider_db.clone()),
        ]);
        let (edges, unavailable) = relationships(&repos);
        assert!(unavailable.is_empty());
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].version.as_deref(), Some("v1.1.0"));
        assert_eq!(edges[0].provider_commit.as_deref(), Some(commit.as_str()));
        let code = format!("package main\nimport sdk \"{module}\"\nfunc run() {{ sdk.New() }}\n");
        std::fs::write(consumer.join("main.go"), &code).unwrap();
        let mut store = SqliteStore::open(&consumer_db).unwrap();
        store
            .put_file_hash("main.go", &hash(code.as_bytes()))
            .unwrap();
        store
            .put_node(
                &Node::new(
                    VName::new("app", "", "main.go", "go", format!("import:{module}")),
                    "import",
                )
                .with_line(2),
            )
            .unwrap();
        drop(store);
        let details = repository_connection(&repos, "app", "sdk").unwrap();
        assert_eq!(details["sites"].as_array().unwrap().len(), 2);
        assert_eq!(details["sites"][1]["kind"], "qualified call");
        assert_eq!(details["sites"][1]["source"]["symbol"], "New");
        let code = format!(
            "package main\nimport (\n\"{module}/client\"\n\"{module}/v2\"\n)\nfunc sub() {{ client.Dial() }}\n"
        );
        std::fs::write(consumer.join("sub.go"), &code).unwrap();
        let mut store = SqliteStore::open(&consumer_db).unwrap();
        store
            .put_file_hash("sub.go", &hash(code.as_bytes()))
            .unwrap();
        for import in ["client", "v2"] {
            store
                .put_node(&Node::new(
                    VName::new(
                        "app",
                        "",
                        "sub.go",
                        "go",
                        format!("import:{module}/{import}"),
                    ),
                    "import",
                ))
                .unwrap();
        }
        drop(store);
        SqliteStore::open(&provider_db)
            .unwrap()
            .put_node(&Node::new(
                VName::new("sdk", "", "client", "go", "go-pkg:client/client"),
                "go-pkg",
            ))
            .unwrap();
        let details = repository_connection(&repos, "app", "sdk").unwrap();
        let symbols: Vec<_> = details["sites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|site| site["source"]["symbol"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            symbols,
            [module, "New", &format!("{module}/client"), "Dial"]
        );
        // An external test package beside `client`, and a consumer file that is
        // not UTF-8, cost no site.
        SqliteStore::open(&provider_db)
            .unwrap()
            .put_node(&Node::new(
                VName::new("sdk", "", "client", "go", "go-pkg:client/client_test"),
                "go-pkg",
            ))
            .unwrap();
        let mut latin = b"package main\n// caf\xe9\n".to_vec();
        latin.extend(format!("import \"{module}/client\"\nfunc l() {{ client.Dial() }}\n").bytes());
        std::fs::write(consumer.join("latin.go"), &latin).unwrap();
        let mut store = SqliteStore::open(&consumer_db).unwrap();
        store.put_file_hash("latin.go", &hash(&latin)).unwrap();
        store
            .put_node(&Node::new(
                VName::new(
                    "app",
                    "",
                    "latin.go",
                    "go",
                    format!("import:{module}/client"),
                ),
                "import",
            ))
            .unwrap();
        drop(store);
        let details = repository_connection(&repos, "app", "sdk").unwrap();
        let symbols: Vec<_> = details["sites"]
            .as_array()
            .unwrap()
            .iter()
            .map(|site| site["source"]["symbol"].as_str().unwrap().to_owned())
            .collect();
        let client = format!("{module}/client");
        assert_eq!(
            symbols,
            [&client, "Dial", module, "New", &client, "Dial"],
            "{details}"
        );
        write_consumer("v1.2.0");
        assert!(relationships(&repos).0.is_empty());
        write_consumer("v1.1.0");
        SqliteStore::open(&provider_db)
            .unwrap()
            .set_meta("last_commit", "0000000")
            .unwrap();
        assert!(relationships(&repos).0.is_empty());
        SqliteStore::open(&provider_db)
            .unwrap()
            .set_meta("last_commit", &commit)
            .unwrap();
        git(
            &provider,
            &[
                "remote",
                "set-url",
                "origin",
                "https://github.com/unrelated/Rate-Limiter.git",
            ],
        );
        assert!(relationships(&repos).0.is_empty());
    }

    #[test]
    fn federation_graph_keeps_equal_symbols_in_distinct_checkouts() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, _) = fixture(
            &tmp.path().join("a"),
            "same-origin",
            "[package]\nname='a'",
            "same",
        );
        let (b, _) = fixture(
            &tmp.path().join("b"),
            "same-origin",
            "[package]\nname='b'",
            "same",
        );
        let repos = HashMap::from([("a".into(), a), ("b".into(), b)]);
        let raw = crate::tools::get_graph_json_global(
            &repos,
            None,
            &crate::tools::GraphJsonParams {
                query: "same",
                ..Default::default()
            },
        );
        let data: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let nodes = data["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 2, "{raw}");
        assert_ne!(nodes[0]["id"], nodes[1]["id"]);
        assert_eq!(nodes[0]["node_id"], nodes[1]["node_id"]);
        let context = linked_context(&repos, "same", 15, false, None).unwrap();
        assert!(
            context.contains("[a] fn:same") && context.contains("[b] fn:same"),
            "{context}"
        );
        assert!(context.contains("[2 nodes, ~12 tokens]"), "{context}");
    }
}
