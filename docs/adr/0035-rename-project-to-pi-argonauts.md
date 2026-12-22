# 项目标识由 herdr-bot 更名为 pi-argonauts

- 状态：accepted
- 日期：2026-12-22
- 替代：[ADR 0010](0010-rename-project-to-herdr-bot.md) 的项目命名决定。更新 [ADR 0025](0025-sqlite-runtime-data.md) 的数据库文件名和 [ADR 0027](0027-distributed-configuration.md) 的产品默认配置文件名。

产品展示名为 **Pi-Argonauts**，取自古希腊神话中的 Argonauts，意为「阿尔戈的英雄们」。[Herdr](../../GLOSSARY.md#主界面与外部系统) 是独立的终端托管项目，不是本产品的名称。改名不改变 Herdr App、Herdr TUI、Herdr Workspace、Herdr Tab、connect-bot、Bot 或 Agent 的含义。

页面顶部、浏览器标签页、辅助功能标签和面向用户的提示使用 `Pi-Argonauts`。项目、仓库和命令使用 `pi-argonauts`。代码按所在语言的惯例使用 `PiArgonauts`、`piArgonauts` 或 `pi_argonauts`。技术标识即使显示在页面上，也保留原有大小写规则，例如 `pi-argonauts.exe`、`pi-argonauts.toml`、`pi-argonauts.local` 和 `PI_ARGONAUTS_LAUNCH_ID`。

## 三仓同步切换

`herdr-bot` 改为 `pi-argonauts`，`herdr-bot-tester` 改为 `pi-argonauts-tester`。`pi-pidgin` 保持独立项目名，同步更新与主项目的接入约定和测试。仓库原地更名，保留提交、Issue 和 PR。操作顺序见[手动更名指引](https://github.com/hugosol/pi-argonauts/blob/ecdf04a6fe28a0af434d693f33a86cfd6f350ea1/docs/rename-repositories.md)。

| 用途 | 原标识 | 新标识 |
| --- | --- | --- |
| Agent 身份请求头 | `x-herdr-agent-id` | `x-argo-agent-id` |
| pi-pidgin 进程内连接标识 | `pi-pidgin.herdr-agent-connection` | `pi-pidgin.argo-agent-connection` |
| 验收工具的产品工作树参数 | `--herdr-bot-worktree` | `--pi-argonauts-worktree` |

三仓硬切换，不保留旧命令、配置、环境变量或协议别名。维护两套接入约定会让新旧组件混用时难以判断哪个名称生效。更新现行文档，保留历史 ADR、票据和验收记录原文。

## 展示与浏览器偏好

保留现有图标、字体、配色和布局。桌面与移动端均须能完整显示产品标题。浏览器改用新名称保存最近使用的 Task 和 Dock，不读取旧键，也不跨网站来源迁移偏好。这不影响服务端保存的定义和历史。

## 已有数据

一次性将 `core.roots.data` 下的 `herdr-bot.db` 迁移为 `pi-argonauts.db`，保留 Agent 和 Console 历史。文件更名不改变表结构或 Agent 身份。新服务发现未迁移的旧库时拒绝启动并提示离线迁移，不读取旧库作为后备，也不在旁边初始化空库。这是对 [ADR 0025](0025-sqlite-runtime-data.md) 缺库初始化规则的例外。

停服后使用独立脚本 `scripts/migrate-pi-argonauts.py`，默认只预览。核对预览并备份后显式传入 `--apply`。新旧文件或标识冲突时列出原因并停止，不覆盖任一方。迁移完成后重复执行不再改写已迁移的内容。服务启动时不自动执行迁移。

## 只维护最近一次升级工具

本次更名只支持已经完成此前升级、使用版本 4 数据库的安装。更名不修改数据库结构，`user_version` 仍为 4。新库只使用 `backend/database/schema.sql`，安装包和升级包只交付本次更名脚本作为离线迁移工具。

退役 `migrate-chat-names`、`migrate-config`、`migrate-agents.py`、`migrate-docks.py` 及其专属测试。已发布的三份增量 SQL 随原工具留在 Git 历史中，不再保留在当前源码树。这取代 [ADR 0025](0025-sqlite-runtime-data.md) 和 [ADR 0034](0034-rename-orchestrate-to-console.md) 持续保留历史升级文件的规定。后续迁移只维护最近一次升级所需的工具，不累积旧格式转换逻辑。

更早版本先按提交 `7865239f` 中的升级说明在独立副本上完成旧配置、定义和数据库升级。版本 1 数据库还须先用提交 `75dc3d07` 的工具升到版本 2。未完成旧升级时不得用本次更名脚本代替。

## Dock 身份

[ADR 0033](0033-rename-zone-to-dock.md) 规定更名时保留用户登记的 Dock ID。本次仅对两个以仓库全名命名的 Dock 做例外处理。内置 Map 直接按 ID 选址，只改目录或只改 Map 会使登记与引用不一致。

| 原 Dock ID | 新 Dock ID |
| --- | --- |
| `hugosol/herdr-bot` | `hugosol/pi-argonauts` |
| `hugosol/herdr-bot-tester` | `hugosol/pi-argonauts-tester` |

同步迁移这两个 Dock 的本机绑定、Task 默认 Dock、Map 选址和维持历史关联所需的结构化引用。其他 Dock ID 不变。保留历史对话、报告正文、备忘和冻结的执行现场，不对用户内容做全文替换。

## 历史会话恢复

更名不改写 `sessions.cwd` 或 `inner_agents.cwd`，也不修改原生会话文件。普通 Agent 沿用[现有的恢复目录选择规则](../../meta-data/docs/usage.md)，原工作目录不可用时可使用原 Dock 的当前绑定。

现存 Console 历史与当前格式不匹配。本次保留这些记录，不为它们转换旧格式、修复工作目录或增加恢复降级。保留记录不保证旧会话可以恢复。
