//! Shared Herdr CLI transport and workspace queries. Commands use separate
//! arguments without a shell. Never replay a write on a missing receipt.

use std::sync::Arc;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde_json::Value;
use tokio::process::Command;

use crate::config::{HerdrBackend, HerdrConfig};

use super::app::AppHost;

use super::{HerdrError, herdr_host::{AgentHost, TuiHost, WorkspaceKind}};

/// 查询命令的时限：Workspace 列表必须很快返回，否则按 Herdr 不可达处理。
pub(super) const QUERY_TIMEOUT: Duration = Duration::from_secs(15);

/// 与固定操作相同的无控制台窗口启动标志。
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 一个 Herdr Workspace 的公开身份。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: String,
    pub label: String,
}

/// Owned wire rows, with each adapter identifying its two placement fields.
pub(super) struct WorkspaceInventory {
    pub records: Vec<Value>,
    pub command: &'static str,
    pub id_key: &'static str,
    pub name_key: &'static str,
}

impl WorkspaceInventory {
    fn entries(&self) -> impl Iterator<Item = (&str, &str)> {
        self.records.iter().filter_map(|entry| Some((
            nonempty(entry.get(self.id_key))?,
            nonempty(entry.get(self.name_key))?,
        )))
    }

    pub(super) fn error(&self, detail: &str) -> HerdrError {
        HerdrError::UnexpectedResponse { command: self.command, detail: detail.into() }
    }
}

/// 新建 Tab 后由 Herdr 返回的对象标识；两个标识都取自响应，不按名称或序号猜测。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedTab {
    pub tab_id: String,
    pub pane_id: String,
}

#[derive(Debug, Clone)]
enum Host {
    Tui(Arc<TuiHost>),
    App(Arc<AppHost>),
    #[cfg(windows)]
    Worker(Arc<super::worker::Worker>),
}

/// 生产用的 Herdr 控制；运行期间只持有所选宿主的可执行路径。
#[derive(Debug, Clone)]
pub struct HerdrClient {
    host: Host,
    workspace_name: String,
}

impl HerdrClient {
    pub fn new(config: &HerdrConfig) -> Self {
        Self {
            host: match config.backend {
                HerdrBackend::Tui => Host::Tui(Arc::new(TuiHost { executable: config.executable.clone() })),
                HerdrBackend::App => Host::App(Arc::new(AppHost::new(config.app_executable.clone(), config.core_executable.clone()))),
            },
            workspace_name: config.workspace_name.clone(),
        }
    }

    pub(crate) fn configured(config: &crate::Config) -> anyhow::Result<Self> {
        let Some(host) = &config.agent_host else { return Ok(Self::new(&config.herdr)); };
        #[cfg(not(windows))]
        anyhow::bail!("AgentHost requires Windows");
        #[cfg(windows)]
        Ok(Self {
            host: Host::Worker(Arc::new(super::worker::Worker::start(config, host)?)),
            workspace_name: String::new(),
        })
    }

    /// 目标 Workspace 名称（启动日志与诊断使用）。
    pub fn workspace_name(&self) -> &str {
        &self.workspace_name
    }

    pub(crate) fn agent_host(&self) -> Arc<dyn AgentHost> {
        match &self.host {
            Host::Tui(host) => host.clone(),
            Host::App(host) => host.clone(),
            #[cfg(windows)]
            Host::Worker(host) => host.clone(),
        }
    }

    pub(crate) fn placement_kind(&self) -> Option<WorkspaceKind> {
        match self.host {
            Host::Tui(_) => Some(WorkspaceKind::Workspace),
            Host::App(_) => Some(WorkspaceKind::Space),
            #[cfg(windows)]
            Host::Worker(_) => None,
        }
    }

    pub(crate) fn workspace_kind(&self) -> &'static str {
        match self.placement_kind() {
            Some(WorkspaceKind::Workspace) => "Workspace",
            Some(WorkspaceKind::Space) => "Space",
            None => "AgentHost",
        }
    }

    /// 按本次目标名称精确查找唯一容器；焦点与顺序都不参与选择。
    pub async fn workspace(&self, name: &str) -> Result<Workspace, HerdrError> {
        let inventory = self.workspace_inventory().await?;
        let mut matches = inventory.entries().filter(|(_, label)| *label == name);
        let (id, label) = matches.next().ok_or_else(|| HerdrError::WorkspaceNotFound { name: name.into() })?;
        let count = matches.count() + 1;
        if count != 1 {
            return Err(HerdrError::WorkspaceAmbiguous { name: name.into(), matches: count });
        }
        Ok(Workspace { id: id.into(), label: label.into() })
    }

    /// Display-only inventory; callers must retain saved IDs when labels are unavailable.
    pub(crate) async fn workspace_labels(&self) -> Result<Vec<Workspace>, HerdrError> {
        let inventory = self.workspace_inventory().await?;
        Ok(inventory.entries().map(|(id, label)| Workspace { id: id.into(), label: label.into() }).collect())
    }

    /// Only a successful inventory with valid IDs can prove the original ID is absent.
    pub(crate) async fn workspace_by_id(&self, id: &str) -> Result<Option<Workspace>, HerdrError> {
        let inventory = self.workspace_inventory().await?;
        let mut original = None;
        for entry in &inventory.records {
            let entry_id = nonempty(entry.get(inventory.id_key))
                .ok_or_else(|| inventory.error("容器缺少 ID，无法确认原位置"))?;
            let label = nonempty(entry.get(inventory.name_key))
                .ok_or_else(|| inventory.error("容器缺少名称，无法确认原位置"))?;
            if entry_id == id && original.replace(label).is_some() {
                return Err(inventory.error("原容器 ID 重复"));
            }
        }
        Ok(original.map(|label| Workspace { id: id.into(), label: label.into() }))
    }

    pub(super) async fn workspace_inventory(&self) -> Result<WorkspaceInventory, HerdrError> {
        match &self.host {
            Host::App(host) => host.inventory().await,
            Host::Tui(host) => host.inventory().await,
            #[cfg(windows)]
            Host::Worker(_) => Err(HerdrError::Unsupported("Herdr Workspace")),
        }
    }

    /// Only exact checkout metadata proves ownership; labels and path basenames do not.
    pub(crate) async fn main_worktree_for(&self, cwd: &str, timeout: Duration) -> Result<Option<String>, HerdrError> {
        if !matches!(self.host, Host::Tui(_)) {
            // App does not expose the exact checkout ownership evidence needed here.
            return Ok(None);
        }
        let inventory = self.workspace_inventory().await?;
        let mut roots = Vec::new();
        for entry in &inventory.records {
            let Some(checkout) = nonempty(entry.pointer("/worktree/checkout_path")) else { continue; };
            if !crate::zones::same_path(&crate::zones::display_path(Path::new(checkout)), &crate::zones::display_path(Path::new(cwd))) { continue; }
            let Some(key) = nonempty(entry.pointer("/worktree/repo_key")) else { continue; };
            let key = PathBuf::from(key);
            if !key.is_absolute() || !key.is_dir() { continue; }
            let root = tokio::task::spawn_blocking(move || {
                // Bind Git to the reported metadata directory itself: ordinary
                // discovery from a path inside a checkout is not ownership proof.
                let output = crate::zones::git::run_git(&key, &["--git-dir=.", "worktree", "list", "--porcelain", "-z"], timeout).ok()?;
                if !output.status.success() { return None; }
                let text = std::str::from_utf8(&output.stdout).ok()?;
                let mut fields = text.split('\0');
                let root = fields.next()?.strip_prefix("worktree ")?;
                if fields.take_while(|field| !field.is_empty()).any(|field| field == "bare") { return None; }
                let root = crate::zones::display_path(Path::new(root));
                (Path::new(&root).is_absolute() && Path::new(&root).is_dir()).then_some(root)
            }).await.ok().flatten();
            if let Some(root) = root
                && !roots.iter().any(|known: &String| crate::zones::same_path(known, &root)) {
                roots.push(root);
            }
        }
        Ok(if roots.len() == 1 { roots.pop() } else { None })
    }

    pub(super) fn is_app(&self) -> bool { matches!(self.host, Host::App(_)) }
}

/// Run one selected executable and decode its JSON response without a shell.
pub(super) async fn run_cli(
    executable: &Path,
    command_name: &'static str,
    args: &[impl AsRef<std::ffi::OsStr>],
    timeout: Duration,
) -> Result<Value, HerdrError> {
    run_cli_command(Command::new(executable), executable, command_name, args, timeout).await
}

pub(super) async fn run_bound_core_cli(
    executable: &Path, endpoint: &str, command_name: &'static str, args: &[&str], timeout: Duration,
) -> Result<Value, HerdrError> {
    // hc connects first. If the listener disappeared, its implicit startup
    // must fail at state directory creation, even on platforms where status
    // itself can start a core. A regular file cannot contain that directory.
    #[cfg(windows)]
    let no_start = std::env::current_exe().map_err(|error| HerdrError::NotStarted(format!("无法禁止 hc 自动启动：{error}")))?;
    #[cfg(unix)]
    let no_start = Path::new("/dev/null");
    let mut command = Command::new(executable);
    command.env("HC_SOCKET", endpoint)
        .env("XDG_STATE_HOME", no_start)
        .env_remove("HC_SESSION")
        .env_remove("HC_TERMINAL_ID")
        .env_remove("HC_TERMINAL_SOCKET");
    run_cli_command(command, executable, command_name, args, timeout).await
}

async fn run_cli_command(
    mut command: Command, executable: &Path, command_name: &'static str,
    args: &[impl AsRef<std::ffi::OsStr>], timeout: Duration,
) -> Result<Value, HerdrError> {
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let child = command.spawn().map_err(|error| {
        HerdrError::NotStarted(format!(
            "无法启动 {}（{}）：{error}",
            executable.display(),
            command_name
        ))
    })?;

    let output = match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Err(_) => return Err(HerdrError::Timeout(command_name)),
        Ok(Err(error)) => {
            return Err(HerdrError::Unavailable(format!(
                "{command_name} 的进程无法观察结束：{error}"
            )));
        }
        Ok(Ok(output)) => output,
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        for stream in [stderr.trim(), stdout.trim()] {
            if let Ok(value) = serde_json::from_str::<Value>(stream) {
                if value.get("error").is_some() || value.get("code").is_some() {
                    return Err(response_error(command_name, &value));
                }
            }
        }
        let detail = stderr.trim().to_string();
        let detail = if detail.is_empty() {
            format!("进程退出状态为 {}", output.status)
        } else {
            detail
        };
        return Err(HerdrError::CommandFailed { command: command_name, message: detail });
    }

    let trimmed = stdout.trim();
    if trimmed.is_empty() {
        return Err(HerdrError::UnexpectedResponse {
            command: command_name,
            detail: "stdout 没有 JSON".to_string(),
        });
    }
    let value: Value = serde_json::from_str(trimmed).map_err(|error| HerdrError::UnexpectedResponse {
        command: command_name,
        detail: format!("stdout 不是单个 JSON 响应：{error}"),
    })?;
    if value.get("error").is_some() {
        return Err(response_error(command_name, &value));
    }
    Ok(value)
}

pub(super) fn nonempty(value: Option<&Value>) -> Option<&str> {
    value.and_then(Value::as_str).filter(|text| !text.trim().is_empty())
}

/// Herdr 自身的就绪等待也可超时；CLI 已退出不代表外部启动未发生。
/// 只按结构化 code 分类，不把错误描述中偶然出现的 timeout 当作超时。
fn response_error(command: &'static str, response: &Value) -> HerdrError {
    if !response["result"].is_null() {
        return HerdrError::UnexpectedResponse { command, detail: "回执同时包含成功结果和错误".into() };
    }
    let error = response.get("error").unwrap_or(response);
    if error.get("code").and_then(Value::as_str) == Some("timeout") {
        return HerdrError::Timeout(command);
    }
    let code = error.get("code").and_then(Value::as_str);
    let kind = error.get("kind").and_then(Value::as_str);
    let detail = error.as_str().or_else(|| error.get("message").and_then(Value::as_str));
    let message = match (code.or(kind), detail) {
        (Some(category), Some(detail)) => format!("{category}: {detail}"),
        (Some(detail), None) | (None, Some(detail)) => detail.to_owned(),
        (None, None) => "Herdr returned an error response".to_owned(),
    };
    match (command, code, kind) {
        // agent_pane_busy is emitted before the TUI writes the launch command.
        // agent_start_failed and transport errors can occur after that write.
        ("agent start", Some("agent_pane_busy"), None) => HerdrError::AgentStartRejected { message },
        // agent_not_ready comes from observing the named agent blocked on the expected terminal.
        ("agent start", Some("agent_not_ready"), None) => HerdrError::AgentStartedNotReady { message },
        _ => HerdrError::CommandFailed { command, message },
    }
}
