//! Only cwd-relative skill entries are optional at launch.
mod cache;
mod check;

use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use crate::{paths::Roots, tasks::{Harness, TaskError}};
use super::{Definition, Suite, Suites, pi};
use cache::Assembly;

#[derive(Clone, Copy)]
enum Source { Skill, Extension, Prompt }

impl Source {
    fn resolve(self, entry: &str, roots: &Roots, base: &Path, cwd: Option<&Path>) -> Result<Option<PathBuf>> {
        let path = Path::new(entry);
        if matches!(self, Self::Skill) && let Some(("cwd", suffix)) = crate::paths::expression(path)? {
            let Some(cwd) = cwd else { return Ok(None); };
            let path = crate::paths::absolute(Path::new(suffix), cwd)?;
            return Ok(path.try_exists()?.then_some(path));
        }
        roots.resolve(path, base).map(Some)
    }
}

impl Suite {
    fn sources(&self) -> impl Iterator<Item = (Source, &[String])> {
        let prompts = match &self.definition {
            Definition::Pi { prompts, .. } => Some((Source::Prompt, prompts.as_slice())),
            Definition::Omp { .. } => None,
        };
        [(Source::Skill, self.skills()), (Source::Extension, self.extensions())].into_iter().chain(prompts)
    }

    fn assembly_error(&self, error: anyhow::Error) -> TaskError {
        TaskError::InvalidSuite(format!("Suite「{}」资源装配失败：{error:#}", self.id()))
    }
}

impl Suites {
    pub(crate) fn validate_environment(&self, suite: Option<&Suite>, harness: Harness, roots: &Roots) -> Result<(), TaskError> {
        let Some(suite) = suite else { return Ok(()); };
        suite.require_harness(harness)?;
        let base = self.directory.join(suite.id());
        for (source, entries) in suite.sources() {
            for entry in entries {
                source.resolve(entry, roots, &base, None).map_err(|error| suite.assembly_error(error))?;
            }
        }
        for document in suite.documents() {
            for field in document.fields() {
                field.resolve(roots, &base).map_err(|error| suite.assembly_error(error))?;
            }
        }
        Ok(())
    }

    pub(crate) fn prepare_environment(&self, suite: Option<&Suite>, harness: Harness, roots: &Roots, cwd: &Path) -> Result<Vec<String>, TaskError> {
        let Some(suite) = suite else {
            return Ok(if harness == Harness::Pi { pi::default_args() } else { Vec::new() });
        };
        suite.require_harness(harness)?;
        self.assemble(suite, roots, cwd, true).map_err(|error| suite.assembly_error(error))
    }

    /// Resolve the same resources without publishing files or assigning a private launch directory.
    pub(crate) fn review_environment(&self, suite: &Suite, roots: &Roots, cwd: &Path) -> Result<Vec<String>, TaskError> {
        self.assemble(suite, roots, cwd, false).map_err(|error| suite.assembly_error(error))
    }

    fn assemble(&self, suite: &Suite, roots: &Roots, cwd: &Path, publish: bool) -> Result<Vec<String>> {
        let base = self.directory.join(suite.id());
        let mut files = Vec::new();
        match &suite.definition {
            Definition::Pi { codemode, .. } => {
                let mcp = suite.documents().next().map(|doc| doc.resolve(roots, &base)).transpose()?;
                files.push(("pi-suite.json", pi::config(codemode, mcp.as_deref())?));
            }
            Definition::Omp { .. } => {
                for document in suite.documents() {
                    let value = document.resolve(roots, &base)?;
                    files.push((document.file, serde_json::to_string(value.as_ref())?));
                }
            }
        }
        let assembly = Assembly::new(self, suite.id(), files, publish);
        let mut args = Vec::new();
        for (source, entries) in suite.sources() {
            let flag = match source {
                Source::Skill => {
                    args.push("--no-skills".into());
                    "--skill"
                }
                Source::Extension => {
                    if (suite.native.lsp.is_some() || suite.native.dap.is_some()) && let Some(output) = &assembly {
                        args.extend(["--plugin-dir".into(), output.path.to_string_lossy().into_owned()]);
                    }
                    "--extension"
                }
                Source::Prompt => {
                    pi::add_builtins(&mut args);
                    args.push("--no-prompt-templates".into());
                    "--prompt-template"
                }
            };
            let start = args.len();
            args.reserve(2 * entries.len());
            for entry in entries {
                let Some(path) = source.resolve(entry, roots, &base, Some(cwd))
                    .with_context(|| format!("{flag} {entry}"))? else { continue; };
                let path = path.to_string_lossy();
                if matches!(source, Source::Extension) && args[start..].chunks_exact(2).any(|pair| pair[1] == path) {
                    continue;
                }
                args.extend([flag.into(), path.into_owned()]);
            }
        }
        if let Some(output) = assembly {
            if publish {
                output.publish(&self.files).with_context(|| output.path.display().to_string())?;
            }
            if suite.harness() == Harness::Pi {
                args.extend(["--pi-suite-config".into(), output.path.join("pi-suite.json").to_string_lossy().into_owned()]);
            } else if suite.native.mcp.is_some() {
                args.extend(["--extension".into(), output.path.join("mcp").to_string_lossy().into_owned()]);
            }
        }
        Ok(args)
    }
}
