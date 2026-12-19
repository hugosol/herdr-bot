use std::{borrow::Cow, collections::BTreeMap, fmt::Write, ops::Range};

use anyhow::{Context, Result, anyhow, bail};
use toml_edit::{Document, Formatted, Item, Key, Value, visit::Visit};

pub(super) const MOVES: [(&str, &str); 4] = [
    ("core.chat.pi-durable.native_workflow.module", "features.chat.pi-durable.native_workflow.module"),
    ("core.operations.streaming", "features.operations.streaming"),
    ("core.roots.zone_parent", "features.roots.zone_parent"),
    ("core.roots.myhub", "features.roots.myhub"),
];

pub(super) fn references(text: &str) -> Cow<'_, str> {
    let mut output = String::new();
    let mut copied = 0;
    let mut cursor = 0;
    while let Some(offset) = text[cursor..].find("${") {
        let start = cursor + offset;
        let key = start + 2;
        let Some(end) = text[key..].find('}').map(|n| key + n) else { break };
        cursor = end + 1;
        if text[..start].ends_with('$') {
            continue;
        }
        if let Some((_, new)) = MOVES.iter().find(|(old, _)| *old == &text[key..end]) {
            if copied == 0 {
                output.reserve(text.len() + new.len() - (end - key));
            }
            output.push_str(&text[copied..key]);
            output.push_str(new);
            copied = end;
        }
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    output.push_str(&text[copied..]);
    Cow::Owned(output)
}

// A dotted key belongs to its enclosing header or inline table, not the
// intermediate tables synthesized by the parser.
struct Slot<'a> {
    scope: &'a Item,
    key: &'static str,
    value: Option<&'a Formatted<String>>,
}

fn locate<'a>(root: &'a Item, path: &'static str) -> Result<Slot<'a>> {
    let mut slot = Slot { scope: root, key: path, value: None };
    let mut item = root;
    let mut rest = path;
    while let Some((name, tail)) = rest.split_once('.') {
        let Some(child) = item.get(name) else { return Ok(slot) };
        let Some(table) = child.as_table_like() else {
            let prefix = &path[..path.len() - tail.len() - 1];
            bail!("{path} 的父键 {prefix} 必须是表，实际为 {}", child.type_name());
        };
        if !table.is_dotted() {
            slot.scope = child;
            slot.key = tail;
        }
        item = child;
        rest = tail;
    }
    slot.value = match item.get(rest) {
        None => None,
        Some(Item::Value(Value::String(value))) => Some(value),
        Some(other) => bail!("{path} 必须是字符串，实际为 {}", other.type_name()),
    };
    Ok(slot)
}

// Splice the source rather than reprinting a DocumentMut. Reprinting can
// reorder interleaved dotted keys and normalize unrelated line endings.
struct Plan<'a> {
    raw: &'a str,
    newline: &'static str,
    retired: Vec<usize>,
    edits: BTreeMap<(usize, usize), String>,
    sections: BTreeMap<&'static str, String>,
}

impl<'a> Plan<'a> {
    fn expression(&self, value: &Formatted<String>) -> Cow<'a, str> {
        let raw = &self.raw[value.span().expect("parsed string")];
        // Escapes can spell part of a placeholder or the dollar escaping it.
        if raw.starts_with('"') && raw.contains('\\') {
            return match references(value.value()) {
                Cow::Borrowed(_) => Cow::Borrowed(raw),
                Cow::Owned(text) => Cow::Owned(Value::from(text).to_string()),
            };
        }
        references(raw)
    }

    fn insert(&mut self, path: &'static str, slot: Slot<'_>, value: &str) -> Result<()> {
        let key = slot.key;
        if let Some(table) = slot.scope.as_inline_table() {
            let at = table.span().context("无法定位内联表")?.start + 1;
            let text = self.edits.entry((at, at)).or_default();
            if table.is_empty() && !text.is_empty() {
                text.push_str(", ");
            }
            write!(text, "{key} = {value}")?;
            if !table.is_empty() {
                text.push_str(", ");
            }
        } else if key != path && slot.scope.as_table().is_some_and(|table| table.is_implicit()) {
            let header = &path[..path.len() - key.len() - 1];
            let body = self.sections.entry(header).or_default();
            write!(body, "{key} = {value}{}", self.newline)?;
        } else {
            let at = if key == path {
                0
            } else {
                let end = slot.scope.span().context("无法定位配置表头")?.end;
                self.raw[end..].find('\n').map_or(self.raw.len(), |n| end + n + 1)
            };
            let text = self.edits.entry((at, at)).or_default();
            if text.is_empty() && at > 0 && !self.raw[..at].ends_with('\n') {
                text.push_str(self.newline);
            }
            write!(text, "{key} = {value}{}", self.newline)?;
        }
        Ok(())
    }

    fn erase(&mut self, range: Range<usize>) {
        self.edits.insert((range.start, range.end), String::new());
    }

    // Prune only tables emptied by this migration. An empty native_workflow
    // assignment would still request a module from the old namespace.
    fn remove(&mut self, key: &Key, item: &Item, inline: bool) -> Result<bool> {
        if let Some(table) = item.as_table_like() {
            let mut empty = !table.is_empty();
            for (name, child) in table.iter() {
                empty &= self.remove(table.key(name).unwrap(), child, item.is_inline_table())?;
            }
            if !empty {
                return Ok(false);
            }
            if table.is_dotted() || item.as_table().is_some_and(|t| t.is_implicit()) {
                return Ok(true);
            }
        } else if !item.span().is_some_and(|s| self.retired.contains(&s.start)) {
            return Ok(false);
        }

        let span = item.span().context("无法定位待移除的配置")?;
        let mut start = if inline {
            key.leaf_decor().prefix().and_then(|p| p.span()).context("无法定位内联键")?.end
        } else {
            self.raw[..span.start].rfind('\n').map_or(0, |n| n + 1)
        };
        // Remove the braces separately so comments inside a multiline inline
        // table survive even when its last member is removed.
        if item.is_inline_table() {
            self.erase(start..span.start + 1);
            start = span.end - 1;
        }
        let mut end = span.end;
        if inline {
            let suffix = item.as_value().unwrap().decor().suffix().and_then(|s| s.span());
            let comma = suffix.map_or(end, |s| s.end);
            if self.raw[comma..].starts_with(',') {
                self.erase(comma..comma + 1);
            }
        } else {
            let tail = self.raw[end..].trim_start_matches([' ', '\t']);
            if let Some(rest) = tail.strip_prefix("\r\n").or_else(|| tail.strip_prefix('\n')) {
                end = self.raw.len() - rest.len();
            }
        }
        self.erase(start..end);
        Ok(true)
    }

    fn finish(self, bom: &str) -> Result<String> {
        let mut result = String::with_capacity(bom.len() + self.raw.len());
        result.push_str(bom);
        let mut cursor = 0;
        for ((start, end), text) in self.edits {
            result.push_str(&self.raw[cursor..start]);
            result.push_str(&text);
            cursor = end;
        }
        result.push_str(&self.raw[cursor..]);
        for (header, body) in self.sections {
            if !result.ends_with('\n') {
                result.push_str(self.newline);
            }
            write!(result, "[{header}]{}{body}", self.newline)?;
        }
        toml::from_str::<toml::Table>(&result[bom.len()..]).map_err(|_| anyhow!("迁移后的 TOML 无效，未写入"))?;
        Ok(result)
    }
}

impl<'doc> Visit<'doc> for Plan<'_> {
    fn visit_string(&mut self, value: &'doc Formatted<String>) {
        let span = value.span().expect("parsed string");
        if !self.retired.contains(&span.start)
            && let Cow::Owned(text) = self.expression(value)
        {
            self.edits.insert((span.start, span.end), text);
        }
    }
}

pub(super) fn migrate(raw: &str) -> Result<String> {
    let source = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let document = Document::parse(source).map_err(|error| {
        let offset = error.span().map_or(0, |s| s.start);
        anyhow!("配置 TOML 语法无效，字节偏移 {offset}")
    })?;
    let root = document.as_item();
    let mut plan = Plan {
        raw: source,
        newline: if source.contains("\r\n") { "\r\n" } else { "\n" },
        retired: Vec::new(),
        edits: BTreeMap::new(),
        sections: BTreeMap::new(),
    };
    for (old, new) in MOVES {
        let invalid = |err| anyhow!("{old} 与 {new} 迁移失败：{err}");
        let from = locate(root, old).map_err(invalid)?;
        let Some(value) = from.value else { continue };
        let to = locate(root, new).map_err(invalid)?;
        plan.retired.push(value.span().unwrap().start);
        if let Some(existing) = to.value {
            if value.value() != existing.value() {
                let common =
                    value.value().chars().zip(existing.value().chars()).take_while(|(a, b)| a == b).count();
                bail!("配置冲突：{old} 与 {new} 的字符串从第 {} 个字符起不同（值已隐藏）", common + 1);
            }
        } else {
            let expression = plan.expression(value);
            plan.insert(new, to, &expression)?;
        }
    }
    if let Some(api) = locate(root, "core.values.api_url")?.value {
        plan.retired.push(api.span().unwrap().start);
    }
    if !plan.retired.is_empty() {
        let (key, core) = document.as_table().get_key_value("core").unwrap();
        plan.remove(key, core, false)?;
    }
    plan.visit_item(root);
    if plan.edits.is_empty() {
        return Ok(raw.to_owned());
    }
    plan.finish(&raw[..raw.len() - source.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_only_exact_unescaped_tokens() {
        let text = "${core.roots.myhub}/工作 $${core.operations.streaming} ${core.values.api_url} \
                    ${core.roots.myhub.extra} ${core.roots.zone_parent}${core.operations.streaming} \
                    ${core.chat.pi-durable.native_workflow.module} ${cwd} ${unfinished";
        assert_eq!(
            references(text),
            "${features.roots.myhub}/工作 $${core.operations.streaming} ${core.values.api_url} \
             ${core.roots.myhub.extra} ${features.roots.zone_parent}${features.operations.streaming} \
             ${features.chat.pi-durable.native_workflow.module} ${cwd} ${unfinished"
        );
    }

    #[test]
    fn preserves_local_overrides_comments_and_interleaved_dotted_keys() {
        let raw = "\u{feff}# ${core.roots.myhub}\r\ncore.roots.project = '.'\r\n\
                   core.roots.myhub = 'D:/工作' # local\r\nnode = 'node'\r\n\
                   core.roots.zone_parent='${core.roots.myhub}/zones'\r\n\
                   core.roots.data  =  '${core.roots.project}/.data'\r\n\
                   [core.values]\r\napi_url='http://old' # note\r\n\
                   service = '${core.values.api_url}/api'\r\n\
                   [features.suite]\r\nkeep = false";
        let out = migrate(raw).unwrap();
        assert!(out.starts_with("\u{feff}# ${core.roots.myhub}\r\ncore.roots.project = '.'\r\n"));
        assert!(out.contains("# local\r\nnode = 'node'\r\ncore.roots.data  =  '${core.roots.project}/.data'\r\n"));
        assert!(out.contains("# note\r\nservice = '${core.values.api_url}/api'"));
        assert!(!out.contains("http://old"));
        let table = toml::from_str::<toml::Table>(&out).unwrap();
        assert!(table["core"]["roots"].get("myhub").is_none());
        assert!(table["core"]["values"].get("api_url").is_none());
        assert_eq!(table["features"]["roots"]["myhub"].as_str(), Some("D:/工作"));
        assert_eq!(table["features"]["roots"]["zone_parent"].as_str(), Some("${features.roots.myhub}/zones"));
        assert_eq!(migrate(&out).unwrap(), out);
    }

    #[test]
    fn moves_inline_module_without_discarding_siblings_or_reopening_tables() {
        let raw = r#"features = { chat.pi-durable.native_workflow = { mode = 'private' }, roots = {} }
core.roots = { myhub='here', project='.', zone_parent='over there' }
[core.chat.pi-durable]
native_workflow = {module='./local.mjs'} # module
node = "node"
[core.operations]
streaming = '/*unset*/'
"#;
        let out = migrate(raw).unwrap();
        let table = toml::from_str::<toml::Table>(&out).unwrap();
        let durable = &table["core"]["chat"]["pi-durable"];
        assert_eq!(durable["node"].as_str(), Some("node"));
        assert!(durable.get("native_workflow").is_none());
        assert!(out.contains("# module"));
        assert_eq!(table["core"]["roots"]["project"].as_str(), Some("."));
        let features = &table["features"];
        let workflow = &features["chat"]["pi-durable"]["native_workflow"];
        assert_eq!(workflow["module"].as_str(), Some("./local.mjs"));
        assert_eq!(workflow["mode"].as_str(), Some("private"));
        assert_eq!(features["operations"]["streaming"].as_str(), Some("/*unset*/"));
        assert_eq!(features["roots"]["myhub"].as_str(), Some("here"));
        assert_eq!(features["roots"]["zone_parent"].as_str(), Some("over there"));
    }

    #[test]
    fn deduplicates_decoded_values_and_rewrites_only_string_values() {
        let raw = r#"core.roots.myhub = "\u0061" # keep
features.roots.myhub = 'a' # chosen
"${core.roots.myhub}" = ["\u0024{core.roots.myhub}/test", { label = '$${core.roots.myhub}' }]
[[options]]
path='${core.operations.streaming}/tools'
"#;
        let out = migrate(raw).unwrap();
        assert!(out.contains("# keep\nfeatures.roots.myhub = 'a' # chosen"));
        let table = toml::from_str::<toml::Table>(&out).unwrap();
        assert!(!table.contains_key("core"));
        let values = &table["${core.roots.myhub}"];
        assert_eq!(values[0].as_str(), Some("${features.roots.myhub}/test"));
        assert_eq!(values[1]["label"].as_str(), Some("$${core.roots.myhub}"));
        assert_eq!(table["options"][0]["path"].as_str(), Some("${features.operations.streaming}/tools"));
    }

    #[test]
    fn rejects_conflicts_structure_collisions_and_bad_syntax_without_echoing_secrets() {
        for raw in [
            "core.roots.myhub = 'secret-a'\nfeatures.roots.myhub = 'secret-b'",
            "core.roots.myhub = 'secret'\nfeatures.roots = 0",
            "core.roots.myhub = ['secret']",
        ] {
            let message = format!("{:#}", migrate(raw).unwrap_err());
            assert!(message.contains("core.roots.myhub") && message.contains("features.roots.myhub"));
            assert!(!message.contains("secret"));
        }
        let message = format!("{:#}", migrate("core.values.api_url = 'secret").unwrap_err());
        assert!(!message.contains("secret"));
    }

    #[test]
    fn noop_keeps_original_bytes_even_without_a_final_newline() {
        let raw = "\u{feff}# ${core.roots.myhub}\r\n[features.roots]\r\nmyhub  =  '$${core.roots.myhub}'";
        assert_eq!(migrate(raw).unwrap(), raw);
    }
}
