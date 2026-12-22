# Orchestrate 更名为 Console

- 状态：accepted
- 日期：2026-12-22
- 沿用：[ADR 0031](0031-orchestrate-history-sqlite.md) 的独立历史目录和 [ADR 0033](0033-rename-zone-to-dock.md) 的数据库结构版本 4。

[Console](../../GLOSSARY.md#console) 同时容纳普通对话和编排会话。原名 Orchestrate 容易让人以为只有执行编排时才使用这个入口。领域名称、主界面标签和页面标题统一写作 `Console`。Windows 系统控制台和 JavaScript 的 `console` 仍取原义。

## 同步切换

herdr-bot、pi-pidgin 和 herdr-bot-tester 同步更新指向该入口的代码符号、文件名、界面、接口、错误码、测试、验收命令和现行文档。不保留旧接口或字段别名。历史 ADR 和票据保留原文。

例如，`OrchestrateAgent` 改为 `ConsoleAgent`，`/api/agents/orchestrate` 及其子路径改用 `/api/agents/console`，发起结果的 `kind` 值由 `orchestrate` 改为 `console`。描述委派和执行过程时仍使用“编排”。pi-durable 仍是 Harness，scheduler、workflow、Map 和 Run 的职责不变。

## 历史数据

Console 历史目录仍使用 `inner_agents` 表，与通过 connect-bot 收录的 Agent 历史分开。此次更名不改变 Agent 身份、conversation 关联或历史记录，不需要升级数据库。

## 一次性迁移工具退役

`migrate-orchestrate-history` 只负责将版本 1 数据库升级到版本 2 和导入旧历史，不改名。需要保留的旧历史迁移完成并核对无误后，才删除该工具及其专属测试，停止随安装包和升级包交付。保留已发布的增量 SQL、历史 ADR 和后续 Agent、Dock 升级工具。

退役后，启动提示和升级说明应指引仍需升级版本 1 数据库或补导旧历史的用户，在停服并备份后，用源码提交 `75dc3d07` 中的原工具在独立副本上完成迁移。核对导入、重复和无效记录后，再按顺序升级到版本 3 和版本 4。已完成迁移的数据库无需重跑该工具。
