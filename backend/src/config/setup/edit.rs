//! Splice only value spans and new assignments. Reprinting a DocumentMut can
//! reorder interleaved dotted keys and normalize the user's line endings.
use std::{collections::BTreeMap, fmt::Write};

use anyhow::{Context, Result, anyhow};
use toml_edit::{Document, Key};

use super::Change;

fn dotted(path: &[&str]) -> String {
    let mut key = String::new();
    for &name in path {
        if !key.is_empty() {
            key.push('.');
        }
        write!(key, "{}", Key::new(name)).unwrap();
    }
    key
}

pub(super) fn apply(original: &str, changes: &[Change<'_>]) -> Result<String> {
    let raw = original.strip_prefix('\u{feff}').unwrap_or(original);
    let document = Document::parse(raw).map_err(|_| anyhow!("无法定位本机配置的 TOML 键。"))?;
    let newline = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let mut edits = BTreeMap::<usize, (usize, String)>::new();
    let mut sections = BTreeMap::<String, String>::new();
    for change in changes {
        let mut item = document.as_item();
        let mut scope = item;
        let mut depth = 0;
        for (index, &name) in change.path.iter().enumerate() {
            let Some(next) = item.get(name) else { break };
            item = next;
            if item.as_table_like().is_some_and(|table| !table.is_dotted()) {
                scope = item;
                depth = index + 1;
            }
        }
        if change.fill {
            let span = item.span().context("无法定位本机配置占位符。")?;
            edits.insert(span.start, (span.end, change.value.to_string()));
            continue;
        }
        let key = dotted(&change.path[depth..]);
        if let Some(inline) = scope.as_inline_table() {
            let at = inline.span().context("无法定位本机配置内联表。")?.start + 1;
            let (_, text) = edits.entry(at).or_insert_with(|| (at, String::new()));
            if inline.is_empty() && !text.is_empty() {
                text.push_str(", ");
            }
            write!(text, "{key} = {}", change.value)?;
            if !inline.is_empty() {
                text.push_str(", ");
            }
        } else if depth != 0 && scope.as_table().is_some_and(|table| table.is_implicit()) {
            // [a.b] alone implies a. Give it its own header rather than
            // accidentally extending [a.b] or reopening a dotted key.
            let body = sections.entry(dotted(&change.path[..depth])).or_default();
            write!(body, "{key} = {}{newline}", change.value)?;
        } else {
            let at = if depth == 0 {
                0
            } else {
                let end = scope.span().context("无法定位本机配置表头。")?.end;
                raw[end..].find('\n').map_or(raw.len(), |offset| end + offset + 1)
            };
            let (_, text) = edits.entry(at).or_insert_with(|| (at, String::new()));
            if text.is_empty() && at > 0 && !raw[..at].ends_with('\n') {
                text.push_str(newline);
            }
            write!(text, "{key} = {}{newline}", change.value)?;
        }
    }
    let mut result = String::with_capacity(original.len());
    result.push_str(&original[..original.len() - raw.len()]);
    let mut cursor = 0;
    for (start, (end, text)) in edits {
        result.push_str(&raw[cursor..start]);
        result.push_str(&text);
        cursor = end;
    }
    result.push_str(&raw[cursor..]);
    for (header, body) in sections {
        if !result.ends_with('\n') {
            result.push_str(newline);
        }
        write!(result, "[{header}]{newline}{body}")?;
    }
    toml::from_str::<toml::Table>(&result).map_err(|_| anyhow!("补齐后的本机配置格式无效，未写入。"))?;
    Ok(result)
}
