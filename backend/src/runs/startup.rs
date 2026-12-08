//! Run-only Chat preparation, association, input and failure finalization.
use super::*;

use crate::herdr::AgentLaunchEffect;
use crate::scheduler::maps::{InputRule, MapNode, ResolvedFile};

async fn resolve_inputs(state: &AppState, run: &Run, rules: &[InputRule], zone_input: Option<&str>) -> Result<Vec<ResolvedFile>, String> {
    let reports = if rules.iter().any(|rule| matches!(rule, InputRule::Node { .. })) { reports::read(state, run).await? } else { Vec::new() };
    let mut inputs = Vec::with_capacity(rules.len());
    for rule in rules {
        let id = rule.id();
        let failed = |error| format!("输入 {id}：{error}");
        let path = match rule {
            InputRule::File { path, zone_id, .. } => {
                if !crate::scheduler::maps::valid_relative_file(path) { return Err(format!("输入 {id} 必须是 zone 内相对路径；请迁移 Map 后启动新 Run。")); }
                let zone_id = zone_id.as_deref().or(run.manager_zone_id.as_deref()).ok_or("旧 Run 缺少 zone 绑定快照；请迁移 Map 后启动新 Run")?;
                let root = run.zone_bindings.get(zone_id).ok_or_else(|| format!("zone {zone_id} 不在本次 Run 启动快照中；请启动新 Run"))?;
                crate::zones::browse::checked_file(root, path).map_err(|error| failed(error.message()))?
            }
            InputRule::Run { run_file_ref, .. } => {
                let Some(file) = run.map_input.files.iter().find(|file| file.id == *run_file_ref) else { continue; };
                preflight::check_input_path(&file.path).map_err(failed)?;
                file.path.clone()
            }
            InputRule::Node { source_node_ref, node_output_ref, .. } => {
                let execution = run.nodes.get(source_node_ref).and_then(|node| node.execution.as_ref()).ok_or_else(|| format!("输入 {id} 缺少上游执行：{source_node_ref}"))?;
                let file = reports.iter().rev().filter(|report| report.run_id == run.id && report.node_id == *source_node_ref && report.execution_id == execution.id)
                    .find_map(|report| report.outputs.iter().find(|file| file.id == *node_output_ref))
                    .ok_or_else(|| format!("输入 {id} 缺少上游输出：{source_node_ref}/{node_output_ref}"))?;
                preflight::check_input_path(&file.path).map_err(failed)?;
                file.path.clone()
            }
        };
        // The selector will be opened once to parse its material instead.
        if zone_input != Some(id) {
            std::fs::File::open(&path).map_err(|error| failed(format!("文件 {path} 不可读：{error}")))?;
        }
        inputs.push(ResolvedFile { id: id.to_owned(), path });
    }
    Ok(inputs)
}

pub(super) struct InputPlacement {
    pub(super) zone: (String, String),
    pub(super) inputs: Vec<ResolvedFile>,
}

pub(super) async fn resolve_input_placement(state: &AppState, run: &Run, node: &MapNode, input_id: &str) -> Result<InputPlacement, String> {
    let inputs = resolve_inputs(state, run, &node.input_rule, Some(input_id)).await?;
    let material = inputs.iter().find(|file| file.id == input_id).ok_or_else(|| format!("zone 输入 {input_id} 缺少文件绑定"))?;
    let zone = crate::scheduler::input_dispatch_zone(state, material).await?;
    Ok(InputPlacement { zone, inputs })
}

pub(super) fn material_directory(zone: &str, id: &str) -> PathBuf {
    std::path::Path::new(zone).join(".manager-zone").join(".workflow").join(id)
}

pub(super) async fn write_github_materials(
    state: &AppState,
    zone: &str,
    id: &str,
    github: &preflight::GitHubExploration,
) -> Result<ResolvedFile, String> {
    use preflight::GitHubExploration as GitHub;
    use std::io::{Error, ErrorKind};

    #[derive(Serialize)]
    struct CloneRequest<'a> {
        github_url: &'a str,
        parent_directory: &'a str,
    }

    let clone = serde_json::to_vec(&CloneRequest {
        github_url: &github.github_url,
        parent_directory: &github.parent_directory,
    }).map_err(|e| e.to_string())?;

    let directory = material_directory(zone, id);
    let scope = directory.parent().expect("material parent").to_path_buf();
    let zone = PathBuf::from(zone);
    let state = state.clone();
    let failed = |e| format!("无法写入 Run 启动材料，未发起管理者 Chat：{e}");
    tokio::task::spawn_blocking(move || state.runs.files.with(std::slice::from_ref(&scope), |access| {
        // Do not follow a link or recreate a removed manager zone.
        for path in scope.ancestors() {
            match access.symlink_metadata(path) {
                Ok(metadata) if metadata.is_dir() && !crate::zones::browse::is_link_like(&metadata) => {},
                Ok(_) => return Err(Error::new(ErrorKind::PermissionDenied, format!("材料目录不能经过链接或非目录：{}", path.display()))),
                Err(e) if e.kind() == ErrorKind::NotFound && path != zone && path.starts_with(&zone) => {},
                Err(e) => return Err(e),
            }
        }
        access.create_dir_all(&scope)?;
        access.create_dir(&directory)?;
        let path = directory.join("clone_request.json");
        access.create(&path, &clone)?;
        let path = path.into_os_string().into_string().map_err(|_| Error::new(ErrorKind::InvalidData, "材料路径不是有效的 UTF-8"))?;
        Ok(ResolvedFile { id: GitHub::CLONE.into(), path })
    })).await.map_err(|e| format!("无法写入 Run 启动材料，未发起管理者 Chat：{e}"))?.and_then(|result| result).map_err(failed)
}

pub(super) async fn manager_interrupted(state: &AppState, id: &str, error: &map_launch::Error) {
    state.runs.active.lock().await.insert(id.to_owned(), Some(StartupFailure {
        stage: "internal".into(),
        message: error.message(),
        effects: Some(Effects { records_initialized: true, agent_start_outcome: Some(error.effect()), ..Effects::default() }),
    }));
}

pub(super) fn create_run_directory(access: &crate::files::FileAccess, directory: &std::path::Path) -> Result<(), String> {
    let root = directory.parent().expect("Run storage root");
    for ancestor in root.ancestors() {
        match access.symlink_metadata(ancestor) {
            Ok(metadata) if metadata.is_dir() && !crate::zones::browse::is_link_like(&metadata) => {},
            Ok(_) => return Err(format!("Run 目录不能经过链接或非目录：{}", ancestor.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
            Err(e) => return Err(e.to_string()),
        }
    }
    access.create_dir_all(root).map_err(|e| e.to_string())?;
    access.create_dir(directory).map_err(|e| e.to_string())
}

pub(super) async fn manager(
    state: &AppState,
    mut run: Run,
    task: crate::tasks::Task,
    mut preset: crate::tasks::catalog::ResolvedPreset,
    delegation: Option<crate::chief_delegation::Launch>,
) -> Result<(), map_launch::Error> {
    let mut effects = Effects { records_initialized: true, ..Effects::default() };
    let mut stage = "environment";
    let result: Result<(), ProtocolError> = async {
        preset.env.suite_args = state.tasks.prepare_environment(&task).map_err(|error| error.message())?;
        if let Some(github) = run.launch_options.as_ref().and_then(|options| options.github_exploration.as_ref()) {
            stage = "materials";
            let binding = write_github_materials(state, &run.zone, &run.id, github).await?;
            let lock = state.runs.operations.lock().await.entry(run.id.clone()).or_default().clone();
            let _operation = lock.lock().await;
            run.name = state.runs.read(state, &run.id).await?.name;
            run.map_input.files.push(binding);
            save_run(state, &run).await?;
        }
        protocol(state, &mut run, &task, &preset, Role::Manager, None, delegation.as_ref(), &mut effects, &mut stage).await
    }.await;
    let effect = effects.agent_start_outcome.unwrap_or(AgentLaunchEffect::NotStarted);
    let mut result = result.map_err(|error| match error {
        ProtocolError::Launch(error) => error,
        ProtocolError::Commit(CommitError::Failed(message)) => map_launch::Error::Unknown { effect, cause: map_launch::Cause::Internal(message) },
        ProtocolError::Commit(CommitError::Denied(_)) => unreachable!("root creation was already authorized"),
    });
    let mut message = result.as_ref().err().map(map_launch::Error::message);
    if let Some(launch) = &delegation
        && let Err(error) = launch.finish_run(&run, &effects, result.as_ref().err().zip(message.as_deref()).map(|(error, message)| {
            use crate::chats::{Failure, FailureStage};
            let stage = match stage {
                "workspace" => FailureStage::Workspace,
                "tab" => FailureStage::Tab,
                "submit" => FailureStage::Submit,
                _ => FailureStage::Start,
            };
            Failure { stage, code: error.code().into(), message: message.into() }
        }))
    {
        let cause = format!("最终委派状态无法保存：{error}；先前失败：{message:?}。现场保留，不自动重试。");
        message = Some(cause.clone());
        result = Err(map_launch::Error::Unknown { effect, cause: map_launch::Cause::Internal(cause) });
    }
    if let Err(error) = &result {
        eprintln!("[workflow] run={} manager-start stage={stage} effects={} code={}；已发生的外部效果未回滚，不自动重试。",
            run.id, serde_json::to_string(&effects).unwrap_or_default(), error.code());
        state.runs.active.lock().await.insert(run.id,
            Some(StartupFailure { stage: stage.to_owned(), message: message.expect("startup failure has a diagnostic"), effects: Some(effects) }),
        );
    }
    result
}

pub(super) async fn node(state: &AppState, run: &mut Run, id: &str, retry_reason: Option<&str>, target: Result<crate::scheduler::DispatchTarget<'_>, String>, resolved_inputs: Option<Vec<ResolvedFile>>) -> Result<serde_json::Value, CommitError> {
    let mut effects = Effects { records_initialized: true, ..Effects::default() };
    let mut stage = "resolve";
    let mut authorized = false;
    let mut candidate = run.clone();
    if retry_reason.is_some() {
        let node = candidate.nodes.get_mut(id).unwrap();
        node.previous_executions.push(ExecutionFact { execution: node.execution.take(), failure: node.failure.take() });
        node.completion = None;
    }
    let result: Result<(), CommitError> = async {
        let target = target.as_ref().map_err(Clone::clone)?;
        crate::zones::browse::checked_root(&target.zone).map_err(|error| error.message())?;
        let prepared = match target.script.clone() {
            Some(script) => {
                let owned = state.clone();
                Some(tokio::task::spawn_blocking(move || scripts::prepare_script(&owned, &script)).await
                    .map_err(|error| error.to_string())?.map_err(|error| error.to_string())?)
            }
            None => None,
        };
        let identity = match &target.script {
            Some(script) => ExecutionTarget::Script(ScriptExecution { kind: ScriptKind::Typescript, script: script.clone(), lifecycle: Lifecycle::Running { started_at: scripts::now() } }),
            None => {
                let task = target.task.as_ref().ok_or("缺少 Chat 执行 Task")?;
                ExecutionTarget::Chat(ChatExecution { task_id: task.id.clone(), agent: task.agent, chat: None, child_run_id: None })
            }
        };
        let node = candidate.nodes.get_mut(id).unwrap();
        node.execution = Some(NodeExecution { id: crate::chats::new_creation_id(), target: identity, zone_id: Some(target.zone_id.clone()), zone: target.zone.clone(), input_rule: Some(target.input_rule.to_vec()), output_rule: Some(target.output_rule.to_vec()), inputs: Some(Vec::new()), auto_approved: target.auto_approved, approved: false, approval_source: None, auto_close: target.auto_close, end_node: target.end_node });
        let inputs = match resolved_inputs {
            Some(inputs) => inputs,
            None => resolve_inputs(state, &candidate, target.input_rule, None).await?,
        };
        candidate.nodes.get_mut(id).unwrap().execution.as_mut().unwrap().inputs = Some(inputs);
        if let Some(prepared) = prepared {
            let membership = authorize_manager(state, run).await?;
            authorized = true;
            candidate.nodes.get_mut(id).unwrap().status = "running".into();
            save_run(state, &candidate).await?;
            drop(membership);
            *run = candidate.clone();
            scripts::launch(state.clone(), candidate.clone(), id.to_owned(), prepared, target.input.to_owned());
            return Ok(());
        }
        let task = target.task.as_ref().ok_or("缺少 Chat 执行 Task")?;
        let (mut child, mut preset) = match &target.map {
            Some(map) => {
                let (child, preset) = prepare_child(state, &mut candidate, id, map, target, &mut effects, &mut stage, &mut authorized).await?;
                (Some(child), preset)
            }
            None => {
                let role = if target.end_node { crate::tasks::catalog::ExecutionRole::Standalone } else { crate::tasks::catalog::ExecutionRole::Node };
                let mut preset = state.tasks.catalog().and_then(|catalog| catalog.resolve_for_role(task, role)).map_err(|e| e.message())?;
                crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
                preset.env.check_entrypoints()?;
                (None, preset)
            }
        };
        stage = "environment";
        let result = async {
            preset.env.suite_args = state.tasks.prepare_environment(task).map_err(|error| error.message())?;
            protocol(state, &mut candidate, task, &preset,
                Role::Node { id, target, committed: run, authorized: &mut authorized }, child.as_mut(), None, &mut effects, &mut stage).await.map_err(ProtocolError::into_commit)
        }.await;
        if let (Some(child), Err(CommitError::Failed(message))) = (child, &result) {
            state.runs.active.lock().await.insert(child.id, Some(StartupFailure { stage: stage.into(), message: message.clone(), effects: Some(effects.clone()) }));
        }
        result
    }.await;
    if let Err(failure) = result {
        let message = match failure {
            CommitError::Failed(message) => message,
            denied @ CommitError::Denied(_) => return Err(denied),
        };
        let membership = if authorized { None } else { Some(authorize_manager(state, run).await?) };
        let failure = StartupFailure { stage: stage.into(), message, effects: Some(effects.clone()) };
        let node = candidate.nodes.get_mut(id).unwrap();
        if retry_reason.is_some() && node.execution.is_none() {
            // Resolution failed before a target was usable. Retain a distinct
            // attempt referencing the failed source, never the old Chat.
            node.execution = node.previous_executions.last().and_then(|fact| fact.execution.as_ref()).and_then(|previous| {
                let identity = match &previous.target {
                    ExecutionTarget::Chat(chat) => ExecutionTarget::Chat(ChatExecution { task_id: chat.task_id.clone(), agent: chat.agent, chat: None, child_run_id: None }),
                    ExecutionTarget::Script(script) => ExecutionTarget::Script(ScriptExecution { kind: ScriptKind::Typescript, script: script.script.clone(), lifecycle: Lifecycle::Running { started_at: scripts::now() } }),
                    ExecutionTarget::LegacyScript(_) => return None,
                };
                Some(NodeExecution { id: crate::chats::new_creation_id(), target: identity, zone_id: target.as_ref().ok().map(|target| target.zone_id.clone()).or_else(|| previous.zone_id.clone()), zone: target.as_ref().map(|target| target.zone.clone()).unwrap_or_else(|_| previous.zone.clone()), input_rule: None, output_rule: None, inputs: None, auto_approved: target.as_ref().map_or(previous.auto_approved, |target| target.auto_approved), approved: false, approval_source: None, auto_close: false, end_node: target.as_ref().map_or(previous.end_node, |target| target.end_node) })
            });
        }
        node.status = "failed".into();
        node.failure = Some(failure.clone());
        let execution = serde_json::json!(node.execution);
        let persistence_error = save_run(state, &candidate).await.err();
        drop(membership);
        let history_error = if persistence_error.is_none() {
            *run = candidate;
            record_dispatch(state, run, id, retry_reason).await.err()
        } else { None };
        eprintln!("[workflow] run={} node={} action={} execution={} stage={} effects={} error={} persistence-error={:?} history-error={:?}；已发生外部效果未回滚，不自动重试。", run.id, id, if retry_reason.is_some() { "retry-failed" } else { "dispatch-failed" }, execution, stage, serde_json::to_string(&effects).unwrap_or_default(), failure.message, persistence_error, history_error);
        let mut value = serde_json::json!({"nodeId":id,"status":"failed","execution":execution,"failure":failure,"effects":effects,"persistenceError":persistence_error});
        operation::history_feedback(&mut value, history_error);
        return Ok(value);
    }
    *run = candidate;
    let history_error = record_dispatch(state, run, id, retry_reason).await.err();
    if let Some(message) = &history_error {
        eprintln!("[workflow] run={} node={} dispatch-history error={}；状态已提交，未回滚。", run.id, id, message);
    }
    let mut value = serde_json::json!({"nodeId":id,"status":"running","effects":effects});
    operation::history_feedback(&mut value, history_error);
    Ok(value)
}

fn child_run_input(parent_input: &str, node_input: &str) -> String {
    match (parent_input, node_input) {
        ("", input) | (input, "") => input.to_owned(),
        (parent_input, node_input) => {
            // Keep both texts literal; only the source boundaries are generated.
            let parts = ["[父 Run 本次要求]\n", parent_input, "\n[/父 Run 本次要求]\n\n[调用节点委托]\n", node_input, "\n[/调用节点委托]"];
            let mut input = String::with_capacity(parts.iter().map(|part| part.len()).sum());
            for part in parts {
                input.push_str(part);
            }
            input
        }
    }
}

async fn prepare_child(state: &AppState, parent: &mut Run, node_id: &str, map: &str, target: &crate::scheduler::DispatchTarget<'_>, effects: &mut Effects, stage: &mut &'static str, authorized: &mut bool) -> Result<(Run, crate::tasks::catalog::ResolvedPreset), CommitError> {
    *stage = "child-prepare";
    let task = target.task.as_ref().ok_or("子 Run 缺少 manager Task")?;
    let execution = parent.nodes[node_id].execution.as_ref().ok_or("缺少父 execution")?;
    let input = preflight::RunPreflightRequest {
        manager_task_id: task.id.clone(), zone: target.zone_id.clone(),
        user_input: child_run_input(&parent.map_input.run_input, target.input),
        file_inputs: execution.inputs.clone().ok_or("缺少父执行输入")?, github_exploration: None,
    };
    let origin = prelaunch::Origin::Child { parent: ParentExecution {
        run_id: parent.id.clone(), node_id: node_id.to_owned(), execution_id: execution.id.clone(),
    }};
    let membership = authorize_manager(state, parent).await?;
    let preparation = prelaunch::prepare(state, map.to_owned(), input, crate::chats::new_creation_id(), origin).await.map_err(|error| match error {
        RunError::Preflight(failure) => failure.message(),
        RunError::Failed(value) => value["message"].as_str().unwrap_or_default().to_owned(),
        _ => unreachable!("only Map reading or preparation persistence can fail here"),
    })?;
    drop(membership);
    *stage = "child-preflight";
    let lock = state.runs.operations.lock().await.entry(preparation.id.clone()).or_default().clone();
    let _operation = lock.lock().await;
    let checked = prelaunch::check_current(state, &preparation, launch::Scope::ParentNative).await.map_err(|failure| failure.message())?;
    crate::scheduler::maps::check_child_interface(&checked.run.map, map, target.input_rule, target.output_rule).map_err(|error| error.message)?;
    if checked.task != *task { return Err("子 Run 的管理者 Task 已变化；未启动本次执行。".into()); }
    let launch::Manager::Native(preset) = checked.manager else { unreachable!("native parent scope") };
    let (mut child, source) = preparation.into_execution(checked.run);
    if let Some(parent_naming) = &parent.naming {
        let naming = child.naming.as_mut().expect("validated Map naming");
        let mut path = parent_naming.map_path.clone();
        path.append(&mut naming.map_path);
        naming.map_path = path;
        child.name = Some(naming.manager_title());
    } else {
        // Legacy trees retain original naming without invented ancestry.
        child.name = None;
        child.naming = None;
    }
    child.workspace_name.clone_from(&parent.workspace_name);
    child.zone.clone_from(&target.zone);
    child.zone_bindings.insert(target.zone_id.clone(), target.zone.clone());

    *stage = "child-register";
    let membership = authorize_manager(state, parent).await?;
    *authorized = true;
    *parent.nodes.get_mut(node_id).unwrap().execution.as_mut().unwrap().child_run_id_mut() = Some(child.id.clone());
    save_run(state, parent).await?;
    drop(membership);
    effects.child_run_id = Some(child.id.clone());
    *stage = "child-initialize";
    prelaunch::freeze(state, &child, source).await?;
    state.runs.active.lock().await.insert(child.id.clone(), None);
    effects.child_records_initialized = true;
    Ok((child, preset))
}

// These are the two Run startup roles, not extension points. Node callers hold
// the Run operation lock; only manager association acquires it here.
enum Role<'a> {
    Manager,
    Node {
        id: &'a str,
        target: &'a crate::scheduler::DispatchTarget<'a>,
        committed: &'a mut Run,
        authorized: &'a mut bool,
    },
}

enum ProtocolError {
    Commit(CommitError),
    Launch(map_launch::Error),
}

impl From<CommitError> for ProtocolError {
    fn from(error: CommitError) -> Self { Self::Commit(error) }
}

impl From<String> for ProtocolError {
    fn from(message: String) -> Self { Self::Commit(message.into()) }
}

impl From<&str> for ProtocolError {
    fn from(message: &str) -> Self { Self::Commit(message.into()) }
}

impl ProtocolError {
    fn into_commit(self) -> CommitError {
        match self {
            Self::Commit(error) => error,
            Self::Launch(error) => CommitError::Failed(error.into_message()),
        }
    }
}

async fn protocol(
    state: &AppState,
    run: &mut Run,
    task: &crate::tasks::Task,
    preset: &crate::tasks::catalog::ResolvedPreset,
    mut role: Role<'_>,
    mut child: Option<&mut Run>,
    delegation: Option<&crate::chief_delegation::Launch>,
    effects: &mut Effects,
    stage: &mut &'static str,
) -> Result<(), ProtocolError> {
    *stage = "workspace";
    if let Role::Node { authorized, .. } = &mut role && !**authorized {
        drop(authorize_manager(state, run).await?);
        **authorized = true;
    }
    let (workspace, directory) = {
        use crate::herdr::placement::Scenario;
        let scenario = match &role {
            Role::Manager => match delegation {
                None => Scenario::RootMap { cwd: &run.zone, workspace_name: &run.workspace_name },
                Some(_) => Scenario::ChiefDelegatedMap { cwd: &run.zone, workspace_name: &run.workspace_name },
            },
            Role::Node { target, committed, .. } => {
                let manager_workspace_id = committed.manager.as_ref().map(|chat| chat.workspace_id.as_str());
                if child.is_some() {
                    Scenario::NestedMap { cwd: &target.zone, manager_workspace_id }
                } else {
                    Scenario::Node { cwd: &target.zone, manager_workspace_id }
                }
            }
        };
        let mapping = scenario.directory(&state.herdr).await.map_err(|e| e.message())?;
        let workspace = mapping.workspace(&state.herdr).await.map_err(|e| e.message())?.workspace;
        (workspace, mapping.directory)
    };
    effects.workspace_id = Some(workspace.id.clone());
    let zone = directory.as_deref().expect("Run launch always specifies an execution directory");
    crate::zones::browse::checked_root(zone).map_err(|e| e.message())?;
    let naming = child.as_deref().unwrap_or(run).naming.as_ref();
    let name = match (naming, &role) {
        (Some(naming), Role::Node { id, target, .. }) if child.is_none() => naming.node_title(id, target.title),
        (Some(naming), _) => naming.manager_title(),
        (None, _) => delegation.map(|launch| launch.name.clone()).unwrap_or_else(|| crate::chats::render_chat_name(&task.chat_name, zone, task, &crate::chats::new_chat_no())),
    };
    *stage = "tab";
    let kind = task.agent.label();
    use crate::chats::startup::{self, Destination, LaunchSelection, Progress};
    let selection = LaunchSelection {
        role: crate::herdr::launch::LaunchRole::Business,
        zone_id: match &role {
            Role::Manager => run.manager_zone_id.as_deref(),
            Role::Node { target, .. } => Some(target.zone_id.as_str()),
        },
        workspace_name: workspace.label,
        workspace_target: None,
        chat_name_rule: (naming.is_none() && delegation.is_none()).then_some(task.chat_name.as_str()),
        input: None,
        retro: None,
        origin: None,
    };
    let started = startup::start_task(&state.herdr, &state.launches,
        Destination { workspace: &workspace.id, cwd: Some(zone), title: &name, kind }, preset, task, selection, |event| {
            match event {
                Progress::Tab(target) => {
                    effects.tab_id = Some(target.location.tab_id.clone());
                    effects.pane_id = Some(target.location.pane_id.clone());
                    effects.agent_name = target.agent_name().map(str::to_owned);
                    *stage = "start";
                }
                Progress::Started(_) => *stage = "identity",
            }
            std::future::ready(())
        }).await.map_err(|error| {
            if let Some((chat_id, session_id)) = error.admitted {
                effects.chat_id = Some(chat_id);
                effects.session_id = Some(session_id);
            }
            effects.agent_start_outcome = Some(error.effect);
            effects.agent_started = error.effect == AgentLaunchEffect::Started;
            ProtocolError::Launch(map_launch::Error::from_start(error.kind, error.effect))
        })?;
    effects.agent_start_outcome = Some(AgentLaunchEffect::Started);
    effects.agent_started = true;
    let identity = &started.identity;
    let location = &started.target.location;
    let chat_id = started.chat_id();
    effects.session_id = Some(identity.session_id.clone());
    effects.chat_id = Some(chat_id.to_owned());
    if let Role::Node { id, .. } = &role {
        let execution = run.nodes[*id].execution.as_ref().ok_or("缺少冻结执行。")?;
        if run.chat_claimed_by_other_execution(chat_id, &execution.id) {
            return Err("Chat 已属于本 Run 的管理者或其他执行，不能重复关联。".into());
        }
    }
    let chat = ChatReference {
        chat_id: chat_id.to_owned(), workspace_id: workspace.id.clone(),
        tab_id: location.tab_id.clone(), pane_id: location.pane_id.clone(),
        // App launches the native agent directly; navigation never uses a TUI alias there.
        agent_name: effects.agent_name.clone().unwrap_or_else(|| kind.to_owned()),
    };
    // Manager initialization and ordinary Run operations acquire in the same order.
    let manager_lock = if matches!(&role, Role::Manager) {
        Some(state.runs.operations.lock().await.entry(run.id.clone()).or_default().clone())
    } else { None };
    let operation = match &manager_lock { Some(lock) => Some(lock.lock().await), None => None };
    let membership = state.chief.membership.lock().await;
    started.require_admission().await.map_err(|error| error.message())?;
    if let Some(child) = child.as_deref_mut() {
        child.manager = Some(chat.clone());
        *stage = "child-association";
        save_run(state, child).await?;
    }
    match &role {
        Role::Manager => run.manager = Some(chat),
        Role::Node { id, .. } => *run.nodes.get_mut(*id).unwrap().execution.as_mut().unwrap().chat_mut() = Some(chat),
    }
    *stage = "association";
    match &mut role {
        Role::Manager => {
            // Merge names saved while host startup was pending, under the same
            // operation lock as rename. No file coordination spans host calls.
            let paths = Runs::paths(state, &run.id);
            let mut associated = run.clone();
            let association_paths = paths.clone();
            *run = state.runs.files.with_async(&paths, move |access| Box::pin(async move {
                associated.name = access.read_json::<Run>(&association_paths[0])?.name;
                access.replace(&association_paths[0], &serde_json::to_vec_pretty(&associated).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                Ok::<_, String>(associated)
            })).await.map_err(|e| e.to_string())??;
        }
        Role::Node { committed, .. } => {
            save_run(state, run).await?;
            **committed = run.clone();
        }
    }
    effects.association_saved = true;
    if let Some(launch) = delegation {
        *stage = "delegation-association";
        let node = launch.store.bind(&launch.id, chat_id).map_err(|error| error.to_string())?;
        if let Some(node) = node {
            if let Err(error) = state.topology.upsert(node) {
                eprintln!("chat topology persistence failed: {error:?}");
            }
        }
    } else if let Role::Node { id, .. } = &role {
        if let Some(execution) = run.nodes.get(*id).and_then(|node| node.execution.as_ref()) {
            let delegation = match &run.origin {
                crate::runs::prelaunch::Origin::Chief { delegation_id } => {
                    state.delegations.node(delegation_id).ok().flatten()
                }
                _ => None,
            };
            let parent = crate::chief_topology::ChatParent::Task {
                run_id: run.id.clone(),
                node_id: (*id).to_owned(),
                execution_id: execution.id.clone(),
            };
            let node = crate::chief_topology::ChatNode {
                chat_id: chat_id.to_owned(),
                root: delegation.as_ref().map(|node| node.root.clone()).unwrap_or_default(),
                parent,
                delegation_id: String::new(),
                source_task_id: task.id.clone(),
                run_id: Some(run.id.clone()),
                claim_id: delegation.as_ref().map(|node| node.claim_id.clone()).unwrap_or_default(),
                created_at: 0,
            };
            if let Err(error) = state.topology.upsert(node) {
                eprintln!("chat topology persistence failed: {error:?}");
            }
        }
    }
    drop(membership);
    drop(operation);
    *stage = "ready";
    started.ready().await.map_err(|error| ProtocolError::Launch(map_launch::Error::Unknown {
        effect: AgentLaunchEffect::Started, cause: map_launch::Cause::Host(error),
    }))?;
    *stage = "submit";
    let text = if let Some(launch) = delegation {
        std::borrow::Cow::Borrowed(launch.prompt.as_str())
    } else {
        let fixed = &task.trigger.prompt;
        let skill = preset.trigger.native_skill.as_deref();
        let text = match &role {
            Role::Manager => state.prompts.manager(fixed, skill, &run.manager_context(state), None),
            Role::Node { id, target, .. } => {
                use crate::prompts::{NodeContext, NodeRole};
                let execution = run.nodes[*id].execution.as_ref().ok_or("缺少冻结执行。")?;
                state.prompts.node(fixed, skill, &NodeContext {
                    background: &run.map_input.run_input,
                    input: target.input,
                    files: execution.inputs.as_deref().ok_or("缺少冻结输入地址。")?,
                    role: (!execution.end_node).then(|| NodeRole {
                        id,
                        title: &target.title,
                        run_files: run.prompt_files(state),
                        output_rule: execution.output_rule.as_deref(),
                        auto_approved: execution.auto_approved,
                    }),
                    child: child.as_deref().map(|child| child.manager_context(state)),
                })
            }
        }.map_err(|error| error.to_string())?;
        std::borrow::Cow::Owned(text)
    };
    if let Err(error) = started.submit_once(&text, || {
        effects.input_attempted = true;
        effects.input_outcome = Some(InputOutcome::Unknown);
    }).await {
        if effects.input_attempted && matches!(error, crate::herdr::HerdrError::NotStarted(_) | crate::herdr::HerdrError::CommandFailed { .. }) {
            effects.input_outcome = Some(InputOutcome::Rejected);
        }
        return Err(ProtocolError::Launch(map_launch::Error::Unknown {
            effect: AgentLaunchEffect::Started, cause: map_launch::Cause::Host(error),
        }));
    }
    effects.input_submitted = true;
    effects.input_outcome = Some(InputOutcome::Submitted);
    if let Role::Node { id, .. } = role {
        run.nodes.get_mut(id).unwrap().status = "running".into();
        *stage = "state";
        save_run(state, run).await?;
    }
    Ok(())
}

async fn record_dispatch(state: &AppState, run: &Run, id: &str, retry_reason: Option<&str>) -> Result<(), String> {
    let paths = Runs::paths(state, &run.id);
    let node = &run.nodes[id];
    let mut entry = serde_json::json!({"at":SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64,"action":"dispatch","nodeId":id,"status":node.status,"execution":node.execution,"failure":node.failure});
    if let Some(reason) = retry_reason {
        entry["action"] = serde_json::json!("retry");
        entry["reason"] = serde_json::json!(reason);
        entry["actor"] = serde_json::json!(run.manager);
        if let Some(previous) = node.previous_executions.last() {
            entry["previousExecution"] = serde_json::json!(previous.execution);
            entry["previousFailure"] = serde_json::json!(previous.failure);
        }
    }
    state.runs.files.with_async(&paths.clone(), move |access| Box::pin(async move {
        access.append_jsonl::<BTreeMap<String, serde_json::Value>>(&paths[1], &entry)
    })).await.map_err(|e| e.to_string())?
}

