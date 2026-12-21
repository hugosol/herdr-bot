use super::*;
use std::fs;

struct Deployment(PathBuf);

impl Deployment {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("migrate-chat-names-{}", herdr_bot::chats::new_creation_id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn migrate(&self, args: &[&str]) -> Result<usize> {
        run(args.iter().map(|arg| {
            if arg.starts_with("--") { OsString::from(*arg) } else { self.0.join(arg).into_os_string() }
        }))
    }
}

impl Drop for Deployment {
    fn drop(&mut self) { fs::remove_dir_all(&self.0).unwrap(); }
}

#[test]
fn preview_and_apply_touch_only_selected_catalogs_and_trigger_snapshots() {
    let dir = Deployment::new();
    let root = "\u{feff}{\r\n  \"tasks\": [{\"id\":\"a\", \"chatName\":\"{chat.no}\", \"prompt\":\"chatName\"}]\r\n}\r\n";
    let suite = r#"{"tasks":[{"chat\u004eame" : "x,\"字", "id":"b","suite":"pi"},{"id":"c"}]}"#;
    let triggers = r#"[{
        "id":"one", "enabled":false, "condition":{"type":"startup"},
        "fallbacks":[{"on":{"domain":"chat","error":"AgentStartRejected"},
            "action":{"type":"call_bot","bot_id":"backup","file_inputs":[],"input":"",
                "task_launch":{"agent":"pi-durable","model":"default","thinking":"default","prompt":"", "chatNameRule":"backup"}}}],
        "action":{"type":"call_bot","bot_id":"primary","file_inputs":[],"input":"chatNameRule",
            "task_launch":{"chatNameRule":"main", "agent":"omp","model":"default","thinking":"default","skill":null,"suite":null,"prompt":"","sendInitialMessage":false}}
    }]"#;
    dir.write("tasks.json", root);
    dir.write("suite.json", suite);
    dir.write("triggers.json", triggers);
    dir.write("unselected.json", root);
    let mut args = vec!["--tasks", "tasks.json", "--tasks", "suite.json", "--triggers", "triggers.json"];
    assert_eq!(dir.migrate(&args).unwrap(), 3);
    assert_eq!(dir.read("tasks.json"), root);
    assert_eq!(dir.read("suite.json"), suite);
    assert_eq!(dir.read("triggers.json"), triggers);

    args.push("--apply");
    assert_eq!(dir.migrate(&args).unwrap(), 3);
    assert_eq!(dir.read("tasks.json"), root.replace(r#", "chatName":"{chat.no}""#, ""));
    assert_eq!(dir.read("suite.json"), r#"{"tasks":[{"id":"b","suite":"pi"},{"id":"c"}]}"#);
    assert_eq!(dir.read("triggers.json"), triggers
        .replace(r#", "chatNameRule":"backup""#, "")
        .replace(r#""chatNameRule":"main", "#, ""));
    assert_eq!(dir.migrate(&args).unwrap(), 0);
    assert_eq!(dir.read("unselected.json"), root);
}

#[test]
fn unrelated_names_and_map_parameters_remain_byte_exact() {
    let source = r#"[
        {"action":{"type":"call_bot","parameters":{"chatNameRule":12345678901234567890123,"task_launch":{"chatNameRule":"literal"}}},"fallbacks":[]},
        {"action":{"type":"send_message","target":{"type":"current_chief"},"input":"chatNameRule"},"fallbacks":[]},
        {"action":{"type":"call_bot","task_launch":null},"fallbacks":[]},
        {"action":{"type":"call_bot","task_launch":{"chatNameRule":"old"}},"fallbacks":[]}
    ]"#;
    assert_eq!(migrate(Kind::Triggers, source).unwrap().unwrap(), source.replace(r#""chatNameRule":"old""#, ""));
    let catalog = r#"{"chatName":"other","tasks":[{"id":"a","chatNameRule":"other","options":{"chatName":"other"}}]}"#;
    assert!(migrate(Kind::Tasks, catalog).unwrap().is_none());
}

#[test]
fn malformed_ambiguous_or_repeated_inputs_prevent_all_writes() {
    let dir = Deployment::new();
    let first = r#"{"tasks":[{"id":"first","chatName":"old"}]}"#;
    dir.write("first", first);
    for (flag, bad) in [
        ("--tasks", "[]"),
        ("--tasks", r#"{"tasks":[{"chatName":"x","chat\u004eame":"y"}]}"#),
        ("--tasks", r#"{"tasks":[null]}"#),
        ("--triggers", r#"{"sessions":[]}"#),
        ("--triggers", r#"[{"action":{"type":"call_bot","task_launch":[]}}]"#),
        ("--triggers", r#"[{"action":{"type":"call_bot"},"fallbacks":{}}]"#),
        ("--triggers", "["),
    ] {
        dir.write("bad", bad);
        assert!(dir.migrate(&["--apply", "--tasks", "first", flag, "bad"]).is_err());
        assert_eq!(dir.read("bad"), bad);
    }
    assert!(dir.migrate(&["--tasks", "first", "--tasks", "first", "--apply"]).is_err());
    assert_eq!(dir.read("first"), first);
}
