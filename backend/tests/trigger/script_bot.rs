//! S1: definition files, production backend, real Bun and public HTTP reads.
use super::startup::{DEADLINE, Fixture, ok};
use crate::common::{get_over_tcp, post_json_over_tcp, wait_until};
use serde_json::{Value, json};
use std::fs;

async fn fixture() -> Fixture {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    for dock in ["selected", "task-default", "disabled"] {
        ok(post_json_over_tcp(backend.addr, "/api/docks", &json!({"id":dock,"path":fixture.path().join(dock)}).to_string()).await);
    }
    drop(backend);
    fs::create_dir_all(fixture.path().join("meta-data/bots")).unwrap();
    fs::create_dir_all(fixture.path().join("meta-data/scripts")).unwrap();
    fixture
}

fn bind(fixture: &Fixture, bot: &str, script: &str) {
    fs::write(fixture.path().join(format!("meta-data/bots/{bot}.json")), json!({
        "id":bot,"name":bot,"when":"","description":"","input_rule":"","output_rule":"","script":script,
    }).to_string()).unwrap();
}

fn source(fixture: &Fixture, script: &str, source: &str) {
    fs::write(fixture.path().join(format!("meta-data/scripts/{script}")), source).unwrap();
}

fn action(bot: &str, script: &str, dock: &str, input: &str, files: Value) -> Value {
    json!({"type":"call_bot","bot_id":bot,"snapshot":{
        "type":"script","script":script,"dock_id":dock,"input":input,"file_inputs":files}})
}

fn rule(id: &str, action: Value) -> Value {
    json!({"id":id,"enabled":true,"condition":{"type":"startup"},"action":action})
}

fn log(fixture: &Fixture) -> String {
    fs::read_to_string(fixture.path().join("backend.stderr")).unwrap()
}

#[cfg(windows)]
mod lifecycle;

#[tokio::test]
async fn invalid_optional_proxy_rejects_script_before_any_direct_connection() {
    let fixture = fixture().await;
    bind(&fixture, "probe", "probe.ts");
    source(&fixture, "probe.ts", "export default () => ({status:'success'})");
    let path = fixture.path().join("pi-argonauts.toml");
    let main = fs::read_to_string(&path).unwrap();
    let request = rule("proxy", action("probe", "probe.ts", "selected", "probe", json!([])));
    for proxy in ["http://user:private@127.0.0.1:8080", "${features.missing}", "/*unset*/"] {
        fs::write(&path, format!("core.server.proxy = '{proxy}'\n{main}")).unwrap();
        let backend = fixture.start().await;
        let response = backend.save(&request, None).await;
        if proxy == "/*unset*/" {
            assert_eq!(ok(response)["items"][0]["definition"], request);
        } else {
            assert_eq!(response.status, 400, "{}", response.body);
            assert!(response.body.contains("core.server.proxy") && !response.body.contains("private"));
        }
    }
}

#[tokio::test]
async fn live_edit_script_validation_reads_bound_source_without_running_it() {
    let fixture = fixture().await;
    bind(&fixture, "probe", "probe.ts");
    let backend = fixture.start().await;
    source(&fixture, "probe.js", "export default () => ({status:'success'})");
    let wrong_extension = rule("probe", action("probe", "probe.js", "selected", "NOT EXECUTED", json!([])));
    let response = backend.save(&wrong_extension, None).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "script-binding-rejected");
    let candidate = rule("probe", action("probe", "probe.ts", "selected", "NOT EXECUTED", json!([])));
    let response = backend.save(&candidate, None).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "script-binding-rejected");
    source(&fixture, "probe.ts", "export default async () => { await Bun.write('script-effect.txt', 'executed'); return {status:'success'}; }");
    assert_eq!(ok(backend.save(&candidate, None).await)["items"][0]["definition"], candidate);
    let dock = fixture.path().join("selected");
    assert!(!wait_until(std::time::Duration::from_millis(350), || dock.join(".trigger").exists() || dock.join("script-effect.txt").exists()).await);
}

// P11/P14/P19: a fake Agent, wrong cwd, or omitted/normalized input cannot
// reproduce these bytes written by the user-bound script into its actual cwd.
#[tokio::test]
async fn startup_runs_the_saved_script_with_live_source_after_bot_rebinding() {
    let fixture = fixture().await;
    bind(&fixture, "export", "write-report.ts");
    fs::create_dir(fixture.path().join("meta-data/scripts/lib")).unwrap();
    source(&fixture, "lib/prefix.ts", "export const prefix = 'OLD-SOURCE';");
    source(&fixture, "write-report.ts", r#"
import { prefix } from './lib/prefix.ts';
import { realpathSync } from 'node:fs';
export default async function(context) {
    if (realpathSync(process.cwd()) !== realpathSync(context.dock)) throw Error('wrong cwd');
    if (context.runId !== null || context.outputRule.length !== 0) throw Error('unexpected node context');
    const files = context.inputs.map(({id, path}) => [id, Bun.file(path)]);
    const input = await Promise.all(files.map(async ([id, file]) => id + ':' + await file.text()));
    await Bun.write('report.txt', prefix + '\n' + context.input + '\n' + input.join('\n'));
    return {status:'success'};
}"#);
    fs::write(fixture.path().join("task-default/material.txt"), b"owned-by-other-dock\r\n").unwrap();
    let candidate = rule("export", action("export", "write-report.ts", "selected", "  原文\r\n\tinput  ", json!([
        {"id":"note","dock_id":"task-default","path":"material.txt"}
    ])));
    let editor = fixture.start().await;
    assert_eq!(ok(editor.save(&candidate, None).await)["items"][0]["definition"], candidate);
    drop(editor);
    source(&fixture, "lib/prefix.ts", "export const prefix = 'BOUND-BUN';");
    source(&fixture, "other.ts", "export default async () => { await Bun.write('wrong.txt','rebound'); return {status:'success'}; }");
    bind(&fixture, "export", "other.ts");
    let backend = fixture.start().await;
    let report = fixture.path().join("selected/report.txt");
    let expected = "BOUND-BUN\n  原文\r\n\tinput  \nnote:owned-by-other-dock\r\n".as_bytes();
    assert!(wait_until(DEADLINE, || fs::read(&report).is_ok_and(|bytes| bytes == expected)).await, "{}", log(&fixture));
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-succeeded")).await, "{}", log(&fixture));
    assert!(!fixture.path().join("selected/wrong.txt").exists());
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/agents/history").await)["total"], 0);
    let mut feed = crate::common::sse::SseConnection::open(backend.addr, "/api/sessions/events", &[]).await;
    assert_eq!(feed.status, 200);
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"], json!([]));
    assert!(fixture.host.calls().is_empty(), "{:?}", fixture.host.calls());
}

#[tokio::test]
async fn extra_action_paths_and_escaping_snapshot_paths_cannot_run_scripts() {
    let fixture = fixture().await;
    bind(&fixture, "writer", "writer.ts");
    let writer = "export default async () => { await Bun.write('effect.txt', 'real Bun'); return {status:'success'}; }";
    source(&fixture, "writer.ts", writer);
    fs::write(fixture.path().join("meta-data/outside.ts"), writer).unwrap();
    let mut direct = action("writer", "writer.ts", "selected", "", json!([]));
    direct["script"] = json!("writer.ts");
    fixture.definitions(json!([
        rule("direct-path", direct),
        rule("bad-binding-path", action("writer", "../outside.ts", "selected", "", json!([]))),
        rule("control", action("writer", "writer.ts", "disabled", "", json!([]))),
    ]));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || {
        let diagnostic = log(&fixture);
        diagnostic.contains("outcome=script-succeeded") && diagnostic.contains("script-binding-rejected")
    }).await, "{}", log(&fixture));
    assert_eq!(fs::read(fixture.path().join("disabled/effect.txt")).unwrap(), b"real Bun");
    let diagnostic = log(&fixture);
    assert!(diagnostic.contains("rule=direct-path definition-invalid"), "{diagnostic}");
    assert!(diagnostic.lines().any(|line| line.contains("rule=bad-binding-path ") && line.contains("script-binding-rejected")), "{diagnostic}");
    assert!(!fixture.path().join("selected/effect.txt").exists());
    assert!(fixture.host.calls().is_empty());
}

// P24: an owned Bun preload drops only the startup receipt, leaving the real
// selected script, file write, and native exit in the path.
#[tokio::test]
async fn lost_bun_start_receipt_is_unknown_even_after_real_partial_effects() {
    let fixture = fixture().await;
    bind(&fixture, "primary", "primary.ts");
    source(&fixture, "primary.ts", r#"import { appendFileSync } from 'node:fs';
    export default async function () {
        appendFileSync('effect.txt', 'real script ran before a nonzero exit');
        process.exit(37);
    }"#);
    let dock = fixture.path().join("selected");
    fs::write(dock.join("bunfig.toml"), "preload = ['./lose-start.ts']\n").unwrap();
    fs::write(dock.join("lose-start.ts"), r#"
const write = process.stdout.write.bind(process.stdout);
process.stdout.write = function (frame, ...args) {
    if (frame === '\x1eherdr-script:{"type":"started"}\n') {
        const callback = args.find(arg => typeof arg === 'function');
        queueMicrotask(callback);
        return true;
    }
    return write(frame, ...args);
};"#).unwrap();
    fixture.definitions(json!([rule("lost", action("primary", "primary.ts", "selected", "", json!([])))]));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-start-unknown")).await, "{}", log(&fixture));
    assert_eq!(fs::read(dock.join("effect.txt")).unwrap(), b"real script ran before a nonzero exit");
    let diagnostic = log(&fixture);
    assert!(diagnostic.contains("launch_effect=Unknown") && diagnostic.contains("exit_code=Some(37)"), "{diagnostic}");
    assert!(!diagnostic.contains("outcome=script-started"), "{diagnostic}");
    assert!(fixture.host.calls().is_empty());
}

#[tokio::test]
async fn rejected_binding_does_not_run_a_script_with_the_same_basename() {
    let fixture = fixture().await;
    bind(&fixture, "missing", "missing/main.ts");
    source(&fixture, "main.ts", "export default async () => { await Bun.write('report.txt', 'unexpected'); return {status:'success'}; }");
    fixture.definitions(json!([rule("prestart", action("missing", "missing/main.ts", "selected", "private input", json!([])))]));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-binding-rejected")).await, "{}", log(&fixture));
    let diagnostic = log(&fixture);
    let mut records = diagnostic.lines().filter(|line| line.contains("rule=prestart "));
    let rejected = records.next().unwrap();
    assert!(records.next().is_none(), "{diagnostic}");
    assert!(rejected.contains(r#"condition=startup bot_id="missing""#), "{rejected}");
    assert!(rejected.contains("outcome=script-binding-rejected launch_effect=NotStarted reason=binding-rejected"), "{rejected}");
    assert!(!rejected.contains("private input"));
    assert!(!fixture.path().join("selected/report.txt").exists());
    assert!(fixture.host.calls().is_empty());
}
