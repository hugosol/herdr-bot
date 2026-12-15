use std::{path::PathBuf, sync::Arc, time::Duration};

use futures_util::future::BoxFuture;
use super::{AgentHost, AgentLaunchEffect, AgentTarget, HerdrError, LaunchRequest, LaunchResult,
    LaunchVerificationError, NavigationTarget, OwnerEvidence, StartError, Terminal, WorkspaceKind};
use serde_json::Value;
use crate::herdr::{CreatedTab, NativeSession,
    client::{QUERY_TIMEOUT, WorkspaceInventory, nonempty, run_cli},
    identity::{self, native_error},
    launch::{self, CONNECT_BOT_ENTRYPOINT_ENV, LAUNCH_ID_ENV, TARGET_ID_ENV},
};

/// 新建 Tab 的时限。
const TAB_TIMEOUT: Duration = Duration::from_secs(20);
/// 启动 agent 的时限；Herdr CLI 自身的等待就绪上限是 30 秒，这里给它留出返回错误的余量。
const START_TIMEOUT: Duration = Duration::from_secs(40);
/// 启动 agent 时交给 Herdr CLI 的等待就绪上限（毫秒，CLI 允许 3000..=300000）。
const START_READY_TIMEOUT_MS: u32 = 30_000;
/// 提交初始指示的时限。超时不证明未提交，调用方必须保留这一不确定性。
const PROMPT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug)]
pub(in crate::herdr) struct TuiHost {
    pub(in crate::herdr) executable: PathBuf,
}

struct TuiTarget {
    host: Arc<TuiHost>,
    location: NavigationTarget,
    alias: String,
}

impl AgentHost for TuiHost {
    fn launch<'a>(self: Arc<Self>, request: LaunchRequest<'a>) -> BoxFuture<'a, LaunchResult> {
        Box::pin(async move {
            let workspace = request.herdr_workspace()?;
            let bootstrap = request.bootstrap;
            let env = [
                format!("{LAUNCH_ID_ENV}={}", bootstrap.launch_id),
                format!("{TARGET_ID_ENV}={}", bootstrap.target_id),
                format!("{CONNECT_BOT_ENTRYPOINT_ENV}={}", bootstrap.connect_bot_entrypoint),
            ];
            let tab = self.create_tui_tab(workspace, request.cwd, request.title, env).await
                .map_err(|error| (StartError::Tab(error), AgentLaunchEffect::NotStarted))?;
            let target = Arc::new(TuiTarget {
                host: self, location: NavigationTarget::new(workspace, tab), alias: crate::chats::new_agent_name(),
            });
            let bound: Arc<dyn AgentTarget> = target.clone();
            (request.on_target)(&bound).await;
            match target.host.start_agent(&target.alias, request.kind, &target.location.pane_id, request.args).await {
                Ok(effect) => Ok((bound, effect)),
                Err(error) => {
                    let effect = match error {
                        HerdrError::NotStarted(_) | HerdrError::AgentStartRejected { .. } => AgentLaunchEffect::NotStarted,
                        HerdrError::AgentStartedNotReady { .. } => AgentLaunchEffect::Started,
                        _ => AgentLaunchEffect::Unknown,
                    };
                    Err((StartError::Agent { target: bound, error }, effect))
                }
            }
        })
    }
}

impl AgentTarget for TuiTarget {
    fn terminal(&self) -> Option<Terminal<'_>> {
        Some(Terminal { kind: WorkspaceKind::Workspace, location: &self.location, agent_name: Some(&self.alias) })
    }

    fn verify<'a>(&'a self, owner: OwnerEvidence<'a>) -> BoxFuture<'a, Result<NativeSession, LaunchVerificationError>> {
        Box::pin(async move {
            let OwnerEvidence { kind, cwd, pid, id, file } = owner;
            let valid_cwd = |path: &str| launch::same_launch_path(path, cwd);
            let args = ["agent".into(), "get".into(), self.alias.clone()];
            let mut deadline = None;
            let agent = loop {
                let timeout = deadline.map_or(QUERY_TIMEOUT, |end: tokio::time::Instant| {
                    end.saturating_duration_since(tokio::time::Instant::now())
                });
                let mut observation = self.host.run("agent get", &args, timeout).await?;
                let agent = observation.pointer_mut("/result/agent").map(Value::take)
                    .ok_or_else(|| native_error("missing launched agent"))?;
                if NavigationTarget::from_agent(&agent)? != self.location {
                    return Err(native_error("TUI launch resolves to a different navigation target").into());
                }
                match agent.get("agent") {
                    Some(Value::String(observed)) if observed == kind => break agent,
                    None | Some(Value::Null) => {},
                    _ => return Err(native_error("TUI launch reports a different agent kind").into()),
                }
                // The correlated pane can exist before Herdr publishes its agent kind.
                // Wait only for that missing fact; never reuse a prior target observation.
                let now = tokio::time::Instant::now();
                let end = *deadline.get_or_insert(now + Duration::from_secs(3));
                let next = now + Duration::from_millis(100);
                if next >= end {
                    return Err(native_error("TUI launch did not publish an agent kind").into());
                }
                tokio::time::sleep_until(next).await;
            };
            let process = self.host.run("pane process-info", &["pane".into(), "process-info".into(), "--pane".into(), self.location.pane_id.clone()], QUERY_TIMEOUT).await?;
            let pane = process.pointer("/result/process_info").ok_or_else(|| native_error("missing pane process information"))?;
            if nonempty(pane.get("pane_id")) != Some(self.location.pane_id.as_str()) {
                return Err(native_error("reported owner is not the current TUI pane process").into());
            }
            let mut owns_process = false;
            if let Some(processes) = pane.get("foreground_processes").and_then(Value::as_array) {
                for process in processes {
                    if !nonempty(process.get("cwd")).or_else(|| nonempty(agent.get("foreground_cwd"))).is_some_and(valid_cwd) {
                        continue;
                    }
                    let Some(root) = process.get("pid").and_then(Value::as_u64).and_then(|pid| u32::try_from(pid).ok()) else { continue; };
                    // Windows launchers can leave the native agent in a child process
                    // while Herdr reports only the foreground job's root.
                    if root == pid || tokio::task::spawn_blocking(move || launch::process_is_descendant(root, pid)).await.unwrap_or(false) {
                        owns_process = true;
                        break;
                    }
                }
            }
            if !owns_process {
                return Err(native_error("reported owner is not the current TUI pane process").into());
            }
            if agent.get("agent_session").is_some_and(|value| !value.is_null()) {
                // The pane/process is independently matched. A bad official
                // reference is a host failure, not just an unusable report.
                let official = identity::native_from_agent(&agent, kind, tokio::time::Instant::now() + QUERY_TIMEOUT)
                    .await.map_err(LaunchVerificationError::OfficialIdentity)?;
                if !valid_cwd(&official.cwd) {
                    return Err(LaunchVerificationError::OfficialIdentity(native_error("official TUI identity cwd conflicts with launch directory")));
                }
                if official.session_id != id
                    || matches!((official.session_file.as_deref(), file), (Some(a), Some(b)) if !launch::same_launch_path(a,b))
                {
                    return Err(native_error("official TUI identity conflicts with launch report").into());
                }
                if official.session_file.is_some() || file.is_none() { return Ok(official); }
            }
            owner.reported_identity().await
        })
    }

    fn submit<'a>(&'a self, text: &'a str) -> BoxFuture<'a, Result<(), HerdrError>> {
        Box::pin(async move {
            let value = self.host.prompt_once(&self.alias, text).await?;
            if value.pointer("/result/type").and_then(Value::as_str) != Some("agent_prompted")
                || value.pointer("/result/agent/name").and_then(Value::as_str) != Some(self.alias.as_str())
            {
                return Err(HerdrError::UnexpectedResponse {
                    command: "agent prompt",
                    detail: "响应没有确认 result.agent 对应本次启动目标".into(),
                });
            }
            Ok(())
        })
    }

    fn focus(&self) -> BoxFuture<'_, Result<(), HerdrError>> {
        Box::pin(self.host.focus_target(&self.location))
    }

    fn close(&self) -> BoxFuture<'_, Result<(), HerdrError>> {
        Box::pin(self.host.close_tui_tab(&self.location.workspace_id, &self.location.tab_id))
    }
}

impl NavigationTarget {
    pub(super) fn from_agent(agent: &Value) -> Result<Self, HerdrError> {
        let field = |name| nonempty(agent.get(name)).map(str::to_owned)
            .ok_or_else(|| native_error("matched agent has incomplete navigation location"));
        Ok(Self { workspace_id: field("workspace_id")?, tab_id: field("tab_id")?, pane_id: field("pane_id")? })
    }
}

impl TuiHost {
    async fn run(&self, command: &'static str, args: &[String], timeout: Duration) -> Result<Value, HerdrError> {
        run_cli(&self.executable, command, args, timeout).await
    }

    pub(in crate::herdr) async fn inventory(&self) -> Result<WorkspaceInventory, HerdrError> {
        let mut value = self.run("workspace list", &["workspace".into(), "list".into()], QUERY_TIMEOUT).await?;
        let Some(Value::Array(records)) = value.pointer_mut("/result/workspaces").map(Value::take) else {
            return Err(HerdrError::UnexpectedResponse { command: "workspace list", detail: "响应缺少 result.workspaces 数组".into() });
        };
        Ok(WorkspaceInventory { records, command: "workspace list", id_key: "workspace_id", name_key: "label" })
    }

    async fn create_tui_tab(&self, workspace_id: &str, cwd: Option<&str>, label: &str, env: [String; 3]) -> Result<CreatedTab, HerdrError> {
        let mut args = vec!["tab".into(), "create".into(), "--workspace".into(), workspace_id.into()];
        if let Some(cwd) = cwd { args.extend(["--cwd".into(), cwd.into()]); }
        args.extend(["--label".into(), label.into(), "--no-focus".into()]);
        for value in env { args.extend(["--env".into(), value]); }
        let value = self
            .run(
                "tab create",
                &args,
                TAB_TIMEOUT,
            )
            .await?;

        let tab_id = value
            .pointer("/result/tab/tab_id")
            .and_then(Value::as_str)
            .ok_or_else(|| HerdrError::UnexpectedResponse {
                command: "tab create",
                detail: "响应缺少 result.tab.tab_id".to_string(),
            })?;
        let pane_id = value
            .pointer("/result/root_pane/pane_id")
            .and_then(Value::as_str)
            .ok_or_else(|| HerdrError::UnexpectedResponse {
                command: "tab create",
                detail: "响应缺少 result.root_pane.pane_id".to_string(),
            })?;

        Ok(CreatedTab {
            tab_id: tab_id.to_string(),
            pane_id: pane_id.to_string(),
        })
    }

    /// 在已存在的 pane 中启动 agent，并等待 Herdr 确认它已可交互。
    ///
    /// Only a matching acknowledgement proves this agent started; the caller
    /// still verifies the native owner and connect-bot before submitting input.
    async fn start_agent(
        &self,
        name: &str,
        kind: &str,
        pane_id: &str,
        args: &[String],
    ) -> Result<AgentLaunchEffect, HerdrError> {
        let mut command = vec![
            "agent".to_string(),
            "start".to_string(),
            name.to_string(),
            "--kind".to_string(),
            kind.to_string(),
            "--pane".to_string(),
            pane_id.to_string(),
            "--timeout".to_string(),
            START_READY_TIMEOUT_MS.to_string(),
        ];
        if !args.is_empty() {
            command.push("--".to_string());
            command.extend_from_slice(args);
        }

        let value = self.run("agent start", &command, START_TIMEOUT).await?;
        let agent = value.pointer("/result/agent").ok_or_else(|| HerdrError::UnexpectedResponse {
            command: "agent start",
            detail: "响应缺少 result.agent".to_string(),
        })?;
        let confirmed = value.pointer("/result/type").and_then(Value::as_str) == Some("agent_started")
            && nonempty(agent.get("name")) == Some(name)
            && nonempty(agent.get("agent")) == Some(kind)
            && nonempty(agent.get("pane_id")) == Some(pane_id)
            && agent.get("interactive_ready").and_then(Value::as_bool) == Some(true);
        // Keep the legacy flow into ready verification when result.agent is
        // present but cannot on its own prove the start.
        Ok(if confirmed { AgentLaunchEffect::Started } else { AgentLaunchEffect::Unknown })
    }

    async fn prompt_once(&self, target: &str, text: &str) -> Result<Value, HerdrError> {
        self.run(
            "agent prompt",
            &["agent".into(), "prompt".into(), target.into(), text.into()],
            PROMPT_TIMEOUT,
        ).await
    }

    async fn focus_target(&self, target: &NavigationTarget) -> Result<(), HerdrError> {
        let value = self.run("agent focus", &["agent".into(), "focus".into(), target.pane_id.clone()], QUERY_TIMEOUT).await?;
        if value.pointer("/result/type").and_then(Value::as_str) != Some("agent_info") {
            return Err(HerdrError::UnexpectedResponse { command: "agent focus", detail: "missing agent_info focus confirmation".into() });
        }
        let agent = value.pointer("/result/agent").ok_or_else(|| HerdrError::UnexpectedResponse {
            command: "agent focus", detail: "focus confirmation has no agent".into()
        })?;
        if NavigationTarget::from_agent(agent)? != *target || agent.get("focused").and_then(Value::as_bool) != Some(true) {
            return Err(HerdrError::UnexpectedResponse { command: "agent focus", detail: "target navigation was not confirmed".into() });
        }
        Ok(())
    }

    /// TUI handles an empty Workspace. Never ask it to close a known worktree
    /// group, even on installations with the native confirmation disabled.
    async fn close_tui_tab(&self, workspace_id: &str, tab_id: &str) -> Result<(), HerdrError> {
        let inventory = self.inventory().await?;
        let mut owners = inventory.records.iter().filter(|row| row["workspace_id"].as_str() == Some(workspace_id));
        let owner = owners.next().filter(|_| owners.next().is_none())
            .ok_or_else(|| inventory.error("无法确认目标 Tab 保存的 Workspace"))?;
        if let Some(worktree) = owner.get("worktree").filter(|value| !value.is_null()) {
            let linked = worktree["is_linked_worktree"].as_bool().ok_or_else(|| inventory.error("缺少 worktree 类型"))?;
            if !linked && owner["tab_count"].as_u64().is_none_or(|count| count <= 1) {
                let repo = nonempty(worktree.get("repo_key")).ok_or_else(|| inventory.error("缺少 worktree 组身份"))?;
                if inventory.records.iter().any(|row| row["workspace_id"] != workspace_id
                    && nonempty(row.pointer("/worktree/repo_key")) == Some(repo))
                {
                    return Err(HerdrError::UnsafeCloseScope);
                }
            }
        }
        let value = self.run("tab close", &["tab".into(), "close".into(), tab_id.into()], QUERY_TIMEOUT).await?;
        if value.pointer("/result/type").and_then(Value::as_str) != Some("ok") {
            return Err(HerdrError::UnexpectedResponse { command: "tab close", detail: "missing ok confirmation".into() });
        }
        Ok(())
    }
}
