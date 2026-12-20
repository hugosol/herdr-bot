use super::{assert_rejected, assert_storage_issue, config_with_tasks, ok_body};
use crate::common::{self, TempDir, TestServer, get_over_tcp, post_json_over_tcp, request_json_over_tcp};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

fn package(config: &herdr_bot::Config, id: &str) -> PathBuf {
    common::write_suite(&config.suites.directory, id, json!({"name":id, "harness":"omp"})).join("tasks.json")
}

fn task(id: &str, name: &str) -> Value {
    json!({
        "id":id, "name":name, "group":"Operations", "chatName":"{task.name}",
        "agent":"omp", "taskType":"normal", "model":"default", "thinking":"default",
        "skill":null, "prompt":""
    })
}

fn write_tasks(path: &Path, tasks: &[Value]) {
    fs::write(path, json!({"tasks":tasks}).to_string()).unwrap();
}

fn stored(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn assert_clean(list: &Value) {
    assert!(list.get("issues").is_none_or(|issues| issues == &json!([])), "{list}");
}

#[tokio::test]
async fn writes_follow_the_source_file_not_the_selected_suite() {
    let dir = TempDir::new("task source routing");
    let root = dir.path().join("custom-root.json");
    let config = config_with_tasks(&root);
    let zulu = package(&config, "zulu-omp");
    let alpha = package(&config, "alpha-omp");
    let optional = package(&config, "empty-omp");
    let orphan = config.suites.directory.join("no-definition");
    fs::create_dir_all(&orphan).unwrap();
    write_tasks(&orphan.join("tasks.json"), &[task("root", "Not a package")]);
    write_tasks(&package(&config, "invalid.id"), &[task("root", "Invalid Suite ID")]);
    let first = task("root", "Root");
    let mut target = task("second", "Second");
    target["cardStyle"] = json!({"front":"future-pack/Aurora", "back":"starfield"});
    let sibling = task("first", "First");
    let last = task("last", "Last");
    write_tasks(&root, std::slice::from_ref(&first));
    write_tasks(&alpha, &[target.clone(), sibling.clone()]);
    write_tasks(&zulu, std::slice::from_ref(&last));
    let alpha_before = fs::read(&alpha).unwrap();
    let zulu_before = fs::read(&zulu).unwrap();
    let server = TestServer::start(&config).await;
    let addr = server.addr();
    let list = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_clean(&list);
    assert_eq!(list["tasks"], json!([first, target, sibling, last]));

    let input = json!({"name":"New", "agent":"omp", "chatName":"{task.name}", "suite":"alpha-omp"});
    let created = ok_body(&post_json_over_tcp(addr, "/api/tasks", &input.to_string()).await);
    let new_task = &created["tasks"][1];
    assert_eq!(new_task["name"], "New");
    assert_eq!(new_task["suite"], "alpha-omp");
    let id = new_task["id"].as_str().unwrap();
    assert!(!id.is_empty() && !["root", "second", "first", "last"].contains(&id));
    assert_eq!(created["tasks"], json!([first, new_task, target, sibling, last]));
    assert_eq!(stored(&root), json!({"tasks":[first, new_task]}));
    assert_eq!(fs::read(&alpha).unwrap(), alpha_before);
    assert_eq!(fs::read(&zulu).unwrap(), zulu_before);
    let root_after_create = fs::read(&root).unwrap();

    let path = "/api/tasks/second";
    let edit = json!({"name":"Edited", "agent":"omp", "chatName":"{task.name}", "suite":"zulu-omp"});
    let updated = ok_body(&request_json_over_tcp(addr, "PUT", path, Some(&edit.to_string())).await);
    target["name"] = json!("Edited");
    target["suite"] = json!("zulu-omp");
    assert_eq!(updated["tasks"], json!([first, new_task, target, sibling, last]));
    assert_eq!(stored(&alpha), json!({"tasks":[target, sibling]}));
    assert_eq!(ok_body(&get_over_tcp(addr, path).await)["task"], target);

    let grouped = ok_body(
        &request_json_over_tcp(addr, "PATCH", "/api/tasks/second/group", Some(r#"{"group":"Moved"}"#)).await,
    );
    target["group"] = json!("Moved");
    assert_eq!(grouped["tasks"], json!([first, new_task, target, sibling, last]));
    assert_eq!(stored(&alpha), json!({"tasks":[target, sibling]}));

    let deleted = ok_body(&request_json_over_tcp(addr, "DELETE", path, None).await);
    assert_eq!(deleted["tasks"], json!([first, new_task, sibling, last]));
    assert_eq!(stored(&alpha), json!({"tasks":[sibling]}));
    assert_eq!(fs::read(&root).unwrap(), root_after_create);
    assert_eq!(fs::read(&zulu).unwrap(), zulu_before);
    assert!(!optional.exists());
    assert_eq!(ok_body(&get_over_tcp(addr, "/api/tasks").await)["tasks"], deleted["tasks"]);
    assert_rejected(&get_over_tcp(addr, path).await, 404, "task-not-found");
}

#[tokio::test]
async fn every_duplicate_is_reported_and_blocked_but_siblings_remain_usable() {
    let dir = TempDir::new("task ID conflicts");
    let root = dir.path().join("tasks.json");
    let config = config_with_tasks(&root);
    let alpha = package(&config, "alpha-omp");
    let zulu = package(&config, "zulu-omp");
    let root_shared = task("shared", "Root copy");
    let mut alpha_tasks = [
        task("local", "First copy"),
        task("safe", "Usable sibling"),
        task("shared", "Alpha copy"),
        task("local", "Second copy"),
    ];
    let other = task("other", "Other sibling");
    write_tasks(&root, std::slice::from_ref(&root_shared));
    write_tasks(&alpha, &alpha_tasks);
    write_tasks(&zulu, &[other.clone(), task("shared", "Zulu copy")]);
    let before = [&root, &alpha, &zulu].map(|file| fs::read(file).unwrap());
    let server = TestServer::start(&config).await;
    let addr = server.addr();
    let zone = json!({"id":"zone", "path":dir.path()});
    ok_body(&post_json_over_tcp(addr, "/api/zones", &zone.to_string()).await);
    let list = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_eq!(list["tasks"], json!([alpha_tasks[1], other]));
    let issues = list["issues"].as_array().unwrap();
    assert_eq!(issues.len(), 2, "{issues:?}");
    let local = [(&alpha, "First copy", 0), (&alpha, "Second copy", 3)];
    let shared = [(&root, "Root copy", 0), (&alpha, "Alpha copy", 2), (&zulu, "Zulu copy", 1)];
    for (id, expected) in [("local", local.as_slice()), ("shared", shared.as_slice())] {
        let issue = issues.iter().find(|issue| issue["id"] == id).unwrap();
        assert_eq!(issue["code"], "task-id-conflict");
        let sources = issue["sources"].as_array().unwrap();
        assert_eq!(sources.len(), expected.len());
        for &(path, name, index) in expected {
            assert!(
                sources.iter().any(|source| {
                    Path::new(source["path"].as_str().unwrap()) == path
                        && source["name"] == name
                        && source["index"] == index
                }),
                "{issue}"
            );
        }
        let route = format!("/api/tasks/{id}");
        let group = format!("{route}/group");
        let preview = json!({"zone":"zone", "taskId":id}).to_string();
        let launch = json!({"zone":"zone", "taskId":id, "chatNo":"a12345"}).to_string();
        let edit = r#"{"name":"Changed","chatName":"{task.name}","agent":"omp"}"#;
        for (method, path, payload) in [
            ("GET", route.as_str(), None),
            ("PUT", &route, Some(edit)),
            ("PATCH", &group, Some(r#"{"group":"Changed"}"#)),
            ("DELETE", &route, None),
            ("POST", "/api/chats/preview", Some(preview.as_str())),
            ("POST", "/api/chats", Some(launch.as_str())),
        ] {
            let response = request_json_over_tcp(addr, method, path, payload).await;
            let error = assert_rejected(&response, 409, "task-id-conflict");
            let message = error["message"].as_str().unwrap();
            for &(_, name, _) in expected {
                assert!(message.contains(name), "{method} {path}: {message}");
            }
        }
    }
    assert_eq!([&root, &alpha, &zulu].map(|file| fs::read(file).unwrap()), before);

    let changed = ok_body(
        &request_json_over_tcp(addr, "PATCH", "/api/tasks/safe/group", Some(r#"{"group":"Edited"}"#)).await,
    );
    alpha_tasks[1]["group"] = json!("Edited");
    assert_eq!(changed["tasks"], json!([alpha_tasks[1], other]));
    assert_eq!(stored(&alpha), json!({"tasks":alpha_tasks}));
    assert_eq!(fs::read(&root).unwrap(), before[0]);
    assert_eq!(fs::read(&zulu).unwrap(), before[2]);

    write_tasks(&alpha, &alpha_tasks[..2]);
    write_tasks(&zulu, std::slice::from_ref(&other));
    let repaired = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_clean(&repaired);
    assert_eq!(repaired["tasks"], json!([root_shared, alpha_tasks[0], alpha_tasks[1], other]));
    for (id, name) in [("local", "First copy"), ("shared", "Root copy")] {
        let preview = json!({"zone":"zone", "taskId":id});
        let result = ok_body(&post_json_over_tcp(addr, "/api/chats/preview", &preview.to_string()).await);
        assert_eq!(result["taskName"], name);
    }
}

#[tokio::test]
async fn a_corrupt_file_is_excluded_as_a_unit_and_reloaded_after_repair() {
    let dir = TempDir::new("task source corruption");
    let root = dir.path().join("tasks.json");
    let config = config_with_tasks(&root);
    let package = package(&config, "tools-omp");
    let first = task("root", "Healthy root");
    let mut bundled = task("bundled", "Bundled");
    write_tasks(&root, std::slice::from_ref(&first));
    write_tasks(&package, &[task("root", "Would conflict"), bundled.clone(), task("", "Invalid")]);
    let corrupt = fs::read(&package).unwrap();
    let server = TestServer::start(&config).await;
    let addr = server.addr();
    let list = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_storage_issue(&list, &package, "tasks-corrupt");
    assert_eq!(list["tasks"], json!([first]));
    assert_eq!(ok_body(&get_over_tcp(addr, "/api/tasks/root").await)["task"], first);
    assert_rejected(&get_over_tcp(addr, "/api/tasks/bundled").await, 500, "tasks-corrupt");
    let input = r#"{"name":"Created","chatName":"{task.name}","agent":"omp"}"#;
    let created = ok_body(&post_json_over_tcp(addr, "/api/tasks", input).await);
    let new_task = &created["tasks"][1];
    assert_eq!(new_task["name"], "Created");
    assert_eq!(stored(&root), json!({"tasks":[first, new_task]}));
    assert_eq!(fs::read(&package).unwrap(), corrupt);

    let good_root = fs::read(&root).unwrap();
    write_tasks(&package, std::slice::from_ref(&bundled));
    fs::write(&root, b"{broken").unwrap();
    let list = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_storage_issue(&list, &root, "tasks-corrupt");
    assert_eq!(list["tasks"], json!([bundled]));
    let changed = ok_body(
        &request_json_over_tcp(addr, "PATCH", "/api/tasks/bundled/group", Some(r#"{"group":"Recovered"}"#)).await,
    );
    bundled["group"] = json!("Recovered");
    assert_eq!(changed["tasks"], json!([bundled]));
    assert_eq!(stored(&package), json!({"tasks":[bundled]}));
    assert_rejected(&post_json_over_tcp(addr, "/api/tasks", input).await, 500, "tasks-corrupt");
    assert_eq!(fs::read(&root).unwrap(), b"{broken");

    fs::write(&root, good_root).unwrap();
    let repaired = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_clean(&repaired);
    assert_eq!(repaired["tasks"], json!([first, new_task, bundled]));
}

#[tokio::test]
async fn an_unreadable_root_cannot_turn_an_unknown_id_into_a_definite_absence() {
    let dir = TempDir::new("unreadable task source");
    let root = dir.path().join("tasks.json");
    fs::create_dir(&root).unwrap();
    let config = config_with_tasks(&root);
    let bundled = task("bundled", "Still available");
    write_tasks(&package(&config, "tools-omp"), std::slice::from_ref(&bundled));
    let server = TestServer::start(&config).await;
    let addr = server.addr();
    let list = ok_body(&get_over_tcp(addr, "/api/tasks").await);
    assert_storage_issue(&list, &root, "tasks-unreadable");
    assert_eq!(list["tasks"], json!([bundled]));
    assert_eq!(ok_body(&get_over_tcp(addr, "/api/tasks/bundled").await)["task"], bundled);
    assert_rejected(&get_over_tcp(addr, "/api/tasks/missing").await, 500, "tasks-unreadable");
}
