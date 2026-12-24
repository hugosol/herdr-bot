//! The native runtime owns Map state. The host resolves definitions and adapts external executions.
mod handoff;
mod script;
pub(crate) use handoff::{file_identity, map_definition};
pub(super) use script::read_previews;

use std::{collections::BTreeMap, io, path::{Path, PathBuf}, sync::Arc};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use super::{Agent, FileStore, INPUT_TIMEOUT, PiDurableConfig, Purpose as RuntimePurpose, RuntimeKind, Status, external_task::{self, PreparedTask, Purpose}};
use crate::{
    AppState, chief, chief_delegation::{self, NativeArguments}, chief_reports, report_delivery::Notification,
    runs::{ApprovalSource, RunError, RunOutcome, RunResult, launch::{Binding, DurableInput}, preflight::check_input_file},
    scheduler::{self, bots, maps::{self, NodeDock, OutputRule, ResolvedFile}},
    tasks::{Harness, TaskType},
};

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct WireError {
    pub(super) message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    issues: Option<Value>,
}

impl WireError {
    fn new(code: &str, message: impl ToString) -> Self { Self { message: message.to_string(), code: Some(code.into()), issues: None } }
    fn invalid(message: impl ToString) -> Self { Self::new("console-operation-invalid", message) }
    fn storage(message: impl ToString) -> Self { Self::new("console-operation-storage", message) }
    fn launch(message: impl ToString) -> Self { Self::new("console-native-node-launch", message) }
}

pub(super) type NodeReply = Result<Value, WireError>;

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parent { call_id: String, node_id: String, attempt_id: String }

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Target {
    bot_id: String,
    title: String,
    dock: NodeDock,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    dock_bindings: BTreeMap<String, String>,
    end_node: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skill_args: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manager_task_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    script_policy: Option<script::Policy>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreparedNode { task: PreparedTask, dock_id: String, cwd: String, files: Vec<Binding> }

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Operation {
    NativeLoadMap { map: String },
    NativePrepareFiles(handoff::Preparation),
    NativeCheckFiles { files: Vec<Binding>, unique: bool },
    NativeResolveNode {
        parent: Parent, map: String, dock_id: Option<String>, target: Target, request: String,
        #[serde(default)]
        files: Vec<Binding>,
    },
    NativeStartNode { parent: Parent, input: PreparedNode, request: String, expected_outputs: Vec<String>,
        #[serde(default)]
        end: bool,
    },
    // The workflow repeats the launch payload at its submit checkpoint. Only
    // the launch receipt can supply the work; never re-resolve or replace it.
    NativeSubmitNode {
        parent: Parent, agent_id: String,
        #[serde(rename = "input")] _input: serde::de::IgnoredAny,
        #[serde(rename = "request")] _request: serde::de::IgnoredAny,
        #[serde(rename = "expectedOutputs")] _outputs: serde::de::IgnoredAny,
        #[serde(default, rename = "end")] _end: bool,
    },
    NativeCloseNode { parent: Parent, agent_id: String },
    NativeLaunchScript { parent: Parent, input: script::Prepared, request: String, expected_outputs: Vec<String> },
    NativeAwaitScript { parent: Parent },
    NativeChiefDefinitions { args: DefinitionSelection },
    NativePrepareDelegation { args: NativeArguments },
    NativeReviewDelegation { args: NativeArguments, selection: Value, original: Value },
    NativeAuthorizeChief,
    NativeLaunchTask { delegation_id: String, args: NativeArguments, review: Option<Value> },
    NativeReadChiefReport { id: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum DefinitionKind { Bots, Tasks, Maps, Docks }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DefinitionSelection {
    kind: DefinitionKind,
    #[serde(default, deserialize_with = "present_id")]
    id: Option<String>,
}

fn present_id<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

fn invalid_map(check: maps::check::CheckResult) -> WireError {
    let detail = check.issues.iter().filter(|issue| issue.severity == "error")
        .map(|issue| format!("{}: {}", issue.code, issue.message)).collect::<Vec<_>>().join("；");
    WireError { issues: Some(json!(check.issues)), ..WireError::new("map-check-failed", detail) }
}

async fn load_map(state: &AppState, map: &str) -> NodeReply {
    let state_for_check = state.clone();
    let name = map.to_owned();
    let definition = tokio::task::spawn_blocking(move || {
        let directory = &state_for_check.map_directory;
        let definition = FileStore.with(std::slice::from_ref(directory), |access| maps::read_map(access, directory, &name))
            .map_err(WireError::storage)?
            .map_err(|error| invalid_map(maps::check::invalid_source(&name, error)))?;
        let check = maps::check::inspect(&state_for_check, &name, &definition);
        if !check.valid { return Err(invalid_map(check)); }
        Ok(definition)
    }).await.map_err(WireError::storage)??;
    let docks = state.docks.list().await.map_err(|error| WireError::invalid(error.message()))?;
    let bindings = docks.into_iter().map(|dock| (dock.id, dock.path)).collect();
    Ok(map_definition(definition, &bindings))
}

fn same_dispatch(owner: Option<(String, Parent)>, root_id: &str, parent: &Parent) -> Result<(), WireError> {
    match owner {
        Some((root, found)) if root == root_id && found == *parent => Ok(()),
        Some(_) => Err(WireError::new("console-operation-forbidden", "Close target belongs to a different node dispatch")),
        None => Err(unassociated()),
    }
}

async fn close_node(state: &AppState, root: &Agent, parent: Parent, agent_id: &str) -> NodeReply {
    let launches = state.pi_durable.native_launches.as_ref().ok_or_else(unavailable)?;
    same_dispatch(launches.owner(agent_id)?, &root.id, &parent)?;
    crate::runs::completion::close_agent_sessions(state, agent_id).await
        .map_err(|(code, message)| WireError::new(code, message))?;
    Ok(json!({"closed":true}))
}

fn bound_root<'a>(bindings: &'a BTreeMap<String, String>, dock: &str) -> Result<&'a str, WireError> {
    bindings.get(dock).map(String::as_str).ok_or_else(|| WireError::invalid(format!("dock {dock} 没有固定目录")))
}

async fn resolve_node(state: &AppState, root: &Agent, invocation_dock: Option<&str>, target: Target, files: Vec<Binding>) -> NodeReply {
    let bot = bots::resolve_bot(&state.bot_directory, &target.bot_id).map_err(|e| WireError::invalid(e.message))?;
    if target.skill_args.is_some() && bot.task_id.is_none() {
        return Err(WireError::invalid("skill_args requires a Task Bot with an initial Skill"));
    }
    if target.end_node && (bot.script.is_some() || bot.map_file.is_some()) {
        return Err(WireError::invalid("End node target must be a normal Task Bot"));
    }
    handoff::check_files(&files, false)?;
    let (dock_id, cwd) = if let Some(id) = target.dock.input_id() {
        let file = files.iter().find(|file| file.id == id).ok_or_else(|| WireError::new("input-not-bound", id))?;
        scheduler::input_dispatch_dock(state, &file.resolved()).await.map_err(WireError::invalid)?
    } else if let Some(id) = target.dock.fixed() {
        let cwd = bound_root(&target.dock_bindings, id)?;
        crate::docks::browse::checked_root(cwd).map_err(|error| WireError::invalid(error.message()))?;
        (id.to_owned(), cwd.to_owned())
    } else {
        let id = invocation_dock.unwrap_or(&root.launch.dock_id);
        (id.to_owned(), scheduler::registered_dispatch_root(state, id).await.map_err(WireError::invalid)?)
    };
    if let Some(map) = bot.map_file {
        let manager_id = target.manager_task_id.as_deref().filter(|id| !id.trim().is_empty())
            .ok_or_else(|| WireError::new("native-manager-required", "Map 型 Bot 节点缺少 manager_task_id。"))?;
        let task = state.tasks.get(manager_id).await
            .map_err(|error| WireError::new("native-manager-missing", format!("manager Task {manager_id} 不可用：{}", error.message())))?;
        if task.task_type != TaskType::Manager || task.harness != Harness::PiDurable {
            return Err(WireError::new("native-manager-incompatible", format!("Task {manager_id} 必须是 pi-durable manager。")));
        }
        let manager = crate::runs::launch::durable_manager(state, &task, cwd.clone())
            .map_err(|error| WireError::new("native-manager-invalid", error.message()))?;
        let (provider, model_id) = manager.model.split_once('/')
            .filter(|(provider, model)| !provider.is_empty() && !model.is_empty())
            .ok_or_else(|| WireError::new("native-manager-invalid-model",
                format!("manager Task {manager_id} 的模型 {} 不是 provider/model 格式。", manager.model)))?;
        let mut resolved = json!({"kind":"map","map":map,"dockId":dock_id,"cwd":cwd,"model":{"provider":provider,"modelId":model_id},
            "instructions":manager.prompt,"thinkingLevel":manager.thinking});
        if !files.is_empty() { resolved["files"] = json!(files); }
        return Ok(resolved);
    }
    if target.end_node {
        let task_id = bot.task_id.as_deref().ok_or_else(|| WireError::invalid("End node Bot has no execution target"))?;
        let task = PreparedTask::resolve(state, task_id, &cwd, target.title, target.skill_args, Purpose::EndNode).await.map_err(WireError::invalid)?;
        return Ok(json!({"kind":"end","input":PreparedNode { task, dock_id, cwd, files }}));
    }
    if let Some(binding) = bot.script {
        let policy = target.script_policy.ok_or_else(|| WireError::invalid("Invalid Script Bot node policy"))?;
        let material_dock_id = invocation_dock.unwrap_or(&root.launch.dock_id);
        let prepared = script::Prepared::new(binding, dock_id, material_dock_id.to_owned(), files, policy);
        return Ok(json!({"kind":"script","input":prepared}));
    }
    let task_id = bot.task_id.as_deref().ok_or_else(|| WireError::invalid("Node Bot has no execution target"))?;
    let task = PreparedTask::resolve(state, task_id, &cwd, target.title, target.skill_args, Purpose::Node).await.map_err(WireError::invalid)?;
    Ok(json!({"kind":"external","input":PreparedNode { task, dock_id, cwd, files }}))
}

// Only the native root can associate a dispatch with an admitted Agent. This receipt locates the root and prevents repeating an external launch.
#[derive(Deserialize, Serialize)]
struct LaunchReceipt {
    root: String,
    parent: Parent,
    agent_id: Option<String>,
    outcome: Option<Result<(), String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending: Option<external_task::Work>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    report_attempts: Vec<String>,
}

pub(super) struct Launches { path: PathBuf, scripts: script::Receipts }

impl Launches {
    pub(super) fn new(config: &PiDurableConfig) -> Self {
        Self { path: config.data_directory.join("native-launches.json"), scripts: script::Receipts::new(&config.data_directory) }
    }

    fn access<T>(&self, apply: impl FnOnce(&mut BTreeMap<String, LaunchReceipt>) -> Result<(T, bool), WireError>) -> Result<T, WireError> {
        FileStore.with(std::slice::from_ref(&self.path), |access| {
            let mut receipts = match access.read(&self.path) {
                Ok(bytes) => serde_json::from_slice(&bytes).map_err(WireError::storage)?,
                Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
                Err(error) => return Err(WireError::storage(error)),
            };
            let (result, changed) = apply(&mut receipts)?;
            if changed {
                let bytes = serde_json::to_vec(&receipts).map_err(WireError::storage)?;
                access.replace(&self.path, &bytes).map_err(WireError::storage)?;
            }
            Ok(result)
        }).map_err(WireError::storage)?
    }

    fn reserve(&self, key: &str, root: &str, parent: Parent) -> Result<Option<String>, WireError> {
        self.access(|receipts| {
            if let Some(receipt) = receipts.get(key) {
                if receipt.parent != parent { return Err(WireError::invalid("Launch attempt belongs to a different node")); }
                if receipt.pending.is_some() { return Ok((receipt.agent_id.clone(), false)); }
                return match &receipt.outcome {
                    Some(Ok(())) => receipt.agent_id.clone().map(|id| (Some(id), false))
                        .ok_or_else(|| WireError::storage("Successful launch receipt has no Agent identity")),
                    Some(Err(message)) => Err(WireError::launch(message)),
                    None => Err(WireError::launch("Previous launch has no confirmed outcome; it was not repeated")),
                };
            }
            receipts.insert(key.to_owned(), LaunchReceipt { root: root.to_owned(), parent, agent_id: None, outcome: None, pending: None, report_attempts: Vec::new() });
            Ok((None, true))
        })
    }

    fn admit(&self, key: &str, agent_id: &str, work: external_task::Work) -> Result<(), WireError> {
        self.access(|receipts| {
            let receipt = receipts.get_mut(key).expect("launch attempt reserved");
            receipt.agent_id = Some(agent_id.to_owned());
            receipt.pending = Some(work);
            Ok(((), true))
        })
    }

    fn update(&self, key: &str, agent_id: Option<&str>, outcome: Result<(), String>) -> Result<(), WireError> {
        self.access(|receipts| {
            let receipt = receipts.get_mut(key).expect("launch attempt reserved");
            if let Some(agent_id) = agent_id { receipt.agent_id = Some(agent_id.to_owned()); }
            receipt.outcome = Some(outcome);
            Ok(((), true))
        })
    }

    fn owner(&self, agent_id: &str) -> Result<Option<(String, Parent)>, WireError> {
        self.access(|receipts| Ok((receipts.values().find(|receipt| receipt.agent_id.as_deref() == Some(agent_id))
            .map(|receipt| (receipt.root.clone(), receipt.parent.clone())), false)))
    }

    // The workflow can return the same saved report on a later tool call.
    // Commit the single notification attempt before writing to the runtime pipe.
    fn reserve_notification(&self, root: &str, parent: &Parent, agent_id: &str, report_id: &str) -> Result<bool, WireError> {
        self.access(|receipts| {
            let receipt = receipts.values_mut().find(|receipt| receipt.root == root && &receipt.parent == parent
                && receipt.agent_id.as_deref() == Some(agent_id)).ok_or_else(unassociated)?;
            if receipt.report_attempts.iter().any(|id| id == report_id) { return Ok((false, false)); }
            receipt.report_attempts.push(report_id.to_owned());
            Ok((true, true))
        })
    }

    /// Consume the pending input durably before contacting the receiver. A
    /// crash, a concurrent checkpoint or a lost acknowledgement cannot resend it.
    fn take_work(&self, key: &str, parent: &Parent, agent_id: &str) -> Result<Option<external_task::Work>, WireError> {
        self.access(|receipts| {
            let receipt = receipts.get_mut(key).ok_or_else(|| WireError::invalid("No node start is recorded for this attempt"))?;
            if receipt.parent != *parent || receipt.agent_id.as_deref() != Some(agent_id) {
                return Err(WireError::invalid("Agent does not belong to this node attempt"));
            }
            match &receipt.outcome {
                Some(Ok(())) => Ok((None, false)),
                Some(Err(message)) => Err(WireError::launch(message)),
                None => {
                    let work = receipt.pending.take().ok_or_else(|| WireError::launch("Node Agent started; work input outcome unknown, not repeated"))?;
                    Ok((Some(work), true))
                }
            }
        })
    }
}

fn identity(value: &impl Serialize) -> String {
    format!("{:x}", Sha256::digest(serde_json::to_vec(value).expect("serializable identity")))
}

async fn start_node(state: &AppState, root: &Agent, parent: Parent, input: PreparedNode, request: String, expected_outputs: Vec<String>, end: bool) -> NodeReply {
    let launches = state.pi_durable.native_launches.as_ref().expect("native host configured");
    let key = identity(&(&root.id, &parent.attempt_id));
    if let Some(id) = launches.reserve(&key, &root.id, parent)? { return Ok(json!({"agentId":id})); }
    let PreparedNode { task, dock_id, cwd, files } = input;
    let request = DurableInput { input: request, files, ..DurableInput::default() };
    let output_rule = expected_outputs.into_iter().map(|id| OutputRule { id }).collect::<Vec<_>>();
    let (started, work) = match task.start(state, external_task::Input {
        purpose: if end { Purpose::EndNode } else { Purpose::Node },
        dock_id: &dock_id, cwd: &cwd, background: None, request: &request, output_rule: &output_rule,
    }).await {
        Ok(launch) => launch,
        Err(error) => {
            launches.update(&key, error.agent_id.as_deref(), Err(error.message.clone()))?;
            return Err(WireError::launch(error.message));
        }
    };
    {
        let _membership = state.chief.membership.lock().await;
        if let Err(error) = started.require_admission().await {
            let message = error.message();
            launches.update(&key, Some(started.agent_id()), Err(message.clone()))?;
            return Err(WireError::launch(message));
        }
        // The Agent identity is recorded before any work input: the node's role readiness
        // resolves its own dispatch from it.
        launches.admit(&key, started.agent_id(), work)?;
    }
    Ok(json!({"agentId": started.agent_id()}))
}

async fn submit_node(state: &AppState, root: &Agent, parent: Parent, agent_id: String) -> NodeReply {
    let launches = state.pi_durable.native_launches.as_ref().expect("native host configured");
    let key = identity(&(&root.id, &parent.attempt_id));
    if let Some(work) = launches.take_work(&key, &parent, &agent_id)? {
        let outcome = work.submit(state, &agent_id).await;
        launches.update(&key, None, outcome.clone())?;
        outcome.map_err(WireError::launch)?;
    }
    Ok(json!({"agentId": agent_id}))
}

fn chief_error(error: chief::Error) -> WireError {
    match error {
        chief::Error::Storage(error) => WireError::storage(error),
        _ => WireError::new("chief-not-current", "Only the current active chief may perform this operation"),
    }
}

fn qualify_chief(state: &AppState, root: &Agent) -> Result<chief::Claim, WireError> {
    if root.purpose != Some(RuntimePurpose::Chief) || !root.ready()
        || !state.pi_durable.get(&root.id).is_some_and(|active| std::ptr::eq(active.as_ref(), root)) {
        return Err(chief_error(chief::Error::NotCurrent));
    }
    let claim = state.chief.qualify(&root.id).map_err(chief_error)?;
    if root.chief_claim.lock().unwrap().as_deref() != Some(claim.claim_id.as_str()) {
        return Err(chief_error(chief::Error::NotCurrent));
    }
    Ok(claim)
}

fn same_claim(state: &AppState, root: &Agent, claim: &chief::Claim) -> Result<(), WireError> {
    if qualify_chief(state, root)?.claim_id != claim.claim_id { return Err(chief_error(chief::Error::NotCurrent)); }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DelegationTarget {
    agent_id: String,
    run_id: String,
    confirmation_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DelegationDecision {
    approved: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    selection: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    feedback: Option<String>,
}

fn unknown_decision() -> RunError {
    RunError::Conflict(json!({"code":"launch-unknown","message":"尚未确认委派决定是否已记录。请查询同一次请求。"}))
}

fn decision_error(error: WireError) -> RunError {
    let code = error.code.as_deref().unwrap_or("launch-unknown");
    let payload = json!({"code":code,"message":error.message});
    match code {
        "console-parameter-invalid" | "run-preflight-rejected" => RunError::Invalid(payload),
        _ => RunError::Conflict(payload),
    }
}

fn decision_receipt(
    reply: super::ApprovalReply, request_id: &str, confirmation_id: &str, expected: Option<bool>,
) -> Result<Value, RunError> {
    if let Some(error) = reply.error { return Err(decision_error(error)); }
    let Some(approved) = reply.approved.filter(|_| reply.accepted) else { return Err(unknown_decision()); };
    if expected.is_some_and(|sent| sent != approved) {
        return Err(RunError::Conflict(json!({"code":"launch-preview-stale","message":"该审批已记录不同的决定。"})));
    }
    Ok(json!({"kind":"delegation","requestId":request_id,"confirmationId":confirmation_id,"approved":approved}))
}

fn stored_decision(runtime: &super::Runtime, request_id: &str, target: &DelegationTarget) -> Result<Value, RunError> {
    let config = runtime.config.as_ref().ok_or_else(unknown_decision)?;
    let storage = config.data_directory.join(&target.agent_id);
    let stored = super::history::load_stored(runtime, &storage, &target.agent_id).map_err(|_| unknown_decision())?;
    if !stored.is_some_and(|agent| agent.purpose == Some(RuntimePurpose::Chief) && agent.runtime_kind == RuntimeKind::Native) {
        return Err(unknown_decision());
    }
    let request = json!({"confirmationId":target.confirmation_id,"requestId":request_id});
    match super::read_receipt_event(runtime, &storage, &target.agent_id, &target.run_id, "--delegation-receipt", request) {
        Ok(super::RuntimeEvent::ApprovalAnswered { command_id: 1, reply }) => decision_receipt(reply, request_id, &target.confirmation_id, None),
        _ => Err(unknown_decision()),
    }
}

pub(crate) async fn delegation(
    state: &AppState, request_id: String, target: DelegationTarget, decision: Option<DelegationDecision>,
) -> Result<Value, RunError> {
    if !super::history::valid_id(&request_id) || !super::history::valid_id(&target.agent_id)
        || target.run_id.is_empty() || target.confirmation_id.trim().is_empty() || target.confirmation_id.len() > 128 {
        return Err(RunError::Invalid(json!({"code":"console-parameter-invalid","message":"委派请求或审批标识无效。"})));
    }
    let root = state.pi_durable.get(&target.agent_id)
        .filter(|agent| agent.runtime_kind == RuntimeKind::Native && agent.purpose == Some(RuntimePurpose::Chief));
    let confirmation_id = &target.confirmation_id;
    let reply = if let Some(decision) = &decision {
        let valid = if decision.approved {
            decision.selection.as_ref().is_some_and(Value::is_object) && decision.feedback.is_none()
        } else {
            decision.selection.is_none()
        };
        if !valid {
            return Err(RunError::Invalid(json!({"code":"console-parameter-invalid","message":"批准须提供发起配置，拒绝时只能填写反馈。"})));
        }
        let root = root.ok_or_else(|| decision_error(chief_error(chief::Error::NotCurrent)))?;
        if root.run_id != target.run_id {
            return Err(RunError::Conflict(json!({"code":"console-run-mismatch","message":"该操作不属于此 Agent 的运行实例。"})));
        }
        let _membership = state.chief.membership.lock().await;
        qualify_chief(state, &root).map_err(decision_error)?;
        root.request_approval(|command_id| super::Command::DelegationDecision {
            command_id, confirmation_id, request_id: &request_id, decision,
        }).await
    } else if let Some(root) = root.filter(|agent| agent.ready() && agent.run_id == target.run_id) {
        root.request_approval(|command_id| super::Command::DelegationReceipt {
            command_id, confirmation_id, request_id: &request_id,
        }).await
    } else {
        let runtime = Arc::clone(&state.pi_durable);
        return tokio::task::spawn_blocking(move || stored_decision(&runtime, &request_id, &target)).await.map_err(|_| unknown_decision())?;
    };
    decision_receipt(reply.map_err(|_| unknown_decision())?, &request_id, confirmation_id, decision.map(|d| d.approved))
}

fn delegation_error(error: chief_delegation::Error) -> WireError {
    use chief_delegation::Error;
    match error {
        Error::Conflict(code, message) | Error::Agent(crate::agents::Error::Invalid(code, message)) => WireError::new(code, message),
        Error::Storage(error) => WireError::new("delegation-storage-failed", error),
        Error::Chief(error) => chief_error(error),
        Error::Agent(crate::agents::Error::Dock(error)) => WireError::new(error.code(), error.message()),
        Error::Agent(crate::agents::Error::Browse(error)) => WireError::new(error.code(), error.message()),
        Error::Agent(error) => WireError::invalid(format!("{error:?}")),
        Error::Task(error) => WireError::new(error.code(), error.message()),
        Error::Directory(error) => WireError::new(error.code, error.message),
        Error::Preflight(error) => {
            let rejection = WireError::new("run-preflight-rejected", error.message());
            WireError { issues: Some(error.into_payload()["issues"].take()), ..rejection }
        }
        Error::Stale(_) => WireError::new("launch-preview-stale", "委派配置已变化，请重新确认。"),
        Error::NotFound => WireError::new("delegation-not-found", "未找到此委派。"),
    }
}

async fn definitions(state: &AppState, selection: DefinitionSelection) -> NodeReply {
    let directory = |error: scheduler::DirectoryError| WireError::new(error.code, error.message);
    let task = |error: crate::tasks::TaskError| WireError::new(error.code(), error.message());
    if selection.id.as_ref().is_some_and(|id| id.trim().is_empty()) { return Err(WireError::invalid("Definition ID must not be empty")); }
    match (selection.kind, selection.id) {
        (DefinitionKind::Bots, None) => {
            let mut catalog = bots::list_bots(state.clone()).await.map_err(directory)?;
            catalog.bots.retain(|bot| bot.visible);
            Ok(json!(catalog))
        }
        (DefinitionKind::Tasks, None) => state.tasks.list_catalog().await.map(|catalog| json!(catalog)).map_err(|error| match error {
            crate::tasks::CatalogError::Task(error) => task(error),
            crate::tasks::CatalogError::Suite(error) => WireError::new(error.code, error.message),
        }),
        (DefinitionKind::Tasks, Some(id)) => state.tasks.get_validated(&id).await.map(|task| json!({"task":task})).map_err(task),
        (DefinitionKind::Maps, None) => maps::list_maps(state.clone()).await.map(|catalog| json!(catalog)).map_err(directory),
        (DefinitionKind::Maps, Some(id)) => maps::get_map(state.clone(), id).await.map(|map| json!(map)).map_err(directory),
        (DefinitionKind::Docks, None) => {
            let docks = state.docks.list().await.map_err(|error| WireError::new(error.code(), error.message()))?;
            let mut creation = json!({"available":state.create_parent_directory.is_ok()});
            if let Ok(path) = &state.create_parent_directory { creation["parentDirectory"] = json!(path.to_string_lossy()); }
            Ok(json!({"docks":docks,"creation":creation}))
        }
        _ => Err(WireError::invalid("Only Tasks and Maps can be read by ID")),
    }
}

async fn operation(state: &AppState, root: &Agent, conversation_id: u64, request: Value) -> NodeReply {
    let operation: Operation = serde_json::from_value(request).map_err(WireError::invalid)?;
    // Scheduler input files are prepared by openMap before the first ready receipt.
    let opening = matches!(&operation, Operation::NativePrepareFiles(input)
        if root.purpose == Some(RuntimePurpose::Manager) && root.resume_conversation.is_none()
            && root.status.borrow().status == Status::Starting && input.is_launch(&root.id));
    if !opening && root.anchor() != Some(conversation_id) {
        return Err(WireError::new("console-operation-forbidden", "Native operations require the runtime's root Conversation"));
    }
    match operation {
        Operation::NativeLoadMap { map } => load_map(state, &map).await,
        Operation::NativePrepareFiles(input) => input.prepare(state, root).await,
        Operation::NativeCheckFiles { files, unique } => {
            tokio::task::spawn_blocking(move || handoff::check_files(&files, unique)).await.map_err(WireError::storage)??;
            Ok(Value::Null)
        }
        Operation::NativeResolveNode { parent, map, dock_id, target, request, files } => {
            let _ = (parent, map, request);
            resolve_node(state, root, dock_id.as_deref(), target, files).await
        }
        Operation::NativeStartNode { parent, input, request, expected_outputs, end } => start_node(state, root, parent, input, request, expected_outputs, end).await,
        Operation::NativeSubmitNode { parent, agent_id, .. } => submit_node(state, root, parent, agent_id).await,
        Operation::NativeCloseNode { parent, agent_id } => close_node(state, root, parent, &agent_id).await,
        Operation::NativeLaunchScript { parent, input, request, expected_outputs } => {
            script::launch(state, &root.id, parent, input, request, expected_outputs).await
        }
        Operation::NativeAwaitScript { parent } => script::wait(state, &root.id, &parent).await,
        Operation::NativeChiefDefinitions { args } => {
            let claim = qualify_chief(state, root)?;
            let value = definitions(state, args).await?;
            same_claim(state, root, &claim)?;
            Ok(value)
        }
        Operation::NativePrepareDelegation { args } => {
            let claim = qualify_chief(state, root)?;
            let plan = chief_delegation::prepare_native(state, &root.id, args).await.map_err(delegation_error)?;
            same_claim(state, root, &claim)?;
            Ok(plan)
        }
        Operation::NativeReviewDelegation { args, selection, original } => {
            let claim = qualify_chief(state, root)?;
            let plan = chief_delegation::review_native(state, &root.id, args, selection, original).await.map_err(delegation_error)?;
            same_claim(state, root, &claim)?;
            Ok(plan)
        }
        Operation::NativeAuthorizeChief => {
            qualify_chief(state, root)?;
            Ok(Value::Null)
        }
        Operation::NativeLaunchTask { delegation_id, args, review } => {
            let claim = qualify_chief(state, root)?;
            if delegation_id.trim().is_empty() || delegation_id.len() > 128 { return Err(WireError::invalid("Invalid delegation ID")); }
            let id = format!("native-task-{}", identity(&(&root.id, delegation_id)));
            let digest = identity(&args);
            let receipt = chief_delegation::launch_native_task(state.clone(), &root.id, &claim.claim_id, id, digest, args, review).await.map_err(delegation_error)?;
            Ok(json!(receipt))
        }
        Operation::NativeReadChiefReport { id } => {
            let _membership = state.chief.membership.lock().await;
            qualify_chief(state, root)?;
            if id.trim().is_empty() { return Err(WireError::invalid("Report ID must not be empty")); }
            chief_reports::explicit_view(state, &id).map_err(|error| match error {
                chief_reports::Error::NotFound(code, message) => WireError::new(code, message),
                chief_reports::Error::Storage(error) => WireError::new("chief-report-storage-failed", error),
                _ => unreachable!("explicit report view only reads persisted report and receipt"),
            })
        }
    }
}

pub(super) async fn handle(state: Arc<AppState>, root: Arc<Agent>, operation_id: String, conversation_id: u64, request: Value) {
    let result = operation(&state, &root, conversation_id, request).await;
    let frame = match result {
        Ok(value) => json!({"type":"operationResult","operationId":operation_id,"ok":true,"value":value}),
        Err(error) => json!({"type":"operationResult","operationId":operation_id,"ok":false,"error":error}),
    };
    let _ = root.send_frame(frame).await;
}


fn unassociated() -> WireError { WireError::new("node-unassociated", "This Agent has no active native node dispatch") }
fn unavailable() -> WireError { WireError::new("console-native-node-unavailable", "The native node's owning runtime is unavailable") }

async fn command(root: &Agent, replies: &super::PendingReplies<NodeReply>, mut frame: Value) -> Option<NodeReply> {
    let (sender, receiver) = oneshot::channel();
    let id = root.next_command.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    replies.lock().unwrap().insert(id, sender);
    let _pending = super::Pending { id, entries: replies };
    frame["commandId"] = json!(id);
    tokio::time::timeout(INPUT_TIMEOUT, async {
        root.send_frame(frame).await.ok()?;
        receiver.await.ok()
    }).await.ok().flatten()
}


#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChiefReportAck { received: bool, process: bool }

pub(crate) async fn deliver_chief(state: &AppState, report: &chief_reports::Report, claim: &chief::Claim) -> Option<Notification> {
    let agent_id = claim.agent_id.as_deref()?;
    let root = state.pi_durable.get(agent_id).filter(|agent| agent.runtime_kind == RuntimeKind::Native)?;
    // Order local delivery and journal publication against explicit claim replacement.
    let _membership = state.chief.membership.lock().await;
    if same_claim(state, &root, claim).is_err() {
        return Some(Notification::not_attempted("当前 durable chief 已失去接收资格。"));
    }
    match state.chief_reports.receipt(&report.id) {
        Ok(Some(_)) => return Some(Notification::not_attempted("报告已可靠接收；未再次通知。")),
        Err(_) => return Some(Notification::not_attempted("无法核实持久接收状态；未通知。")),
        Ok(None) => {}
    }
    let ack = match command(&root, &root.native_report_replies, json!({"type":"nativeChiefReport","reportId":report.id,"report":report})).await {
        Some(Ok(value)) => serde_json::from_value::<ChiefReportAck>(value).ok().filter(|ack| ack.received),
        Some(Err(_)) => return Some(Notification::native_refused()),
        None => None,
    };
    let Some(ack) = ack else { return Some(Notification::native_uncertain()); };
    let saved = state.chief.authorize(agent_id, |current| {
        if current.claim_id != claim.claim_id { return Err(chief::Error::NotCurrent); }
        state.chief_reports.receive(&report.id, current).map_err(chief::Error::from)
    });
    Some(match saved {
        Ok(_) => Notification::native_received(ack.process),
        Err(_) => Notification::native_uncertain(),
    })
}



fn node_error(error: WireError) -> RunError {
    let code = error.code.as_deref().unwrap_or("console-native-node-rejected");
    let value = json!({"code":code,"message":error.message});
    match code {
        "node-unassociated" | "console-operation-forbidden" => RunError::Forbidden(value),
        "console-operation-conflict" => RunError::Conflict(value),
        "console-operation-storage" | "console-native-node-unavailable" => RunError::Failed(value),
        _ => RunError::Invalid(value),
    }
}
async fn ask_node(root: &Agent, agent_id: &str, mut frame: Value) -> NodeReply {
    frame["type"] = json!("nativeNode");
    frame["agentId"] = json!(agent_id);
    let reply = command(root, &root.native_node_replies, frame).await.ok_or_else(unavailable)??;
    if reply.is_null() { return Err(unassociated()); }
    Ok(reply)
}
fn call_conversation(view: &super::View, call_id: &str) -> Option<u64> {
    view.workflow.as_ref()?
        .get("calls")?.as_array()?
        .iter()
        .find(|call| call.get("callId").and_then(Value::as_str) == Some(call_id))
        .and_then(|call| call.get("conversationId").and_then(Value::as_u64))
}
async fn dispatch_report_notification(agent: &Agent, conversation_id: Option<u64>, report_id: &str, text: &str) -> Notification {
    // An omitted target is an instruction to use the visible conversation,
    // which may be a different manager or the chief.
    let Some(id) = conversation_id.filter(|id| *id != 0) else {
        return Notification::not_attempted("未确认本次 Map 调用的管理会话；报告已保存，未通知其他会话。");
    };
    let request_id = format!("workflow-report:{report_id}");
    let (_, result) = agent.dispatch_input(&request_id, text, Some(id)).await;
    match result {
        super::InputResult::Admitted { .. } => Notification::durable_manager_submitted(),
        super::InputResult::Failed { code, message }
            if matches!(code, "console-run-not-ready" | "console-input-rejected") =>
            Notification::durable_manager_refused(message),
        super::InputResult::Failed { message, .. } => Notification::durable_manager_uncertain(message),
    }
}
enum NodeAction<'a> {
    Context,
    Approve { execution_id: &'a str, source: ApprovalSource },
    Report { body: &'a str, can_complete: bool, outputs: &'a [ResolvedFile] },
}

async fn node_request(state: &AppState, agent_id: &str, action: NodeAction<'_>) -> Option<RunResult> {
    let launches = state.pi_durable.native_launches.as_ref()?;
    let (id, parent) = match launches.owner(agent_id) {
        Ok(found) => found?,
        Err(error) => return Some(Err(node_error(error))),
    };
    let _membership = match state.authorize_agent(agent_id).await {
        Ok(token) => token,
        Err(error) => return Some(Err(RunError::Authentication(error))),
    };
    let result = async {
        let root = state.pi_durable.get(&id).filter(|root| root.runtime_kind == RuntimeKind::Native
            && matches!(root.status.borrow().status, Status::Ready | Status::Aborting)).ok_or_else(unavailable)?;
        match action {
            NodeAction::Context => ask_node(&root, agent_id, json!({"action":"context"})).await,
            NodeAction::Approve { execution_id, source } => {
                ask_node(&root, agent_id, json!({"action":"approve","executionId":execution_id,"source":source})).await
            }
            NodeAction::Report { body, can_complete, outputs } => {
                for file in outputs {
                    check_input_file(&file.path).map_err(|error| WireError::new("file-unreadable", format!("{}: {error}", file.id)))?;
                }
                let report_id = identity(&(agent_id, body, can_complete, outputs));
                let receipt = ask_node(&root, agent_id, json!({"action":"report","report":{
                    "reportId":report_id,"body":body,"canComplete":can_complete,"outputs":outputs,
                }})).await?;
                if receipt["saved"] != true || receipt["reportId"] != report_id { return Err(unavailable()); }
                let notification = match launches.reserve_notification(&id, &parent, agent_id, &report_id) {
                    Ok(true) => {
                        let conversation_id = call_conversation(&root.status.borrow(), &parent.call_id);
                        let text = format!("Workflow report\nRun: {}\nnode: {}\nReport: {}\n\n{}",
                            parent.call_id, parent.node_id, report_id, body);
                        dispatch_report_notification(&root, conversation_id, &report_id, &text).await
                    }
                    Ok(false) => Notification::not_attempted("同一份报告不重复通知管理会话。"),
                    Err(_) => Notification::not_attempted("未能确认本次报告的通知资格；报告已保存。"),
                };
                Ok(json!({"saved":true,"received":receipt["received"],"missing":receipt["missing"],"report":{
                    "id":report_id,"type":"report","runId":parent.call_id,"nodeId":parent.node_id,"executionId":parent.attempt_id,
                    "from":{"agentId":agent_id},"body":body,"canComplete":can_complete,"outputs":outputs,
                },"notification":notification,"guidance":"Report saved; the manager must still collect and complete it."}))
            }
        }
    }.await;
    Some(result.map(RunOutcome::Value).map_err(node_error))
}

pub(crate) async fn node_context(state: &AppState, agent_id: &str) -> Option<RunResult> {
    node_request(state, agent_id, NodeAction::Context).await
}

pub(crate) async fn node_approve(state: &AppState, agent_id: &str, execution_id: &str, source: ApprovalSource) -> Option<RunResult> {
    node_request(state, agent_id, NodeAction::Approve { execution_id, source }).await
}

pub(crate) async fn node_report(state: &AppState, agent_id: &str, body: &str, can_complete: bool, outputs: &[ResolvedFile]) -> Option<RunResult> {
    node_request(state, agent_id, NodeAction::Report { body, can_complete, outputs }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn definition(node: Value) -> Value {
        let map: maps::WorkflowMap = serde_json::from_value(json!({"title":"M","description":"","variables":[],"nodes":{"n":node}})).unwrap();
        map_definition(map, &BTreeMap::new())
    }

    #[test]
    fn auto_close_projects_only_for_ordinary_nodes() {
        let ordinary = definition(json!({"bot_id":"b","title":"t","input_message":"","dock":"z","blocked_by":[],"auto_close":true}));
        assert_eq!(ordinary["nodes"]["n"]["autoClose"], json!(true));
        let off = definition(json!({"bot_id":"b","title":"t","input_message":"","dock":"z","blocked_by":[]}));
        assert!(off["nodes"]["n"].get("autoClose").is_none());
        let end = definition(json!({"bot_id":"b","title":"t","input_message":"","dock":"z","blocked_by":[],"auto_close":true,"end_node":true}));
        assert!(end["nodes"]["n"].get("autoClose").is_none());
    }

    #[test]
    fn close_requires_the_launch_receipt_owner() {
        let parent = Parent { call_id: "call".into(), node_id: "node".into(), attempt_id: "attempt".into() };
        assert!(same_dispatch(None, "root", &parent).is_err());
        assert!(same_dispatch(Some(("other-root".into(), parent.clone())), "root", &parent).is_err());
        assert!(same_dispatch(Some(("root".into(), Parent { attempt_id: "other".into(), ..parent.clone() })), "root", &parent).is_err());
        assert!(same_dispatch(Some(("root".into(), parent.clone())), "root", &parent).is_ok());
    }

    #[tokio::test]
    async fn report_notification_admits_one_manager_input() {
        use std::io::{BufRead, BufReader};
        let (reader, writer) = std::io::pipe().unwrap();
        let metadata = super::super::history::StoredAgent {
            agent_id: "manager".into(), conversation_id: 9, anchor_conversation_id: Some(1),
            launch_run_id: Some("run".into()), runtime_kind: super::super::RuntimeKind::Native,
            cwd: "C:/tmp".into(),
            launch: super::super::Launch {
                dock_id: "dock".into(), name: "Manager".into(),
                model: "fixture/mechanical".into(), thinking: super::super::Thinking::High,
            },
            source_task_id: None, launch_options: None, purpose: Some(super::super::Purpose::Manager),
            instructions: None,
        };
        let agent = super::super::Agent::new(
            metadata, None, Arc::new(crate::chief::Authority::new(PathBuf::from("unused")))).unwrap();
        *agent.stdin.lock().unwrap() = Some(writer);
        agent.status.send_modify(|view| {
            view.status = super::super::Status::Ready;
            view.workflow = Some(serde_json::json!({"calls":[{"callId":"dispatch:62","conversationId":64}]}));
        });
        assert_eq!(super::call_conversation(&agent.status.borrow(), "dispatch:62"), Some(64));
        let peer = {
            let agent = Arc::clone(&agent);
            std::thread::spawn(move || {
                let mut line = String::new();
                BufReader::new(reader).read_line(&mut line).unwrap();
                let frame: Value = serde_json::from_str(&line).unwrap();
                assert_eq!(frame["type"], "input");
                assert_eq!(frame["requestId"], "workflow-report:r1");
                assert_eq!(frame["conversationId"], 64);
                assert!(frame["text"].as_str().unwrap().contains("Workflow report"));
                assert!(agent.event(super::super::Frame {
                    agent_id: agent.id.clone(), run_id: agent.run_id.clone(),
                    event: super::super::RuntimeEvent::InputAccepted {
                        command_id: frame["commandId"].as_u64().unwrap(), submission_id: 7,
                    },
                }, Path::new("."), &std::sync::Weak::new()).is_ok());
            })
        };
        let notification = serde_json::to_value(
            dispatch_report_notification(&agent, Some(64), "r1", "Workflow report\nbody").await).unwrap();
        peer.join().unwrap();
        assert_eq!(notification["status"], "submitted");
    }

}
