# 06: node 端点详情

**What to build:** 点击 node 端点在端点下方内联展开详情，不覆盖正文；Map conversation 边没有端点详情。详情显示 `chatId` 或 `pid`、`kind`（`task`、`script`、`end`）、`status`，以及有值时的 `approved` 和 `collected`；没有值的字段不显示。`chatId` 或 `pid` 尚未出现时显示 pending 状态，不显示空字段，也不当作错误。详情随 workflow snapshot 更新；展开的端点在树更新后保持展开。详情不显示 Task 名称、model、thinking、zone；Bot 标题标签为“Bot”。打开树或端点不触发子 Chat history 读取。

**Delivers:** P8, P9, P10, P11

**Test owner for:** P26 的 kind=end 覆盖项；P22 的端点展开保留覆盖项

**Blocked by:** 05

**Repositories:** herdr-bot

**Status:** ready-for-agent

**Coverage partition — P26**

| Coverage item | Ticket | Test owner |
|---|---|---|
| end node 没有特殊边视觉 | 05 | 05 |
| node 端点详情的 kind 仍显示 end | 06 | 06 |

**Coverage partition — P22**

| Coverage item | Ticket | Test owner |
|---|---|---|
| 树更新保留选中边 | 04 | 04 |
| 重复 focus 同一 conversation 幂等 | 04 | 04 |
| 旧 focused conversation 的迟到 frame 不进入新正文 | 04 | 04 |
| 展开的 node 端点随 snapshot 更新保留展开状态 | 06 | 06 |

- [ ] 点击端点在端点下方内联展开或收起详情，正文仍可见；Map 边不显示端点详情。
- [ ] 详情显示 `chatId` 或 `pid`、`kind`、`status`；`approved` 和 `collected` 有值时才显示。
- [ ] `kind` 映射为 `task`（external）、`script`、`end`；Map 没有端点详情。
- [ ] `chatId` 或 `pid` 缺失时显示 pending 状态，不显示空字段，也不显示错误。
- [ ] 详情随 workflow snapshot 更新；failed/unknown 端点仍显示状态；展开状态在树更新后保留。
- [ ] 不显示 Task 名称、model、thinking、zone；Bot 标题使用“Bot”标签，不显示为 Task 名称。
- [ ] 打开树或端点不发起子 Chat history 请求；页面 mock 明确断言没有该请求。
- [ ] 页面 mock 覆盖字段、省略规则、pending、更新和展开保留；nativeScheduler 浏览器覆盖真实 external 端点详情。
