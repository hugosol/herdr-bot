//! The host owns file identity and material creation. The native workflow owns each call's bindings.
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use serde::Deserialize;
use serde_json::{Value, json};
use crate::runs::preflight::check_input_path;
use crate::scheduler::{self, bots::script_host::publish_material, maps::{MapVariable, VariableDefault, WorkflowMap}};
use super::{Agent, AppState, Binding, NodeReply, OutputRule, Target, WireError, identity, script};

pub(crate) fn map_definition(map: WorkflowMap, docks: &BTreeMap<String, String>) -> Value {
    let descriptions: BTreeMap<_, _> = map.variables.iter()
        .map(|variable| (variable.id.as_str(), variable.description.as_str())).collect();
    let inputs: Vec<_> = map.inputs.iter().map(|(id, input)| {
        let mut declaration = json!({"id":id, "mode":input.mode, "required":input.required});
        if let Some(description) = descriptions.get(input.variable.as_str()).filter(|text| !text.is_empty()) {
            declaration["description"] = json!(description);
        }
        declaration
    }).collect();
    let input_bindings: BTreeMap<_, _> = map.inputs.into_iter().map(|(id, input)| (id, input.variable)).collect();
    let nodes: BTreeMap<_, _> = map.nodes.into_iter().map(|(id, node)| {
        let node = node.0;
        let dock_bindings = node.dock.fixed().and_then(|key| docks.get_key_value(key))
            .map(|(key, value)| (key.clone(), value.clone())).into_iter().collect();
        let script_policy = (node.auto_approved && !node.auto_close && !node.end_node && node.manager_task_id.is_none())
            .then(|| script::Policy { output_rule: node.outputs.keys().map(|id| OutputRule { id: id.clone() }).collect() });
        let target = Target { bot_id: node.bot_id, title: node.title, dock: node.dock, dock_bindings,
            end_node: node.end_node, skill_args: node.skill_args, manager_task_id: node.manager_task_id, script_policy };
        let approval = if node.auto_approved { "auto" } else { "manual" };
        let mut definition = json!({
            "target":target, "approval":approval, "dependsOn":node.blocked_by,
            "inputBindings":node.inputs, "outputBindings":node.outputs, "outputs":node.outputs.keys().collect::<Vec<_>>()
        });
        if node.end_node { definition["end"] = json!(true); }
        if node.auto_close && !node.end_node { definition["autoClose"] = json!(true); }
        if !node.input_message.is_empty() { definition["request"] = Value::String(node.input_message); }
        (id, definition)
    }).collect();
    json!({
        "limit":1, "variables":map.variables, "inputs":inputs, "inputBindings":input_bindings,
        "outputs":map.outputs.keys().collect::<Vec<_>>(), "outputBindings":map.outputs, "nodes":nodes
    })
}

pub(crate) fn file_identity(path: &str) -> Result<same_file::Handle, String> {
    check_input_path(path)?;
    std::fs::File::open(path).and_then(same_file::Handle::from_file)
        .map_err(|error| format!("文件 {path} 不可读：{error}"))
}

pub(super) fn check_files(files: &[Binding], unique: bool) -> Result<(), WireError> {
    let mut identities = HashMap::new();
    for file in files {
        let unreadable = |error: String| WireError::new("file-unreadable", format!("{}: {error}", file.id));
        if !unique || files.len() == 1 {
            super::check_input_file(&file.path).map_err(unreadable)?;
            continue;
        }
        let key = file_identity(&file.path).map_err(unreadable)?;
        if let Some(other) = identities.insert(key, &file.id) {
            return Err(WireError::new("file-binding-conflict",
                format!("变量 {other} 和 {} 指向同一文件：{}", file.id, file.path)));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Preparation {
    call_id: String,
    dock_id: Option<String>,
    variables: Vec<MapVariable>,
    input_bindings: BTreeMap<String, String>,
    #[serde(default)]
    files: Vec<Binding>,
    #[serde(default)]
    parameters: BTreeMap<String, String>,
}

impl Preparation {
    pub(super) fn is_launch(&self, id: &str) -> bool {
        self.dock_id.is_none() && self.call_id.strip_prefix("scheduler:") == Some(id)
    }

    pub(super) async fn prepare(mut self, state: &AppState, root: &Agent) -> NodeReply {
        let manager = self.dock_id.as_ref().unwrap_or(&root.launch.dock_id).clone();
        let mut roots = BTreeMap::new();
        let directory = match &self.dock_id {
            Some(id) => scheduler::registered_dispatch_root(state, id).await.map_err(WireError::invalid)?,
            None => root.cwd.clone(),
        };
        roots.insert(manager.clone(), directory);
        let inputs = self.provided()?;
        for variable in &self.variables {
            if inputs.contains_key(&variable.id) { continue; }
            if let Some(VariableDefault::File { dock_id: Some(id), .. }) = &variable.default {
                if !roots.contains_key(id) {
                    let path = scheduler::registered_dispatch_root(state, id).await.map_err(WireError::invalid)?;
                    roots.insert(id.to_owned(), path);
                }
            }
        }
        // A nested call ID is local to its durable root and need not be a valid path component.
        let run = if self.is_launch(&root.id) { root.id.clone() } else { identity(&(&root.id, &self.call_id)) };
        tokio::task::spawn_blocking(move || materialize(self.variables, inputs, &manager, &roots, &run))
            .await.map_err(WireError::storage)?.map(|files| json!(files))
    }

    fn provided(&mut self) -> Result<BTreeMap<String, VariableDefault>, WireError> {
        let mut inputs = BTreeMap::new();
        let mut bind = |id: &str, value| {
            let variable = self.input_bindings.get(id).ok_or_else(|| WireError::new("input-undeclared", id))?;
            if inputs.insert(variable.clone(), value).is_some() {
                return Err(WireError::new("input-already-bound", id));
            }
            Ok(())
        };
        for file in self.files.drain(..) {
            bind(&file.id, VariableDefault::File { path: file.path, dock_id: file.dock_id })?;
        }
        for (id, text) in std::mem::take(&mut self.parameters) { bind(&id, VariableDefault::Text { text })?; }
        Ok(inputs)
    }
}

fn materialize(variables: Vec<MapVariable>, mut inputs: BTreeMap<String, VariableDefault>, manager: &str,
    roots: &BTreeMap<String, String>, run: &str) -> Result<Vec<Binding>, WireError> {
    let dock = &roots[manager];
    let directory = Path::new(dock).join(".manager-dock").join(".workflow").join(run);
    let mut bindings = Vec::new();
    for (index, variable) in variables.into_iter().enumerate() {
        let id = variable.id;
        let supplied = inputs.remove(&id);
        let is_default = supplied.is_none();
        let Some(source) = supplied.or(variable.default) else { continue };
        let binding = match source {
            VariableDefault::File { path, dock_id } if is_default => {
                let dock_id = dock_id.unwrap_or_else(|| manager.to_owned());
                let path = crate::docks::browse::checked_file(&roots[&dock_id], &path)
                    .map_err(|error| WireError::new("file-unreadable", error.message()))?;
                Binding { id, path, dock_id: Some(dock_id) }
            }
            VariableDefault::File { path, dock_id } => Binding { id, path, dock_id },
            VariableDefault::Text { text } => {
                let path = publish_material(dock, &directory, &format!("input-{index}.txt"), text.as_bytes())
                    .map_err(WireError::storage)?;
                Binding { id, path, dock_id: Some(manager.to_owned()) }
            }
        };
        bindings.push(binding);
    }
    check_files(&bindings, true)?;
    Ok(bindings)
}
