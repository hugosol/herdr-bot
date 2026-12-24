# Dock 显示名取自 ID，显式迁移 Pi-Babel 的 Dock 身份

- 状态：accepted
- 日期：2026-12-23
- 扩展 [ADR 0035](0035-rename-project-to-pi-argonauts.md) 的 Dock ID 迁移范围，沿用 [ADR 0017](0017-portable-zones-and-prompt-dictionary.md) 的稳定身份与本机绑定规则。

同一 Dock 在不同 server 上可以绑定到不同名称的目录。列表和文件浏览标题与 Agent 发起名称统一使用 Dock ID 的最后一个非空段。同名时用完整 ID 区分。目录仍决定文件浏览范围和实际工作位置。

Pi-Babel 更名后，原登记 `hugosol/pi-pidgin` 已经可以指向 `pi-babel` 目录。保留原 ID 会让新发起的 Agent 继续显示旧项目名。为此仅将这个完整 ID 加入既有离线迁移，改为 `hugosol/pi-babel`。改目录或 Git 远端不会自动修改 ID，也不提供通用改名功能或旧 ID 别名。

按[升级指引](../GETTING-STARTED.md#升级并保留数据)同步迁移登记、Task、Map、Trigger 和历史中用于再次选址的结构化引用。新旧登记冲突时停止，不猜测哪一份有效。保留历史名称、正文、工作目录和冻结的 Run。浏览器最近记录和旧书签不迁移，用户需重新选择或更新链接。
