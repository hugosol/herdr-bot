use std::ops::Range;

use anyhow::{Context, Result, anyhow, ensure};
use toml_edit::{Document, DocumentMut, Item};

use super::Edits;

impl Edits {
    pub(super) fn overrides(&mut self, doc: Document<&str>) -> Result<(DocumentMut, Option<String>)> {
        let mut duplicates = Vec::new();
        let paths = convert(&doc, &mut duplicates)?;
        let mut doc = match &paths {
            Some(raw) => raw.parse::<DocumentMut>().map_err(|_| anyhow!("迁移后 TOML 无效，未写入"))?,
            None => doc.into_mut(),
        };
        for parent in duplicates {
            let table = parent.iter().try_fold(doc.as_item_mut(), |item, key| item.get_mut(key.as_str()))
                .and_then(Item::as_table_like_mut).context("找不到本机依赖入口")?;
            let (key, item) = table.get_key_value("path").unwrap();
            self.discard(key, item);
            table.remove("path");
            self.changed = true;
        }
        Ok((doc, paths))
    }
}

// Replace only the leaf token and close the inline table after the original
// string. This keeps even interleaved dotted keys, quoting and comments intact.
fn convert(doc: &Document<&str>, duplicates: &mut Vec<Vec<String>>) -> Result<Option<String>> {
    let Some(environment) = doc.get("environment") else { return Ok(None) };
    let mut replacements = Vec::new();
    for scope in ["core", "features"] {
        if let Some(item) = environment.get(scope) {
            visit(item, &mut vec!["environment", scope], &mut replacements, duplicates)?;
        }
    }
    if replacements.is_empty() { return Ok(None); }
    replacements.sort_unstable_by_key(|(key, _)| key.start);
    let raw = doc.raw();
    let mut output = String::with_capacity(raw.len());
    let mut cursor = 0;
    for (key, end) in replacements {
        output.push_str(&raw[cursor..key.start]);
        output.push_str("executable = { type = \"file\", entry");
        output.push_str(&raw[key.end..end]);
        output.push_str(" }");
        cursor = end;
    }
    output.push_str(&raw[cursor..]);
    Ok(Some(output))
}

fn visit<'a>(
    item: &'a Item,
    path: &mut Vec<&'a str>,
    replacements: &mut Vec<(Range<usize>, usize)>,
    duplicates: &mut Vec<Vec<String>>,
) -> Result<()> {
    let Some(table) = item.as_table_like() else { return Ok(()) };
    if path.len() >= 3 && let Some((key, old)) = table.get_key_value("path") && !old.is_table_like() {
        let entry = old.as_str().context("本机依赖入口 path 必须是字符串")?;
        if let Some(new) = table.get("executable") {
            ensure!(new.as_table_like().is_some_and(|fields| fields.len() == 2)
                && new.get("type").and_then(Item::as_str) == Some("file")
                && new.get("entry").and_then(Item::as_str) == Some(entry),
                "{} 的 path 与 executable 冲突", path.join("."));
            duplicates.push(path.iter().map(|s| (*s).to_owned()).collect());
        } else {
            replacements.push((key.span().context("找不到 path 键")?, old.span().context("找不到 path 值")?.end));
        }
    }
    for (name, child) in table.iter().filter(|(_, v)| v.is_table_like()) {
        path.push(name);
        visit(child, path, replacements, duplicates)?;
        path.pop();
    }
    Ok(())
}
