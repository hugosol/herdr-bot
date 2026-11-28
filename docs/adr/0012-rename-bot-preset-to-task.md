# Bot 预设更名为 Task，定义与行为不变

- 状态：accepted
- 日期：2026-10-27

将用于发起 Chat 的可复用预设由 **Bot** 全量更名为 **Task**，以 Task 作为该概念的唯一现行名称。本决策取代 [ADR 0011](0011-bot-chat-terminology.md) 中的预设命名及对应契约名称，不改变其概念定义、Chat 含义或任何执行规则：同一个 Task 可以多次发起 Chat；恢复历史 Chat 不重新执行发起配置，需要新进程时仍读取来源 Task 的最新环境配置。Task 不是一次执行，也不引入任务生命周期或配置快照。

> 后续 [ADR 0013](0013-rename-node-template-to-bot.md) 将下文的 `node_template` 更名为 Bot。当前存储路径见[定义数据与运行数据](../../meta-data/docs/usage.md#定义数据与运行数据)。

## 切换边界

表达预设概念的界面、代码符号与文件名、API、配置、持久化字段、命名占位符、相关工具和当前文档同步更名。例如 `/api/bots` 改为 `/api/tasks`，`botId` 与 `sourceBotId` 改为 `taskId` 与 `sourceTaskId`，`[bots]` 改为 `[tasks]`，默认存储 `bots.json` 改为 `tasks.json`，`{bot.name}` 改为 `{task.name}`。采用一次性硬切换，不保留运行时旧路由、字段、配置或占位符别名，避免同时维护两套领域契约；前后端与相关工具必须一起升级。

项目名 `herdr-bot`、独立接入机制 `connect-bot` 及与预设概念无关的 bot 用法不变。历史 ADR 原始决策正文和历史票据不改写，以本决策说明现行术语；Task 与 Map 内的 node、共享 node_template 仍为不同概念。

## 存量数据

停服后通过显式的一次性迁移转换旧配置与数据，保留预设 ID、名称、配置值以及历史 Chat 的来源关联。命名规则只转换相关占位符，保持命名效果；不因 ID 含有 `bot` 就重新生成身份，也不改写用户提示词中的普通 bot 用语。新旧文件并存或目标数据冲突时不得静默覆盖。不以清空数据或运行时自动兼容替代迁移。
