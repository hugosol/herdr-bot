//! 从 Dock 发起 Agent 的公开接缝（S2 HTTP / S3 Herdr 控制）验收。
//!
//! 期望值来自独立预写的字面样例、真实的临时目录与受控 Herdr 夹具自己写下的调用记录；不调用
//! pi-argonauts 的命名函数生成页面侧期望，也不把受控记录当作真实 Herdr / harness 已验证。真实 Herdr
//! 下的账号、模型与终端行为仍属于人工 H1 覆盖。

#[path = "../common/mod.rs"]
mod common;
mod initial_input;
#[path = "../common/input_receiver.rs"]
mod input_receiver;
mod native_reminders;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::sse::SseConnection;
use common::{
    AgentCredentials, HerdrFixture, HttpResponse, TempDir, TestServer, get_over_tcp, post_json_over_tcp,
    request_json_over_tcp, same_path, wait_until,
};
use serde_json::{Value, json};

const STAGE_DEADLINE: Duration = Duration::from_secs(15);

/// 与交付配置同一形状；Herdr 可执行文件指向受控副本，目标 Workspace 取显式名称。
fn config_with(herdr: &HerdrFixture, storage_dir: &TempDir) -> pi_argonauts::Config {
    let fixtures = common::repo_fixtures_dir();
    let script = fixtures.join("operations").join("success.bat");
    let mut config = common::config(&script, storage_dir.path());
    config.docks.registry_file = storage_dir.path().join("docks.json");
    config.tasks.storage_file = storage_dir.path().join("tasks.json");
    config.agent_host = crate::common::tui(herdr.executable());
    config
}

/// 一个已登记的真实目录；返回登记列表里的 ID。
async fn register(server: &TestServer, path: &Path) -> String {
    let response = post_json_over_tcp(
        server.addr(),
        "/api/docks",
        &json!({ "id": path, "path": path }).to_string(),
    )
    .await;
    assert_eq!(response.status, 200, "登记 Dock 应成功：{}", response.body);
    let body: Value = serde_json::from_str(&response.body).expect("登记响应是 JSON");
    body["docks"]
        .as_array()
        .expect("登记响应必须有 docks")
        .iter()
        .find_map(|dock| {
            let registered = dock["path"].as_str()?;
            same_path(Path::new(registered), path).then(|| dock["id"].as_str().unwrap().to_string())
        })
        .expect("登记响应必须包含刚登记的目录")
}

/// 保存一个 Task 并返回本次保存的完整对象（按请求中的显示名定位，不假设列表里只有一个）。
///
/// 接口按保存顺序返回完整列表；同一用例连续保存同名 Task 时，本次保存的在最后。
async fn save_task(server: &TestServer, task: Value) -> Value {
    let name = task["name"]
        .as_str()
        .expect("测试Task必须有显示名")
        .to_string();
    let response =
        post_json_over_tcp(server.addr(), "/api/tasks", &task.to_string()).await;
    assert_eq!(response.status, 200, "保存Task应成功：{}", response.body);
    let body: Value = serde_json::from_str(&response.body).expect("Task响应是 JSON");
    body["tasks"]
        .as_array()
        .expect("Task响应必须有 tasks")
        .iter()
        .rev()
        .find(|saved| saved["name"] == name)
        .unwrap_or_else(|| panic!("保存响应必须包含刚保存的Task {name}"))
        .clone()
}

/// 经公开读取接口取回一个已保存 Task，作为“实际保存的是什么”的独立观察。
async fn read_task(server: &TestServer, id: &str) -> Value {
    let response = get_over_tcp(server.addr(), &format!("/api/tasks/{id}")).await;
    assert_eq!(
        response.status, 200,
        "读取已保存Task应成功：{}",
        response.body
    );
    let body: Value = serde_json::from_str(&response.body).expect("Task读取响应是 JSON");
    body["task"].clone()
}

async fn preview(server: &TestServer, dock: &str, task_id: &str) -> HttpResponse {
    post_json_over_tcp(
        server.addr(),
        "/api/agents/preview",
        &json!({ "dock": dock, "taskId": task_id }).to_string(),
    )
    .await
}

async fn launch_agent(server: &TestServer, body: Value) -> HttpResponse {
    post_json_over_tcp(server.addr(), "/api/agents", &body.to_string()).await
}

async fn launch_view(server: &TestServer, id: &str) -> Value {
    let response = get_over_tcp(server.addr(), &format!("/api/agents/{id}")).await;
    assert_eq!(
        response.status, 200,
        "创建状态读取应成功：{}",
        response.body
    );
    serde_json::from_str(&response.body).expect("创建状态是 JSON")
}

/// 轮询公开状态直到指定阶段；超时让用例失败并打印最近一次响应。
async fn wait_stage(server: &TestServer, id: &str, expected: &str) -> Value {
    wait_stage_within(server, id, expected, STAGE_DEADLINE).await
}

/// 与 [`wait_stage`] 相同，但允许超时用例给出超过普通阶段时限的等待窗口。
async fn wait_stage_within(
    server: &TestServer,
    id: &str,
    expected: &str,
    window: Duration,
) -> Value {
    let deadline = tokio::time::Instant::now() + window;
    loop {
        let view = launch_view(server, id).await;
        if view["stage"] == expected {
            return view;
        }
        if view["stage"] == "failed" && expected != "failed" {
            panic!("创建在到达 {expected} 之前失败：{view}");
        }
        if tokio::time::Instant::now() >= deadline {
            panic!("创建没有在时限内到达阶段 {expected}，最近状态：{view}");
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn calls_of_kind(herdr: &HerdrFixture, kind: &str) -> Vec<Value> {
    herdr
        .calls()
        .into_iter()
        .filter(|call| call["kind"] == kind)
        .collect()
}

/// 创建控制调用的步骤顺序；独立历史任务的只读 agent_get 不属于创建控制序列。
/// `unsupported` 仍表示 pi-argonauts 尝试了夹具不认识的命令，不能忽略。
fn call_kinds(herdr: &HerdrFixture) -> Vec<String> {
    herdr
        .calls()
        .into_iter()
        .filter_map(|call| call["kind"].as_str().map(str::to_string))
        .filter(|kind| kind != "agent_get")
        .collect()
}

/// 准备一个已登记的真实 Dock 与一个已保存的 Task，供故障矩阵用例复用。
async fn prepare_dock_and_task(server: &TestServer, storage: &TempDir) -> (String, String) {
    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(server, &dock).await;
    let task = save_task(server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识").to_string();
    (dock_path, task_id)
}

/// 经公开预览与发起入口接受一次创建，返回它的生命周期标识。
async fn accept_launch(
    server: &TestServer,
    dock: &str,
    task_id: &str,
    input: &str,
) -> String {
    let preview_response = preview(server, dock, task_id).await;
    assert_eq!(
        preview_response.status, 200,
        "预览应成功：{}",
        preview_response.body
    );
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");
    let response = launch_agent(server, launch_body(dock, task_id, &preview, input)).await;
    assert_eq!(response.status, 202, "创建应被接受：{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    accepted["launchId"].as_str().expect("发起标识").to_string()
}

fn dock_leaf(path: &str) -> String {
    Path::new(path)
        .file_name()
        .expect("Dock 目录必须有末级名称")
        .to_string_lossy()
        .into_owned()
}

/// 预写的 Task 字面样例：默认 model / thinking、无 Skill、固定 prompt 为空。
fn default_task() -> Value {
    json!({
        "name": "审查",
        
        "harness": "omp",
        "model": "default",
        "thinking": "default",
        "skill": null,
        "prompt": "",
    })
}

/// 发起请求沿用预览的名称与短编号。
fn launch_body(dock: &str, task_id: &str, preview: &Value, input: &str) -> Value {
    json!({
        "dock": dock,
        "taskId": task_id,
        "agentNo": preview["agentNo"],
        "input": input,
        "expectedName": preview["name"],
    })
}

/// 预写的多行固定 prompt：内部含 slash 文本，用来确认它不会被再次解析成初始化步骤。
const PREWRITTEN_PROMPT: &str =
    "固定指示第一行\n固定指示第二行：保留 /skill:teach 与 /code-review 字面";

/// 预写的多行用户 input。
const PREWRITTEN_INPUT: &str = "本次任务第一行\n第二行带引号 \"quoted\" 与 & 符号";

/// 无 Skill 时的完整正文：prompt 与 input 以空行分段。
const PREWRITTEN_PLAIN_BODY: &str = "固定指示第一行\n固定指示第二行：保留 /skill:teach 与 /code-review 字面\n\n本次任务第一行\n第二行带引号 \"quoted\" 与 & 符号";

/// 一次初始输入验收使用的独立环境：受控 Herdr、隔离存储、已登记的真实 Dock 与真实 HTTP 服务。
struct InputFixture {
    herdr: HerdrFixture,
    server: TestServer,
    /// 保持隔离存储存活到用例结束；声明在服务之后，确保先停止服务再删除目录。
    _storage: TempDir,
    dock: String,
}

async fn input_fixture(label: &str) -> InputFixture {
    input_fixture_with_local(label, "").await
}

async fn input_fixture_with_local(label: &str, local: &str) -> InputFixture {
    let herdr = HerdrFixture::new(label);
    let storage = TempDir::new(&format!("{label} storage"));
    let config = config_with(&herdr, &storage);
    let config = if local.is_empty() { config } else { common::load_local_config(config, storage.path(), local) };
    let server = TestServer::start(&config).await;
    let directory = storage.path().join("alpha");
    fs::create_dir_all(&directory).expect("创建 dock");
    let dock = register(&server, &directory).await;
    InputFixture {
        herdr,
        server,
        _storage: storage,
        dock,
    }
}

/// 预写的 Task 配置：只改变 Skill 与固定 prompt，其余字段与交付默认值一致。
fn input_task(skill: Option<&str>, prompt: &str) -> Value {
    json!({
        "name": "审查",
        
        "harness": "omp",
        "model": "default",
        "thinking": "default",
        "skill": skill,
        "prompt": prompt,
    })
}

/// 经公开预览与发起入口驱动一次创建，等待到达指定终态。
async fn launch_with(
    inputs: &InputFixture,
    task: Value,
    input: &str,
    expected_stage: &str,
) -> Value {
    let saved = save_task(&inputs.server, task).await;
    let task_id = saved["id"].as_str().expect("Task标识");
    let preview_response = preview(&inputs.server, &inputs.dock, task_id).await;
    assert_eq!(
        preview_response.status, 200,
        "预览应成功：{}",
        preview_response.body
    );
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");
    let response = launch_agent(
        &inputs.server,
        launch_body(&inputs.dock, task_id, &preview, input),
    )
    .await;
    assert_eq!(response.status, 202, "创建应被接受：{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识");
    wait_stage(&inputs.server, id, expected_stage).await
}

#[tokio::test(flavor = "multi_thread")]
async fn config_renders_only_fixed_fields_and_stays_frozen_between_messages() {
    let inputs = input_fixture_with_local("prompt config snapshot", "[core.values]\nrepo = '${core.values.checkout}'\ncheckout = 'D:/first/$literal'\n").await;
    let path = inputs._storage.path().join("config.toml");
    let raw = "repo=${core.values.repo}; escaped=$${missing}";
    let user = "user ${missing} $${core.values.repo}";
    let saved = save_task(&inputs.server, input_task(None, raw)).await;
    assert_eq!(saved["prompt"], raw, "definitions stay raw");
    launch_with(&inputs, input_task(None, raw), user, "succeeded").await;
    fs::write(&path, "[core.values]\nrepo = 'E:/second'\n").unwrap();
    launch_with(&inputs, input_task(None, raw), user, "succeeded").await;
    let prompts = calls_of_kind(&inputs.herdr, "connect_input");
    assert_eq!(prompts.len(), 2);
    let expected = format!("repo=D:/first/$literal; escaped=${{missing}}\n\n{user}");
    for prompt in prompts {
        assert_eq!(common::prompt_body(&prompt), expected);
        let text = prompt["input"].as_str().unwrap();
        assert!(text.contains(&format!("GET http://{}/api/config", inputs.server.addr())));
        assert!(!text.contains(path.to_str().unwrap()));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn config_guidance_requires_a_reference_in_the_raw_task_prompt() {
    let inputs = input_fixture_with_local("conditional prompt config guidance", "[core.roots]\nproject = 'resolved-project'\n").await;
    for (raw, input, expected) in [
        ("/hyper-auto-coding ", "suite-cli-research", "/hyper-auto-coding \n\nsuite-cli-research"),
        ("plain", "${core.roots.project} $${core.roots.project}", "plain\n\n${core.roots.project} $${core.roots.project}"),
        ("$${core.roots.project}", "", "${core.roots.project}"),
        ("${core.roots.project", "", "${core.roots.project"),
        ("$${core.roots.project} ${open", "", "${core.roots.project} ${open"),
    ] {
        launch_with(&inputs, input_task(None, raw), input, "succeeded").await;
        let prompts = calls_of_kind(&inputs.herdr, "connect_input");
        assert_eq!(prompts.last().unwrap()["input"], expected, "raw Task prompt: {raw:?}");
    }
    launch_with(&inputs, input_task(None, "$${missing} ${core.roots.project}"), "", "succeeded").await;
    let prompts = calls_of_kind(&inputs.herdr, "connect_input");
    let prompt = prompts.last().unwrap();
    let project = inputs._storage.path().join("resolved-project");
    assert_eq!(common::prompt_body(prompt), format!("${{missing}} {}", project.display()));
    let text = prompt["input"].as_str().unwrap();
    assert!(text.contains(&format!("GET http://{}/api/config", inputs.server.addr())));
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_dictionary_key_is_savable_but_fails_before_prompt_send() {
    let inputs = input_fixture("prompt dictionary missing key").await;
    let finished = launch_with(&inputs, input_task(None, "${missing-resource}"), "literal ${user}", "failed").await;
    assert_eq!(finished["failure"]["code"], "prompt-dictionary-invalid");
    assert_eq!(finished["inputSubmitted"], false);
    let message = finished["failure"]["message"].as_str().unwrap();
    assert!(message.contains("Task.prompt") && message.contains("missing-resource"));
    assert!(calls_of_kind(&inputs.herdr, "connect_input").is_empty());
}

fn initialize_git(directory: &Path) {
    let status = Command::new("git")
        .arg("init")
        .arg(directory)
        .status()
        .expect("运行 git init");
    assert!(status.success(), "git init 必须成功");
}

#[tokio::test(flavor = "multi_thread")]
async fn creates_from_normal_and_git_docks_in_the_configured_workspace_with_dock_cwd() {
    let herdr = HerdrFixture::new("task launch docks");
    let storage = TempDir::new("task launch storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let normal = storage.path().join("普通 目录 alpha");
    let git = storage.path().join("git worktree beta");
    fs::create_dir_all(&normal).expect("创建普通目录");
    fs::create_dir_all(&git).expect("创建 Git 工作树目录");
    initialize_git(&git);

    let normal_path = register(&server, &normal).await;
    let git_path = register(&server, &git).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");

    // 两个 Dock 各自创建一次；每次从公开预览取得本次名称与短编号。
    for (dock, input) in [
        (normal_path.as_str(), "普通任务：检查登录"),
        (git_path.as_str(), "Git 任务：检查差异"),
    ] {
        let preview = preview(&server, dock, task_id).await;
        assert_eq!(preview.status, 200, "预览应成功：{}", preview.body);
        let preview: Value = serde_json::from_str(&preview.body).expect("预览响应是 JSON");
        let agent_no = preview["agentNo"].as_str().expect("预览必须有 agentNo");
        assert!(
            is_six_lowercase_hex_characters(agent_no),
            "短编号必须是六个小写十六进制字符：{agent_no}"
        );
        let expected_name = format!("[审查] {} · {agent_no}", dock_leaf(dock));
        assert_eq!(
            preview["name"], expected_name,
            "预览名称必须是预写字面样式的实例"
        );

        let response = launch_agent(&server, launch_body(dock, task_id, &preview, input)).await;
        assert_eq!(
            response.status, 202,
            "创建应被接受并返回后端拥有的生命周期：{}",
            response.body
        );
        let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
        assert_eq!(accepted["stage"], "starting");
        assert_eq!(accepted["name"], expected_name);
        assert_eq!(accepted["dock"], dock);
        let id = accepted["launchId"].as_str().expect("发起回执必须有生命周期标识");

        let finished = wait_stage(&server, id, "succeeded").await;
        assert_eq!(finished["name"], expected_name);
        assert_eq!(finished["dock"], dock);
        assert_eq!(finished["inputSubmitted"], true);

        // 外部记录：受控 Herdr 自己写下的 Tab 与调用，不由 pi-argonauts 的响应生成。
        let last_tab = herdr
            .tabs()
            .into_iter()
            .last()
            .expect("受控 Herdr 必须记录新建 Tab");
        assert_eq!(
            last_tab["workspace"], "w-target",
            "必须使用配置名称的目标 Workspace"
        );
        assert_eq!(last_tab["cwd"], dock, "cwd 必须是所选 Dock 的目录");
        assert_eq!(
            last_tab["label"], expected_name,
            "Tab 显示名必须等于预览名称"
        );
        assert!(finished.get("tabId").is_none() && finished.get("paneId").is_none());
        assert_ne!(
            last_tab["tab_id"], agent_no,
            "agentNo 是显示名短编号，不是 Herdr Tab ID"
        );
        assert!(
            expected_name.contains(agent_no),
            "名称必须包含本次短编号：{expected_name}"
        );

        let start = calls_of_kind(&herdr, "agent_start")
            .into_iter()
            .last()
            .expect("必须启动 harness");
        assert_eq!(start["agent_kind"], "omp");
        assert_eq!(start["pane"], last_tab["pane_id"]);
        let args = start["args"].as_array().expect("agent start 的参数是数组");
        assert!(
            !args
                .iter()
                .any(|arg| arg == "--model" || arg == "--thinking"),
            "默认 model / thinking 不传启动覆盖参数：{args:?}"
        );

        assert_eq!(args[0], "--no-extensions", "原生存储选择留给 harness");

        let prompt = calls_of_kind(&herdr, "connect_input")
            .into_iter()
            .last()
            .expect("必须提交初始指示");
        assert_eq!(prompt["target"], start["name"]);
        assert_eq!(common::prompt_body(&prompt), input, "本次 input 必须按字面提交");
    }

    // 当前焦点指向另一个 Workspace；两次创建都只使用配置目标。
    for tab in herdr.tabs() {
        assert_eq!(tab["workspace"], "w-target");
    }
    assert!(
        herdr
            .calls()
            .iter()
            .all(|call| call["kind"] != "workspace_list"
                || call["argv"] == json!(["api", "snapshot"])),
        "Workspace 查询必须是只读快照"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn quick_title_is_literal_and_uses_the_dock_id_instead_of_the_directory() {
    let herdr = HerdrFixture::new("task launch quick title");
    let storage = TempDir::new("task launch quick title storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;
    let dock_dir = storage.path().join("local-folder");
    fs::create_dir_all(&dock_dir).unwrap();
    let dock = "team/projects/review//";
    let registered = post_json_over_tcp(server.addr(), "/api/docks",
        &json!({"id":dock,"path":dock_dir}).to_string()).await;
    assert_eq!(registered.status, 200, "{}", registered.body);
    let saved = save_task(&server, default_task()).await;
    let task_id = saved["id"].as_str().expect("Task标识");
    let response = preview(&server, dock, task_id).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let preview: Value = serde_json::from_str(&response.body).expect("预览 JSON");
    let agent_no = preview["agentNo"].as_str().expect("短编号");
    assert_eq!(preview["dockName"], "review");
    assert_eq!(preview["taskName"], "审查");
    assert!(preview.get("agentNameRule").is_none());
    assert_eq!(preview["harness"], "omp");
    assert_eq!(preview["name"], format!("[审查] review · {agent_no}"));
    let expected = "[审查] review · 修复  {agent.no} / {harness}";
    let mut body = launch_body(dock, task_id, &preview, "检查自定名称");
    body["quickTitle"] = json!("  修复  {agent.no} / {harness}\t");
    body["expectedName"] = json!(expected);
    let response = launch_agent(&server, body).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起 JSON");
    assert_eq!(accepted["name"], expected);
    let finished = wait_stage(
        &server,
        accepted["launchId"].as_str().expect("发起标识"),
        "succeeded",
    )
    .await;
    assert_eq!(finished["name"], expected);
    assert_eq!(herdr.tabs().last().expect("实际 Tab")["label"], expected);
    assert_eq!(read_task(&server, task_id).await, saved);

    assert_eq!(herdr.tabs()[0]["cwd"], json!(dock_dir));
    let prompts = calls_of_kind(&herdr, "connect_input");
    assert_eq!(common::prompt_body(&prompts[0]), "检查自定名称");

    let response = self::preview(&server, dock, task_id).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let next_preview: Value = serde_json::from_str(&response.body).expect("预览 JSON");
    let mut body = launch_body(dock, task_id, &next_preview, "空白标题");
    body["quickTitle"] = json!(" \t ");
    let response = launch_agent(&server, body).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起 JSON");
    let finished = wait_stage(
        &server,
        accepted["launchId"].as_str().expect("发起标识"),
        "succeeded",
    )
    .await;
    let number = next_preview["agentNo"].as_str().unwrap();
    assert_eq!(finished["name"], format!("[审查] review · {number}"));
    let history = get_over_tcp(server.addr(), "/api/agents/history").await;
    let history: Value = serde_json::from_str(&history.body).unwrap();
    let fallback = history["sessions"].as_array().unwrap().iter()
        .find(|agent| agent["agentId"] == finished["agentId"]).unwrap();
    assert!(fallback["records"][0]["launchOptions"]["quickTitle"].is_null());
    assert_eq!(
        herdr.tabs().last().expect("空白标题 Tab")["label"],
        next_preview["name"]
    );
    assert_eq!(read_task(&server, task_id).await, saved);
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_legacy_agent_id_and_invalid_agent_no_before_launch() {
    let fixture = input_fixture("agent number contract").await;
    let task = save_task(&fixture.server, default_task()).await;
    let task_id = task["id"].as_str().unwrap();
    let response = preview(&fixture.server, &fixture.dock, task_id).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let preview: Value = serde_json::from_str(&response.body).unwrap();
    let agent_no = preview["agentNo"].as_str().expect("preview must return agentNo");
    assert!(preview.get("agentId").is_none());

    let dock = &fixture.dock;
    for (body, code) in [
        (
            json!({"dock":dock,"taskId":task_id,"agentId":agent_no}),
            "invalid-request",
        ),
        (
            json!({"dock":dock,"taskId":task_id,"agentId":agent_no,"agentNo":agent_no}),
            "invalid-request",
        ),
        (
            json!({"dock":dock,"taskId":task_id,"agentNo":"A7F3C2"}),
            "agent-no-invalid",
        ),
    ] {
        let response = launch_agent(&fixture.server, body).await;
        assert_eq!(response.status, 400, "{}", response.body);
        let rejected: Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(rejected["code"], code);
    }
    assert!(fixture.herdr.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_multiline_or_stale_quick_titles_before_herdr_side_effects() {
    let herdr = HerdrFixture::new("task launch invalid title");
    let storage = TempDir::new("task launch invalid title storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;
    let (dock, task_id) = prepare_dock_and_task(&server, &storage).await;
    let response = preview(&server, &dock, &task_id).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let preview: Value = serde_json::from_str(&response.body).expect("预览 JSON");
    for (title, status, code) in [
        ("first\nsecond", 400, "invalid-quick-title"),
        ("first\rsecond", 400, "invalid-quick-title"),
        ("changed", 409, "name-preview-stale"),
    ] {
        let mut body = launch_body(&dock, &task_id, &preview, "不可提交");
        body["quickTitle"] = json!(title);
        let response = launch_agent(&server, body).await;
        assert_eq!(response.status, status, "{title:?}: {}", response.body);
        let rejected: Value = serde_json::from_str(&response.body).expect("拒绝 JSON");
        assert_eq!(rejected["code"], code, "{rejected}");
        assert!(
            herdr.calls().is_empty(),
            "拒绝前不能调用 Herdr：{:?}",
            herdr.calls()
        );
        assert!(herdr.tabs().is_empty(), "拒绝不能创建 Tab");
    }
}

fn is_six_lowercase_hex_characters(value: &str) -> bool {
    value.len() == 6
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// 四组显式 harness / model / thinking 的预写样例：选择值与外部启动参数分开写死。
///
/// 期望值来自已确认的产品映射和目标源码能力事实，不由 pi-argonauts 的映射函数生成：
/// - `openai-codex/gpt-6.1-sol`：OMP `thinking.efforts` 为 low/medium/high/xhigh/max；
///   Pi 1.3.0 的 map 为 off:null、minimal..max，`getSupportedThinkingLevels` 因此为
///   minimal/low/medium/high/xhigh/max（不接受 off）。
/// - `deepseek/deepseek-flash`：OMP 为 low/high/max；Pi 的 map 把 minimal/medium 置为 null，
///   因而支持 off/low/high/max。
/// 当前 OMP 与 Pi 1.10.0 的可用思考级别上限为 max。
const EXPLICIT_LAUNCH_CASES: [(&str, &str, &str, [&str; 4]); 6] = [
    ("omp", "gpt-6.3-astra", "max", ["--model", "openai-codex/gpt-6.3-astra", "--thinking", "max"]),
    ("pi", "gpt-6.3-astra", "max", ["--model", "openai-codex/gpt-6.3-astra", "--thinking", "max"]),
    (
        "omp",
        "gpt-6.1-sol",
        "high",
        ["--model", "openai-codex/gpt-6.1-sol", "--thinking", "high"],
    ),
    (
        "omp",
        "deepseek-flash",
        "max",
        ["--model", "deepseek/deepseek-flash", "--thinking", "max"],
    ),
    (
        "pi",
        "gpt-6.1-sol",
        "xhigh",
        ["--model", "openai-codex/gpt-6.1-sol", "--thinking", "xhigh"],
    ),
    (
        "pi",
        "deepseek-flash",
        "low",
        ["--model", "deepseek/deepseek-flash", "--thinking", "low"],
    ),
];

/// 从公开入口保存 Task、独立读回保存值，再创建一次并核对受控 Herdr 写下的外部启动记录。
async fn assert_launch_from_public_entry(
    server: &TestServer,
    herdr: &HerdrFixture,
    dock: &str,
    harness: &str,
    model: &str,
    thinking: &str,
    expected_args: Value,
    input: &str,
    launch_overrides: Option<Value>,
) -> Value {
    let task = json!({
        "name": format!("启动配置 {harness} {model} {thinking}"),
        
        "harness": harness,
        "model": model,
        "thinking": thinking,
        "skill": null,
        "prompt": "",
    });
    let saved = save_task(server, task.clone()).await;
    let task_id = saved["id"].as_str().expect("Task标识").to_string();

    // 公开保存、独立读回与外部启动参数必须一致：先确认后端实际保存的就是这组值。
    let stored = read_task(server, &task_id).await;
    for field in ["name", "harness", "model", "thinking"] {
        assert_eq!(
            stored[field], task[field],
            "已保存Task的 {field} 必须与公开保存值一致"
        );
    }

    let calls_before = herdr.calls().len();
    let preview_response = preview(server, dock, &task_id).await;
    assert_eq!(
        preview_response.status, 200,
        "预览应成功：{}",
        preview_response.body
    );
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");

    let mut body = launch_body(dock, &task_id, &preview, input);
    if let Some(overrides) = launch_overrides {
        body.as_object_mut().unwrap().extend(overrides.as_object().unwrap().clone());
    }
    let response = launch_agent(server, body).await;
    assert_eq!(response.status, 202, "创建应被接受：{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    assert_eq!(accepted["taskId"], task_id, "启动保留来源 Task 身份");
    let id = accepted["launchId"].as_str().expect("发起标识").to_string();

    let finished = wait_stage(server, &id, "succeeded").await;
    assert_eq!(finished["inputSubmitted"], true);

    let calls = herdr.calls();
    let created_calls = calls
        .get(calls_before..)
        .expect("创建前后的外部调用记录必须连续");
    let tail: Vec<&str> = created_calls
        .iter()
        .filter_map(|call| call["kind"].as_str())
        .filter(|kind| *kind != "agent_get")
        .collect();
    assert_eq!(
        tail,
        vec![
            "workspace_list",
            "tab_create",
            "agent_start",
            "connect_input"
        ],
        "一次创建只有一次启动与一次提交；启动参数在提交之前确定，没有启动后切换"
    );

    let start = created_calls
        .iter()
        .find(|call| call["kind"] == "agent_start")
        .expect("必须启动 harness");
    assert_eq!(
        start["agent_kind"], harness,
        "外部启动目标类型必须对应所选 harness"
    );
    let expected = expected_args.as_array().expect("预写样例是数组");
    let args = start["args"].as_array().expect("启动参数是数组");

    assert_eq!(
        &args[..expected.len()],
        expected.as_slice(),
        "启动参数中的模型与 thinking 必须与预写样例一致"
    );
    assert_eq!(args[expected.len()], "--no-extensions", "不得覆盖原生会话配置");
    if harness == "pi" {
        assert!(
            !args.iter().any(|arg| arg == "auto"),
            "Pi 不接收 auto：{}",
            start["args"]
        );
    }

    let prompt = created_calls
        .iter()
        .find(|call| call["kind"] == "connect_input")
        .expect("必须提交初始指示");
    assert_eq!(
        prompt["target"], start["name"],
        "初始指示必须提交给本次启动的 harness"
    );
    assert_eq!(common::prompt_body(&prompt), input, "初始指示按字面提交一次");
    assert_eq!(read_task(server, &task_id).await, stored, "启动不修改保存的 Task");
    finished
}

/// P14 / P16 / P17：公开入口保存的 omp / pi 与显式模型，在受控 Herdr 的外部启动记录中
/// 使用完整 provider / model 与适用的 thinking 原生参数；Pi 的级别不含 auto。
#[tokio::test(flavor = "multi_thread")]
async fn explicit_harnesses_and_models_reach_herdr_as_native_launch_arguments() {
    let herdr = HerdrFixture::new("task launch explicit");
    let storage = TempDir::new("task launch explicit storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;

    for (index, (harness, model, thinking, expected_args)) in EXPLICIT_LAUNCH_CASES.iter().enumerate()
    {
        let input = format!("显式组合 {index}：{harness}/{model}/{thinking}");
        assert_launch_from_public_entry(
            &server,
            &herdr,
            &dock_path,
            harness,
            model,
            thinking,
            json!(expected_args),
            &input,
            None,
        )
        .await;
    }
}

/// P14 / P18：默认 model 的启动不传 model 与 thinking 覆盖；显式模型搭配默认 thinking 时
/// 只传 model。两个 harness 都从公开发起入口观察实际外部参数。
#[tokio::test(flavor = "multi_thread")]
async fn defaulted_model_and_thinking_are_absent_from_native_launch_arguments() {
    let herdr = HerdrFixture::new("task launch defaults");
    let storage = TempDir::new("task launch defaults storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;

    let cases = [
        ("omp", "default", "default", json!([])),
        ("pi", "default", "default", json!([])),
        (
            "omp",
            "gpt-6.1-sol",
            "default",
            json!(["--model", "openai-codex/gpt-6.1-sol"]),
        ),
        (
            "pi",
            "deepseek-flash",
            "default",
            json!(["--model", "deepseek/deepseek-flash"]),
        ),
    ];

    for (index, (harness, model, thinking, expected_args)) in cases.into_iter().enumerate() {
        let input = format!("默认组合 {index}：{harness}/{model}/{thinking}");
        assert_launch_from_public_entry(
            &server,
            &herdr,
            &dock_path,
            harness,
            model,
            thinking,
            expected_args,
            &input,
            None,
        )
        .await;
    }
}

/// Per-launch values reach native startup without editing the source Task; each omitted
/// field independently retains its Task value, while explicit default suppresses flags.
#[tokio::test(flavor = "multi_thread")]
async fn per_launch_model_and_thinking_override_native_arguments_without_saving() {
    let herdr = HerdrFixture::new("agent launch overrides");
    let storage = TempDir::new("agent launch overrides storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;
    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let cases = [
        (json!({"model": "deepseek-flash", "thinking": "max"}),
         json!(["--model", "deepseek/deepseek-flash", "--thinking", "max"])),
        (json!({"model": "deepseek-flash"}),
         json!(["--model", "deepseek/deepseek-flash", "--thinking", "high"])),
        (json!({"thinking": "xhigh"}),
         json!(["--model", "openai-codex/gpt-6.1-sol", "--thinking", "xhigh"])),
        (json!({"thinking": "default"}),
         json!(["--model", "openai-codex/gpt-6.1-sol"])),
        (json!({"model": "default", "thinking": "default"}), json!([])),
    ];
    for harness in ["omp", "pi"] {
        for (overrides, expected_args) in &cases {
            assert_launch_from_public_entry(
                &server,
                &herdr,
                &dock_path,
                harness,
                "gpt-6.1-sol",
                "high",
                expected_args.clone(),
                "launch-only override",
                Some(overrides.clone()),
            ).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn invalid_launch_overrides_are_rejected_before_side_effects_without_saving() {
    let herdr = HerdrFixture::new("invalid agent launch overrides");
    let storage = TempDir::new("invalid agent launch overrides storage");
    let config = config_with(&herdr, &storage);
    let server = TestServer::start(&config).await;
    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    for harness in ["omp", "pi"] {
        let mut task = default_task();
        task["harness"] = json!(harness);
        task["model"] = json!("gpt-6.1-sol");
        task["thinking"] = json!("xhigh");
        let saved = save_task(&server, task).await;
        let task_id = saved["id"].as_str().expect("Task标识");
        let persisted = fs::read(&config.tasks.storage_file).expect("读取保存文件");
        let preview_response = preview(&server, &dock_path, task_id).await;
        assert_eq!(preview_response.status, 200, "{}", preview_response.body);
        let preview: Value = serde_json::from_str(&preview_response.body).unwrap();
        let cases = [
            (json!({"model": "default"}), "task-thinking-requires-default-model"),
            (json!({"model": "deepseek-flash"}), "task-thinking-unsupported"),
            (json!({"model": "missing-model"}), "task-model-invalid"),
            (json!({"model": "missing-model", "sendInitialMessage": false}), "task-model-invalid"),
            (json!({"thinking": "missing-thinking"}), "task-thinking-invalid"),
            (json!({"model": ""}), "task-model-invalid"),
            (json!({"thinking": ""}), "task-thinking-invalid"),
            (json!({"skill": "missing-skill"}), "task-skill-invalid"),
            (json!({"skill": ""}), "task-skill-invalid"),
        ];
        for (overrides, code) in cases {
            let mut body = launch_body(&dock_path, task_id, &preview, "must not submit");
            body.as_object_mut().unwrap().extend(overrides.as_object().unwrap().clone());
            let response = launch_agent(&server, body).await;
            assert_eq!(response.status, 400, "{}", response.body);
            let rejected: Value = serde_json::from_str(&response.body).unwrap();
            assert_eq!(rejected["code"], code);
            assert!(herdr.calls().is_empty(), "invalid launch must not call Herdr");
            assert_eq!(fs::read(&config.tasks.storage_file).unwrap(), persisted);
            assert_eq!(read_task(&server, task_id).await, saved);
        }
    }
}

// S1/P6/P7/P22/P49: a forced default would put the current launch in the
// wrong native container; opening a TUI-only file would prevent App launch.
// Compare actual App/core launch and send records, not only the HTTP reply.
#[tokio::test(flavor = "multi_thread")]
async fn app_launch_places_only_after_a_valid_inventory_and_ignores_legacy_terminal_labels() {
    let default = json!({"id":"space-default","name":"bot-playground","tabs":[]});
    for (scenario, spaces, expected) in [
        ("legacy-unlabelled", json!([
            {"id":"space-current","name":"alpha","tabs":[{"id":"legacy-tab","terminals":[{"pane":"legacy-pane","terminal":"legacy-terminal"}]}]},
            default.clone()
        ]), Ok("space-current")),
        ("confirmed-missing", json!([default.clone()]), Ok("space-default")),
        ("base36-terminal", json!([{"id":"space-current","name":"alpha","tabs":[]},default.clone()]), Ok("space-current")),
        ("malformed", json!([{"id":"missing-name","tabs":[]},default.clone()]), Err(("workspace-query-failed", "无法查询"))),
        ("ambiguous", json!([
            {"id":"space-first","name":"alpha","tabs":[]},
            {"id":"space-second","name":"alpha","tabs":[]},default.clone()
        ]), Err(("workspace-ambiguous", "alpha"))),
        ("remote", json!([
            {"id":"space-current","name":"alpha","machine":"remote","tabs":[]},default.clone()
        ]), Err(("workspace-not-local", "alpha"))),
        ("unconfirmed-machine", json!([
            {"id":"space-current","name":"alpha","machine":{},"tabs":[]},default.clone()
        ]), Err(("workspace-unavailable", "alpha"))),
        ("default-missing", json!([]), Err(("workspace-not-found",
            "找不到名为「bot-playground」的 Herdr App Space。请先创建该 Space，或修改默认 Space 配置后重试。"))),
        ("query-refused", json!([default.clone()]), Err(("workspace-query-failed", "无法查询"))),
    ] {
        let host = HerdrFixture::new(scenario);
        fs::write(host.path().join("agent-app-mode"), "").unwrap();
        host.set_behavior(json!({"app_spaces":spaces,"fail_app_ls":scenario == "query-refused","app_terminal":if scenario == "base36-terminal" {"ta"} else {"t1"}}));
        let storage = TempDir::new("App placement storage");
        let mut config = config_with(&host, &storage);
        config.agent_host = crate::common::official_host("app", "bot-playground", host.executable(), host.executable());
        let server = TestServer::start(&config).await;
        let cwd = storage.path().join("alpha");
        fs::create_dir(&cwd).unwrap();
        let dock = register(&server, &cwd).await;
        let task = save_task(&server, default_task()).await;
        let preview: Value = serde_json::from_str(&preview(&server, &dock, task["id"].as_str().unwrap()).await.body).unwrap();
        let request = launch_body(&dock, task["id"].as_str().unwrap(), &preview, "Placement business input");
        let response = launch_agent(&server, request).await;
        assert_eq!(response.status, 202, "{scenario}: {}", response.body);
        let accepted: Value = serde_json::from_str(&response.body).unwrap();
        let id = accepted["launchId"].as_str().unwrap();
        let space = match expected {
            Ok(space) => space,
            Err((code, diagnostic)) => {
                let failed = wait_stage(&server, id, "failed").await;
                let failure = &failed["failure"];
                assert_eq!(failure["stage"], "workspace", "{scenario}: {failed}");
                assert_eq!(failure["code"], code, "{scenario}: {failed}");
                let message = failure["message"].as_str().unwrap();
                assert!(message.contains("Herdr App Space") && message.contains(diagnostic), "{scenario}: {message}");
                if code == "workspace-ambiguous" { assert!(message.contains("重名"), "{message}"); }
                assert_eq!(failed["harnessStartOutcome"], "not_started");
                assert_eq!(failed["inputSubmitted"], false);
                assert_eq!(common::read_json_lines(&host.path().join("invocations.jsonl")), [json!({"argv":["ls"]})], "{scenario}");
                assert!(common::read_json_lines(&host.path().join("app-tabs.jsonl")).is_empty(), "{scenario}");
                assert!(calls_of_kind(&host, "core_send").is_empty());
                continue;
            }
        };
        wait_stage(&server, id, "initializing").await;
        let tab = &common::read_json_lines(&host.path().join("app-tabs.jsonl"))[0];
        assert_eq!(tab["space"], space);
        let mut report = json!({"kind":"launch_identity", "sessionId":"placement-native", "data":{
            "launchId":tab["request"]["env"]["PI_ARGONAUTS_LAUNCH_ID"], "harness":"omp", "cwd":cwd, "pid":tab["request"]["pid"],
        }});
        let response = post_json_over_tcp(server.addr(), "/api/sessions/events", &report.to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let registration = host.register_input(server.addr(), "placement-native", &report["data"]).await;
        report["kind"] = json!("launch_ready");
        let response = post_json_over_tcp(server.addr(), "/api/sessions/events", &report.to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let succeeded = wait_stage(&server, id, "succeeded").await;
        assert_eq!(succeeded["agentId"], registration.agent_id);
        assert!(succeeded.get("workspace").is_none());
        let sent = calls_of_kind(&host, "connect_input");
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["sessionId"], "placement-native");
        assert_eq!(sent[0]["input"], "Placement business input");
        assert!(calls_of_kind(&host, "core_send").is_empty());
    }
}

#[tokio::test]
async fn app_rejects_conflicting_launch_binding_without_submitting_input() {
    for fault in ["wrong_app_binding_nonce", "wrong_app_binding_terminal"] {
        let host = HerdrFixture::new(fault);
        fs::write(host.path().join("agent-app-mode"), "").unwrap();
        host.set_behavior(json!({fault:true}));
        let storage = TempDir::new("App binding refusal storage");
        let mut config = config_with(&host, &storage);
        config.agent_host = crate::common::official_host("app", "bot-playground", host.executable(), host.executable());
        let server = TestServer::start(&config).await;
        let cwd = storage.path().join("alpha");
        fs::create_dir(&cwd).unwrap();
        let dock = register(&server, &cwd).await;
        let task = save_task(&server, default_task()).await;
        let id = accept_launch(&server, &dock, task["id"].as_str().unwrap(), "Must not submit").await;
        if fault == "wrong_app_binding_terminal" {
            wait_stage(&server, &id, "initializing").await;
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(31)).await;
            tokio::time::resume();
        }
        let failed = wait_stage(&server, &id, "failed").await;
        assert_eq!(failed["failure"]["stage"], "start", "{fault}: {failed}");
        assert_eq!(failed["inputSubmitted"], false);
        assert_eq!(common::read_json_lines(&host.path().join("app-tabs.jsonl")).len(), 1);
        assert!(calls_of_kind(&host, "core_send").is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ah07_app_launch_uses_task_environment_and_selected_terminal_without_tui_files() {
    let host = HerdrFixture::new("app task terminal fixture");
    fs::write(host.path().join("agent-app-mode"), "").unwrap();
    let storage = TempDir::new("app task launch storage");
    let mut config = config_with(&host, &storage);
    config.agent_host = crate::common::official_host("app", "bot-playground", host.executable(), host.executable());
    let mut catalog: toml::Value = toml::from_str(&fs::read_to_string(&config.tasks.metadata_file).unwrap()).unwrap();
    for entry in catalog["extensions"].as_array_mut().unwrap() {
        if matches!(entry["id"].as_str(), Some("omp-herdr-agent-state" | "pi-herdr-agent-state")) {
            entry["entrypoint"] = toml::Value::String("not-installed-tui-state.ts".into());
        }
    }
    config.tasks.metadata_file = storage.path().join("task-options.toml");
    fs::write(&config.tasks.metadata_file, toml::to_string(&catalog).unwrap()).unwrap();
    config.suites.directory = storage.path().join("suites");
    config.suites.generated_directory = storage.path().join("generated-suites");
    let omp = common::write_suite(&config.suites.directory, "paired-omp", json!({
        "name":"Paired","harness":"omp","extensions":["omp-test-suite.ts"]
    }));
    let pi = common::write_suite(&config.suites.directory, "paired-pi", json!({
        "name":"Paired","harness":"pi","extensions":["pi-test-suite.ts"],
        "skills":["selected Pi skill"],"prompts":["pi-fixture-prompt.md"],"codemode":"only"
    }));
    fs::write(omp.join("mcp.json"), r#"{"mcpServers":{"omp-fixture":{"command":"./controlled-omp","args":["./literal"]}}}"#).unwrap();
    fs::write(pi.join("mcp.json"), r#"{"mcpServers":{"pi-fixture":{"command":"controlled-pi","cwd":"work"}}}"#).unwrap();
    let pi_skill = pi.join("selected Pi skill");
    fs::create_dir(&pi_skill).unwrap();
    fs::write(pi_skill.join("SKILL.md"), "---\nname: selected-pi\ndescription: A selected native skill\n---\nSkill body\n").unwrap();
    let pi_prompt = pi.join("pi-fixture-prompt.md");
    fs::write(&pi_prompt, "A Pi prompt template; do not expand automatically.\n").unwrap();
    fs::write(omp.join("omp-test-suite.ts"), "// owned resource").unwrap();
    fs::write(pi.join("pi-test-suite.ts"), "// owned resource").unwrap();
    let server = TestServer::start(&config).await;
    let dir = storage.path().join("alpha");
    fs::create_dir(&dir).unwrap();
    let dock = register(&server, &dir).await;
    for (index, (harness, thinking, space, package)) in [
        ("omp", "high", "space-current", &omp),
        ("pi", "xhigh", "space-current", &pi),
    ].into_iter().enumerate() {
        let task = save_task(&server, json!({"name":format!("App {harness}"),"harness":harness,
            "model":"gpt-6.1-sol","thinking":thinking,"suite":format!("paired-{harness}"),"skill":"teach","prompt":"Literal {unknown}"})).await;
        let task_id = task["id"].as_str().unwrap();
        let preview = serde_json::from_str(&preview(&server, &dock, task_id).await.body).unwrap();
        let mut request = launch_body(&dock, task_id, &preview, "User body\nsecond line");
        request["skillArgs"] = json!(r#"--file "two words" 参数"#);
        let accepted = launch_agent(&server, request).await;
        assert_eq!(accepted.status, 202, "{}", accepted.body);
        let accepted: Value = serde_json::from_str(&accepted.body).unwrap();
        let id = accepted["launchId"].as_str().unwrap();
        let at_init = wait_stage(&server, id, "initializing").await;
        let tabs = common::read_json_lines(&host.path().join("app-tabs.jsonl"));
        assert_eq!(tabs.len(), index + 1);
        let tab = &tabs[index];
        assert_eq!(tab["space"], space);
        assert_eq!(tab["options"]["folder"], json!(dir));
        assert!(tab["options"].get("task").is_none());
        let argv = tab["request"]["args"].as_array().unwrap();
        assert!(argv[0].as_str().unwrap().contains(if harness == "pi" { "@earendil-works" } else { "@oh-my-pi" }));
        assert_eq!(&argv[1..5], &[json!("--model"), json!("openai-codex/gpt-6.1-sol"), json!("--thinking"), json!(thinking)]);
        assert!(argv.contains(&json!("--no-skills")));
        let suite_arg = [json!("--extension"), json!(package.join(format!("{harness}-test-suite.ts")))];
        assert!(argv.windows(2).any(|pair| pair == suite_arg), "{argv:?}");
        let generated = config.suites.generated_directory.join(format!("paired-{harness}"));
        if harness == "pi" {
            let config = argv.windows(2).find(|pair| pair[0] == "--pi-suite-config").unwrap();
            let manifest = Path::new(config[1].as_str().unwrap());
            assert!(manifest.starts_with(&generated) && manifest.ends_with("pi-suite.json"), "{argv:?}");
            assert!(argv.contains(&json!("--no-prompt-templates")));
            let skill_arg = [json!("--skill"), json!(pi_skill)];
            let prompt_arg = [json!("--prompt-template"), json!(pi_prompt)];
            assert!(argv.windows(2).any(|pair| pair == skill_arg));
            assert!(argv.windows(2).any(|pair| pair == prompt_arg));
            let delivered: Value = serde_json::from_slice(&fs::read(manifest).unwrap()).unwrap();
            assert_eq!(delivered, json!({"version":1,"codemode":"only","mcpServers":{
                "pi-fixture":{"command":"controlled-pi", "cwd":pi.join("work")}
            }}));
        } else {
            assert!(!argv.contains(&json!("--skill")));
            assert!(!argv.contains(&json!("--prompt-template")));
            assert!(!argv.contains(&json!("--config")));
            let mcp_dir = argv.windows(2).filter(|pair| pair[0] == "--extension")
                .map(|pair| Path::new(pair[1].as_str().unwrap()))
                .find(|path| path.starts_with(&generated) && path.ends_with("mcp"))
                .unwrap_or_else(|| panic!("missing generated MCP package: {argv:?}"));
            let delivered: Value = serde_json::from_slice(&fs::read(mcp_dir.join(".mcp.json")).unwrap()).unwrap();
            assert_eq!(delivered, json!({"mcpServers":{
                "omp-fixture":{"command":omp.join("controlled-omp"), "args":["./literal"]}
            }}));
        }
        let paths = argv[1..].iter().filter_map(Value::as_str).filter_map(|s| Path::new(s).file_name()?.to_str()).collect::<Vec<_>>();
        let connect_argo = format!("{harness}-connect-argo.ts");
        assert_eq!(paths.iter().filter(|name| **name == connect_argo.as_str()).count(), 1, "{paths:?}");
        assert!(paths.contains(&format!("{harness}-model-cost.ts").as_str()), "{paths:?}");
        assert!(!paths.iter().any(|name| name.contains("herdr-agent-state") || name.contains("not-installed")));
        let session = format!("app-native-{harness}");
        let data = json!({"launchId":tab["request"]["env"]["PI_ARGONAUTS_LAUNCH_ID"],"harness":harness,"cwd":dir,"pid":tab["request"]["pid"]});
        let report = |kind: &str| json!({"kind":kind,"sessionId":session,"data":data});
        if harness == "omp" {
            for kind in ["launch_ready", "launch_ready"] {
                assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &report(kind).to_string()).await.status, 200);
            }
            assert!(calls_of_kind(&host, "core_send").is_empty());
        } else {
            let stale = json!({"kind":"launch_ready","sessionId":"previous-pi-session","data":data}).to_string();
            assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &stale).await.status, 200);
        }
        let identity = report("launch_identity");
        if harness == "pi" {
            assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &identity.to_string()).await.status, 200);
        }
        let mut receiver = input_receiver::Receiver::start().await;
        let registration = AgentCredentials::register(server.addr(), &session, json!({
            "cwd":dir, "harness":harness, "pid":tab["request"]["pid"], "inputPort":receiver.port(),
            "launch":{"launchId":tab["request"]["env"]["PI_ARGONAUTS_LAUNCH_ID"]},
        })).await;
        assert_eq!(registration.event(server.addr(), "heartbeat", None).await.status, 200);
        let mut expected = at_init;
        expected["progress"]["registered"] = json!(true);
        expected["progress"]["inputReady"] = json!(harness == "omp");
        if harness == "pi" {
            tokio::time::timeout(Duration::from_secs(3), async {
                while launch_view(&server, id).await["agentId"] != registration.agent_id {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }).await.expect("admission is visible while native readiness is still withheld");
            expected["agentId"] = json!(registration.agent_id);
            expected["progress"]["nativeIdentity"] = json!(true);
            expected["progress"]["admitted"] = json!(true);
        }
        assert_eq!(launch_view(&server, id).await, expected);
        receiver.assert_empty();
        let last_gate = if harness == "omp" { identity } else { report("launch_ready") };
        let response = post_json_over_tcp(server.addr(), "/api/sessions/events", &last_gate.to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
        let request = receiver.next().await.accept(&registration);
        assert_eq!(request["sessionId"], session);
        assert_eq!(request["input"], json!({"name":"teach", "args":r#"--file "two words" 参数"#, "instructions":"Literal {unknown}\n\nUser body\nsecond line"}));
        let result = wait_stage(&server, id, "succeeded").await;
        assert_eq!(result["agentId"], registration.agent_id);
        assert_eq!(result["inputSubmitted"], true);
        let history: Value = serde_json::from_str(&get_over_tcp(server.addr(), "/api/agents/history").await.body).unwrap();
        let saved = history["sessions"].as_array().unwrap().iter().find(|item| item["agentId"] == registration.agent_id).unwrap();
        assert_eq!(saved["records"][0]["launchOptions"]["skillArgs"], r#"--file "two words" 参数"#);
        let invocation_log = host.path().join("invocations.jsonl");
        let before_ready_replay = fs::read(&invocation_log).unwrap();
        let replay = post_json_over_tcp(server.addr(), "/api/sessions/events", &report("launch_ready").to_string()).await;
        assert!(matches!(replay.status, 200 | 409), "{}", replay.body);
        assert_eq!(fs::read(invocation_log).unwrap(), before_ready_replay, "replaying ready is not a native reminder");
        receiver.assert_empty();
        assert!(calls_of_kind(&host, "core_send").is_empty());
        assert!(calls_of_kind(&host, "agent_prompt").is_empty());
        native_reminders::assert_panel_state_has_no_host_action(&server, &host, &session, &registration).await;
    }
}

// S1: public Agent HTTP, production session events, and recorded terminal input.
// P19–P22/P50: native identity and readiness do not authorize input without
// trusted Agent registration and an authenticated acknowledgment for the same launch.
#[tokio::test(flavor = "multi_thread")]
async fn ah07_session_identity_fork_groups_initial_input_requires_the_current_launch_ready_and_is_sent_once() {
    assert_current_launch_ready(false).await;
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test(flavor = "multi_thread")]
async fn tui_launch_accepts_a_native_agent_below_the_foreground_launcher() {
    assert_current_launch_ready(true).await;
}

// P20 (S2/S3): reuse even the PID and native ID. A late first launch or an
// end for another file must not release, complete or cancel the second input.
#[tokio::test]
async fn timed_out_launch_cannot_authorize_or_end_a_new_launch_of_the_same_session() {
    let host = HerdrFixture::new("same native twice");
    let storage = TempDir::new("separate launch lifetimes");
    let cwd = storage.path().join("alpha");
    let session = "same-native";
    host.set_behavior(json!({"manual_launch_events":true,"native_session":{
        "source":"herdr:omp","agent":"omp","kind":"id","value":session
    }}));
    let server = TestServer::start(&config_with(&host, &storage)).await;
    let addr = server.addr();
    let (dock, task) = prepare_dock_and_task(&server, &storage).await;
    let correlation = || {
        let mut launch = common::read_json_lines(&host.path().join("tab-launches.jsonl")).pop().unwrap();
        launch["pid"] = common::read_json_lines(&host.path().join("started.jsonl")).pop().unwrap()["pid"].clone();
        launch
    };
    let event = |round: &Value, kind: &str, file: Option<&Path>| {
        let launch = json!({"launchId":round["launch"]});
        let mut data = if kind == "register" {
            json!({"launch":launch,"forkSources":[{"kind":"root","sessionId":session}]})
        } else { launch };
        data["harness"] = json!("omp");
        data["cwd"] = json!(cwd);
        data["pid"] = round["pid"].clone();
        data["sessionFile"] = json!(file);
        let body = json!({"kind":kind,"sessionId":session,"data":data}).to_string();
        async move { post_json_over_tcp(addr, "/api/sessions/events", &body).await }
    };
    let first = accept_launch(&server, &dock, &task, "expired").await;
    wait_stage(&server, &first, "initializing").await;
    let old = correlation();
    // P60: even a matching legacy pair must not identify or admit this live owner.
    for kind in ["launch_identity", "launch_ready", "launch_ended", "register"] {
        for wire in [json!({"launchId":old["launch"],"targetId":old["launch"]}),
                     json!({"targetId":old["launch"]}), json!({})] {
            let mut data = if kind == "register" { json!({"launch":wire}) } else { wire };
            data["harness"] = json!("omp");
            data["cwd"] = json!(cwd);
            data["pid"] = old["pid"].clone();
            let body = json!({"kind":kind,"sessionId":session,"data":data});
            let rejected = post_json_over_tcp(addr, "/api/sessions/events", &body.to_string()).await;
            assert_eq!(rejected.status, 400, "{body}");
        }
    }
    assert_eq!(event(&old, "launch_identity", None).await.status, 200);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    let expired = wait_stage(&server, &first, "failed").await;
    assert_eq!(expired["harnessStartOutcome"], "started");
    assert_eq!(expired["inputOutcome"], "not-submitted");

    let second = accept_launch(&server, &dock, &task, "current only").await;
    wait_stage(&server, &second, "initializing").await;
    let current = correlation();
    assert_ne!(current["launch"], old["launch"]);
    assert_eq!(event(&current, "launch_ready", None).await.status, 200);
    for kind in ["register", "launch_identity", "launch_ready"] {
        assert_eq!(event(&old, kind, None).await.status, 409, "{kind}");
    }
    assert_eq!(event(&old, "launch_ended", None).await.status, 200);
    let report = json!({"launchId":current["launch"],
        "cwd":cwd, "harness":"omp", "pid":current["pid"]});
    let registration = host.register_input(addr, session, &report).await;
    assert_eq!(launch_view(&server, &second).await["stage"], "initializing");
    assert!(calls_of_kind(&host, "connect_input").is_empty());
    assert_eq!(event(&current, "launch_ended", Some(&cwd.join("unrelated.jsonl"))).await.status, 409);
    assert_eq!(event(&current, "launch_identity", None).await.status, 200);
    let completed = wait_stage(&server, &second, "succeeded").await;
    assert_eq!(completed["agentId"], registration.agent_id);
    let sent = calls_of_kind(&host, "connect_input");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["input"], "current only");
    assert_eq!(launch_view(&server, &first).await, expired);
}

#[tokio::test]
async fn admission_without_ready_does_not_finish_start_only_or_empty_launch() {
    for send in [false, true] {
        let f = input_fixture("readiness without delivery").await;
        f.herdr.set_behavior(json!({"manual_launch_events": true}));
        let task = save_task(&f.server, default_task()).await;
        let task_id = task["id"].as_str().unwrap();
        let preview = preview(&f.server, &f.dock, task_id).await;
        let mut body = launch_body(&f.dock, task_id, &serde_json::from_str(&preview.body).unwrap(), "");
        body["sendInitialMessage"] = json!(send);
        let response = launch_agent(&f.server, body).await;
        assert_eq!(response.status, 202, "{}", response.body);
        let accepted: Value = serde_json::from_str(&response.body).unwrap();
        let id = accepted["launchId"].as_str().unwrap();
        let init = wait_stage(&f.server, id, "initializing").await;
        let cwd = init["dock"].as_str().unwrap();
        let native = "no-delivery";
        let report = |kind| common::report_launch(&f.server, &f.herdr, "omp", cwd, native, None, kind);
        assert_eq!(report("launch_identity").await.status, 200);
        let launch = &common::read_json_lines(&f.herdr.path().join("tab-launches.jsonl"))[0]["launch"];
        let pid = &common::read_json_lines(&f.herdr.path().join("started.jsonl"))[0]["pid"];
        let data = json!({"launchId":launch,"harness":"omp","cwd":cwd,"pid":pid});
        let agent = f.herdr.register_input(f.server.addr(), native, &data).await;
        let pending = tokio::time::timeout(STAGE_DEADLINE, async {
            loop {
                let view = launch_view(&f.server, id).await;
                if view["progress"]["admitted"] == true { break view; }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }).await.expect("admission before readiness");
        assert_eq!(pending["stage"], "initializing");
        assert_eq!(pending["progress"]["registered"], true);
        assert_eq!(pending["progress"]["inputReady"], false);
        assert_eq!(report("launch_ready").await.status, 200);
        let done = wait_stage(&f.server, id, "succeeded").await;
        assert_eq!(done["agentId"], agent.agent_id);
        assert_eq!(done["progress"], json!({"nativeIdentity":true,"registered":true,"admitted":true,
            "inputReady":true,"inputRequired":false}));
        assert_eq!(done["inputSubmitted"], false);
        assert!(calls_of_kind(&f.herdr, "connect_input").is_empty());
    }
}

// AH21 / P38 S2: after admission only the readiness gate remains. Timing
// out here must warn the original session, not report a registration timeout.
#[tokio::test]
async fn ah21_ready_timeout_keeps_admission_and_warns_the_session_without_input() {
    let host = HerdrFixture::new("admitted without readiness");
    let storage = TempDir::new("readiness evidence");
    let session = "ready-timeout";
    host.set_behavior(json!({"manual_launch_events":true,"native_session":{
        "source":"herdr:omp","agent":"omp","kind":"id","value":session
    }}));
    let server = TestServer::start(&config_with(&host, &storage)).await;
    let (dock, task) = prepare_dock_and_task(&server, &storage).await;
    let id = accept_launch(&server, &dock, &task, "do not replay").await;
    wait_stage(&server, &id, "initializing").await;
    let correlation = &common::read_json_lines(&host.path().join("tab-launches.jsonl"))[0];
    let data = json!({"launchId":correlation["launch"],"cwd":storage.path().join("alpha"),"harness":"omp","pid":common::read_json_lines(&host.path().join("started.jsonl"))[0]["pid"]});
    let identity = json!({"kind":"launch_identity","sessionId":session,"data":data});
    assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &identity.to_string()).await.status, 200);
    let registration = host.register_input(server.addr(), session, &data).await;
    assert_eq!(launch_view(&server, &id).await["agentId"], registration.agent_id);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    let view = wait_stage(&server, &id, "failed").await;
    assert_eq!(view["agentId"], registration.agent_id);
    assert_eq!(view["inputOutcome"], "not-submitted");
    assert_ne!(view["admissionTimedOut"], true);
    let mut feed = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    let snapshot = feed.next_event("snapshot").await.json();
    let row = &snapshot["sessions"][0];
    assert_eq!(row["sessionId"], session);
    let warning = row["initialInputWarning"].as_str().expect("readiness timeout in current session");
    assert!(warning.contains("输入就绪超时") && warning.contains("未提交") && warning.contains("不会自动重发"));
    assert!(calls_of_kind(&host, "connect_input").is_empty());
}

async fn assert_current_launch_ready(child_owner: bool) {
    let herdr = HerdrFixture::new("associated task launch");
    let storage = TempDir::new("associated task storage");
    let cwd = storage.path().join("alpha");
    let session = "native-associated-omp";
    herdr.set_behavior(json!({"manual_launch_events":true,"native_session":{"source":"herdr:omp","agent":"omp","kind":"id","value":session},"foreground_cwd":cwd,"descendant":child_owner}));
    struct NoPowerOff;
    impl pi_argonauts::PowerOff for NoPowerOff {
        fn power_off(&self) -> Result<(), pi_argonauts::PowerOffFailure> { panic!("launch must not authorize power-off") }
    }
    let clock = std::sync::Arc::new(pi_argonauts::clock::ManualClock::new());
    let sessions = std::sync::Arc::new(pi_argonauts::sessions::SessionsState::with_policy_and_clock(
        pi_argonauts::sessions::SessionPolicy::from_seconds(1, 30), clock.clone()));
    let app = pi_argonauts::app_with_sessions(&config_with(&herdr, &storage), std::sync::Arc::new(NoPowerOff), sessions);
    let server = TestServer::start_app(app.clone()).await;
    let (dock, task) = prepare_dock_and_task(&server, &storage).await;
    let id = accept_launch(&server, &dock, &task, "/model literal-command").await;
    assert!(wait_until(Duration::from_secs(5), || herdr.path().join("started.jsonl").is_file()).await);
    let invocations = fs::read_to_string(herdr.path().join("invocations.jsonl")).unwrap();
    let export_value = |key: &str| {
        invocations.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .flat_map(|call| call["argv"].as_array().cloned().unwrap_or_default())
            .find_map(|arg| arg.as_str()?.strip_prefix(key).map(str::to_owned))
            .unwrap_or_else(|| panic!("new terminal did not receive {key}: {invocations}"))
    };
    let launch = export_value("PI_ARGONAUTS_LAUNCH_ID=");
    let process = &common::read_json_lines(&herdr.path().join("started.jsonl"))[0];
    let owner_pid = &process["pid"];
    assert_eq!(owner_pid != &process["foreground"], child_owner);
    wait_stage(&server, &id, "initializing").await;
    assert!(!invocations.contains("PI_ARGONAUTS_LAUNCH_TARGET_ID="));
    let report = |session: &str, kind: &str, launch: &str| json!({
        "sessionId":session,"kind":kind,"data":{"launchId":launch,"harness":"omp","cwd":cwd,"pid":owner_pid}
    });
    let wrong = report(session,"launch_ready","old-launch");
    assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &wrong.to_string()).await.status, 409);
    let mut replaced = report(session, "launch_identity", &launch);
    replaced["data"]["pid"] = json!(std::process::id());
    assert_eq!(post_json_over_tcp(server.addr(), "/api/sessions/events", &replaced.to_string()).await.status, 409);

    // A correct payload from a non-local peer is rejected before any launch
    // mutation; a local identity alone must still leave the job initializing.
    use tower::ServiceExt;
    let remote = app.layer(axum::extract::connect_info::MockConnectInfo("203.0.113.7:40000".parse::<std::net::SocketAddr>().unwrap()));
    let remote_response = remote.oneshot(axum::http::Request::post("/api/sessions/events")
        .header("content-type", "application/json")
        .body(axum::body::Body::from(report(session, "launch_ready", &launch).to_string())).unwrap()).await.unwrap();
    assert_eq!(remote_response.status(), 403);

    let address = server.addr();
    let unrelated_session = "unrelated-local-session";
    let unrelated = AgentCredentials::register(address, unrelated_session, json!({"cwd":cwd,"harness":"omp"})).await;
    let other = AgentCredentials::register(address, "independent-local-session", json!({"cwd":cwd,"harness":"omp"})).await;
    assert_eq!(unrelated.event(address, "state", Some(json!({"value":"working"}))).await.status, 200);
    let monitor = json!({"agentId":unrelated.agent_id,"selected":true});
    assert_eq!(post_json_over_tcp(address, "/api/shutdown/monitor", &monitor.to_string()).await.status, 200);
    for (registration, value) in [(&unrelated, "idle"), (&other, "awaiting-input")] {
        assert_eq!(registration.event(address, "state", Some(json!({"value":value}))).await.status, 200);
    }
    clock.advance(Duration::from_secs(2));
    let snapshot = || async {
        let mut stream = SseConnection::open(address, "/api/sessions/events", &[]).await;
        let mut snapshot = stream.next_frame_within(Duration::from_secs(2)).await.unwrap().json();
        snapshot["shutdown"].as_object_mut().unwrap().remove("serverTime");
        snapshot
    };
    let before = snapshot().await;
    let idle = before["sessions"].as_array().unwrap().iter().find(|row| row["agentId"] == unrelated.agent_id).unwrap();
    assert_eq!(idle["sessionId"], unrelated_session);
    assert_eq!(idle["state"], "idle");
    assert_eq!(idle["online"], false);
    assert_eq!(before["shutdown"]["phase"], "none");
    assert_eq!(before["shutdown"]["monitoredAgentIds"], json!([unrelated.agent_id]));
    assert_eq!(launch_view(&server, &id).await["stage"], "initializing");
    let identity = report(session, "launch_identity", &launch);
    assert_eq!(post_json_over_tcp(address, "/api/sessions/events", &identity.to_string()).await.status, 200);
    let wrong_session = report("another-native-agent", "launch_ready", &launch);
    assert_eq!(post_json_over_tcp(address, "/api/sessions/events", &wrong_session.to_string()).await.status, 409);
    assert_eq!(launch_view(&server, &id).await["stage"], "initializing");
    assert!(calls_of_kind(&herdr, "connect_input").is_empty());
    for kind in ["launch_ready", "launch_identity", "launch_ready"] {
        let response = post_json_over_tcp(address, "/api/sessions/events", &report(session, kind, &launch).to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }
    let progress = launch_view(&server, &id).await;
    assert_eq!(progress["progress"]["inputReady"], true);
    assert_eq!(progress["progress"]["registered"], false);
    let wrong = json!({"kind":"register", "sessionId":session, "data":{
        "cwd":cwd, "harness":"omp", "pid":owner_pid,
        "launch":{"launchId":"wrong-launch"},
    }});
    let rejected = post_json_over_tcp(address, "/api/sessions/events", &wrong.to_string()).await;
    assert_eq!(rejected.status, 409, "{}", rejected.body);
    assert_eq!(serde_json::from_str::<Value>(&rejected.body).unwrap()["code"], "launch-mismatch");
    assert!(!wait_until(Duration::from_millis(300), || !calls_of_kind(&herdr, "connect_input").is_empty()).await);
    assert_eq!(launch_view(&server, &id).await["stage"], "initializing");
    assert_eq!(snapshot().await, before, "unrelated registration and rejected proof must not admit the launch");

    let mut receiver = input_receiver::Receiver::start().await;
    let registration = AgentCredentials::register(address, session, json!({
        "inputPort": receiver.port(),
        "cwd":cwd, "harness":"omp", "pid":owner_pid,
        "launch":{"launchId":launch},
    })).await;
    assert!(launch_view(&server, &id).await.get("agentId").is_none(), "unconfirmed credentials do not bind the launch");
    let wrong_ack = post_json_over_tcp(address, "/api/sessions/events", &json!({
        "kind":"heartbeat", "agentId":registration.agent_id,
    }).to_string()).await;
    assert_eq!(wrong_ack.status, 401, "{}", wrong_ack.body);
    assert!(!wait_until(Duration::from_millis(300), || !calls_of_kind(&herdr, "connect_input").is_empty()).await);
    assert_eq!(launch_view(&server, &id).await["stage"], "initializing");

    receiver.assert_empty();
    let ack = registration.event(address, "heartbeat", None).await;
    assert_eq!(ack.status, 200, "{}", ack.body);
    let request = receiver.next().await.accept(&registration);
    assert_eq!(request["sessionId"], session);
    assert_eq!(request["agentId"], registration.agent_id);
    assert_eq!(request["input"], "/model literal-command");
    let result = wait_stage(&server, &id, "succeeded").await;
    assert_eq!(result["inputSubmitted"], true);
    assert_eq!(result["agentId"], registration.agent_id);
    assert_ne!(registration.agent_id, session);
    assert_ne!(registration.agent_id, unrelated.agent_id);
    let mut after = snapshot().await;
    let rows = after["sessions"].as_array_mut().unwrap();
    let launched = rows.iter().position(|row| row["agentId"] == registration.agent_id).unwrap();
    let launched = rows.remove(launched);
    assert_eq!(launched["sessionId"], session);
    assert_eq!(launched["online"], true);
    assert_eq!(after, before, "admission must not change other Agents or shutdown selection");
    for _ in 0..2 { assert_eq!(launch_view(&server, &id).await, result); }
    receiver.assert_empty();
    assert!(calls_of_kind(&herdr, "agent_prompt").is_empty());
}

/// P27 / P32 / P33 / P34：启动被延迟时不提交；就绪后才进入提交阶段；提交确认后立即成功。
#[tokio::test(flavor = "multi_thread")]
async fn stage_progress_waits_for_readiness_and_does_not_wait_for_the_model_turn() {
    let herdr = HerdrFixture::new("task launch stages");
    herdr.set_behavior(json!({
        "agent_start_delay_ms": 1_200,
        "prompt_delay_ms": 1_200,
    }));
    let storage = TempDir::new("task launch stage storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");

    let response = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &preview, "等待就绪后提交"),
    )
    .await;
    assert_eq!(response.status, 202, "创建应被接受：{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识").to_string();
    assert_eq!(accepted["stage"], "starting", "接受后应处于正在启动");

    // 启动调用已经被受控 Herdr 记录，但它在延迟中：此时不得有任何初始输入。
    assert!(
        wait_until(Duration::from_secs(5), || {
            !calls_of_kind(&herdr, "agent_start").is_empty()
        })
        .await,
        "受控 Herdr 必须已经收到 agent start"
    );
    let during_start = launch_view(&server, &id).await;
    assert_eq!(
        during_start["stage"], "starting",
        "就绪之前页面只能看到正在启动"
    );
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(
        calls_of_kind(&herdr, "connect_input").is_empty(),
        "目标就绪之前不得提交初始指示"
    );

    // 就绪之后才进入提交阶段；提交响应被延迟时，页面稳定看到提交阶段。
    let submitting = wait_stage(&server, &id, "submitting").await;
    assert_eq!(submitting["stage"], "submitting");
    assert_eq!(submitting["inputSubmitted"], false, "提交尚未确认");
    tokio::time::sleep(Duration::from_millis(250)).await;
    let still_submitting = launch_view(&server, &id).await;
    assert_eq!(
        still_submitting["stage"], "submitting",
        "提交响应被延迟时不能提前显示成功"
    );

    let succeeded = wait_stage(&server, &id, "succeeded").await;
    assert_eq!(succeeded["inputSubmitted"], true);
    assert_eq!(
        calls_of_kind(&herdr, "connect_input").len(),
        1,
        "只提交一次，不自动重发"
    );
    // P34：接收端未报告工作状态，成功也不等待模型轮次结束。
    let prompt = calls_of_kind(&herdr, "connect_input")
        .pop()
        .expect("必须有提交记录");
    assert_eq!(common::prompt_body(&prompt), "等待就绪后提交");

    // 时序：启动记录必须先于提交记录。
    let calls = herdr.calls();
    let kinds: Vec<&str> = calls
        .iter()
        .filter_map(|call| call["kind"].as_str())
        .filter(|kind| *kind != "agent_get")
        .collect();
    assert_eq!(
        kinds,
        vec![
            "workspace_list",
            "tab_create",
            "agent_start",
            "connect_input"
        ],
        "一次创建只有一次 Workspace 查询、一次 Tab、一次启动、一次提交"
    );
}

/// 普通提交错误不证明未写入，不假报成功，并保留 Tab / harness 定位信息。
#[tokio::test(flavor = "multi_thread")]
async fn a_generic_submission_error_keeps_the_created_objects_without_claiming_non_submission() {
    let herdr = HerdrFixture::new("task launch prompt failure");
    herdr.set_behavior(json!({ "prompt_fault": "disconnect" }));
    let storage = TempDir::new("task launch prompt failure storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");
    let response = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &preview, "会被拒绝的指示"),
    )
    .await;
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识");

    let failed = wait_stage(&server, id, "failed").await;
    assert_eq!(failed["stage"], "failed");
    assert_eq!(failed["failure"]["stage"], "submit");
    assert_eq!(failed["failure"]["code"], "initial-input-unknown");
    assert_eq!(failed["inputSubmitted"], false);
    let message = failed["failure"]["message"]
        .as_str()
        .expect("失败必须有可读说明");
    assert!(message.contains("harness 已就绪"), "{message}");
    assert_eq!(failed["inputOutcome"], "unknown");
    assert!(message.contains("投递结果未确认"), "{message}");
    assert!(message.contains("保留"), "{message}");

    // 外部独立记录：harness 已就绪、投递已被夹具收到但回执丢失；之后没有重发或清理动作。
    let created_tab = herdr.tabs().pop().expect("受控 Herdr 必须记录已创建的 Tab");
    assert_eq!(calls_of_kind(&herdr, "agent_start")[0]["pane"], created_tab["pane_id"]);
    let expected_kinds = vec![
        "workspace_list".to_string(),
        "tab_create".to_string(),
        "agent_start".to_string(),
        "connect_input".to_string(),
    ];
    assert_eq!(call_kinds(&herdr), expected_kinds);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        call_kinds(&herdr),
        expected_kinds,
        "失败后不得自动重发、重建、关闭或删除现场"
    );
    assert_eq!(herdr.tabs().len(), 1, "已创建的 Tab 仍保留");
}

/// P36 / P37 / P38：投递超时无法确认结果时，只能表述为未确认；现场保留且不重发。
#[tokio::test(flavor = "multi_thread")]
async fn ah07_a_timed_out_submission_is_unconfirmed_and_keeps_the_site_without_retrying() {
    let herdr = HerdrFixture::new("task launch prompt timeout");
    // 夹具先记录这次投递，再睡过 adapter 的提交时限：外部副作用已经发生，结果却未知。
    herdr.set_behavior(json!({ "prompt_response_delay_ms": 31_000 }));
    let storage = TempDir::new("task launch prompt timeout storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;
    let (dock_path, task_id) = prepare_dock_and_task(&server, &storage).await;
    let id = accept_launch(&server, &dock_path, &task_id, "超时的指示").await;

    let failed = wait_stage_within(&server, &id, "failed", Duration::from_secs(50)).await;
    assert_eq!(failed["stage"], "failed", "不能显示创建成功");
    assert_eq!(failed["failure"]["stage"], "submit");
    assert_eq!(failed["failure"]["code"], "initial-input-unknown");
    assert_eq!(failed["inputOutcome"], "unknown");
    assert_eq!(failed["inputSubmitted"], false, "超时不能被说成已确认提交");
    let terminal = common::read_json_lines(&herdr.path().join("submitted.jsonl"));
    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0]["text"], "超时的指示");

    let message = failed["failure"]["message"]
        .as_str()
        .expect("失败必须有可读说明");
    assert!(message.contains("投递结果未确认"), "{message}");
    assert!(message.contains("可能已发送"), "{message}");
    assert!(
        !message.contains("没有发送"),
        "超时不能表述成确定未发送：{message}"
    );

    // 外部独立记录：投递确实到达过夹具；之后没有重发、重建、关闭或删除。
    let expected_kinds = vec![
        "workspace_list".to_string(),
        "tab_create".to_string(),
        "agent_start".to_string(),
        "connect_input".to_string(),
    ];
    assert_eq!(call_kinds(&herdr), expected_kinds);
    assert_eq!(herdr.tabs().len(), 1, "已创建的 Tab 必须保留");
    assert!(!wait_until(Duration::from_millis(5500), || call_kinds(&herdr) != expected_kinds).await,
        "超时后不得自动重发、重建、关闭或删除现场");
    assert_eq!(
        call_kinds(&herdr),
        expected_kinds,
        "超时后不得自动重发、重建、关闭或删除现场"
    );
    assert_eq!(herdr.tabs().len(), 1, "超时后不得关闭或删除现场");
}

/// P27 / P33：harness 启动失败后绝不提交初始指示；已创建的 Tab / Pane 仍可定位。
#[tokio::test(flavor = "multi_thread")]
async fn a_failed_agent_start_never_submits_input() {
    let herdr = HerdrFixture::new("task launch start failure");
    herdr.set_behavior(json!({ "fail_agent_start": true }));
    let storage = TempDir::new("task launch start failure storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");
    let response = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &preview, "不应被提交"),
    )
    .await;
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识");

    let failed = wait_stage(&server, id, "failed").await;
    assert_eq!(failed["failure"]["stage"], "start");
    assert_eq!(failed["failure"]["code"], "herdr-command-failed");
    assert_eq!(failed["inputSubmitted"], false);
    assert!(failed.get("agentId").is_none(), "a refused launch has no registered Agent");
    let message = failed["failure"]["message"]
        .as_str()
        .expect("失败必须有可读说明");
    assert!(message.contains("harness 未启动"), "{message}");
    assert!(message.contains("没有提交初始指示"), "{message}");

    // 外部独立记录：Tab 已创建并保留，启动被拒绝后没有任何提交或清理动作。
    assert_eq!(
        call_kinds(&herdr),
        vec![
            "workspace_list".to_string(),
            "tab_create".to_string(),
            "agent_start".to_string(),
        ]
    );
    assert_eq!(herdr.tabs().len(), 1, "已创建的 Tab 必须保留");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        call_kinds(&herdr),
        vec![
            "workspace_list".to_string(),
            "tab_create".to_string(),
            "agent_start".to_string(),
        ],
        "启动失败后不得提交、重试、重建、关闭或删除现场"
    );
}

async fn launch_boundary_server(config: &pi_argonauts::Config, host: &HerdrFixture) -> (TestServer, pi_argonauts::AppState) {
    let (app, state) = pi_argonauts::app_with_state(
        config, std::sync::Arc::new(pi_argonauts::SystemPowerOff),
        std::sync::Arc::new(pi_argonauts::sessions::SessionsState::with_policy(config.sessions.policy())),
    );
    let server = TestServer::start_with_state(app, &state).await;
    fs::write(host.path().join("launch_endpoint.txt"), server.addr().to_string()).unwrap();
    (server, state)
}

async fn accept_rust_launch(
    server: &TestServer, state: pi_argonauts::AppState, dock: &str, task: &str, input: &str,
) -> pi_argonauts::agents::AcceptedAgentLaunch {
    let preview = preview(server, dock, task).await;
    assert_eq!(preview.status, 200, "{}", preview.body);
    let preview = serde_json::from_str(&preview.body).unwrap();
    let request = serde_json::from_value(launch_body(dock, task, &preview, input)).unwrap();
    pi_argonauts::agents::launch_agent(state, request).await.unwrap()
}

// Seam: the Rust entry behind POST /api/agents and the controlled host's
// independent records. The host rejects before starting an harness (pane busy);
// recording only the retained Tab would wrongly collapse this into Unknown.
#[tokio::test(flavor = "multi_thread")]
async fn launch_boundary_keeps_confirmed_agent_refusal_after_tab_creation() {
    use pi_argonauts::agents::{AgentLaunchError, HarnessStartOutcome};

    let host = HerdrFixture::new("agent-launch-boundary");
    host.set_behavior(json!({"fail_agent_start": true}));
    let storage = TempDir::new("agent-launch-storage");
    let (server, state) = launch_boundary_server(&config_with(&host, &storage), &host).await;
    let (dock, task) = prepare_dock_and_task(&server, &storage).await;
    let launch = accept_rust_launch(&server, state, &dock, &task, "must not send").await;
    let id = launch.view.launch_id.clone();
    let error = launch.finish().await.unwrap_err();

    assert_eq!(error.effect(), HarnessStartOutcome::NotStarted);
    let AgentLaunchError::HarnessStartRejected(diagnostic) = error else { panic!("{error:?}") };
    assert!(diagnostic.message().contains("拒绝启动"));
    let status = launch_view(&server, &id).await;
    assert_eq!(status["failure"]["code"], "herdr-command-failed");
    assert_eq!(status["harnessStartOutcome"], "not_started");
    assert_eq!(status["inputOutcome"], "not-submitted");
    assert_eq!(calls_of_kind(&host, "agent_start")[0]["pane"], host.tabs()[0]["pane_id"]);
    assert_eq!(host.tabs().len(), 1);
    assert!(common::read_json_lines(&host.path().join("started.jsonl")).is_empty());
    assert_eq!(call_kinds(&host), ["workspace_list", "tab_create", "agent_start"]);
}

// A timeout or plain nonzero exit can follow the host's actual start. Neither
// exit status nor Tab existence is proof that another launch would be safe.
#[tokio::test(flavor = "multi_thread")]
async fn launch_boundary_keeps_lost_or_timed_out_start_reply_unknown() {
    use pi_argonauts::agents::{AgentLaunchDiagnostic, AgentLaunchError, HarnessStartOutcome};

    for behavior in [json!({"agent_start_fault":"lost-reply"}), json!({"timeout_agent_start":true})] {
        let host = HerdrFixture::new("lost TUI receipt");
        host.set_behavior(behavior);
        let storage = TempDir::new("agent-unknown-storage");
        let (server, state) = launch_boundary_server(&config_with(&host, &storage), &host).await;
        let (dock, task) = prepare_dock_and_task(&server, &storage).await;
        let launch = accept_rust_launch(&server, state, &dock, &task, "must not send").await;
        let id = launch.view.launch_id.clone();
        let error = launch.finish().await.unwrap_err();

        let status = launch_view(&server, &id).await;
        assert_eq!(status["failure"]["stage"], "start");
        assert_eq!(status["harnessStartOutcome"], "unknown");
        assert_eq!(status["inputOutcome"], "not-submitted");
        let started = common::read_json_lines(&host.path().join("started.jsonl"));
        assert_eq!(started.len(), 1);
        assert_eq!(started[0]["pane_id"], host.tabs()[0]["pane_id"]);
        assert_eq!(host.tabs().len(), 1);
        assert_eq!(call_kinds(&host), ["workspace_list", "tab_create", "agent_start"]);
        let AgentLaunchError::Unclassified { effect, diagnostic: AgentLaunchDiagnostic::Host(diagnostic) } = error
            else { panic!("{error:?}") };
        assert_eq!(diagnostic.code(), "herdr-unavailable");
        assert!(diagnostic.message().contains("回执不确定"));
        assert_eq!(effect, HarnessStartOutcome::Unknown);
    }
}

// An independently verified native owner proves startup even if admission or
// the host's own CLI reply has not arrived.
#[tokio::test(flavor = "multi_thread")]
async fn launch_boundary_keeps_verified_native_start_when_host_reply_is_lost() {
    use pi_argonauts::agents::HarnessStartOutcome;

    for fault in ["lost-reply-after-admission", "lost-reply-after-identity"] {
        let host = HerdrFixture::new(fault);
        host.set_behavior(json!({"agent_start_fault":fault}));
        let storage = TempDir::new("verified-start-storage");
        let (server, state) = launch_boundary_server(&config_with(&host, &storage), &host).await;
        let (dock, task) = prepare_dock_and_task(&server, &storage).await;
        // AH21 S2: the host reply is lost in both runs. Only the first also
        // has verified admission, token acknowledgement and native readiness.
        let launch = accept_rust_launch(&server, state, &dock, &task, "send once if admitted").await;
        let id = launch.view.launch_id.clone();
        let result = launch.finish().await;
        let status = launch_view(&server, &id).await;
        assert_eq!(status["harnessStartOutcome"], "started");
        let started = common::read_json_lines(&host.path().join("started.jsonl"));
        assert_eq!(started.len(), 1);
        assert_eq!(started[0]["pane_id"], host.tabs()[0]["pane_id"]);
        let requests = calls_of_kind(&host, "connect_input");
        if fault == "lost-reply-after-admission" {
            let session = format!("fixture-session-{}", started[0]["pane_id"].as_str().unwrap());
            assert_eq!(status["agentId"], host.agent_registration(&session).agent_id);
            assert_eq!(status["stage"], "succeeded", "{status}");
            assert_eq!(status["inputSubmitted"], true);
            assert_eq!(requests.len(), 1);
            assert_eq!(requests[0]["agentId"], status["agentId"]);
            assert_eq!(requests[0]["input"], "send once if admitted");
            result.unwrap();
        } else {
            assert_eq!(status["failure"]["stage"], "start");
            assert_eq!(status["failure"]["code"], "herdr-unavailable");
            assert_eq!(status["inputOutcome"], "not-submitted");
            assert!(status.get("agentId").is_none());
            assert!(status["failure"]["message"].as_str().unwrap().contains("harness 已启动"));
            assert!(requests.is_empty());
            assert_eq!(result.unwrap_err().effect(), HarnessStartOutcome::Started);
        }
    }
}

// Herdr TUI 0.9.5 emits agent_not_ready only after finding the named agent
// blocked on the expected terminal. A failed CLI Result must retain that start.
#[tokio::test]
async fn launch_boundary_keeps_started_when_host_cannot_ready_agent() {
    use pi_argonauts::agents::{AgentLaunchDiagnostic, AgentLaunchError, HarnessStartOutcome};

    let host = HerdrFixture::new("agent-host-ready-failure");
    host.set_behavior(json!({"agent_start_fault":"not-ready"}));
    let storage = TempDir::new("agent-host-ready-storage");
    let (server, state) = launch_boundary_server(&config_with(&host, &storage), &host).await;
    let (dock, task) = prepare_dock_and_task(&server, &storage).await;
    let launch = accept_rust_launch(&server, state, &dock, &task, "must not send").await;
    let id = launch.view.launch_id.clone();
    wait_stage(&server, &id, "initializing").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    let error = launch.finish().await.unwrap_err();

    let status = launch_view(&server, &id).await;
    assert_eq!(status["failure"]["stage"], "start");
    assert_eq!(status["harnessStartOutcome"], "started");
    assert_eq!(status["inputOutcome"], "not-submitted");
    let started = common::read_json_lines(&host.path().join("started.jsonl"));
    assert_eq!(started.len(), 1);
    assert_eq!(started[0]["pane_id"], host.tabs()[0]["pane_id"]);
    assert_eq!(call_kinds(&host), ["workspace_list", "tab_create", "agent_start"]);
    let AgentLaunchError::Unclassified { effect, diagnostic: AgentLaunchDiagnostic::Host(diagnostic) } = error
        else { panic!("{error:?}") };
    assert_eq!(diagnostic.code(), "herdr-timeout");
    assert_eq!(effect, HarnessStartOutcome::Started);
}

// S2: after authenticated admission and readiness, losing terminal control
// cannot disable the independent connect-argo receiver or reroute the input.
#[tokio::test(flavor = "multi_thread")]
async fn admitted_task_delivers_once_when_the_launch_terminal_becomes_unavailable() {
    let inputs = input_fixture("lost terminal control").await;
    inputs.herdr.set_behavior(json!({"disconnect_control_after_ready":true}));
    let result = launch_with(&inputs, input_task(None, ""), "direct only", "succeeded").await;
    assert_eq!(result["harnessStartOutcome"], "started");
    assert_eq!(result["inputSubmitted"], true);
    let requests = calls_of_kind(&inputs.herdr, "connect_input");
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["input"], "direct only");
    assert_eq!(requests[0]["agentId"], result["agentId"]);
    assert_eq!(calls_of_kind(&inputs.herdr, "agent_start").len(), 1);
    assert!(calls_of_kind(&inputs.herdr, "agent_prompt").is_empty());
}

// App creates the Tab and starts the program in the same operation. A later
// failed core observation must not erase the successful bootstrap spawn.
#[tokio::test]
async fn launch_boundary_keeps_app_spawn_when_core_observation_fails() {
    use pi_argonauts::agents::HarnessStartOutcome;

    let host = HerdrFixture::new("app-launch-boundary");
    fs::write(host.path().join("agent-app-mode"), "").unwrap();
    host.set_behavior(json!({"fail_app_core_get": true}));
    let storage = TempDir::new("app-launch-storage");
    let mut config = config_with(&host, &storage);
    config.agent_host = crate::common::official_host("app", "bot-playground", host.executable(), host.executable());
    let (server, state) = launch_boundary_server(&config, &host).await;
    let (dock, task) = prepare_dock_and_task(&server, &storage).await;
    let launch = accept_rust_launch(&server, state, &dock, &task, "must not send").await;
    let id = launch.view.launch_id.clone();
    wait_stage(&server, &id, "initializing").await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(31)).await;
    tokio::time::resume();
    let error = launch.finish().await.unwrap_err();

    let status = launch_view(&server, &id).await;
    assert_eq!(status["failure"]["stage"], "start");
    let message = status["failure"]["message"].as_str().unwrap();
    assert!(message.contains("接入超时"));
    assert_eq!(status["harnessStartOutcome"], "started");
    assert!(status.get("paneId").is_none());
    assert_eq!(status["admissionTimedOut"], true);
    let tabs = common::read_json_lines(&host.path().join("app-tabs.jsonl"));
    let agents = common::read_json_lines(&host.path().join("app-started.jsonl"));
    assert_eq!(tabs.len(), 1);
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0]["terminal"], tabs[0]["terminal"]);
    assert!(calls_of_kind(&host, "core_send").is_empty());
    assert!(calls_of_kind(&host, "app_tab_close").is_empty());
    assert_eq!(error.effect(), HarnessStartOutcome::Started, "{error:?}");
}

// Ending the launch before either gate opens preserves startup evidence.
#[tokio::test(flavor = "multi_thread")]
async fn session_identity_fork_groups_launch_boundary_keeps_started_through_admission() {
    use pi_argonauts::agents::HarnessStartOutcome;

    for waiting_for in ["ready", "admission"] {
        let host = HerdrFixture::new(waiting_for);
        host.set_behavior(json!({"manual_launch_events": true}));
        let storage = TempDir::new("agent-connection-storage");
        let (server, state) = launch_boundary_server(&config_with(&host, &storage), &host).await;
        let (dock, task) = prepare_dock_and_task(&server, &storage).await;
        let launch = accept_rust_launch(&server, state, &dock, &task, "no terminal write").await;
        let id = launch.view.launch_id.clone();
        wait_stage(&server, &id, "initializing").await;
        let started = common::read_json_lines(&host.path().join("started.jsonl"));
        let correlation = common::read_json_lines(&host.path().join("tab-launches.jsonl"));
        assert_eq!(started.len(), 1);
        assert_eq!(correlation.len(), 1);
        let native = "controlled-boundary-session";
        let data = json!({"launchId":correlation[0]["launch"],
            "harness":"omp","cwd":started[0]["cwd"],"pid":started[0]["pid"]});
        let addr = server.addr();
        let report = |kind| {
            let body = json!({"kind":kind,"sessionId":native,"data":data}).to_string();
            async move { post_json_over_tcp(addr, "/api/sessions/events", &body).await }
        };
        assert_eq!(report("launch_identity").await.status, 200);
        let registration = if waiting_for != "admission" {
            Some(common::register_launch(server.addr(), native, &data).await)
        } else { None };
        if waiting_for != "ready" {
            assert_eq!(report("launch_ready").await.status, 200);
        }
        assert_eq!(launch_view(&server, &id).await["stage"], "initializing");
        assert_eq!(report("launch_ended").await.status, 200);
        let error = launch.finish().await.unwrap_err();
        assert_eq!(error.effect(), HarnessStartOutcome::Started, "{waiting_for}: {error:?}");
        let status = launch_view(&server, &id).await;
        assert_eq!(status["stage"], "failed");
        assert_eq!(status["agentId"].as_str(), registration.as_ref().map(|r| r.agent_id.as_str()));
        assert_eq!(host.tabs()[0]["tab_id"], started[0]["tab_id"]);
        assert_eq!(status["inputOutcome"], "not-submitted");
        assert_eq!(status["failure"]["stage"], "start");
        assert!(status["failure"]["message"].as_str().unwrap().contains("launch owner ended before input"));
        assert_eq!(calls_of_kind(&host, "agent_start").len(), 1);
        assert!(calls_of_kind(&host, "connect_input").is_empty());
        assert!(common::read_json_lines(&host.path().join("submitted.jsonl")).is_empty());
    }
}

// A delivered business input with a lost reply and a failure before delivery
// are different outcomes, but both come after observed harness startup.
#[tokio::test(flavor = "multi_thread")]
async fn launch_boundary_keeps_started_on_submit_and_business_errors() {
    use pi_argonauts::agents::{AgentLaunchDiagnostic, AgentLaunchError, HarnessStartOutcome};

    for (task_prompt, expected_code) in [("", "initial-input-unknown"), ("${missing-resource}", "prompt-dictionary-invalid")] {
        let host = HerdrFixture::new(expected_code);
        host.set_behavior(json!({"prompt_fault":"disconnect"}));
        let storage = TempDir::new("agent-business-storage");
        let (server, state) = launch_boundary_server(&config_with(&host, &storage), &host).await;
        let cwd = storage.path().join("alpha");
        fs::create_dir(&cwd).unwrap();
        let dock = register(&server, &cwd).await;
        let task = save_task(&server, input_task(None, task_prompt)).await;
        let input = "business input must not be replayed";
        let launch = accept_rust_launch(&server, state, &dock, task["id"].as_str().unwrap(), input).await;
        let id = launch.view.launch_id.clone();
        let error = launch.finish().await.unwrap_err();

        let status = launch_view(&server, &id).await;
        assert_eq!(status["failure"]["stage"], "submit");
        assert_eq!(status["failure"]["code"], expected_code);
        assert!(status["agentId"].is_string());
        assert_eq!(calls_of_kind(&host, "agent_start").len(), 1);
        let submitted = common::read_json_lines(&host.path().join("submitted.jsonl"));
        assert_eq!(error.effect(), HarnessStartOutcome::Started);
        match error {
            AgentLaunchError::Unclassified { diagnostic: AgentLaunchDiagnostic::Input { code }, .. } if task_prompt.is_empty() => {
                assert_eq!(code, "initial-input-unknown");
                assert_eq!(status["inputOutcome"], "unknown");
                assert_eq!(calls_of_kind(&host, "connect_input").len(), 1);
                assert_eq!(submitted.len(), 1);
                assert_eq!(submitted[0]["text"], input);
            }
            AgentLaunchError::Unclassified { diagnostic: AgentLaunchDiagnostic::Prompt(diagnostic), .. } if !task_prompt.is_empty() => {
                assert!(format!("{diagnostic:#}").contains("missing-resource"));
                assert_eq!(status["inputOutcome"], "not-submitted");
                assert!(calls_of_kind(&host, "connect_input").is_empty());
                assert!(submitted.is_empty());
            }
            error => panic!("{error:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn ah19_dock_name_or_deployment_default_without_a_selector() {
    for (label, entries, expected_error) in [
        (
            "unique",
            json!([{"workspace_id":"w-dock","label":"alpha"}]),
            None,
        ),
        ("missing", json!([]), None),
        (
            "case",
            json!([{"workspace_id":"w-case","label":"Alpha"}]),
            None,
        ),
        (
            "duplicate",
            json!([
                {"workspace_id":"w-one","label":"alpha"},
                {"workspace_id":"w-two","label":"alpha"}
            ]),
            Some("workspace-ambiguous"),
        ),
    ] {
        let fixture = input_fixture(&format!("current workspace {label}")).await;
        let mut workspaces = entries.as_array().unwrap().clone();
        workspaces
            .push(json!({"workspace_id":"w-default","label":"bot-playground","focused":true}));
        fixture.herdr.set_workspaces(json!(workspaces));
        let task = save_task(&fixture.server, default_task()).await;
        let task_id = task["id"].as_str().unwrap();
        let response = preview(&fixture.server, &fixture.dock, task_id).await;
        let preview: Value = serde_json::from_str(&response.body).unwrap();
        let body = launch_body(&fixture.dock, task_id, &preview, "测试输入");
        let response = launch_agent(&fixture.server, body).await;
        assert_eq!(response.status, 202, "{}", response.body);
        let accepted: Value = serde_json::from_str(&response.body).unwrap();
        let result = wait_stage(
            &fixture.server,
            accepted["launchId"].as_str().unwrap(),
            if expected_error.is_some() {
                "failed"
            } else {
                "succeeded"
            },
        )
        .await;
        if let Some(code) = expected_error {
            assert_eq!(result["failure"]["stage"], "workspace");
            assert_eq!(result["failure"]["code"], code);
            let message = result["failure"]["message"].as_str().unwrap();
            assert!(message.contains("alpha") && message.contains("重名"), "{message}");
            assert_eq!(call_kinds(&fixture.herdr), vec!["workspace_list"]);
            assert!(fixture.herdr.tabs().is_empty());
        } else {
            let tabs = fixture.herdr.tabs();
            assert_eq!(tabs.len(), 1);
            assert_eq!(tabs[0]["workspace"], if label == "unique" { "w-dock" } else { "w-default" });
            assert_eq!(tabs[0]["cwd"], fixture.dock);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn workspace_retry_reuses_preview_but_preserves_independent_launch_records() {
    let fixture = input_fixture("workspace retry identity").await;
    fixture.herdr.set_workspaces(json!([
        {"workspace_id":"w-default","label":"unrelated"}
    ]));
    let task = save_task(&fixture.server, default_task()).await;
    let task_id = task["id"].as_str().unwrap();
    let response = preview(&fixture.server, &fixture.dock, task_id).await;
    assert_eq!(response.status, 200, "{}", response.body);
    let preview: Value = serde_json::from_str(&response.body).unwrap();
    let body = launch_body(&fixture.dock, task_id, &preview, "保留重试输入");
    let response = launch_agent(&fixture.server, body.clone()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    let failed_id = accepted["launchId"].as_str().unwrap();
    assert_ne!(accepted["launchId"], preview["agentNo"], "发起标识不是显示名短编号");
    let failed = wait_stage(&fixture.server, failed_id, "failed").await;
    assert_eq!(failed["failure"]["stage"], "workspace");
    assert_eq!(failed["failure"]["code"], "workspace-not-found");
    assert_eq!(call_kinds(&fixture.herdr), vec!["workspace_list"]);
    assert!(fixture.herdr.tabs().is_empty());

    let response = launch_agent(&fixture.server, body.clone()).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let repeated: Value = serde_json::from_str(&response.body).unwrap();
    let repeated_id = repeated["launchId"].as_str().unwrap();
    assert_ne!(repeated["launchId"], accepted["launchId"]);
    wait_stage(&fixture.server, repeated_id, "failed").await;
    assert_eq!(launch_view(&fixture.server, failed_id).await, failed);
    assert_eq!(
        call_kinds(&fixture.herdr),
        vec!["workspace_list", "workspace_list"]
    );

    fixture.herdr.set_workspaces(json!([{"workspace_id":"w-default","label":"bot-playground"}]));
    let response = launch_agent(&fixture.server, body).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let retry: Value = serde_json::from_str(&response.body).unwrap();
    let retry_id = retry["launchId"].as_str().unwrap();
    assert_ne!(retry["launchId"], accepted["launchId"]);
    assert_ne!(retry["launchId"], repeated["launchId"]);
    let succeeded = wait_stage(&fixture.server, retry_id, "succeeded").await;
    assert_eq!(succeeded["name"], failed["name"]);
    assert_eq!(succeeded["name"], preview["name"]);
    assert_eq!(succeeded["taskId"], failed["taskId"]);
    assert_eq!(launch_view(&fixture.server, failed_id).await, failed);
    assert_eq!(
        launch_view(&fixture.server, repeated_id).await["stage"],
        "failed"
    );
    assert_eq!(fixture.herdr.tabs().len(), 1);
    assert_eq!(fixture.herdr.tabs()[0]["workspace"], "w-default");
    let prompts = calls_of_kind(&fixture.herdr, "connect_input");
    assert_eq!(prompts.len(), 1);
    assert_eq!(common::prompt_body(&prompts[0]), "保留重试输入");
    let start = calls_of_kind(&fixture.herdr, "agent_start");
    assert_eq!(start.len(), 1);
    assert_eq!(start[0]["args"][0], "--no-extensions");
    assert_eq!(
        call_kinds(&fixture.herdr),
        vec![
            "workspace_list",
            "workspace_list",
            "workspace_list",
            "tab_create",
            "agent_start",
            "connect_input",
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn ah19_root_dock_launches_in_deployment_default() {
    let fixture = input_fixture("current workspace root").await;
    let root = Path::new(&fixture.dock).ancestors().last().unwrap();
    let dock = register(&fixture.server, root).await;
    let task = save_task(&fixture.server, default_task()).await;
    let task_id = task["id"].as_str().unwrap();
    let response = preview(&fixture.server, &dock, task_id).await;
    let preview: Value = serde_json::from_str(&response.body).unwrap();
    let body = launch_body(&dock, task_id, &preview, "根目录");
    let response = launch_agent(&fixture.server, body).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    wait_stage(&fixture.server, accepted["launchId"].as_str().unwrap(), "succeeded").await;
    assert_eq!(fixture.herdr.tabs()[0]["workspace"], "w-target");
}

/// P41 / P46（基础失败）：找不到目标 Workspace 或存在同名歧义时不新建 Tab，也不伪造标识。
#[tokio::test(flavor = "multi_thread")]
async fn workspace_mismatches_fail_without_creating_a_tab() {
    for (label, workspaces, expected_code) in [
        (
            "missing",
            json!([{"workspace_id":"w-other","label":"other","focused":true}]),
            "workspace-not-found",
        ),
        (
            "ambiguous",
            json!([
                {"workspace_id":"w-one","label":"bot-playground","focused":true},
                {"workspace_id":"w-two","label":"bot-playground","focused":false}
            ]),
            "workspace-ambiguous",
        ),
    ] {
        let herdr = HerdrFixture::new(&format!("task launch workspace {label}"));
        herdr.set_workspaces(workspaces);
        let storage = TempDir::new(&format!("task launch workspace {label} storage"));
        let server = TestServer::start(&config_with(&herdr, &storage)).await;

        let (dock_path, task_id) = prepare_dock_and_task(&server, &storage).await;
        let id = accept_launch(&server, &dock_path, &task_id, "不应被提交").await;
        let failed = wait_stage(&server, &id, "failed").await;
        assert_eq!(failed["failure"]["stage"], "workspace");
        assert_eq!(failed["failure"]["code"], expected_code);
        assert_eq!(failed["inputSubmitted"], false);
        assert!(
            failed.get("tabId").is_none(),
            "没有新建 Tab 时不得伪造 Tab 标识：{failed}"
        );
        assert!(
            failed.get("paneId").is_none(),
            "没有新建 Pane 时不得伪造 Pane 标识：{failed}"
        );
        assert!(
            failed.get("agentName").is_none(),
            "没有启动 harness 时不得伪造控制别名：{failed}"
        );
        let message = failed["failure"]["message"]
            .as_str()
            .expect("失败必须有可读说明");
        assert!(message.contains("Herdr TUI Workspace") && message.contains("bot-playground"), "{message}");
        assert!(message.contains(if label == "ambiguous" { "重名" } else { "找不到" }), "{message}");

        // 外部独立记录：只有一次只读列表查询；没有新建 Workspace、没有启动 Herdr、
        // 没有回退到焦点或其他名称相近的 Workspace，也没有重试。
        assert_eq!(
            call_kinds(&herdr),
            vec!["workspace_list".to_string()],
            "{label}：Workspace 不唯一时必须停止，不能任取一个或改换目标"
        );
        assert!(herdr.tabs().is_empty());
        assert!(calls_of_kind(&herdr, "tab_create").is_empty());
        assert!(calls_of_kind(&herdr, "connect_input").is_empty());
    }
}

/// P42：Herdr 不可达时经公开发起入口失败；没有 Tab、harness 或 Workspace 副作用。
#[tokio::test(flavor = "multi_thread")]
async fn an_unreachable_herdr_fails_before_any_tab_or_agent_control() {
    let herdr = HerdrFixture::new("task launch unreachable herdr");
    let storage = TempDir::new("task launch unreachable storage");
    let mut config = config_with(&herdr, &storage);
    // 可执行文件不存在就是生产 adapter 的“无法启动或连接 Herdr”路径；不是命令被拒绝。
    config.agent_host = crate::common::tui(&herdr.path().join("missing-herdr.exe"));
    let server = TestServer::start(&config).await;
    let (dock_path, task_id) = prepare_dock_and_task(&server, &storage).await;
    let id = accept_launch(&server, &dock_path, &task_id, "不应被提交").await;

    let failed = wait_stage(&server, &id, "failed").await;
    assert_eq!(failed["failure"]["stage"], "workspace");
    assert_eq!(failed["failure"]["code"], "workspace-query-failed");
    assert_eq!(failed["inputSubmitted"], false);
    assert!(failed.get("tabId").is_none());
    assert!(failed.get("paneId").is_none());
    assert!(failed.get("agentName").is_none());
    let message = failed["failure"]["message"]
        .as_str()
        .expect("失败必须有可读说明");
    assert!(message.contains("无法查询") && message.contains("Herdr TUI Workspace"), "{message}");

    // 外部独立记录：不可达时没有产生任何控制调用，也没有创建 Tab。
    assert!(
        herdr.calls().is_empty(),
        "不可达时不得产生外部控制调用：{:?}",
        herdr.calls()
    );
    assert!(herdr.tabs().is_empty(), "不可达时不得创建 Tab");
}

/// P37 / P42：Workspace 查询与 Tab 创建错误后不继续后续阶段，也不自动重试。
#[tokio::test(flavor = "multi_thread")]
async fn workspace_query_and_tab_failures_stop_the_launch_chain() {
    for (label, behavior, expected_code, expected_kinds, expected_message) in [
        (
            "workspace",
            json!({ "fail_workspace_list": true }),
            "workspace-query-failed",
            vec!["workspace_list".to_string()],
            "无法查询",
        ),
        (
            "tab",
            json!({ "fail_tab_create": true }),
            "herdr-unavailable",
            vec!["workspace_list".to_string(), "tab_create".to_string()],
            "没有继续启动 harness",
        ),
    ] {
        let herdr = HerdrFixture::new(&format!("task launch {label} failure chain"));
        herdr.set_behavior(behavior);
        let storage = TempDir::new(&format!("task launch {label} failure chain storage"));
        let server = TestServer::start(&config_with(&herdr, &storage)).await;
        let (dock_path, task_id) = prepare_dock_and_task(&server, &storage).await;
        let id = accept_launch(&server, &dock_path, &task_id, "不应被提交").await;

        let failed = wait_stage(&server, &id, "failed").await;
        assert_eq!(failed["failure"]["stage"], label);
        assert_eq!(failed["failure"]["code"], expected_code);
        assert_eq!(failed["inputSubmitted"], false);
        assert!(
            failed.get("tabId").is_none(),
            "{label}：未取得 Tab 标识时不得伪造"
        );
        assert!(
            failed.get("paneId").is_none(),
            "{label}：未取得 Pane 标识时不得伪造"
        );
        let message = failed["failure"]["message"]
            .as_str()
            .expect("失败必须有可读说明");
        assert!(message.contains(expected_message), "{message}");

        // 外部独立记录：执行到失败步骤为止，之后没有启动、提交、重试或清理。
        assert_eq!(call_kinds(&herdr), expected_kinds, "{label}");
        assert!(herdr.tabs().is_empty(), "{label}：不得留下未记录的 Tab");
        assert!(calls_of_kind(&herdr, "agent_start").is_empty());
        assert!(calls_of_kind(&herdr, "connect_input").is_empty());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(
            call_kinds(&herdr),
            expected_kinds,
            "{label}：失败后不得继续或自动重试"
        );
    }
}

/// P46：公开请求不能覆盖 Workspace；额外字段或查询参数在产生任何控制调用之前被拒绝。
#[tokio::test(flavor = "multi_thread")]
async fn a_public_request_cannot_override_the_configured_workspace() {
    let herdr = HerdrFixture::new("task launch override");
    let storage = TempDir::new("task launch override storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");

    let mut with_workspace = launch_body(&dock_path, task_id, &preview, "普通任务");
    with_workspace["workspace"] = json!("w-other");
    let rejected = launch_agent(&server, with_workspace).await;
    assert_eq!(rejected.status, 400, "额外 Workspace 字段必须被拒绝");
    assert!(
        herdr.calls().is_empty(),
        "被拒绝的请求不得产生任何 Herdr 调用：{:?}",
        herdr.calls()
    );

    let rejected = post_json_over_tcp(
        server.addr(),
        "/api/agents?workspace=w-other",
        &launch_body(&dock_path, task_id, &preview, "普通任务").to_string(),
    )
    .await;
    assert_eq!(rejected.status, 400, "查询参数必须被拒绝");
    assert!(herdr.calls().is_empty());

    // 正常请求仍只使用服务端配置的目标。
    let accepted = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &preview, "普通任务"),
    )
    .await;
    assert_eq!(accepted.status, 202, "正常请求应被接受：{}", accepted.body);
    let body: Value = serde_json::from_str(&accepted.body).expect("发起回执是 JSON");
    let id = body["launchId"].as_str().expect("发起标识");
    wait_stage(&server, id, "succeeded").await;
    let tabs = herdr.tabs();
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0]["workspace"], "w-target");
}

/// P43: a managed Agent is visible in current sessions and history without opting into shutdown.
#[tokio::test(flavor = "multi_thread")]
async fn launching_an_agent_registers_the_launch_without_changing_shutdown_state() {
    let herdr = HerdrFixture::new("task launch isolation");
    let storage = TempDir::new("task launch isolation storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");
    let response = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &preview, "独立创建"),
    )
    .await;
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识");
    let finished = wait_stage(&server, id, "succeeded").await;
    let tab = &herdr.tabs()[0];
    let session = format!("fixture-session-{}", tab["pane_id"].as_str().unwrap());
    let registration = herdr.agent_registration(&session);
    assert_eq!(finished["agentId"], registration.agent_id);
    assert_ne!(registration.agent_id, session);
    let agent_no = preview["agentNo"].as_str().expect("preview must return agentNo");
    assert!(is_six_lowercase_hex_characters(agent_no));
    assert_eq!(finished["name"], format!("[审查] alpha · {agent_no}"));
    assert_ne!(finished["agentId"], agent_no, "the display number is not a persistent Agent ID");
    assert!(finished.get("agentNo").is_none());
    assert!(!finished.to_string().contains(registration.token.as_str()));

    let mut connection = SseConnection::open(server.addr(), "/api/sessions/events", &[]).await;
    assert_eq!(connection.status, 200);
    let frame = connection
        .next_frame_within(Duration::from_secs(5))
        .await
        .expect("观察流必须在时限内给出首帧");
    frame.named("snapshot");
    let snapshot = frame.json();
    let rows = snapshot["sessions"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["agentId"], registration.agent_id);
    assert_eq!(rows[0]["sessionId"], session);
    assert_eq!(rows[0]["online"], true);
    assert!(!snapshot.to_string().contains(registration.token.as_str()));
    assert_eq!(snapshot["shutdown"]["monitoredAgentIds"], json!([]));
    assert_eq!(snapshot["shutdown"]["phase"], "none");
    assert!(snapshot["shutdown"].get("arrangementId").is_none());
    assert!(snapshot["shutdown"].get("deadline").is_none());

    let history = get_over_tcp(server.addr(), "/api/agents/history").await;
    assert_eq!(history.status, 200, "{}", history.body);
    assert!(!history.body.contains(registration.token.as_str()));
    let history: Value = serde_json::from_str(&history.body).unwrap();
    assert_eq!(history["total"], 1);
    let agent = &history["sessions"][0];
    assert_eq!(agent["agentId"], registration.agent_id);
    assert_eq!(agent["records"][0]["launchTitle"], finished["name"]);
    assert!(agent["records"][0]["launchOptions"]["quickTitle"].is_null());
    assert!(agent["records"][0].get("originalWorkspaceId").is_none());
    assert_eq!(agent["records"].as_array().unwrap().len(), 1);
    assert_eq!(agent["records"][0]["sessionId"], session);
    assert_eq!(agent["records"][0]["harness"], "omp");
    let saved = common::history_snapshot(&storage.path().join(".data"));
    assert!(!saved.to_string().contains(registration.token.as_str()));
    for key in ["originalWorkspaceId", "workspaceName", "workspaceTarget", "spaceId", "tabId", "paneId"] {
        for row in [&saved["agents"][0], &saved["sessions"][0]] {
            assert!(row.get(key).is_none() && row["launchOptions"].get(key).is_none(), "persisted {key}");
        }
    }
    assert_eq!(saved["sessions"][0]["sourceTaskId"], task_id);
}

/// P49（名称侧）：引号、中文、空格与 Shell 特殊字符的名称经生产调用包装层原样到达外部，
/// 包装层没有额外执行 Shell 代码。正文侧的同类覆盖由 04 负责。
#[tokio::test(flavor = "multi_thread")]
async fn a_name_with_shell_special_characters_reaches_herdr_verbatim() {
    let herdr = HerdrFixture::new("task launch shell name");
    let storage = TempDir::new("task launch shell storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;

    let marker: PathBuf = storage.path().join("shell-marker.txt");
    let task_name = format!(
        "审查 \"quoted\" & echo injected > \"{}\" & 中文 $(echo pwned) %PATH% | ; 空格",
        marker.display()
    );
    let task = save_task(
        &server,
        json!({
            "name": task_name,
            
            "harness": "pi",
            "model": "default",
            "thinking": "default",
            "skill": null,
            "prompt": "",
        }),
    )
    .await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    assert_eq!(preview_response.status, 200, "{}", preview_response.body);
    let preview: Value = serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");
    let agent_no = preview["agentNo"].as_str().expect("预览必须有 agentNo");
    let expected = format!("[{task_name}] alpha · {agent_no}");
    assert_eq!(preview["name"], expected);

    let response = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &preview, "普通任务"),
    )
    .await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识");
    wait_stage(&server, id, "succeeded").await;

    let tab = herdr.tabs().pop().expect("受控 Herdr 必须记录新建 Tab");
    assert_eq!(
        tab["label"], expected,
        "名称必须以单个 argv 原样到达 Herdr，引号、中文、空格与 Shell 元字符都不被解释"
    );
    assert!(
        !marker.exists(),
        "包装层不得把名称交给 Shell 执行（{} 不应被创建）",
        marker.display()
    );

    let calls = herdr.calls();
    let kinds: Vec<&str> = calls
        .iter()
        .filter_map(|call| call["kind"].as_str())
        .filter(|kind| *kind != "agent_get")
        .collect();
    assert_eq!(
        kinds,
        vec![
            "workspace_list",
            "tab_create",
            "agent_start",
            "connect_input"
        ],
        "除既定控制步骤外不得有额外执行"
    );
}

/// 未登记的目录不能作为 Agent 的 cwd。
#[tokio::test(flavor = "multi_thread")]
async fn an_unregistered_dock_is_rejected_before_any_herdr_call() {
    let herdr = HerdrFixture::new("task launch unregistered");
    let storage = TempDir::new("task launch unregistered storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("not-registered");
    fs::create_dir_all(&dock).expect("创建目录");
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let rejected = preview(&server, &dock.display().to_string(), task_id).await;
    assert_eq!(rejected.status, 404);
    let body: Value = serde_json::from_str(&rejected.body).expect("拒绝是 JSON");
    assert_eq!(body["code"], "not-registered");
    assert!(herdr.calls().is_empty());

    let missing = preview(&server, "missing/dock", task_id).await;
    assert_eq!(missing.status, 404);
    assert!(herdr.calls().is_empty());
}

/// P10 / P11：预览之后 Task 被编辑时，创建不会悄悄改成一个没预览过的名称。
#[tokio::test(flavor = "multi_thread")]
async fn a_stale_preview_is_rejected_instead_of_silently_renaming() {
    let herdr = HerdrFixture::new("task launch stale preview");
    let storage = TempDir::new("task launch stale preview storage");
    let server = TestServer::start(&config_with(&herdr, &storage)).await;

    let dock = storage.path().join("alpha");
    fs::create_dir_all(&dock).expect("创建 dock");
    let dock_path = register(&server, &dock).await;
    let task = save_task(&server, default_task()).await;
    let task_id = task["id"].as_str().expect("Task标识");
    let preview_response = preview(&server, &dock_path, task_id).await;
    let stale_preview: Value =
        serde_json::from_str(&preview_response.body).expect("预览响应是 JSON");

    // 另一个客户端在预览之后编辑 Task；本次创建仍携带旧预览的名称。
    let edited = json!({
        "name": "发布检查",
        
        "harness": "omp",
        "model": "default",
        "thinking": "default",
        "skill": null,
        "prompt": "",
    });
    let response = request_json_over_tcp(
        server.addr(),
        "PUT",
        &format!("/api/tasks/{task_id}"),
        Some(&edited.to_string()),
    )
    .await;
    assert_eq!(response.status, 200, "编辑Task应成功：{}", response.body);

    let stale = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &stale_preview, "普通任务"),
    )
    .await;
    assert_eq!(stale.status, 409, "过期预览必须被拒绝：{}", stale.body);
    let body: Value = serde_json::from_str(&stale.body).expect("拒绝是 JSON");
    assert_eq!(body["code"], "name-preview-stale");
    assert!(
        herdr.calls().is_empty(),
        "过期预览被拒绝时不得产生任何 Herdr 调用"
    );

    // 重新预览后，名称来自编辑后的 Task，创建正常继续。
    let refreshed_response = preview(&server, &dock_path, task_id).await;
    let refreshed: Value = serde_json::from_str(&refreshed_response.body).expect("预览响应是 JSON");
    assert!(
        refreshed["name"]
            .as_str()
            .is_some_and(|name| name.starts_with("[发布检查] alpha · ")),
        "重新预览必须反映新Task：{refreshed}"
    );
    let accepted = launch_agent(
        &server,
        launch_body(&dock_path, task_id, &refreshed, "普通任务"),
    )
    .await;
    assert_eq!(accepted.status, 202, "{}", accepted.body);
    let accepted: Value = serde_json::from_str(&accepted.body).expect("发起回执是 JSON");
    let id = accepted["launchId"].as_str().expect("发起标识");
    wait_stage(&server, id, "succeeded").await;
    assert_eq!(herdr.tabs()[0]["label"], refreshed["name"]);
}

/// AH07: the invocation is a single object. Literal slash text in the body remains text.
#[tokio::test(flavor = "multi_thread")]
async fn ah07_both_skills_submit_one_native_skill_invocation_with_the_full_body() {
    let inputs = input_fixture("task initial skill invocation").await;
    for skill in ["teach", "code-review"] {
        let finished = launch_with(&inputs, input_task(Some(skill), PREWRITTEN_PROMPT), PREWRITTEN_INPUT, "succeeded").await;
        assert_eq!(finished["inputSubmitted"], true);
        let call = calls_of_kind(&inputs.herdr, "connect_input").pop().unwrap();
        assert_eq!(call["input"], json!({"name":skill, "args":"", "instructions":PREWRITTEN_PLAIN_BODY}));
        assert_eq!(call["agentId"], finished["agentId"]);
        assert!(call.get("role").is_none());
    }
    assert_eq!(call_kinds(&inputs.herdr), ["workspace_list", "tab_create", "agent_start", "connect_input",
        "workspace_list", "tab_create", "agent_start", "connect_input"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn per_launch_skill_override_replaces_clears_and_inherits_without_saving() {
    let inputs = input_fixture("launch skill override").await;
    for harness in ["omp", "pi"] {
        let mut task = input_task(Some("teach"), PREWRITTEN_PROMPT);
        task["harness"] = json!(harness);
        let saved = save_task(&inputs.server, task).await;
        let task_id = saved["id"].as_str().unwrap();
        for (overrides, expected) in [
            (json!({"skill": "code-review"}), json!({"name":"code-review","args":"","instructions":PREWRITTEN_PLAIN_BODY})),
            (json!({"skill": null}), json!(PREWRITTEN_PLAIN_BODY)),
            (json!({}), json!({"name":"teach","args":"","instructions":PREWRITTEN_PLAIN_BODY})),
        ] {
            let response = preview(&inputs.server, &inputs.dock, task_id).await;
            assert_eq!(response.status, 200, "{}", response.body);
            let preview: Value = serde_json::from_str(&response.body).unwrap();
            let mut body = launch_body(&inputs.dock, task_id, &preview, PREWRITTEN_INPUT);
            body.as_object_mut().unwrap().extend(overrides.as_object().unwrap().clone());
            let response = launch_agent(&inputs.server, body).await;
            assert_eq!(response.status, 202, "{}", response.body);
            let accepted: Value = serde_json::from_str(&response.body).unwrap();
            let finished = wait_stage(&inputs.server, accepted["launchId"].as_str().unwrap(), "succeeded").await;
            assert_eq!(finished["inputSubmitted"], true);
            let prompt = calls_of_kind(&inputs.herdr, "connect_input").pop().unwrap();
            assert_eq!(prompt["input"], expected);
            assert_eq!(read_task(&inputs.server, task_id).await, saved);
        }
    }
    assert_eq!(calls_of_kind(&inputs.herdr, "connect_input").len(), 6);
}

/// P22 / P30：无 Skill 时正文只由固定 prompt 与本次 input 组成，不补 Skill 前缀；
/// 空 prompt、空 input 与两者都多行的样例分别按预写字面值保真。
#[tokio::test(flavor = "multi_thread")]
async fn without_a_skill_the_body_keeps_prompt_and_input_without_a_prefix() {
    let inputs = input_fixture("task initial plain body").await;

    for (prompt, input, expected) in [
        (PREWRITTEN_PROMPT, "", PREWRITTEN_PROMPT),
        ("", PREWRITTEN_INPUT, PREWRITTEN_INPUT),
        (PREWRITTEN_PROMPT, PREWRITTEN_INPUT, PREWRITTEN_PLAIN_BODY),
    ] {
        let finished = launch_with(&inputs, input_task(None, prompt), input, "succeeded").await;
        assert_eq!(
            finished["inputSubmitted"], true,
            "正文提交确认后应成功：{finished}"
        );

        let prompt_call = calls_of_kind(&inputs.herdr, "connect_input")
            .pop()
            .expect("受控接收端必须收到初始指示");
        let text = common::prompt_body(&prompt_call);
        assert_eq!(
            text, expected,
            "无 Skill 时正文必须与预写字面样例一致（prompt={prompt:?}, input={input:?}）"
        );
        assert!(
            !text.starts_with("/skill:"),
            "没有 Skill 时不得补加调用前缀：{text}"
        );
    }
}

/// Empty initial settings open an interactive Agent without an invented turn.
#[tokio::test(flavor = "multi_thread")]
async fn ah07_an_empty_trigger_starts_a_ready_agent_without_submitting_a_prompt() {
    let inputs = input_fixture("empty interactive agent").await;
    for harness in ["omp", "pi"] {
        let mut task = input_task(None, "");
        task["harness"] = json!(harness);
        let finished = launch_with(&inputs, task, "", "succeeded").await;
        assert_eq!(finished["inputSubmitted"], false, "no input was sent: {finished}");
        assert_eq!(finished["harnessStartOutcome"], "started");
        assert!(calls_of_kind(&inputs.herdr, "connect_input").is_empty());
    }
    assert_eq!(calls_of_kind(&inputs.herdr, "agent_start").len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn session_identity_fork_groups_waits_for_the_started_tui_agent_kind() {
    let inputs = input_fixture("late TUI agent kind").await;
    inputs.herdr.set_behavior(json!({"agent_kind_pending_reads": 2}));
    let mut task = input_task(None, "");
    task["harness"] = json!("pi");
    let finished = launch_with(&inputs, task, "Only submit once", "succeeded").await;
    assert_eq!(finished["inputSubmitted"], true, "{finished}");
    let prompts = calls_of_kind(&inputs.herdr, "connect_input");
    assert_eq!(prompts.len(), 1);
    assert_eq!(common::prompt_body(&prompts[0]), "Only submit once");
}

#[tokio::test(flavor = "multi_thread")]
async fn ah07_start_only_ignores_initial_actions_but_preserves_launch_options() {
    let inputs = input_fixture("start only").await;
    let task = save_task(&inputs.server, input_task(Some("teach"), "${missing-resource}")).await;
    let task_id = task["id"].as_str().unwrap();
    let preview = preview(&inputs.server, &inputs.dock, task_id).await;
    let mut body = launch_body(&inputs.dock, task_id, &serde_json::from_str(&preview.body).unwrap(), "unsent draft");
    body["sendInitialMessage"] = json!(false);
    body["skill"] = json!("removed-skill");
    body["model"] = json!("gpt-6.1-sol");
    let response = launch_agent(&inputs.server, body).await;
    assert_eq!(response.status, 202, "{}", response.body);
    let accepted: Value = serde_json::from_str(&response.body).unwrap();
    let finished = wait_stage(&inputs.server, accepted["launchId"].as_str().unwrap(), "succeeded").await;
    assert_eq!(finished["inputSubmitted"], false);
    assert!(calls_of_kind(&inputs.herdr, "connect_input").is_empty());
    let history = get_over_tcp(inputs.server.addr(), "/api/agents/history").await;
    let history: Value = serde_json::from_str(&history.body).unwrap();
    let options = &history["sessions"][0]["records"][0]["launchOptions"];
    assert_eq!(options["sendInitialMessage"], false);
    assert_eq!(options["trigger"]["model"], "gpt-6.1-sol");
    assert_eq!(options["trigger"]["skill"], "removed-skill");
    assert!(options.get("input").is_none());
    assert_eq!(read_task(&inputs.server, task_id).await["skill"], "teach");
}

#[tokio::test(flavor = "multi_thread")]
async fn launch_prompt_override_is_used_and_recorded_without_changing_task() {
    let inputs = input_fixture("one-time prompt override").await;
    let task = save_task(&inputs.server, input_task(None, "保存的固定指示")).await;
    let task_id = task["id"].as_str().unwrap();

    for (prompt, input) in [("重跑固定指示", "本次输入"), ("", "")] {
        let preview_response = preview(&inputs.server, &inputs.dock, task_id).await;
        assert_eq!(preview_response.status, 200, "{}", preview_response.body);
        let preview: Value = serde_json::from_str(&preview_response.body).unwrap();
        let mut body = launch_body(&inputs.dock, task_id, &preview, input);
        body["prompt"] = json!(prompt);
        let response = launch_agent(&inputs.server, body).await;
        assert_eq!(response.status, 202, "{}", response.body);
        let accepted: Value = serde_json::from_str(&response.body).unwrap();
        let finished = wait_stage(&inputs.server, accepted["launchId"].as_str().unwrap(), "succeeded").await;
        assert_eq!(finished["inputSubmitted"], !prompt.is_empty());

        let agent_id = finished["agentId"].as_str().unwrap();
        let history = get_over_tcp(
            inputs.server.addr(),
            &format!("/api/agents/history?agentId={agent_id}"),
        )
        .await;
        assert_eq!(history.status, 200, "{}", history.body);
        let history: Value = serde_json::from_str(&history.body).unwrap();
        assert_eq!(history["total"], 1);
        let native = &history["sessions"][0]["records"][0];
        assert_eq!(native["sourceTaskId"], task_id);
        let options = &native["launchOptions"];
        assert_eq!(options["harness"], "omp");
        assert_eq!(options["dockId"], inputs.dock);
        assert!(options.get("workspaceTarget").is_none());
        assert_eq!(options["input"], input);
        assert_eq!(options["trigger"], json!({
            "model": "default", "thinking": "default", "skill": null, "prompt": prompt,
        }));
    }

    let prompts = calls_of_kind(&inputs.herdr, "connect_input");
    assert_eq!(prompts.len(), 1);
    assert_eq!(common::prompt_body(&prompts[0]), "重跑固定指示\n\n本次输入");
    assert_eq!(read_task(&inputs.server, task_id).await["prompt"], "保存的固定指示");
}

/// P31：Skill-only 仍从公开入口进入既定提交，正文是单独的 Skill 调用；不补造 prompt 或 input。
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_only_task_submits_the_bare_skill_call() {
    let inputs = input_fixture("task initial skill only").await;
    let finished = launch_with(&inputs, input_task(Some("teach"), ""), "", "succeeded").await;
    assert_eq!(finished["inputSubmitted"], true);

    let prompts = calls_of_kind(&inputs.herdr, "connect_input");
    assert_eq!(prompts.len(), 1, "Skill-only 也只提交一次");
    assert_eq!(prompts[0]["input"], json!({"name":"teach", "args":"", "instructions":""}));
}

/// P22 / P29：有 Skill 时，空的 prompt 或 input 只是缺少该分段；命令与剩余正文仍按约定合成。
#[tokio::test(flavor = "multi_thread")]
async fn a_skill_with_an_empty_section_composes_the_remaining_body() {
    let inputs = input_fixture("task initial skill partial body").await;

    for (skill, prompt, input, expected) in [
        (
            "teach",
            PREWRITTEN_PROMPT,
            "",
            "固定指示第一行\n固定指示第二行：保留 /skill:teach 与 /code-review 字面",
        ),
        (
            "code-review",
            "",
            PREWRITTEN_INPUT,
            "本次任务第一行\n第二行带引号 \"quoted\" 与 & 符号",
        ),
    ] {
        let finished = launch_with(
            &inputs,
            input_task(Some(skill), prompt),
            input,
            "succeeded",
        )
        .await;
        assert_eq!(
            finished["inputSubmitted"], true,
            "{skill} 提交确认后应成功：{finished}"
        );

        let prompt_call = calls_of_kind(&inputs.herdr, "connect_input")
            .pop()
            .expect("受控接收端必须收到初始指示");
        assert_eq!(
            prompt_call["input"], json!({"name":skill, "args":"", "instructions":expected}),
            "{skill} 缺少一个分段时仍必须与预写字面样例一致"
        );
    }
}

/// P49（正文侧）：引号、换行与 Shell 特殊字符经生产调用包装层原样到达外部。
/// 包装层逐参数启动进程、不经过 Shell，因此正文不会被解释成命令，也不会产生额外执行。
#[tokio::test(flavor = "multi_thread")]
async fn ah07_shell_special_characters_reach_receiver_verbatim() {
    let inputs = input_fixture("task initial shell body").await;
    // 无空格路径，保证这里是一条真正的 Shell 重定向；如果包装层交给 Shell，它会被创建。
    let marker =
        std::env::temp_dir().join(format!("pi-argonauts-body-shell-{}.txt", std::process::id()));
    let _ = fs::remove_file(&marker);
    let prompt = format!(
        "固定 \"quoted\" %PATH% & echo injected > {} & $(echo pwned) `echo backtick` | ; ^\n第二行",
        marker.display()
    );
    let input = "本次 'single' ! %CD% > < & 结束\n最后一行";
    let expected = format!("{prompt}\n\n{input}");

    let finished = launch_with(&inputs, input_task(None, &prompt), input, "succeeded").await;
    assert_eq!(finished["inputSubmitted"], true);

    let prompts = calls_of_kind(&inputs.herdr, "connect_input");
    assert_eq!(prompts.len(), 1);
    let recorded = common::prompt_body(&prompts[0]);
    assert_eq!(
        recorded, expected,
        "正文必须以单个字符串原样到达当前接入，引号、换行与 Shell 元字符都不被解释"
    );
    assert_eq!(prompts[0]["input"], expected);
    let executed = marker.exists();
    let _ = fs::remove_file(&marker);
    assert!(
        !executed,
        "包装层不得把正文交给 Shell 执行（{} 不应被创建）",
        marker.display()
    );

    let calls = inputs.herdr.calls();
    let kinds: Vec<&str> = calls
        .iter()
        .filter_map(|call| call["kind"].as_str())
        .filter(|kind| *kind != "agent_get")
        .collect();
    assert_eq!(
        kinds,
        vec![
            "workspace_list",
            "tab_create",
            "agent_start",
            "connect_input"
        ],
        "除既定控制步骤外不得有额外执行"
    );
}
