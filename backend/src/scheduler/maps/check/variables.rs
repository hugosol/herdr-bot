use std::collections::{BTreeMap, btree_map::Entry};
use super::{Issue, MapNode, WorkflowMap, graph};
use super::super::{InputMode, MapInput, VariableDefault, valid_relative_file};

#[derive(Clone, Copy)]
enum Source<'a> {
    Default,
    Input(&'a str, &'a MapInput),
    Node(&'a str, &'a str),
}

impl Source<'_> {
    fn label(self) -> String {
        match self {
            Self::Default => "默认值".into(),
            Self::Input(port, _) => format!("公开输入 {port}"),
            Self::Node(node, port) => format!("节点 {node} 的成果 {port}"),
        }
    }
}

// Each unknown file has a fresh symbolic identity. Passing an actual argument
// substitutes its identity, not its name or the child's preferred input mode.
#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
enum Identity {
    Fresh(usize),
    Fixed(String, String),
    Manager(usize, String),
}

#[derive(Clone)]
struct Origin {
    identity: Identity,
    route: String,
}

#[derive(Default)]
pub(super) struct Files(BTreeMap<String, Origin>);

#[derive(Default)]
struct Variable<'a> {
    default: Option<&'a VariableDefault>,
    source: Option<Source<'a>>,
    invalid: bool,
    consumed: bool,
    origin: Option<Origin>,
}

impl<'a> Variable<'a> {
    fn bind(&mut self, id: &str, source: Source<'a>, issues: &mut Vec<Issue>) {
        match (self.source, source) {
            (None, _) | (Some(Source::Default), Source::Input(..)) => self.source = Some(source),
            (Some(previous), _) => {
                issues.push(Issue::conflict(id, previous.label(), source.label()));
                self.invalid = true;
            }
        }
    }

    fn optional(&self) -> bool {
        !self.invalid && self.default.is_none() && matches!(self.source, Some(Source::Input(_, input)) if !input.required)
    }
}

pub(super) struct Variables<'a>(BTreeMap<&'a str, Variable<'a>>);

impl<'a> Variables<'a> {
    pub(super) fn new(map: &'a WorkflowMap, issues: &mut Vec<Issue>) -> Self {
        let mut vars = BTreeMap::new();
        for var in &map.variables {
            match vars.entry(var.id.as_str()) {
                Entry::Occupied(mut entry) => {
                    let previous: &mut Variable<'a> = entry.get_mut();
                    if !previous.invalid { issues.push(Issue::duplicate(&var.id)); }
                    previous.invalid = true;
                }
                Entry::Vacant(entry) => {
                    entry.insert(Variable { default: var.default.as_ref(),
                        source: var.default.as_ref().map(|_| Source::Default), ..Variable::default() });
                }
            }
        }
        for (port, input) in &map.inputs {
            let id = &input.variable;
            let Some(var) = vars.get_mut(id.as_str()) else {
                issues.push(Issue::undeclared(port, id).input(port));
                continue;
            };
            var.bind(id, Source::Input(port, input), issues);
            if let Some(default) = var.default && !matches!((&input.mode, default),
                (InputMode::File, VariableDefault::File {..}) | (InputMode::Text, VariableDefault::Text {..})) {
                issues.push(Issue::default_invalid(id, "与公开输入方式不符").input(port));
                var.invalid = true;
            }
        }
        for (node_id, node) in &map.nodes {
            for (output, id) in &node.0.outputs {
                if let Some(var) = vars.get_mut(id.as_str()) {
                    var.bind(id, Source::Node(node_id, output), issues);
                    if node.0.end_node { var.invalid = true; }
                } else {
                    issues.push(Issue::undeclared(output, id).node(node_id).output(output));
                }
            }
        }
        for (&id, var) in &mut vars {
            if let Some(VariableDefault::File { path, dock_id }) = var.default
                && (!valid_relative_file(path) || dock_id.as_ref().is_some_and(|dock| dock.trim().is_empty() || dock.trim() != dock)) {
                issues.push(Issue::default_invalid(id, &format!("文件地址 {path} 或 Dock ID 非法")));
                var.invalid = true;
            }
            if !var.invalid && var.source.is_none() {
                issues.push(Issue::missing(id));
                var.invalid = true;
            }
        }
        for (output, id) in &map.outputs {
            if let Some(var) = vars.get_mut(id.as_str()) {
                var.consumed = true;
                if var.optional() { issues.push(Issue::required(id, output, "公开输出").output(output)); }
            } else {
                issues.push(Issue::undeclared(output, id).output(output));
            }
        }
        for (node_id, node) in &map.nodes {
            let node = &node.0;
            let dock = node.dock.input_id();
            if let Some(input) = dock && !node.inputs.contains_key(input) {
                issues.push(Issue::dock(node_id, input));
            }
            let mut ancestors = None;
            for (input, id) in &node.inputs {
                let Some(var) = vars.get_mut(id.as_str()) else {
                    issues.push(Issue::undeclared(input, id).node(node_id).input(input));
                    continue;
                };
                var.consumed = true;
                if var.invalid { continue; }
                if dock == Some(input.as_str()) && var.optional() {
                    issues.push(Issue::required(id, input, "动态 Dock 输入").node(node_id).input(input));
                }
                if let Some(Source::Node(producer, _)) = var.source
                    && !ancestors.get_or_insert_with(|| graph::ancestors(map, node_id)).contains(producer) {
                    issues.push(Issue::producer(node_id, input, id, producer));
                }
            }
        }
        Self(vars)
    }

    pub(super) fn initialize(&mut self, name: &str, dock: Option<&str>, mut passed: Files, serial: &mut usize) {
        let call = *serial;
        for (&id, var) in &mut self.0 {
            if var.invalid { continue; }
            let Some(source) = var.source else { continue; };
            let mut origin = match source {
                Source::Input(port, _) => passed.0.remove(port),
                _ => None,
            }.unwrap_or_else(|| {
                if let Some(VariableDefault::File { path, dock_id }) = var.default {
                    match dock_id.as_deref().or(dock) {
                        Some(dock) => Origin { identity: Identity::Fixed(dock.into(), path.clone()), route: format!("{dock}:{path}") },
                        None => Origin { identity: Identity::Manager(call, path.clone()), route: format!("管理者 Dock:{path}") },
                    }
                } else {
                    *serial += 1;
                    Origin { identity: Identity::Fresh(*serial), route: String::new() }
                }
            });
            if !origin.route.is_empty() { origin.route.push_str(" → "); }
            origin.route.push_str(&format!("{name} 的{} → {id}", source.label()));
            var.origin = Some(origin);
        }
        *serial += 1;
    }

    pub(super) fn arguments(&self, node_id: &str, node: &MapNode, child: &WorkflowMap, name: &str, issues: &mut Vec<Issue>) -> Files {
        let mut files = Files::default();
        for (port, id) in &node.inputs {
            if !child.inputs.contains_key(port) {
                issues.push(Issue::child_input(node_id, name, port, false).variable(id));
            } else if let Some(var) = self.0.get(id.as_str()) && !var.optional() && let Some(origin) = &var.origin {
                files.0.insert(port.clone(), origin.clone());
            }
        }
        for (port, input) in &child.inputs {
            if !input.required { continue; }
            let mut declarations = child.variables.iter().filter(|v| v.id == input.variable);
            let Some(var) = declarations.next() else { continue; };
            if var.default.is_some() || declarations.next().is_some() { continue; }
            match node.inputs.get(port) {
                None => issues.push(Issue::child_input(node_id, name, port, true)),
                Some(id) if self.0.get(id.as_str()).is_some_and(Variable::optional) => {
                    issues.push(Issue::required(id, port, "子 Map 必需输入").node(node_id).input(port));
                }
                _ => {}
            }
        }
        files
    }

    pub(super) fn receive(&mut self, node_id: &str, node: &MapNode, child: &WorkflowMap, name: &str, outputs: &Files, issues: &mut Vec<Issue>) {
        for (port, id) in &node.outputs {
            if !child.outputs.contains_key(port) {
                issues.push(Issue::child_output(node_id, name, port).variable(id));
                if let Some(var) = self.0.get_mut(id.as_str()) { var.invalid = true; }
                continue;
            }
            if let Some(var) = self.0.get_mut(id.as_str()) && !var.invalid && let Some(origin) = outputs.0.get(port) {
                let mut actual = origin.clone();
                actual.route.push_str(&format!(" → 节点 {node_id} 的成果 {port} → {id}"));
                var.origin = Some(actual);
            }
        }
    }

    pub(super) fn finish(&self, issues: &mut Vec<Issue>) {
        let mut files = BTreeMap::new();
        // Index initial bindings first so an alias is attributed to the receiving
        // node, regardless of the lexical order of the two variable IDs.
        let initial = self.0.iter().filter(|(_, var)| !matches!(var.source, Some(Source::Node(..))));
        let received = self.0.iter().filter(|(_, var)| matches!(var.source, Some(Source::Node(..))));
        for (&id, var) in initial.chain(received) {
            if var.invalid { continue; }
            if !var.consumed {
                match var.source {
                    Some(Source::Input(input, rule)) if !rule.required => issues.push(Issue::unused(id, Some(input))),
                    Some(Source::Node(..) | Source::Default) => issues.push(Issue::unused(id, None)),
                    _ => {}
                }
            }
            let Some(origin) = &var.origin else { continue; };
            match files.entry(&origin.identity) {
                Entry::Vacant(entry) => { entry.insert(origin.route.as_str()); }
                Entry::Occupied(entry) => {
                    let mut issue = Issue::alias(id, entry.get(), &origin.route);
                    if let Some(Source::Node(node, output)) = var.source { issue = issue.node(node).output(output); }
                    issues.push(issue);
                }
            }
        }
    }

    pub(super) fn exports(&self, map: &WorkflowMap) -> Files {
        Files(map.outputs.iter().filter_map(|(output, id)| {
            let var = self.0.get(id.as_str())?;
            if var.invalid || var.optional() { return None; }
            Some((output.clone(), var.origin.clone()?))
        }).collect())
    }
}
