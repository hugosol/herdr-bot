use super::*;
use serde_json::json;
use std::fs;

struct Data(PathBuf);

impl Data {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("orchestrate-history-{}", herdr_bot::chats::new_creation_id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn database(&self) -> Connection { Connection::open(self.0.join("herdr-bot.db")).unwrap() }

    fn version_one(&self) {
        self.database().execute_batch(include_str!("../../../database/schema.sql")).unwrap();
        self.database().execute_batch("DROP TABLE inner_chats; PRAGMA user_version=1;
            INSERT INTO chats(chat_id, memo, first_recorded_at) VALUES ('existing','preserve',1);
            INSERT INTO sessions(agent_type, session_id, chat_id, first_recorded_at) VALUES ('omp','session','existing',2);").unwrap();
    }

    fn source(&self, n: u32) -> PathBuf {
        let id = format!("{n:032x}");
        let dir = self.0.join("pi-durable-native").join(&id);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.json");
        fs::write(&path, json!({"chatId":id,"conversationId":3,"name":"搜索 %_","model":"test/model",
            "zoneId":"test","thinking":"high","cwd":self.0}).to_string()).unwrap();
        path
    }
}

impl Drop for Data {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn preview_backup_import_and_repeat_preserve_identities_and_sources() {
    let data = Data::new();
    data.version_one();
    let source = data.source(1);
    let original = fs::read(&source).unwrap();
    let modified = source.metadata().unwrap().modified().unwrap().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
    fs::write(data.source(2), "{invalid").unwrap();
    fs::write(data.source(3), &original).unwrap();
    let manager = data.source(4);
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&manager).unwrap()).unwrap();
    record["runtimeKind"] = json!("native");
    record["purpose"] = json!("manager");
    record["anchorConversationId"] = json!(1);
    record["launchRunId"] = json!("launch");
    record["instructions"] = json!("original instructions");
    fs::write(&manager, record.to_string()).unwrap();
    let counts = Counts { imported: 2, invalid: 2, duplicate: 0 };
    let db_path = data.0.join("herdr-bot.db");
    let before = fs::read(&db_path).unwrap();
    assert_eq!(migrate(&data.0, false).unwrap(), counts);
    assert_eq!(fs::read(&db_path).unwrap(), before);
    assert_eq!(fs::read_dir(&data.0).unwrap().count(), 2);
    assert_eq!(migrate(&data.0, true).unwrap(), counts);
    assert_eq!(fs::read(&source).unwrap(), original);
    let backup = fs::read_dir(&data.0).unwrap().flatten().find(|entry| entry.file_name().to_string_lossy().starts_with("herdr-bot.v1.")).unwrap();
    let backup = Connection::open(backup.path()).unwrap();
    assert_eq!(backup.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    let db = data.database();
    for conn in [&db, &backup] {
        assert_eq!(conn.query_row("SELECT memo FROM chats JOIN sessions USING(chat_id) WHERE session_id='session'", [], |r| r.get::<_, String>(0)).unwrap(), "preserve");
    }
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    assert_eq!(db.query_row("SELECT first_recorded_at FROM inner_chats WHERE runtime_kind='legacy'", [], |r| r.get::<_, u64>(0)).unwrap(), modified);
    assert_eq!(db.query_row("SELECT instructions FROM inner_chats WHERE anchor_conversation_id=1 AND launch_run_id='launch' AND purpose='manager'", [], |r| r.get::<_, String>(0)).unwrap(), "original instructions");
    db.execute("UPDATE inner_chats SET name='newer'", []).unwrap();
    for apply in [false, true] {
        assert_eq!(migrate(&data.0, apply).unwrap(), Counts { imported: 0, invalid: 2, duplicate: 2 });
    }
    assert_eq!(db.query_row("SELECT count(*) FROM inner_chats WHERE name='newer'", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
}

#[test]
fn failed_upgrade_rolls_back_table_and_version() {
    let data = Data::new();
    data.version_one();
    data.source(1);
    let damaged = data.source(2);
    fs::remove_file(&damaged).unwrap();
    fs::create_dir(&damaged).unwrap();
    assert!(migrate(&data.0, true).is_err());
    let db = data.database();
    assert_eq!(db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    assert!(!db.table_exists(None, "inner_chats").unwrap());
    assert_eq!(db.query_row("SELECT memo FROM chats", [], |r| r.get::<_, String>(0)).unwrap(), "preserve");
}

#[test]
fn import_into_new_database_and_rollback_interrupted_repeat() {
    let data = Data::new();
    data.source(1);
    assert_eq!(migrate(&data.0, false).unwrap().imported, 1);
    assert!(!data.0.join("herdr-bot.db").exists());
    assert_eq!(migrate(&data.0, true).unwrap().imported, 1);
    let db = data.database();
    db.execute_batch("CREATE TRIGGER fail_second AFTER INSERT ON inner_chats WHEN (SELECT count(*) FROM inner_chats)=3 BEGIN SELECT RAISE(ABORT, 'write failed'); END;").unwrap();
    data.source(2);
    data.source(3);
    assert!(migrate(&data.0, true).is_err());
    assert_eq!(db.query_row("SELECT count(*) FROM inner_chats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    db.execute_batch("DROP TRIGGER fail_second").unwrap();
    assert_eq!(migrate(&data.0, true).unwrap(), Counts { imported: 2, duplicate: 1, invalid: 0 });
}
