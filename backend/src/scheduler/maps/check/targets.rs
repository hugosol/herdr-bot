use std::path::PathBuf;
use crate::{AppState, files::FileAccess, scheduler::{DirectoryError, bots::{BotCatalog, read_bots}, with_definitions}, tasks::{Harness, Snapshot, TaskError, TaskType}};
use super::{Issue, MapNode, WorkflowMap};

// Catalog reads normally initialize a missing definition directory. A check is read-only.
fn existing<T>(directory: &PathBuf, read: impl FnOnce(&FileAccess) -> Result<T, DirectoryError>) -> Result<T, DirectoryError> {
    with_definitions(std::slice::from_ref(directory), "map-read-failed", |access| {
        access.symlink_metadata(directory).map_err(|error| super::super::map_error(error.to_string()))?;
        read(access)
    })
}

pub(super) fn read(state: &AppState, name: &str) -> Result<WorkflowMap, DirectoryError> {
    existing(&state.map_directory, |access| super::super::read_map(access, &state.map_directory, name))
}

pub(super) struct Definitions<'a> {
    pub(super) state: &'a AppState,
    bots: Result<BotCatalog, DirectoryError>,
    tasks: Result<Snapshot, TaskError>,
}

impl<'a> Definitions<'a> {
    pub(super) fn load(state: &'a AppState) -> Self {
        Self {
            state,
            bots: existing(&state.bot_directory, |access| read_bots(access, &state.bot_directory)),
            tasks: state.tasks.snapshot(),
        }
    }

    fn task(&self, id: &str, role: TaskType, with_args: bool) -> Option<Issue> {
        let task = self.tasks.as_ref().map_err(TaskError::message)
            .and_then(|tasks| tasks.get(id).map_err(|error| error.message()));
        let reason = match task {
            Err(error) => format!("Task {id} 不可用：{error}"),
            Ok(task) if role == TaskType::Manager && (task.task_type != role || task.harness != Harness::PiDurable) =>
                format!("管理者 Task {id} 必须是 pi-durable manager。"),
            Ok(task) if role == TaskType::Normal && (task.task_type != role || task.harness.require_herdr().is_err()) =>
                format!("节点 Task {id} 必须是普通的 Pi 或 OMP Task。"),
            Ok(task) if with_args && task.trigger.skill.as_deref().is_none_or(|skill| skill.trim().is_empty()) =>
                format!("Task {id} 没有初始 Skill，不能指定 skill_args。"),
            Ok(_) => return None,
        };
        Some(Issue { task_id: Some(id.into()), ..Issue::target(reason) })
    }

    pub(super) fn map(&self, name: &str, map: &WorkflowMap, issues: &mut Vec<Issue>) {
        if map.nodes.is_empty() { issues.push(Issue::empty(name)); }
        if let Some(task) = &map.default_manager_task_id {
            issues.extend(self.task(task, TaskType::Manager, false));
        }
        let mut ends = map.nodes.iter().filter(|(_, node)| node.0.end_node);
        if let Some((first, _)) = ends.next() {
            for (id, _) in ends {
                issues.push(Issue::target(format!("Map 只能有一个结束节点，不能同时指定 {first} 和 {id}。")).node(id));
            }
        }
    }

    pub(super) fn node(&self, id: &str, node: &MapNode, issues: &mut Vec<Issue>) -> Option<&str> {
        let mut invalid = |message: String| issues.push(Issue::target(message).node(id));
        if node.end_node && !node.outputs.is_empty() {
            invalid(format!("结束节点 {id} 不能报告成果。"));
        }
        if node.dock.fixed().is_some_and(|dock| dock.trim().is_empty() || dock != dock.trim()) {
            invalid(format!("节点 {id} 的固定 Dock ID 不能为空或含首尾空白。"));
        }
        let catalog = match &self.bots {
            Ok(catalog) => catalog,
            Err(error) => {
                invalid(format!("节点 {id} 无法读取 Bot {}：{}", node.bot_id, error.message));
                return None;
            }
        };
        let Some(bot) = catalog.bots.iter().find(|bot| bot.id == node.bot_id) else {
            let problem = catalog.problems.iter().find(|p| p.bot_id.as_ref() == Some(&node.bot_id))
                .or_else(|| catalog.problems.iter().find(|p| p.bot_id.is_none()));
            let reason = problem.map_or("不存在。", |p| p.message.as_str());
            invalid(format!("节点 {id} 的 Bot {} 无法解析：{reason}", node.bot_id));
            return None;
        };
        if let Some(problem) = catalog.problems.iter().find(|p| p.bot_id.is_none()) {
            invalid(format!("节点 {id} 的 Bot {} 无法确认唯一性：{}", node.bot_id, problem.message));
        }
        if node.end_node && bot.task_id.is_none() {
            invalid(format!("结束节点 {id} 必须使用普通 Task Bot。"));
        }
        if node.skill_args.is_some() && bot.task_id.is_none() {
            invalid(format!("节点 {id} 只能为带初始 Skill 的普通 Task Bot 指定 skill_args。"));
        }
        if let Some(child) = &bot.map_file {
            match node.manager_task_id.as_deref().filter(|task| !task.trim().is_empty()) {
                Some(task) => issues.extend(self.task(task, TaskType::Manager, false).map(|issue| issue.node(id))),
                None => invalid(format!("调用 Map {child} 的节点 {id} 缺少 manager_task_id。")),
            }
            return Some(child);
        }
        if node.manager_task_id.is_some() {
            invalid(format!("节点 {id} 未调用子 Map，不能指定 manager_task_id。"));
        }
        if let Some(script) = &bot.script {
            if !node.auto_approved || node.auto_close {
                invalid(format!("脚本节点 {id} 只允许 auto_approved:true、auto_close:false。"));
            }
            if let Err(error) = crate::runs::scripts::validate_binding(self.state, script) {
                invalid(format!("节点 {id} 的脚本 {script} 无效：{error}"));
            }
        } else if let Some(task) = bot.task_id.as_deref().filter(|task| !task.trim().is_empty()) {
            issues.extend(self.task(task, TaskType::Normal, node.skill_args.is_some()).map(|issue| issue.node(id)));
        } else {
            invalid(format!("节点 {id} 的 Bot {} 尚未绑定执行目标。", node.bot_id));
        }
        None
    }
}
