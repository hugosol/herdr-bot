# 按能力区分 core 和 features，单独判断启动必需项

- 状态：accepted（[ADR 0030](0030-unified-dependency-declarations.md) 将 `required` 统一归到依赖上，并调整 `dependencies` 的位置。下文声明示例保留历史格式，当前默认不再标记 OMP。能力分类和实际启动条件不变。）
- 日期：2026-12-21
- 术语：[内置能力、扩展能力、启动必需项、依赖声明来源](../../GLOSSARY.md#主界面与外部系统)
- 取代 [ADR 0027](0027-distributed-configuration.md) 以核心配置是否完整决定启动模式的规则，补充 [ADR 0028](0028-environment-checks.md) 的环境依赖分类依据。

**`core` 和 `features` 说明一项配置或环境依赖服务于哪类能力。启动必需标记表达声明者的要求，实际初始化结果决定启动模式。** 如果把两者等同，用户即使不用原生编排，也得先配置工作流模块才能使用普通对话。

## 谁能添加这项能力

判断用户能否只通过添加 Suite 引入这项能力，而无需修改 herdr-bot 源码。Suite 能引用已有能力，不代表它能提供这项能力。

- `core` 是 herdr-bot 自身提供的内置能力。Herdr App 托管需要配套的 `hc`，即使 Direct 不用它，`hc` 仍是核心环境依赖。pi-durable 的配置和环境依赖也属于 `core`。
- `features` 是用户可以通过 Suite 添加的扩展能力。即使大多数 Suite 都使用 `codebase-memory-mcp`，它仍属于 `features`。

只有 herdr-bot 可以声明 `core`。Suite 可以直接引用，不能更改其验证方式或增加服务的启动条件。核心配置不得依赖功能配置。herdr-bot 和 Suite 都可以声明 `features`，所以声明来源不能代替能力分类。

## 什么会阻止正常启动

先将下列四项内置能力的配置迁入 `core`，再取消按 `core` 或 `features` 判断能否正常启动的规则。两项调整一同交付。分类只决定能力归属和声明权限，不决定配置错误是否阻止启动。引用这些配置的操作和 Task 固定扩展也遵循同一原则。

**首次启动不再要求先填三个目录。** `core.chat.toolkit`、`core.chat.agents.pi` 和 `core.chat.agents.omp` 缺任一项或全部未填时，只要其余初始化成功，服务就进入正常模式。不另设目录必填清单，也不因固定扩展入口或派生的 `auth_file` 引用了未填目录而阻止启动。Config 保留待填和引用诊断。使用受影响的能力时，指出缺失的配置键，不影响无关操作。

本机配置文件不可读或 TOML 语法损坏时，沿用现有的仅配置模式。Rust 后端继续单独处理 Node.js。找不到 Node.js、无法启动它或缺少所需的原生 TypeScript 支持时，只要能提供 Config 页面，就进入仅配置模式。删除 `required` 标记不会绕过这些检查。未填写新建 Zone 的父目录仍不影响浏览已登记的 Zone。

`required` 本次只向 Config 提供展示信息。它不改变启动模式，不触发入口查找或 `probe`，也不把声明自动列入「阻止正常启动」。例如，给 Git 加上标记不会让服务在启动时检查 Git。用户点击「检查依赖」所得的结果也不改变启动模式。

## 在原声明上标记启动必需项

部署根的 `setup.toml` 在每项声明上用布尔属性 `required` 表示是否为启动必需项，省略时为 `false`。不另列一份必需项清单。只有 `core` 可以声明 `required = true`。Suite 或 `features` 试图增加启动必需项时报告声明错误，不改变启动条件。

配置可直接写值，也可用 `value` 和 `required` 写成内联表。环境依赖在原表中增加 `required`。

```toml
[config.core.chat]
toolkit = { value = "/*unset*/", required = true }

[config.core.chat.agents]
pi = { value = "/*unset*/", required = true }
omp = { value = "/*unset*/", required = true }

[config.core.chat.pi-durable]
auth_file = "${core.chat.agents.pi}/auth.json"

[environment.core.node]
required = true
probe = ["--version"]
expect_pattern = '^v\d+\.\d+\.\d+'
```

`required` 只属于声明。本机 `config.toml` 仍直接保存配置值，不生成 `toolkit.value` 或 `toolkit.required`。一项依赖需要另一项依赖，不代表它们都必须在服务启动时就绪。例如 Pi 依赖 Node.js，但仅使用网页时不需要安装 Pi。

## 区分依赖关系和启动标记

[ADR 0028](0028-environment-checks.md) 中的 `requires` 统一改名为 `dependencies`。根声明中的 `environment.core.pi.dependencies = ["core.node"]` 表示 Pi 依赖 Node.js。Suite 的 `environment.dependencies = ["core.git"]` 表示该 Suite 额外需要 Git。这些关系既不设置也不传递 `required`。

迁移时同时更新根声明、Suite 声明及其使用方，不保留旧字段别名。

## 一次性迁移配置键

已有部署按[升级前检查](../usage.md#升级前检查)离线迁移。新部署按[本机填写说明](../../setup.md)填写。

| 迁移前 | 迁移后 | 使用场景 |
| --- | --- | --- |
| `features.chat.pi-durable.native_workflow.module` | `core.chat.pi-durable.native_workflow.module` | 原生 chief 和 Map 编排 |
| `features.roots.zone_parent` | `core.roots.zone_parent` | 新建 Zone |
| `features.server.proxy` | `core.server.proxy` | 使用代理 |
| `features.operations.streaming` | `core.operations.streaming` | 固定的 streaming 启停操作 |

这四项都不是启动必需项。streaming 目前依赖内置操作，只有改为用户能通过 Suite 自行添加的能力后才归入 `features`。

停服后一次性迁移本机配置、声明和所有引用，保留本机值。只移动表中列出的键，不整体重命名父表。若新旧键已有不同的实际值，先核对，不覆盖。`scrapling-pi` 删除重复的代理声明，随包 Task 改为引用 `${core.server.proxy}`。升级时也要检查已安装的 Suite 和用户维护的定义。切换后不在启动时兼容旧键。

## Config 中的启动必需标记

「声明来源」中的配置项和「依赖清单」中的环境依赖只要声明了 `required = true`，名称旁就始终显示小星号 `*`，无需展开明细。两处图例均注明「启动必需」。未填写、已填写、未检测、检测通过或失败都不改变标记。环境依赖的星号与验证方式图标并列，不替代检测结果。

## Config 中的环境依赖

`core` 的声明来源固定，不在明细中重复显示。`features` 保留所有声明来源，herdr-bot 自身显示为 `builtin`，Suite 显示其 ID。引用同一依赖不增加声明来源。

每组先列「用命令验证」，再列「仅检查入口」，同类按名称升序。名称后的小图标表示验证方式，清单底部给出图例。检测状态单独显示，结果变化不改变顺序。找到入口不代表程序能运行，探测命令通过也不代表功能已通过验收。
