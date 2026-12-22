# Zone 更名为 Dock

- 状态：accepted
- 日期：2026-12-22
- 部分替代：[ADR 0009](0009-rename-workspace-to-zone-for-herdr.md) 的 Zone 命名。沿用 [ADR 0017](0017-portable-zones-and-prompt-dictionary.md) 的稳定身份、本机绑定和执行选址规则。

[Dock](../../GLOSSARY.md#dock-与文件) 是原来的 Zone。改名不改变工作位置的身份、目录边界或绑定时机。Herdr Workspace 仍指 Herdr 的 Tab 分组。Toolkit 的测试机制仍称为 dock，混合语境中写作 Toolkit dock。

## 同步切换

只改界面会让同一工作位置在界面、脚本和定义中有两个名字。沿用 [ADR 0032](0032-rename-chat-to-agent.md) 的做法，同步切换代码、文件名、界面、接口、工具、配置、持久化字段、验收和现行文档。不保留旧路由、字段或配置别名。历史 ADR 和票据保留原文。

本次变更只涉及 herdr-bot、pi-pidgin 和 herdr-bot-tester。pi-pidgin 同步更新委派和工作流使用的契约，herdr-bot-tester 同步更新相应验收。登记为 Dock 不代表授权修改其中的仓库。即使其他仓库也有 `zone_id` 字段或被 Map 引用，也不改动其文件。

各处沿用原有命名风格。例如 `/api/zones` 改为 `/api/docks`，`zoneId` 改为 `dockId`，`zone_id` 改为 `dock_id`，`defaultZone` 改为 `defaultDock`，`zoneBindings` 改为 `dockBindings`。主界面入口为 `dock`，阅读器参数改为 `readerDock`，旧书签需要更新。错误码 `zone-id-required` 改为 `dock-id-required`。时区字段 `time_zone` 不变。

配置段 `[zones]` 改为 `[docks]`，`core.roots.zone_parent` 改为 `core.roots.dock_parent`。运行数据根目录下的 `zones.json` 改为 `docks.json`，登记列表键改为 `docks`。保留用户登记的 Dock ID、绑定目录和历史关联，不按当前登记重新解析已冻结的执行位置。

## 脚本与业务材料

本次迁移覆盖 `meta-data/scripts/` 下的[用户维护脚本](0019-rust-script-bots.md)。脚本的 `context.zone` 改为 `context.dock`，值仍是实际目录路径。输入驱动的动态 Dock 读取材料顶层的 `dock_id`，值仍是登记 ID。同步转换已有选址材料及其生成和读取脚本，保留材料中的其他业务数据。

内置的 GitHub 仓库探索流程同步更名。脚本文件 `register-zone.ts` 改为 `register-dock.ts`，Bot ID `register-zone` 改为 `register-dock`，命名输出 `registered_zone` 改为 `registered_dock`。同步更新 Bot、Map、脚本和业务记录中引用这些标识的地方，包括下游节点的输入、输出引用和动态选址规则。只转换这组内置标识及其引用，不按字面替换用户自定的同名 ID。

现行 Task 固定提示词、Bot 能力描述和 Map 节点指示中的工作位置改称 Dock。历史对话、历史报告正文和用户备忘保留原文。与工作位置无关的同名内容不改。

## 存量升级

在上述范围内，项目管理的材料目录 `.manager-zone/` 改为 `.manager-dock/`，内置登记脚本的结果文件 `registered_zone.json` 改为 `registered_dock.json`。迁移已有目录和文件时，同步更新指向它们的结构化路径引用。只处理能确认归属的材料，不递归改写整个 Dock，也不因用户登记的目录名包含 `zone` 而更名。

迁移工具遇到无法确定含义的引用或新旧值冲突时，列出文件、位置和原因，阻止迁移，待解决后重新预览。例如，选址材料中的 `zone_id` 和 `dock_id` 值不同时，不得跳过该文件或覆盖任一值。

在 [ADR 0032](0032-rename-chat-to-agent.md) 的版本 3 之后单独升级到版本 4，不改写此前的升级脚本。沿用 [ADR 0025](0025-sqlite-runtime-data.md) 的升级规则。停服后先用独立维护脚本预览，备份后显式执行。同步转换配置、定义、登记、业务记录和已保存的发起选项中的结构化引用。

SQLite 的 `inner_agents.zone_id` 改为 `inner_agents.dock_id`。数据库变更与版本更新在同一事务中提交，失败回滚。新库直接初始化为版本 4。服务启动不自动升级旧库，不清空数据，也不回退到旧格式。
