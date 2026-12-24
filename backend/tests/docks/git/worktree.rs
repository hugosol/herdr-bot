//! 关联工作树 Dock：通过 HTTP 修改登记，再用 Git 和磁盘上的文件核对结果。

use super::{body, common, config_with_registry, git, git_stdout, init_repository, overview_entry};
use common::{AgentCredentials, TempDir, TestServer, get_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const DOCKS: &str = "/api/docks";
const WORKTREE: &str = "/api/docks/worktree";

fn repository(dir: &TempDir) -> PathBuf {
    let main = dir.path().join("main checkout");
    init_repository(&main);
    fs::create_dir(main.join("src")).unwrap();
    fs::write(main.join("src/tracked.txt"), "committed").unwrap();
    fs::write(main.join(".gitignore"), "/build/\n").unwrap();
    git(&main, &["add", ".gitignore", "src/tracked.txt"]);
    git(&main, &["commit", "--quiet", "-m", "initial"]);
    main
}

async fn start(dir: &TempDir, parent: Option<&Path>) -> TestServer {
    let mut config = config_with_registry(&dir.path().join("docks.json"));
    config.docks.create_parent_directory = parent.map(Path::to_path_buf);
    TestServer::start(&config).await
}

async fn get(server: &TestServer, path: &str) -> Value {
    let response = get_over_tcp(server.addr(), path).await;
    assert_eq!(response.status, 200, "{}", response.body);
    body(&response)
}

async fn change(server: &TestServer, method: &str, path: &str, request: Value) -> Value {
    let response = request_json_over_tcp(server.addr(), method, path, Some(&request.to_string())).await;
    assert!((200..300).contains(&response.status), "{method} {path} {request}: {}", response.body);
    let result = body(&response);
    assert!(result["creation"]["available"].is_boolean(), "{result}");
    assert_eq!(get(server, DOCKS).await, result);
    result
}

async fn reject_worktree(server: &TestServer, method: &str, request: Value) {
    let before = get(server, DOCKS).await;
    let response = request_json_over_tcp(server.addr(), method, WORKTREE, Some(&request.to_string())).await;
    assert!(!(200..300).contains(&response.status), "{method} {request}: {}", response.body);
    let error = body(&response);
    for field in ["code", "message"] {
        assert!(error[field].as_str().is_some_and(|s| !s.is_empty()), "{error}");
    }
    assert_eq!(get(server, DOCKS).await, before, "{method} {request}");
}

fn assert_bindings(list: &Value, expected: &[(&str, &Path)]) {
    let entries = list["docks"].as_array().unwrap();
    assert_eq!(entries.len(), expected.len(), "{list}");
    for (entry, &(id, path)) in entries.iter().zip(expected) {
        assert_eq!(entry["id"], id);
        assert_eq!(fs::canonicalize(entry["path"].as_str().unwrap()).unwrap(), fs::canonicalize(path).unwrap());
    }
}

#[tokio::test]
async fn creates_from_each_sources_head_and_inserts_newest_first_after_that_dock() {
    let dir = TempDir::new("dock worktree creation");
    let main = repository(&dir);
    let parent = dir.path().join("configured parent");
    fs::create_dir(&parent).unwrap();
    let server = start(&dir, Some(&parent)).await;
    let source = "team\\project/\\";
    change(&server, "POST", DOCKS, json!({"id":source, "path":main})).await;
    change(&server, "POST", DOCKS, json!({"id":"last", "path":parent})).await;
    let head = git_stdout(&main, &["rev-parse", "HEAD"]);
    fs::write(main.join("src/tracked.txt"), "staged").unwrap();
    git(&main, &["add", "src/tracked.txt"]);
    fs::write(main.join("src/tracked.txt"), "unstaged").unwrap();
    fs::write(main.join("local.txt"), "untracked").unwrap();
    let original_status = git_stdout(&main, &["status", "--porcelain"]);

    let first_id = "team\\project-feature-one-two";
    let first = parent.join("project-feature-one-two");
    let result = change(&server, "POST", WORKTREE, json!({"id":source, "branch":"feature/one/two"})).await;
    assert_bindings(&result, &[(source, &main), (first_id, &first), ("last", &parent)]);
    assert_eq!(result["creation"]["parentDirectory"], json!(parent));
    assert_eq!(git_stdout(&first, &["branch", "--show-current"]).trim(), "feature/one/two");
    assert_eq!(git_stdout(&first, &["rev-parse", "HEAD"]), head);
    assert_eq!(fs::read_to_string(first.join("src/tracked.txt")).unwrap(), "committed");
    assert!(!first.join("local.txt").exists());
    assert!(git_stdout(&first, &["status", "--porcelain"]).is_empty());

    let second_id = "team\\project-second";
    let second = parent.join("project-second");
    let result = change(&server, "POST", WORKTREE, json!({"id":source, "branch":"second"})).await;
    assert_bindings(&result, &[(source, &main), (second_id, &second), (first_id, &first), ("last", &parent)]);
    let order = json!({"ids":[first_id, "last", second_id, source]});
    let reordered = change(&server, "PUT", "/api/docks/order", order).await;
    assert_bindings(&reordered, &[(first_id, &first), ("last", &parent), (second_id, &second), (source, &main)]);
    git(&first, &["commit", "--quiet", "--allow-empty", "-m", "only on linked branch"]);
    let linked_head = git_stdout(&first, &["rev-parse", "HEAD"]);
    assert_ne!(linked_head, head);
    let third = parent.join("project-feature-one-two-next");
    let result = change(&server, "POST", WORKTREE, json!({"id":first_id, "branch":"next"})).await;
    assert_bindings(&result, &[
        (first_id, &first), ("team\\project-feature-one-two-next", &third),
        ("last", &parent), (second_id, &second), (source, &main),
    ]);
    assert_eq!(git_stdout(&third, &["rev-parse", "HEAD"]), linked_head);
    assert_eq!(git_stdout(&main, &["rev-parse", "refs/heads/next"]), linked_head);
    assert_eq!(git_stdout(&main, &["status", "--porcelain"]), original_status);
    assert_eq!(git_stdout(&main, &["branch", "--show-current"]).trim(), "main");

    let overview = get(&server, "/api/docks/overview").await;
    assert_ne!(overview_entry(&overview, &main)["linkedWorktree"], true);
    for linked in [&first, &second, &third] {
        assert_eq!(overview_entry(&overview, linked)["linkedWorktree"], true);
    }
}

#[tokio::test]
async fn rejects_conflicts_invalid_branches_and_nonroots_without_leaving_branches_or_directories() {
    let dir = TempDir::new("dock worktree conflicts");
    let main = repository(&dir);
    let parent = dir.path().join("parent");
    let occupied = parent.join("project-occupied");
    fs::create_dir_all(&occupied).unwrap();
    let server = start(&dir, Some(&parent)).await;
    let nested = main.join("src");
    for (id, path) in [("team/project", &main), ("nested", &nested), ("team/project-id-taken", &parent)] {
        change(&server, "POST", DOCKS, json!({"id":id, "path":path})).await;
    }
    git(&main, &["branch", "existing"]);
    let refs = git_stdout(&main, &["show-ref", "--heads"]);
    let worktrees = git_stdout(&main, &["worktree", "list", "--porcelain"]);
    for branch in ["existing", "occupied", "id/taken", "", "-option", "a..b", "a//b", "bad branch", "HEAD"] {
        reject_worktree(&server, "POST", json!({"id":"team/project", "branch":branch})).await;
    }
    reject_worktree(&server, "POST", json!({"id":"nested", "branch":"inside"})).await;
    reject_worktree(&server, "POST", json!({"id":"team/project", "branch":"override", "path":dir.path()})).await;
    reject_worktree(&server, "POST", json!({"id":"team/project", "branch":"other", "base":"existing"})).await;
    assert_eq!(git_stdout(&main, &["show-ref", "--heads"]), refs);
    assert_eq!(git_stdout(&main, &["worktree", "list", "--porcelain"]), worktrees);
    assert!(fs::read_dir(&occupied).unwrap().next().is_none());
    assert_eq!(fs::read_dir(&parent).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>(), [occupied]);
}

#[tokio::test]
async fn worktree_creation_requires_an_existing_configured_parent() {
    let dir = TempDir::new("dock worktree parent");
    let main = repository(&dir);
    let missing = dir.path().join("missing");
    let refs = git_stdout(&main, &["show-ref", "--heads"]);
    let server = start(&dir, None).await;
    change(&server, "POST", DOCKS, json!({"id":"project", "path":main})).await;
    reject_worktree(&server, "POST", json!({"id":"project", "branch":"new"})).await;
    drop(server);
    let configured = start(&dir, Some(&missing)).await;
    reject_worktree(&configured, "POST", json!({"id":"project", "branch":"new"})).await;
    assert!(!missing.exists());
    assert!(!dir.path().join("project-new").exists());
    assert_eq!(git_stdout(&main, &["show-ref", "--heads"]), refs);
}

#[cfg(windows)]
#[tokio::test]
async fn failed_registration_preserves_the_new_worktree_and_reports_its_path() {
    let dir = TempDir::new("dock worktree partial creation");
    let main = repository(&dir);
    let server = start(&dir, Some(dir.path())).await;
    let original = change(&server, "POST", DOCKS, json!({"id":"team/project", "path":main})).await;
    let registry = dir.path().join("docks.json");
    let original_permissions = fs::metadata(&registry).unwrap().permissions();
    let mut readonly = original_permissions.clone();
    readonly.set_readonly(true);
    fs::set_permissions(&registry, readonly).unwrap();
    let request = json!({"id":"team/project", "branch":"fix"}).to_string();
    let response = request_json_over_tcp(server.addr(), "POST", WORKTREE, Some(&request)).await;
    fs::set_permissions(&registry, original_permissions).unwrap();
    let linked = dir.path().join("project-fix");
    assert_eq!(response.status, 500, "{}", response.body);
    let error = body(&response);
    assert_eq!(error["code"], "dock-registration-failed");
    assert!(error["message"].as_str().unwrap().contains(linked.to_str().unwrap()), "{error}");
    assert_eq!(git_stdout(&linked, &["branch", "--show-current"]).trim(), "fix");
    assert_eq!(get(&server, DOCKS).await, original);
}

#[tokio::test]
async fn unregister_keeps_the_checkout_and_removal_requires_the_confirmed_linked_root() {
    let dir = TempDir::new("dock worktree confirmation");
    let main = repository(&dir);
    let old = dir.path().join("old");
    let new = dir.path().join("new");
    git(&main, &["worktree", "add", "-b", "old", old.to_str().unwrap()]);
    git(&main, &["worktree", "add", "-b", "new", new.to_str().unwrap()]);
    let original = git_stdout(&main, &["worktree", "list", "--porcelain"]);
    let server = start(&dir, None).await;
    let main_dock = json!({"id":"main", "path":main});
    change(&server, "POST", DOCKS, main_dock.clone()).await;
    reject_worktree(&server, "DELETE", main_dock).await;
    let old_dock = json!({"id":"review", "path":old});
    change(&server, "POST", DOCKS, old_dock.clone()).await;
    let list = change(&server, "DELETE", DOCKS, json!({"id":"review"})).await;
    assert_bindings(&list, &[("main", &main)]);
    assert_eq!(fs::read_to_string(old.join("src/tracked.txt")).unwrap(), "committed");
    assert_eq!(git_stdout(&main, &["worktree", "list", "--porcelain"]), original);

    change(&server, "POST", DOCKS, old_dock.clone()).await;
    change(&server, "PUT", DOCKS, json!({"id":"review", "path":new})).await;
    reject_worktree(&server, "DELETE", old_dock).await;
    reject_worktree(&server, "DELETE", json!({"id":"review"})).await;
    assert_eq!(git_stdout(&main, &["worktree", "list", "--porcelain"]), original);
    for path in [&old, &new] {
        assert_eq!(fs::read_to_string(path.join("src/tracked.txt")).unwrap(), "committed");
    }
}

#[tokio::test]
async fn removal_protects_changes_locks_nested_docks_and_sessions_then_keeps_the_branch() {
    let dir = TempDir::new("dock worktree removal");
    let main = repository(&dir);
    let linked = dir.path().join("external");
    git(&main, &["worktree", "add", "-b", "review", linked.to_str().unwrap()]);
    git(&linked, &["commit", "--quiet", "--allow-empty", "-m", "unmerged review"]);
    let head = git_stdout(&linked, &["rev-parse", "HEAD"]);
    let server = start(&dir, None).await;
    change(&server, "POST", DOCKS, json!({"id":"main", "path":main})).await;
    let dock = json!({"id":"external", "path":linked});
    change(&server, "POST", DOCKS, dock.clone()).await;
    let overview = get(&server, "/api/docks/overview").await;
    assert_eq!(overview_entry(&overview, &linked)["linkedWorktree"], true);

    let tracked = linked.join("src/tracked.txt");
    fs::write(&tracked, "modified").unwrap();
    reject_worktree(&server, "DELETE", dock.clone()).await;
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "modified");
    git(&linked, &["restore", "src/tracked.txt"]);
    git(&linked, &["config", "status.showUntrackedFiles", "no"]);
    let untracked = linked.join("notes.txt");
    fs::write(&untracked, "private").unwrap();
    reject_worktree(&server, "DELETE", dock.clone()).await;
    assert_eq!(fs::read_to_string(&untracked).unwrap(), "private");
    fs::remove_file(&untracked).unwrap();

    git(&main, &["worktree", "lock", linked.to_str().unwrap()]);
    reject_worktree(&server, "DELETE", dock.clone()).await;
    git(&main, &["worktree", "unlock", linked.to_str().unwrap()]);
    let nested = json!({"id":"nested", "path":linked.join("src")});
    change(&server, "POST", DOCKS, nested.clone()).await;
    reject_worktree(&server, "DELETE", nested).await;
    reject_worktree(&server, "DELETE", dock.clone()).await;
    assert_eq!(fs::read_to_string(&tracked).unwrap(), "committed");
    change(&server, "DELETE", DOCKS, json!({"id":"nested"})).await;

    let agent = AgentCredentials::register(server.addr(), "review-session", json!({
        "cwd":linked.join("src"), "harness":"omp"
    })).await;
    reject_worktree(&server, "DELETE", dock.clone()).await;
    assert_eq!(git_stdout(&linked, &["rev-parse", "HEAD"]), head);
    assert_eq!(agent.event(server.addr(), "unregister", None).await.status, 200);

    fs::create_dir(linked.join("build")).unwrap();
    fs::write(linked.join("build/ignored.txt"), "generated").unwrap();
    let result = change(&server, "DELETE", WORKTREE, dock).await;
    assert_bindings(&result, &[("main", &main)]);
    assert!(!linked.exists());
    assert_eq!(git_stdout(&main, &["rev-parse", "refs/heads/review"]), head);
    let remaining = git_stdout(&main, &["worktree", "list", "--porcelain"]);
    assert_eq!(remaining.lines().filter(|line| line.starts_with("worktree ")).count(), 1);
    assert_eq!(fs::read_to_string(main.join("src/tracked.txt")).unwrap(), "committed");
}
