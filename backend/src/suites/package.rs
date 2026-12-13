use std::{collections::BTreeMap, io, path::Path};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{BrokenSuite, Definition, Native, Suite, SuiteError, SuiteErrorKind, Suites};
use crate::{files::{FileAccess, PublishMode}, tasks::Tasks, zones::browse::is_link_like};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
enum Part {
    #[serde(rename = "mcp.json")] Mcp,
    #[serde(rename = "lsp.json")] Lsp,
    #[serde(rename = "dap.json")] Dap,
    // Publish the required document last. A directory alone is not a Suite.
    #[serde(rename = "suite.json")] Suite,
}

impl Part {
    const ALL: [Self; 4] = [Self::Mcp, Self::Lsp, Self::Dap, Self::Suite];

    fn name(self) -> &'static str {
        match self { Self::Suite => "suite.json", Self::Mcp => "mcp.json", Self::Lsp => "lsp.json", Self::Dap => "dap.json" }
    }

    fn read(self, access: &FileAccess, directory: &Path) -> Result<Option<String>, SuiteError> {
        let path = directory.join(self.name());
        match access.symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && !is_link_like(&meta) => {},
            Ok(_) => return Err(SuiteError::invalid(format!("{} 必须是普通文件。", self.name()))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SuiteError::storage(format!("{}：{e}", path.display()))),
        }
        access.read_to_string(&path).map(Some).map_err(|e| SuiteError::storage(format!("{}：{e}", path.display())))
    }
}

fn valid_id(id: &str) -> Result<(), SuiteError> {
    let reserved = matches!(id.to_ascii_uppercase().as_bytes(), b"CON" | b"AUX" | b"PRN" | b"NUL" | [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']);
    if reserved || id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return Err(SuiteError::invalid("Suite ID 只能包含英文字母、数字、连字符和下划线，不能使用设备保留名。"));
    }
    Ok(())
}

fn definition(text: &str) -> Result<Definition, SuiteError> {
    serde_json::from_str(text).map_err(|e| SuiteError::invalid(format!("suite.json：{e}")))
}

fn native(part: Part, key: &str, text: Option<&String>) -> Result<Option<Value>, SuiteError> {
    let Some(text) = text else { return Ok(None) };
    let value: Value = serde_json::from_str(text).map_err(|e| SuiteError::invalid(format!("{}：{e}", part.name())))?;
    if !value.get(key).and_then(Value::as_object).is_some_and(|map| map.values().all(Value::is_object)) {
        return Err(SuiteError::invalid(format!("{} 的 {key} 必须是由配置对象组成的对象。", part.name())));
    }
    Ok(Some(value))
}

#[derive(Default)]
struct Package(BTreeMap<Part, String>);

impl Package {
    fn read(access: &FileAccess, dir: &Path) -> Result<Self, SuiteError> {
        let mut files = BTreeMap::new();
        for part in Part::ALL.into_iter().rev() {
            match part.read(access, dir)? {
                Some(text) => { files.insert(part, text); }
                None if part == Part::Suite => return Err(SuiteError::not_found()),
                None => {}
            }
        }
        Ok(Self(files))
    }

    fn parse(&self, id: &str) -> Result<Suite, SuiteError> {
        let raw = self.0.get(&Part::Suite).ok_or_else(|| SuiteError::invalid("缺少 suite.json。"))?;
        let suite = Suite {
            id: id.to_owned(),
            definition: definition(raw)?,
            native: Native {
                mcp: native(Part::Mcp, "mcpServers", self.0.get(&Part::Mcp))?,
                lsp: native(Part::Lsp, "servers", self.0.get(&Part::Lsp))?,
                dap: native(Part::Dap, "adapters", self.0.get(&Part::Dap))?,
            },
        };
        suite.validate()?;
        Ok(suite)
    }
}

#[derive(Serialize)]
pub(crate) struct Editor {
    id: String,
    files: BTreeMap<Part, Source>,
}

#[derive(Serialize)]
struct Source { text: String, hash: String }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Edit {
    id: String,
    files: BTreeMap<Part, Change>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    text: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    hash: Option<String>,
}

fn hash(text: &str) -> String { format!("{:x}", Sha256::digest(text.as_bytes())) }

fn check_revision(part: Part, current: Option<&String>, expected: Option<&str>) -> Result<(), SuiteError> {
    if current.map(|text| hash(text)).as_deref() != expected {
        return Err(SuiteError::conflict("suite-conflict", format!("{} 已在外部更改，请重新加载后再保存。", part.name())));
    }
    Ok(())
}

impl Suites {
    fn source(&self, access: &FileAccess, id: &str) -> Result<Package, SuiteError> {
        valid_id(id)?;
        let dir = self.directory.join(id);
        access.check_directory_path(&dir).map_err(SuiteError::storage)?;
        #[cfg(windows)]
        if let Ok(actual) = access.canonicalize(&dir) {
            if actual.file_name() != dir.file_name() { return Err(SuiteError::not_found()); }
        }
        Package::read(access, &dir)
    }

    pub(super) fn load(&self, access: &FileAccess, id: &str) -> Result<Suite, SuiteError> {
        self.source(access, id)?.parse(id)
    }

    pub(super) fn catalog(&self) -> Result<(Vec<Suite>, Vec<BrokenSuite>), SuiteError> {
        self.files.with(std::slice::from_ref(&self.directory), |access| {
            access.check_directory_path(&self.directory).map_err(SuiteError::storage)?;
            let mut entries = match access.read_dir(&self.directory) {
                Ok(entries) => entries,
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((vec![], vec![])),
                Err(e) => return Err(SuiteError::storage(e)),
            };
            entries.sort_by_cached_key(|e| e.file_name());
            let mut suites = Vec::new();
            let mut errors = Vec::new();
            for entry in entries {
                let Ok(id) = entry.file_name().into_string() else { continue };
                if !entry.file_type().is_ok_and(|kind| kind.is_dir()) { continue; }
                let dir = entry.path();
                let result = access.symlink_metadata(&dir).map_err(SuiteError::storage).and_then(|meta| {
                    if is_link_like(&meta) { return Err(SuiteError::invalid("Suite 目录不能是链接。")); }
                    let package = Package::read(access, &dir)?;
                    valid_id(&id)?;
                    package.parse(&id)
                });
                match result {
                    Ok(suite) => suites.push(suite),
                    Err(error) if matches!(error.kind, SuiteErrorKind::NotFound) => {},
                    Err(error) => errors.push(BrokenSuite { id, message: error.message }),
                }
            }
            Ok((suites, errors))
        }).map_err(SuiteError::storage)?
    }

    pub(crate) fn editor(&self, id: String) -> Result<Editor, SuiteError> {
        let package = self.files.with(std::slice::from_ref(&self.directory), |access| self.source(access, &id))
            .map_err(SuiteError::storage)??;
        let files = package.0.into_iter().map(|(part, text)| (part, Source { hash: hash(&text), text })).collect();
        Ok(Editor { id, files })
    }

    pub(crate) fn save(&self, target: Option<&str>, edit: Edit) -> Result<(), SuiteError> {
        let Edit { id, files } = edit;
        valid_id(&id)?;
        if target.is_some_and(|value| value != id) { return Err(SuiteError::invalid("编辑不能更改 Suite ID。")); }
        let dir = self.directory.join(&id);
        self.files.with(std::slice::from_ref(&self.directory), |access| {
            let mut package = if target.is_some() {
                self.source(access, &id)?
            } else {
                access.check_directory_path(&self.directory).map_err(SuiteError::storage)?;
                if access.try_exists(&dir).map_err(SuiteError::storage)? {
                    return Err(SuiteError::conflict("suite-exists", "Suite ID 已存在。"));
                }
                Package::default()
            };
            let previous = package.0.get(&Part::Suite).and_then(|s| definition(s).ok()).map(|d| d.harness());
            let mut changes = Vec::new();
            for (part, change) in files {
                let current = package.0.get(&part);
                check_revision(part, current, change.hash.as_deref())?;
                if part != Part::Suite && change.text.trim().is_empty() {
                    if package.0.remove(&part).is_none() { continue; }
                } else {
                    if current == Some(&change.text) { continue; }
                    package.0.insert(part, change.text);
                }
                changes.push((part, change.hash));
            }
            let suite = package.parse(&id)?;
            if previous.is_some_and(|harness| harness != suite.harness()) {
                return Err(SuiteError::invalid("编辑不能更改 Suite 宿主。"));
            }
            if target.is_none() {
                access.create_dir_all(&self.directory).map_err(SuiteError::storage)?;
                let staging = self.directory.join(format!(".new-{}", crate::chats::new_creation_id()));
                access.create_dir(&staging).map_err(SuiteError::storage)?;
                let publish = || {
                    for (part, text) in &package.0 {
                        access.create(staging.join(part.name()), text.as_bytes())?;
                    }
                    access.rename_directory(&staging, &dir)
                };
                return publish().map_err(|error| match access.remove_dir_all(&staging) {
                    Ok(()) => SuiteError::storage(error),
                    Err(cleanup) => SuiteError::storage(format!("{error}；清理新建目录失败：{cleanup}")),
                });
            }
            let mut published = Vec::new();
            for (part, expected) in changes {
                let path = dir.join(part.name());
                let check = |access: &FileAccess| check_revision(part, part.read(access, &dir)?.as_ref(), expected.as_deref());
                let result = if let Some(text) = package.0.get(&part) {
                    let mode = if expected.is_none() { PublishMode::Create } else { PublishMode::Replace };
                    access.publish_checked(&path, text.as_bytes(), mode, check, SuiteError::storage)
                } else {
                    check(access).and_then(|_| access.remove_file(&path).map_err(SuiteError::storage))
                };
                if let Err(mut error) = result {
                    if !published.is_empty() {
                        error.message.push_str(&format!(" 已保存 {}，请重新加载。", published.join("、")));
                    }
                    return Err(error);
                }
                published.push(part.name());
            }
            Ok(())
        }).map_err(SuiteError::storage)?
    }

    pub(crate) fn delete(&self, id: &str, tasks: &Tasks) -> Result<(), SuiteError> {
        let dir = self.directory.join(id);
        self.files.with(&[self.directory.clone(), tasks.storage_file().to_path_buf()], |access| {
            let package = self.source(access, id)?;
            let tasks = tasks.read(access).map_err(|error| SuiteError::storage(error.message()))?;
            let references: Vec<_> = tasks.iter().filter(|task| task.env.suite.as_deref() == Some(id))
                .map(|task| format!("{}（{}）", task.name, task.id)).collect();
            if !references.is_empty() {
                return Err(SuiteError::conflict("suite-in-use", format!("Suite「{id}」仍被 Task 引用，不能删除：{}。", references.join("、"))));
            }
            for part in package.0.keys() { access.remove_file(dir.join(part.name())).map_err(SuiteError::storage)?; }
            match access.remove_empty_directory(&dir) {
                Ok(()) => Ok(()),
                Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(()),
                Err(e) => Err(SuiteError::storage(e)),
            }
        }).map_err(SuiteError::storage)?
    }

    pub(crate) fn check(&self, id: &str, roots: &crate::paths::Roots) -> Result<Vec<String>, SuiteError> {
        let suite = self.files.with(std::slice::from_ref(&self.directory), |access| self.load(access, id)).map_err(SuiteError::storage)?;
        match suite {
            Ok(suite) => Ok(self.warnings(&suite, roots)),
            Err(error) if matches!(error.kind, SuiteErrorKind::Invalid) => Ok(vec![error.message]),
            Err(error) => Err(error),
        }
    }
}
