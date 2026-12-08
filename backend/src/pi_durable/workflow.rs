use super::*;
use crate::{chief_reports, scheduler::maps::{OutputRule, ResolvedFile}};
use serde_json::{Value, json};
use std::{collections::BTreeMap, time::{SystemTime, UNIX_EPOCH}};

mod definitions;
mod external;
use definitions::{Grant, NodeOwner, Origin, Plan, Target, WorkflowInput};
pub(crate) use external::{node_approve, node_context, node_report, chief_sender};

const CONFIRM_TIMEOUT: Duration = Duration::from_millis(crate::runs::launch::PREVIEW_MS);
type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Serialize)]
pub(crate) struct Error { pub(crate) code: &'static str, pub(crate) message: String }
fn invalid(message: impl ToString) -> Error { Error { code: "durable-operation-invalid", message: message.to_string() } }
fn denied(message: impl ToString) -> Error { Error { code: "durable-operation-forbidden", message: message.to_string() } }
fn conflict(message: impl ToString) -> Error { Error { code: "durable-operation-conflict", message: message.to_string() } }
fn storage(message: impl ToString) -> Error { Error { code: "durable-operation-storage", message: message.to_string() } }
fn preflight(failure: crate::runs::preflight::PreflightFailure) -> Error {
    Error { code: "run-preflight-rejected", message: failure.message() }
}
fn identity() -> Result<String> { crate::herdr::secure_id().map_err(storage) }
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64 }

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
enum Operation {
    ListBots,
    ChiefDefinitions { kind: String, id: Option<String> },
    ChiefReadReport { report_id: String },
    ReceiveChiefReport { request_id: String },
    PlanBot { bot_id: String, request: WorkflowInput, zone_id: Option<String>, manager_task_id: Option<String>, #[serde(default)] output_rule: Vec<OutputRule> },
    ConfirmDelegation { confirmation_id: String, plan_id: String },
    CancelConfirmation { confirmation_id: String },
    RegisterMap { call_id: String, plan_id: String },
    PlanNode { call_id: String, node_id: String, attempt_id: String, request: WorkflowInput, zone_id: Option<String> },
    Launch { attempt_id: String, plan_id: String },
    ExecutionFacts { call_id: Option<String> },
    ValidateMapOutputs { call_id: String, outputs: Vec<ResolvedFile> },
    FinishMap { call_id: String, result: Finish },
    ReportChief { confirmation_id: String, body: chief_reports::Content },
    ResendChiefReport { confirmation_id: String, report_id: String },
    AckEvent { request_id: String, stage: Stage },
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Finish { summary: String, outputs: Vec<ResolvedFile> }

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Stage { Accepted }

#[derive(Clone, Deserialize, Serialize)]
struct Call { root: String, conversation_id: u64, plan_id: String, finish: Option<Finish> }

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Effect { Accepted, Launched, Succeeded, Failed, Unknown }

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Attempt {
    attempt_id: String,
    plan_id: String,
    boot_id: String,
    status: Effect,
    chat_id: Option<String>,
    failure: Option<Value>,
    approval: Option<crate::runs::ApprovalSource>,
}
impl Attempt {
    fn response(&self) -> Value {
        let mut value = json!({"attemptId":self.attempt_id,"status":self.status});
        if let Some(id) = &self.chat_id { value["chatId"] = json!(id); }
        if let Some(failure) = &self.failure { value["failure"] = failure.clone(); }
        value
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct EventFact {
    order: usize,
    root: String,
    conversation_id: u64,
    #[serde(default)]
    claim_id: Option<String>,
    event: Value,
    stage: Option<Stage>,
}
impl EventFact {
    fn envelope(&self) -> Value {
        json!({"type":"hostEvent", "conversationId":self.conversation_id, "event":self.event})
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    version: u8,
    plans: BTreeMap<String, Plan>,
    dispatches: BTreeMap<String, Dispatch>,
    calls: BTreeMap<String, Call>,
    attempts: BTreeMap<String, Attempt>,
    events: BTreeMap<String, EventFact>,
    #[serde(default)]
    resends: std::collections::BTreeSet<String>,
}
#[derive(Deserialize, Serialize)]
struct Dispatch { plan_id: String, input: Value }

impl Default for Ledger {
    fn default() -> Self {
        Self { version: 2, plans: BTreeMap::new(), dispatches: BTreeMap::new(), calls: BTreeMap::new(),
            attempts: BTreeMap::new(), events: BTreeMap::new(), resends: Default::default() }
    }
}

impl Ledger {
    fn plan(&self, root: &str, id: &str) -> Result<&Plan> {
        self.plans.get(id).filter(|plan| plan.root == root).ok_or_else(|| denied("no plan for this durable Chat"))
    }
    fn call(&self, root: &str, id: &str, conversation_id: u64) -> Result<&Call> {
        self.calls.get(id).filter(|call| call.root == root && call.conversation_id == conversation_id)
            .ok_or_else(|| denied("Map caller is not its registered Conversation"))
    }
    fn event(&mut self, attempt: &Attempt, root_conversation: u64, mut event: Value) -> Result<EventFact> {
        let plan = &self.plans[&attempt.plan_id];
        let request_id = identity()?;
        event["requestId"] = json!(request_id);
        event["attemptId"] = json!(attempt.attempt_id);
        let conversation_id = match &plan.parent {
            Some(p) => {
                event["callId"] = json!(p.call_id);
                event["nodeId"] = json!(p.node_id);
                p.conversation_id
            }
            None => root_conversation,
        };
        let fact = EventFact { order: self.events.len(), root: plan.root.clone(), conversation_id, claim_id: None, event, stage: None };
        self.events.insert(request_id, fact.clone());
        Ok(fact)
    }
}

pub(super) struct Workflow { file: PathBuf, boot_id: String }
impl Workflow {
    pub(super) fn new(config: &PiDurableConfig) -> Self {
        Self { file: config.data_directory.join("workflow-ledger.json"), boot_id: crate::chats::new_creation_id() }
    }
    fn access<T>(&self, write: bool, apply: impl FnOnce(&mut Ledger) -> Result<T>) -> Result<T> {
        FileStore.with(std::slice::from_ref(&self.file), |access| {
            let previous = match access.read(&self.file) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(storage(error)),
            };
            let mut ledger: Ledger = previous.as_deref().map(serde_json::from_slice).transpose()
                .map_err(|e| storage(format!("incompatible workflow ledger: {e}")))?.unwrap_or_default();
            if ledger.version != 2 { return Err(storage("incompatible workflow ledger version")); }
            let result = apply(&mut ledger)?;
            if write {
                let bytes = serde_json::to_vec(&ledger).map_err(storage)?;
                if previous.as_deref() != Some(bytes.as_slice()) {
                    access.create_dir_all(self.file.parent().expect("ledger parent")).map_err(storage)?;
                    access.replace(&self.file, &bytes).map_err(storage)?;
                }
            }
            Ok(result)
        }).map_err(storage)?
    }
}
fn workflow(state: &AppState) -> Result<&Workflow> {
    state.pi_durable.workflow.as_ref().ok_or_else(|| denied("durable workflow is not configured"))
}

pub(crate) fn scheduler_plan(
    state: &AppState, id: &str, map: &str, definition: crate::scheduler::maps::WorkflowMap,
    zone: &str, manager: crate::runs::launch::ManagerConfig, request: WorkflowInput,
) -> Result<Value> {
    let plan = definitions::scheduler_plan(id, map, definition, zone, manager, request);
    let reply = plan.reply();
    workflow(state)?.access(true, |ledger| {
        if ledger.plans.contains_key(id) { return Err(conflict("launch identity already exists")); }
        ledger.plans.insert(id.to_owned(), plan);
        Ok(reply)
    })
}

pub(super) fn saved_scheduler_plan(state: &AppState, id: &str) -> Result<Value> {
    workflow(state)?.access(false, |ledger| {
        let plan = ledger.plan(id, id)?;
        if plan.origin != Origin::Scheduler { return Err(denied("not a scheduler Map")); }
        Ok(plan.reply())
    })
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfirmationView {
    confirmation_id: String,
    expires_at: u64,
    role: &'static str,
    kind: &'static str,
    title: String,
    message: String,
    #[serde(flatten)]
    payload: Value,
}

#[derive(Clone, Copy, PartialEq)]
enum Decision { Pending, Refused, Approved, Expired }
struct Confirmation {
    conversation_id: u64,
    claim_id: Option<String>,
    view: Option<ConfirmationView>,
    decision: watch::Sender<Decision>,
}
#[derive(Default)]
pub(super) struct Confirmations(Mutex<HashMap<String, Confirmation>>);

impl Confirmations {
    fn expose(&self, chat: &Chat) {
        let entries = self.0.lock().unwrap();
        self.publish(chat, &entries);
    }
    fn publish(&self, chat: &Chat, entries: &HashMap<String, Confirmation>) {
        let mut pending = entries.values().filter(|entry| *entry.decision.borrow() == Decision::Pending)
            .filter_map(|entry| entry.view.as_ref()).collect::<Vec<_>>();
        pending.sort_unstable_by_key(|entry| &entry.confirmation_id);
        chat.status.send_modify(|view| {
            view.confirmations = (!pending.is_empty()).then(|| pending.into_iter().map(|entry| json!(entry)).collect());
        });
    }
    pub(super) fn cancel_all(&self, chat: &Chat) {
        let entries = self.0.lock().unwrap();
        let mut changed = false;
        for entry in entries.values() {
            if *entry.decision.borrow() == Decision::Pending {
                entry.decision.send_replace(Decision::Expired);
                changed = true;
            }
        }
        if changed { self.publish(chat, &entries); }
    }
    fn cancel(&self, chat: &Chat, conversation_id: u64, id: &str) -> Result<Value> {
        let mut entries = self.0.lock().unwrap();
        let entry = entries.entry(id.to_owned()).or_insert_with(|| Confirmation {
            conversation_id, claim_id: None, view: None, decision: watch::Sender::new(Decision::Expired),
        });
        if entry.conversation_id != conversation_id { return Err(denied("confirmation does not belong to caller")); }
        if *entry.decision.borrow() == Decision::Pending {
            entry.decision.send_replace(Decision::Expired);
            self.publish(chat, &entries);
        }
        Ok(json!({"confirmationId":id,"approved":false}))
    }
    async fn ask(&self, state: &AppState, chat: &Chat, conversation_id: u64, claim_id: Option<&str>, id: String, role: &'static str, kind: &'static str, title: String, payload: Value) -> Result<bool> {
        let mut receiver = {
            let _membership = state.chief.membership.lock().await;
            if let Some(expected) = claim_id {
                if qualify(state, chat, conversation_id)?.claim_id != expected { return Err(denied("chief changed before confirmation was opened")); }
            }
            let mut entries = self.0.lock().unwrap();
            if !chat.ready() { return Err(conflict("confirmation target is not ready")); }
            match entries.entry(id.clone()) {
                std::collections::hash_map::Entry::Occupied(entry) => {
                    let entry = entry.get();
                    if entry.conversation_id != conversation_id { return Err(denied("confirmation does not belong to caller")); }
                    let Some(view) = &entry.view else { return Ok(false); };
                    if entry.claim_id.as_deref() != claim_id || view.kind != kind || view.payload != payload { return Err(conflict("confirmation ID reused for another request")); }
                    entry.decision.subscribe()
                }
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let (decision, receiver) = watch::channel(Decision::Pending);
                    let message = serde_json::to_string_pretty(&payload).map_err(invalid)?;
                    entry.insert(Confirmation { conversation_id, claim_id: claim_id.map(str::to_owned), view: Some(ConfirmationView {
                        confirmation_id: id.clone(), expires_at: now() + CONFIRM_TIMEOUT.as_millis() as u64,
                        role, kind, title, message, payload,
                    }), decision });
                    receiver
                }
            }
        };
        self.expose(chat);
        match tokio::time::timeout(CONFIRM_TIMEOUT, receiver.wait_for(|state| *state != Decision::Pending)).await {
            Ok(Ok(state)) => Ok(*state == Decision::Approved),
            _ => { let _ = self.cancel(chat, conversation_id, &id); Ok(false) }
        }
    }
    fn decide(&self, state: &AppState, chat: &Chat, id: &str, approved: bool) -> Result<()> {
        let entries = self.0.lock().unwrap();
        let entry = entries.get(id).ok_or_else(|| conflict("confirmation is not available"))?;
        if let Some(expected) = &entry.claim_id {
            if !qualify(state, chat, entry.conversation_id).is_ok_and(|claim| claim.claim_id == *expected) {
                entry.decision.send_replace(Decision::Expired);
                self.publish(chat, &entries);
                return Err(denied("chief authority no longer permits this confirmation"));
            }
        }
        let current = *entry.decision.borrow();
        let decision = if approved { Decision::Approved } else { Decision::Refused };
        if current == decision { return Ok(()); }
        if current != Decision::Pending { return Err(conflict("confirmation is already closed")); }
        if !chat.ready() || entry.view.as_ref().is_none_or(|view| view.expires_at <= now()) {
            entry.decision.send_replace(Decision::Expired);
            self.publish(chat, &entries);
            return Err(conflict("confirmation is expired or unavailable"));
        }
        entry.decision.send_replace(decision);
        self.publish(chat, &entries);
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ConfirmRequest { run_id: String, confirmation_id: String, approved: bool, #[serde(default)] parameters: Option<serde_json::Value> }

pub(super) async fn confirm(State(state): State<AppState>, ChatPath(id): ChatPath<String>, Json(request): Json<ConfirmRequest>) -> Response {
    let Some(chat) = state.pi_durable.get(&id) else { return not_found(); };
    if chat.run_id != request.run_id { return rejected(StatusCode::CONFLICT, "durable-run-mismatch", "该操作不属于此 Chat 的运行实例。"); }
    if chat.runtime_kind == RuntimeKind::Native {
        if request.confirmation_id.trim().is_empty() || request.confirmation_id.len() > 128 {
            return rejected(StatusCode::BAD_REQUEST, "invalid-durable-approval", "审批标识必须非空且不得超过 128 字节。");
        }
        match chat.answer_native_approval(&request.confirmation_id, request.approved, request.parameters.as_ref()).await {
            Ok(true) => {}
            Ok(false) => return rejected(StatusCode::CONFLICT, "durable-approval-unavailable", "该审批已关闭或不接受此决定。"),
            Err(response) => return response,
        }
    } else {
        let _membership = state.chief.membership.lock().await;
        if let Err(error) = chat.confirmations.decide(&state, &chat, &request.confirmation_id, request.approved) {
            return (StatusCode::CONFLICT, Json(error)).into_response();
        }
    }
    Json(json!({"chatId":id,"runId":request.run_id,"confirmationId":request.confirmation_id,"approved":request.approved})).into_response()
}

fn root_conversation(chat: &Chat) -> Result<u64> {
    chat.anchor().ok_or_else(|| conflict("durable root is not ready"))
}
fn qualify(state: &AppState, chat: &Chat, conversation_id: u64) -> Result<crate::chief::Claim> {
    if root_conversation(chat)? != conversation_id || chat.purpose != Some(Purpose::Chief) || !chat.ready() {
        return Err(denied("caller is not the active chief Conversation"));
    }
    state.chief.qualify(&chat.id).map_err(|e| denied(format!("current chief authority is unavailable: {e:?}")))
}
fn grant_matches(plan: &Plan, chat: &Chat, claim: &crate::chief::Claim) -> bool {
    plan.grant.as_ref().is_some_and(|grant| grant.run_id == chat.run_id && grant.claim_id == claim.claim_id)
}

async fn operation(state: &AppState, chat: &Arc<Chat>, conversation_id: u64, operation: Operation) -> Result<Value> {
    if chat.purpose.is_none() || !matches!(chat.status.borrow().status, Status::Ready | Status::Aborting) {
        return Err(denied("workflow operations require the active workflow runtime"));
    }
    let store = workflow(state)?;
    match operation {
        Operation::ListBots => { qualify(state, chat, conversation_id)?; definitions::visible_bots(state).await }
        Operation::ChiefDefinitions { kind, id } => {
            qualify(state, chat, conversation_id)?;
            match (kind.as_str(), id) {
                ("bots", None) => definitions::visible_bots(state).await,
                ("maps", None) => crate::scheduler::maps::list_maps(state.clone()).await.map(|maps| json!(maps)).map_err(|e| invalid(e.message)),
                ("maps", Some(id)) => crate::scheduler::maps::get_map(state.clone(), id).await.map(|map| json!({"map":map})).map_err(|e| invalid(e.message)),
                ("tasks", None) => state.tasks.list().await.map(|tasks| json!({"tasks":tasks})).map_err(|e| invalid(e.message())),
                ("tasks", Some(id)) => state.tasks.get(&id).await.map(|task| json!({"task":task})).map_err(|e| invalid(e.message())),
                ("zones", None) => state.zones.list().await.map(|zones| json!({"zones":zones})).map_err(|e| invalid(e.message())),
                _ => Err(invalid("unknown chief definition selection")),
            }
        }
        Operation::ChiefReadReport { report_id } => {
            qualify(state, chat, conversation_id)?;
            chief_reports::get(state, report_id).await.map_err(|e| invalid(format!("{e:?}")))
        }
        Operation::ReceiveChiefReport { request_id } => {
            let _membership = state.chief.membership.lock().await;
            if root_conversation(chat)? != conversation_id || !chat.ready() { return Err(denied("caller is not the active chief Conversation")); }
            store.access(false, |ledger| {
                let event = ledger.events.get(&request_id).filter(|event| event.root == chat.id && event.conversation_id == conversation_id && event.claim_id.is_some())
                    .ok_or_else(|| denied("chief report does not belong to this Conversation"))?;
                let id = event.event["reportId"].as_str().expect("chief report ID");
                let (_, process) = state.chief.authorize(&chat.id, |claim| {
                    if event.claim_id.as_deref() != Some(claim.claim_id.as_str()) { return Err(crate::chief::Error::NotCurrent); }
                    state.chief_reports.receive(id, claim).map_err(crate::chief::Error::from)
                }).map_err(|e| denied(format!("chief cannot receive this report: {e:?}")))?;
                Ok(json!({"received":true,"process":process}))
            })
        }
        Operation::PlanBot { bot_id, request, zone_id, manager_task_id, output_rule } => {
            let claim = qualify(state, chat, conversation_id)?;
            let plan = definitions::chief_plan(state, chat, identity()?, bot_id, request, zone_id, manager_task_id, output_rule).await?;
            let _membership = state.chief.membership.lock().await;
            if qualify(state, chat, conversation_id)?.claim_id != claim.claim_id { return Err(denied("chief changed before plan was saved")); }
            let response = plan.reply();
            store.access(true, |ledger| { ledger.plans.insert(plan.id.clone(), plan); Ok(response) })
        }
        Operation::ConfirmDelegation { confirmation_id, plan_id } => {
            let claim = qualify(state, chat, conversation_id)?;
            let plan = store.access(false, |ledger| Ok(ledger.plan(&chat.id, &plan_id)?.clone()))?;
            if plan.origin != Origin::Chief || plan.preview_run.as_deref() != Some(&chat.run_id) {
                return Err(denied("chief confirmation requires a preview from this runtime"));
            }
            let approved_reply = || json!({"confirmationId":confirmation_id,"approved":true,"plan":plan.reply()});
            if let Some(grant) = &plan.grant {
                if grant.confirmation_id == confirmation_id && grant_matches(&plan, chat, &claim) { return Ok(approved_reply()); }
                return Err(conflict("plan already has an approval"));
            }
            let approved = chat.confirmations.ask(state, chat, conversation_id, Some(&claim.claim_id), confirmation_id.clone(), "chief-chat", plan.kind(), plan.bot_title.clone(), plan.confirmation()).await?;
            if !approved { return Ok(json!({"confirmationId":confirmation_id,"approved":false})); }
            plan.revalidate(state, chat).await?;
            let _membership = state.chief.membership.lock().await;
            if qualify(state, chat, conversation_id)?.claim_id != claim.claim_id { return Err(denied("chief changed before approval was committed")); }
            store.access(true, |ledger| {
                let plan = ledger.plans.get_mut(&plan_id).expect("confirmed plan stays persisted");
                if plan.grant.as_ref().is_some_and(|grant| grant.confirmation_id != confirmation_id) {
                    return Err(conflict("plan already has an approval"));
                }
                plan.grant = Some(Grant { run_id: chat.run_id.clone(), claim_id: claim.claim_id, confirmation_id: confirmation_id.clone() });
                Ok(())
            })?;
            Ok(approved_reply())
        }
        Operation::CancelConfirmation { confirmation_id } => chat.confirmations.cancel(chat, conversation_id, &confirmation_id),
        Operation::RegisterMap { call_id, plan_id } => {
            if conversation_id == root_conversation(chat)? { return Err(denied("a Map must use an independent Conversation")); }
            let plan = store.access(false, |ledger| Ok(ledger.plan(&chat.id, &plan_id)?.clone()))?;
            if !matches!(plan.target, Target::Map { .. }) { return Err(invalid("cannot register an external plan as a Map")); }
            let mut membership = Some(state.chief.membership.lock().await);
            let registered = store.access(false, |ledger| Ok(ledger.calls.get(&call_id).is_some_and(|call| {
                call.root == chat.id && call.conversation_id == conversation_id && call.plan_id == plan_id
            })))?;
            if registered { return Ok(plan.reply()); }
            match plan.origin {
                Origin::Scheduler if chat.purpose == Some(Purpose::Manager) && plan.id == chat.id
                    && chat.status.borrow().conversation_id == Some(conversation_id) && call_id == format!("map-{}", plan.id) => (),
                Origin::Scheduler => return Err(denied("standalone Map does not belong to this runtime")),
                Origin::Chief => {
                    if call_id != format!("map-{}", plan.id) || plan.grant.is_none() {
                        return Err(denied("Map plan lacks a confirmation for this launch"));
                    }
                    if !qualify(state, chat, root_conversation(chat)?).is_ok_and(|claim| grant_matches(&plan, chat, &claim)) {
                        drop(membership.take());
                        let receipt = if chat.resume_conversation.is_some() {
                            map::read_chat_receipt(state, chat, &plan_id).await
                        } else { chat.query_map_launch(&plan_id).await };
                        let receipt = receipt.ok_or_else(|| storage("original approved Map acceptance is unconfirmed"))?;
                        if receipt.call_id != call_id || receipt.conversation_id != conversation_id || Some(receipt.anchor_conversation_id) != chat.anchor() {
                            return Err(denied("accepted Map receipt belongs to a different Conversation"));
                        }
                    }
                }
                Origin::Parent => (),
            }
            store.access(true, |ledger| {
                if let Some(existing) = ledger.calls.get(&call_id) {
                    if existing.root == chat.id && existing.conversation_id == conversation_id && existing.plan_id == plan_id { return Ok(plan.reply()); }
                    return Err(conflict("Map call ID is already registered"));
                }
                if ledger.calls.values().any(|call| call.root == chat.id && (call.conversation_id == conversation_id || call.plan_id == plan_id)) {
                    return Err(conflict("Conversation or plan already belongs to a Map call"));
                }
                if let Some(parent) = &plan.parent { ledger.call(&chat.id, &parent.call_id, parent.conversation_id)?; }
                let response = plan.reply();
                ledger.calls.insert(call_id, Call { root: chat.id.clone(), conversation_id, plan_id, finish: None });
                Ok(response)
            })
        }
        Operation::PlanNode { call_id, node_id, attempt_id, request, zone_id } => {
            if attempt_id.is_empty() || attempt_id.len() > 512 { return Err(invalid("invalid node attempt ID")); }
            let input = json!({"callId":call_id,"nodeId":node_id,"zoneId":zone_id,"request":request});
            let key = format!("{}:{attempt_id}", chat.id);
            let existing = |ledger: &Ledger| -> Result<Option<Value>> {
                let Some(dispatch) = ledger.dispatches.get(&key) else { return Ok(None); };
                if dispatch.input != input { return Err(conflict("attempt ID belongs to a different node dispatch")); }
                Ok(Some(ledger.plan(&chat.id, &dispatch.plan_id)?.reply()))
            };
            let (parent_plan, reply) = store.access(false, |ledger| {
                let call = ledger.call(&chat.id, &call_id, conversation_id)?;
                if let Some(reply) = existing(ledger)? { return Ok((None, Some(reply))); }
                if call.finish.is_some() { return Err(conflict("Map already finished")); }
                Ok((Some(ledger.plans[&call.plan_id].clone()), None))
            })?;
            if let Some(reply) = reply { return Ok(reply); }
            let plan = definitions::node_plan(state, parent_plan.expect("unplanned node has a parent"),
                NodeOwner { call_id, node_id, conversation_id }, request, zone_id).await?;
            store.access(true, |ledger| {
                let parent = plan.parent.as_ref().expect("node has a Map parent");
                let call = ledger.call(&chat.id, &parent.call_id, conversation_id)?;
                if let Some(reply) = existing(ledger)? { return Ok(reply); }
                if call.finish.is_some() { return Err(conflict("Map already finished")); }
                let response = plan.reply();
                ledger.dispatches.insert(key.clone(), Dispatch { plan_id: plan.id.clone(), input: input.clone() });
                ledger.plans.insert(plan.id.clone(), plan);
                Ok(response)
            })
        }
        Operation::Launch { attempt_id, plan_id } => external::launch(state, chat, conversation_id, attempt_id, plan_id).await,
        Operation::ExecutionFacts { call_id } => external::facts(state, chat, conversation_id, call_id.as_deref()),
        Operation::ValidateMapOutputs { call_id, outputs } => store.access(false, |ledger| {
            let call = ledger.call(&chat.id, &call_id, conversation_id)?;
            let plan = &ledger.plans[&call.plan_id];
            external::validate_outputs(&plan.public_output_rule()?, &outputs, true)?;
            Ok(json!({"callId":call_id}))
        }),
        Operation::FinishMap { call_id, result } => store.access(true, |ledger| {
            let call = ledger.call(&chat.id, &call_id, conversation_id)?;
            if let Some(previous) = &call.finish {
                if json!(previous) != json!(result) { return Err(conflict("Map finish differs from the saved result")); }
            } else {
                let plan = &ledger.plans[&call.plan_id];
                external::validate_output_ids(&plan.public_output_rule()?, &result.outputs, true)?;
                if result.summary.trim().is_empty() { return Err(invalid("Map finish summary is empty")); }
                ledger.calls.get_mut(&call_id).expect("Map call exists").finish = Some(result);
            }
            Ok(json!({"callId":call_id}))
        }),
        Operation::ReportChief { confirmation_id, body } => external::report_chief(state, chat, conversation_id, confirmation_id, body).await,
        Operation::ResendChiefReport { confirmation_id, report_id } => external::resend_chief(state, chat, conversation_id, confirmation_id, report_id).await,
        Operation::AckEvent { request_id, stage } => {
            let _membership = state.chief.membership.lock().await;
            store.access(true, |ledger| {
                let event = ledger.events.get_mut(&request_id).filter(|event| event.root == chat.id && event.conversation_id == conversation_id)
                    .ok_or_else(|| denied("event does not belong to the caller"))?;
                if let Some(claim_id) = &event.claim_id {
                    let report_id = event.event["reportId"].as_str().expect("chief report ID");
                    let receipt = state.chief_reports.receipt(report_id).map_err(storage)?;
                    if !receipt.is_some_and(|receipt| receipt.chat_id == chat.id && receipt.claim_id == *claim_id) {
                        return Err(denied("chief report was not authorized for processing"));
                    }
                }
                event.stage = Some(stage);
                Ok(json!({"requestId":request_id,"stage":stage}))
            })
        }
    }
}

pub(super) async fn handle(state: Arc<AppState>, chat: Arc<Chat>, operation_id: String, conversation_id: u64, request: Value) {
    let result = match serde_json::from_value(request) {
        Ok(request) => operation(&state, &chat, conversation_id, request).await,
        Err(error) => Err(invalid(error)),
    };
    let frame = match result {
        Ok(value) => json!({"type":"operationResult","operationId":operation_id,"ok":true,"value":value}),
        Err(error) => json!({"type":"operationResult","operationId":operation_id,"ok":false,"error":error}),
    };
    let _ = chat.send_frame(frame).await;
}

async fn push(state: &AppState, event: &EventFact) -> bool {
    let Some(chat) = state.pi_durable.get(&event.root) else { return false; };
    if !matches!(chat.status.borrow().status, Status::Ready | Status::Aborting) { return false; }
    chat.send_frame(event.envelope()).await.is_ok()
}

pub(crate) fn chief_acceptance(state: &AppState, report_id: &str) -> Result<Option<bool>> {
    let Some(store) = state.pi_durable.workflow.as_ref() else { return Ok(None); };
    store.access(false, |ledger| Ok(ledger.events.get(&format!("chief-report:{report_id}")).map(|fact| fact.stage.is_some())))
}

pub(crate) async fn deliver_chief(state: &AppState, report_id: &str, report: Value, claim: &crate::chief::Claim) -> Option<bool> {
    let root = claim.chat_id.as_deref()?;
    let chat = state.pi_durable.get(root)?;
    let conversation_id = root_conversation(&chat).ok()?;
    let store = workflow(state).ok()?;
    let fact = {
        let _membership = state.chief.membership.lock().await;
        if qualify(state, &chat, conversation_id).ok()?.claim_id != claim.claim_id { return Some(false); }
        if state.chief_reports.receipt(report_id).ok()?.is_some() { return Some(false); }
        store.access(true, |ledger| {
            let request_id = format!("chief-report:{report_id}");
            let fact = EventFact { order: ledger.events.len(), root: root.to_owned(), conversation_id, claim_id: Some(claim.claim_id.clone()), stage: None,
                event: json!({"type":"report","requestId":request_id,"reportId":report_id,"source":"chief","report":report}) };
            ledger.events.insert(request_id, fact.clone());
            Ok(fact)
        }).ok()?
    };
    Some(push(state, &fact).await)
}
