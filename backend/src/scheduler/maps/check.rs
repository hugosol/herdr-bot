//! Read-only consistency checks over the selected root and current referenced definitions.
mod graph;
mod issue;
mod targets;
mod variables;
#[cfg(test)]
mod tests;

use crate::{AppState, scheduler::DirectoryError};
use super::{MapNode, WorkflowMap};
pub(crate) use issue::{CheckResult, Issue};
use targets::Definitions;
use variables::{Files, Variables};

pub(crate) fn check_source(state: &AppState, name: &str) -> CheckResult {
    match targets::read(state, name) {
        Ok(map) => inspect(state, name, &map),
        Err(error) => invalid_source(name, error),
    }
}

pub(crate) fn invalid_source(name: &str, error: DirectoryError) -> CheckResult {
    let root = Call { name, caller: None };
    CheckResult::new(vec![root.locate(Issue::source(name, error))])
}

pub(crate) fn inspect(state: &AppState, name: &str, map: &WorkflowMap) -> CheckResult {
    let mut check = Inspection::default();
    check.visit(&Definitions::load(state), Call { name, caller: None }, map, None, Files::default());
    CheckResult::new(check.issues)
}

// A recursive edge still has a checkable interface. Use the actual selected
// ancestor, which can be a prepared copy rather than the shared file.
struct Call<'a> {
    name: &'a str,
    caller: Option<(&'a Call<'a>, &'a WorkflowMap, &'a str)>,
}

impl Call<'_> {
    fn ancestor(&self) -> Option<&WorkflowMap> {
        let mut call = self;
        while let Some((parent, definition, _)) = call.caller {
            if parent.name == self.name { return Some(definition); }
            call = parent;
        }
        None
    }

    fn locate(&self, mut issue: Issue) -> Issue {
        issue.file = Some(self.name.into());
        issue.call_chain.push(self.name.into());
        let mut call = self;
        while let Some((parent, _, node)) = call.caller {
            issue.call_chain.push(format!("{}:{node}", parent.name));
            call = parent;
        }
        issue.call_chain.reverse();
        issue
    }
}

#[derive(Default)]
struct Inspection {
    serial: usize,
    issues: Vec<Issue>,
}

impl Inspection {
    fn visit(&mut self, defs: &Definitions<'_>, call: Call<'_>, map: &WorkflowMap, dock: Option<&str>, passed: Files) -> Files {
        let name = call.name;
        let mut issues = Vec::new();
        defs.map(name, map, &mut issues);
        let mut vars = Variables::new(map, &mut issues);
        vars.initialize(name, dock, passed, &mut self.serial);
        for id in graph::order(map, &mut issues) {
            let node = &map.nodes[id].0;
            let Some(child) = defs.node(id, node, &mut issues) else { continue; };
            let nested = Call { name: child, caller: Some((&call, map, id)) };
            if let Some(ancestor) = nested.ancestor() {
                self.issues.push(nested.locate(Issue::recursion(child)));
                vars.arguments(id, node, ancestor, child, &mut issues);
                vars.receive(id, node, ancestor, child, &Files::default(), &mut issues);
                continue;
            }
            match targets::read(defs.state, child) {
                Err(error) => self.issues.push(nested.locate(Issue::source(child, error))),
                Ok(definition) => {
                    let inputs = vars.arguments(id, node, &definition, child, &mut issues);
                    let outputs = self.visit(defs, nested, &definition, node.dock.fixed(), inputs);
                    vars.receive(id, node, &definition, child, &outputs, &mut issues);
                }
            }
        }
        vars.finish(&mut issues);
        for mut issue in issues {
            if let Some(id) = &issue.node_id {
                issue.bot_id = Some(map.nodes[id].0.bot_id.clone());
            }
            self.issues.push(call.locate(issue));
        }
        if call.caller.is_some() { vars.exports(map) } else { Files::default() }
    }
}
