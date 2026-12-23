//! Repository-qualified graph identities.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use travsr_core::NodeId;

/// Identity of one catalog entry, independent of its graph's corpus.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RepositoryId(String);

impl RepositoryId {
    /// Derive the identity of a local checkout from its canonical index locator.
    pub fn local(db: &Path) -> Self {
        let canonical = db
            .canonicalize()
            .or_else(|_| {
                let parent = db.parent().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing index parent")
                })?;
                Ok::<_, std::io::Error>(
                    parent
                        .canonicalize()?
                        .join(db.file_name().unwrap_or_default()),
                )
            })
            .unwrap_or_else(|_| db.to_path_buf());
        let locator =
            super::registry::strip_verbatim_prefix(&canonical.to_string_lossy()).into_owned();
        Self::from_catalog_key("local", &locator)
    }

    /// Derive an opaque identity from a catalog namespace and stable key.
    pub fn from_catalog_key(namespace: &str, key: &str) -> Self {
        let mut hash = Sha256::new();
        hash.update((namespace.len() as u64).to_le_bytes());
        hash.update(namespace.as_bytes());
        hash.update(key.as_bytes());
        let digest = hash.finalize();
        Self(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// Validate an identity from a persisted catalog record.
    pub fn parse(value: &str) -> Option<Self> {
        (value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Self(value.to_ascii_lowercase()))
    }

    /// Opaque identifier for transport and rendering.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Qualify a graph-local node or synthetic overview identifier.
    pub fn qualify(&self, id: &str) -> String {
        format!("{}:{id}", self.0)
    }
}

/// A symbol in a particular repository snapshot within a query scope.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct NodeRef {
    /// Repository owning the symbol.
    pub repository: RepositoryId,
    /// Core graph identity within that repository.
    pub node: NodeId,
}

/// Repository paths and identities authorized for a query.
pub trait CatalogView {
    /// Registered database locators, keyed by their query selector.
    fn paths(&self) -> &HashMap<String, PathBuf>;
    /// Stable identity of the selected repository.
    fn repository_id(&self, name: &str) -> Option<RepositoryId>;
}

impl CatalogView for HashMap<String, PathBuf> {
    fn paths(&self) -> &HashMap<String, PathBuf> {
        self
    }
    fn repository_id(&self, name: &str) -> Option<RepositoryId> {
        self.get(name).map(|db| RepositoryId::local(db))
    }
}

/// Owned repository catalog for local and hosted query scopes.
#[derive(Debug, Clone, Default)]
pub struct RepositoryCatalog {
    paths: HashMap<String, PathBuf>,
    identities: HashMap<String, RepositoryId>,
}

impl RepositoryCatalog {
    /// Build a catalog from authoritative records.
    pub fn from_entries(
        entries: impl IntoIterator<Item = (String, PathBuf, RepositoryId)>,
    ) -> Self {
        let mut catalog = Self::default();
        for (name, path, id) in entries {
            catalog.paths.insert(name.clone(), path);
            catalog.identities.insert(name, id);
        }
        catalog
    }

    /// Build a server-managed catalog whose identities do not depend on checkout location.
    pub fn managed(namespace: &str, paths: HashMap<String, PathBuf>) -> Self {
        Self::from_entries(paths.into_iter().map(|(name, path)| {
            let id = RepositoryId::from_catalog_key(namespace, &name);
            (name, path, id)
        }))
    }

    /// Preserve identities while narrowing the catalog to a set of permitted paths.
    pub fn restrict(&self, paths: HashMap<String, PathBuf>) -> Self {
        Self::from_entries(paths.into_iter().filter_map(|(name, path)| {
            self.identities
                .get(&name)
                .cloned()
                .map(|id| (name, path, id))
        }))
    }
}

impl CatalogView for RepositoryCatalog {
    fn paths(&self) -> &HashMap<String, PathBuf> {
        &self.paths
    }
    fn repository_id(&self, name: &str) -> Option<RepositoryId> {
        self.identities.get(name).cloned()
    }
}
