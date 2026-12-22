use std::fmt::Write;

use crate::{chief_delegation::Material, scheduler::maps::{OutputRule, ResolvedFile}};

use super::roles;

pub(crate) struct ChiefDelegationContext<'a> {
    pub id: &'a str,
    pub bot_id: &'a str,
    pub chief_agent_id: &'a str,
    pub dock_id: &'a str,
    pub cwd: &'a str,
    pub materials: &'a [Material],
    pub output_rule: &'a [OutputRule],
}

pub(super) fn write_named_files(text: &mut String, files: &[ResolvedFile]) {
    text.push_str("[Named file inputs]\n");
    for file in files {
        writeln!(text, "{}: {}", file.id, file.path).unwrap();
    }
    text.push_str("[/Named file inputs]");
}

fn write_chief_output_rule(text: &mut String, outputs: &[OutputRule]) {
    if !outputs.is_empty() {
        let requirements = serde_json::to_string(outputs).expect("output rule serialization");
        write!(text, "\n\n[Requested file outputs]\n{requirements}\n[/Requested file outputs]").unwrap();
    }
}

pub(super) fn chief_delegated_task(context: &ChiefDelegationContext<'_>, input: &str) -> String {
    let facts = serde_json::json!({
        "delegationId": context.id,
        "botId": context.bot_id,
        "sourceChiefAgentId": context.chief_agent_id,
        "dockId": context.dock_id,
        "cwd": context.cwd,
        "materials": context.materials,
    });
    let mut text = format!("{input}\n\n[Chief delegation]\n{}\n\n{}", roles::CHIEF_DELEGATION, serde_json::to_string_pretty(&facts).expect("context serialization"));
    write_chief_output_rule(&mut text, context.output_rule);
    text
}
