//! Chief Bot delegation: preview facts, launch real Agents/Runs, and persist
//! provenance before sending business input. No synthetic workflow identities.
use crate::{
    AppState,
    agents::{self, AgentLaunch},
    chief_topology::{AgentNode, AgentParent},
    files::FileStore,
    scheduler::{maps::OutputRule, object_array},
    tasks::{Task, TaskType, catalog::{ExecutionRole, ExtensionScope, ResolvedPreset}},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Material {
    id: String,
    dock_id: String,
    path: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DispatchRequest {
    agent_id: String,
    bot_id: String,
    #[serde(default)]
    dock_id: String,
    input: String,
    #[serde(default)]
    materials: Vec<Material>,
    #[serde(default, deserialize_with = "object_array", skip_serializing_if = "Vec::is_empty")]
    output_rule: Vec<OutputRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    manager_task_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BusinessInputs {
    user_input: String,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    parameters: serde_json::Map<String, Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    materials: Vec<Material>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    output_rule: Vec<OutputRule>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Facts {
    request: DispatchRequest,
    bot: Value,
    task: Task,
    cwd: String,
    name: String,
    materials: Vec<Material>,
    prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    map: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    business_inputs: Option<BusinessInputs>,
}
struct Prepared {
    facts: Facts,
    preset: ResolvedPreset,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim_id: Option<String>,
    facts: Provenance,
    launch: AgentLaunch,
    #[serde(skip_serializing_if = "Option::is_none")]
    agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) run_id: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum Provenance {
    Ordinary(Facts),
    NativeTask(NativeTaskProvenance),
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeTaskProvenance {
    chief_agent_id: String,
    task_id: String,
    invocation_digest: String,
    output_rule: Vec<OutputRule>,
}

impl Record {
    pub(crate) fn source_task_id(&self) -> &str {
        match &self.facts {
            Provenance::Ordinary(facts) => &facts.task.id,
            Provenance::NativeTask(facts) => &facts.task_id,
        }
    }

    pub(crate) fn output_rule(&self) -> &[OutputRule] {
        match &self.facts {
            Provenance::Ordinary(facts) => &facts.request.output_rule,
            Provenance::NativeTask(facts) => &facts.output_rule,
        }
    }

    pub(crate) fn chief_agent_id(&self) -> &str {
        match &self.facts {
            Provenance::Ordinary(facts) => &facts.request.agent_id,
            Provenance::NativeTask(facts) => &facts.chief_agent_id,
        }
    }

    pub(crate) fn topology(&self) -> Option<AgentNode> {
        let agent_id = self.agent_id.clone()?;
        let chief = self.chief_agent_id().to_owned();
        Some(AgentNode {
            agent_id,
            root: chief.clone(),
            parent: AgentParent::Chief { agent_id: chief },
            delegation_id: self.id.clone(),
            source_task_id: self.source_task_id().to_owned(),
            run_id: self.run_id.clone(),
            claim_id: self.claim_id.clone().unwrap_or_default(),
            created_at: 0,
        })
    }
}

const PREVIEW_VERSION: u8 = 1;
const JOURNAL_VERSION: u8 = 1;

/// The journal was an unversioned array before `JOURNAL_VERSION`. Reads accept
/// both shapes; writes always emit the versioned document.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JournalRef<'a> {
    version: u8,
    records: &'a [Record],
}

fn journal_records(value: Value) -> io::Result<Vec<Value>> {
    match value {
        Value::Array(records) => Ok(records),
        Value::Object(mut object) => {
            let version = object.remove("version").and_then(|value| value.as_u64());
            if version != Some(u64::from(JOURNAL_VERSION)) {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported delegation journal version"));
            }
            let Some(Value::Array(records)) = object.remove("records") else {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "delegation journal has no records"));
            };
            if !object.is_empty() {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "delegation journal has unknown fields"));
            }
            Ok(records)
        }
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, "delegation journal is not a record list")),
    }
}

fn decode_journal_values(bytes: &[u8]) -> io::Result<Vec<Value>> {
    let value: Value = serde_json::from_slice(bytes).map_err(io::Error::other)?;
    journal_records(value)
}

fn decode_journal(bytes: &[u8]) -> io::Result<Vec<Record>> {
    serde_json::from_value(Value::Array(decode_journal_values(bytes)?)).map_err(io::Error::other)
}

fn encode_journal(records: &[Record]) -> io::Result<Vec<u8>> {
    serde_json::to_vec_pretty(&JournalRef { version: JOURNAL_VERSION, records }).map_err(io::Error::other)
}

/// Durable "dispatch -> confirm" draft. The request is stored, the resolved
/// environment is not: commit re-resolves it and compares the digest, the same
/// way Map previews do.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewFile {
    version: u8,
    previews: BTreeMap<String, PreviewReceipt>,
}

// Accept the obsolete deadline in older v1 files without writing it back.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PreviewReceipt {
    claim_id: String,
    agent_no: String,
    request: DispatchRequest,
    digest: String,
    epoch: String,
}

enum PreviewState { Ready(PreviewReceipt), Expired, Missing }

pub(crate) struct Delegations {
    file: PathBuf,
    previews_file: PathBuf,
    epoch: String,
    preview_stamps: Mutex<HashMap<String, crate::sessions::AgentStamp>>,
    commits: tokio::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    files: FileStore,
}
impl Delegations {
    pub fn new(directory: &std::path::Path) -> Self {
        Self {
            previews_file: directory.join("session-history.delegations.previews.json"),
            epoch: agents::new_launch_id(),
            file: directory.join("session-history.delegations.json"),
            files: FileStore,
            preview_stamps: Mutex::new(HashMap::new()),
            commits: Default::default(),
        }
    }
    fn read_previews(&self) -> io::Result<PreviewFile> {
        self.files.with(std::slice::from_ref(&self.previews_file), |access| {
            match access.read(&self.previews_file) {
                Ok(bytes) => {
                    let file: PreviewFile = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                    if file.version != PREVIEW_VERSION {
                        return Err(io::Error::new(io::ErrorKind::InvalidData, "unsupported delegation preview version"));
                    }
                    Ok(file)
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound =>
                    Ok(PreviewFile { version: PREVIEW_VERSION, previews: BTreeMap::new() }),
                Err(error) => Err(error),
            }
        })?
    }
    fn save_previews(&self, file: &PreviewFile) -> io::Result<()> {
        let bytes = serde_json::to_vec_pretty(file).map_err(io::Error::other)?;
        self.files.with(std::slice::from_ref(&self.previews_file), |access| {
            if let Some(parent) = self.previews_file.parent() { access.create_dir_all(parent)?; }
            access.replace(&self.previews_file, &bytes)
        })?
    }
    fn stage(&self, id: &str, receipt: PreviewReceipt, stamp: crate::sessions::AgentStamp) -> io::Result<()> {
        let mut stamps = self.preview_stamps.lock().unwrap_or_else(|error| error.into_inner());
        let mut file = self.read_previews()?;
        file.previews.retain(|_, receipt| receipt.epoch == self.epoch);
        file.previews.insert(id.to_owned(), receipt);
        self.save_previews(&file)?;
        stamps.insert(id.to_owned(), stamp);
        Ok(())
    }
    fn preview_state(&self, id: &str) -> io::Result<PreviewState> {
        Ok(match self.read_previews()?.previews.remove(id) {
            Some(receipt) if receipt.epoch == self.epoch => PreviewState::Ready(receipt),
            Some(_) => PreviewState::Expired,
            None => PreviewState::Missing,
        })
    }
    fn remove_preview(&self, id: &str) -> io::Result<()> {
        let mut stamps = self.preview_stamps.lock().unwrap_or_else(|error| error.into_inner());
        let mut file = self.read_previews()?;
        if file.previews.remove(id).is_some() { self.save_previews(&file)?; }
        stamps.remove(id);
        Ok(())
    }
    fn stamp_is(&self, id: &str, stamp: &crate::sessions::AgentStamp) -> bool {
        self.preview_stamps.lock().unwrap_or_else(|error| error.into_inner()).get(id) == Some(stamp)
    }
    fn access<T>(
        &self,
        write: bool,
        action: impl FnOnce(&mut Vec<Record>) -> io::Result<T>,
    ) -> io::Result<T> {
        self.files
            .with(std::slice::from_ref(&self.file), |access| {
                let mut records = match access.read(&self.file) {
                    Ok(bytes) => decode_journal(&bytes)?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
                    Err(error) => return Err(error),
                };
                let result = action(&mut records)?;
                if write {
                    if let Some(parent) = self.file.parent() {
                        access.create_dir_all(parent)?;
                    }
                    access.replace(
                        &self.file,
                        &encode_journal(&records)?,
                    )?;
                }
                Ok(result)
            })?
    }
    fn insert(&self, record: Record) -> io::Result<()> {
        self.access(true, |records| {
            records.push(record);
            Ok(())
        })
    }
    pub(crate) fn sender(&self, agent_id: &str) -> io::Result<Option<Record>> {
        self.access(false, |records| {
            let mut matches = records.iter().enumerate().filter(|(_, record)| record.agent_id.as_deref() == Some(agent_id));
            let index = matches.next().map(|(index, _)| index);
            if matches.next().is_some() {
                return Err(io::Error::other("native Agent has ambiguous delegation provenance"));
            }
            Ok(index.map(|index| records.swap_remove(index)))
        })
    }
    /// Best-effort provenance for restore. Unrelated malformed records are
    /// skipped; only a malformed record for this Agent is an error, so one bad
    /// entry cannot make every Agent in the file unrestorable.
    pub(crate) fn provenance(&self, agent_id: &str) -> io::Result<Option<Record>> {
        let bytes = self.files.with(std::slice::from_ref(&self.file), |access| {
            match access.read(&self.file) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            }
        })??;
        let Some(bytes) = bytes else { return Ok(None); };
        let values = decode_journal_values(&bytes)?;
        let mut found: Option<Record> = None;
        for value in values {
            if value.get("agentId").and_then(serde_json::Value::as_str) != Some(agent_id) { continue; }
            let record: Record = serde_json::from_value(value).map_err(io::Error::other)?;
            if found.replace(record).is_some() {
                return Err(io::Error::other("native Agent has ambiguous delegation provenance"));
            }
        }
        Ok(found)
    }
    pub fn bind(&self, id: &str, agent_id: &str) -> io::Result<Option<AgentNode>> {
        self.access(true, |records| {
            if records
                .iter()
                .any(|r| r.id != id && r.agent_id.as_deref() == Some(agent_id))
            {
                return Err(io::Error::other(
                    "native Agent already belongs to another delegation",
                ));
            }
            let record = records
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            if record
                .agent_id
                .as_deref()
                .is_some_and(|old| old != agent_id)
            {
                return Err(io::Error::other("delegation identity changed"));
            }
            record.agent_id = Some(agent_id.into());
            record.launch.agent_id.clone_from(&record.agent_id);
            Ok(record.topology())
        })
    }

    /// Every bound delegation as a topology node; used to backfill a missing
    /// projection from the independent journal.
    pub(crate) fn nodes(&self) -> io::Result<Vec<AgentNode>> {
        self.access(false, |records| Ok(records.iter().filter_map(Record::topology).collect()))
    }

    
    fn finish(&self, mut launch: AgentLaunch) -> io::Result<()> {
        self.access(true, |records| {
            let record = records
                .iter_mut()
                .find(|r| r.id == launch.launch_id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            launch.agent_id.clone_from(&record.agent_id);
            record.launch = launch;
            Ok(())
        })
    }
}

pub(crate) struct Launch {
    pub store: Arc<Delegations>,
    pub id: String,
    pub prompt: String,
}
pub(crate) enum Error {
    Conflict(&'static str, String), Storage(io::Error), Chief(crate::chief::Error), Agent(agents::Error),
    Task(crate::tasks::TaskError), Directory(crate::scheduler::DirectoryError),
    Preflight(crate::runs::preflight::PreflightFailure), Stale(Box<Error>), NotFound,
}
pub(crate) enum Outcome { Launched(AgentLaunch) }
fn rejected(code: &'static str, message: impl Into<String>) -> Error { Error::Conflict(code, message.into()) }

struct Target {
    bot: crate::scheduler::bots::Bot,
    task_id: String,
    map_file: Option<String>,
    cwd: String,
    materials: Vec<Material>,
}

async fn validate_request(state: &AppState, request: &mut DispatchRequest) -> Result<Target, Error> {
    if request.input.trim().is_empty() {
        return Err(rejected(
            "delegation-input-required",
            "必须明确本次业务输入。",
        ));
    }
    let mut output_ids = std::collections::BTreeSet::new();
    for rule in &request.output_rule {
        if rule.id.trim().is_empty() || !output_ids.insert(rule.id.as_str()) {
            return Err(rejected("invalid-output-id", "输出 ID 必须非空且不得重复。"));
        }
    }
    let bot = crate::scheduler::bots::resolve_bot(&state.bot_directory, &request.bot_id).map_err(Error::Directory)?;
    if !bot.visible {
        return Err(rejected("delegation-bot-hidden", "该 Bot 未向 chief 开放。"));
    }
    if let Some(map) = bot.map_file.as_deref().filter(|file| !file.trim().is_empty()) {
        let missing_manager = request.manager_task_id.as_deref().is_none_or(|id| id.trim().is_empty());
        let missing_dock = request.dock_id.trim().is_empty();
        if missing_manager || missing_dock {
            let (manager, dock) = crate::scheduler::maps::launch_defaults(state, map).await
                .map_err(|error| Error::Preflight(crate::runs::preflight::PreflightFailure::source(map, error)))?;
            if missing_manager { request.manager_task_id = manager; }
            if missing_dock { request.dock_id = dock.unwrap_or_default(); }
        }
    }
    let cwd = agents::agent_dock(state, &request.dock_id).await.map_err(Error::Agent)?;
    let (task_id, map_file) = match (bot.task_id.as_deref(), bot.map_file.as_deref()) {
        (Some(id), None) if !id.trim().is_empty() => {
            if request.manager_task_id.is_some() {
                return Err(rejected("delegation-manager-unexpected", "Task 型 Bot 不接受 manager Task。"));
            }
            (id, None)
        }
        (None, Some(file)) if !file.trim().is_empty() => {
            let manager = request.manager_task_id.as_deref().filter(|id| !id.trim().is_empty())
                .ok_or_else(|| rejected("delegation-manager-required", "Map 型 Bot 必须明确指定 manager Task。"))?;
            (manager, Some(file))
        }
        _ => return Err(Error::Directory(crate::scheduler::DirectoryError {
            code: "bot-target-required",
            message: "Bot 必须具有明确的 Task 或 Map 目标。".into(),
        })),
    };
    let task_id = task_id.to_owned();
    let map_file = map_file.map(str::to_owned);
    let mut materials = Vec::with_capacity(request.materials.len());
    for material in &request.materials {
        if material.id.trim().is_empty() || materials.iter().any(|m: &Material| m.id == material.id)
        {
            return Err(rejected(
                "delegation-material-invalid",
                "材料 ID 必须非空且唯一。",
            ));
        }
        let root = agents::agent_dock(state, &material.dock_id).await.map_err(Error::Agent)?;
        let path = crate::docks::browse::checked_file(&root, &material.path)
            .map_err(|error| Error::Agent(agents::Error::Browse(error)))?;
        if map_file.is_none() {
            crate::runs::preflight::check_input_file(&path)
                .map_err(|error| rejected("delegation-material-invalid", error))?;
        }
        materials.push(Material {
            id: material.id.clone(),
            dock_id: material.dock_id.clone(),
            path,
        });
    }
    Ok(Target { bot, task_id, map_file, cwd, materials })
}

async fn task_preset(state: &AppState, task_id: &str) -> Result<(Task, ResolvedPreset), Error> {
    let task = state.tasks.get(task_id).await.map_err(Error::Task)?;
    task.harness.require_herdr().map_err(Error::Task)?;
    if task.task_type != TaskType::Normal {
        return Err(rejected("delegation-task-role", "Task 型 Bot 必须使用普通 Task。"));
    }
    state.tasks.validate_suite(&task).map_err(Error::Task)?;
    let mut preset = state.tasks.catalog().and_then(|catalog| catalog.resolve_for_scope(&task,
        ExtensionScope::from(ExecutionRole::Standalone).with_chief_report())).map_err(Error::Task)?;
    crate::agent_host::native_status::select_host(&state.agent_host, &mut preset.env);
    preset.env.check_entrypoints().map_err(|error| rejected("extension-entrypoint-invalid", error))?;
    Ok((task, preset))
}

async fn resolve(state: &AppState, mut request: DispatchRequest, id: &str, agent_no: &str) -> Result<Prepared, Error> {
    let target = validate_request(state, &mut request).await?;
    prepare(state, request, target, id, agent_no).await
}

async fn prepare(state: &AppState, request: DispatchRequest, target: Target, id: &str, agent_no: &str) -> Result<Prepared, Error> {
    let Target { bot, task_id, map_file, cwd, materials } = target;
    let bot = serde_json::to_value(&bot).expect("Bot serialization");
    let mut business_inputs = BusinessInputs {
        user_input: request.input.clone(),
        parameters: serde_json::Map::new(),
        materials: Vec::new(),
        output_rule: request.output_rule.clone(),
    };
    if map_file.is_some() {
        return Err(rejected("delegation-native-required", "Map 型委派只支持 pi-durable native 启动。"));
    }
    let (task, preset) = task_preset(state, &task_id).await?;
    business_inputs.materials.clone_from(&request.materials);
    let name = agents::render_agent_name(&task.name, &request.dock_id, agent_no, None);
    if name.contains(['\n', '\r']) {
        return Err(rejected("agent-name-required", "Agent 发起名称必须是单行文本。"));
    }
    let fixed = &task.trigger.prompt;
    let prompt = state.prompts.chief_delegated_task(fixed, &crate::prompts::ChiefDelegationContext {
        id,
        bot_id: &request.bot_id,
        chief_agent_id: &request.agent_id,
        dock_id: &request.dock_id,
        cwd: &cwd,
        materials: &materials,
        output_rule: &request.output_rule,
    }, &request.input).map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?;
    Ok(Prepared {
        facts: Facts {
            request,
            bot,
            task: task.into_launch(),
            cwd,
            name,
            materials,
            prompt,
            map: None,
            business_inputs: Some(business_inputs),
        },
        preset,
    })
}

fn digest(prepared: &Prepared) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    let mut sha = Sha256::new();
    sha.update(serde_json::to_vec(&prepared.facts).map_err(|error| Error::Storage(io::Error::other(error)))?);
    sha.update(serde_json::to_vec(&agents::agent_launch_args(&prepared.preset.env, Some(&prepared.preset.trigger)))
        .map_err(|error| Error::Storage(io::Error::other(error)))?);
    Ok(format!("{:x}", sha.finalize()))
}

pub(crate) async fn preview(state: &AppState, input: DispatchRequest) -> Result<Value, Error> {
    let claim = crate::chief::qualify(state, &input.agent_id).await.map_err(Error::Chief)?;
    let id = agents::new_launch_id();
    let agent_no = agents::new_agent_no();
    let prepared = match resolve(&state, input, &id, &agent_no).await {
        Ok(prepared) => prepared,
        Err(error) => return Err(error),
    };
    let agent_id = &prepared.facts.request.agent_id;
    let _membership = state.authorize_agent(agent_id).await.map_err(|error| Error::Chief(crate::chief::Error::Authentication(error)))?;
    if state.chief.qualify(agent_id).map_err(Error::Chief)?.claim_id != claim.claim_id {
        return Err(Error::Chief(crate::chief::Error::NotCurrent));
    }
    let receipt = PreviewReceipt {
        claim_id: claim.claim_id,
        agent_no,
        digest: digest(&prepared)?,
        request: prepared.facts.request.clone(),
        epoch: state.delegations.epoch.clone(),
    };
    state.delegations.stage(&id, receipt, state.caller().stamp).map_err(Error::Storage)?;
    Ok(json!({"previewId":id,"expiresAt":null,"facts":prepared.facts}))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CommitRequest {
    agent_id: String,
    preview_id: String,
}
pub(crate) async fn commit(state: AppState, input: CommitRequest) -> Result<Outcome, Error> {
    tokio::spawn(commit_owned(state, input)).await.map_err(|error| Error::Storage(io::Error::other(error)))?
}

async fn commit_owned(state: AppState, input: CommitRequest) -> Result<Outcome, Error> {
    crate::chief::qualify(&state, &input.agent_id).await.map_err(Error::Chief)?;
    let lock = state.delegations.commits.lock().await.entry(input.preview_id.clone()).or_default().clone();
    let _operation = lock.lock().await;
    let claim_id = crate::chief::qualify(&state, &input.agent_id).await.map_err(Error::Chief)?.claim_id;
    match get(&state, &input.preview_id) {
        Ok(record) => {
            if record.claim_id.as_deref() != Some(claim_id.as_str()) || !matches!(&record.facts, Provenance::Ordinary(facts) if facts.request.agent_id == input.agent_id) {
                return Err(rejected("chief-not-current", "获准发起不属于当前 chief claim。"));
            }
            return match record.run_id {
                Some(_) => Err(rejected("delegation-launch-unknown", "尚未确认该预览的 Run 接纳；不会重新发起。")),
                None => Ok(Outcome::Launched(record.launch)),
            };
        }
        Err(Error::NotFound) => (),
        Err(error) => return Err(error),
    }
    let receipt = match state.delegations.preview_state(&input.preview_id).map_err(Error::Storage)? {
        PreviewState::Ready(receipt) => receipt,
        PreviewState::Expired => return Err(rejected("delegation-preview-expired", "服务已重启，请重新预览后再委派。")),
        PreviewState::Missing => return Err(rejected("delegation-preview-missing", "预览不存在或已失效；请重新核实并确认。")),
    };
    if receipt.claim_id != claim_id || receipt.request.agent_id != input.agent_id {
        return Err(rejected("chief-not-current", "预览不属于当前 chief claim。"));
    }
    if !state.delegations.stamp_is(&input.preview_id, &state.caller().stamp) {
        return Err(rejected("chief-not-current", "预览不属于当前接入、原生会话和 chief claim。"));
    }
    state.delegations.remove_preview(&input.preview_id).map_err(Error::Storage)?;
    let mut fresh = match resolve(&state, receipt.request, &input.preview_id, &receipt.agent_no).await {
        Ok(fresh) => fresh,
        Err(error) => {
            return Err(Error::Stale(Box::new(error)));
        }
    };
    if digest(&fresh)? != receipt.digest {
        return Err(rejected(
            "delegation-preview-stale",
            "目标、Task、dock、材料地址或完整输入已变化；本次未发起，请重新预览并确认。",
        ));
    }
    let started_at = std::time::Instant::now();
    fresh.preset.env.suite_args = state.tasks.prepare_environment(&fresh.facts.task, fresh.facts.cwd.as_ref()).map_err(Error::Task)?;
    let view = AgentLaunch::starting(
        input.preview_id.clone(),
        fresh.facts.name.clone(),
        fresh.facts.cwd.clone(),
        fresh.facts.task.id.clone(),
    ).observed(started_at, true);
    {
        let _membership = state.authorize_agent(&input.agent_id).await.map_err(|error| Error::Chief(crate::chief::Error::Authentication(error)))?;
        state.chief.authorize(&input.agent_id, |claim| {
            if claim.claim_id != claim_id { return Err(crate::chief::Error::NotCurrent); }
            Ok(state.delegations.insert(Record {
                id: input.preview_id.clone(), claim_id: Some(claim_id.clone()), facts: Provenance::Ordinary(fresh.facts.clone()), launch: view.clone(), agent_id: None,
                run_id: None,
            }))
        }).map_err(Error::Chief)?.map_err(Error::Storage)?;
    }
    Ok(Outcome::Launched(start_task_job(state, fresh, view).await))
}

async fn start_task_job(state: AppState, prepared: Prepared, view: AgentLaunch) -> AgentLaunch {
    let job = state.agent_launches.insert(view.clone()).await;
    let store = Arc::clone(&state.delegations);
    let id = view.launch_id.clone();
    tokio::spawn(async move {
        let launch = Launch {
            store: Arc::clone(&store),
            id,
            prompt: prepared.facts.prompt,
        };
        let _ = agents::run_launch(
            Arc::clone(&state.agent_host),
            Arc::clone(&state.launches),
            state.prompts.clone(),
            &job,
            &prepared.facts.task,
            prepared.preset,
            &prepared.facts.cwd,
            agents::AgentLaunchSelection {
                send_initial_message: true,
                dock_id: prepared.facts.request.dock_id,
                quick_title: None,
                input: None,
                skill_args: None,
                file_inputs: Vec::new(),
                retro_input: None,
                retro: None,
            },
            &state.chief,
            Arc::clone(&state.topology),
            Some(launch),
        )
        .await;
        let final_view = {
            let mut view = job.lock().await;
            view.finish_observation(&prepared.facts.task, true);
            view.clone()
        };
        if let Err(error) = store.finish(final_view) {
            let mut view = job.lock().await;
            let previous = view.failure.clone();
            view.stage = agents::Stage::Failed;
            view.failure = Some(agents::Failure {
                stage: agents::FailureStage::Submit,
                code: "delegation-storage-failed".into(),
                message: format!(
                    "启动现场保留，但最终委派状态未保存：{error}；先前失败：{previous:?}。不要重试业务启动。"
                ),
            });
        }
    });
    view
}

#[cfg(windows)]
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct NativeArguments {
    bot_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    dock_id: Option<String>,
    input: String,
    materials: Vec<Material>,
    #[serde(default, rename = "output_rule", deserialize_with = "object_array")]
    output_rule: Vec<OutputRule>,
    #[serde(default, deserialize_with = "present_manager")]
    manager_task_id: Option<String>,
    #[serde(default, deserialize_with = "crate::scheduler::maps::named_map")]
    parameters: BTreeMap<String, String>,
}

#[cfg(windows)]
fn present_manager<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

#[cfg(windows)]
impl NativeArguments {
    fn request(self, agent_id: &str) -> DispatchRequest {
        let Self { bot_id, dock_id, input, materials, output_rule, manager_task_id, parameters: _ } = self;
        DispatchRequest { agent_id: agent_id.to_owned(), bot_id, dock_id: dock_id.unwrap_or_default(), input, materials, output_rule, manager_task_id }
    }
}

#[cfg(windows)]
fn escaped(text: &str) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() { write!(result, "\\u{:04x}", c as u32).expect("string formatting"); }
        else { result.push(c); }
    }
    result
}

#[cfg(windows)]
pub(crate) async fn prepare_native(state: &AppState, agent_id: &str, mut args: NativeArguments) -> Result<Value, Error> {
    let parameters = std::mem::take(&mut args.parameters);
    let mut request = args.request(agent_id);
    // Keep provenance before validate_request fills omitted Map launch options.
    let source = |id: &str| if id.trim().is_empty() { "default" } else { "chief" };
    let dock_source = source(&request.dock_id);
    let manager_source = source(request.manager_task_id.as_deref().unwrap_or_default());
    let target = validate_request(state, &mut request).await?;
    if target.map_file.is_none() && !parameters.is_empty() {
        return Err(rejected("delegation-parameters-unexpected", "Task 型委派不接受 parameters。"));
    }
    let title = "确认 Bot 委派启动";
    let bot = escaped(&target.bot.name);
    let location = escaped(&format!("{} ({})", request.dock_id, target.cwd));
    if let Some(file) = target.map_file {
        use crate::runs::launch::{self, Binding, Checked};
        let files = target.materials.into_iter()
            .map(|m| Binding { id: m.id, path: m.path, dock_id: Some(m.dock_id) }).collect();
        let options = crate::runs::preflight::RunPreflightRequest {
            manager_task_id: target.task_id, dock: request.dock_id, user_input: request.input.clone(),
            file_inputs: Vec::new(), parameters,
        };
        let checked = launch::inspect(state, &file, None, &options, Some(files), &request.output_rule).await.map_err(Error::Preflight)?;
        let Checked { config, input, .. } = checked;
        let business = BusinessInputs {
            user_input: request.input, parameters: input.parameters.iter().map(|(id, value)| (id.clone(), value.clone())).collect(),
            materials: request.materials, output_rule: request.output_rule,
        };
        let preview = serde_json::to_string_pretty(&business).expect("business input serialization");
        let (provider, model_id) = config.model.split_once('/').ok_or_else(|| rejected("invalid-model", "管理者模型必须为 provider/model。"))?;
        let message = format!("Bot：{bot}\n类型：Map型·发起流程\nMap：{}\n管理者 Task：{} ({})\n管理者执行位置：{location}\n\n业务输入：\n{preview}",
            escaped(&checked.run.map.title), escaped(&checked.task.name), escaped(&checked.task.id));
        let mut plan = json!({"kind":"map","title":title,"message":message,"map":file,
            "delegation":{
                "kind":"map","botId":target.bot.id,"botName":target.bot.name,"mapFile":file,"mapName":checked.run.map.title,
                "managerTaskId":checked.task.id,"managerTaskName":checked.task.name,"managerSource":manager_source,
                "dockId":options.dock,"dockSource":dock_source,"cwd":config.cwd,
                "userInput":business.user_input,"materials":business.materials,"outputRule":business.output_rule
            },
            "definition":crate::pi_durable::native::map_definition(checked.run.map, &checked.run.dock_bindings),"request":input.input,
            "dockId":options.dock,"managerTaskId":options.manager_task_id,
            "cwd":config.cwd,"model":{"provider":provider,"modelId":model_id},"instructions":config.prompt,"thinkingLevel":config.thinking});
        if !input.parameters.is_empty() { plan["parameters"] = json!(input.parameters); }
        if !input.files.is_empty() { plan["files"] = json!(input.files); }
        Ok(plan)
    } else {
        let (task, _) = task_preset(state, &target.task_id).await?;
        let business = BusinessInputs {
            user_input: request.input, parameters: serde_json::Map::new(),
            materials: request.materials, output_rule: request.output_rule,
        };
        let preview = serde_json::to_string_pretty(&business).expect("business input serialization");
        let message = format!("Bot：{bot}\n类型：Task型·发起对话\n执行位置：{location}\n\n业务输入：\n{preview}");
        Ok(json!({"kind":"task","title":title,"message":message,"delegation":{
            "kind":"task","botId":target.bot.id,"botName":target.bot.name,"taskId":task.id,"taskName":task.name,
            "dockId":request.dock_id,"dockSource":dock_source,"cwd":target.cwd,
            "userInput":business.user_input,"materials":business.materials,"files":target.materials,"outputRule":business.output_rule
        }}))
    }
}

#[cfg(windows)]
pub(crate) async fn launch_native_task(
    state: AppState, agent_id: &str, authority: &str, id: String, invocation_digest: String, args: NativeArguments,
) -> Result<AgentLaunch, Error> {
    if !args.parameters.is_empty() {
        return Err(rejected("delegation-parameters-unexpected", "Task 型委派不接受 parameters。"));
    }
    let lock = state.delegations.commits.lock().await.entry(id.clone()).or_default().clone();
    let _operation = lock.lock().await;
    let authorize = || {
        if !state.pi_durable.is_chief(agent_id) || state.chief.qualify(agent_id).map_err(Error::Chief)?.claim_id != authority {
            return Err(Error::Chief(crate::chief::Error::NotCurrent));
        }
        Ok(())
    };
    let existing = {
        let _membership = state.chief.membership.lock().await;
        authorize()?;
        match get(&state, &id) {
            Ok(record) => Some(record),
            Err(Error::NotFound) => None,
            Err(error) => return Err(error),
        }
    };
    if let Some(record) = existing {
        if !matches!(&record.facts,
            Provenance::NativeTask(facts) if facts.chief_agent_id == agent_id && facts.invocation_digest == invocation_digest) {
            return Err(rejected("delegation-identity-conflict", "此启动 ID 已属于另一项委派。"));
        }
        if let Some(job) = state.agent_launches.get(&id).await { return Ok(job); }
        if matches!(record.launch.stage, agents::Stage::Starting) {
            return Err(rejected("delegation-launch-unknown", "无法确认原启动结果；不会重复发起。"));
        }
        return Ok(record.launch);
    }
    let mut request = args.request(agent_id);
    let target = validate_request(&state, &mut request).await?;
    if target.map_file.is_some() {
        return Err(rejected("delegation-task-target-required", "已批准的是 Task 委派；不能以此调用启动 Map。"));
    }
    let started_at = std::time::Instant::now();
    let mut prepared = prepare(&state, request, target, &id, &agents::new_agent_no()).await?;
    prepared.preset.env.suite_args = state.tasks.prepare_environment(&prepared.facts.task, prepared.facts.cwd.as_ref()).map_err(Error::Task)?;
    let view = AgentLaunch::starting(id.clone(), prepared.facts.name.clone(), prepared.facts.cwd.clone(), prepared.facts.task.id.clone())
        .observed(started_at, true);
    {
        let _membership = state.chief.membership.lock().await;
        authorize()?;
        state.delegations.insert(Record { id, claim_id: Some(authority.to_owned()), launch: view.clone(), agent_id: None, run_id: None,
            facts: Provenance::NativeTask(NativeTaskProvenance { chief_agent_id: agent_id.to_owned(),
                task_id: prepared.facts.task.id.clone(), invocation_digest, output_rule: prepared.facts.request.output_rule.clone() }),
        }).map_err(Error::Storage)?;
    }
    Ok(start_task_job(state, prepared, view).await)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SenderQuery { agent_id: String }
pub(crate) fn list(state: &AppState, query: SenderQuery) -> Result<Value, Error> {
    let records = state.delegations.access(false, |records| {
        Ok(records.iter().filter(|r| r.agent_id.as_deref() == Some(&query.agent_id)).cloned().collect::<Vec<_>>())
    }).map_err(Error::Storage)?;
    Ok(json!({"delegations":records}))
}
pub(crate) fn get(state: &AppState, id: &str) -> Result<Record, Error> {
    state.delegations.access(false, |records| Ok(records.iter().find(|r| r.id == id).cloned()))
        .map_err(Error::Storage)?.ok_or(Error::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delegation_preview_ignores_legacy_deadline_but_not_a_service_restart() {
        let directory = std::env::temp_dir().join(format!("delegation-{}", agents::new_launch_id()));
        std::fs::create_dir(&directory).unwrap();
        let store = Delegations::new(&directory);
        let legacy = json!({"version":1,"previews":{"draft":{
            "claimId":"claim", "agentNo":"00abcd", "digest":"original", "deadline":0, "epoch":store.epoch,
            "request":{"agentId":"chief", "botId":"worker", "input":"review"}
        }}});
        std::fs::write(&store.previews_file, legacy.to_string()).unwrap();
        let pending = store.preview_state("draft");
        let restarted = Delegations::new(&directory).preview_state("draft");
        std::fs::remove_dir_all(directory).unwrap();
        let PreviewState::Ready(receipt) = pending.unwrap() else { panic!("draft lost before approval") };
        assert_eq!(receipt.request.input, "review");
        assert!(serde_json::to_value(receipt).unwrap().get("deadline").is_none());
        assert!(matches!(restarted.unwrap(), PreviewState::Expired));
    }

    #[test]
    fn historical_delegation_keeps_recorded_names_without_reinterpreting_the_task() {
        let mut journal = json!([{
            "id": "delegation-1",
            "agentId": "worker-agent",
            "facts": {
                "request": {"agentId": "chief-agent", "botId": "worker", "dockId": "work", "input": "review"},
                "bot": {"id": "worker"},
                "task": {
                    "id": "review", "name": "审查", "taskType": "normal", "harness": "omp",
                    "model": "default", "thinking": "default", "skill": null, "prompt": ""
                },
                "cwd": "C:/work", "name": "old 00abcd", "materials": [], "prompt": "review"
            },
            "launch": AgentLaunch::starting("delegation-1".into(), "old 00abcd".into(), "C:/work".into(), "review".into())
        }]);
        let records = decode_journal(&serde_json::to_vec(&journal).unwrap()).unwrap();
        assert_eq!(records[0].source_task_id(), "review");
        assert_eq!(records[0].launch.name, "old 00abcd");
        let saved: Value = serde_json::from_slice(&encode_journal(&records).unwrap()).unwrap();
        let facts = &saved["records"][0]["facts"];
        assert_eq!(facts["name"], "old 00abcd");
        journal[0]["facts"]["task"]["chatName"] = json!("old {chat.no}");
        assert!(decode_journal(&serde_json::to_vec(&journal).unwrap()).is_err());
    }
}
