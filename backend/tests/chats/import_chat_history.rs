//! Exercise the offline binary against owned files and the production SQLite schema.
#[path = "../common/mod.rs"]
mod common;

use common::{TempDir, history_snapshot, seed_history};
use herdr_bot::database;
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const SOURCE: &str = "session-history.json";

fn run(dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_import-chat-history"))
        .current_dir(dir)
        .arg("--data-directory")
        .arg(dir)
        .output()
        .unwrap()
}

fn rejected(dir: &Path, bytes: &[u8], reason: &str) {
    fs::write(dir.join(SOURCE), bytes).unwrap();
    let result = run(dir);
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success(), "{result:?}");
    assert!(error.contains(reason), "expected {reason:?} in {error}");
    assert_eq!(fs::read(dir.join(SOURCE)).unwrap(), bytes);
}

fn catalog() -> Value {
    json!({"version":1,"chats":[{"chatId":"group","firstRecordedAt":10}],
        "sessions":[{"agentType":"pi","sessionId":"native","chatId":"group","firstRecordedAt":11}]})
}

#[test]
fn imports_native_facts_without_inheriting_group_options_and_archives_exact_bytes() {
    let temp = TempDir::new("import history");
    let dir = temp.path();
    let options = json!({"agent":"omp","taskType":"normal","role":"standalone",
        "trigger":{"model":"historical","thinking":"off","prompt":"keep"},
        "suite":"uninstalled","input":"  原文\r\n","origin":{"kind":"task"}});
    let group = json!({"chatId":"group","title":"name","memo":"memo","firstRecordedAt":10,
        "root":{"agentType":"omp","sessionId":"unregistered"}});
    let sessions = json!([
        {"agentType":"omp","sessionId":"same","chatId":"group","firstRecordedAt":11,
         "cwd":"C:/native","sessionName":"original","launchTitle":"launch",
         "sessionFile":"C:/a.jsonl","startupIdentityPath":"C:/startup.jsonl",
         "sourceTaskId":"original-task","launchOptions":options},
        {"agentType":"omp","sessionId":"fork","chatId":"group","firstRecordedAt":12},
        {"agentType":"pi","sessionId":"same","firstRecordedAt":13}
    ]);
    let expected = json!({"version":1,"chats":[group],"sessions":sessions});
    let mut source = expected.clone();
    source["chats"][0].as_object_mut().unwrap().extend([
        ("cwd".into(), json!("C:/group")),
        ("sourceTaskId".into(), json!("group-only")),
        ("agentType".into(), json!("pi")),
        ("nameFromZone".into(), json!(true)),
        ("launchOptions".into(), options),
    ]);
    let bytes = serde_json::to_vec_pretty(&source).unwrap();
    fs::write(dir.join(SOURCE), &bytes).unwrap();
    let archive = dir.join("archive");
    fs::create_dir(&archive).unwrap();
    let old = archive.join("session-history.20000101-000000.json");
    fs::write(&old, b"previous").unwrap();

    let result = run(dir);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert!(String::from_utf8_lossy(&result.stdout).contains("chats=1, sessions=3"));
    assert_eq!(history_snapshot(dir), expected);
    assert!(!dir.join(SOURCE).exists());
    assert_eq!(fs::read(&old).unwrap(), b"previous");
    let files: Vec<_> = fs::read_dir(archive).unwrap().map(|e| e.unwrap().path()).filter(|p| p != &old).collect();
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().unwrap().to_str().unwrap();
    let timestamp = name.strip_prefix("session-history.").unwrap().strip_suffix(".json").unwrap();
    chrono::NaiveDateTime::parse_from_str(timestamp, "%Y%m%d-%H%M%S").unwrap();
    assert_eq!(fs::read(&files[0]).unwrap(), bytes);
}

#[test]
fn imports_into_an_existing_database_without_touching_other_business_data() {
    let temp = TempDir::new("import unrelated table");
    let dir = temp.path();
    database::open(dir)
        .unwrap()
        .execute_batch("CREATE TABLE unrelated(value TEXT); INSERT INTO unrelated VALUES ('preserve');")
        .unwrap();
    let input = catalog();
    fs::write(dir.join(SOURCE), input.to_string()).unwrap();
    let result = run(dir);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    assert_eq!(history_snapshot(dir), input);
    let value: String =
        database::open(dir).unwrap().query_row("SELECT value FROM unrelated", [], |row| row.get(0)).unwrap();
    assert_eq!(value, "preserve");
}

#[test]
fn either_occupied_table_refuses_disjoint_history_without_archiving() {
    for existing in [
        json!({"version":1,"chats":[{"chatId":"existing","firstRecordedAt":1}],"sessions":[]}),
        json!({"version":1,"chats":[],"sessions":[{"agentType":"omp","sessionId":"existing","firstRecordedAt":2}]}),
    ] {
        let temp = TempDir::new("import occupied");
        let dir = temp.path();
        seed_history(dir, existing.clone());
        rejected(dir, catalog().to_string().as_bytes(), "both be empty");
        assert_eq!(history_snapshot(dir), existing);
        assert!(!dir.join("archive").exists());
    }
}

#[test]
fn malformed_unsupported_and_ambiguous_inputs_are_not_imported_or_archived() {
    let temp = TempDir::new("import invalid");
    let dir = temp.path();
    let empty = json!({"version":1,"chats":[],"sessions":[]});
    seed_history(dir, empty.clone());
    for (input, reason) in [
        ("{", "parse"),
        (r#"[{"chatId":"old","records":[]}]"#, "JSON object"),
        (r#"{"version":2,"chats":[],"sessions":[]}"#, "unsupported"),
        (
            r#"{"version":1,"chats":[{"chatId":"old","firstRecordedAt":1,"legacyMetadata":{}}],"sessions":[]}"#,
            "legacyMetadata",
        ),
        (
            r#"{"version":1,"chats":[],"sessions":[{"agentType":"pi","sessionId":" ","firstRecordedAt":1}]}"#,
            "sessionId",
        ),
        (
            r#"{"version":1,"chats":[],"sessions":[{"agentType":"pi","sessionId":"a","sessionId":"b","firstRecordedAt":1}]}"#,
            "duplicate field",
        ),
    ] {
        rejected(dir, input.as_bytes(), reason);
        assert_eq!(history_snapshot(dir), empty);
        assert!(!dir.join("archive").exists());
    }
}

#[test]
fn failed_session_writes_or_validation_roll_back_the_whole_catalog() {
    let temp = TempDir::new("import rollback");
    let dir = temp.path();
    let empty = json!({"version":1,"chats":[],"sessions":[]});
    seed_history(dir, empty.clone());
    for (extra, reason) in [
        (json!({"agentType":"pi","sessionId":"native","firstRecordedAt":12}), "UNIQUE"),
        (json!({"agentType":"pi","sessionId":"other","chatId":"missing","firstRecordedAt":12}), "FOREIGN KEY"),
        (json!({"agentType":"pi","sessionId":"other","firstRecordedAt":12,"chatId":""}), "FOREIGN KEY"),
    ] {
        let mut input = catalog();
        input["sessions"].as_array_mut().unwrap().push(extra);
        rejected(dir, input.to_string().as_bytes(), reason);
        assert_eq!(history_snapshot(dir), empty);
        assert!(!dir.join("archive").exists());
    }
    let mut conflict = catalog();
    conflict["chats"].as_array_mut().unwrap().push(json!({"chatId":"other","firstRecordedAt":1,
        "root":{"agentType":"pi","sessionId":"native"}}));
    rejected(dir, conflict.to_string().as_bytes(), "different Chat");
    assert_eq!(history_snapshot(dir), empty);
    assert!(!dir.join("archive").exists());
}

#[test]
fn incompatible_launch_snapshot_does_not_discard_other_sessions() {
    let temp = TempDir::new("import incompatible session");
    let dir = temp.path();
    let mut input = catalog();
    input["sessions"].as_array_mut().unwrap().push(json!({
        "agentType":"pi", "sessionId":"other", "firstRecordedAt":12, "launchOptions":{}
    }));
    fs::write(dir.join(SOURCE), input.to_string()).unwrap();
    let result = run(dir);
    assert!(result.status.success(), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stdout).contains("skipped=1"));
    assert!(String::from_utf8_lossy(&result.stderr).contains("sessions[1]: incompatible launchOptions"));
    assert_eq!(history_snapshot(dir), catalog());
}

#[test]
fn archive_failure_reports_the_commit_and_keeps_the_source_without_reimporting() {
    let temp = TempDir::new("import archive failure");
    let dir = temp.path();
    let input = catalog();
    let bytes = serde_json::to_vec(&input).unwrap();
    fs::write(dir.join("archive"), b"not a directory").unwrap();
    rejected(dir, &bytes, "committed, but archival failed");
    assert_eq!(history_snapshot(dir), input);
    assert_eq!(fs::read(dir.join("archive")).unwrap(), b"not a directory");
    fs::remove_file(dir.join("archive")).unwrap();
    let retry = run(dir);
    assert!(!retry.status.success());
    assert!(String::from_utf8_lossy(&retry.stderr).contains("both be empty"));
    assert_eq!(history_snapshot(dir), input);
    assert_eq!(fs::read(dir.join(SOURCE)).unwrap(), bytes);
    assert!(!dir.join("archive").exists());
}
