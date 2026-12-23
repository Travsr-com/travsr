use std::path::Path;
use std::process::Command;

fn cli(home: &Path, cwd: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_travsr"));
    command
        .current_dir(cwd)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("CI", "1")
        .env("TRAVSR_SKIP_DOWNLOAD", "1")
        .env_remove("TRAVSR_DISABLE_REGISTRY");
    command
}

fn run(home: &Path, cwd: &Path, args: &[&str]) -> String {
    let result = cli(home, cwd).args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}

fn repo(root: &Path, package: &str, dependency: &str) {
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(
        root.join("index.js"),
        "export function same() { return 1; }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("package.json"),
        format!(r#"{{"name":"{package}","version":"1.0.0","dependencies":{{{dependency}}}}}"#),
    )
    .unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "."][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "fixture",
        ][..],
    ] {
        assert!(Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .unwrap()
            .success());
    }
}

#[test]
fn workspace_connects_arbitrary_local_repositories_and_preserves_graph_identity() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let home = root.join("home");
    std::fs::create_dir(&home).unwrap();
    let app = root.join("apps/app");
    let sdk = root.join("libraries/sdk");
    let other = root.join("other");
    let workspace = root.join("collection");
    repo(&app, "app", r#""sdk":"file:../../libraries/sdk""#);
    repo(&sdk, "sdk", "");
    repo(&other, "other", "");
    run(
        &home,
        root,
        &["workspace", "create", workspace.to_str().unwrap()],
    );
    for member in [&app, &sdk, &other] {
        run(&home, member, &["init", "--no-connect"]);
    }
    for member in [&app, &sdk] {
        run(
            &home,
            &workspace,
            &["workspace", "add", member.to_str().unwrap()],
        );
    }
    let system: serde_json::Value = serde_json::from_str(&run(
        &home,
        &workspace,
        &["graph", "--workspace", ".", "--format", "json"],
    ))
    .unwrap();
    assert_eq!(system["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(system["edges"].as_array().unwrap().len(), 1);
    assert_eq!(system["edges"][0]["evidence"]["package"], "sdk");
    let graph: serde_json::Value = serde_json::from_str(&run(
        &home,
        &workspace,
        &["graph", "same", "--workspace", ".", "--format", "json"],
    ))
    .unwrap();
    let definitions: Vec<_> = graph["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|node| node["label"] == "same")
        .collect();
    assert_eq!(definitions.len(), 2);
    assert_ne!(definitions[0]["id"], definitions[1]["id"]);
    let sdk_id = system["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["label"] == "sdk")
        .unwrap()["repository_id"]
        .clone();
    let moved = root.join("relocated-sdk");
    std::fs::rename(&sdk, &moved).unwrap();
    run(&home, &moved, &["init", "--no-connect"]);
    let relocated: serde_json::Value = serde_json::from_str(&run(
        &home,
        &workspace,
        &["graph", "--workspace", ".", "--format", "json"],
    ))
    .unwrap();
    assert_eq!(relocated["nodes"].as_array().unwrap().len(), 2);
    assert!(relocated["edges"].as_array().unwrap().is_empty());
    assert!(relocated["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|node| { node["label"] == "relocated-sdk" && node["repository_id"] == sdk_id }));
    run(
        &home,
        &workspace,
        &["workspace", "remove", moved.to_str().unwrap()],
    );
    let list = run(&home, &workspace, &["workspace", "list"]);
    let native = |path: &str| path.replace('/', std::path::MAIN_SEPARATOR_STR);
    assert!(list.contains(&native("apps/app")));
    assert!(!list.contains(&native("libraries/sdk")));
    assert!(!list.contains("relocated-sdk"));
    let graph: serde_json::Value = serde_json::from_str(&run(
        &home,
        &workspace,
        &["graph", "--global", "--format", "json"],
    ))
    .unwrap();
    assert_eq!(graph["nodes"].as_array().unwrap().len(), 3);
}
