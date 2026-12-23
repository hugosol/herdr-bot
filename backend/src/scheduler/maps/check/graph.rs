use std::collections::{BTreeMap, BTreeSet};
use super::{Issue, WorkflowMap};

// Postorder visits producers before consumers on every acyclic branch. A second
// walk on reversed edges isolates cycles without blaming nodes blocked by them.
pub(super) fn order<'a>(map: &'a WorkflowMap, issues: &mut Vec<Issue>) -> Vec<&'a str> {
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut visited = BTreeSet::new();
    let mut order = Vec::with_capacity(map.nodes.len());
    let mut stack = Vec::new();
    for root in map.nodes.keys() {
        stack.push((root.as_str(), false));
        while let Some((id, finished)) = stack.pop() {
            if finished {
                order.push(id);
                continue;
            }
            if !visited.insert(id) { continue; }
            stack.push((id, true));
            for parent in &map.nodes[id].0.blocked_by {
                let Some(node) = map.nodes.get(parent).filter(|_| parent != id) else {
                    issues.push(Issue::dependency(id, parent));
                    continue;
                };
                if node.0.end_node {
                    issues.push(Issue::target(format!("结束节点 {parent} 不能有后继节点 {id}。")).node(parent));
                }
                dependents.entry(parent).or_default().push(id);
                stack.push((parent, false));
            }
        }
    }
    let mut pending = Vec::new();
    let mut component = Vec::new();
    for &id in order.iter().rev() {
        if !visited.remove(id) { continue; }
        pending.push(id);
        component.clear();
        while let Some(node) = pending.pop() {
            component.push(node);
            if let Some(next) = dependents.get(node) {
                pending.extend(next.iter().copied().filter(|child| visited.remove(child)));
            }
        }
        if component.len() > 1 {
            component.sort_unstable();
            issues.push(Issue::dependency_cycle(component.iter().map(|id| (*id).to_owned()).collect()));
        }
    }
    order
}

pub(super) fn ancestors<'a>(map: &'a WorkflowMap, id: &str) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut pending = map.nodes[id].0.blocked_by.iter().collect::<Vec<_>>();
    while let Some(parent) = pending.pop() {
        if parent != id && seen.insert(parent.as_str()) && let Some(node) = map.nodes.get(parent) {
            pending.extend(&node.0.blocked_by);
        }
    }
    seen
}
