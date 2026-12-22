use std::{collections::{BTreeMap, BTreeSet}, num::NonZeroU32, sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}}, time::Duration};

use axum::{Json, extract::{Path as AgentPath, State}, http::StatusCode, response::{IntoResponse, Response}};
use tokio::sync::watch;

use super::{AppState, Binding, FileStore, NodeReply, OutputRule, Parent, Path, PathBuf, ResolvedFile, Value, WireError, check_input_file, identity, io, json, scheduler};
use crate::{controllers::rejected, files::FileAccess, runs::{script_output::{ScriptOutputPreview, Tail}, scripts}, scheduler::maps::MapParameterFormat};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Policy {
    pub(super) output_rule: Vec<OutputRule>,
    pub(super) formats: BTreeMap<String, MapParameterFormat>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Prepared {
    binding: String,
    zone_id: String,
    material_zone_id: String,
    files: Vec<Binding>,
    parameters: BTreeMap<String, Value>,
    text_parameters: BTreeSet<String>,
    output_rule: Vec<OutputRule>,
}

impl Prepared {
    pub(super) fn new(binding: String, zone_id: String, material_zone_id: String, files: Vec<Binding>, parameters: BTreeMap<String, Value>, policy: Policy) -> Result<Self, WireError> {
        let Policy { formats, output_rule } = policy;
        if !formats.keys().eq(parameters.keys()) {
            return Err(WireError::invalid("Script parameters do not match the frozen node input rules"));
        }
        let mut text_parameters = BTreeSet::new();
        for (id, format) in formats {
            if matches!(format, MapParameterFormat::Text) {
                if !parameters[&id].is_string() { return Err(WireError::invalid(format!("Script parameter {id} must be text"))); }
                text_parameters.insert(id);
            }
        }
        Ok(Self { binding, zone_id, material_zone_id, files, parameters, text_parameters, output_rule })
    }

    async fn start(self, state: &AppState, call_id: String, key: String, request: String) -> Result<scripts::DurableScript, String> {
        let cwd = scheduler::registered_dispatch_root(state, &self.zone_id).await?;
        let material_zone = if self.material_zone_id == self.zone_id { cwd.clone() }
            else { scheduler::registered_dispatch_root(state, &self.material_zone_id).await? };
        let mut inputs = Vec::with_capacity(self.files.len());
        for file in self.files {
            if !Path::new(&file.path).is_absolute() { return Err(format!("Script input {} requires an absolute path", file.id)); }
            check_input_file(&file.path)?;
            inputs.push(ResolvedFile { id: file.id, path: file.path });
        }
        let prepared = scripts::prepare_script(state, &self.binding).map_err(|error| error.to_string())?;
        Ok(scripts::run_durable(state.clone(), scripts::DurableInvocation {
            call_id: Some(call_id), attempt_id: key, cwd, material_zone, input: request, inputs,
            parameters: self.parameters, text_parameters: self.text_parameters, output_rule: self.output_rule,
        }, prepared))
    }
}

#[derive(Deserialize, Serialize)]
struct Receipt {
    parent: Parent,
    state: Phase,
    #[serde(default)]
    preview_save_failed: bool,
}

#[derive(Deserialize, Serialize)]
enum Phase {
    Reserved,
    Started(NonZeroU32),
    LaunchFailed(String),
    Finished { pid: NonZeroU32, report: Report },
}

#[derive(Deserialize, Serialize)]
enum Report {
    Ready { body: String, outputs: Vec<ResolvedFile> },
    Blocked(String),
}

impl Report {
    fn reply(self) -> Value {
        match self {
            Self::Ready { body, outputs } => json!({"body":body,"canComplete":true,"outputs":outputs}),
            Self::Blocked(body) => json!({"body":body,"canComplete":false,"outputs":[]}),
        }
    }
}

impl Phase {
    fn launch_reply(self) -> NodeReply {
        match self {
            Self::Started(pid) | Self::Finished { pid, .. } => Ok(json!({"pid":pid})),
            Self::LaunchFailed(message) => Err(WireError::launch(message)),
            Self::Reserved => Err(WireError::launch("Script launch has no confirmed startup receipt; it was not repeated")),
        }
    }

    fn interrupted(self) -> Self {
        let message = "Script outcome was not confirmed before the host stopped tracking the attempt; it was not repeated".to_owned();
        match self {
            Self::Reserved => Self::LaunchFailed(message),
            Self::Started(pid) => Self::Finished { pid, report: Report::Blocked(message) },
            terminal => terminal,
        }
    }
}

struct Active {
    done: watch::Receiver<()>,
    preview_failed: Arc<AtomicBool>,
}

pub(super) struct Receipts {
    directory: PathBuf,
    active: Mutex<BTreeMap<PathBuf, Active>>,
}

impl Receipts {
    pub(super) fn new(data_directory: &Path) -> Self {
        Self { directory: data_directory.join("native-scripts"), active: Mutex::default() }
    }

    fn access<T>(&self, path: &Path, parent: &Parent, apply: impl FnOnce(&FileAccess, Option<Receipt>) -> Result<T, WireError>) -> Result<T, WireError> {
        FileStore.with(&[path.to_path_buf()], |access| {
            let receipt: Option<Receipt> = read_record(access, path).map_err(WireError::storage)?;
            if receipt.as_ref().is_some_and(|receipt| receipt.parent != *parent) {
                return Err(WireError::invalid("Script attempt belongs to a different node"));
            }
            apply(access, receipt)
        }).map_err(WireError::storage)?
    }

    fn save(&self, path: &Path, parent: &Parent, state: Phase, preview_save_failed: bool) -> Result<(), WireError> {
        FileStore.with(&[path.to_path_buf()], |access| persist(access, path, parent, &state, preview_save_failed)).map_err(WireError::storage)?
    }

    fn key(root: &str, attempt_id: &str) -> String { identity(&(root, attempt_id)) }

    fn path(&self, key: &str) -> PathBuf { self.directory.join(format!("{key}.json")) }

    fn preview(&self, root: &str, attempt_id: &str) -> io::Result<Option<PreviewObservation>> {
        let path = self.path(&Self::key(root, attempt_id));
        let preview_path = path.with_extension("preview.json");
        let active = self.active.lock().unwrap().get(&path).map(|entry| Arc::clone(&entry.preview_failed));
        FileStore.with(&[path.clone(), preview_path.clone()], |access| {
            let Some(receipt) = read_record::<Receipt>(access, &path)? else { return Ok(None); };
            if receipt.parent.attempt_id != attempt_id {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "Script preview attempt ID does not match its receipt"));
            }
            let saved: Option<SavedPreview<ScriptOutputPreview>> = read_record(access, &preview_path)?;
            let save_failed = receipt.preview_save_failed || active.as_ref().is_some_and(|flag| flag.load(Ordering::Relaxed));
            let state = match &saved {
                Some(saved) if saved.finished => PreviewState::Finished,
                _ if active.is_some() => PreviewState::Tracking,
                Some(_) => PreviewState::Interrupted,
                None => PreviewState::Missing,
            };
            Ok(Some(PreviewObservation { state, preview: saved.map(|saved| saved.preview), save_failed }))
        })?
    }
}

fn read_record<T: serde::de::DeserializeOwned>(access: &FileAccess, path: &Path) -> io::Result<Option<T>> {
    match access.read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(io::Error::from),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn persist(access: &FileAccess, path: &Path, parent: &Parent, state: &Phase, preview_save_failed: bool) -> Result<(), WireError> {
    #[derive(Serialize)]
    struct Record<'a> { parent: &'a Parent, state: &'a Phase, preview_save_failed: bool }
    let bytes = serde_json::to_vec(&Record { parent, state, preview_save_failed }).map_err(WireError::storage)?;
    access.replace(path, &bytes).map_err(WireError::storage)
}

#[derive(Deserialize, Serialize)]
struct SavedPreview<P> { finished: bool, preview: P }

#[derive(Serialize)]
#[serde(rename_all = "kebab-case")]
enum PreviewState { Tracking, Finished, Interrupted, Missing, Unavailable }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewObservation {
    state: PreviewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    preview: Option<ScriptOutputPreview>,
    save_failed: bool,
}

struct PreviewWriter {
    path: PathBuf,
    tail: Arc<Mutex<Tail>>,
    observed: u64,
    latest: Option<ScriptOutputPreview>,
    failed: Arc<AtomicBool>,
}

type ScriptResult = Result<Result<scripts::Outcome, String>, tokio::task::JoinError>;

impl PreviewWriter {
    async fn finish(mut self, mut result: tokio::task::JoinHandle<Result<scripts::Outcome, String>>) -> ScriptResult {
        let mut interval = tokio::time::interval(Duration::from_millis(250));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let outcome = loop {
            tokio::select! {
                biased;
                outcome = &mut result => break outcome,
                _ = interval.tick() => self.save(None).await,
            }
        };
        let finished = matches!(&outcome, Ok(Ok(result)) if result.exit_confirmed);
        self.save(Some(finished)).await;
        outcome
    }

    async fn save(&mut self, exit_confirmed: Option<bool>) {
        let snapshot = self.tail.lock().unwrap().snapshot(&mut self.observed);
        let changed = snapshot.is_some_and(|snapshot| {
            if self.latest.as_ref().is_some_and(|prior| prior.lines == snapshot.lines) { return false; }
            self.latest = Some(snapshot);
            true
        });
        let finished = exit_confirmed == Some(true);
        let retry_final = exit_confirmed.is_some() && self.failed.load(Ordering::Relaxed);
        let Some(preview) = self.latest.as_ref().filter(|_| changed || finished || retry_final) else { return; };
        let bytes = serde_json::to_vec(&SavedPreview { finished, preview }).expect("serializable script preview");
        let path = self.path.clone();
        let result = tokio::task::spawn_blocking(move || {
            FileStore.with(&[path.clone()], |access| access.replace(&path, &bytes))?
        }).await;
        let error = match result {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.to_string()),
            Err(error) => Some(error.to_string()),
        };
        if let Some(error) = error {
            if !self.failed.swap(true, Ordering::Relaxed) {
                eprintln!("[native script] could not save output preview {}: {error}", self.path.display());
            }
        } else {
            self.failed.store(false, Ordering::Relaxed);
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::pi_durable) struct PreviewQuery { attempt_ids: BTreeSet<String> }

pub(in crate::pi_durable) async fn read_previews(State(state): State<AppState>, AgentPath(id): AgentPath<String>, Json(query): Json<PreviewQuery>) -> Response {
    use super::super::{history, not_found};
    let runtime = state.pi_durable;
    let Some(config) = runtime.config.clone().filter(|_| history::valid_id(&id)) else { return not_found(); };
    if query.attempt_ids.len() > 128 || query.attempt_ids.iter().any(|attempt| attempt.is_empty() || attempt.len() > 128) {
        return rejected(StatusCode::BAD_REQUEST, "invalid-script-preview-query", "脚本输出预览请求的执行标识无效。");
    }
    match tokio::task::spawn_blocking(move || {
        if runtime.get(&id).is_none() {
            let storage = config.data_directory.join(&id);
            if let Err(error) = std::fs::metadata(&storage) {
                if error.kind() == io::ErrorKind::NotFound { return not_found(); }
                return rejected(StatusCode::BAD_GATEWAY, "script-preview-unavailable", "无法读取脚本输出预览。");
            }
            match history::load_available(&runtime, &storage, &id) {
                Ok(Some(_)) => {}
                Ok(None) => return not_found(),
                Err(failure) => return (StatusCode::BAD_GATEWAY, Json(failure)).into_response(),
            }
        }
        let stored;
        let receipts = if let Some(native) = &runtime.native_launches { &native.scripts } else {
            stored = Receipts::new(&config.data_directory);
            &stored
        };
        let mut previews = BTreeMap::new();
        for attempt in query.attempt_ids {
            let view = match receipts.preview(&id, &attempt) {
                Ok(Some(view)) => view,
                Ok(None) => continue,
                Err(error) => {
                    eprintln!("[native script] could not read output preview for {id}/{attempt}: {error}");
                    PreviewObservation { state: PreviewState::Unavailable, preview: None, save_failed: false }
                }
            };
            previews.insert(attempt, view);
        }
        Json(json!({ "previews": previews })).into_response()
    }).await {
        Ok(response) => response,
        Err(_) => rejected(StatusCode::BAD_GATEWAY, "script-preview-unavailable", "无法读取脚本输出预览。"),
    }
}

fn receipts(state: &AppState) -> &Receipts { &state.pi_durable.native_launches.as_ref().expect("native host configured").scripts }

pub(super) async fn launch(state: &AppState, root: &str, parent: Parent, input: Prepared, request: String, expected_outputs: Vec<String>) -> NodeReply {
    if !input.output_rule.iter().map(|rule| &rule.id).eq(expected_outputs.iter()) {
        return Err(WireError::invalid("Script outputs do not match the frozen node output rules"));
    }
    let store = receipts(state);
    let key = Receipts::key(root, &parent.attempt_id);
    let path = store.path(&key);
    let preview_failed = Arc::new(AtomicBool::new(false));
    let done = {
        let mut active = store.active.lock().unwrap();
        let existing = store.access(&path, &parent, |access, existing| {
            if let Some(receipt) = existing { return Ok(Some(receipt.state)); }
            access.create_dir_all(&store.directory).map_err(WireError::storage)?;
            persist(access, &path, &parent, &Phase::Reserved, false)?;
            Ok(None)
        })?;
        if let Some(phase) = existing { return phase.launch_reply(); }
        let (done, listener) = watch::channel(());
        active.insert(path.clone(), Active { done: listener, preview_failed: Arc::clone(&preview_failed) });
        done
    };
    let (ack, reply) = tokio::sync::oneshot::channel();
    let state = state.clone();
    tokio::spawn(async move {
        let store = receipts(&state);
        let binding = input.binding.clone();
        let result = match input.start(&state, parent.call_id.clone(), key, request).await {
            Ok(run) => {
                let writer = PreviewWriter { path: path.with_extension("preview.json"), tail: run.output,
                    observed: 0, latest: None, failed: Arc::clone(&preview_failed) };
                let started = run.started.await.ok().and_then(NonZeroU32::new);
                if let Some(pid) = started {
                    // The PID must be durable before result publication, even if the process has already exited.
                    let started = store.save(&path, &parent, Phase::Started(pid), false);
                    let acknowledged = started.is_ok();
                    let _ = ack.send(started.and_then(|()| Phase::Started(pid).launch_reply()));
                    let result = writer.finish(run.result).await;
                    let phase = if acknowledged {
                        let report = match result {
                            Ok(Ok(outcome)) if outcome.exit_confirmed && outcome.failure.is_none() => Report::Ready {
                                body: format!("Script {binding} succeeded. Outputs were validated; the manager still must complete the node."),
                                outputs: outcome.outputs,
                            },
                            result => Report::Blocked(diagnostic(&binding, result)),
                        };
                        Phase::Finished { pid, report }
                    } else { Phase::Reserved.interrupted() };
                    store.save(&path, &parent, phase, preview_failed.load(Ordering::Relaxed))
                } else {
                    let message = diagnostic(&binding, writer.finish(run.result).await);
                    launch_failed(store, &path, &parent, message, ack, preview_failed.load(Ordering::Relaxed))
                }
            }
            Err(error) => launch_failed(store, &path, &parent, format!("Script {binding} could not start: {error}"), ack, false),
        };
        if let Err(error) = result {
            eprintln!("[native script] attempt {} could not publish its outcome: {}", parent.attempt_id, error.message);
        }
        store.active.lock().unwrap().remove(&path);
        drop(done);
    });
    reply.await.map_err(|_| WireError::launch("Script launch has no confirmed startup receipt; it was not repeated"))?
}

fn launch_failed(store: &Receipts, path: &Path, parent: &Parent, message: String, ack: tokio::sync::oneshot::Sender<NodeReply>, preview_save_failed: bool) -> Result<(), WireError> {
    store.save(path, parent, Phase::LaunchFailed(message.clone()), preview_save_failed)?;
    let _ = ack.send(Err(WireError::launch(message)));
    Ok(())
}

fn diagnostic(binding: &str, result: ScriptResult) -> String {
    let detail = match result {
        Ok(Ok(outcome)) => format!("{}: {}", outcome.terminal_outcome(), outcome.failure.as_ref().map_or_else(|| "no failure detail".into(), Value::to_string)),
        Ok(Err(error)) => error,
        Err(error) => error.to_string(),
    };
    format!("Script {binding} did not complete successfully; no outputs were released: {detail}")
}

pub(super) async fn wait(state: &AppState, root: &str, parent: &Parent) -> NodeReply {
    let store = receipts(state);
    let path = store.path(&Receipts::key(root, &parent.attempt_id));
    loop {
        let mut listener = {
            let mut active = store.active.lock().unwrap();
            let observation = store.access(&path, parent, |access, receipt| {
                let receipt = receipt.ok_or_else(|| WireError::invalid("No script launch was reserved for this attempt"))?;
                let phase = match receipt.state {
                    phase @ (Phase::Reserved | Phase::Started(_)) => {
                        if let Some(entry) = active.get(&path).filter(|entry| entry.done.has_changed().is_ok()) {
                            return Ok(Err(entry.done.clone()));
                        }
                        let terminal = phase.interrupted();
                        persist(access, &path, parent, &terminal, receipt.preview_save_failed)?;
                        terminal
                    }
                    terminal => terminal,
                };
                active.remove(&path);
                let report = match phase {
                    Phase::Finished { report, .. } => report,
                    Phase::LaunchFailed(message) => Report::Blocked(message),
                    _ => unreachable!("nonterminal receipt handled above"),
                };
                Ok(Ok(report))
            })?;
            match observation { Ok(report) => return Ok(report.reply()), Err(listener) => listener }
        };
        // The worker closes the channel only after attempting to persist the terminal receipt.
        // Re-read the receipt even on sender loss; only the durable record can authorize outputs.
        let _ = listener.changed().await;
    }
}
