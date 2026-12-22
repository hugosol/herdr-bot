//! Render only explicitly typed definition fields, never user input or reports.
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

use crate::{ServiceListener, config::keys::API_URL};

use anyhow::Context;

#[derive(Debug, Clone, Copy)]
pub enum Field {
    TaskPrompt,
    BotWhen,
    BotDescription,
    BotInputRule,
    BotOutputRule,
    MapDescription,
    NodeInput,
}

impl Field {
    fn name(self) -> &'static str {
        match self {
            Self::TaskPrompt => "Task.prompt",
            Self::BotWhen => "Bot.when",
            Self::BotDescription => "Bot.description",
            Self::BotInputRule => "Bot.input_rule",
            Self::BotOutputRule => "Bot.output_rule",
            Self::MapDescription => "Map.description",
            Self::NodeInput => "node.input",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PromptDictionary {
    values: Arc<BTreeMap<String, Result<String, String>>>,
    service: Arc<ServiceListener>,
}

impl PromptDictionary {
    pub(crate) fn new(values: BTreeMap<String, Result<String, String>>, service: Arc<ServiceListener>) -> Self {
        Self { values: Arc::new(values), service }
    }

    /// Substituted values and escaped placeholders are literal, never rescanned.
    pub fn render<'a>(&self, field: Field, source: &'a str) -> anyhow::Result<Cow<'a, str>> {
        self.render_source(field, source).map(|(rendered, _)| rendered)
    }

    fn render_source<'a>(&self, field: Field, source: &'a str) -> anyhow::Result<(Cow<'a, str>, bool)> {
        let mut rendered = String::new();
        let mut cursor = 0;
        let mut referenced = false;
        for (start, end, escaped) in placeholders(source) {
            if rendered.capacity() == 0 {
                rendered.reserve(source.len());
            }
            rendered.push_str(&source[cursor..start]);
            if escaped {
                rendered.push_str(&source[start + 1..end]);
            } else {
                let key = &source[start + 2..end - 1];
                let value = if key == API_URL {
                    self.service.origin().map_err(|reason| anyhow::anyhow!(
                        "提示词字段 {} 无法读取配置 {key}：{reason}", field.name()))?
                } else {
                    let value = self.values.get(key).with_context(|| format!(
                        "提示词字段 {} 缺少可用的服务配置标量键 {:?}；请检查 GET /api/config，不猜测值。",
                        field.name(), key))?;
                    value.as_ref().map_err(|reason| anyhow::anyhow!(
                        "提示词字段 {} 无法读取配置 {key}：{reason}", field.name()))?
                };
                rendered.push_str(value);
                referenced = true;
            }
            cursor = end;
        }
        if cursor == 0 {
            return Ok((Cow::Borrowed(source), false));
        }
        rendered.push_str(&source[cursor..]);
        Ok((Cow::Owned(rendered), referenced))
    }

    pub(crate) fn task_definition<'a>(&self, task_prompt: &'a str) -> anyhow::Result<(Cow<'a, str>, &str)> {
        let (fixed, referenced) = self.render_source(Field::TaskPrompt, task_prompt)?;
        let instructions = if referenced {
            self.service.bound.get().context("服务未登记已绑定的 HTTP 监听器，无法提供提示词配置地址")?.config_instructions.as_str()
        } else {
            ""
        };
        Ok((fixed, instructions))
    }
}

pub(crate) fn config_instructions(origin: &str) -> String {
    const GUIDANCE: &str = "使用启动时加载的主配置和本机配置条目，不直接读取磁盘配置。直接读取 Task.prompt、Bot.when/description/input_rule/output_rule、Map.description 或 node.input 原始定义时，按条目的 key 查找实际使用的 ${key} 标量值；$${key} 表示字面 ${key}。只扫描原文一次，替换值不递归，不执行表达式或命令。后端合成的正文已完成替换，不再插值。用户 Agent 输入、Run mapInput.runInput、文件地址、报告、输出和任意文件内容不插值。保存定义保留原始占位符；缺少可用标量键或条目值被隐藏时，停止并报告字段和键，不猜测路径或地址。Bot/Map 原始定义中的指南不代表都应自动执行。";
    format!("[Prompt config instructions]\n读取当前 pi-argonauts 服务的 `GET {origin}/api/config`。{GUIDANCE}\n[/Prompt config instructions]")
}

fn placeholders(source: &str) -> impl Iterator<Item = (usize, usize, bool)> + '_ {
    let mut cursor = 0;
    std::iter::from_fn(move || {
        while let Some(offset) = source[cursor..].find('$') {
            let start = cursor + offset;
            let rest = &source[start..];
            let escaped = rest.starts_with("$${");
            let prefix = if escaped { 3 } else if rest.starts_with("${") { 2 } else {
                cursor = start + 1;
                continue;
            };
            let Some(end) = rest[prefix..].find('}') else {
                cursor = source.len();
                return None;
            };
            cursor = start + prefix + end + 1;
            return Some((start, cursor, escaped));
        }
        None
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_once_and_preserves_escaped_keys_and_literal_syntax() {
        let dictionary = PromptDictionary::new(BTreeMap::from([
            ("core.values.repo".into(), Ok("D:/工作/${not-expanded}".into())),
            ("core.values.api".into(), Ok("http://127.0.0.1:4321".into())),
        ]), Arc::default());
        assert_eq!(dictionary.render(Field::TaskPrompt, "${core.values.repo} $${missing} ${core.values.api} $x ${open").unwrap(),
            "D:/工作/${not-expanded} ${missing} http://127.0.0.1:4321 $x ${open");
    }

    #[test]
    fn every_known_field_reports_its_missing_key() {
        let dictionary = PromptDictionary::new(BTreeMap::new(), Arc::default());
        for field in [Field::TaskPrompt, Field::BotWhen, Field::BotDescription, Field::BotInputRule, Field::BotOutputRule, Field::MapDescription, Field::NodeInput] {
            let message = dictionary.render(field, "${unknown}").unwrap_err().to_string();
            assert!(message.contains(field.name()));
            assert!(message.contains("unknown"));
        }
    }
}
