use std::{collections::{BTreeMap, BTreeSet}, num::NonZeroU32, sync::Mutex};

use tokio::sync::watch;

use super::{AppState, Binding, FileStore, NodeReply, OutputRule, Parent, Path, PathBuf, ResolvedFile, Value, WireError, check_input_file, identity, io, json, scheduler};
use crate::{files::FileAccess, runs::scripts, scheduler::maps::MapParameterFormat};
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
struct Receipt { parent: Parent, state: Phase }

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

pub(super) struct Receipts {
    directory: PathBuf,
    active: Mutex<BTreeMap<PathBuf, watch::Receiver<()>>>,
}

impl Receipts {
    pub(super) fn new(data_directory: &Path) -> Self {
        Self { directory: data_directory.join("native-scripts"), active: Mutex::default() }
    }

    fn access<T>(&self, path: &Path, parent: &Parent, apply: impl FnOnce(&FileAccess, Option<Receipt>) -> Result<T, WireError>) -> Result<T, WireError> {
        FileStore.with(&[path.to_path_buf()], |access| {
            let receipt: Option<Receipt> = match access.read(path) {
                Ok(bytes) => Some(serde_json::from_slice(&bytes).map_err(WireError::storage)?),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(WireError::storage(error)),
            };
            if receipt.as_ref().is_some_and(|receipt| receipt.parent != *parent) {
                return Err(WireError::invalid("Script attempt belongs to a different node"));
            }
            apply(access, receipt)
        }).map_err(WireError::storage)?
    }

    fn save(&self, path: &Path, parent: &Parent, state: Phase) -> Result<(), WireError> {
        FileStore.with(&[path.to_path_buf()], |access| persist(access, path, parent, &state)).map_err(WireError::storage)?
    }

    fn key(root: &str, parent: &Parent) -> String { identity(&(root, &parent.attempt_id)) }

    fn path(&self, key: &str) -> PathBuf { self.directory.join(format!("{key}.json")) }
}

fn persist(access: &FileAccess, path: &Path, parent: &Parent, state: &Phase) -> Result<(), WireError> {
    #[derive(Serialize)]
    struct Record<'a> { parent: &'a Parent, state: &'a Phase }
    let bytes = serde_json::to_vec(&Record { parent, state }).map_err(WireError::storage)?;
    access.replace(path, &bytes).map_err(WireError::storage)
}

fn receipts(state: &AppState) -> &Receipts { &state.pi_durable.native_launches.as_ref().expect("native host configured").scripts }

pub(super) async fn launch(state: &AppState, root: &str, parent: Parent, input: Prepared, request: String, expected_outputs: Vec<String>) -> NodeReply {
    if !input.output_rule.iter().map(|rule| &rule.id).eq(expected_outputs.iter()) {
        return Err(WireError::invalid("Script outputs do not match the frozen node output rules"));
    }
    let store = receipts(state);
    let key = Receipts::key(root, &parent);
    let path = store.path(&key);
    let done = {
        let mut active = store.active.lock().unwrap();
        let existing = store.access(&path, &parent, |access, existing| {
            if let Some(receipt) = existing { return Ok(Some(receipt.state)); }
            access.create_dir_all(&store.directory).map_err(WireError::storage)?;
            persist(access, &path, &parent, &Phase::Reserved)?;
            Ok(None)
        })?;
        if let Some(phase) = existing { return phase.launch_reply(); }
        let (done, listener) = watch::channel(());
        active.insert(path.clone(), listener);
        done
    };
    let (ack, reply) = tokio::sync::oneshot::channel();
    let state = state.clone();
    tokio::spawn(async move {
        let store = receipts(&state);
        let binding = input.binding.clone();
        let result = match input.start(&state, parent.call_id.clone(), key, request).await {
            Ok(run) => {
                let started = run.started.await.ok().and_then(NonZeroU32::new);
                if let Some(pid) = started {
                    // The PID must be durable before result publication, even if the process has already exited.
                    match store.save(&path, &parent, Phase::Started(pid)) {
                        Ok(()) => {
                            let _ = ack.send(Phase::Started(pid).launch_reply());
                            let report = match run.result.await {
                                Ok(Ok(outcome)) if outcome.exit_confirmed && outcome.failure.is_none() => Report::Ready {
                                    body: format!("Script {binding} succeeded. Outputs were validated; the manager still must complete the node."),
                                    outputs: outcome.outputs,
                                },
                                result => Report::Blocked(diagnostic(&binding, result)),
                            };
                            store.save(&path, &parent, Phase::Finished { pid, report })
                        }
                        Err(error) => {
                            let _ = ack.send(Err(error));
                            let _ = run.result.await;
                            store.save(&path, &parent, Phase::Reserved.interrupted())
                        }
                    }
                } else {
                    let message = diagnostic(&binding, run.result.await);
                    launch_failed(store, &path, &parent, message, ack)
                }
            }
            Err(error) => launch_failed(store, &path, &parent, format!("Script {binding} could not start: {error}"), ack),
        };
        if let Err(error) = result {
            eprintln!("[native script] attempt {} could not publish its outcome: {}", parent.attempt_id, error.message);
        }
        store.active.lock().unwrap().remove(&path);
        drop(done);
    });
    reply.await.map_err(|_| WireError::launch("Script launch has no confirmed startup receipt; it was not repeated"))?
}

fn launch_failed(store: &Receipts, path: &Path, parent: &Parent, message: String, ack: tokio::sync::oneshot::Sender<NodeReply>) -> Result<(), WireError> {
    store.save(path, parent, Phase::LaunchFailed(message.clone()))?;
    let _ = ack.send(Err(WireError::launch(message)));
    Ok(())
}

fn diagnostic(binding: &str, result: Result<Result<scripts::Outcome, String>, tokio::task::JoinError>) -> String {
    let detail = match result {
        Ok(Ok(outcome)) => format!("{}: {}", outcome.terminal_outcome(), outcome.failure.as_ref().map_or_else(|| "no failure detail".into(), Value::to_string)),
        Ok(Err(error)) => error,
        Err(error) => error.to_string(),
    };
    format!("Script {binding} did not complete successfully; no outputs were released: {detail}")
}

pub(super) async fn wait(state: &AppState, root: &str, parent: &Parent) -> NodeReply {
    let store = receipts(state);
    let path = store.path(&Receipts::key(root, parent));
    loop {
        let mut listener = {
            let mut active = store.active.lock().unwrap();
            let observation = store.access(&path, parent, |access, receipt| {
                let phase = receipt.ok_or_else(|| WireError::invalid("No script launch was reserved for this attempt"))?.state;
                let phase = match phase {
                    Phase::Reserved | Phase::Started(_) => {
                        if let Some(listener) = active.get(&path).filter(|listener| listener.has_changed().is_ok()) {
                            return Ok(Err(listener.clone()));
                        }
                        let terminal = phase.interrupted();
                        persist(access, &path, parent, &terminal)?;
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
