//! 浏览器侧 Task 管理与创建意图和会话事件写入的来源边界（P45）。
//!
//! Task 管理与“从 zone 创建 Chat”不是 connect-bot 会话登记：它们不读取 TCP 来源，局域网设备
//! 可直接使用，不需要 agent 接入凭据。会话事件写入仍只接受本机来源（ADR 0004、0021）。
//!
//! 本文件在同一个公开 HTTP 路由上，用同一个受控来源分别观察两种能力：来源是 RFC 5737 的文档
//! 地址（本机不可能拥有），代表局域网设备。Task 新增/读取、名称预览与创建请求被接受，而同一来源
//! 的会话事件写入仍得到 `403 forbidden`。受控来源经 axum 的 `MockConnectInfo` 注入，与
//! `session_write_boundary.rs` 使用同一条接缝；创建目标仍走受控 Herdr 夹具，夹具记录不冒充真实
//! Herdr / agent 验收。

#[path = "../common/mod.rs"]
mod common;

use std::fs;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode};
use herdr_bot::PowerOff;
use herdr_bot::sessions::SessionsState;
use serde_json::{Value, json};
use tower::ServiceExt;

/// 代表局域网设备的来源地址：RFC 5737 的 TEST-NET-3 文档地址，本机不可能拥有它。
const LAN_SOURCE: &str = "203.0.113.7:40000";

/// 来源边界用例绝不接触关机路径；这个动作只会在路由接错时立刻把用例打失败。
struct NeverPowerOff;

impl PowerOff for NeverPowerOff {
    fn power_off(&self) -> Result<(), herdr_bot::PowerOffFailure> {
        panic!("来源边界用例不应触发关机");
    }
}

/// 把应用装上受控的 TCP 对端地址：这批请求不来自真 socket，来源就是这里指定的地址。
fn from_source(app: &Router, source: &str) -> Router {
    app.clone().layer(MockConnectInfo(
        source.parse::<SocketAddr>().expect("受控来源地址"),
    ))
}

/// 不经真 socket 提交一次公开 HTTP 请求，返回状态码与响应体。
async fn send(app: Router, method: &str, uri: &str, body: Option<&str>) -> (StatusCode, String) {
    let request = match body {
        Some(payload) => Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(payload.to_string())),
        None => Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty()),
    }
    .expect("构造请求");
    let response = app.oneshot(request).await.expect("请求应用");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .expect("读取响应体");
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn body_of(status: StatusCode, body: &str) -> Value {
    serde_json::from_str(body)
        .unwrap_or_else(|error| panic!("响应体必须是 JSON（HTTP {status}）：{error}：{body}"))
}

#[tokio::test]
async fn lan_source_manages_tasks_and_creates_chats_but_cannot_write_session_events() {
    let herdr = common::HerdrFixture::new("task source boundary");
    let storage = common::TempDir::new("task source boundary storage");
    let zone_root = common::TempDir::new("task source boundary zone");
    let workspace = zone_root.path().join("alpha");
    fs::create_dir_all(&workspace).expect("创建 zone 目录");

    let fixtures = common::repo_fixtures_dir();
    let script = fixtures.join("operations").join("success.bat");
    let operations = fixtures.join("operations");
    let mut config = common::config(&script, &operations);
    config.zones.registry_file = storage.path().join("zones.json");
    config.tasks.storage_file = storage.path().join("tasks.json");
    config.herdr = herdr_bot::HerdrConfig {
        executable: herdr.executable().to_path_buf(),
        ..herdr_bot::HerdrConfig::new("bot-playground")
    };

    let sessions = Arc::new(SessionsState::new());
    let app = herdr_bot::app_with_sessions(&config, Arc::new(NeverPowerOff), sessions);
    let local = common::TestServer::start_app(app.clone()).await;
    fs::write(herdr.path().join("launch_endpoint.txt"), local.addr().to_string()).unwrap();
    let lan = from_source(&app, LAN_SOURCE);

    // Task 读取与新增对局域网来源开放：这是与 connect-bot 会话写入不同的产品能力。
    let (status, body) = send(lan.clone(), "GET", "/api/tasks", None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "局域网来源应能读取Task与固定选项：{status} {body}"
    );

    let zone_body = json!({ "id": workspace, "path": workspace }).to_string();
    let (status, body) = send(lan.clone(), "POST", "/api/zones", Some(&zone_body)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "局域网来源应能登记服务器目录：{status} {body}"
    );
    let registered = body_of(status, &body);
    let zone = registered["zones"]
        .as_array()
        .and_then(|zones| zones.first())
        .and_then(|zone| zone["id"].as_str())
        .expect("登记响应必须包含刚登记的目录")
        .to_string();

    let task = json!({
        "name": "审查",
        "chatName": "{zone.name} · {task.name} · {chat.no}",
        "agent": "omp",
        "model": "default",
        "thinking": "default",
        "skill": null,
        "prompt": "",
    })
    .to_string();
    let (status, body) = send(lan.clone(), "POST", "/api/tasks", Some(&task)).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "局域网来源应能保存Task：{status} {body}"
    );
    let saved = body_of(status, &body);
    let task_id = saved["tasks"]
        .as_array()
        .and_then(|tasks| tasks.first())
        .and_then(|task| task["id"].as_str())
        .expect("保存响应应包含Task标识")
        .to_string();

    let (status, body) = send(
        lan.clone(),
        "POST",
        "/api/chats/preview",
        Some(&json!({ "zone": zone, "taskId": task_id }).to_string()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "局域网来源应能预览 Chat 名称：{status} {body}"
    );
    let preview = body_of(status, &body);
    let chat_no = preview["chatNo"].as_str().expect("预览应给出 Chat 短编号");
    let expected_name = preview["name"].as_str().expect("预览应给出名称");

    let create = json!({
        "zone": zone,
        "taskId": task_id,
        "chatNo": chat_no,
        "expectedName": expected_name,
        "input": "局域网来源创建",
    })
    .to_string();
    let (status, body) = send(lan.clone(), "POST", "/api/chats", Some(&create)).await;
    assert_eq!(
        status,
        StatusCode::ACCEPTED,
        "创建意图应独立于会话写入边界被接受：{status} {body}"
    );
    let accepted = body_of(status, &body);
    let creation_id = accepted["id"]
        .as_str()
        .expect("接受响应应包含创建标识")
        .to_string();

    // 同一来源继续读取这次创建，直到后端确认成功；证明被接受的创建真的执行，而不只是返回 202。
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut stage = String::new();
    while tokio::time::Instant::now() < deadline {
        let path = format!("/api/chats/{creation_id}");
        let (status, body) = send(lan.clone(), "GET", &path, None).await;
        assert_eq!(
            status,
            StatusCode::OK,
            "局域网来源应能读取自己创建的进展：{status} {body}"
        );
        stage = body_of(status, &body)["stage"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        if stage == "succeeded" || stage == "failed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(
        stage, "succeeded",
        "局域网来源接受的创建应完成，而不是停在不可观察的阶段"
    );

    // 同一个局域网来源写会话事件仍然被拒绝：没有为手机创建放宽既有边界。
    let event = json!({
        "sessionId": "lan-source-1",
        "kind": "register",
        "data": { "cwd": "C:\\work", "agentType":"omp" },
    })
    .to_string();
    let (status, body) = send(lan, "POST", "/api/sessions/events", Some(&event)).await;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "会话事件写入只接受本机来源：{status} {body}"
    );
    assert_eq!(body_of(status, &body)["code"], "forbidden");
}

// Public browser creation + controlled CLI input. The selected startup file
// has since materialized; a later, identically named record shares its cwd.
// Sending a directory search instead of the selected verified file is wrong.
#[tokio::test]
async fn session_identity_fork_groups_retro_submits_only_the_selected_verified_file() {
    let root = common::TempDir::new("retro selected record");
    let herdr = common::HerdrFixture::new("retro selected record");
    let mut config = common::config(root.path().join("unused.bat").as_path(), root.path());
    config.zones.registry_file = root.path().join("zones.json");
    config.tasks.storage_file = root.path().join("tasks.json");
    config.sessions.history_file = root.path().join("history.json");
    config.herdr.executable = herdr.executable().to_owned();
    let selected_id = "01a18564-c4a1-700b-81b2-4ffb35f043ed";
    let selected = root.path().join(format!("2026-10-29T02-02-16-097Z_{selected_id}.jsonl"));
    let decoy = root.path().join("later-same-name.jsonl");
    let header = |id: &str| format!("{}\n", json!({"type":"session","id":id,"cwd":root.path()}));
    fs::write(&selected, header(selected_id)).unwrap();
    fs::write(&decoy, header("later-decoy")).unwrap();
    fs::write(&config.sessions.history_file, json!({"version":1,
        "chats":[{"chatId":"retro-group","firstRecordedAt":1},{"chatId":"foreign-group","firstRecordedAt":3}],
        "sessions":[
            {"chatId":"retro-group","sessionId":selected_id,"agentType":"omp","sessionName":"same name","cwd":root.path(),"startupIdentityPath":selected,"firstRecordedAt":1},
            {"chatId":"retro-group","sessionId":"later-decoy","agentType":"omp","sessionName":"same name","cwd":root.path(),"sessionFile":decoy,"firstRecordedAt":2}
        ]
    }).to_string()).unwrap();
    let app = herdr_bot::app_with_power_off(&config, Arc::new(NeverPowerOff));
    let local = common::TestServer::start_app(app.clone()).await;
    fs::write(herdr.path().join("launch_endpoint.txt"), local.addr().to_string()).unwrap();
    let lan = from_source(&app, LAN_SOURCE);
    let post = |uri: &'static str, value: Value| {
        let lan = lan.clone();
        async move { send(lan, "POST", uri, Some(&value.to_string())).await }
    };
    let (status, response) = post("/api/zones", json!({"id":root.path(),"path":root.path()})).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    let zone = body_of(status, &response)["zones"][0]["id"].clone();
    let (status, response) = post("/api/tasks", json!({"name":"Retro ticket fixture","chatName":"Retro on demand","agent":"omp","model":"default","thinking":"default","prompt":""})).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    let task = body_of(status, &response)["tasks"][0]["id"].clone();
    let (status, response) = post("/api/chats/preview", json!({"zone":zone,"taskId":task})).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    let chat_no = body_of(status, &response)["chatNo"].clone();
    let request = |chat, agent| json!({"zone":zone,"taskId":task,"chatNo":chat_no,"input":"Review the exact selected session",
        "retro":common::chat_selection(chat, selected_id, agent)});
    for (chat, kind) in [("foreign-group", "omp"), ("retro-group", "pi")] {
        let (status, response) = post("/api/chats", request(chat, kind)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{response}");
    }
    fs::write(&selected, header("later-decoy")).unwrap();
    let (status, response) = post("/api/chats", request("retro-group", "omp")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{response}");
    assert_eq!(body_of(status, &response)["code"], "native-session-mismatch");
    assert!(herdr.calls().is_empty());

    fs::write(&selected, header(selected_id)).unwrap();
    let (status, response) = post("/api/chats", request("retro-group", "omp")).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{response}");
    let submitted = herdr.path().join("submitted.jsonl");
    assert!(common::wait_until(std::time::Duration::from_secs(4), || !common::read_json_lines(&submitted).is_empty()).await);
    let messages = common::read_json_lines(&submitted);
    let text = messages[0]["text"].as_str().unwrap();
    assert!(text.contains(&json!(selected).to_string()), "Retro omitted the verified file: {text}");
    assert!(text.contains(selected_id));
    assert!(!text.contains("later-same-name.jsonl"));
    assert!(!text.contains("查找"), "Retro must not defer selection to a directory search");
}
