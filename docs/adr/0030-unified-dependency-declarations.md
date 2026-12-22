# 统一依赖声明模型

- 状态：accepted
- 日期：2026-12-21
- 术语：[依赖、关联配置、依赖入口覆盖、启动必需标记](../../GLOSSARY.md#主界面与外部系统)
- 取代 [ADR 0027](0027-distributed-configuration.md) 的配置声明结构、[ADR 0028](0028-environment-checks.md) 的环境依赖身份与入口规则，以及 [ADR 0029](0029-capability-scope-and-startup-requirements.md) 按配置项和程序分别标记 `required` 的做法。

**按依赖声明一次，仍分别检查配置和程序。** 过去 Pi 的数据目录和命令分属两张表，作者必须分别标记启动要求，两处可能不一致。现在依赖键标识 Pi，目录和命令各自保留检查结果。

## 依赖与关联配置

部署根和 Suite 的 `setup.toml` 不再分顶层 `config` 和 `environment`。根可声明 `core` 和 `features`，Suite 只能声明 `features`。例如根声明：

```toml
[core.pi]
required = true
dependencies = ["core.node"]

[core.pi.executable]
type = "command"
command = "pi"
check_params = ["--version"]

[core.pi.config]
core.chat.agents.pi = "/*unset*/"
```

`config` 用 TOML 原生层级写完整配置键，不包 `value`。本机仍填写 `core.chat.agents.pi`。多个 Suite 可以声明同一依赖。每个配置键跨来源只能归属一项依赖，即使值相同也不能另归他项。同一依赖的各来源按原规则合并配置值，冲突时不按读取顺序取胜。

`dependencies` 表示运行关系。Suite 额外需要 Git 时在文件顶层写 `dependencies = ["core.git"]`，根文件没有这份顶层清单。引用配置值不建立运行关系。`core.pi-durable` 自己声明 `core.chat.pi-durable.auth_file` 和 `core.chat.pi-durable.native_workflow.module`。即使前者引用 Pi 目录，pi-durable 也不依赖 Pi CLI。`core.proxy`、`core.streaming`、`core.zone_parent` 各自是独立的纯配置依赖。

## 入口与检查

每项依赖最多有一个 `executable`。不同命令分成不同依赖。`type = "command"` 只配 `command`，`type = "file"` 只配 `entry`。依赖键可以分多级，不推导或限制命令名和文件名。两个 ok-use Suite 可以共用 `features.ok-use.python`，仍用 `${environment.features.ok-use.python}` 引用入口。

本机只在 `config.toml` 的 `environment.<依赖键>.executable` 手动成对替换类型和入口。指定无效时不回退。声明中的 `check_params` 取代 `probe`，接口字段改为 `checkParams`。验证方式、`expect_pattern`、用户确认和执行限制不变。

## 启动与展示

只有根声明的 `core` 依赖可设 `required`，默认 `false`。标记适用于自身入口和全部关联配置，不传给其他依赖。默认标记 Node.js、Pi 和 toolkit，不标记 OMP。Config 仍分别展示配置诊断和依赖清单，只有带程序入口的依赖进入清单。

星号不触发检测，也不决定启动模式。目录未填仍可正常启动。后端仍单独启动 Node.js 并检查所需能力，失败且页面可用时进入仅配置模式。

随产品交付的声明直接更新。用户维护的旧文件按[升级前检查](../usage.md#升级前检查)离线迁移，启动时不兼容旧格式。
