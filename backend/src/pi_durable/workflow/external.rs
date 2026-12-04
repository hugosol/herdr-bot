use super::*;
use crate::{chats::startup::{self, Destination, LaunchSelection, StartError, TaskStartFailure}, herdr::{AgentLaunchEffect, launch::LaunchRole, placement::Scenario}, runs::{ApprovalSource, RunError, RunOutcome, RunResult}};
use sha2::{Digest, Sha256};

fn event_execution(attempt: &Attempt) -> Value {
    let mut value = attempt.response();
    value["type"] = "execution".into();
    value
}

pub(super) async fn launch(state: &AppState, chat: &Arc<Chat>, conversation_id: u64, attempt_id: String, plan_id: String) -> Result<Value> {
    if attempt_id.is_empty() || attempt_id.len() > 512 { return Err(invalid("invalid external attempt ID")); }
    let store = workflow(state)?;
    let root_conversation = root_conversation(chat)?;
    let (attempt, work) = {
        let _membership = state.chief.membership.lock().await;
        store.access(true, |ledger| {
            let plan = ledger.plan(&chat.id, &plan_id)?;
            if matches!(plan.target, Target::Map { .. }) { return Err(invalid("Map launches use registerMap, not external launch")); }
            match &plan.parent {
                Some(parent) => {
                    let call = ledger.call(&chat.id, &parent.call_id, conversation_id)?;
                    if call.finish.is_some() && !ledger.attempts.contains_key(&attempt_id) { return Err(conflict("Map already finished")); }
                }
                None if conversation_id == root_conversation => (),
                None => return Err(denied("direct launch requires the root Conversation")),
            }
            if let Some(attempt) = ledger.attempts.get(&attempt_id) {
                if attempt.plan_id != plan_id { return Err(conflict("attempt ID already belongs to another plan")); }
                let mut attempt = attempt.clone();
                mark_interrupted(ledger, store, &mut attempt, root_conversation)?;
                return Ok((attempt, None));
            }
            if ledger.attempts.values().any(|attempt| attempt.plan_id == plan_id) { return Err(conflict("plan already admitted a different attempt")); }
            if plan.origin == Origin::Chief {
                let claim = qualify(state, chat, conversation_id)?;
                if !grant_matches(plan, chat, &claim) { return Err(denied("external plan lacks a confirmation for this runtime")); }
            } else {
                if !chat.ready() { return Err(conflict("manager is aborting")); }
                if !ledger.dispatches.get(&format!("{}:{attempt_id}", chat.id)).is_some_and(|dispatch| dispatch.plan_id == plan_id) {
                    return Err(denied("external attempt does not match the accepted node dispatch"));
                }
            }
            let plan = plan.clone();
            let attempt = Attempt { attempt_id, plan_id, boot_id: store.boot_id.clone(), status: Effect::Accepted,
                chat_id: None, failure: None, approval: None };
            ledger.attempts.insert(attempt.attempt_id.clone(), attempt.clone());
            Ok((attempt, Some(plan)))
        })?
    };
    let response = attempt.response();
    if let Some(plan) = work {
        let state = state.clone();
        tokio::spawn(async move {
            if let Err(error) = execute(&state, attempt, plan, root_conversation).await {
                eprintln!("[durable] external result unavailable: {}", error.code);
            }
        });
    }
    Ok(response)
}

fn mark_interrupted(ledger: &mut Ledger, store: &Workflow, attempt: &mut Attempt, root_conversation: u64) -> Result<()> {
    let script = matches!(ledger.plans[&attempt.plan_id].target, Target::Script { .. });
    if attempt.boot_id != store.boot_id && (attempt.status == Effect::Accepted || script && attempt.status == Effect::Launched) {
        attempt.status = Effect::Unknown;
        attempt.failure = Some(json!({"code":"external-effect-unconfirmed","message":"Backend stopped before external execution could be confirmed; it will not be relaunched."}));
        ledger.event(attempt, root_conversation, event_execution(attempt))?;
        ledger.attempts.insert(attempt.attempt_id.clone(), attempt.clone());
    }
    Ok(())
}

pub(super) fn facts(state: &AppState, chat: &Chat, conversation_id: u64, call_id: Option<&str>) -> Result<Value> {
    let store = workflow(state)?;
    let root = root_conversation(chat)?;
    store.access(true, |ledger| {
        if let Some(id) = call_id { ledger.call(&chat.id, id, conversation_id)?; }
        else if root != conversation_id { return Err(denied("only root may query direct external executions")); }
        let mut attempts = ledger.attempts.values().filter(|attempt| {
            let plan = &ledger.plans[&attempt.plan_id];
            plan.root == chat.id && plan.parent.as_ref().map(|owner| owner.call_id.as_str()) == call_id
        }).cloned().collect::<Vec<_>>();
        for attempt in &mut attempts { mark_interrupted(ledger, store, attempt, root)?; }
        let mut events = ledger.events.values().filter(|event| event.root == chat.id && event.conversation_id == conversation_id && event.claim_id.is_none()).collect::<Vec<_>>();
        events.sort_unstable_by_key(|event| event.order);
        Ok(json!({"events":events.into_iter().map(EventFact::envelope).collect::<Vec<_>>() }))
    })
}

fn save_status(state: &AppState, attempt: &str, root: u64, status: Effect, failure: Option<Value>) -> Result<EventFact> {
    workflow(state)?.access(true, |ledger| {
        let attempt = ledger.attempts.get_mut(attempt).expect("external work has an admission record");
        attempt.status = status;
        attempt.failure = failure;
        let attempt = attempt.clone();
        ledger.event(&attempt, root, event_execution(&attempt))
    })
}

fn failure(error: impl ToString) -> Value { json!({"code":"external-launch-failed","message":error.to_string()}) }

async fn execute(state: &AppState, attempt: Attempt, plan: Plan, root: u64) -> Result<()> {
    use crate::runs::scripts;
    let id = attempt.attempt_id;
    let material = plan.request.files.iter().map(|entry| entry.resolved()).collect::<Vec<_>>();
    if let Target::Chat { task, preset, prompt, title } = &plan.target {
        let outcome = launch_chat(state, &id, &plan, task, preset, prompt, title, &material).await;
        let (status, detail) = match outcome { Ok(()) => (Effect::Launched, None), Err((status, error)) => (status, Some(error)) };
        let fact = save_status(state, &id, root, status, detail)?;
        push(state, &fact).await;
    } else if let Target::Script { script, prepared } = plan.target {
            let chief_background = plan.parent.is_none().then(|| plan.request.input.clone());
            let run = scripts::run_durable(state.clone(), scripts::DurableInvocation {
                call_id: plan.parent.as_ref().map(|owner| owner.call_id.clone()), attempt_id: id.clone(), cwd: plan.cwd,
                material_zone: plan.material_zone, input: plan.request.input, inputs: material,
                parameters: plan.request.parameters, text_parameters: plan.text_parameters, output_rule: plan.output_rule,
            }, prepared);
            if run.started.await.is_ok() {
                let fact = save_status(state, &id, root, Effect::Launched, None)?;
                push(state, &fact).await;
            }
            let (status, detail, outputs) = match run.result.await {
                Ok(Ok(outcome)) => {
                    let status = if !outcome.exit_confirmed { Effect::Unknown } else if outcome.failure.is_some() { Effect::Failed } else { Effect::Succeeded };
                    (status, outcome.failure, outcome.outputs)
                }
                Ok(Err(error)) => (Effect::Failed, Some(failure(error)), Vec::new()),
                Err(error) => (Effect::Unknown, Some(failure(error)), Vec::new()),
            };
            let report_id = identity()?;
            let body = match &detail {
                Some(error) => format!("Script {script} did not complete successfully: {error}"),
                None => format!("Script {script} succeeded. Outputs were validated; the manager still must complete the node."),
            };
            let (effect, report) = workflow(state)?.access(true, |ledger| {
                let attempt = ledger.attempts.get_mut(&id).expect("script admission was saved");
                attempt.status = status;
                attempt.failure = detail;
                let attempt = attempt.clone();
                let effect = ledger.event(&attempt, root, event_execution(&attempt))?;
                let report = if plan.parent.is_some() {
                    Some(ledger.event(&attempt, root, json!({"type":"report","reportId":report_id,"source":"script",
                        "report":{"body":body,"canComplete":status == Effect::Succeeded,"outputs":outputs,"approved":true}}))?)
                } else { None };
                Ok((effect, report))
            })?;
            if let Some(report) = report {
                push(state, &effect).await;
                push(state, &report).await;
            } else {
                let content = chief_reports::Content {
                    background: chief_background.expect("direct script background"), execution: script, summary: body,
                    result: match status { Effect::Succeeded => chief_reports::Outcome::Success, Effect::Failed => chief_reports::Outcome::Failure,
                        _ => chief_reports::Outcome::Blocked },
                    deliverables: Vec::new(), pending_decisions: Vec::new(), outputs,
                };
                let report = chief_reports::Report { id: report_id, at: now(), delegation_id: plan.id, from: id, body: content };
                let result = chief_reports::submit_durable(state, report).await.map_err(|e| storage(format!("{e:?}")));
                push(state, &effect).await;
                result?;
            }
    }
    Ok(())
}

async fn launch_chat(
    state: &AppState, attempt: &str, plan: &Plan, task: &crate::tasks::Task, preset: &crate::tasks::catalog::ResolvedPreset,
    prompt: &str, title: &str, files: &[ResolvedFile],
) -> std::result::Result<(), (Effect, Value)> {
    let before = |e: String| (Effect::Failed, failure(e));
    let after = |e: String| (Effect::Unknown, failure(e));
    let scenario = if plan.parent.is_some() {
        Scenario::Chat { cwd: &plan.cwd, workspace_name: state.herdr.workspace_name() }
    } else { Scenario::ChiefDelegatedTask { cwd: &plan.cwd } };
    crate::zones::browse::checked_root(&plan.cwd).map_err(|e| before(e.message()))?;
    preset.env.check_entrypoints().map_err(before)?;
    let mapping = scenario.directory(&state.herdr).await.map_err(|e| before(e.message()))?;
    let workspace = mapping.workspace(&state.herdr).await.map_err(|e| before(e.message()))?.workspace;
    let input = json!({"title":title,"background":plan.background,"input":plan.request.input,"parameters":plan.request.parameters,"files":files,"outputRule":plan.output_rule});
    let note = if plan.parent.is_none() {
        "You are directly delegated by the chief. Use chief-report to hand off results."
    } else if plan.end_node {
        "This is the end node. Do not use node approval or report."
    } else {
        "You are a workflow node. Use node context, approve according to the frozen mode, then report results and declared output files."
    };
    let text = format!("{prompt}\n\n{note}\n\n{}", serde_json::to_string_pretty(&input).expect("JSON business input"));
    let text = if let Some(skill) = &preset.trigger.native_skill { format!("/skill:{skill}\n{text}") } else { text };
    let name = crate::chats::render_chat_name(&task.chat_name, &plan.cwd, task, &crate::chats::new_chat_no());
    let started = startup::start_task(&state.herdr, &state.launches,
        Destination { workspace: &workspace.id, cwd: Some(&plan.cwd), title: &name, kind: task.agent.label() }, preset, task,
        LaunchSelection { role: LaunchRole::Business, zone_id: Some(&plan.zone_id), workspace_name: workspace.label,
            workspace_target: None, chat_name_rule: Some(&task.chat_name), input: Some(plan.request.input.clone()), retro: None },
        |_| std::future::ready(())).await.map_err(|error| {
            let herdr = match error.kind { TaskStartFailure::Start(StartError::Tab(e) | StartError::Agent { error: e, .. }) | TaskStartFailure::Admission(e) => e };
            if error.effect == AgentLaunchEffect::NotStarted { before(herdr.message()) } else { after(herdr.message()) }
        })?;
    {
        let _membership = state.chief.membership.lock().await;
        started.require_admission().await.map_err(|e| after(e.message()))?;
        workflow(state).map_err(|e| after(e.message))?.access(true, |ledger| {
            if ledger.attempts.values().any(|candidate| candidate.chat_id.as_deref() == Some(started.chat_id())) {
                return Err(conflict("external Chat already belongs to an execution"));
            }
            ledger.attempts.get_mut(attempt).expect("external Chat admission was saved").chat_id = Some(started.chat_id().to_owned());
            Ok(())
        }).map_err(|e| after(e.message))?;
    }
    started.ready().await.map_err(|e| after(e.message()))?;
    started.submit_once(&text, || {}).await.map_err(|e| after(e.message()))?;
    Ok(())
}

fn node<'a>(ledger: &'a Ledger, chat_id: &str) -> Result<Option<(&'a Attempt, &'a Plan, &'a NodeOwner)>> {
    let Some(attempt) = ledger.attempts.values().find(|record| record.chat_id.as_deref() == Some(chat_id)) else { return Ok(None); };
    let plan = &ledger.plans[&attempt.plan_id];
    let parent = plan.parent.as_ref().filter(|_| !plan.end_node).ok_or_else(|| denied("external Chat does not have node authority"))?;
    Ok(Some((attempt, plan, parent)))
}
fn node_error(error: Error) -> RunError {
    let value = json!(error);
    match error.code {
        "durable-operation-forbidden" => RunError::Forbidden(value),
        "durable-operation-conflict" => RunError::Conflict(value),
        "durable-operation-invalid" => RunError::Invalid(value),
        _ => RunError::Failed(value),
    }
}
fn context(attempt: &Attempt, plan: &Plan, parent: &NodeOwner) -> Value {
    json!({"runId":parent.call_id,"nodeId":parent.node_id,"executionId":attempt.attempt_id,"autoApproved":plan.auto_approved,
        "approved":attempt.approval.is_some(),"approvalSource":attempt.approval})
}

pub(crate) async fn node_context(state: &AppState, chat_id: &str) -> Option<RunResult> {
    let store = state.pi_durable.workflow.as_ref()?;
    let _membership = match state.authorize_agent(chat_id).await { Ok(token) => token, Err(e) => return Some(Err(RunError::Authentication(e))) };
    match store.access(false, |ledger| Ok(node(ledger, chat_id)?.map(|(attempt, plan, parent)| context(attempt, plan, parent)))) {
        Ok(value) => value.map(|value| Ok(RunOutcome::Value(value))),
        Err(error) => Some(Err(node_error(error))),
    }
}

pub(crate) async fn node_approve(state: &AppState, chat_id: &str, execution_id: &str, source: ApprovalSource) -> Option<RunResult> {
    let store = state.pi_durable.workflow.as_ref()?;
    let membership = match state.authorize_agent(chat_id).await { Ok(token) => token, Err(e) => return Some(Err(RunError::Authentication(e))) };
    let result = store.access(true, |ledger| {
        let Some((attempt, plan, parent)) = node(ledger, chat_id)? else { return Ok(None); };
        if attempt.attempt_id != execution_id { return Err(invalid("approval execution ID does not match this Chat")); }
        if ledger.calls[&parent.call_id].finish.is_some() { return Err(conflict("Map already finished")); }
        let expected = if plan.auto_approved { ApprovalSource::Auto } else { ApprovalSource::Manual };
        if source != expected { return Err(invalid("approval source does not match frozen policy")); }
        let mut value = context(attempt, plan, parent);
        let changed = attempt.approval.is_none();
        value["changed"] = json!(changed);
        value["approved"] = json!(true);
        value["approvalSource"] = json!(source);
        let mut wake = None;
        if changed {
            let attempt = ledger.attempts.get_mut(execution_id).expect("approved execution exists");
            attempt.approval = Some(source);
            let attempt = attempt.clone();
            if let Some(mut report) = ledger.events.values().filter(|event| event.event["attemptId"] == execution_id && event.event["type"] == "report")
                .max_by_key(|event| event.order).map(|event| event.event.clone()) {
                report["report"]["approved"] = json!(true);
                wake = Some(ledger.event(&attempt, 0, report)?);
            }
        }
        Ok(Some((value, wake)))
    });
    drop(membership);
    match result {
        Ok(None) => None,
        Ok(Some((value, wake))) => {
            if let Some(event) = wake { push(state, &event).await; }
            Some(Ok(RunOutcome::Value(value)))
        }
        Err(error) => Some(Err(node_error(error))),
    }
}

pub(super) fn validate_output_ids(rules: &[OutputRule], files: &[ResolvedFile], require_all: bool) -> Result<()> {
    let mut seen = std::collections::BTreeSet::new();
    for file in files {
        if !seen.insert(&file.id) || !rules.iter().any(|rule| rule.id == file.id) { return Err(invalid("output is duplicated or undeclared")); }
        if !Path::new(&file.path).is_absolute() { return Err(invalid("output requires an absolute path")); }
    }
    if require_all && rules.iter().any(|rule| !seen.contains(&rule.id)) { return Err(invalid("required output is missing")); }
    Ok(())
}

pub(super) fn validate_outputs(rules: &[OutputRule], files: &[ResolvedFile], require_all: bool) -> Result<()> {
    validate_output_ids(rules, files, require_all)?;
    for file in files { crate::runs::preflight::check_input_file(&file.path).map_err(invalid)?; }
    Ok(())
}

pub(crate) async fn node_report(state: &AppState, chat_id: &str, body: &str, can_complete: bool, outputs: &[ResolvedFile]) -> Option<RunResult> {
    let store = state.pi_durable.workflow.as_ref()?;
    let membership = match state.authorize_agent(chat_id).await { Ok(token) => token, Err(e) => return Some(Err(RunError::Authentication(e))) };
    let result = store.access(true, |ledger| {
        let Some((attempt, plan, parent)) = node(ledger, chat_id)? else { return Ok(None); };
        if body.trim().is_empty() { return Err(invalid("node report body is empty")); }
        let content = json!({"body":body,"canComplete":can_complete,"outputs":outputs,"approved":attempt.approval.is_some()});
        if let Some(existing) = ledger.events.values().filter(|event| {
            let report = &event.event["report"];
            event.event["attemptId"] == attempt.attempt_id && event.event["type"] == "report"
                && report["body"] == body && report["canComplete"] == can_complete && report["outputs"] == content["outputs"]
        }).max_by_key(|event| event.order) {
            return Ok(Some((existing.clone(), false)));
        }
        validate_outputs(&plan.output_rule, outputs, can_complete)?;
        let report_id = identity()?;
        let report = json!({"type":"report","reportId":report_id,"source":"node","from":{"chatId":chat_id},"report":content,
            "runId":parent.call_id,"nodeId":parent.node_id,"executionId":attempt.attempt_id,"at":now()});
        let attempt = attempt.clone();
        Ok(Some((ledger.event(&attempt, 0, report)?, true)))
    });
    drop(membership);
    match result {
        Ok(None) => None,
        Err(error) => Some(Err(node_error(error))),
        Ok(Some((event, new))) => {
            let delivered = new && push(state, &event).await;
            let report = &event.event["report"];
            Some(Ok(RunOutcome::Value(json!({"saved":true,"report":{
                "id":event.event["reportId"],"type":"report","runId":event.event["runId"],"nodeId":event.event["nodeId"],"executionId":event.event["executionId"],
                "from":event.event["from"],"at":event.event["at"],"body":report["body"],"canComplete":report["canComplete"],"outputs":report["outputs"]
            },"notification":{"status":if delivered { "submitted" } else { "not-attempted" }},
                "guidance":"Report saved; submitted does not mean accepted or presented."}))))
        }
    }
}

pub(crate) fn chief_sender(state: &AppState, chat_id: &str) -> Result<Option<(String, Vec<OutputRule>)>> {
    let Some(store) = state.pi_durable.workflow.as_ref() else { return Ok(None); };
    store.access(false, |ledger| {
        let Some(attempt) = ledger.attempts.values().find(|attempt| attempt.chat_id.as_deref() == Some(chat_id)) else { return Ok(None); };
        let plan = &ledger.plans[&attempt.plan_id];
        Ok((plan.origin == Origin::Chief).then(|| (plan.id.clone(), plan.output_rule.clone())))
    })
}

fn direct_map(store: &Workflow, root: &str, conversation_id: u64) -> Result<(String, Call, Plan)> {
    store.access(false, |ledger| {
        let (id, call) = ledger.calls.iter().find(|(_, call)| call.root == root && call.conversation_id == conversation_id)
            .ok_or_else(|| denied("caller is not a Map manager"))?;
        let plan = &ledger.plans[&call.plan_id];
        if plan.origin != Origin::Chief { return Err(denied("Map manager is not chief-delegated")); }
        Ok((id.clone(), call.clone(), plan.clone()))
    })
}

pub(super) async fn report_chief(state: &AppState, chat: &Chat, conversation_id: u64, confirmation_id: String, mut body: chief_reports::Content) -> Result<Value> {
    let (call_id, call, plan) = direct_map(workflow(state)?, &chat.id, conversation_id)?;
    chief_reports::check_content(&body).map_err(|e| invalid(format!("{e:?}")))?;
    if !body.outputs.is_empty() { return Err(invalid("Map report outputs are taken from the explicit Map finish")); }
    if matches!(body.result, chief_reports::Outcome::Success) {
        let finish = call.finish.ok_or_else(|| conflict("Map must finish before reporting success to chief"))?;
        body.outputs = finish.outputs.into_iter().filter(|file| plan.output_rule.iter().any(|rule| rule.id == file.id)).collect();
        validate_outputs(&plan.output_rule, &body.outputs, true)?;
    }
    let approved = chat.confirmations.ask(state, chat, conversation_id, None, confirmation_id.clone(), "chief-report", "report", "Submit chief report".into(), json!({"report":body})).await?;
    if !approved { return Ok(json!({"saved":false,"approved":false})); }
    if !chat.ready() { return Err(conflict("confirmation runtime no longer active")); }
    let id = format!("{:x}", Sha256::digest(format!("durable-chief-report:{}:{}:{call_id}:{confirmation_id}", chat.id, chat.run_id)));
    let report = chief_reports::Report { id, at: now(), delegation_id: plan.id, from: call_id, body };
    chief_reports::submit_durable(state, report).await.map_err(|e| storage(format!("{e:?}")))
}

pub(super) async fn resend_chief(state: &AppState, chat: &Chat, conversation_id: u64, confirmation_id: String, report_id: String) -> Result<Value> {
    let (call_id, _, plan) = direct_map(workflow(state)?, &chat.id, conversation_id)?;
    let report = chief_reports::find(state, &report_id).map_err(|e| invalid(format!("{e:?}")))?;
    if report.from != call_id || report.delegation_id != plan.id { return Err(denied("caller is not the original report sender")); }
    let approved = chat.confirmations.ask(state, chat, conversation_id, None, confirmation_id.clone(), "chief-report", "resend", "Resend chief report".into(), json!({"reportId":report_id,"report":report})).await?;
    if !approved { return Ok(json!({"saved":true,"approved":false})); }
    if !chat.ready() { return Err(conflict("confirmation runtime no longer active")); }
    let key = format!("{}:{}:{conversation_id}:{confirmation_id}", chat.id, chat.run_id);
    if !workflow(state)?.access(true, |ledger| Ok(ledger.resends.insert(key)))? {
        return Ok(json!({"saved":true,"report":report,"notification":{"status":"not-attempted","reason":"This confirmed resend was already admitted."}}));
    }
    chief_reports::resend_durable(state, report).await.map_err(|e| storage(format!("{e:?}")))
}
