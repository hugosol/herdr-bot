//! 集成测试共用的支持设施：复制仓库内的验证夹具、读取夹具调用记录、判断进程存活。
//!
//! 每个测试都把仓库 `fixtures/` 目录复制到独立临时目录后再驱动，于是夹具记录目录天然隔离：
//! 并行运行的测试、其他 ticket 的测试、以及人工运行都不会互相污染同一份调用记录。
//!
//! 夹具的调用记录格式（制表符分隔，见 `fixtures/README.md`）：
//! `call	seq	timestamp	fixture	stage	callid	pid	cwd	detail`

#![allow(dead_code)]

pub mod file_gate;
mod launch_receiver;
pub mod sse;

use std::fs;
use std::net::SocketAddr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::Request;
use tower::ServiceExt;

/// 记录文件相对夹具根目录的位置。
pub const RECORD_FILE: &str = "runtime/calls.tsv";

/// Install the shipped script modules beside an isolated Bot directory.
pub fn install_bot_scripts(bot_directory: &Path) {
    let target = bot_directory.parent().unwrap().join("scripts");
    fs::create_dir_all(&target).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("meta-data/scripts");
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|extension| extension == "ts") {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
}

/// 独立临时目录；路径中带空格，覆盖 Windows 命令行引号处理的真实情况。
pub struct TempDir(PathBuf);

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl TempDir {
    pub fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join("pi-argonauts fixture checks");
        fs::create_dir_all(&root).expect("创建临时目录根");
        loop {
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = root.join(format!("{label} {}-{unique}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return TempDir(path),
                // Windows can recycle a PID while an earlier run's files remain.
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("创建临时目录 {}: {error}", path.display()),
            }
        }
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Keep an existing file readable while Windows denies replacement.
pub struct FileWriteBlock(fs::File);

impl FileWriteBlock {
    pub fn new(path: &Path) -> Self {
        use std::os::windows::fs::OpenOptionsExt;

        Self(
            fs::OpenOptions::new()
                .read(true)
                .share_mode(0x1 | 0x2) // FILE_SHARE_READ | FILE_SHARE_WRITE, not DELETE.
                .open(path)
                .expect("keep file readable while denying replacement"),
        )
    }
}

fn history_connection(dir: &Path) -> rusqlite::Connection {
    fs::create_dir_all(dir).unwrap();
    let path = dir.join("pi-argonauts.db");
    let new = !path.try_exists().unwrap();
    let db = rusqlite::Connection::open(path).unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    if new {
        db.execute_batch(include_str!("../../database/schema.sql")).unwrap();
    }
    db
}

/// Replace just the two history tables, retaining fixture order for timestamp ties.
pub fn seed_history(dir: &Path, catalog: serde_json::Value) {
    let mut db = history_connection(dir);
    let tx = db.transaction().unwrap();
    tx.execute_batch("DELETE FROM sessions; DELETE FROM agents;").unwrap();
    let data = catalog.to_string();
    tx.execute(
        "INSERT INTO agents (agent_id, title, memo, root_harness, root_session_id, first_recorded_at)
         SELECT value ->> 'agentId', value ->> 'title', value ->> 'memo',
                value ->> '$.root.harness', value ->> '$.root.sessionId', value ->> 'firstRecordedAt'
         FROM json_each(?1, '$.agents') ORDER BY key",
        [&data],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO sessions (harness, session_id, agent_id, cwd, session_name, launch_title,
                               session_file, startup_identity_path, source_task_id, launch_options, first_recorded_at)
         SELECT value ->> 'harness', value ->> 'sessionId', value ->> 'agentId', value ->> 'cwd',
                value ->> 'sessionName', value ->> 'launchTitle', value ->> 'sessionFile',
                value ->> 'startupIdentityPath', value ->> 'sourceTaskId', value ->> 'launchOptions',
                value ->> 'firstRecordedAt'
         FROM json_each(?1, '$.sessions') ORDER BY key",
        [&data],
    )
    .unwrap();
    tx.commit().unwrap();
}

/// Observe a consistent committed state; never create a missing database on read.
pub fn history_snapshot(dir: &Path) -> serde_json::Value {
    use serde_json::{Value, json};

    let mut db =
        rusqlite::Connection::open_with_flags(dir.join("pi-argonauts.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .unwrap();
    let tx = db.transaction().unwrap();
    let rows = |sql: &str| {
        let mut statement = tx.prepare(sql).unwrap();
        let mut result = statement.query([]).unwrap();
        let mut entries = Vec::new();
        while let Some(row) = result.next().unwrap() {
            let mut entry: Value = serde_json::from_str(row.get_ref(0).unwrap().as_str().unwrap()).unwrap();
            entry.as_object_mut().unwrap().retain(|_, field| !field.is_null());
            entries.push(entry);
        }
        Value::Array(entries)
    };
    let mut snapshot = json!({"version":1});
    snapshot["agents"] = rows(
        "SELECT json_object('agentId', agent_id, 'title', title, 'memo', memo,
             'root', CASE WHEN root_harness IS NOT NULL THEN
                 json_object('harness', root_harness, 'sessionId', root_session_id) END,
             'firstRecordedAt', first_recorded_at) FROM agents ORDER BY rowid",
    );
    snapshot["sessions"] = rows(
        "SELECT json_object('harness', harness, 'sessionId', session_id, 'agentId', agent_id,
             'cwd', cwd, 'sessionName', session_name, 'launchTitle', launch_title,
             'sessionFile', session_file, 'startupIdentityPath', startup_identity_path,
             'sourceTaskId', source_task_id, 'launchOptions', json(launch_options),
             'firstRecordedAt', first_recorded_at) FROM sessions ORDER BY rowid",
    );
    snapshot
}

/// Ordinary (not TEMP) triggers also reject writes by an already-running backend.
pub struct HistoryWriteBlock(rusqlite::Connection);

impl HistoryWriteBlock {
    pub fn new(dir: &Path) -> Self {
        let mut db = history_connection(dir);
        Self::set_blocked(&mut db, true);
        Self(db)
    }

    fn set_blocked(db: &mut rusqlite::Connection, blocked: bool) {
        let tx = db.transaction().unwrap();
        for table in ["agents", "sessions"] {
            for operation in ["INSERT", "UPDATE", "DELETE"] {
                let sql = if blocked {
                    format!(
                        "CREATE TRIGGER block_{table}_{operation} BEFORE {operation} ON {table}
                             BEGIN SELECT RAISE(ABORT, 'blocked history write'); END;"
                    )
                } else {
                    format!("DROP TRIGGER block_{table}_{operation}")
                };
                tx.execute_batch(&sql).unwrap();
            }
        }
        tx.commit().unwrap();
    }
}

impl Drop for HistoryWriteBlock {
    fn drop(&mut self) {
        Self::set_blocked(&mut self.0, false);
    }
}

/// 一次测试独占的夹具副本：仓库夹具被完整复制到临时目录后才有记录写入。
pub struct FixtureTree {
    root: TempDir,
}

impl FixtureTree {
    /// 复制仓库 `fixtures/` 的内容到独立临时目录。
    pub fn new(label: &str) -> Self {
        let root = TempDir::new(label);
        copy_dir(&repo_fixtures_dir(), root.path());
        FixtureTree { root }
    }

    /// 副本根目录（等同于仓库 `fixtures/` 的根）。
    pub fn root(&self) -> &Path {
        self.root.path()
    }

    /// 某个操作夹具批处理的绝对路径。
    pub fn script(&self, name: &str) -> PathBuf {
        self.root().join("operations").join(name)
    }

    /// 被配置为工作目录的目录。
    pub fn operations(&self) -> PathBuf {
        self.root().join("operations")
    }

    /// 记录目录（夹具默认写入位置）。
    pub fn runtime(&self) -> PathBuf {
        self.root().join("runtime")
    }

    /// 记录文件路径。
    pub fn record_file(&self) -> PathBuf {
        self.root().join(RECORD_FILE)
    }

    /// 已写入的调用记录。
    pub fn records(&self) -> Vec<CallRecord> {
        read_records(&self.root().join(RECORD_FILE))
    }

    /// 人工结束入口：夹具目录内的结束脚本（与人工结束时用的是同一个脚本）。
    pub fn stop_fixtures(&self) -> std::process::Output {
        run_batch_blocking(&self.root().join("stop-fixtures.bat"), self.root(), &[])
    }

    /// 同一个人工结束入口，但显式指定等待夹具自行结束的宽限秒数（`stop-fixtures.bat` 原样转发参数）。
    ///
    /// 夹具每 200ms 轮询一次停止标记；满载（并行测试）时轮询可能被推迟，宽限给足才能让
    /// “夹具按停止标记自行结束”保持为可观察结果，而不是落到结束脚本的兜底强杀。
    pub fn stop_fixtures_with_grace(&self, grace_seconds: u32) -> std::process::Output {
        run_batch_blocking_args(
            &self.root().join("stop-fixtures.bat"),
            self.root(),
            &["-GraceSeconds", &grace_seconds.to_string()],
            &[],
        )
    }
}

impl Drop for FixtureTree {
    fn drop(&mut self) {
        // 测试失败也不会遗留运行中的夹具进程。
        let _ = self.stop_fixtures();
    }
}

/// 调用记录的一行。
#[derive(Debug, Clone)]
pub struct CallRecord {
    /// 调用序号：同一夹具的第几次调用（从 1 开始）。
    pub call: u64,
    /// 记录行序号：记录文件内的全局递增行号（从 1 开始，无缺口）。
    pub seq: u64,
    /// 调用时间（ISO 8601，含毫秒与本地时区偏移）。
    pub timestamp: String,
    /// 夹具标识。
    pub fixture: String,
    /// 记录阶段：`invoke` 表示一次真实调用开始。
    pub stage: String,
    /// 同一次调用的稳定标识；同一进程写出的各阶段记录相同。
    pub call_id: String,
    /// 夹具进程 PID。
    pub pid: u32,
    /// 夹具进程当时的实际工作目录。
    pub cwd: PathBuf,
    /// 附加说明。
    pub detail: String,
}

/// 读取记录文件；文件不存在（尚无任何调用）时返回空列表。
pub fn read_records(path: &Path) -> Vec<CallRecord> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    raw.lines().filter(|line| !line.trim().is_empty()).map(|line| parse_record(path, line)).collect()
}

fn parse_record(path: &Path, line: &str) -> CallRecord {
    let fields: Vec<&str> = line.split('\t').collect();
    assert_eq!(fields.len(), 9, "记录行必须是 9 个制表符分隔字段（{}）：{line}", path.display());
    let parse_number = |index: usize, name: &str| {
        fields[index].parse().unwrap_or_else(|_| panic!("记录字段 {name} 必须是数字：{line}"))
    };
    CallRecord {
        call: parse_number(0, "call"),
        seq: parse_number(1, "seq"),
        timestamp: fields[2].to_string(),
        fixture: fields[3].to_string(),
        stage: fields[4].to_string(),
        call_id: fields[5].to_string(),
        pid: parse_number(6, "pid") as u32,
        cwd: PathBuf::from(fields[7]),
        detail: fields[8].to_string(),
    }
}

/// 仓库内验证夹具的根目录。
pub fn repo_fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("fixtures")
}

/// 递归复制目录内容。
fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap_or_else(|e| panic!("创建目录失败 {}：{e}", to.display()));
    for entry in fs::read_dir(from).unwrap_or_else(|e| panic!("读取目录失败 {}：{e}", from.display())) {
        let entry = entry.expect("读取目录项");
        let name = entry.file_name();
        // `runtime/` 只存放运行时记录，不参与复制。
        if name == "runtime" {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().expect("目录项类型").is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("复制夹具文件");
        }
    }
}

/// 一个受控 Herdr CLI 副本：独立临时目录里的真实进程，记录外部调用。
///
/// 副本的目录就是它的数据目录：`workspaces.json` / `behavior.json` 由用例预写，
/// `calls.jsonl` / `tabs.jsonl` 由夹具进程自己追加。pi-argonauts 经生产调用包装层（逐参数、
/// 无 Shell）启动它；记录不经过 pi-argonauts 的进程内状态。
pub struct HerdrFixture {
    receiver: Option<TestServer>,
    root: TempDir,
    executable: PathBuf,
}

impl HerdrFixture {
    pub fn new(label: &str) -> Self {
        Self::from_executable(
            label,
            Path::new(option_env!("CARGO_BIN_EXE_herdr-fixture").expect("Cargo integration test fixture artifact")),
        )
    }

    pub fn from_executable(label: &str, source: &Path) -> Self {
        let root = TempDir::new(label);
        let executable = root.path().join("herdr-fixture.exe");
        fs::copy(source, &executable).expect("复制受控 Herdr 夹具");
        fs::write(
            root.path().join("workspaces.json"),
            r#"[
  {"workspace_id":"w-other","label":"other","focused":true,"cwd":"C:\\elsewhere\\focused"},
  {"workspace_id":"w-target","label":"bot-playground","focused":false},
  {"workspace_id":"w-decoys","label":"bot-playground-extra","focused":false}
]"#,
        )
        .expect("写默认 Workspace 集合");
        fs::write(root.path().join("behavior.json"), "{}").expect("写默认夹具行为");
        let receiver = tokio::runtime::Handle::try_current().ok().map(|_| launch_receiver::start(root.path()));
        Self { receiver, root, executable }
    }

    pub fn path(&self) -> &Path {
        self.root.path()
    }

    pub fn executable(&self) -> &Path {
        &self.executable
    }

    pub fn set_workspaces(&self, workspaces: serde_json::Value) {
        fs::write(
            self.root.path().join("workspaces.json"),
            serde_json::to_string(&workspaces).expect("序列化 Workspace 集合"),
        )
        .expect("写 Workspace 集合");
    }

    pub fn set_behavior(&self, behavior: serde_json::Value) {
        fs::write(self.root.path().join("behavior.json"), serde_json::to_string(&behavior).expect("序列化夹具行为"))
            .expect("写夹具行为");
    }

    /// 读取外部调用记录；文件尚不存在表示还没有调用。
    pub fn calls(&self) -> Vec<serde_json::Value> {
        read_json_lines(&self.root.path().join("calls.jsonl"))
    }

    /// 读取新建 Tab 的外部记录。
    pub fn tabs(&self) -> Vec<serde_json::Value> {
        read_json_lines(&self.root.path().join("tabs.jsonl"))
    }
}

/// 逐行读取 JSONL；文件不存在时返回空列表。
pub fn read_json_lines(path: &Path) -> Vec<serde_json::Value> {
    match fs::read_to_string(path) {
        Ok(raw) => raw
            .lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).expect("夹具记录必须是 JSON"))
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => panic!("读取夹具记录失败：{error}"),
    }
}

/// Expose the business payload, excluding optional config guidance, for
/// independent literal launch assertions.
pub fn prompt_body(prompt: &serde_json::Value) -> &str {
    let input = &prompt["input"];
    let text = input.as_str().or_else(|| input["instructions"].as_str()).expect("literal text or Skill instructions");
    let marker = "[Prompt config instructions]";
    let Some(start) = text.find(marker) else {
        return text;
    };
    let prefix = &text[..start];
    if let Some(body) = prefix.strip_suffix("\n\n") {
        body
    } else {
        assert!(prefix.is_empty());
        prefix
    }
}

/// 服务端配置：把某个夹具批处理绑定为“启动”操作，并使用配置的工作目录。
///
/// 只驱动“启动”的测试不需要区分两个操作，因此“停止”先绑定同一个目标；
/// 需要两个不同目标的测试自己改写 `operations.stop`。关机倒计时取配置缺省的 10 秒；
/// 需要驱动实际到期的用例用 [`config_with_countdown`]。
pub fn config(script: &Path, working_directory: &Path) -> pi_argonauts::Config {
    config_with_countdown(script, working_directory, 10)
}

pub fn load_local_config(mut config: pi_argonauts::Config, directory: &Path, local: &str) -> pi_argonauts::Config {
    let local_file = Path::new("config.toml");
    std::fs::write(directory.join(local_file), local).unwrap();
    config.local_file = Some(local_file.into());
    let main = directory.join("pi-argonauts.toml");
    std::fs::write(&main, toml::to_string(&config.to_document().unwrap()).unwrap()).unwrap();
    pi_argonauts::Config::load(&main).unwrap()
}

/// Isolated extension files retain the delivered catalog IDs without machine paths.
pub fn test_metadata_file() -> PathBuf {
    static METADATA: std::sync::LazyLock<TempDir> = std::sync::LazyLock::new(|| {
        let root = TempDir::new("isolated metadata extensions");
        let mut metadata: toml::Value = toml::from_str(include_str!("../../../meta-data/task-options.toml")).unwrap();
        for extension in metadata["extensions"].as_array_mut().unwrap() {
            let file = root.path().join(format!("{}.ts", extension["id"].as_str().unwrap()));
            std::fs::write(&file, "// isolated extension fixture\n").unwrap();
            extension["entrypoint"] = toml::Value::String(file.to_string_lossy().into_owned());
        }
        std::fs::write(root.path().join("options.toml"), toml::to_string(&metadata).unwrap()).unwrap();
        root
    });
    METADATA.path().join("options.toml")
}

pub fn official_host(
    active: &str,
    workspace: &str,
    executable: &Path,
    core: &Path,
) -> pi_argonauts::config::AgentHostConfig {
    let config = if active == "app" {
        serde_json::json!({"workspace_name":workspace,"app_executable":executable,"core_executable":core})
    } else {
        serde_json::json!({"workspace_name":workspace,"executable":executable})
    };
    let entry = repo_fixtures_dir().parent().unwrap().join(format!("agent-host/herdr-{active}/index.mts"));
    serde_json::from_value(
        serde_json::json!({"active": active,"implementations":{(active):{"entry":entry,"config":config}}}),
    )
    .unwrap()
}

pub fn tui(executable: &Path) -> pi_argonauts::config::AgentHostConfig {
    official_host("tui", "bot-playground", executable, executable)
}

pub fn host_executable(config: &pi_argonauts::Config) -> &Path {
    let host = &config.agent_host;
    let settings = &host.implementations[&host.active].config;
    Path::new(
        settings
            .get("executable")
            .or_else(|| settings.get("app_executable"))
            .and_then(toml::Value::as_str)
            .unwrap_or_default(),
    )
}

/// 与 [`config`] 同形，但显式指定关机倒计时秒数。
pub fn config_with_countdown(script: &Path, working_directory: &Path, countdown_seconds: u32) -> pi_argonauts::Config {
    assert!(
        working_directory.starts_with(std::env::temp_dir()),
        "test runtime data requires a temporary working directory: {}",
        working_directory.display()
    );
    let data_directory = working_directory.join(".data");
    let binding = || pi_argonauts::OperationBinding {
        script: script.to_path_buf(),
        working_directory: working_directory.to_path_buf(),
    };
    pi_argonauts::Config {
        local_file: None,
        roots: pi_argonauts::paths::Roots::default(),
        values: Default::default(),
        source: Default::default(),
        base_directory: repo_fixtures_dir().parent().unwrap().to_path_buf(),
        static_directory: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("static"),
        listen_addr: "0.0.0.0:0".to_string(),
        proxy: None,
        operations: pi_argonauts::Operations { start: binding(), stop: binding(), app: None },
        mdns: pi_argonauts::MdnsConfig::default(),
        shutdown: pi_argonauts::ShutdownConfig {
            countdown_seconds: pi_argonauts::CountdownSeconds::new(countdown_seconds).expect("测试用的倒计时秒数必须合法"),
        },
        // 会话窗口在这些用例里不是受测对象：取缺省（在线 10 秒、离线保留 30 秒）。
        // 需要驱动配置窗口的用例自己解析 TOML 并注入策略（见 `session_window_config.rs`）。
        sessions: pi_argonauts::SessionsConfig::default(),
        docks: pi_argonauts::DocksConfig {
            registry_file: data_directory.join("docks.json"),
            ..pi_argonauts::DocksConfig::default()
        },
        // Task 定义与运行数据分开，需要写入的用例自行指定位置。
        tasks: pi_argonauts::TasksConfig { metadata_file: test_metadata_file(), ..pi_argonauts::TasksConfig::default() },
        node: Some("node".into()),
        agent_host: tui(Path::new("herdr")),
        pi_durable: None,
        // Git 命令时限在这些用例里取缺省 300 秒；需要更短时限的用例自己改写。
        git: pi_argonauts::GitConfig::default(),
        scheduler: pi_argonauts::SchedulerConfig {
            run_directory: data_directory.join("workflow-runs"),
            ..pi_argonauts::SchedulerConfig::default()
        },
        suites: pi_argonauts::config::SuitesConfig {
            directory: working_directory.join("suites"),
            generated_directory: data_directory.join("suites"),
        },
        data_directory,
        toolchain: Default::default(),
    }
}

pub fn write_suite(directory: &Path, id: &str, definition: serde_json::Value) -> PathBuf {
    let package = directory.join(id);
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("suite.json"), definition.to_string()).unwrap();
    package
}

/// 经 HTTP interface 请求一个固定操作：裸 POST，不带请求体或查询串。
pub async fn post_operation(app: axum::Router, name: &str) -> (axum::http::StatusCode, serde_json::Value) {
    let request =
        Request::builder().method("POST").uri(format!("/api/operations/{name}")).body(Body::empty()).expect("构造请求");
    let response = app.oneshot(request).await.expect("请求固定操作");
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.expect("读取响应体");
    (status, serde_json::from_slice(&bytes).expect("响应体是 JSON"))
}

/// Release a fixture launch using its actual terminal correlation, a native
/// identity report, and a successful managed registration.
pub async fn report_ready(
    server: &TestServer,
    herdr: &HerdrFixture,
    harness: &str,
    cwd: &str,
    id: &str,
    file: Option<&Path>,
) -> AgentCredentials {
    let data = launch_report_data(herdr, harness, cwd, file);
    let identity = report_launch(server, herdr, harness, cwd, id, file, "launch_identity").await;
    assert_eq!(identity.status, 200, "launch_identity: {}", identity.body);
    let agent = herdr.register_input(server.addr(), id, &data).await;
    let ready = report_launch(server, herdr, harness, cwd, id, file, "launch_ready").await;
    assert_eq!(ready.status, 200, "launch_ready: {}", ready.body);
    agent
}

pub async fn register_launch(addr: SocketAddr, id: &str, report: &serde_json::Value) -> AgentCredentials {
    let agent = AgentCredentials::register(
        addr,
        id,
        serde_json::json!({
            "cwd":report["cwd"],"harness":report["harness"],"pid":report["pid"],"sessionFile":report["sessionFile"],
            "launch":{"launchId":report["launchId"]},
        }),
    )
    .await;
    let confirmation = agent.event(addr, "heartbeat", None).await;
    assert_eq!(confirmation.status, 200, "{}", confirmation.body);
    agent
}

pub async fn report_history_write_failure(addr: SocketAddr, herdr: &HerdrFixture, harness: &str, cwd: &str, id: &str) {
    assert!(wait_until(Duration::from_secs(5), || herdr.path().join("started.jsonl").is_file()).await);
    let report = launch_report_data(herdr, harness, cwd, None);
    for kind in ["launch_identity", "launch_ready"] {
        let body = serde_json::json!({"kind":kind,"sessionId":id,"data":report});
        let response = post_json_over_tcp(addr, "/api/sessions/events", &body.to_string()).await;
        assert_eq!(response.status, 200, "{}", response.body);
    }
    let register = serde_json::json!({"kind":"register", "sessionId":id, "data":{
        "cwd":cwd, "harness":harness, "pid":report["pid"], "forkSources":[{"kind":"root","sessionId":id}],
        "launch":{"launchId":report["launchId"]},
    }});
    let response = post_json_over_tcp(addr, "/api/sessions/events", &register.to_string()).await;
    assert_eq!(response.status, 500, "{}", response.body);
    let body: serde_json::Value = serde_json::from_str(&response.body).unwrap();
    assert_eq!(body["code"], "history-save-failed");
    assert!(body.get("token").is_none());
}

pub async fn report_launch(
    server: &TestServer,
    herdr: &HerdrFixture,
    harness: &str,
    cwd: &str,
    id: &str,
    file: Option<&Path>,
    kind: &str,
) -> HttpResponse {
    let data = launch_report_data(herdr, harness, cwd, file);
    let body = serde_json::json!({"kind":kind,"sessionId":id,"data":data});
    post_json_over_tcp(server.addr(), "/api/sessions/events", &body.to_string()).await
}

fn launch_report_data(herdr: &HerdrFixture, harness: &str, cwd: &str, file: Option<&Path>) -> serde_json::Value {
    let records = read_json_lines(&herdr.path().join("tab-launches.jsonl"));
    let launch = records.last().expect("fixture launch correlation");
    let started = read_json_lines(&herdr.path().join("started.jsonl"));
    let process = started.iter().find(|entry| entry["pane_id"] == launch["pane"]).expect("fixture harness process");
    serde_json::json!({"launchId":launch["launch"],"harness":harness,
        "cwd":cwd,"pid":process["pid"],"sessionFile":file})
}

/// 经 HTTP interface 请求“启动”操作。
pub async fn post_start(app: axum::Router) -> (axum::http::StatusCode, serde_json::Value) {
    post_operation(app, "start").await
}

/// 在临时端口上真实监听 HTTP 的测试服务器，提供与交付运行时同一份 `pi_argonauts::app`。
///
/// 与 `post_operation`（在进程内直接把请求交给 Router）不同，这里的每个请求都经独立 TCP 连接发出，
/// 因此“多个客户端同时提交”来自真正独立的 HTTP 客户端：既覆盖多页面/多设备同时提交的实际情况，
/// 也不经过任何页面与按钮状态。
pub struct TestServer {
    addr: SocketAddr,
    serving: tokio::task::JoinHandle<()>,
}

impl TestServer {
    /// 在 `127.0.0.1` 的临时端口上启动应用。
    pub async fn start(config: &pi_argonauts::Config) -> Self {
        let sessions = pi_argonauts::sessions::SessionsState::with_policy(config.sessions.policy());
        let (app, state) = pi_argonauts::app_with_state(
            config,
            std::sync::Arc::new(pi_argonauts::SystemPowerOff),
            std::sync::Arc::new(sessions),
        );
        let server = Self::start_with_state(app, &state).await;
        let executable = host_executable(config);
        if executable.file_stem().and_then(|stem| stem.to_str()) == Some("herdr-fixture") {
            std::fs::write(executable.with_file_name("launch_endpoint.txt"), server.addr.to_string()).unwrap();
        }
        server
    }

    /// Start a configured router and attach its listener so it can execute workflow scripts.
    pub async fn start_with_state(app: axum::Router, state: &pi_argonauts::AppState) -> Self {
        Self::bind_app_on(SocketAddr::from(([127, 0, 0, 1], 0)), app, Some(state))
    }

    /// 在 `127.0.0.1` 的临时端口上启动**给定的应用**（例如注入了记录型关机动作的应用）。
    /// 不登记脚本服务地址；需要执行 workflow 脚本时使用 `start_with_state`。
    pub async fn start_app(app: axum::Router) -> Self {
        Self::start_app_on(SocketAddr::from(([127, 0, 0, 1], 0)), app).await
    }

    /// 在指定的回环地址上启动应用；即使手动网络授权已设置，普通入口也拒绝非回环监听。
    pub async fn start_app_on(bind: SocketAddr, app: axum::Router) -> Self {
        assert!(bind.ip().is_loopback(), "普通测试只允许回环（loopback）监听：{bind}；真实网卡验收请使用手动入口");
        Self::bind_app_on(bind, app, None)
    }

    /// 仅供显式手动运行的真实网卡验收使用，在绑定前检查网络授权。
    ///
    /// 通过 scripts/run-mdns-tests.ps1 运行；绑定本机网卡后，同机连接的 TCP 来源也是该网卡地址。
    pub async fn start_manual_app_on(bind: SocketAddr, app: axum::Router) -> Self {
        assert_eq!(
            std::env::var("PI_ARGONAUTS_MANUAL_NETWORK").as_deref(),
            Ok("1"),
            "真实网卡验收必须经手动入口授权：PI_ARGONAUTS_MANUAL_NETWORK=1"
        );
        Self::bind_app_on(bind, app, None)
    }

    fn bind_app_on(bind: SocketAddr, app: axum::Router, state: Option<&pi_argonauts::AppState>) -> Self {
        let listener = std::net::TcpListener::bind(bind).expect("绑定测试监听端口");
        listener.set_nonblocking(true).unwrap();
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        if let Some(state) = state {
            state.attach_listener(&listener).expect("登记测试脚本服务地址");
        }
        let addr = listener.local_addr().expect("读取测试监听地址");
        let serving = tokio::spawn(async move {
            // 与交付运行时同一份装配：会话事件写入的来源校验靠连接信息拿到 TCP 对端地址。
            let _ = axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await;
        });
        TestServer { addr, serving }
    }

    /// 监听地址，用于构造独立的 HTTP 客户端。
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.serving.abort();
    }
}

/// Reserve a numeric high loopback port for an owned process or receiver.
pub fn reserve_high_loopback() -> std::net::TcpListener {
    static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    let reservation = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let start = (std::process::id() as u16).wrapping_add(reservation.wrapping_mul(64));
    (0_u16..64)
        .find_map(|offset| {
            let port = 49152 | (start.wrapping_add(offset) & 0x3fff);
            match std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)) {
                Ok(listener) => Some(listener),
                Err(error)
                    if matches!(error.kind(), std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied) =>
                {
                    None
                }
                Err(error) => panic!("loopback port reservation failed: {error}"),
            }
        })
        .expect("available high loopback port")
}

/// 一次真实 HTTP 请求的响应。
#[derive(Debug, Clone)]
pub struct HttpResponse {
    /// HTTP 状态码。
    pub status: u16,
    /// 响应头（名已转小写，用于大小写不敏感地查找）。
    pub headers: Vec<(String, String)>,
    /// 响应体。
    pub body: String,
}

/// 经一条新的 TCP 连接提交一次裸 POST：只带路径，没有查询串、没有请求体。
///
/// 这是最小的 HTTP/1.1 客户端：请求与页面无关，也不经过任何前端代码。
pub async fn post_over_tcp(addr: SocketAddr, path: &str) -> HttpResponse {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("连接测试服务器");
    let request = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
    stream.write_all(request.as_bytes()).await.expect("发送操作请求");
    stream.flush().await.expect("发送操作请求");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("读取响应");
    parse_response(&raw)
}

/// 经一条新的 TCP 连接提交一次裸 GET：只带路径，没有查询串、没有请求体。
///
/// 与 [`post_over_tcp`] 同一形态（真实 TCP、不经过任何前端代码），用于只读列表的独立观察。
pub async fn get_over_tcp(addr: SocketAddr, path: &str) -> HttpResponse {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("连接测试服务器");
    let request = format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.expect("发送读取请求");
    stream.flush().await.expect("发送读取请求");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("读取响应");
    parse_response(&raw)
}

/// 经一条新的 TCP 连接提交一次带 JSON 请求体的 POST。
///
/// 与 `post_over_tcp` 同一形态（真实 TCP、不经过任何前端代码），只是请求面从空请求体换成
/// `Content-Type: application/json` 加一段请求体：会话事件接口的请求面就是一条 JSON 事件。
pub async fn post_json_over_tcp(addr: SocketAddr, path: &str, body: &str) -> HttpResponse {
    request_json_over_tcp(addr, "POST", path, Some(body)).await
}

pub fn launch_commit_path(preview: &HttpResponse) -> String {
    let value: serde_json::Value = serde_json::from_str(&preview.body).unwrap();
    format!("/api/workflow/launches/{}/commit", value["previewId"].as_str().unwrap())
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCredentials {
    pub agent_id: String,
    pub token: String,
}

impl AgentCredentials {
    pub fn from_registration(response: &HttpResponse) -> Self {
        if response.status != 200 {
            let error: serde_json::Value = serde_json::from_str(&response.body).unwrap_or_default();
            panic!("registration rejected: HTTP {}, code {}", response.status, error["code"]);
        }
        serde_json::from_str(&response.body).expect("public registration credentials")
    }

    /// The fixture represents an explicitly observed root unless the caller supplies a source chain.
    pub async fn register(addr: SocketAddr, session_id: &str, mut data: serde_json::Value) -> Self {
        data.as_object_mut()
            .expect("registration data")
            .entry("forkSources")
            .or_insert_with(|| serde_json::json!([{"kind":"root","sessionId":session_id}]));
        let body = serde_json::json!({"kind":"register", "sessionId":session_id, "data":data});
        Self::from_registration(&post_json_over_tcp(addr, "/api/sessions/events", &body.to_string()).await)
    }

    pub async fn request(&self, addr: SocketAddr, method: &str, path: &str, body: Option<&str>) -> HttpResponse {
        request_json_with_headers(addr, method, path, body, &self.headers()).await
    }

    fn headers(&self) -> String {
        format!("x-argo-agent-id: {}\r\nAuthorization: Bearer {}\r\n", self.agent_id, self.token)
    }

    pub async fn event(&self, addr: SocketAddr, kind: &str, data: Option<serde_json::Value>) -> HttpResponse {
        let mut body = serde_json::json!({"kind":kind, "agentId":self.agent_id});
        if let Some(data) = data {
            body["data"] = data;
        }
        self.request(addr, "POST", "/api/sessions/events", Some(&body.to_string())).await
    }

    pub fn selection(&self, session_id: &str, harness: &str) -> serde_json::Value {
        agent_selection(&self.agent_id, session_id, harness)
    }
}

pub async fn register_working_monitor(addr: SocketAddr, native_id: &str, harness: &str) -> AgentCredentials {
    use serde_json::json;
    let agent = AgentCredentials::register(addr, native_id, json!({"cwd":"C:/current","harness":harness})).await;
    let state = agent.event(addr, "state", Some(json!({"value":"working"}))).await;
    assert_eq!(state.status, 200, "{}", state.body);
    let monitor =
        post_json_over_tcp(addr, "/api/shutdown/monitor", &json!({"agentId":agent.agent_id,"selected":true}).to_string())
            .await;
    assert_eq!(monitor.status, 200, "{}", monitor.body);
    agent
}

pub fn agent_selection(agent_id: &str, session_id: &str, harness: &str) -> serde_json::Value {
    serde_json::json!({"agentId":agent_id, "sessionId":session_id, "harness":harness})
}

impl HerdrFixture {
    pub async fn register_input(&self, addr: SocketAddr, id: &str, data: &serde_json::Value) -> AgentCredentials {
        let agent = AgentCredentials::register(
            addr,
            id,
            serde_json::json!({
                "cwd":data["cwd"], "harness":data["harness"], "pid":data["pid"], "sessionFile":data["sessionFile"],
                "launch":{"launchId":data["launchId"]},
                "inputPort": self.receiver.as_ref().unwrap().addr().port(),
            }),
        )
        .await;
        let receipt = serde_json::json!({"sessionId":id,"agentId":agent.agent_id,"token":agent.token});
        use std::io::Write;
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path().join("agent-registrations.jsonl"))
            .unwrap()
            .write_all(format!("{receipt}\n").as_bytes())
            .unwrap();
        assert_eq!(agent.event(addr, "heartbeat", None).await.status, 200);
        agent
    }

    pub fn agent_registration(&self, session_id: &str) -> AgentCredentials {
        read_json_lines(&self.path().join("agent-registrations.jsonl"))
            .into_iter()
            .rev()
            .find(|row| row["sessionId"] == session_id)
            .map(|row| serde_json::from_value(row).expect("fixture registration credentials"))
            .unwrap_or_else(|| panic!("fixture did not register native session {session_id}"))
    }
}

/// 经一条新的 TCP 连接提交任意方法的 JSON 请求。
///
/// `body` 为 `None` 时不带请求体（删除 Task 就是这种封闭请求）；否则带
/// `Content-Type: application/json` 与给定请求体。调用方仍是独立 TCP 客户端，
/// 不经过任何前端代码或页面状态。
pub async fn request_json_over_tcp(addr: SocketAddr, method: &str, path: &str, body: Option<&str>) -> HttpResponse {
    request_json_with_origin(addr, method, path, body, None).await
}

pub async fn request_json_with_origin(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    origin: Option<&str>,
) -> HttpResponse {
    let headers = origin.map_or_else(String::new, |origin| format!("Origin: {origin}\r\n"));
    request_json_with_headers(addr, method, path, body, &headers).await
}

async fn request_json_with_headers(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&str>,
    headers: &str,
) -> HttpResponse {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let mut stream = tokio::net::TcpStream::connect(addr).await.expect("连接测试服务器");
    let request = match body {
        Some(body) => format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{headers}Connection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ),
        None => format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\n{headers}Connection: close\r\nContent-Length: 0\r\n\r\n"
        ),
    };
    stream.write_all(request.as_bytes()).await.expect("发送请求");
    stream.flush().await.expect("发送请求");

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.expect("读取响应");
    parse_response(&raw)
}

/// 一条已经发出操作请求、但**尚未读取任何响应**的 HTTP 连接。
///
/// 与 `post_over_tcp`（发完请求一直读到连接结束）不同，这里把连接留在调用者手里：调用者可以在
/// 脚本仍在执行时主动关闭这条 socket，从而制造“客户端中途断线”这一真实情形。关闭是本进程真实的
/// TCP 断开，不是对取消的模拟，也不经过页面、按钮状态或任何前端代码。
pub struct OpenRequest {
    stream: tokio::net::TcpStream,
}

impl OpenRequest {
    /// 经一条新的 TCP 连接提交一次裸 POST，但不等待响应。
    pub async fn submit(addr: SocketAddr, path: &str) -> Self {
        use tokio::io::AsyncWriteExt;

        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("连接测试服务器");
        let request = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
        stream.write_all(request.as_bytes()).await.expect("发送操作请求");
        stream.flush().await.expect("发送操作请求");
        OpenRequest { stream }
    }

    /// 客户端主动中止连接：关闭 socket，不再读取属于这次请求的任何响应，
    /// 也不发任何“取消”请求——断线只是断线。
    pub fn abort(self) {
        drop(self.stream);
    }
}

/// 一条已经发出带 JSON 请求体的 POST、但尚未读取任何响应的连接。
///
/// 用于制造“提交请求已被服务端接受，客户端在结果返回前断线”的真实情形。
pub struct OpenJsonRequest {
    stream: tokio::net::TcpStream,
}

impl OpenJsonRequest {
    /// 经一条新的 TCP 连接提交 JSON POST，但不等待响应。
    pub async fn submit(addr: SocketAddr, path: &str, body: &str) -> Self {
        Self::submit_with_headers(addr, path, body, "").await
    }

    pub async fn submit_authenticated(addr: SocketAddr, path: &str, body: &str, agent: &AgentCredentials) -> Self {
        Self::submit_with_headers(addr, path, body, &agent.headers()).await
    }

    async fn submit_with_headers(addr: SocketAddr, path: &str, body: &str, headers: &str) -> Self {
        use tokio::io::AsyncWriteExt;

        let mut stream = tokio::net::TcpStream::connect(addr).await.expect("连接测试服务器");
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\n{headers}Connection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.expect("发送请求");
        stream.flush().await.expect("发送请求");
        OpenJsonRequest { stream }
    }

    /// 读取已发出请求的真实响应；可由调用方持有 future 跨越受控事件屏障。
    pub async fn response(mut self) -> HttpResponse {
        use tokio::io::AsyncReadExt;
        let mut raw = Vec::new();
        self.stream.read_to_end(&mut raw).await.expect("读取响应");
        parse_response(&raw)
    }

    /// 客户端主动中止连接，不读取属于这次请求的任何响应。
    pub fn abort(self) {
        drop(self.stream);
    }
}

fn parse_response(raw: &[u8]) -> HttpResponse {
    let head_end = raw.windows(4).position(|window| window == b"\r\n\r\n").expect("响应必须包含头部结束空行") + 4;
    let (head, body) = raw.split_at(head_end);
    let head = String::from_utf8_lossy(head).into_owned();

    let mut lines = head.lines();
    let status_line = lines.next().expect("响应必须包含状态行");
    let status: u16 =
        status_line.split_whitespace().nth(1).expect("状态行必须包含状态码").parse().expect("状态码必须是数字");
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            line.split_once(':').map(|(name, value)| (name.trim().to_lowercase(), value.trim().to_string()))
        })
        .collect();

    let chunked =
        headers.iter().any(|(name, value)| name == "transfer-encoding" && value.to_lowercase().contains("chunked"));
    let body = if chunked { decode_chunked(body) } else { body.to_vec() };

    HttpResponse { status, headers, body: String::from_utf8_lossy(&body).into_owned() }
}

/// 解码 `Transfer-Encoding: chunked` 响应体（Axum 只在流式响应上使用它）。
fn decode_chunked(mut rest: &[u8]) -> Vec<u8> {
    let mut decoded = Vec::new();
    loop {
        let Some(line_end) = rest.windows(2).position(|window| window == b"\r\n") else {
            break;
        };
        let size_field = String::from_utf8_lossy(&rest[..line_end]);
        let size_field = size_field.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size_field, 16).unwrap_or(0);
        rest = &rest[line_end + 2..];
        if size == 0 {
            break;
        }
        let take = size.min(rest.len());
        decoded.extend_from_slice(&rest[..take]);
        rest = if rest.len() >= take + 2 { &rest[take + 2..] } else { &[] };
    }
    decoded
}

/// `CREATE_NO_WINDOW`：与后端一致的无窗口启动标志。
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 以与后端相同的真实机制调用一个批处理：`cmd.exe /C <script>`，关闭标准输入输出并等待结束。
pub async fn run_batch(script: &Path, working_directory: &Path, env: &[(&str, &str)]) -> Option<i32> {
    let mut command = tokio::process::Command::new("cmd.exe");
    command
        .arg("/C")
        .arg(script)
        .current_dir(working_directory)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    for (key, value) in env {
        command.env(key, value);
    }
    command.status().await.expect("启动批处理").code()
}

/// 同步版本，用于测试清理路径（`Drop` 中不能 await）。
pub fn run_batch_blocking(script: &Path, working_directory: &Path, env: &[(&str, &str)]) -> std::process::Output {
    run_batch_blocking_args(script, working_directory, &[], env)
}

/// 同步版本，并允许向批处理追加参数（`stop-fixtures.bat` 用它把宽限秒数转发给结束脚本）。
pub fn run_batch_blocking_args(
    script: &Path,
    working_directory: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> std::process::Output {
    let mut command = std::process::Command::new("cmd.exe");
    command
        .arg("/C")
        .arg(script)
        .args(args)
        .current_dir(working_directory)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    for (key, value) in env {
        command.env(key, value);
    }
    command.output().expect("运行批处理")
}

/// 进程是否仍在运行（`tasklist` 是 Windows 上不依赖夹具自身的观测方式）。
pub fn process_is_alive(pid: u32) -> bool {
    let output = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .output()
        .expect("运行 tasklist");
    String::from_utf8_lossy(&output.stdout).contains(&format!(",\"{pid}\","))
}

/// 等待条件成立，超时返回 `false`。
pub async fn wait_until<F>(timeout: Duration, mut condition: F) -> bool
where
    F: FnMut() -> bool,
{
    let deadline = Instant::now() + timeout;
    loop {
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// 路径比较：忽略大小写、分隔符与结尾反斜杠差异。
pub fn same_path(left: &Path, right: &Path) -> bool {
    let normalize = |path: &Path| path.display().to_string().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    normalize(left) == normalize(right)
}
