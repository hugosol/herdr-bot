//! Run startup, manager queries, explicit node dispatch and handoff/finish.
//! Manager startup errors are process-local; node dispatch failures are persisted.
use crate::{AppState, files::FileStore};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;
pub(crate) mod preflight;
pub(crate) mod script_output;
pub(crate) mod prelaunch;
pub(crate) mod launch;
pub(crate) mod map_launch;
pub(crate) mod completion;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentReference {
    pub agent_id: String,
    pub workspace_id: String,
    pub tab_id: String,
    pub pane_id: String,
    pub agent_name: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NodeState {
    pub status: String,
    pub execution: Option<NodeExecution>,
    pub failure: Option<StartupFailure>,
    pub completion: Option<Completion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    auto_close_failure: Option<AutoCloseFailure>,
    pub previous_executions: Vec<ExecutionFact>,
}
#[derive(Clone, Serialize, Deserialize)]
struct AutoCloseFailure {
    code: String,
    message: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExecutionFact {
    pub execution: Option<NodeExecution>,
    pub failure: Option<StartupFailure>,
}
impl NodeState {
    fn executions(&self) -> impl Iterator<Item = &NodeExecution> {
        self.execution.iter().chain(self.previous_executions.iter().filter_map(|fact| fact.execution.as_ref()))
    }
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Completion {
    pub id: String,
    pub at: u64,
    pub actor: AgentReference,
    pub reason: String,
}
mod execution;
use execution::ExecutionTarget;
pub(crate) mod scripts;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalSource { Auto, Manual }

/// Frozen execution facts, never interpreted as instructions for a new launch.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecordedInputRule {
    File { id: String, path: String, #[serde(default, skip_serializing_if = "Option::is_none")] dock_id: Option<String> },
    Node { id: String, source_node_ref: String, node_output_ref: String },
    Run { id: String, run_file_ref: String },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeExecution {
    pub id: String,
    #[serde(flatten)]
    pub target: ExecutionTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dock_id: Option<String>,
    pub dock: String,
    #[serde(default)]
    pub input_rule: Option<Vec<RecordedInputRule>>,
    #[serde(default, deserialize_with = "crate::scheduler::optional_object_array")]
    pub output_rule: Option<Vec<crate::scheduler::maps::OutputRule>>,
    #[serde(default, deserialize_with = "crate::scheduler::optional_object_array")]
    pub inputs: Option<Vec<crate::scheduler::maps::ResolvedFile>>,
    pub auto_approved: bool,
    pub approved: bool,
    pub approval_source: Option<ApprovalSource>,
    #[serde(default)]
    pub auto_close: bool,
    #[serde(default)]
    pub end_node: bool,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ParentExecution {
    pub run_id: String,
    pub node_id: String,
    pub execution_id: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Finished {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub id: String,
    pub at: u64,
    pub actor: AgentReference,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MapInput {
    pub run_input: String,
    #[serde(deserialize_with = "crate::scheduler::object_array")]
    pub files: Vec<crate::scheduler::maps::ResolvedFile>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapOutput {
    #[serde(default, deserialize_with = "crate::scheduler::object_array")]
    pub files: Vec<crate::scheduler::maps::ResolvedFile>,
}

fn map_output_object<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<MapOutput, D::Error> {
    crate::scheduler::JsonObject::<MapOutput>::deserialize(deserializer).map(|value| value.0)
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Run {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub naming: Option<RunNaming>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub map: String,
    pub created_at: u64,
    pub manager_task_id: String,
    pub(crate) origin: prelaunch::Origin,
    // Only runs transitioned from preparation have a separate frozen Map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) launch_options: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ParentExecution>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manager_dock_id: Option<String>,
    #[serde(default)]
    pub dock_bindings: BTreeMap<String, String>,
    pub dock: String,
    pub workspace_name: String,
    pub map_input: MapInput,
    #[serde(default, deserialize_with = "map_output_object")]
    pub map_output: MapOutput,
    #[serde(default)]
    pub inputs_ready: bool,
    pub manager: Option<AgentReference>,
    pub status: String,
    pub finished: Option<Finished>,
    pub nodes: BTreeMap<String, NodeState>,
}
impl Run {
    


    
}

/// Display-only launch snapshot, independent of mutable Run names and definitions.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunNaming {
    pub map_path: Vec<String>,
    pub node_titles: BTreeMap<String, String>,
}

impl RunNaming {
    pub(crate) fn manager_title(&self) -> String {
        let (current, ancestors) = self.map_path.split_last().expect("new Run has a Map title");
        if ancestors.is_empty() {
            format!("[M]{current}")
        } else {
            format!("[S]{current}-{}", ancestors.join("/"))
        }
    }

    
}

pub(crate) struct AgentRunAssociation {
    pub(crate) run_id: String,
    pub(crate) role: crate::tasks::catalog::ExecutionRole,
}

// Resume needs durable identity, not the business schema of each Run.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RunAgentAssociations {
    id: String,
    manager_task_id: String,
    parent: Option<ParentExecution>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    manager: Option<AgentReference>,
    nodes: BTreeMap<String, AgentNodeAssociations>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentNodeAssociations {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    execution: Option<AgentExecutionAssociation>,
    previous_executions: Vec<AgentExecutionFact>,
}

#[derive(Deserialize)]
struct AgentExecutionFact {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    execution: Option<AgentExecutionAssociation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentExecutionAssociation {
    id: String,
    kind: Option<AssociationScriptKind>,
    task_id: Option<String>,
    harness: Option<crate::tasks::Harness>,
    #[serde(default, deserialize_with = "present_agent")]
    agent: Option<Option<AgentReference>>,
    child_run_id: Option<String>,
    #[serde(default)]
    end_node: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum AssociationScriptKind { Typescript, RustScript }

// A missing Agent field is not the same as a recorded absence of native identity.
fn present_agent<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Option<AgentReference>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Effects {
    pub records_initialized: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_run_id: Option<String>,
    #[serde(default)]
    pub child_records_initialized: bool,
    pub workspace_id: Option<String>,
    pub tab_id: Option<String>,
    pub pane_id: Option<String>,
    pub agent_name: Option<String>,
    pub agent_started: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness_start_outcome: Option<crate::agent_host::HarnessStartOutcome>,
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    pub association_saved: bool,
    pub input_attempted: bool,
    pub input_submitted: bool,
    /// Missing on historical records; never infer a rejected delivery from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_outcome: Option<InputOutcome>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputOutcome { Submitted, Rejected, Unknown }
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupFailure {
    pub stage: String,
    pub message: String,
    // Execution failure records its original Agent through NodeExecution; it
    // does not manufacture a new observation of startup/submission effects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<Effects>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum SavedRun<T> {
    Prepared(prelaunch::Preparation<serde_json::Value>),
    Execution(T),
}

#[derive(Default)]
pub struct Runs {
    files: FileStore,
    active: Mutex<BTreeMap<String, Option<StartupFailure>>>,
    operations: Mutex<BTreeMap<String, std::sync::Arc<Mutex<()>>>>,
    launch_epoch: std::sync::OnceLock<(String, tokio::time::Instant)>,
}
impl Runs {
    fn paths(state: &AppState, id: &str) -> [PathBuf; 3] {
        let root = state.run_directory.join(id);
        [
            root.join("run.json"),
            root.join("history.jsonl"),
            root.join("messages.jsonl"),
        ]
    }
    fn map_path(state: &AppState, id: &str) -> PathBuf {
        state.run_directory.join(id).join("map.json")
    }
    

    

    async fn read_map_source(&self, path: &std::path::Path) -> Result<String, String> {
        self.files.with_async(&[path.to_path_buf()], |access| {
            let path = path.to_owned();
            Box::pin(async move {
                for ancestor in path.ancestors() {
                    let metadata = access.symlink_metadata(ancestor)?;
                    if crate::docks::browse::is_link_like(&metadata)
                        || !(if ancestor == path { metadata.is_file() } else { metadata.is_dir() }) {
                        return Err(std::io::Error::other(format!("Map 路径不能经过链接或不匹配的文件类型：{}", ancestor.display())));
                    }
                }
                access.read_to_string(&path)
            })
        }).await.and_then(|result| result).map_err(|error| format!("Map {} 无法读取：{error}", path.display()))
    }

    

    /// Recover the persisted execution association, including retired attempts.
    pub(crate) async fn agent_association(&self, state: &AppState, agent_id: &str, task_id: Option<&str>, harness: crate::tasks::Harness) -> Result<Option<AgentRunAssociation>, String> {
        let root = state.run_directory.clone();
        let entries = match self.files.with_async(&[root.clone()], move |access| Box::pin(async move { access.read_dir(&root) })).await.map_err(|e| e.to_string())? {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        const INVALID_LINK: &str = "原生 Agent 的持久执行关联不唯一或缺少合法父子关系。";
        struct NodeMatch {
            node_id: String,
            execution_id: String,
            child_run_id: Option<String>,
            end_node: bool,
            agent: AgentReference,
        }
        let mut manager_match = None;
        let mut node_match = None;
        for entry in entries {
            if !entry.file_type().map_err(|error| error.to_string())?.is_dir() { continue; }
            let id = entry.file_name().to_string_lossy().into_owned();
            let SavedRun::Execution(run) = self.read_record::<RunAgentAssociations>(state, &id).await? else { continue };
            if run.id != id { return Err(identity_mismatch(&id, &run.id)); }
            let mut run_match = None;
            for (node_id, node) in run.nodes {
                let mut matched = None;
                for execution in node.execution.into_iter().chain(node.previous_executions.into_iter().filter_map(|fact| fact.execution)) {
                    match (execution.kind, execution.task_id, execution.harness, execution.agent) {
                        (Some(_), None, None, None) if execution.child_run_id.is_none() => {},
                        (None, Some(source), Some(host), Some(agent)) => {
                            if let Some(agent) = agent.filter(|agent| agent.agent_id == agent_id) {
                                if task_id.is_some_and(|id| id != source) || host != harness {
                                    return Err("原生 Agent 的持久执行关联与来源 Task 或 harness 不一致。".into());
                                }
                                if matched.is_some() || run_match.is_some() || node_match.is_some() { return Err(INVALID_LINK.into()); }
                                matched = Some((execution.id, execution.child_run_id, execution.end_node, agent));
                            }
                        }
                        _ => return Err(format!("Run {id} / node {node_id} / execution {} 的 Agent 关联无效。", execution.id)),
                    }
                }
                if let Some((execution_id, child_run_id, end_node, agent)) = matched {
                    run_match = Some(NodeMatch { node_id, execution_id, child_run_id, end_node, agent });
                }
            }
            if let Some(matched) = run_match { node_match = Some((id, matched)); }
            if let Some(agent) = run.manager.filter(|agent| agent.agent_id == agent_id) {
                if task_id.is_some_and(|id| id != run.manager_task_id) { return Err("原生 Agent 的持久角色关联与来源 Task 不一致。".into()); }
                if manager_match.is_some() { return Err(INVALID_LINK.into()); }
                manager_match = Some((run.id, run.parent, agent));
            }
        }
        use crate::tasks::catalog::ExecutionRole;
        match (manager_match, node_match) {
            (None, None) => Ok(None),
            (Some((run_id, None, _)), None) => Ok(Some(AgentRunAssociation { run_id, role: ExecutionRole::Manager })),
            (None, Some((run_id, node))) if node.child_run_id.is_none() => Ok(Some(AgentRunAssociation {
                run_id, role: if node.end_node { ExecutionRole::Standalone } else { ExecutionRole::Node },
            })),
            (Some((child_id, Some(link), manager)), Some((parent_id, node)))
                if child_id != parent_id && link.run_id == parent_id && link.node_id == node.node_id
                    && link.execution_id == node.execution_id && node.child_run_id.as_deref() == Some(child_id.as_str())
                    && manager == node.agent => Ok(Some(AgentRunAssociation { run_id: child_id, role: ExecutionRole::NestedManager })),
            _ => Err(INVALID_LINK.into()),
        }
    }

    pub(crate) async fn read(&self, state: &AppState, id: &str) -> Result<Run, String> {
        match self.read_saved(state, id).await? {
            SavedRun::Execution(run) => Ok(run),
            SavedRun::Prepared(_) => Err(format!("Run {id} 尚未正式启动。")),
        }
    }

    async fn read_saved(&self, state: &AppState, id: &str) -> Result<SavedRun<Run>, String> {
        let saved = self.read_record::<Run>(state, id).await?;
        if let SavedRun::Execution(run) = &saved && run.id != id {
            return Err(identity_mismatch(id, &run.id));
        }
        Ok(saved)
    }

    async fn read_record<T: serde::de::DeserializeOwned + Send>(&self, state: &AppState, id: &str) -> Result<SavedRun<T>, String> {
        let paths = Self::paths(state, id);
        let id = id.to_owned();
        self.files.with_async(&paths.clone(), move |access| Box::pin(async move {
            let saved = access.read_json(&paths[0])?;
            match &saved {
                SavedRun::Prepared(preparation) => {
                    if preparation.id != id { return Err(identity_mismatch(&id, &preparation.id)); }
                }
                SavedRun::Execution(_) => {
                    // Execution records require both independent journals.
                    for path in &paths[1..] {
                        access.check_readable(path).map_err(|error| format!("{}：{error}", path.display()))?;
                    }
                }
            }
            Ok(saved)
        })).await.map_err(|e| e.to_string())?
    }
}

fn identity_mismatch(expected: &str, saved: &str) -> String {
    format!("Run {expected} 保存身份不一致：{saved}。")
}

pub(crate) enum RunError {
    Invalid(serde_json::Value),
    Conflict(serde_json::Value),
    Forbidden(serde_json::Value),
    Failed(serde_json::Value),
    Preflight(crate::runs::preflight::PreflightFailure),
    PreparedRejected { id: String, failure: preflight::PreflightFailure },
    Authentication(crate::sessions::SessionEventError),
}
pub(crate) enum RunOutcome {
    Value(serde_json::Value),
}
pub(crate) type RunResult = Result<RunOutcome, RunError>;
#[derive(Clone, Copy)]
enum FailureKind { Invalid, Failed }
fn error(kind: FailureKind, code: &str, message: &str) -> RunError {
    let value = serde_json::json!({"code":code,"message":message});
    match kind {
        FailureKind::Invalid => RunError::Invalid(value),
        FailureKind::Failed => RunError::Failed(value),
    }
}









pub(crate) async fn validate_map_start(state: &AppState, map: &str, input: &preflight::RunPreflightRequest) -> Result<(), preflight::PreflightFailure> {
    launch::inspect(state, map, None, input, None, &[]).await.map(drop)
}

pub(crate) async fn start_map(state: &AppState, map: String, input: preflight::RunPreflightRequest, trigger_id: &str) -> Result<RootLaunch, RunError> {
    let prepared = prelaunch::prepare(&state, map, input, crate::agents::new_launch_id(), prelaunch::Origin::Trigger { trigger_id: trigger_id.to_owned() }).await?;
    prelaunch::start_trigger(state, prepared).await
}

pub(crate) struct RootLaunch {
    pub(crate) id: String,
    pub(crate) outcome: Result<(), map_launch::Error>,
}

impl RootLaunch {
}











pub(crate) async fn definition_in_use(state: &AppState, task_id: Option<&str>, map_file: Option<&str>) -> Result<bool, String> {
    let ids: Vec<_> = state.runs.active.lock().await.keys().cloned().collect();
    for id in ids {
        let run = state.runs.read(state, &id).await?;
        if run.status == "completed" { continue; }
        if map_file == Some(run.map.as_str()) || task_id == Some(run.manager_task_id.as_str())
            || run.nodes.values().any(|node| node.executions().any(|execution| task_id.is_some() && execution.task_id() == task_id)) {
            return Ok(true);
        }
    }
    Ok(false)
}




pub(crate) fn validate_id(id: &str) -> Result<(), RunError> {
    if id.is_empty() || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(error(FailureKind::Invalid, "run-id-invalid", "Run 标识无效。"));
    }
    Ok(())
}
