use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use herdr_bot::tasks::Task;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::{config::references, storage::Change};

fn destination(id: &str) -> Option<&'static str> {
    match id {
        "tpl-18e104e3c5eaca34-0" => Some("pi-codemode-pi"),
        "task-18ef0d9e20740580-0" => Some("scrapling-pi"),
        "task-18e318b13b71a8bc-0"
        | "task-18e319d73777fc6c-1"
        | "task-18e31d30fe69a51c-2"
        | "task-18e65aed740825f8-0"
        | "task-18e892cb6456b0d0-0"
        | "task-18e89651aa593290-1"
        | "task-18e95895bb36d00c-0" => Some("codebase-exploration-omp"),
        _ => None,
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    tasks: Vec<Box<RawValue>>,
}

struct Source {
    original: Option<Vec<u8>>,
    document: Document,
    changed: bool,
}

pub(super) fn tasks(files: BTreeMap<PathBuf, Option<Vec<u8>>>, changes: &mut Vec<Change>) -> Result<()> {
    let root = Path::new("meta-data/tasks.json");
    let mut sources = BTreeMap::new();
    let mut ids = HashMap::new();
    let mut moves = Vec::new();
    for (path, original) in files {
        let mut document: Document = match &original {
            Some(raw) => {
                serde_json::from_slice(raw).map_err(|_| anyhow::anyhow!("Task 文件无效：{}", path.display()))?
            }
            None => Document::default(),
        };
        let mut changed = false;
        let mut kept = Vec::new();
        for (index, mut row) in document.tasks.into_iter().enumerate() {
            let task =
                validate_task(row.get()).with_context(|| format!("{} 第 {} 项无效", path.display(), index + 1))?;
            if let Some(previous) = ids.insert(task.id.clone(), path.clone()) {
                anyhow::bail!("Task ID 重复 {}：{}、{}", task.id, previous.display(), path.display());
            }
            if let Cow::Owned(prompt) = references(&task.trigger.prompt) {
                let mut object = object(row.get())?;
                let prompt = serde_json::value::to_raw_value(&prompt)?;
                object.insert("prompt".into(), &prompt);
                row = serde_json::value::to_raw_value(&object)?;
                changed = true;
            }
            if path == root
                && let Some(package) = destination(&task.id)
            {
                println!("Task {} -> {package}/tasks.json", task.id);
                moves.push((package, row));
                changed = true;
            } else {
                kept.push(row);
            }
        }
        document.tasks = kept;
        sources.insert(path, Source { original, document, changed });
    }
    for (package, row) in moves {
        let target = Path::new("meta-data/suites").join(package).join("tasks.json");
        let source = sources.get_mut(&target).with_context(|| format!("缺少目标 Suite：{package}"))?;
        source.document.tasks.push(row);
        source.changed = true;
    }
    for (path, source) in sources {
        if source.changed {
            let mut after = serde_json::to_vec_pretty(&source.document)?;
            after.push(b'\n');
            changes.push(Change { path, before: source.original, after });
        }
    }
    Ok(())
}

fn object(raw: &str) -> Result<BTreeMap<String, &RawValue>> {
    use serde::de::{Deserializer, MapAccess, Visitor};
    struct Unique;
    impl<'de> Visitor<'de> for Unique {
        type Value = BTreeMap<String, &'de RawValue>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("JSON object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut fields = BTreeMap::new();
            while let Some((key, value)) = map.next_entry()? {
                if fields.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate field"));
                }
            }
            Ok(fields)
        }
    }
    let mut parser = serde_json::Deserializer::from_str(raw);
    parser
        .deserialize_map(Unique)
        .and_then(|fields| parser.end().map(|_| fields))
        .map_err(|_| anyhow::anyhow!("JSON 对象无效或字段重复"))
}

fn validate_task(raw: &str) -> Result<Task> {
    // Check the normal format first. Carry extension fields through without re-encoding their values.
    let task = match serde_json::from_str::<Task>(raw) {
        Ok(task) => task,
        Err(_) => {
            let mut fields = object(raw)?;
            fields.retain(|key, _| {
                matches!(
                    key.as_str(),
                    "id" | "name"
                        | "group"
                        | "defaultZone"
                        | "chatName"
                        | "agent"
                        | "taskType"
                        | "model"
                        | "thinking"
                        | "skill"
                        | "prompt"
                        | "suite"
                )
            });
            serde_json::from_slice(&serde_json::to_vec(&fields)?).map_err(|_| anyhow::anyhow!("Task 字段无效"))?
        }
    };
    ensure!(
        !task.id.trim().is_empty()
            && !task.name.trim().is_empty()
            && !task.chat_name.trim().is_empty()
            && !task.chat_name.contains(['\r', '\n'])
            && task.group.as_ref().is_none_or(|s| !s.is_empty() && s.trim() == s),
        "Task 标识、名称、分组或命名规则无效"
    );
    Ok(task)
}

// Only edit strings in consumed fields. Opaque native env, args, URLs and numeric values stay byte-for-byte.
pub(super) fn rewrite(raw: &str, file: &str) -> Result<Option<Vec<u8>>> {
    let mut replacements = Vec::new();
    let fields = object(raw)?;
    let mut visit = |value: &RawValue| -> Result<()> {
        let text: String =
            serde_json::from_str(value.get()).map_err(|_| anyhow::anyhow!("配置引用字段必须为字符串"))?;
        if let Cow::Owned(next) = references(&text) {
            let start = value.get().as_ptr() as usize - raw.as_ptr() as usize;
            replacements.push((start..start + value.get().len(), serde_json::to_string(&next)?));
        }
        Ok(())
    };
    fn strings(text: &str) -> Result<Vec<&RawValue>> {
        serde_json::from_str(text).map_err(|_| anyhow::anyhow!("需要路径数组"))
    }
    match file {
        "suite.json" => {
            serde_json::from_str::<herdr_bot::suites::Definition>(raw)
                .map_err(|_| anyhow::anyhow!("Suite 定义无效"))?;
            for name in ["skills", "extensions", "prompts"] {
                if let Some(array) = fields.get(name) {
                    for item in strings(array.get())? {
                        visit(item)?;
                    }
                }
            }
        }
        "bot" => {
            for name in ["when", "description", "input_rule", "output_rule"] {
                if let Some(value) = fields.get(name) {
                    visit(value)?;
                }
            }
        }
        "map" => {
            if let Some(value) = fields.get("description") {
                visit(value)?;
            }
            if let Some(nodes) = fields.get("nodes") {
                for node in object(nodes.get())?.values() {
                    if let Some(input) = object(node.get())?.get("input") {
                        visit(input)?;
                    }
                }
            }
        }
        native => {
            let key = match native {
                "mcp.json" => "mcpServers",
                "lsp.json" => "servers",
                "dap.json" => "adapters",
                _ => unreachable!(),
            };
            for server in object(fields.get(key).context("缺少原生配置组")?.get())?.values() {
                let server = object(server.get())?;
                if let Some(cmd) = server.get("command")
                    && cmd.get().starts_with('"')
                {
                    visit(cmd)?;
                }
                if native != "dap.json"
                    && let Some(cwd) = server.get("cwd")
                    && cwd.get().starts_with('"')
                {
                    visit(cwd)?;
                }
            }
        }
    }
    if replacements.is_empty() {
        return Ok(None);
    }
    replacements.sort_unstable_by_key(|(range, _)| range.start);
    let mut text = raw.to_owned();
    for (range, value) in replacements.into_iter().rev() {
        text.replace_range(range, &value);
    }
    Ok(Some(text.into_bytes()))
}
