//! Native argv, env, URLs and nested defaults are opaque to Suite path resolution.
use std::{borrow::Cow, path::{Path, PathBuf}};
use anyhow::{Context, Result};
use serde_json::Value;
use crate::{paths::Roots, tasks::Agent};
use super::Suite;

pub(super) const MCP: &str = "mcp/.mcp.json";

pub(super) fn uses_plugin_root(text: &str) -> bool {
    text.contains("${OMP_PLUGIN_ROOT}") || text.contains("${CLAUDE_PLUGIN_ROOT}")
}

pub(super) struct Document<'a> {
    pub file: &'static str,
    group: &'static str,
    value: &'a Value,
    plugin: bool,
}

impl Suite {
    pub(super) fn documents(&self) -> impl Iterator<Item = Document<'_>> {
        [
            (MCP, "mcpServers", &self.native.mcp),
            ("lsp.json", "servers", &self.native.lsp),
            ("dap.json", "adapters", &self.native.dap),
        ].into_iter().filter_map(|(file, group, value)| Some(Document {
            file, group, value: value.as_ref()?, plugin: file == MCP && self.harness() == Agent::Omp,
        }))
    }
}

pub(super) struct Field<'a> {
    pub id: &'a str,
    pub key: &'static str,
    pub text: &'a str,
}

impl Field<'_> {
    pub fn resolve(&self, roots: &Roots, base: &Path) -> Result<PathBuf> {
        let path = Path::new(self.text);
        if self.key == "command" { roots.command(path, base) } else { roots.resolve(path, base) }
    }
}

impl<'a> Document<'a> {
    pub fn fields(&self) -> impl Iterator<Item = Field<'a>> {
        let keys: &[&str] = if self.group == "adapters" { &["command"] } else { &["command", "cwd"] };
        self.value[self.group].as_object().unwrap().iter().flat_map(move |(id, config)| {
            keys.iter().filter_map(move |&key| {
                let text = config.get(key)?.as_str()?;
                if self.plugin && uses_plugin_root(text) { return None; }
                Some(Field { id, key, text })
            })
        })
    }

    pub fn resolve(&self, roots: &Roots, base: &Path) -> Result<Cow<'a, Value>> {
        let mut document = Cow::Borrowed(self.value);
        for field in self.fields() {
            let path = field.resolve(roots, base)
                .with_context(|| format!("{} {}.{}", self.file, field.id, field.key))?;
            let text = path.to_string_lossy();
            if text != field.text {
                document.to_mut()[self.group][field.id][field.key] = Value::String(text.into_owned());
            }
        }
        Ok(document)
    }
}
