use std::borrow::Cow;

use crate::scheduler::maps::ResolvedFile;

use super::{PromptDictionary, context::{self, ChiefDelegationContext}, roles};

impl PromptDictionary {
    pub(crate) fn task(&self, fixed: &str, input: &str, files: &[ResolvedFile]) -> anyhow::Result<String> {
        self.assemble(fixed, "", files, || Ok(Cow::Borrowed(input)))
    }

    pub(crate) fn chief(&self, fixed: &str, input: &str, files: &[ResolvedFile]) -> anyhow::Result<String> {
        self.assemble(fixed, roles::CHIEF, files, || Ok(Cow::Borrowed(input)))
    }


    pub(crate) fn chief_delegated_task(&self, fixed: &str, facts: &ChiefDelegationContext<'_>, input: &str) -> anyhow::Result<String> {
        self.assemble(fixed, "", &[], || Ok(Cow::Owned(context::chief_delegated_task(facts, input))))
    }

    fn assemble<'a>(
        &self,
        task_prompt: &str,
        role: &str,
        files: &[ResolvedFile],
        input: impl FnOnce() -> anyhow::Result<Cow<'a, str>>,
    ) -> anyhow::Result<String> {
        let (fixed, instructions) = self.task_definition(task_prompt)?;
        let input = input()?;
        let mut materials = String::new();
        if !files.is_empty() {
            context::write_named_files(&mut materials, files);
        }
        Ok(join([fixed.as_ref(), role, &materials, &input, instructions]))
    }
}

fn join(sections: [&str; 5]) -> String {
    let sections = sections.into_iter().filter(|part| !part.is_empty());
    let body_len = sections.clone().map(|part| part.len() + 2).sum::<usize>().saturating_sub(2);
    let mut text = String::with_capacity(body_len);
    let mut sections = sections;
    if let Some(first) = sections.next() {
        text.push_str(first);
        for part in sections {
            text.push_str("\n\n");
            text.push_str(part);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn plain_input_is_submitted_once_without_extra_prefix() {
        assert_eq!(join(["", "", "", "检查登录\n第二行", ""]), "检查登录\n第二行");
    }
}
