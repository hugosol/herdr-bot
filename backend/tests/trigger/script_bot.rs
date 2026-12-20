//! S1: definition files, production backend, real Bun and public HTTP reads.
use super::startup::{DEADLINE, Fixture, ok};
use crate::common::{get_over_tcp, post_json_over_tcp, wait_until};
use serde_json::{Value, json};
use std::fs;

async fn fixture() -> Fixture {
    let fixture = Fixture::new();
    let backend = fixture.start().await;
    for zone in ["selected", "task-default", "disabled"] {
        ok(post_json_over_tcp(backend.addr, "/api/zones", &json!({"id":zone,"path":fixture.path().join(zone)}).to_string()).await);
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

fn action(bot: &str, zone: &str, input: &str, files: Value) -> Value {
    json!({"type":"call_bot","bot_id":bot,"zone_id":zone,"input":input,"file_inputs":files})
}

fn rule(id: &str, action: Value, fallbacks: Value) -> Value {
    json!({"id":id,"enabled":true,"condition":{"type":"startup"},"action":action,"fallbacks":fallbacks})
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
    let path = fixture.path().join("herdr-bot.toml");
    let main = fs::read_to_string(&path).unwrap();
    let request = json!({"action":action("probe", "selected", "probe", json!([]))}).to_string();
    for proxy in ["http://user:private@127.0.0.1:8080", "${features.missing}", "/*unset*/"] {
        fs::write(&path, format!("features.server.proxy = '{proxy}'\n{main}")).unwrap();
        let backend = fixture.start().await;
        let response = post_json_over_tcp(backend.addr, "/api/triggers/validate-action", &request).await;
        if proxy == "/*unset*/" {
            assert_eq!(ok(response), json!({"valid":true}));
        } else {
            assert_eq!(response.status, 400, "{}", response.body);
            assert!(response.body.contains("features.server.proxy") && !response.body.contains("private"));
        }
    }
}

#[tokio::test]
async fn live_edit_script_validation_reads_bound_source_without_running_it() {
    let fixture = fixture().await;
    bind(&fixture, "probe", "probe.ts");
    let backend = fixture.start().await;
    let url = "/api/triggers/validate-action";
    let body = json!({"action":action("probe", "selected", "NOT EXECUTED", json!([]))}).to_string();
    let response = post_json_over_tcp(backend.addr, url, &body).await;
    assert_eq!(response.status, 400, "{}", response.body);
    assert_eq!(serde_json::from_str::<Value>(&response.body).unwrap()["code"], "script-binding-rejected");
    source(&fixture, "probe.ts", "export default async () => { await Bun.write('script-effect.txt', 'executed'); return {status:'success'}; }");
    assert_eq!(ok(post_json_over_tcp(backend.addr, url, &body).await), json!({"valid":true}));
    let zone = fixture.path().join("selected");
    assert!(!wait_until(std::time::Duration::from_millis(350), || zone.join(".trigger").exists() || zone.join("script-effect.txt").exists()).await);
}

// P11/P14/P19: a fake Chat, wrong cwd, or omitted/normalized input cannot
// reproduce these bytes written by the user-bound script into its actual cwd.
#[tokio::test]
async fn startup_runs_the_bound_typescript_with_its_own_input_and_no_chat_or_run() {
    let fixture = fixture().await;
    bind(&fixture, "export", "write-report.ts");
    fs::create_dir(fixture.path().join("meta-data/scripts/lib")).unwrap();
    source(&fixture, "lib/prefix.ts", "export const prefix = 'BOUND-BUN';");
    source(&fixture, "write-report.ts", r#"
import { prefix } from './lib/prefix.ts';
import { realpathSync } from 'node:fs';
export default async function(context) {
    if (realpathSync(process.cwd()) !== realpathSync(context.zone)) throw Error('wrong cwd');
    if (context.runId !== null || context.outputRule.length !== 0) throw Error('unexpected node context');
    const files = context.inputs.map(({id, path}) => [id, Bun.file(path)]);
    const input = await Promise.all(files.map(async ([id, file]) => id + ':' + await file.text()));
    await Bun.write('report.txt', prefix + '\n' + context.input + '\n' + input.join('\n'));
    return {status:'success'};
}"#);
    fs::write(fixture.path().join("task-default/material.txt"), b"owned-by-other-zone\r\n").unwrap();
    fixture.definitions(json!([rule("export", action("export", "selected", "  原文\r\n\tinput  ", json!([
        {"id":"note","zone_id":"task-default","path":"material.txt"}
    ])), json!([]))]));
    let backend = fixture.start().await;
    let report = fixture.path().join("selected/report.txt");
    let expected = "BOUND-BUN\n  原文\r\n\tinput  \nnote:owned-by-other-zone\r\n".as_bytes();
    assert!(wait_until(DEADLINE, || fs::read(&report).is_ok_and(|bytes| bytes == expected)).await, "{}", log(&fixture));
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-succeeded")).await, "{}", log(&fixture));
    assert_eq!(ok(get_over_tcp(backend.addr, "/api/chats/history").await)["total"], 0);
    let mut feed = crate::common::sse::SseConnection::open(backend.addr, "/api/sessions/events", &[]).await;
    assert_eq!(feed.status, 200);
    assert_eq!(feed.next_event("snapshot").await.json()["sessions"], json!([]));
    assert!(fixture.host.calls().is_empty(), "{:?}", fixture.host.calls());
}

fn fallback(domain: &str, error: &str, action: Value) -> Value {
    json!({"on":{"domain":domain,"error":error},"action":action})
}

// P11/P23/P24: an executable control proves these invalid rules were
// rejected, not simply missed. No rule may select a path or unknown error.
#[tokio::test]
async fn direct_paths_and_non_whitelisted_script_errors_do_not_register() {
    let fixture = fixture().await;
    bind(&fixture, "writer", "writer.ts");
    bind(&fixture, "escaped", "../outside.ts");
    let writer = "export default async () => { await Bun.write('effect.txt', 'real Bun'); return {status:'success'}; }";
    source(&fixture, "writer.ts", writer);
    fs::write(fixture.path().join("meta-data/outside.ts"), writer).unwrap();
    let mut direct = action("writer", "selected", "", json!([]));
    direct["script"] = json!("writer.ts");
    let denied = action("writer", "selected", "", json!([]));
    let mut rules = vec![
        rule("direct-path", direct, json!([])),
        rule("bad-binding-path", action("escaped", "selected", "", json!([])), json!([])),
        rule("control", action("writer", "disabled", "", json!([])), json!([])),
    ];
    for (id, name) in [("deny-unknown", "Unknown"), ("deny-wildcard", "*"), ("deny-exit-code", "37")] {
        rules.push(rule(id, denied.clone(), json!([fallback("script", name, denied.clone())])));
    }
    fixture.definitions(json!(rules));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-succeeded")).await, "{}", log(&fixture));
    assert_eq!(fs::read(fixture.path().join("disabled/effect.txt")).unwrap(), b"real Bun");
    let diagnostic = log(&fixture);
    assert!(diagnostic.contains("rule=direct-path definition-invalid"), "{diagnostic}");
    for id in ["deny-unknown", "deny-wildcard", "deny-exit-code"] {
        assert!(diagnostic.contains(&format!("rule={id} definition-rejected")), "{diagnostic}");
    }
    assert!(diagnostic.contains("rule=bad-binding-path condition=startup action=1 bot_id=\"escaped\" outcome=bot-invalid"), "{diagnostic}");
    assert!(!fixture.path().join("selected/effect.txt").exists());
    assert!(fixture.host.calls().is_empty());
}

// P24: an owned Bun preload drops only the startup receipt, leaving the real
// selected script, file write, native exit and fallback logic in the path.
#[tokio::test]
async fn lost_bun_start_receipt_is_unknown_even_after_real_partial_effects() {
    let fixture = fixture().await;
    bind(&fixture, "primary", "primary.ts");
    source(&fixture, "primary.ts", r#"export default async function () {
        await Bun.write('effect.txt', 'real script ran before a nonzero exit');
        process.exit(37);
    }"#);
    bind(&fixture, "backup", "backup.ts");
    source(&fixture, "backup.ts", "export default async () => { await Bun.write('unexpected.txt', 'unexpected'); return {status:'success'}; }");
    let zone = fixture.path().join("selected");
    fs::write(zone.join("bunfig.toml"), "preload = ['./lose-start.ts']\n").unwrap();
    fs::write(zone.join("lose-start.ts"), r#"
const write = process.stdout.write.bind(process.stdout);
process.stdout.write = function (frame, ...args) {
    if (frame === '\x1eherdr-script:{"type":"started"}\n') {
        const callback = args.find(arg => typeof arg === 'function');
        queueMicrotask(callback);
        return true;
    }
    return write(frame, ...args);
};"#).unwrap();
    fixture.definitions(json!([rule("lost", action("primary", "selected", "", json!([])), json!([
        fallback("script", "BindingRejected", action("backup", "disabled", "", json!([])))
    ]))]));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-start-unknown")).await, "{}", log(&fixture));
    assert_eq!(fs::read(zone.join("effect.txt")).unwrap(), b"real script ran before a nonzero exit");
    let diagnostic = log(&fixture);
    assert!(diagnostic.contains("launch_effect=Unknown fallback_candidate=-") && diagnostic.contains("exit_code=Some(37)"), "{diagnostic}");
    assert!(!diagnostic.contains("outcome=script-started") && !diagnostic.contains("action=2"), "{diagnostic}");
    assert!(!fixture.path().join("disabled/unexpected.txt").exists());
    assert!(fixture.host.calls().is_empty());
}

const WRITE_INPUT: &str = r#"
export default async function(context) {
    const [file] = context.inputs;
    if (context.inputs.length !== 1) throw Error('expected exactly one named file');
    await Bun.write('report.txt', context.input + '\n' + file.id + ':' + await Bun.file(file.path).text());
    return {status:'success'};
}"#;

// P23/P19: the primary points to a missing entry, with a runnable decoy of
// the same basename elsewhere. The only script effect must be the fallback's
// independent zone, verbatim input and single differently named material.
#[tokio::test]
async fn rejected_binding_falls_back_to_independent_script_input_before_any_primary_code() {
    let fixture = fixture().await;
    bind(&fixture, "primary", "missing/main.ts");
    source(&fixture, "main.ts", WRITE_INPUT);
    bind(&fixture, "backup", "backup.ts");
    source(&fixture, "backup.ts", WRITE_INPUT);
    fs::write(fixture.path().join("selected/primary.txt"), b"NOT THE BACKUP FILE").unwrap();
    fs::write(fixture.path().join("task-default/backup.txt"), b"only backup bytes").unwrap();
    let primary = action("primary", "selected", "MUST NOT BECOME BACKUP INPUT", json!([
        {"id":"old","zone_id":"selected","path":"primary.txt"}
    ]));
    let backup = action("backup", "disabled", "  独立备用\r\n\t  ", json!([
        {"id":"new","zone_id":"task-default","path":"backup.txt"}
    ]));
    fixture.definitions(json!([rule("prestart", primary, json!([fallback("script", "BindingRejected", backup)]))]));
    let _backend = fixture.start().await;
    assert!(wait_until(DEADLINE, || log(&fixture).contains("outcome=script-succeeded")).await, "{}", log(&fixture));
    assert_eq!(fs::read(fixture.path().join("disabled/report.txt")).unwrap(), "  独立备用\r\n\t  \nnew:only backup bytes".as_bytes());
    assert!(!fixture.path().join("selected/report.txt").exists());
    assert!(log(&fixture).lines().any(|line| line.contains("action=1") && line.contains("launch_effect=NotStarted") && line.contains("fallback_candidate=BindingRejected")));
    assert!(fixture.host.calls().is_empty());
}
