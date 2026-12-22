//! Agent identities remain required for old executions; scripts have no Agent.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ExecutionTarget {
    Script(ScriptExecution),
    LegacyScript(LegacyScriptExecution),
    Agent(AgentExecution),
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AgentExecution {
    pub task_id: String,
    pub harness: crate::tasks::Harness,
    pub agent: Option<AgentReference>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_run_id: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScriptKind { Typescript }
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LegacyScriptKind { RustScript }
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LegacyScriptExecution {
    pub kind: LegacyScriptKind,
    pub rust_script: String,
    pub lifecycle: Lifecycle,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ScriptExecution {
    pub kind: ScriptKind,
    pub script: String,
    pub lifecycle: Lifecycle,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum Lifecycle {
    Running { #[serde(rename = "startedAt")] started_at: u64 },
    Succeeded { #[serde(rename = "startedAt")] started_at: u64, #[serde(rename = "endedAt")] ended_at: u64 },
    Failed { #[serde(rename = "startedAt")] started_at: u64, #[serde(rename = "endedAt")] ended_at: u64, failure: serde_json::Value },
}
impl NodeExecution {
                pub(super) fn task_id(&self) -> Option<&str> { match &self.target { ExecutionTarget::Agent(agent) => Some(&agent.task_id), _ => None } }
        }
