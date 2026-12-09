# 05: node execution 投影与 virtual 边

**What to build:** 在现有 `workflow.calls` 的节点投影中增加 `execution`：`kind` 以及已有的 `conversationId`、`chatId` 或 `pid`，从当前 workflow snapshot 投影，不新增持久字段。execution 为 `external`、`script` 或 `end` 的 node 在树中显示为细的 virtual 边，末端是 node 端点；virtual 边不可选中，不承载正文。execution 为 `native` 的 node 是 Map manager conversation，不是端点。failed 或 unknown node 仍显示端点及 status。end node 不增加特殊边视觉。未派发 node 仍只在运行概要中出现。

**Delivers:** P7, P15

**Test owner for:** P26 的 end 边视觉覆盖项

**Blocked by:** 01

**Repositories:** herdr-bot

**Status:** ready-for-agent

**Coverage partition — P26**

| Coverage item | Ticket | Test owner |
|---|---|---|
| end node 没有特殊边视觉 | 05 | 05 |
| node 端点详情的 kind 仍显示 end | 06 | 06 |

- [ ] 纯投影测试断言 dispatched node 的 `execution` 出现在 frame 中，包括 launch 尚未返回时的 pending 形状；不新增持久字段。
- [ ] external、script、end 的 node execution 显示为细 virtual 边和末端 node 端点；Map manager conversation 仍显示为 conversation 边。
- [ ] virtual 边本身不可选中，点击或键盘操作只作用于端点，不切换正文。
- [ ] Map 边没有 node 端点，不显示端点详情。
- [ ] failed 或 unknown node 仍显示端点及 status，不从树里消失。
- [ ] end node 与其他 node 使用同一视觉语言，没有特殊边样式。
- [ ] 未派发 node 仍只出现在运行概要中。
- [ ] 页面 mock 覆盖 script/end 端点、failed/unknown 和未派发 node；nativeScheduler 浏览器覆盖真实 external 端点。
