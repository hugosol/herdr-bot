# Chat 更名为 Agent，运行宿主称为 Harness

- 状态：accepted，目标契约已确认，尚未实施或迁移数据
- 日期：2026-12-22
- 部分替代：[ADR 0011](0011-bot-chat-terminology.md) 的 Chat 命名。保留 [ADR 0022](0022-session-identity-and-fork-groups.md) 的身份与接入规则和 [ADR 0031](0031-orchestrate-history-sqlite.md) 的历史目录边界。

用户通过 Task 发起 Agent。原有 `agent` 又用来选择 Pi、OMP 或 pi-durable，单改界面会让同一个词同时指持久对话和运行宿主。沿用 [Suite 的术语](0020-single-harness-suite-types.md)，统一称运行宿主为 Harness。领域定义见[术语表](../../GLOSSARY.md#task-与-agent)。

## 身份与命名

- Agent 继承 Chat 的持久身份。通过 connect-bot 接入时，同一 Agent 可以包含多个 Session，共享备忘和业务角色。恢复和投递仍以具体 Session 为目标。裸连和 Orchestrate 也改称 Agent，但保留 pi-durable 的 conversation、运行占用和独立历史目录。
- 发起称为 Launch Agent。`AgentLaunch`、`LaunchAgentRequest` 和 `AgentLaunchDialog` 描述发起过程，不表示已建立持久身份。`launchId` 标识一次发起，`agentId` 标识 Agent，`agentNo` 只用于显示。Resume、Rerun 和 Retro 的含义不变。
- Task、发起选项和 Session 的宿主字段统一为 `harness`，取值沿用 `pi`、`omp` 和 `pi-durable` 各自的适用范围。`AgentHost` 仍指 Herdr App、Herdr TUI 等托管方式。`HarnessStartOutcome` 表示宿主进程的启动结果，`SessionState` 表示单个会话的工作状态。
- 主界面入口称为 `agent`，普通历史称为 `agent-history`，深链使用 `#agent/history/`。

## 接口边界

`/api/chats` 及其子路径改用 `/api/agents`，用于发起、查询和管理 Agent。为避免仅凭单复数区分管理接口和业务工具，原 `/api/agent/*` 统一改为 `/api/tools/*`，保留后续路径、请求方法和权限检查。

例如，当前 chief 通过 `/api/tools/scheduler/bots` 查询可委派的 Bot，原报告发送者通过 `/api/tools/chief/reports/{id}` 核实原报告。重发仍使用 `/api/chief/reports/{id}/resend`。本次不搬迁 `/api/chief/*` 或 `/api/workflow/*` 下的接口。

## 同步切换

参照 [ADR 0012](0012-rename-bot-preset-to-task.md)，herdr-bot、pi-pidgin 和 herdr-bot-tester 同步切换。界面、代码符号、文件名、配置、持久化字段、接口、工具、验收和现行文档采用同一套名称，不保留旧路由、字段或配置别名。接入协议将 `x-herdr-chat-id` 改为 `x-herdr-agent-id`，`chatId` 改为 `agentId`，`agentType` 改为 `harness`。凭据、角色授权和会话登记的作用域不变。

只改项目拥有的领域契约。保留 Herdr、Pi、OMP 自身定义的命令、事件、路径和原生数据格式。历史 ADR 和票据保留当时的决策正文。

## 存量数据

沿用 [ADR 0025](0025-sqlite-runtime-data.md) 的升级规则。停服并备份后，用独立的一次性维护脚本将 SQLite 从版本 2 升到版本 3。新库直接建为版本 3。普通历史表 `chats` 改为 `agents`，Orchestrate 历史表 `inner_chats` 改为 `inner_agents`。将 `chat_id`、`agent_type` 和 `root_agent_type` 分别改为 `agent_id`、`harness` 和 `root_harness`，同时转换已保存的发起选项。两类历史仍分表保存，未分组 Session 仍可独立存在。

迁移同步转换配置、定义和业务记录中的结构化引用。保留原有标识值、会话归属、备忘、历史和委派关联，不按名称重新分组，不改写用户自由文本。数据库变更与版本更新在同一事务内提交，失败回滚。服务启动不自动迁移，不以清空数据或兼容旧格式替代升级。
