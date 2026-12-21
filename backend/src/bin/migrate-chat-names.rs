//! Offline cutover for explicitly selected Task catalogs and Trigger definitions only.
use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fmt,
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use herdr_bot::files::{FileAccess, FileStore, PublishMode};
use serde::de::{Deserializer, Error, MapAccess, Visitor};
use serde_json::value::RawValue;

#[cfg(test)]
#[path = "migrate-chat-names/tests.rs"]
mod tests;

const USAGE: &str = "migrate-chat-names [--apply] [--tasks FILE] [--triggers FILE]\n\
    停服并备份后运行。逐个指定根或 Suite 的 Task 文件、Trigger 定义文件，可重复选项。\n\
    默认只预览；--apply 逐文件替换。不处理历史或运行数据。";

enum Kind {
    Tasks,
    Triggers,
}

fn main() -> Result<()> {
    // FileStore publishes via a new file. Keep private prompts private.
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
            Some("--tasks") => Kind::Tasks,
            Some("--triggers") => Kind::Triggers,
            Some("--apply") => { apply = true; continue; }
            Some("--help" | "-h") => { println!("{USAGE}"); return Ok(0); }
            _ => bail!(USAGE),
        };
        let path = args.next().context(USAGE)?;
        ensure!(!path.to_string_lossy().starts_with("--"), USAGE);
        files.push((kind, PathBuf::from(path)));
    }
    ensure!(!files.is_empty(), USAGE);

    let mut seen = BTreeSet::new();
    let mut changes = Vec::new();
    for (kind, path) in files {
        let change = FileStore.with(std::slice::from_ref(&path), |access| -> Result<_> {
            check_file(access, &path)?;
            ensure!(seen.insert(access.canonicalize(&path)?), "同一文件只能指定一次");
            let original = access.read_to_string(&path)?;
            Ok(migrate(kind, &original)?.map(|text| (original, text)))
        })?.with_context(|| format!("无法迁移 {}", path.display()))?;
        if let Some((original, text)) = change { changes.push((path, original, text)); }
    }

    for (path, _, _) in &changes { println!("待迁移 {}", path.display()); }
    println!("共 {} 个文件需要迁移。", changes.len());
    if apply {
        for (path, original, text) in &changes {
            FileStore.with(std::slice::from_ref(path), |access| {
                access.publish_checked(path, text.as_bytes(), PublishMode::Replace, |current| {
                    check_file(current, path)?;
                    ensure!(current.read(path)? == original.as_bytes(), "文件已变更，请重新预览");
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

// Borrow original JSON slices. A Value round trip could silently merge duplicate
// keys, round Map parameters or reformat unrelated definitions.
struct Object;

impl<'de> Visitor<'de> for Object {
    type Value = BTreeMap<String, &'de RawValue>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON object")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut fields = BTreeMap::new();
        while let Some((key, value)) = map.next_entry()? {
            if fields.insert(key, value).is_some() {
                return Err(M::Error::custom("JSON 对象包含重复字段"));
            }
        }
        Ok(fields)
    }
}

fn object(raw: &RawValue) -> Result<BTreeMap<String, &RawValue>> {
    Ok(serde_json::Deserializer::from_str(raw.get()).deserialize_map(Object)?)
}

fn array(raw: &RawValue) -> Result<Vec<&RawValue>> {
    Ok(serde_json::from_str(raw.get())?)
}

fn snapshot(action: &RawValue) -> Result<Option<&RawValue>> {
    let fields = object(action)?;
    let kind = fields.get("type").context("缺少动作类型")?;
    if serde_json::from_str::<String>(kind.get())? != "call_bot" { return Ok(None); }
    let Some(launch) = fields.get("task_launch") else { return Ok(None); };
    if launch.get() == "null" { return Ok(None); }
    Ok(object(launch)?.get("chatNameRule").copied())
}

fn migrate(kind: Kind, source: &str) -> Result<Option<String>> {
    let raw = serde_json::from_str::<&RawValue>(source.strip_prefix('\u{feff}').unwrap_or(source))?;
    let mut edits = Vec::new();
    match kind {
        Kind::Tasks => {
            let catalog = object(raw)?;
            for task in array(catalog.get("tasks").context("缺少 tasks 数组")?)? {
                if let Some(rule) = object(task)?.get("chatName") {
                    edits.push(member_range(source, rule));
                }
            }
        }
        Kind::Triggers => {
            for definition in array(raw)? {
                let fields = object(definition)?;
                let mut visit = |action| -> Result<()> {
                    if let Some(rule) = snapshot(action)? { edits.push(member_range(source, rule)); }
                    Ok(())
                };
                visit(*fields.get("action").context("缺少 Trigger 主动作")?)?;
                if let Some(fallbacks) = fields.get("fallbacks") {
                    for fallback in array(fallbacks)? {
                        visit(*object(fallback)?.get("action").context("缺少 Trigger 降级动作")?)?;
                    }
                }
            }
        }
    }
    if edits.is_empty() { return Ok(None); }
    // A definition may put fallbacks before action in the original document.
    edits.sort_unstable_by_key(|range| range.start);
    let mut text = String::with_capacity(source.len());
    let mut cursor = 0;
    for range in edits {
        text.push_str(&source[cursor..range.start]);
        cursor = range.end;
    }
    text.push_str(&source[cursor..]);
    Ok(Some(text))
}

// `value` is a borrowed member value in `source`. Both removed names contain
// only letters, so even a Unicode-escaped spelling has no interior quote.
fn member_range(source: &str, value: &RawValue) -> Range<usize> {
    let start = value.get().as_ptr() as usize - source.as_ptr() as usize;
    let end = start + value.get().len();
    let key = source[..start].trim_end().strip_suffix(':').unwrap().trim_end()
        .strip_suffix('"').unwrap().rfind('"').unwrap();
    let before = source[..key].trim_end();
    if let Some(prefix) = before.strip_suffix(',') {
        prefix.len()..end
    } else if let Some(tail) = source[end..].trim_start().strip_prefix(',') {
        key..source.len() - tail.trim_start().len()
    } else {
        key..end
    }
}
