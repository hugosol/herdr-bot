//! 受控的 Herdr CLI 替身：只在自动化验收中使用，不是生产 adapter。
//!
//! 它模仿 herdr CLI 的命令行形状与新行分隔 JSON 响应，并按自己的可执行文件所在目录读取
//! `workspaces.json` / `behavior.json`、写下 `calls.jsonl` 与 `tabs.jsonl`。测试把本二进制复制
//! 到独立临时目录后，把 `[core.herdr] executable` 指向副本：于是 herdr-bot 走的是**同一套生产调用
//! 包装层**（逐参数启动、无 Shell），而外部记录来自这个独立进程，不由 herdr-bot 的计算路径生成。
//!
//! 支持的命令与行为：
//! - `workspace list`
//! - `tab create --workspace ID --cwd PATH --label TEXT --no-focus`
//! - `tab close TAB`（记录精确目标；`tab_close_gate` 控制返回，成功追加 `closed.jsonl`；
//!   `fail_tab_close` 拒绝命令，`tab_close_confirmation_required` 返回结构化额外确认错误）
//! - `invocations.jsonl` 记录每次进程启动的完整参数，包含未支持的命令，供核对无确认绕过。
//! - `agent start NAME --kind KIND --pane ID --timeout MS [-- ARGS...]`
//! - `agent prompt TARGET TEXT`
//! - `agent get TARGET`（精确目标的官方原生引用；缺省尚不可得）
//! - `agent list`（`behavior.agents` 预置已有目标；可拒绝查询或返回错误／非 JSON）
//! - `agent focus PANE`（返回官方 `agent_info` 形状，并写入 `focused.json`；可拒绝或不确认焦点）
//!
//! 原生引用控制：`native_session` 是官方 `{source,agent,kind,value}`，`native_cwd`／
//! `foreground_cwd` 为实际报告目录；`native_session_delay_ms`、`fail_agent_get` 和
//! `native_session_gate`（同下述 gate 格式）控制读取。TUI 在启动时保存各自的观察设置，后续
//! 启动不会改动已有目标。通过 `behavior.native_targets[agent 名称]` 单独覆盖目标的原生引用、
//! 实际目录、`launch_pid` 或读取故障。`fail_agent_get_on_read` 仅拒绝该目标的第 N 次读取（从 1 起算）。
//! 读取 gate 释放后会重新读取此目标的原生引用与目录。
//!
//! 自动启动报告使用 `launch_endpoint.txt` 中的实际回环后端。`manual_launch_events` 保留测试对
//! 报告的控制；否则 TUI 依次发送 identity、register、带凭据的 idle state 和 ready。成功登记的
//! `{sessionId,chatId,token}` 追加到私有 `chat-registrations.jsonl`，不会进入调用记录或 CLI
//! 响应。关闭已登记的 Tab 时，以该次启动的凭据注销，而不是按原生会话 ID 查找当前登记。
//!
//! `behavior.json` 可延迟或拒绝某一步，用来观察“启动中”“提交中”与失败边界：
//! `workspace_list_delay_ms`、`tab_create_delay_ms`、`agent_start_delay_ms`、`prompt_delay_ms`，
//! 以及布尔值 `fail_workspace_list`、`fail_tab_create`、`fail_agent_start`、`fail_prompt`。
//! `submitted.jsonl` 只记录宿主已接受的输入；`invalid_prompt_response` 在接受后返回非 JSON，
//! 用于区分真实副作用与不可确认的响应，不把调用尝试当成提交效果。
//!
//! 空文本提交与真实 Herdr 一样以 `empty_agent_prompt` 拒绝；拒绝前仍写下调用记录，因为
//! “herdr-bot 尝试提交什么”与“Herdr 是否接受”是两件需要分别观察的事实。
//!
//! 并发用例使用可选的外部屏障：`workspace_list_gate`、`agent_list_gate`（查询阶段）、
//! `tab_create_gate`（匹配 Tab 名称）、`agent_start_gate` 与 `prompt_gate`，各自是
//! `{ "match": 子串, "wait_for_file": 路径, "timeout_ms": 毫秒 }`。调用先写入记录，再在匹配时
//! 等待释放文件出现（或到超时）才返回；`match` 省略或为空表示不筛选，`timeout_ms` 缺省 30 秒。
//! 释放文件由用例创建，因此“一个创建受阻、另一个继续”来自外部进程的可控停顿，不是固定延时。

use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[path = "herdr-fixture/app_transport.rs"]
mod app_transport;

use serde_json::{Value, json};

#[path = "herdr-fixture/chat_app.rs"]
mod chat_app;

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    // Include unsupported commands: a test must see attempted confirmation or
    // other bypasses even when this controlled host does not implement them.
    record("invocations.jsonl", json!({"argv":args}));
    if chat_app::selected() {
        chat_app::dispatch(&args);
        return;
    }
    match args.first().map(String::as_str) {
        Some("workspace") if args.get(1).map(String::as_str) == Some("list") => {
            workspace_list(&args)
        }
        Some("ls" | "status" | "do" | "get" | "server") if app_transport::intercept(&args) => {}
        Some("tab") if args.get(1).map(String::as_str) == Some("create") => tab_create(&args),
        Some("tab") if args.get(1).map(String::as_str) == Some("close") => tab_close(&args),
        Some("agent") if args.get(1).map(String::as_str) == Some("start") => agent_start(&args),
        Some("agent") if args.get(1).map(String::as_str) == Some("prompt") => agent_prompt(&args),
        Some("agent") if args.get(1).map(String::as_str) == Some("get") => agent_get(&args),
        Some("agent") if args.get(1).map(String::as_str) == Some("list") => agent_list(&args),
        Some("agent") if args.get(1).map(String::as_str) == Some("focus") => agent_focus(&args),
        Some("pane") if args.get(1).map(String::as_str) == Some("process-info") => pane_process_info(&args),
        _ => usage(&args),
    }
}

/// 数据目录：优先环境变量，否则使用本可执行文件所在目录（测试复制出的独立副本）。
fn data_dir() -> PathBuf {
    match env::var("HERDR_FIXTURE_DIR") {
        Ok(directory) => PathBuf::from(directory),
        Err(_) => env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from(".")),
    }
}

fn behavior() -> Value {
    fs::read_to_string(data_dir().join("behavior.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| json!({}))
}

fn delay(behavior: &Value, key: &str) {
    let millis = behavior.get(key).and_then(Value::as_u64).unwrap_or(0);
    if millis > 0 {
        thread::sleep(std::time::Duration::from_millis(millis));
    }
}

fn flag(behavior: &Value, key: &str) -> bool {
    behavior.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// 受控屏障：调用匹配 `match` 时，一直等到释放文件出现才返回。
///
/// 记录已经在等待之前写下，所以用例能先看见“这一步已被调用”，再确认另一条创建没有被它挡住。
/// 等到 `timeout_ms` 仍未释放时按超时继续，让用例自己的时限给出失败，而不是让夹具永久挂住。
fn wait_at_gate(behavior: &Value, key: &str, subject: &str) {
    wait_for_gate(&behavior[key], subject);
}

fn wait_for_gate(gate: &Value, subject: &str) {
    if let Some(pattern) = gate.get("match").and_then(Value::as_str) {
        if !pattern.is_empty() && !subject.contains(pattern) {
            return;
        }
    }
    let Some(file) = gate.get("wait_for_file").and_then(Value::as_str) else {
        return;
    };
    let path = PathBuf::from(file);
    let path = if path.is_absolute() {
        path
    } else {
        data_dir().join(path)
    };
    let timeout = gate
        .get("timeout_ms")
        .and_then(Value::as_u64)
        .unwrap_or(30_000);
    let deadline = Instant::now() + Duration::from_millis(timeout);
    while !path.exists() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
}

/// 追加一条外部调用记录；测试只读这个文件，不读 herdr-bot 的进程内状态。
fn record(file: &str, entry: Value) {
    let path = data_dir().join(file);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .expect("打开夹具记录文件");
    // 一次写完整行，避免读取方在轮询时看到半行 JSON。
    let line = format!("{entry}\n");
    file.write_all(line.as_bytes()).expect("写入夹具记录");
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0)
}

fn unique_suffix() -> String {
    let counter = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0);
    format!(
        "{:x}",
        (now ^ counter.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u64::from(process::id())) & 0xff_ffff
    )
}

fn workspace_list(args: &[String]) {
    let behavior = behavior();
    record(
        "calls.jsonl",
        json!({
            "at": now_ms(),
            "kind": "workspace_list",
            "argv": args,
        }),
    );
    delay(&behavior, "workspace_list_delay_ms");
    wait_at_gate(&behavior, "workspace_list_gate", &args.join(" "));
    if flag(&behavior, "fail_workspace_list") {
        fail("workspace_list_failed", "受控夹具拒绝列出 Workspace");
    }

    let workspaces: Value = fs::read_to_string(data_dir().join("workspaces.json"))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(|| json!([]));
    output(json!({
        "id": "cli:workspace:list",
        "result": {
            "type": "workspace_list",
            "workspaces": workspaces,
        },
    }));
}

fn tab_close(args: &[String]) {
    let behavior = behavior();
    let Some(target) = args.get(2) else { usage(args) };
    record("calls.jsonl", json!({"at":now_ms(),"kind":"tab_close","argv":args,"target":target}));
    wait_at_gate(&behavior, "tab_close_gate", target);
    if flag(&behavior, "fail_tab_close") {
        fail("tab_close_failed", "controlled-close-failure");
    }
    if flag(&behavior, "tab_close_confirmation_required") {
        output(json!({"error":{"code":"confirmation_required","message":"closing this tab would close a worktree group"}}));
        return;
    }
    let mut receipt = json!({"target":target});
    let layout_path = data_dir().join("workspaces.json");
    if let Ok(raw) = fs::read_to_string(&layout_path) {
        let mut layout: Vec<Value> = serde_json::from_str(&raw).unwrap();
        for (index, workspace) in layout.iter_mut().enumerate() {
            let Some(tabs) = workspace.get_mut("tabs").and_then(Value::as_array_mut) else { continue; };
            let Some(tab) = tabs.iter().position(|tab| tab["tab_id"] == target.as_str()) else { continue; };
            receipt["terminal"] = tabs.remove(tab)["terminal"].take();
            if tabs.is_empty() {
                let removed = layout.remove(index);
                if removed.pointer("/worktree/is_linked_worktree").and_then(Value::as_bool) == Some(false)
                    && let Some(group) = removed.pointer("/worktree/repo_key").and_then(Value::as_str)
                {
                    layout.retain(|row| row.pointer("/worktree/repo_key").and_then(Value::as_str) != Some(group));
                }
            }
            fs::write(&layout_path, json!(layout).to_string()).unwrap();
            break;
        }
    }
    end_launch(target);
    record("closed.jsonl", receipt);
    output(json!({"result":{"type":"ok"}}));
}

fn tab_create(args: &[String]) {
    let behavior = behavior();
    let workspace = flag_value(args, "--workspace").unwrap_or_default();
    let cwd = flag_value(args, "--cwd").unwrap_or_else(|| behavior.get("default_cwd").and_then(Value::as_str).map(str::to_owned)
        .unwrap_or_else(|| env::current_dir().unwrap().to_string_lossy().into_owned()));
    let label = flag_value(args, "--label").unwrap_or_default();
    record(
        "calls.jsonl",
        json!({
            "at": now_ms(),
            "kind": "tab_create",
            "argv": args,
            "workspace": workspace,
            "cwd": cwd,
            "label": label,
        }),
    );
    delay(&behavior, "tab_create_delay_ms");
    wait_at_gate(&behavior, "tab_create_gate", &label);
    if flag(&behavior, "fail_tab_create") {
        fail("tab_create_failed", "受控夹具拒绝新建 Tab");
    }

    let suffix = unique_suffix();
    let tab_id = format!("{workspace}:t{suffix}");
    let pane_id = format!("{workspace}:p{suffix}");
    if let (Some(launch), Some(target)) = (
        args.iter().find_map(|arg| arg.strip_prefix("HERDR_BOT_LAUNCH_ID=")),
        args.iter().find_map(|arg| arg.strip_prefix("HERDR_BOT_LAUNCH_TARGET_ID=")),
    ) {
        record("tab-launches.jsonl", json!({"pane":pane_id,"launch":launch,"target":target}));
    }
    record(
        "tabs.jsonl",
        json!({
            "at": now_ms(),
            "workspace": workspace,
            "cwd": cwd,
            "label": label,
            "tab_id": tab_id,
            "pane_id": pane_id,
        }),
    );
    output(json!({
        "id": "cli:tab:create",
        "result": {
            "type": "tab_created",
            "tab": {
                "tab_id": tab_id,
                "workspace_id": workspace,
                "number": 1,
                "label": label,
                "focused": false,
                "pane_count": 1,
                "agent_status": "unknown",
            },
            "root_pane": {
                "pane_id": pane_id,
                "tab_id": tab_id,
                "workspace_id": workspace,
                "cwd": cwd,
                "label": Value::Null,
                "agent": Value::Null,
                "agent_status": "unknown",
                "focused": false,
                "revision": 1,
                "state_labels": {},
            },
        },
    }));
}

fn agent_start(args: &[String]) {
    let behavior = behavior();
    let Some(name) = args.get(2).cloned() else {
        usage(args);
    };
    let kind = flag_value(args, "--kind").unwrap_or_default();
    let pane = flag_value(args, "--pane").unwrap_or_default();
    let extra: Vec<String> = match args.iter().position(|arg| arg == "--") {
        Some(index) => args[index + 1..].to_vec(),
        None => Vec::new(),
    };
    record(
        "calls.jsonl",
        json!({
            "at": now_ms(),
            "kind": "agent_start",
            "argv": args,
            "name": name,
            "agent_kind": kind,
            "pane": pane,
            "args": extra,
        }),
    );
    delay(&behavior, "agent_start_delay_ms");
    wait_at_gate(&behavior, "agent_start_gate", &args.join(" "));
    if flag(&behavior, "fail_agent_start") {
        fail("agent_pane_busy", "受控夹具拒绝启动 agent");
    }

    let workspace = pane.split(':').next().unwrap_or_default();
    let tab = read_records("tabs.jsonl").into_iter().find(|tab| tab["pane_id"] == pane).unwrap();
    let mut started = json!({"name":name,"agent":kind,"workspace_id":workspace,"tab_id":tab["tab_id"],"pane_id":pane,"cwd":tab["cwd"],"focused":false});
    if let Some(cwd) = tab["cwd"].as_str().filter(|cwd| std::path::Path::new(cwd).is_dir()) {
        env::set_current_dir(cwd).unwrap();
        started["actual_cwd"] = json!(env::current_dir().unwrap());
    }
    let mut observation = serde_json::Map::new();
    for key in ["native_session", "native_cwd", "foreground_cwd", "launch_pid", "fork_sources", "session_name",
        "native_session_pending_reads", "native_session_delay_ms", "native_session_gate", "fail_agent_get",
        "fail_agent_get_on_read", "agent_kind_pending_reads"] {
        if let Some(value) = behavior.get(key) {
            observation.insert(key.into(), value.clone());
        }
    }
    started["fixture_native"] = Value::Object(observation);
    record("started.jsonl", started.clone());
    // Herdr 0.9.5 returns this structured stderr envelope when its own
    // readiness deadline expires, even though the CLI process itself exited.
    if flag(&behavior, "timeout_agent_start") {
        fail("timeout", "timed out waiting for agent startup");
    }
    match behavior["agent_start_fault"].as_str() {
        Some("not-ready") => fail("agent_not_ready", "agent is blocked during startup"),
        Some("lost-reply") => {
            eprintln!("connection closed after the start was dispatched");
            process::exit(1);
        }
        _ => {}
    }
    let business = extra.windows(2).any(|pair| pair[0] == "--extension" &&
        std::path::Path::new(&pair[1]).components().any(|component| {
            let name = component.as_os_str().to_string_lossy();
            let id = name.trim_end_matches(".ts");
            ["chief-chat", "chief-report", "manager-chat", "node-chat"].iter()
                .any(|role| id == *role || id.strip_prefix(kind.as_str()).and_then(|id| id.strip_prefix('-')) == Some(*role))
        }));
    report_launch(&behavior, &started, business);
    if behavior["agent_start_fault"] == "lost-reply-after-admission" {
        eprintln!("connection closed after the native owner reported admission");
        process::exit(1);
    }
    output(json!({
        "id": "cli:agent:start",
        "result": {
            "type": "agent_started",
            "agent": {
                "terminal_id": pane,
                "name": name,
                "agent": kind,
                "agent_status": "idle",
                "interactive_ready": true,
                "workspace_id": workspace,
                "tab_id": format!("{workspace}:t0"),
                "pane_id": pane,
                "focused": false,
                "revision": 1,
            },
            "argv": extra,
        },
    }));
}

fn read_records(file: &str) -> Vec<Value> {
    fs::read_to_string(data_dir().join(file)).unwrap_or_default().lines()
        .map(|line| serde_json::from_str(line).unwrap()).collect()
}

fn agent_list(args: &[String]) {
    let behavior = behavior();
    record("calls.jsonl", json!({"kind":"agent_list","argv":args}));
    wait_at_gate(&behavior, "agent_list_gate", &args.join(" "));
    if flag(&behavior, "fail_agent_list") { fail("query_failed", "controlled agent query failure"); }
    if flag(&behavior, "invalid_agent_list") { println!("not JSON"); return; }
    if flag(&behavior, "error_agent_list") { output(json!({"error":{"code":"query_failed","message":"query refused"}})); return; }
    output(json!({"result":{"type":"agent_list","agents":behavior.get("agents").cloned().unwrap_or(json!([]))}}));
}

fn agent_focus(args: &[String]) {
    let behavior = behavior();
    record("calls.jsonl", json!({"kind":"agent_focus","argv":args}));
    if flag(&behavior, "fail_agent_focus") { fail("focus_failed", "controlled navigation failure"); }
    let target = args.get(2).cloned().unwrap_or_default();
    let mut agent = behavior.get("agents").and_then(Value::as_array)
        .and_then(|agents| agents.iter().find(|agent| agent["pane_id"] == target)).cloned()
        .or_else(|| read_records("started.jsonl").into_iter().find(|agent| agent["pane_id"] == target))
        .unwrap_or_else(|| fail("unknown_agent", "focus target does not exist"));
    fs::write(data_dir().join("focused.json"), json!(target).to_string()).unwrap();
    // Public agent.focus returns AgentInfo, not a generic ok acknowledgement.
    agent.as_object_mut().unwrap().remove("fixture_native");
    agent["focused"] = json!(!flag(&behavior, "unconfirmed_focus"));
    output(json!({"result":{"type":"agent_info","agent":agent}}));
}

fn native_settings<'a>(settings: &'a Value, defaults: Option<&'a Value>, name: &str) -> impl Fn(&str) -> Option<&'a Value> {
    let overrides = &settings["native_targets"][name];
    let defaults = defaults.unwrap_or(settings);
    move |key| overrides.get(key).or_else(|| defaults.get(key))
}

fn agent_get(args: &[String]) {
    let target = args.get(2).cloned().unwrap_or_default();
    let at = now_ms();
    let pid = process::id();
    record("calls.jsonl", json!({"at":at,"kind":"agent_get","pid":pid,"argv":args,"target":target}));
    let mut read_number = None;
    let mut read_number = || *read_number.get_or_insert_with(|| {
        let mut reads = read_records("calls.jsonl").into_iter()
            .filter(|call| call["kind"] == "agent_get" && call["target"] == target);
        reads.position(|call| call["pid"] == pid && call["at"].as_u64().map(u128::from) == Some(at))
            .expect("find this fixture agent_get invocation") as u64 + 1
    });
    let mut agent = read_records("started.jsonl").into_iter().find(|agent| agent["name"] == target)
        .unwrap_or_else(|| json!({"name": target}));
    let defaults = agent.as_object_mut().unwrap().remove("fixture_native");
    {
        let initial = behavior();
        let setting = native_settings(&initial, defaults.as_ref(), &target);
        if let Some(ms) = setting("native_session_delay_ms").and_then(Value::as_u64).filter(|&ms| ms > 0) {
            thread::sleep(Duration::from_millis(ms));
        }
        if let Some(gate) = setting("native_session_gate") { wait_for_gate(gate, &target); }
        if setting("fail_agent_get").and_then(Value::as_bool) == Some(true)
            || setting("fail_agent_get_on_read").and_then(Value::as_u64).is_some_and(|n| n == read_number())
        {
            fail("agent_get_failed", "受控夹具无法读取精确原生身份");
        }
    }
    // A test can publish a per-target change while this read is held at the gate.
    let settings = behavior();
    let setting = native_settings(&settings, defaults.as_ref(), &target);
    let pending = setting("native_session_pending_reads").and_then(Value::as_u64)
        .is_some_and(|limit| read_number() <= limit);
    agent["agent_session"] = if pending { Value::Null } else { setting("native_session").cloned().unwrap_or(Value::Null) };
    if setting("agent_kind_pending_reads").and_then(Value::as_u64).is_some_and(|limit| read_number() <= limit) {
        agent["agent"] = Value::Null;
    }
    if let Some(cwd) = setting("native_cwd") { agent["cwd"] = cwd.clone(); }
    agent["foreground_cwd"] = setting("foreground_cwd").cloned().unwrap_or_else(|| agent["cwd"].clone());
    output(json!({"result":{"agent":agent}}));
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatRegistration<S = String> {
    session_id: S,
    chat_id: String,
    token: String,
}

#[derive(serde::Deserialize)]
#[serde(tag = "outcome", rename_all = "lowercase", rename_all_fields = "camelCase")]
enum SessionEventResponse {
    Accepted,
    Registered { chat_id: String, token: String },
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeEvent<'a> {
    kind: &'static str,
    session_id: &'a str,
    data: &'a Value,
}

fn launch_endpoint() -> Option<std::net::SocketAddr> {
    let endpoint = fs::read_to_string(data_dir().join("launch_endpoint.txt")).ok()?;
    let peer: std::net::SocketAddr = endpoint.trim().parse().ok()?;
    peer.ip().is_loopback().then_some(peer)
}

fn launch_correlation(pane: &str) -> Option<Value> {
    read_records("tab-launches.jsonl").into_iter().find(|row| row["pane"] == pane)
}

fn post_session_event(
    peer: std::net::SocketAddr,
    event: &impl serde::Serialize,
    credentials: Option<(&str, &str)>,
) -> Option<SessionEventResponse> {
    use std::io::Read;

    let body = serde_json::to_vec(event).expect("serialize fixture session event");
    let mut stream = std::net::TcpStream::connect_timeout(&peer, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(4))).ok()?;
    stream.set_write_timeout(Some(Duration::from_secs(2))).ok()?;
    // HTTP/1.0 with a closed connection keeps the response body unchunked.
    write!(stream, "POST /api/sessions/events HTTP/1.0\r\nHost: {peer}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n", body.len()).ok()?;
    if let Some((chat_id, token)) = credentials {
        write!(stream, "x-herdr-chat-id: {chat_id}\r\nauthorization: Bearer {token}\r\n").ok()?;
    }
    stream.write_all(b"\r\n").ok()?;
    stream.write_all(&body).ok()?;
    let mut response = Vec::new();
    stream.read_to_end(&mut response).ok()?;
    let end = response.windows(4).position(|bytes| bytes == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&response[..end]).ok()?;
    let status: u16 = head.split_ascii_whitespace().nth(1)?.parse().ok()?;
    if !(200..300).contains(&status) { return None; }
    serde_json::from_slice(&response[end + 4..]).ok()
}

fn owner_path(launch_id: &str) -> Option<PathBuf> {
    (!launch_id.is_empty() && launch_id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'))
        .then(|| data_dir().join(format!("chat-owner-{launch_id}.json")))
}

fn write_private_record(path: PathBuf, value: &impl serde::Serialize, append: bool) {
    let mut options = OpenOptions::new();
    if append { options.create(true).append(true); } else { options.create_new(true).write(true); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).expect("open private fixture receipt");
    let mut bytes = serde_json::to_vec(value).expect("serialize private fixture receipt");
    bytes.push(b'\n');
    file.write_all(&bytes).expect("write private fixture receipt");
}

fn report_launch(settings: &Value, agent: &Value, business: bool) {
    if flag(settings, "manual_launch_events") { return; }
    let Some(peer) = launch_endpoint() else { return; };
    let pane = agent["pane_id"].as_str().unwrap();
    let Some(matched) = launch_correlation(pane) else { return; };
    let launch = matched["launch"].as_str().unwrap();
    let target = &matched["target"];
    let setting = native_settings(settings, agent.get("fixture_native"), agent["name"].as_str().unwrap());
    let reference = setting("native_session").unwrap_or(&Value::Null);
    let configured = reference["value"].as_str();
    // An invalid official reference must be rejected by the host observation,
    // not prevented from reaching it by a malformed synthetic event envelope.
    let file = configured.filter(|path| reference["kind"] == "path" && std::path::Path::new(path).is_absolute());
    let id = file.and_then(|file| fs::read_to_string(file).ok())
        .and_then(|text| text.lines().take(2).find_map(|line| {
            let row: Value = serde_json::from_str(line).ok()?;
            (row["type"] == "session").then(|| row["id"].as_str().map(str::to_owned)).flatten()
        }))
        .or_else(|| file.and_then(|file| std::path::Path::new(file).file_stem()?.to_str()?.rsplit_once('_').map(|(_, id)| id.to_owned())))
        .or_else(|| configured.filter(|_| file.is_none()).map(str::to_owned))
        .unwrap_or_else(|| format!("fixture-session-{pane}"));
    let pid = setting("launch_pid").and_then(Value::as_u64).unwrap_or(43127);
    let report = json!({"launchId":launch,"targetId":target,"agentType":agent["agent"],"cwd":agent["cwd"],
        "pid":pid,"sessionFile":file});
    let identity = NativeEvent { kind: "launch_identity", session_id: &id, data: &report };
    if matches!(post_session_event(peer, &identity, None), Some(SessionEventResponse::Accepted)) {
        if settings["agent_start_fault"] == "lost-reply-after-identity" {
            eprintln!("connection closed after native identity accepted by backend");
            process::exit(1);
        }
        let fork_sources = setting("fork_sources").cloned().unwrap_or_else(|| json!([{"kind":"root","sessionId":id}]));
        let mut register = json!({"cwd":agent["cwd"],"agentType":agent["agent"],"sessionFile":file,"pid":pid,"business":business,
            "forkSources":fork_sources,"sessionName":setting("session_name"),"originalWorkspaceId":agent["workspace_id"],"launch":{"launchId":launch,"targetId":target}});
        if let Some(port) = settings.get("input_port") {
            register["inputPort"] = port.clone();
        } else if let Ok(port) = fs::read_to_string(data_dir().join("input_port.txt")) {
            register["inputPort"] = json!(port.trim().parse::<u16>().unwrap());
        }
        let request = NativeEvent { kind: "register", session_id: &id, data: &register };
        if let Some(SessionEventResponse::Registered { chat_id, token }) = post_session_event(peer, &request, None) {
            let registration = ChatRegistration { session_id: &id, chat_id, token };
            let path = owner_path(launch).expect("valid trusted fixture launch ID");
            write_private_record(path, &(&registration, &report), false);
            let mut record = serde_json::to_value(&registration).unwrap();
            record["target"] = agent["name"].clone();
            write_private_record(data_dir().join("chat-registrations.jsonl"), &record, true);
            let idle = json!({"kind":"state","chatId":registration.chat_id,"data":{"value":"idle"}});
            let _ = post_session_event(peer, &idle, Some((&registration.chat_id, &registration.token)));
        }
    }
    // A rejected admission must not hide native readiness diagnostics.
    let _ = post_session_event(peer, &NativeEvent { kind: "launch_ready", session_id: &id, data: &report }, None);
}

fn end_launch(tab: &str) {
    let Some(peer) = launch_endpoint() else { return; };
    let Some(agent) = read_records("started.jsonl").into_iter().find(|agent| agent["tab_id"] == tab) else { return; };
    let Some(launch) = launch_correlation(agent["pane_id"].as_str().unwrap()) else { return; };
    let Some(path) = launch["launch"].as_str().and_then(owner_path) else { return; };
    let Ok(contents) = fs::read(path) else { return; };
    let (registration, report): (ChatRegistration, Value) = serde_json::from_slice(&contents)
        .expect("read private fixture launch owner");
    let _ = post_session_event(peer, &NativeEvent { kind: "launch_ended", session_id: &registration.session_id, data: &report }, None);
    let unregister = json!({"kind":"unregister","chatId":registration.chat_id});
    let _ = post_session_event(peer, &unregister, Some((&registration.chat_id, &registration.token)));
}

fn pane_process_info(args: &[String]) {
    // The installed CLI accepts an explicit --pane selector, not a positional ID.
    // Rejecting unsupported syntax keeps public launch claims from passing only in tests.
    let [_, _, flag, pane] = args else { usage(args) };
    if flag != "--pane" || pane.is_empty() { usage(args); }
    let pane = pane.as_str();
    let started = read_records("started.jsonl").into_iter().find(|agent| agent["pane_id"] == pane);
    let processes = started.map_or_else(Vec::new, |agent| {
        let settings = behavior();
        let setting = native_settings(&settings, agent.get("fixture_native"), agent["name"].as_str().unwrap());
        let pid = setting("foreground_pid").or_else(|| setting("launch_pid")).and_then(Value::as_u64).unwrap_or(43127);
        vec![json!({"pid":pid,"name":agent["agent"],"cwd":agent["cwd"]})]
    });
    output(json!({"result":{"process_info":{"pane_id":pane,"foreground_processes":processes}}}));
}

fn agent_prompt(args: &[String]) {
    let behavior = behavior();
    let Some(target) = args.get(2).cloned() else {
        usage(args);
    };
    let text = args.get(3).cloned().unwrap_or_default();
    record(
        "calls.jsonl",
        json!({
            "at": now_ms(),
            "kind": "agent_prompt",
            "argv": args,
            "target": target,
            "text": text,
        }),
    );
    delay(&behavior, "prompt_delay_ms");
    wait_at_gate(&behavior, "prompt_gate", &text);
    if text.is_empty() {
        // 真实 Herdr 在写入 pane 之前就以 `empty_agent_prompt` 拒绝空文本；受控替身保持同一结果。
        // 调用记录已经写下，因此测试能够证明 herdr-bot 确实尝试过这次提交，而不是跳过它。
        fail("empty_agent_prompt", "agent prompt must not be empty");
    }
    if flag(&behavior, "block_prompt") {
        fail("agent_blocked", behavior["block_reason"].as_str().unwrap_or("controlled modal"));
    }
    if flag(&behavior, "fail_prompt") {
        fail("agent_prompt_failed", "受控夹具拒绝提交初始指示");
    }

    if behavior["prompt_fault"] == "partial-write" {
        record("submitted.jsonl", json!({"target":target,"text":text.split_whitespace().next().unwrap_or_default()}));
        fail("agent_prompt_failed", "terminal disconnected after writing a prefix");
    }

    if flag(&behavior, "consume_named_json") || flag(&behavior, "consume_named_files") {
        if let Some((_, tail)) = text.split_once("[Named file inputs]\n") {
            let section = tail.split_once("[/Named file inputs]").map(|(section, _)| section).unwrap_or(tail);
            let mut files = serde_json::Map::new();
            for line in section.lines() {
                let Some((id, path)) = line.split_once(": ") else { fail("consumer-binding-invalid", "named JSON consumer requires id: path"); };
                let bytes = fs::read(path).unwrap_or_else(|error| fail("consumer-read-failed", &error.to_string()));
                let document: Value = if flag(&behavior, "consume_named_files") {
                    Value::String(String::from_utf8(bytes).unwrap_or_else(|error| fail("consumer-utf8-invalid", &error.to_string())))
                } else {
                    serde_json::from_slice(&bytes).unwrap_or_else(|error| fail("consumer-json-invalid", &error.to_string()))
                };
                files.insert(id.into(), document);
            }
            record("consumed.jsonl", json!({"target":target,"files":files}));
        }
    }
    record("submitted.jsonl", json!({"target":target,"text":text}));
    delay(&behavior, "prompt_response_delay_ms");
    match behavior["prompt_fault"].as_str() {
        Some("disconnect") => {
            eprintln!("connection closed after writing input; no agent_blocked acknowledgement");
            process::exit(1);
        }
        Some("ambiguous-ack") => {
            output(json!({"result":{"type":"agent_prompted","agent":null}}));
            return;
        }
        _ => {}
    }
    // The host consumed the input, but its acknowledgement is unusable. This
    // exercises the real adapter's unknown-result path, not a mocked error.
    if flag(&behavior, "invalid_prompt_response") {
        println!("not JSON");
        return;
    }
    output(json!({
        "id": "cli:agent:prompt",
        "result": {
            "type": "agent_prompted",
            "agent": {
                "terminal_id": target,
                "name": target,
                "agent": "omp",
                "agent_status": "working",
                "interactive_ready": true,
                "workspace_id": target.split(':').next().unwrap_or_default(),
                "tab_id": "fixture:t0",
                "pane_id": target,
                "focused": false,
                "revision": 2,
            },
        },
    }));
}

/// 取 `--flag value` 的值；同名参数取第一次出现。
fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|index| args.get(index + 1).cloned())
}

fn output(value: Value) {
    println!("{value}");
}

fn fail(code: &str, message: &str) -> ! {
    eprintln!(
        "{}",
        json!({
            "id": "cli:fixture",
            "error": { "code": code, "message": message },
        })
    );
    process::exit(1);
}

fn usage(args: &[String]) -> ! {
    // 未预期的命令也记入外部调用记录：测试据此证明失败或超时之后没有额外的
    // 删除、关闭、重建或重发动作，而不是只相信 herdr-bot 自己返回的结果。
    record(
        "calls.jsonl",
        json!({
            "at": now_ms(),
            "kind": "unsupported",
            "argv": args,
        }),
    );
    eprintln!(
        "{}",
        json!({
            "id": "cli:fixture",
            "error": {
                "code": "unsupported_command",
                "message": format!("受控 Herdr 夹具不认识这些参数：{args:?}"),
            },
        })
    );
    process::exit(2);
}
