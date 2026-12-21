//! Offline setup and local configuration cutover. Never discover paths or initialize the service.
#[path = "migrate-config/setup.rs"]
mod setup;
#[path = "migrate-config/overrides.rs"]
mod overrides;

use std::{
    collections::BTreeSet,
    ffi::OsString,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use herdr_bot::files::{FileAccess, FileStore, PublishMode};
use serde_json::value::RawValue;
use toml_edit::{
    Decor, Formatted, InlineTable, Item, Key, Table, TableLike, visit_mut::VisitMut,
};

#[cfg(test)]
#[path = "migrate-config/tests.rs"]
mod tests;

const USAGE: &str = "migrate-config [--apply] [--config FILE] [--root-setup FILE] [--suite-setup FILE] [--json FILE]\n\
    停服并备份后运行。逐个指定文件，可重复选项。默认只预览；--apply 逐文件替换。";
const MOVED: [&str; 4] = [
    "chat.pi-durable.native_workflow.module",
    "roots.zone_parent",
    "server.proxy",
    "operations.streaming",
];
const UNSET: &str = "/*unset*/";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Config,
    RootSetup,
    SuiteSetup,
    Json,
}

fn main() -> Result<()> {
    // FileStore publishes via a new file. Don't grant other users access to local config.
    #[cfg(unix)]
    unsafe { libc::umask(0o077); }
    run(std::env::args_os().skip(1))?;
    Ok(())
}

fn run(mut args: impl Iterator<Item = OsString>) -> Result<usize> {
    let mut files = Vec::new();
    let mut apply = false;
    while let Some(flag) = args.next() {
        let kind = match flag.to_str() {
            Some("--config") => Kind::Config,
            Some("--root-setup") => Kind::RootSetup,
            Some("--suite-setup") => Kind::SuiteSetup,
            Some("--json") => Kind::Json,
            Some("--apply") => { apply = true; continue; }
            Some("--help" | "-h") => { println!("{USAGE}"); return Ok(0); }
            _ => bail!(USAGE),
        };
        let path = args.next().context(USAGE)?;
        ensure!(!path.to_string_lossy().starts_with("--"), USAGE);
        files.push((kind, PathBuf::from(path)));
    }
    ensure!(!files.is_empty(), USAGE);

    let mut declarations = setup::Declarations::default();
    let mut seen = BTreeSet::new();
    let mut changes = Vec::new();
    for (kind, path) in &files {
        let change = FileStore.with(std::slice::from_ref(path), |access| -> Result<_> {
            check_file(access, path)?;
            ensure!(seen.insert(access.canonicalize(path)?), "同一文件只能指定一次");
            let original = access.read_to_string(path)?;
            let had_bom = original.as_bytes().starts_with(&[0xef, 0xbb, 0xbf]);
            let source = original.strip_prefix('\u{feff}').unwrap_or(&original);
            let replacement = match kind {
                Kind::Json => migrate_json(source)?,
                _ => migrate_toml(*kind, source, &mut declarations)?,
            };
            Ok(replacement.map(|mut text| {
                if had_bom { text.insert(0, '\u{feff}'); }
                (path, original, text)
            }))
        })?.with_context(|| format!("无法迁移 {}", path.display()))?;
        if let Some(change) = change { changes.push(change); }
    }

    for (path, _, _) in &changes { println!("待迁移 {}", path.display()); }
    println!("共 {} 个文件需要迁移。", changes.len());
    if apply {
        for (path, original, text) in &changes {
            FileStore.with(std::slice::from_ref(*path), |access| {
                access.publish_checked(path, text.as_bytes(), PublishMode::Replace, |current| {
                    check_file(current, path)?;
                    ensure!(current.read(*path)? == original.as_bytes(), "文件已变更，请重新预览");
                    Ok(())
                }, anyhow::Error::from)
            })?.with_context(|| format!("写入 {} 失败，之前已迁移的文件保留", path.display()))?;
            println!("已迁移 {}", path.display());
        }
    }
    Ok(changes.len())
}

fn check_file(access: &FileAccess, path: &Path) -> Result<()> {
    access.check_directory_path(path.parent().context("缺少父目录")?)?;
    let meta = access.symlink_metadata(path)?;
    ensure!(meta.is_file() && !meta.permissions().readonly(), "只接受可写的普通文件");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(meta.file_attributes() & 0x400 == 0, "不能迁移重解析点");
    }
    Ok(())
}

// Prompt fields can contain many expressions. $${...} is literal, not a reference.
fn references(text: &str) -> Option<String> {
    let mut output = String::new();
    let mut cursor = 0;
    for (start, prefix) in text.match_indices("${features.") {
        if text[..start].ends_with('$') { continue; }
        let rest = &text[start + prefix.len()..];
        if !MOVED.iter().any(|key| rest.strip_prefix(*key).is_some_and(|tail| tail.starts_with("}"))) {
            continue;
        }
        output.push_str(&text[cursor..start]);
        output.push_str("${core.");
        cursor = start + prefix.len();
    }
    if cursor == 0 { return None; }
    output.push_str(&text[cursor..]);
    Some(output)
}

fn migrate_json(source: &str) -> Result<Option<String>> {
    // Validate the document, then splice only string values. Do not round numbers,
    // collapse duplicate members, reorder definitions, or change object keys.
    serde_json::from_str::<&RawValue>(source)?;
    let mut output = String::new();
    let mut cursor = 0;
    let mut next = 0;
    while let Some(offset) = source[next..].find('"') {
        let start = next + offset;
        let mut tokens = serde_json::Deserializer::from_str(&source[start..]).into_iter::<&RawValue>();
        let token = tokens.next().context("缺少 JSON 字符串")??.get();
        next = start + token.len();
        if source[next..].trim_start().starts_with(':') || !token.contains(['$', '\\']) { continue; }
        if let Some(text) = references(&serde_json::from_str::<String>(token)?) {
            output.push_str(&source[cursor..start]);
            output.push_str(&serde_json::to_string(&text)?);
            cursor = next;
        }
    }
    if cursor == 0 { return Ok(None); }
    output.push_str(&source[cursor..]);
    Ok(Some(output))
}

#[derive(Default)]
struct Edits {
    changed: bool,
    comments: String,
}

impl VisitMut for Edits {
    fn visit_string_mut(&mut self, value: &mut Formatted<String>) {
        if let Some(text) = references(value.value()) {
            let mut replacement = Formatted::new(text);
            *replacement.decor_mut() = value.decor().clone();
            *value = replacement;
            self.changed = true;
        }
    }
}

fn migrate_toml(kind: Kind, source: &str, declarations: &mut setup::Declarations) -> Result<Option<String>> {
    let mut edits = Edits::default();
    let document = toml_edit::Document::parse(source).map_err(|_| anyhow!("TOML 格式无效"))?;
    let (mut doc, paths) = if kind == Kind::Config {
        edits.overrides(document)?
    } else {
        (document.into_mut(), None)
    };
    edits.visit_document_mut(&mut doc);
    if kind == Kind::Config {
        edits.move_keys(doc.as_item_mut(), kind)?;
    } else {
        edits.setup(&mut doc, kind)?;
    }
    let replacement = if edits.changed {
        let mut output = doc.to_string();
        if !edits.comments.is_empty() {
            if !output.is_empty() && !output.ends_with('\n') { output.push('\n'); }
            output.push_str(&edits.comments);
        }
        if source.contains("\r\n") { output = output.replace("\r\n", "\n").replace('\n', "\r\n"); }
        Some(output)
    } else {
        paths
    };
    if kind != Kind::Config || edits.changed {
        let result = toml::from_str::<toml::Table>(replacement.as_deref().unwrap_or(source))
            .map_err(|_| anyhow!("迁移后 TOML 无效，未写入"))?;
        if kind != Kind::Config { declarations.collect(result, kind)?; }
    }
    Ok(replacement)
}

fn destination<'a>(config: &'a mut Item, parent: &str) -> Result<&'a mut dyn TableLike> {
    let mut item = config;
    for part in std::iter::once("core").chain(parent.split('.')) {
        let inline = item.is_inline_table();
        let table = item.as_table_like_mut().context("目标路径与已有值冲突")?;
        let dotted = table.is_dotted();
        item = table.entry(part).or_insert_with(|| {
            if inline { return Item::Value(InlineTable::new().into()); }
            let mut child = Table::new();
            child.set_implicit(true);
            child.set_dotted(dotted);
            Item::Table(child)
        });
    }
    item.as_table_like_mut().context("目标路径与已有值冲突")
}

fn declared(item: &Item, kind: Kind) -> Result<&Item> {
    if kind != Kind::Config && let Some(fields) = item.as_table_like() {
        ensure!(fields.iter().all(|(name, _)| matches!(name, "required" | "value")), "配置声明结构冲突");
        ensure!(fields.get("required").is_none_or(|v| v.as_bool() == Some(false)), "迁移项不能是启动必需项");
        return fields.get("value").context("配置声明缺少 value");
    }
    ensure!(!item.is_table_like() && item.is_value(), "配置键与表冲突");
    Ok(item)
}

fn equal(left: &Item, right: &Item) -> Result<bool> {
    let parse = |item: &Item| toml::from_str::<toml::Table>(&format!("x = {item}"))
        .map_err(|_| anyhow!("无法比较新旧值"));
    Ok(parse(left)? == parse(right)?)
}

impl Edits {
    // Keep comments even when two assignments coalesce or a Suite drops a declaration.
    fn retain_comments(&mut self, decor: &Decor) {
        for raw in [decor.prefix(), decor.suffix()].into_iter().flatten() {
            if let Some(text) = raw.as_str().filter(|s| s.contains('#')) {
                self.comments.push_str(text.trim_end());
                self.comments.push('\n');
            }
        }
    }

    fn discard(&mut self, key: &Key, item: &Item) {
        self.retain_comments(key.leaf_decor());
        if let Some(value) = item.as_value() { self.retain_comments(value.decor()); }
    }

    fn move_keys(&mut self, config: &mut Item, kind: Kind) -> Result<()> {
        for path in MOVED {
            let (parent, name) = path.rsplit_once('.').unwrap();
            let Some(old) = std::iter::once("features").chain(parent.split("."))
                .try_fold(&mut *config, |item, part| item.get_mut(part)) else { continue; };
            let Some(table) = old.as_table_like_mut() else { continue; };
            let Some((key, value)) = table.get_key_value(name) else { continue; };
            if value.is_table_like() && (kind == Kind::Config || value.get("value").is_none()) { continue; }
            let key = key.clone();
            let value = table.remove(name).unwrap();
            let source = declared(&value, kind)?;
            if let Some(table) = old.as_table_mut().filter(|t| t.is_empty()) {
                if kind == Kind::Config { self.retain_comments(table.decor()); }
                table.set_implicit(true);
            }
            self.changed = true;
            if kind == Kind::SuiteSetup {
                ensure!(source.as_str() == Some(UNSET), "Suite 的 features.{path} 有实际值，请先手动核对");
                self.discard(&key, &value);
                continue;
            }
            let target = destination(config, parent).with_context(|| format!("core.{path}"))?;
            if let Some((existing_key, existing)) = target.get_key_value(name) {
                let actual = declared(existing, kind)?;
                if source.as_str() == Some(UNSET) || equal(source, actual)? {
                    self.discard(&key, &value);
                    continue;
                }
                ensure!(actual.as_str() == Some(UNSET), "features.{path} 与 core.{path} 的实际值冲突");
                self.discard(existing_key, existing);
                target.remove(name);
            }
            target.entry_format(&key).or_insert(value);
        }
        Ok(())
    }

}
