//! `travsr serve` — SSE/HTTP MCP server for cloud and team deployments.
//!
//! Scans `tenants_dir` for subdirectories. Each dirname is a tenant_id.
//! Looks for `.travsr/graph.db` inside each tenant directory.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use dashmap::DashMap;

use travsr_mcp::auth::fetch_signing_keys;
use travsr_mcp::sse::{AppState, TenantId};

/// Start the SSE MCP server on `0.0.0.0:<port>`.
///
/// Scans `tenants_dir` for tenant data. Each immediate subdirectory is treated
/// as a tenant; its `.travsr/graph.db` file (if present) is registered as the
/// single repo for that tenant.
pub async fn run(host: String, port: u16, tenants_dir: PathBuf) -> anyhow::Result<()> {
    // Build tenant_repos map by scanning tenants_dir.
    let tenant_repos: DashMap<TenantId, HashMap<String, PathBuf>> = DashMap::new();

    if tenants_dir.is_dir() {
        let read_dir = std::fs::read_dir(&tenants_dir).map_err(|e| {
            anyhow::anyhow!(
                "cannot read tenants directory {}: {e}",
                tenants_dir.display()
            )
        })?;
        let canonical_tenants = tenants_dir.canonicalize()?;

        for entry in read_dir.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let tenant_id = match path.file_name().and_then(|n| n.to_str()) {
                Some(name) => name.to_string(),
                None => continue,
            };

            // #410 L2: the token side enforces `[a-z0-9-]{1,64}` on tenant ids,
            // so a directory outside that charset registers a tenant no bearer
            // token can ever match. Left unchecked it fails as a silent 401
            // with nothing pointing at the directory name. Skipping it loudly
            // is the difference between a wrong answer and a diagnosable one.
            if !travsr_mcp::is_valid_tenant_id(&tenant_id) {
                tracing::warn!(
                    dir = %tenant_id,
                    "skipping tenant directory: name must be 1-64 chars of [a-z0-9-] to match \
                     the charset bearer tokens are validated against"
                );
                continue;
            }

            // A tenant directory that cannot be read now is skipped, as below.
            let (canonical_tenant, file_type) = match (path.canonicalize(), entry.file_type()) {
                (Ok(canonical), Ok(file_type)) => (canonical, file_type),
                (Err(error), _) | (_, Err(error)) => {
                    tracing::warn!(tenant = %tenant_id, %error, "skipping tenant directory");
                    continue;
                }
            };
            if canonical_tenant.parent() != Some(canonical_tenants.as_path())
                || file_type.is_symlink()
            {
                tracing::warn!(tenant = %tenant_id, "tenant directory escapes catalog");
                continue;
            }
            // One tenant's bad catalog skips that tenant, as above, not the server.
            let repos = match tenant_catalog(&path, &tenant_id) {
                Ok(repos) => repos,
                Err(error) => {
                    tracing::warn!(tenant = %tenant_id, %error, "skipping tenant directory");
                    continue;
                }
            };
            if !repos.is_empty() {
                tracing::info!(
                    tenant = %tenant_id,
                    repositories = repos.len(),
                    "registered tenant"
                );
                tenant_repos.insert(tenant_id, repos);
            }
        }
    } else {
        tracing::warn!(
            path = %tenants_dir.display(),
            "tenants_dir does not exist or is not a directory, starting with zero tenants"
        );
    }

    // Fetch signing keys.
    let signing_keys = fetch_signing_keys()?;

    // Build shared state.
    let state = Arc::new(AppState::new(tenant_repos, signing_keys));

    // Build router.
    let router = travsr_mcp::sse_router(state);

    // Bind listener.
    //
    // #410 L1: defaults to loopback. This server speaks plaintext HTTP and
    // authenticates with bearer tokens, so binding every interface put those
    // tokens on the LAN in cleartext for anyone running it without a TLS
    // terminator in front. Production deployments that do have one (nginx on
    // the OCI instance) pass `--host 0.0.0.0` explicitly, which is the point:
    // exposure becomes a decision rather than the default.
    let addr = format!("{host}:{port}");
    if !is_loopback(&host) {
        tracing::warn!(
            %host,
            "binding a non-loopback address with plaintext HTTP, bearer tokens will \
             cross the network in cleartext unless a TLS terminator sits in front"
        );
    }
    // M8: append a --port hint when the port is already in use so the user
    // knows exactly what to do rather than seeing a raw EADDRINUSE error.
    let listener = tokio::net::TcpListener::bind(&addr).await.map_err(|e| {
        if e.kind() == std::io::ErrorKind::AddrInUse {
            anyhow::anyhow!("cannot bind to {addr}: {e}; try --port <other>")
        } else {
            anyhow::anyhow!("cannot bind to {addr}: {e}")
        }
    })?;

    tracing::info!(port, "SSE MCP server listening");

    axum::serve(listener, router).await?;

    Ok(())
}

/// The graph.db to serve for tenant directory `dir`, if it can be served.
///
/// The tenant directory must be a git checkout. Tools that read source
/// (`find_pattern`, `get_snippets`, `get_context` with snippets) read under
/// `SqliteStore::resolve_repo_root`, which falls back to the `repo_root` stored
/// in the database when the directory beside it is not a repository. A database
/// would then decide which directory the server reads (#1140 review).
fn tenant_db(dir: &std::path::Path) -> Option<PathBuf> {
    let db_path = dir.join(".travsr/graph.db");
    let root = dir.canonicalize().ok()?;
    let db = db_path.canonicalize().ok()?;
    if db != root.join(".travsr/graph.db") || !db.is_file() || !dir.join(".git").exists() {
        return None;
    }
    Some(db_path)
}

fn tenant_catalog(
    root: &std::path::Path,
    tenant: &str,
) -> anyhow::Result<HashMap<String, PathBuf>> {
    let mut repos = HashMap::new();
    if let Some(db) = tenant_db(root) {
        repos.insert(tenant.to_owned(), db);
    }
    let directory = root.join("repositories");
    if !directory.exists() {
        return Ok(repos);
    }
    anyhow::ensure!(
        directory.canonicalize()? == root.canonicalize()?.join("repositories"),
        "tenant repository catalog escapes root"
    );
    for entry in std::fs::read_dir(&directory)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Some(db) = tenant_db(&entry.path()) {
            anyhow::ensure!(
                repos.insert(name.clone(), db).is_none(),
                "duplicate tenant repository {name}"
            );
        }
    }
    Ok(repos)
}

/// Whether `host` addresses only this machine.
///
/// #410 L1: drives the plaintext-exposure warning. Parsed rather than compared
/// as a string, so `127.0.0.53` and `::1` are recognised and a bare `0.0.0.0`
/// or a public address is not. An unparseable host (a DNS name) is treated as
/// non-loopback: it may well resolve off-box, and warning on a name that
/// happens to be `localhost` is much cheaper than staying silent on one that
/// is not.
fn is_loopback(host: &str) -> bool {
    let trimmed = host.trim_start_matches('[').trim_end_matches(']');
    match trimmed.parse::<std::net::IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => trimmed.eq_ignore_ascii_case("localhost"),
    }
}

#[cfg(test)]
mod tests {
    use super::{is_loopback, tenant_db};

    #[test]
    fn a_tenant_is_served_only_from_a_git_checkout() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".travsr")).unwrap();
        std::fs::write(dir.path().join(".travsr/graph.db"), "").unwrap();
        assert_eq!(tenant_db(dir.path()), None);
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        assert_eq!(
            tenant_db(dir.path()),
            Some(dir.path().join(".travsr/graph.db"))
        );
    }

    #[test]
    fn tenant_catalog_groups_managed_checkouts_and_rejects_external_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let tenant = tmp.path().join("tenant");
        let outside = tmp.path().join("outside");
        for root in [
            tenant.join("repositories/app"),
            tenant.join("repositories/sdk"),
            outside.clone(),
        ] {
            std::fs::create_dir_all(root.join(".travsr")).unwrap();
            std::fs::create_dir(root.join(".git")).unwrap();
            std::fs::write(root.join(".travsr/graph.db"), "").unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside, tenant.join("repositories/foreign")).unwrap();
        let repos = super::tenant_catalog(&tenant, "tenant").unwrap();
        assert_eq!(repos.len(), 2);
        assert!(repos.contains_key("app") && repos.contains_key("sdk"));
    }

    #[test]
    fn loopback_addresses_are_recognised() {
        assert!(is_loopback("127.0.0.1"));
        assert!(
            is_loopback("127.0.0.53"),
            "the whole 127/8 block is loopback"
        );
        assert!(is_loopback("::1"));
        assert!(is_loopback("[::1]"));
        assert!(is_loopback("localhost"));
        assert!(is_loopback("LocalHost"));
    }

    #[test]
    fn exposed_addresses_warn() {
        // The #410 L1 case: the old hardcoded default.
        assert!(!is_loopback("0.0.0.0"));
        assert!(!is_loopback("::"));
        assert!(!is_loopback("10.0.0.5"));
        assert!(!is_loopback("203.0.113.7"));
    }

    #[test]
    fn an_unresolvable_host_is_treated_as_exposed() {
        // Fail towards warning: a name we cannot resolve here may resolve
        // off-box, and a spurious warning costs less than a missed one.
        assert!(!is_loopback("mcp.internal"));
        assert!(!is_loopback(""));
    }
}
