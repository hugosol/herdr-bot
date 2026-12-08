//! Chief Bot delegation: preview facts, launch real Chats/Runs, and persist
//! provenance before sending business input. No synthetic workflow identities.
use crate::{
    AppState,
    chats::{self, ChatCreationView},
    chief_topology::{ChatNode, ChatParent},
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
    zone_id: String,
    path: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DispatchRequest {
    chat_id: String,
    bot_id: String,
    #[serde(default)]
    zone_id: String,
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
    run: Option<MapPreview>,
}
struct MapPreview {
    file: String,
    options: crate::runs::preflight::RunPreflightRequest,
    checked: crate::runs::launch::Checked,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Record {
    pub(crate) id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    claim_id: Option<String>,
    facts: Provenance,
    creation: ChatCreationView,
    #[serde(skip_serializing_if = "Option::is_none")]
    chat_id: Option<String>,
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
    chief_chat_id: String,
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

    pub(crate) fn chief_chat_id(&self) -> &str {
        match &self.facts {
            Provenance::Ordinary(facts) => &facts.request.chat_id,
            Provenance::NativeTask(facts) => &facts.chief_chat_id,
        }
    }

    pub(crate) fn topology(&self) -> Option<ChatNode> {
        let chat_id = self.chat_id.clone()?;
        let chief = self.chief_chat_id().to_owned();
        Some(ChatNode {
            chat_id,
            root: chief.clone(),
            parent: ChatParent::Chief { chat_id: chief },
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

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PreviewReceipt {
    claim_id: String,
    chat_no: String,
    request: DispatchRequest,
    digest: String,
    deadline: u64,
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
    pub fn new(file: PathBuf) -> Self {
        Self {
            previews_file: file.with_extension("previews.json"),
            epoch: chats::new_creation_id(),
            file,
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
    fn retain_live_previews(&self, file: &mut PreviewFile) -> bool {
        let now = crate::runs::launch::now();
        let before = file.previews.len();
        file.previews.retain(|_, receipt| receipt.epoch == self.epoch && receipt.deadline > now);
        if file.previews.len() == before { return false; }
        let live: std::collections::HashSet<String> = file.previews.keys().cloned().collect();
        self.preview_stamps.lock().unwrap_or_else(|error| error.into_inner()).retain(|id, _| live.contains(id));
        true
    }
    fn stage(&self, id: &str, receipt: PreviewReceipt, stamp: crate::sessions::AgentStamp) -> io::Result<()> {
        let mut file = self.read_previews()?;
        self.retain_live_previews(&mut file);
        file.previews.insert(id.to_owned(), receipt);
        self.save_previews(&file)?;
        self.preview_stamps.lock().unwrap_or_else(|error| error.into_inner()).insert(id.to_owned(), stamp);
        Ok(())
    }
    fn preview_state(&self, id: &str) -> io::Result<PreviewState> {
        let mut file = self.read_previews()?;
        let now = crate::runs::launch::now();
        let expired = file.previews.get(id).is_some_and(|receipt| receipt.epoch != self.epoch || receipt.deadline <= now);
        let found = file.previews.get(id).filter(|receipt| receipt.epoch == self.epoch && receipt.deadline > now).cloned();
        if self.retain_live_previews(&mut file) { self.save_previews(&file)?; }
        Ok(match found {
            Some(receipt) => PreviewState::Ready(receipt),
            None if expired => PreviewState::Expired,
            None => PreviewState::Missing,
        })
    }
    fn remove_preview(&self, id: &str) -> io::Result<()> {
        self.preview_stamps.lock().unwrap_or_else(|error| error.into_inner()).remove(id);
        let mut file = self.read_previews()?;
        if file.previews.remove(id).is_some() { self.save_previews(&file)?; }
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
    pub(crate) fn sender(&self, chat_id: &str) -> io::Result<Option<Record>> {
        self.access(false, |records| {
            let mut matches = records.iter().enumerate().filter(|(_, record)| record.chat_id.as_deref() == Some(chat_id));
            let index = matches.next().map(|(index, _)| index);
            if matches.next().is_some() {
                return Err(io::Error::other("native Chat has ambiguous delegation provenance"));
            }
            Ok(index.map(|index| records.swap_remove(index)))
        })
    }
    /// Best-effort provenance for restore. Unrelated malformed records are
    /// skipped; only a malformed record for this Chat is an error, so one bad
    /// entry cannot make every Chat in the file unrestorable.
    pub(crate) fn provenance(&self, chat_id: &str) -> io::Result<Option<Record>> {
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
            if value.get("chatId").and_then(serde_json::Value::as_str) != Some(chat_id) { continue; }
            let record: Record = serde_json::from_value(value).map_err(io::Error::other)?;
            if found.replace(record).is_some() {
                return Err(io::Error::other("native Chat has ambiguous delegation provenance"));
            }
        }
        Ok(found)
    }
    pub fn bind(&self, id: &str, chat_id: &str) -> io::Result<Option<ChatNode>> {
        self.access(true, |records| {
            if records
                .iter()
                .any(|r| r.id != id && r.chat_id.as_deref() == Some(chat_id))
            {
                return Err(io::Error::other(
                    "native Chat already belongs to another delegation",
                ));
            }
            let record = records
                .iter_mut()
                .find(|r| r.id == id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            if record
                .chat_id
                .as_deref()
                .is_some_and(|old| old != chat_id)
            {
                return Err(io::Error::other("delegation identity changed"));
            }
            record.chat_id = Some(chat_id.into());
            record.creation.chat_id.clone_from(&record.chat_id);
            Ok(record.topology())
        })
    }

    /// Every bound delegation as a topology node; used to backfill a missing
    /// projection from the independent journal.
    pub(crate) fn nodes(&self) -> io::Result<Vec<ChatNode>> {
        self.access(false, |records| Ok(records.iter().filter_map(Record::topology).collect()))
    }

    pub(crate) fn node(&self, id: &str) -> io::Result<Option<ChatNode>> {
        self.access(false, |records| Ok(records.iter().find(|r| r.id == id).and_then(Record::topology)))
    }
    fn finish(&self, mut creation: ChatCreationView) -> io::Result<()> {
        self.access(true, |records| {
            let record = records
                .iter_mut()
                .find(|r| r.id == creation.id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            creation.chat_id.clone_from(&record.chat_id);
            record.creation = creation;
            Ok(())
        })
    }
}

pub(crate) struct Launch {
    pub store: Arc<Delegations>,
    pub id: String,
    pub prompt: String,
    pub name: String,
}
impl Launch {
    pub(crate) fn fail_before_run(&self, code: &str, message: &str) -> io::Result<()> {
        self.store.access(true, |records| {
            let record = records.iter_mut().find(|record| record.id == self.id)
                .ok_or_else(|| io::Error::other("delegation missing"))?;
            record.creation.stage = chats::Stage::Failed;
            record.creation.agent_start_outcome = Some(chats::ChatLaunchEffect::NotStarted);
            record.creation.input_outcome = Some(chats::UnconfirmedInput::NotSubmitted);
            record.creation.failure = Some(chats::Failure {
                stage: chats::FailureStage::Start, code: code.to_owned(), message: message.to_owned(),
            });
            Ok(())
        })
    }

    pub fn finish_run(&self, run: &crate::runs::Run, effects: &crate::runs::Effects, failure: Option<chats::Failure>) -> io::Result<()> {
        use crate::{chats::UnconfirmedInput, runs::InputOutcome};
        let mut view = ChatCreationView::starting(self.id.clone(), self.name.clone(), run.zone.clone(), run.manager_task_id.clone());
        view.stage = if failure.is_some() { chats::Stage::Failed } else { chats::Stage::Succeeded };
        view.tab_id = effects.tab_id.clone();
        view.pane_id = effects.pane_id.clone();
        view.agent_name = effects.agent_name.clone();
        view.agent_start_outcome = effects.agent_start_outcome;
        view.input_submitted = effects.input_submitted;
        if failure.is_some() {
            view.input_outcome = match effects.input_outcome {
                Some(InputOutcome::Unknown) => Some(UnconfirmedInput::Unknown),
                Some(InputOutcome::Submitted) => None,
                Some(InputOutcome::Rejected) | None => Some(UnconfirmedInput::NotSubmitted),
            };
        }
        view.failure = failure;
        self.store.finish(view)
    }
}

pub(crate) enum Error {
    Conflict(&'static str, String), Storage(io::Error), Chief(crate::chief::Error), Chat(chats::Error),
    Task(crate::tasks::TaskError), Directory(crate::scheduler::DirectoryError),
    Preflight(crate::runs::preflight::PreflightFailure), Stale(Box<Error>), Run(crate::runs::RunError), NotFound,
}
pub(crate) enum Outcome { Created(ChatCreationView), Run(crate::runs::RunOutcome) }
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
        let missing_zone = request.zone_id.trim().is_empty();
        if missing_manager || missing_zone {
            let (manager, zone) = crate::scheduler::maps::launch_defaults(state, map).await.map_err(Error::Directory)?;
            if missing_manager { request.manager_task_id = manager; }
            if missing_zone { request.zone_id = zone.unwrap_or_default(); }
        }
    }
    let cwd = chats::chat_zone(state, &request.zone_id).await.map_err(Error::Chat)?;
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
        let root = chats::chat_zone(state, &material.zone_id).await.map_err(Error::Chat)?;
        let path = crate::zones::browse::checked_file(&root, &material.path)
            .map_err(|error| Error::Chat(chats::Error::Browse(error)))?;
        crate::runs::preflight::check_input_file(&path)
            .map_err(|error| rejected("delegation-material-invalid", error))?;
        materials.push(Material {
            id: material.id.clone(),
            zone_id: material.zone_id.clone(),
            path,
        });
    }
    Ok(Target { bot, task_id, map_file, cwd, materials })
}

async fn task_preset(state: &AppState, task_id: &str) -> Result<(Task, ResolvedPreset), Error> {
    let task = state.tasks.get(task_id).await.map_err(Error::Task)?;
    task.agent.require_herdr().map_err(Error::Task)?;
    if task.task_type != TaskType::Normal {
        return Err(rejected("delegation-task-role", "Task 型 Bot 必须使用普通 Task。"));
    }
    state.tasks.validate_suite(&task).map_err(Error::Task)?;
    let mut preset = state.tasks.catalog().and_then(|catalog| catalog.resolve_for_scope(&task,
        ExtensionScope::from(ExecutionRole::Standalone).with_chief_report())).map_err(Error::Task)?;
    crate::herdr::native_status::select_host(&state.herdr, &mut preset.env);
    preset.env.check_entrypoints().map_err(|error| rejected("extension-entrypoint-invalid", error))?;
    Ok((task, preset))
}

async fn resolve(state: &AppState, mut request: DispatchRequest, id: &str, chat_no: &str) -> Result<Prepared, Error> {
    let target = validate_request(state, &mut request).await?;
    prepare(state, request, target, id, chat_no).await
}

async fn prepare(state: &AppState, request: DispatchRequest, target: Target, id: &str, chat_no: &str) -> Result<Prepared, Error> {
    let Target { bot, task_id, map_file, cwd, materials } = target;
    let bot = serde_json::to_value(&bot).expect("Bot serialization");
    let mut business_inputs = BusinessInputs {
        user_input: request.input.clone(),
        parameters: serde_json::Map::new(),
        materials: Vec::new(),
        output_rule: request.output_rule.clone(),
    };
    let (task, preset, run) = if let Some(file) = map_file {
        use crate::runs::launch::{self, Manager, Scope};
        let options = crate::runs::preflight::RunPreflightRequest {
            manager_task_id: task_id, zone: request.zone_id.clone(), user_input: request.input.clone(),
            file_inputs: materials.iter().map(|m| crate::scheduler::maps::ResolvedFile { id: m.id.clone(), path: m.path.clone() }).collect(),
            parameters: Default::default(),
        };
        let checked = launch::inspect(state, &file, None, &options, Scope::ChiefNative, None, &request.output_rule).await.map_err(Error::Preflight)?;
        for declared in checked.run.map.input_files().iter().filter(|input| input.required && input.parameters.is_some()) {
            if !checked.parameters.contains_key(&declared.id) {
                return Err(rejected("delegation-parameter-required", format!("缺少必需的参数文件 {}。", declared.id)));
            }
        }
        business_inputs.parameters.extend(checked.parameters.iter().map(|(id, value)| (id.clone(), value.clone())));
        business_inputs.materials.extend(request.materials.iter().filter(|m| !checked.parameters.contains_key(&m.id)).cloned());
        let Manager::Native(preset) = &checked.manager else { unreachable!("native chief scope") };
        (checked.task.clone(), preset.clone(), Some(MapPreview { file, options, checked }))
    } else {
        let (task, preset) = task_preset(state, &task_id).await?;
        business_inputs.materials.clone_from(&request.materials);
        (task, preset, None)
    };
    let name = run.as_ref().map(|prepared| prepared.checked.run.naming.manager_title())
        .unwrap_or_else(|| chats::render_chat_name(&task.chat_name, &cwd, &task, chat_no));
    if name.trim().is_empty() || name.contains(['\n', '\r']) {
        return Err(rejected("chat-name-required", "命名规则必须生成有效单行名称。"));
    }
    let map = run.as_ref().map(|run| run.checked.display(&run.options, &run.file, &request.output_rule));
    let fixed = &task.trigger.prompt;
    let skill = preset.trigger.native_skill.as_deref();
    let prompt = if let Some(prepared) = &run {
        let input = crate::runs::MapInput { run_input: request.input.clone(), files: prepared.options.file_inputs.clone() };
        let context = crate::runs::prelaunch::manager_preview_context(state, id, &cwd, &input);
        state.prompts.manager(fixed, skill, &context, Some(&request.output_rule))
    } else {
        state.prompts.chief_delegated_task(fixed, skill, &crate::prompts::ChiefDelegationContext {
            id,
            bot_id: &request.bot_id,
            chief_chat_id: &request.chat_id,
            zone_id: &request.zone_id,
            cwd: &cwd,
            materials: &materials,
            output_rule: &request.output_rule,
        }, &request.input)
    }.map_err(|error| rejected("prompt-dictionary-invalid", error.to_string()))?;
    Ok(Prepared {
        facts: Facts {
            request,
            bot,
            task,
            cwd,
            name,
            materials,
            prompt,
            map,
            business_inputs: Some(business_inputs),
        },
        run,
        preset,
    })
}

fn digest(prepared: &Prepared) -> Result<String, Error> {
    use sha2::{Digest, Sha256};
    let mut sha = Sha256::new();
    sha.update(serde_json::to_vec(&prepared.facts).map_err(|error| Error::Storage(io::Error::other(error)))?);
    sha.update(serde_json::to_vec(&chats::agent_launch_args(&prepared.preset.env, Some(&prepared.preset.trigger)))
        .map_err(|error| Error::Storage(io::Error::other(error)))?);
    if let Some(map) = &prepared.run {
        sha.update(serde_json::to_vec(&map.checked.evidence(&map.options))
            .map_err(|error| Error::Storage(io::Error::other(error)))?);
    }
    Ok(format!("{:x}", sha.finalize()))
}

pub(crate) async fn preview(state: &AppState, input: DispatchRequest) -> Result<Value, Error> {
    let claim = crate::chief::qualify(state, &input.chat_id).await.map_err(Error::Chief)?;
    let id = chats::new_creation_id();
    let chat_no = chats::new_chat_no();
    let prepared = match resolve(&state, input, &id, &chat_no).await {
        Ok(prepared) => prepared,
        Err(error) => return Err(error),
    };
    let chat_id = &prepared.facts.request.chat_id;
    let _membership = state.authorize_agent(chat_id).await.map_err(|error| Error::Chief(crate::chief::Error::Authentication(error)))?;
    if state.chief.qualify(chat_id).map_err(Error::Chief)?.claim_id != claim.claim_id {
        return Err(Error::Chief(crate::chief::Error::NotCurrent));
    }
    let expires_at = crate::runs::launch::now() + crate::runs::launch::PREVIEW_MS;
    let receipt = PreviewReceipt {
        claim_id: claim.claim_id,
        chat_no,
        digest: digest(&prepared)?,
        request: prepared.facts.request.clone(),
        deadline: expires_at,
        epoch: state.delegations.epoch.clone(),
    };
    state.delegations.stage(&id, receipt, state.caller().stamp).map_err(Error::Storage)?;
    Ok(json!({"previewId":id,"expiresAt":expires_at,"facts":prepared.facts}))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CommitRequest {
    chat_id: String,
    preview_id: String,
}
pub(crate) async fn commit(state: AppState, input: CommitRequest) -> Result<Outcome, Error> {
    tokio::spawn(commit_owned(state, input)).await.map_err(|error| Error::Storage(io::Error::other(error)))?
}

async fn commit_owned(state: AppState, input: CommitRequest) -> Result<Outcome, Error> {
    crate::chief::qualify(&state, &input.chat_id).await.map_err(Error::Chief)?;
    let lock = state.delegations.commits.lock().await.entry(input.preview_id.clone()).or_default().clone();
    let _operation = lock.lock().await;
    let claim_id = crate::chief::qualify(&state, &input.chat_id).await.map_err(Error::Chief)?.claim_id;
    match get(&state, &input.preview_id) {
        Ok(record) => {
            if record.claim_id.as_deref() != Some(claim_id.as_str()) || !matches!(&record.facts, Provenance::Ordinary(facts) if facts.request.chat_id == input.chat_id) {
                return Err(rejected("chief-not-current", "获准发起不属于当前 chief claim。"));
            }
            return match record.run_id {
                Some(id) if state.runs.read(&state, &id).await.is_ok() => {
                    let crate::runs::RunOutcome::Value(value) = crate::runs::get_run(state, id).await.map_err(Error::Run)? else {
                        unreachable!("Run detail returns a value")
                    };
                    let failed = matches!(record.creation.stage, chats::Stage::Failed);
                    Ok(Outcome::Run(crate::runs::RunOutcome::Started { failed, value }))
                }
                Some(_) => Err(rejected("delegation-launch-unknown", "尚未确认该预览的 Run 接纳；不会重新发起。")),
                None => Ok(Outcome::Created(record.creation)),
            };
        }
        Err(Error::NotFound) => (),
        Err(error) => return Err(error),
    }
    let receipt = match state.delegations.preview_state(&input.preview_id).map_err(Error::Storage)? {
        PreviewState::Ready(receipt) => receipt,
        PreviewState::Expired => return Err(rejected("delegation-preview-expired", "委派预览已过期；请重新预览。")),
        PreviewState::Missing => return Err(rejected("delegation-preview-missing", "预览不存在或已过期；请重新核实并确认。")),
    };
    if receipt.claim_id != claim_id || receipt.request.chat_id != input.chat_id {
        return Err(rejected("chief-not-current", "预览不属于当前 chief claim。"));
    }
    if !state.delegations.stamp_is(&input.preview_id, &state.caller().stamp) {
        return Err(rejected("chief-not-current", "预览不属于当前接入、原生会话和 chief claim。"));
    }
    state.delegations.remove_preview(&input.preview_id).map_err(Error::Storage)?;
    let mut fresh = match resolve(&state, receipt.request.clone(), &input.preview_id, &receipt.chat_no).await {
        Ok(fresh) => fresh,
        Err(error) => {
            return Err(Error::Stale(Box::new(error)));
        }
    };
    if digest(&fresh)? != receipt.digest {
        return Err(rejected(
            "delegation-preview-stale",
            "目标、Task、zone、材料地址或完整输入已变化；本次未发起，请重新预览并确认。",
        ));
    }
    use crate::runs::prelaunch;
    if fresh.run.is_none() {
        fresh.preset.env.suite_args = state.tasks.prepare_environment(&fresh.facts.task).map_err(Error::Task)?;
    }
    let view = ChatCreationView::starting(
        input.preview_id.clone(),
        fresh.facts.name.clone(),
        fresh.facts.cwd.clone(),
        fresh.facts.task.id.clone(),
    );
    {
        let _membership = state.authorize_agent(&input.chat_id).await.map_err(|error| Error::Chief(crate::chief::Error::Authentication(error)))?;
        state.chief.authorize(&input.chat_id, |claim| {
            if claim.claim_id != claim_id { return Err(crate::chief::Error::NotCurrent); }
            Ok(state.delegations.insert(Record {
                id: input.preview_id.clone(), claim_id: Some(claim_id.clone()), facts: Provenance::Ordinary(fresh.facts.clone()), creation: view.clone(), chat_id: None,
                run_id: fresh.run.as_ref().map(|_| input.preview_id.clone()),
            }))
        }).map_err(Error::Chief)?.map_err(Error::Storage)?;
    }
    if let Some(map) = fresh.run {
        let launch = Launch { store: Arc::clone(&state.delegations), id: input.preview_id.clone(),
            prompt: fresh.facts.prompt, name: fresh.facts.name };
        let preparation = match prelaunch::prepare_copy(&state, map.file, map.options, input.preview_id.clone(),
            prelaunch::Origin::Chief { delegation_id: input.preview_id.clone() }, map.checked.run.map_source.as_bytes().to_owned()).await {
            Ok(preparation) => preparation,
            Err(message) => {
                launch.fail_before_run("run-prepare-failed", &message).map_err(Error::Storage)?;
                return Err(Error::Run(prelaunch::preparation_error(&message)));
            }
        };
        let started = prelaunch::commit_chief(&state, preparation, map.checked, launch).await.map_err(Error::Run)?;
        return started.readback(&state).await.map(Outcome::Run).map_err(Error::Run);
    }
    Ok(Outcome::Created(start_task_job(state, fresh, view).await))
}

async fn start_task_job(state: AppState, prepared: Prepared, view: ChatCreationView) -> ChatCreationView {
    let job = state.chat_creations.insert(view.clone()).await;
    let store = Arc::clone(&state.delegations);
    let id = view.id.clone();
    tokio::spawn(async move {
        let launch = Launch {
            store: Arc::clone(&store),
            id,
            prompt: prepared.facts.prompt,
            name: prepared.facts.name.clone(),
        };
        let _ = chats::run_creation(
            Arc::clone(&state.herdr),
            Arc::clone(&state.launches),
            state.prompts.clone(),
            Arc::clone(&job),
            prepared.facts.task,
            prepared.preset,
            crate::herdr::placement::Scenario::ChiefDelegatedTask { cwd: &prepared.facts.cwd },
            chats::CreationSelection {
                zone_id: prepared.facts.request.zone_id,
                workspace_target: None,
                input: None,
                file_inputs: Vec::new(),
                retro_input: None,
                retro: None,
            },
            &state.chief,
            Arc::clone(&state.topology),
            Some(launch),
        )
        .await;
        let final_view = job.lock().await.clone();
        if let Err(error) = store.finish(final_view) {
            let mut view = job.lock().await;
            let previous = view.failure.clone();
            view.stage = chats::Stage::Failed;
            view.failure = Some(chats::Failure {
                stage: chats::FailureStage::Submit,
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
    zone_id: Option<String>,
    input: String,
    materials: Vec<Material>,
    #[serde(default, rename = "output_rule", deserialize_with = "object_array")]
    output_rule: Vec<OutputRule>,
    #[serde(default, deserialize_with = "present_manager")]
    manager_task_id: Option<String>,
    #[serde(default)]
    parameters: serde_json::Map<String, Value>,
}

#[cfg(windows)]
fn present_manager<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    String::deserialize(deserializer).map(Some)
}

#[cfg(windows)]
impl NativeArguments {
    fn request(self, chat_id: &str) -> DispatchRequest {
        let Self { bot_id, zone_id, input, materials, output_rule, manager_task_id, parameters: _ } = self;
        DispatchRequest { chat_id: chat_id.to_owned(), bot_id, zone_id: zone_id.unwrap_or_default(), input, materials, output_rule, manager_task_id }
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
pub(crate) async fn prepare_native(state: &AppState, chat_id: &str, args: NativeArguments) -> Result<Value, Error> {
    let parameters = args.parameters.clone();
    let mut request = args.request(chat_id);
    let target = validate_request(state, &mut request).await?;
    if target.map_file.is_none() && !parameters.is_empty() {
        return Err(rejected("delegation-parameters-unexpected", "Task 型委派不接受 parameters。"));
    }
    let title = "确认 Bot 委派启动";
    let bot = escaped(&target.bot.name);
    let location = escaped(&format!("{} ({})", request.zone_id, target.cwd));
    if let Some(file) = target.map_file {
        use crate::runs::launch::{self, DurableInput, Manager, Scope};
        let file_inputs = target.materials.iter()
            .map(|m| crate::scheduler::maps::ResolvedFile { id: m.id.clone(), path: m.path.clone() })
            .collect();
        let files = target.materials.iter()
            .map(|m| crate::runs::launch::Binding { id: m.id.clone(), path: m.path.clone(), zone_id: Some(m.zone_id.clone()) })
            .collect();
        let options = crate::runs::preflight::RunPreflightRequest {
            manager_task_id: target.task_id, zone: request.zone_id.clone(), user_input: request.input.clone(),
            file_inputs, parameters: Default::default(),
        };
        let named = DurableInput { input: request.input.clone(), parameters: parameters.into_iter().collect(), files };
        let checked = launch::inspect(state, &file, None, &options, Scope::ChiefDurable, Some(named), &request.output_rule).await.map_err(Error::Preflight)?;
        let Manager::Durable { config, input } = checked.manager else { unreachable!("durable chief scope") };
        let business = BusinessInputs {
            user_input: request.input, parameters: input.parameters.iter().map(|(id, value)| (id.clone(), value.clone())).collect(),
            materials: request.materials, output_rule: request.output_rule,
        };
        let business = serde_json::to_string_pretty(&business).expect("business input serialization");
        let (provider, model_id) = config.model.split_once('/').ok_or_else(|| rejected("invalid-model", "管理者模型必须为 provider/model。"))?;
        let message = format!("Bot：{bot}\n类型：Map型·发起流程\nMap：{}\n管理者 Task：{} ({})\n管理者执行位置：{location}\n\n业务输入：\n{business}",
            escaped(&checked.run.map.title), escaped(&checked.task.name), escaped(&checked.task.id));
        let mut plan = json!({"kind":"map","title":title,"message":message,"map":file,
            "definition":crate::pi_durable::native::map_definition(checked.run.map),"request":input.input,
            "zoneId":options.zone,"managerTaskId":options.manager_task_id,
            "cwd":config.cwd,"model":{"provider":provider,"modelId":model_id},"instructions":config.prompt,"thinkingLevel":config.thinking});
        if !input.parameters.is_empty() { plan["parameters"] = json!(input.parameters); }
        if !input.files.is_empty() { plan["files"] = json!(input.files); }
        Ok(plan)
    } else {
        task_preset(state, &target.task_id).await?;
        let business = BusinessInputs {
            user_input: request.input, parameters: serde_json::Map::new(),
            materials: request.materials, output_rule: request.output_rule,
        };
        let business = serde_json::to_string_pretty(&business).expect("business input serialization");
        let message = format!("Bot：{bot}\n类型：Task型·发起对话\n执行位置：{location}\n\n业务输入：\n{business}");
        Ok(json!({"kind":"task","title":title,"message":message}))
    }
}

#[cfg(windows)]
pub(crate) async fn launch_native_task(
    state: AppState, chat_id: &str, authority: &str, id: String, invocation_digest: String, args: NativeArguments,
) -> Result<ChatCreationView, Error> {
    if !args.parameters.is_empty() {
        return Err(rejected("delegation-parameters-unexpected", "Task 型委派不接受 parameters。"));
    }
    let lock = state.delegations.commits.lock().await.entry(id.clone()).or_default().clone();
    let _operation = lock.lock().await;
    let authorize = || {
        if !state.pi_durable.is_chief(chat_id) || state.chief.qualify(chat_id).map_err(Error::Chief)?.claim_id != authority {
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
            Provenance::NativeTask(facts) if facts.chief_chat_id == chat_id && facts.invocation_digest == invocation_digest) {
            return Err(rejected("delegation-identity-conflict", "此启动 ID 已属于另一项委派。"));
        }
        if let Some(job) = state.chat_creations.get(&id).await { return Ok(job); }
        if matches!(record.creation.stage, chats::Stage::Starting) {
            return Err(rejected("delegation-launch-unknown", "无法确认原启动结果；不会重复发起。"));
        }
        return Ok(record.creation);
    }
    let mut request = args.request(chat_id);
    let target = validate_request(&state, &mut request).await?;
    if target.map_file.is_some() {
        return Err(rejected("delegation-task-target-required", "已批准的是 Task 委派；不能以此调用启动 Map。"));
    }
    let mut prepared = prepare(&state, request, target, &id, &chats::new_chat_no()).await?;
    prepared.preset.env.suite_args = state.tasks.prepare_environment(&prepared.facts.task).map_err(Error::Task)?;
    let view = ChatCreationView::starting(id.clone(), prepared.facts.name.clone(), prepared.facts.cwd.clone(), prepared.facts.task.id.clone());
    {
        let _membership = state.chief.membership.lock().await;
        authorize()?;
        state.delegations.insert(Record { id, claim_id: Some(authority.to_owned()), creation: view.clone(), chat_id: None, run_id: None,
            facts: Provenance::NativeTask(NativeTaskProvenance { chief_chat_id: chat_id.to_owned(),
                task_id: prepared.facts.task.id.clone(), invocation_digest, output_rule: prepared.facts.request.output_rule.clone() }),
        }).map_err(Error::Storage)?;
    }
    Ok(start_task_job(state, prepared, view).await)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SenderQuery { chat_id: String }
pub(crate) fn list(state: &AppState, query: SenderQuery) -> Result<Value, Error> {
    let records = state.delegations.access(false, |records| {
        Ok(records.iter().filter(|r| r.chat_id.as_deref() == Some(&query.chat_id)).cloned().collect::<Vec<_>>())
    }).map_err(Error::Storage)?;
    Ok(json!({"delegations":records}))
}
pub(crate) fn get(state: &AppState, id: &str) -> Result<Record, Error> {
    state.delegations.access(false, |records| Ok(records.iter().find(|r| r.id == id).cloned()))
        .map_err(Error::Storage)?.ok_or(Error::NotFound)
}
