//! Map definitions and atomic Map/node editing. Consistency checks are explicit.
pub(crate) mod check;
mod definition;

use super::{DirectoryError, DefinitionRevision, JsonObject, edit_error, prepare_directory, read_files, with_definitions, check_map_references};
use crate::files::{FileAccess, PublishMode};
pub(crate) use definition::{InputMode, MapInput, MapNode, MapRulesEdit, MapVariable, NodeDock, VariableDefault, WorkflowMap, named_map};
use definition::{parse_object, valid_name};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, path::{Path, PathBuf}};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeIdentity { id: String }

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OutputRule { pub id: String }
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ResolvedFile { pub id: String, pub path: String }

pub(super) fn map_error(message: impl Into<String>) -> DirectoryError {
    DirectoryError { code: "map-read-failed", message: message.into() }
}

pub(super) fn map_file_path(access: &FileAccess, directory: &Path, name: &str) -> Result<PathBuf, DirectoryError> {
    // A filename is not a path. Reject both platform separators, Windows streams
    // and links, using the same ancestor boundary as the directory listing.
    if name.is_empty() || name.contains(['/', '\\', ':']) ||
        !Path::new(name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("json")) {
        return Err(map_error("Map 读取只接受目录内的 JSON 文件名。"));
    }
    let file = prepare_directory(access, directory)?.join(name);
    let metadata = access.symlink_metadata(&file).map_err(|e| map_error(format!("Map 文件读取失败：{e}")))?;
    if !metadata.is_file() || crate::docks::browse::is_link_like(&metadata) {
        return Err(map_error("Map 文件不能是符号链接、重解析点或目录。"));
    }
    Ok(file)
}

pub(crate) fn read_map_source(access: &FileAccess, directory: &Path, name: &str) -> Result<String, DirectoryError> {
    access.read_to_string(map_file_path(access, directory, name)?)
        .map_err(|e| map_error(format!("Map 文件读取失败：{e}")))
}

pub(crate) fn read_map(access: &FileAccess, directory: &Path, name: &str) -> Result<WorkflowMap, DirectoryError> {
    parse_map(&read_map_source(access, directory, name)?)
}

pub(crate) fn parse_map(source: &str) -> Result<WorkflowMap, DirectoryError> {
    parse_object(source).map(|JsonObject(map)| map)
        .map_err(|error| edit_error("map-structure-invalid", format!("Map 结构无效：{error}")))
}

pub(crate) fn valid_relative_file(path: &str) -> bool {
    !path.is_empty() && !path.contains(['\\', ':', '\0'])
        && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
        && !Path::new(path).is_absolute()
}

pub(crate) async fn get_map(state: crate::AppState, name: String) -> Result<WorkflowMap, DirectoryError> {

    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-read-failed", |access| {
        read_map(access, &state.map_directory, &name).map_err(|mut error| {
            error.message = format!("Map 文件 {name}：{}", error.message);
            error
        })
    })).await {
        Ok(Ok(map)) => Ok(map),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(map_error(format!("Map 文件读取失败：{error}"))),
    }
}

pub(crate) async fn launch_defaults(state: &crate::AppState, name: &str) -> Result<(Option<String>, Option<String>), DirectoryError> {
    let map = get_map(state.clone(), name.to_owned()).await?;
    Ok((map.default_manager_task_id, map.default_dock))
}

pub(crate) async fn edit_map_rules(state: crate::AppState, name: String) -> Result<MapRulesEdit, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-read-failed", |access| {
        let original = read_map_source(access, &state.map_directory, &name)?;
        let map = parse_map(&original)?;
        Ok::<_, DirectoryError>(MapRulesEdit {
            variables: map.variables,
            inputs: map.inputs,
            outputs: map.outputs,
            default_manager_task_id: map.default_manager_task_id,
            default_dock: map.default_dock,
            revision: DefinitionRevision { file: name, original },
        })
    })).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(map_error(error.to_string())),
    }
}

pub(crate) async fn save_map_rules(state: crate::AppState, name: String, draft: MapRulesEdit) -> Result<WorkflowMap, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-write-failed", |access| {
        let check = || -> Result<(), DirectoryError> {
            let current = read_map_source(access, &state.map_directory, &name)?;
            if draft.revision.file != name || draft.revision.original != current {
                return Err(edit_error("map-conflict", "Map 文件已变化；请重新加载后再编辑公开规则。"));
            }
            Ok(())
        };
        check()?;
        let mut map = parse_map(&draft.revision.original)?;
        map.variables = draft.variables;
        map.inputs = draft.inputs;
        map.outputs = draft.outputs;
        map.default_manager_task_id = draft.default_manager_task_id;
        map.default_dock = draft.default_dock;
        let bytes = serde_json::to_vec_pretty(&map).map_err(|error| edit_error("map-write-failed", error.to_string()))?;
        let root = prepare_directory(access, &state.map_directory)?;
        access.publish_checked(&root.join(&name), &bytes, PublishMode::Replace,
            |_| check(), |error| edit_error("map-write-failed", format!("Map 公开规则写入失败：{error}")))?;
        Ok(map)
    })).await {
        Ok(Ok(map)) => Ok(map),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("map-write-failed", error.to_string())),
    }
}

pub(crate) async fn edit_map_title(state: crate::AppState, name: String) -> Result<serde_json::Value, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-read-failed", |access| {
        let original = read_map_source(access, &state.map_directory, &name)?;
        let map = parse_map(&original)?;
        Ok::<_, DirectoryError>(serde_json::json!({"title": map.title, "revision": {"file": name, "original": original}}))
    })).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(map_error(error.to_string())),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapTitleSave {
    title: String,
    revision: DefinitionRevision,
}

pub(crate) async fn save_map_title(state: crate::AppState, name: String, draft: MapTitleSave) -> Result<serde_json::Value, DirectoryError> {
    let title = draft.title.trim().to_owned();
    if title.is_empty() {
        return Err(edit_error("map-title-invalid", "Map 显示名称不能为空。"));
    }
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-write-failed", |access| {
        let check = || -> Result<(), DirectoryError> {
            let current = read_map_source(access, &state.map_directory, &name)?;
            if draft.revision.file != name || draft.revision.original != current {
                return Err(edit_error("map-conflict", "Map 文件已变化；请重新加载后再编辑名称。"));
            }
            Ok(())
        };
        check()?;
        parse_map(&draft.revision.original)?;
        // Preserve every other field exactly as represented, including omitted defaults.
        let mut map: serde_json::Value = serde_json::from_str(&draft.revision.original)
            .map_err(|error| edit_error("map-write-failed", error.to_string()))?;
        map["title"] = serde_json::Value::String(title);
        let bytes = serde_json::to_vec_pretty(&map).map_err(|error| edit_error("map-write-failed", error.to_string()))?;
        let root = prepare_directory(access, &state.map_directory)?;
        access.publish_checked(&root.join(&name), &bytes, PublishMode::Replace,
            |_| check(), |error| edit_error("map-write-failed", format!("Map 名称写入失败：{error}")))?;
        Ok(map)
    })).await {
        Ok(Ok(map)) => Ok(map),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("map-write-failed", error.to_string())),
    }
}

fn deletable_node(map: &WorkflowMap, id: &str) -> Result<(), DirectoryError> {
    let node = map.nodes.get(id).ok_or_else(|| edit_error("node-conflict", "node 已移除或无法识别；请重新加载。"))?;
    // Removing a competing producer can repair a draft. Only guard variables losing their last source.
    let mut lost: BTreeSet<_> = node.0.outputs.values().collect();
    if !lost.is_empty() {
        for input in map.inputs.values() { lost.remove(&input.variable); }
        for variable in &map.variables {
            if variable.default.is_some() { lost.remove(&variable.id); }
        }
        for (other_id, other) in &map.nodes {
            if other_id != id {
                for variable in other.0.outputs.values() { lost.remove(variable); }
            }
        }
    }
    let mut dependents: Vec<_> = map.nodes.iter()
        .filter(|(other_id, node)| other_id.as_str() != id && (node.0.blocked_by.iter().any(|parent| parent == id)
            || node.0.inputs.values().any(|variable| lost.contains(variable))))
        .map(|(id, node)| format!("{}（{id}）", node.0.title)).collect();
    for (output, variable) in &map.outputs {
        if lost.contains(variable) { dependents.push(format!("公开输出 {output}（{variable}）")); }
    }
    if !dependents.is_empty() {
        return Err(edit_error("node-referenced", format!("阻止删除：以下节点或公开输出仍依赖此节点：{}。不会级联删除或清除依赖。", dependents.join("、"))));
    }
    Ok(())
}

pub(crate) async fn check_delete_node(state: crate::AppState, name: String, identity: NodeIdentity) -> Result<serde_json::Value, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "node-write-failed", |access| {
        let original = read_map_source(access, &state.map_directory, &name)?;
        deletable_node(&parse_map(&original)?, &identity.id)?;
        Ok::<_, DirectoryError>(serde_json::json!({ "id": identity.id, "revision": { "file": name, "original": original } }))
    })).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("node-read-failed", error.to_string())),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDelete {
    id: String,
    revision: DefinitionRevision,
}

pub(crate) async fn delete_node(state: crate::AppState, name: String, target: NodeDelete) -> Result<WorkflowMap, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "node-write-failed", |access| {
        let check = || -> Result<WorkflowMap, DirectoryError> {
            let original = read_map_source(access, &state.map_directory, &name)?;
            let map = parse_map(&original)?;
            deletable_node(&map, &target.id)?;
            if target.revision.file != name || target.revision.original != original {
                return Err(edit_error("node-conflict", "Map 文件已变化；请重新加载后再确认删除。"));
            }
            Ok(map)
        };
        let mut map = check()?;
        map.nodes.remove(&target.id);
        let bytes = serde_json::to_vec_pretty(&map).map_err(|e| edit_error("node-write-failed", e.to_string()))?;
        let root = prepare_directory(access, &state.map_directory)?;
        access.publish_checked(&root.join(&name), &bytes, PublishMode::Replace,
            |_| check().map(|_| ()),
            |error| edit_error("node-write-failed", format!("node 删除写入失败：{error}")))?;
        Ok(map)
    })).await {
        Ok(Ok(map)) => Ok(map),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("node-write-failed", error.to_string())),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeSave {
    id: String,
    content: String,
    revision: DefinitionRevision,
    create: bool,
}

pub(crate) async fn new_node(state: crate::AppState, name: String) -> Result<serde_json::Value, DirectoryError> {

    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "node-write-failed", |access| {
        let original = read_map_source(access, &state.map_directory, &name)?;
        parse_map(&original)?;
        let mut example = parse_map(include_str!("../../../../docs/example/maps/trip-readiness.json"))?;
        let content = example.nodes.remove("A").expect("bundled Map example node A");
        Ok::<_, DirectoryError>(serde_json::json!({ "id": "", "content": content, "revision": { "file": name, "original": original }, "create": true }))
    })).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("node-read-failed", error.to_string())),
    }
}

pub(crate) async fn edit_node(state: crate::AppState, name: String, identity: NodeIdentity) -> Result<serde_json::Value, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "node-write-failed", |access| {
        let original = read_map_source(access, &state.map_directory, &name)?;
        let map = parse_map(&original)?;
        let node = map.nodes.get(&identity.id).ok_or_else(|| edit_error("node-conflict", "node 已移除；请重新加载。"))?;
        Ok::<_, DirectoryError>(serde_json::json!({ "id": identity.id, "content": node, "revision": { "file": name, "original": original }, "create": false }))
    })).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("node-read-failed", error.to_string())),
    }
}

pub(crate) async fn save_node(state: crate::AppState, name: String, draft: NodeSave) -> Result<WorkflowMap, DirectoryError> {
    if !valid_name(&draft.id) { return Err(edit_error("node-invalid", "node ID 不能为空或包含首尾空白。")); }
    let node: JsonObject<MapNode> = parse_object(&draft.content)
        .map_err(|error| edit_error("node-invalid", format!("node 内容必须是 JSON 对象，请补齐必需字段、修正类型并移除多余字段：{error}")))?;
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "node-write-failed", |access| {
        let check = || -> Result<(), DirectoryError> {
            let current = read_map_source(access, &state.map_directory, &name)
                .map_err(|error| edit_error("node-conflict", format!("Map 文件已变化或移除：{}；请重新加载。", error.message)))?;
            if draft.revision.file != name || draft.revision.original != current {
                return Err(edit_error("node-conflict", "Map 文件已变化或移除；请重新加载后再编辑。"));
            }
            Ok(())
        };
        check()?;
        let mut map = parse_map(&draft.revision.original)?;
        if draft.create && map.nodes.contains_key(&draft.id) {
            return Err(edit_error("node-conflict", "当前 Map 的 node ID 已存在；请使用不同 ID 或重新加载。"));
        }
        if !draft.create && !map.nodes.contains_key(&draft.id) {
            return Err(edit_error("node-conflict", "node 已移除；请重新加载。"));
        }
        map.nodes.insert(draft.id, node);
        let bytes = serde_json::to_vec_pretty(&map).map_err(|e| edit_error("node-write-failed", e.to_string()))?;
        let root = prepare_directory(access, &state.map_directory)?;
        access.publish_checked(&root.join(&name), &bytes, PublishMode::Replace,
            |_| check(),
            |error| edit_error("node-write-failed", format!("node 写入失败：{error}")))?;
        Ok(map)
    })).await {
        Ok(Ok(map)) => Ok(map),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("node-write-failed", error.to_string())),
    }
}

#[derive(Serialize)]
pub(crate) struct MapCatalog {
    files: Vec<String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    titles: BTreeMap<String, String>,
    groups: BTreeMap<String, String>,
}

fn read_map_catalog(access: &FileAccess, directory: &Path) -> Result<MapCatalog, DirectoryError> {
    let files = read_files(access, directory)?.files;
    let mut titles = BTreeMap::new();
    let mut groups = BTreeMap::new();
    for name in &files {
        if let Ok(map) = read_map(access, directory, name) {
            if !map.title.trim().is_empty() { titles.insert(name.clone(), map.title); }
            if let Some(group) = map.group { groups.insert(name.clone(), group); }
        }
    }
    Ok(MapCatalog { files, titles, groups })
}
pub(crate) async fn delete_map(state: crate::AppState, name: String) -> Result<MapCatalog, DirectoryError> {
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone(), state.bot_directory.clone()], "map-delete-failed", |access| {
        // Broken JSON can still be removed if it is an identifiable Map file.
        let path = map_file_path(access, &state.map_directory, &name)?;
        check_map_references(access, &state.bot_directory, &name)?;
        if !read_files(access, &state.map_directory)?.files.contains(&name) {
            return Err(edit_error("map-delete-failed", "删除只接受列表中的确切 Map 文件名。"));
        }
        access.remove_file(path).map_err(|error| edit_error("map-delete-failed", format!("Map {name} 文件删除失败：{error}")))?;
        read_map_catalog(access, &state.map_directory).map_err(|error| edit_error("map-list-after-delete-failed", format!("Map {name} 已删除，但剩余 Map 列表读取失败：{}", error.message)))
    })).await {
        Ok(result) => result,
        Err(error) => Err(edit_error("map-delete-failed", format!("Map 删除任务失败：{error}；请重新加载确认文件状态。"))),
    }
}

pub(crate) async fn set_map_group(state: crate::AppState, name: String, input: crate::tasks::GroupInput) -> Result<serde_json::Value, DirectoryError> {
    if !crate::tasks::valid_group(input.group.as_deref()) {
        return Err(edit_error("group-invalid", "分组名称不能为空或包含首尾空白。"));
    }
    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-write-failed", |access| {
        let original = read_map_source(access, &state.map_directory, &name)?;
        let mut map = parse_map(&original)?;
        map.group = input.group;
        let bytes = serde_json::to_vec_pretty(&map).map_err(|error| edit_error("map-write-failed", error.to_string()))?;
        let root = prepare_directory(access, &state.map_directory)?;
        access.publish_checked(&root.join(&name), &bytes, PublishMode::Replace, |_| {
            if read_map_source(access, &state.map_directory, &name)? != original {
                return Err(edit_error("map-conflict", "Map 文件已变化；请重新加载。"));
            }
            Ok(())
        }, |error| edit_error("map-write-failed", error.to_string()))?;
        let mut value = serde_json::to_value(map).map_err(|error| edit_error("map-write-failed", error.to_string()))?;
        value["revision"] = serde_json::json!({"file":name,"original":String::from_utf8(bytes).expect("JSON is UTF-8")});
        Ok(value)
    })).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(edit_error("map-write-failed", error.to_string())),
    }
}
pub(crate) async fn list_maps(state: crate::AppState) -> Result<MapCatalog, DirectoryError> {

    match tokio::task::spawn_blocking(move || with_definitions(&[state.map_directory.clone()], "map-directory-read-failed", |access| read_map_catalog(access, &state.map_directory))).await {
        Ok(Ok(files)) => Ok(files),
        Ok(Err(error)) => Err(error),
        Err(error) => Err(DirectoryError { code: "map-directory-read-failed", message: format!("Map 目录读取失败：{error}") }),
    }
}

#[cfg(test)]
mod tests;
