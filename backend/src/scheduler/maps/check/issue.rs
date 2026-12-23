use serde::Serialize;
use crate::scheduler::DirectoryError;

#[derive(Debug, Serialize)]
pub(crate) struct CheckResult {
    pub valid: bool,
    pub issues: Vec<Issue>,
}

impl CheckResult {
    pub(super) fn new(mut issues: Vec<Issue>) -> Self {
        issues.sort_unstable_by(|a, b| a.location().cmp(&b.location()));
        Self { valid: !issues.iter().any(|issue| issue.severity == "error"), issues }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Issue {
    pub code: &'static str,
    pub severity: &'static str,
    pub target: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub suggestion: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub variable_id: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub call_chain: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
}

impl Issue {
    fn location(&self) -> impl Ord + '_ {
        (&self.call_chain, &self.node_id, &self.bot_id, &self.task_id, &self.input_id,
            &self.output_id, &self.variable_id, self.code, &self.sources, &self.message)
    }

    pub(crate) fn launch(code: &'static str, target: &'static str, message: impl Into<String>) -> Self {
        Self { code, target, message: message.into(), severity: "error", suggestion: "", file: None,
            node_id: None, bot_id: None, task_id: None, input_id: None, output_id: None, variable_id: None,
            call_chain: Vec::new(), sources: Vec::new() }
    }

    fn error(code: &'static str, target: &'static str, message: String, suggestion: &'static str) -> Self {
        Self { suggestion, ..Self::launch(code, target, message) }
    }

    pub(super) fn node(mut self, node: &str) -> Self {
        self.target = "node";
        self.node_id = Some(node.into());
        self
    }

    pub(super) fn input(mut self, input: &str) -> Self {
        self.input_id = Some(input.into());
        self
    }

    pub(super) fn output(mut self, output: &str) -> Self {
        self.output_id = Some(output.into());
        self
    }

    pub(super) fn variable(mut self, variable: &str) -> Self {
        self.variable_id = Some(variable.into());
        self
    }

    pub(super) fn source(name: &str, error: DirectoryError) -> Self {
        let (code, suggestion) = if error.code == "map-structure-invalid" {
            ("map-structure-invalid", "修正 JSON 格式、字段和形参名，或迁移旧字段。")
        } else {
            ("map-read-failed", "核对定义位置与可访问性。")
        };
        Self::error(code, "map", format!("Map {name}：{}", error.message), suggestion)
    }

    pub(super) fn empty(name: &str) -> Self {
        Self::error("map-empty", "map", format!("Map {name} 没有节点，不能启动。"), "为 Map 添加节点。")
    }

    pub(super) fn target(reason: impl Into<String>) -> Self {
        Self::error("node-target-invalid", "map", reason.into(), "修正 Bot、Task 执行目标和节点职责。")
    }

    pub(super) fn duplicate(id: &str) -> Self {
        Self::error("variable-id-duplicate", "variable", format!("变量 {id} 重复声明。"),
            "每份交接文件只声明一次。").variable(id)
    }

    pub(super) fn undeclared(port: &str, id: &str) -> Self {
        Self::error("variable-undeclared", "map", format!("形参 {port} 引用了未声明的变量 {id}。"),
            "更正变量引用或补充声明。").variable(id)
    }

    pub(super) fn missing(id: &str) -> Self {
        Self::error("variable-source-missing", "variable", format!("变量 {id} 没有初始化来源。"),
            "指定公开输入、默认值或生产节点。").variable(id)
    }

    pub(super) fn conflict(id: &str, first: String, second: String) -> Self {
        let issue = Self::error("variable-source-conflict", "variable",
            format!("变量 {id} 有多个初始化来源：{first}、{second}。"), "只保留一个初始化来源。").variable(id);
        Self { sources: vec![first, second], ..issue }
    }

    pub(super) fn default_invalid(id: &str, reason: &str) -> Self {
        Self::error("variable-default-invalid", "variable", format!("变量 {id} 的默认值无效：{reason}。"),
            "使用匹配输入方式的文本或 Dock 内相对路径。").variable(id)
    }

    pub(super) fn dependency(node: &str, dependency: &str) -> Self {
        let reason = if node == dependency { "自身" } else { "不存在的节点" };
        Self { sources: vec![dependency.into()], ..Self::error("dependency-invalid", "node",
            format!("节点 {node} 的前置依赖引用了{reason} {dependency}。"), "更正前置节点 ID。").node(node) }
    }

    pub(super) fn dependency_cycle(nodes: Vec<String>) -> Self {
        let issue = Self::error("dependency-cycle", "node", format!("节点 {} 构成依赖环。", nodes.join("、")),
            "解除循环依赖。").node(&nodes[0]);
        Self { sources: nodes, ..issue }
    }

    pub(super) fn producer(node: &str, input: &str, variable: &str, producer: &str) -> Self {
        Self { sources: vec![producer.into()], ..Self::error("variable-producer-not-ancestor", "node",
            format!("节点 {node} 的输入 {input} 引用 {variable}，但生产节点 {producer} 不在其前置依赖链中。"),
            "补充前置依赖，或改用已有来源的变量。").node(node).input(input).variable(variable) }
    }

    pub(super) fn required(id: &str, port: &str, usage: &str) -> Self {
        Self::error("variable-required-not-guaranteed", "map",
            format!("{usage} {port} 引用变量 {id}，但该变量来自无默认值的可选输入，不能保证有值。"),
            "添加默认值、改为必填或换用有保证的来源。").variable(id)
    }

    pub(super) fn alias(id: &str, first: &str, second: &str) -> Self {
        Self { sources: vec![first.into(), second.into()], ..Self::error("variable-file-alias", "variable",
            format!("不同变量引用同一文件：{first}；{second}。"), "复用已有变量，移除重复接收。").variable(id) }
    }

    pub(super) fn dock(node: &str, input: &str) -> Self {
        Self::error("node-dock-input-invalid", "node", format!("节点 {node} 的动态 Dock 引用了不存在的本地输入 {input}。"),
            "选择该节点已声明的输入形参。").node(node).input(input)
    }

    pub(super) fn recursion(name: &str) -> Self {
        Self::error("child-map-cycle", "map", format!("Map {name} 在当前调用链中重复出现。"), "解除递归调用。")
    }

    pub(super) fn child_input(node: &str, child: &str, input: &str, missing: bool) -> Self {
        let reason = if missing { "未接通必需输入" } else { "传入了未知输入" };
        Self::error("child-input-mismatch", "node", format!("节点 {node} 调用 {child} 时{reason} {input}。"),
            "按子 Map 公开输入连接。").node(node).input(input)
    }

    pub(super) fn child_output(node: &str, child: &str, output: &str) -> Self {
        Self::error("child-output-unknown", "node", format!("节点 {node} 选择了子 Map {child} 未公开的成果 {output}。"),
            "改选子 Map 的公开名称或移除映射。").node(node).output(output)
    }

    pub(super) fn unused(id: &str, optional: Option<&str>) -> Self {
        let issue = match optional {
            Some(input) => Self::error("optional-input-unused", "map", format!("可选输入 {input} 绑定的变量 {id} 无人使用。"),
                "移除无用的公开输入。").input(input),
            None => Self::error("variable-unused", "variable", format!("内部变量 {id} 没有消费者。"),
                "确认是否仍需交接该文件。"),
        };
        Self { severity: "warning", ..issue.variable(id) }
    }
}
