# 02: focus 协议与 conversation 切换

**What to build:** 点击 Map manager conversation 边时，把目标 `conversationId` 发给后端和 CLI；CLI 保留 run 的 visible watch，并维护唯一的 focused watch。后端 View 暴露 `focusedConversationId`，conversation frame 带 `conversationId`；切换时清空并替换 `messages`、`tools`、`streamingText`，不拼接两条 conversation。前端选中边高亮、保留完整根路径，正文切换到该 conversation；点根边回到根正文。切回之前看过的 conversation 时按 conversation id 懒读最新正文，不预取整棵树。Chat 不是 ready 或已 released 时禁用 focus；focus 只作用于当前 Chat 的 run，未知或其他 run 的 conversation 明确拒绝。Chat 级 abort/release 仍按 run 工作，不因选中子边而改变目标。

**Delivers:** P3, P5, P20

**Test owner for:** P16 的 focus 覆盖项；P28 的 focus 覆盖项

**Blocked by:** 01

**Repositories:** herdr-bot

**Status:** ready-for-agent

**Coverage partition — P16**

| Coverage item | Ticket | Test owner |
|---|---|---|
| released 或非 ready 时禁用 conversation 边 focus | 02 | 02 |
| released 或非 ready 时禁用 composer 发送 | 03 | 03 |

**Coverage partition — P28**

| Coverage item | Ticket | Test owner |
|---|---|---|
| focus 到当前 run 之外的 conversation 被拒绝 | 02 | 02 |
| 输入到当前 run 之外的 conversation 被拒绝 | 03 | 03 |

- [ ] 点击 Map conversation 边会高亮该边并把正文切换到该 conversation；选中子边时完整根树仍在。
- [ ] 点击根边回到根正文；切回之前看过的 conversation 时显示它的最新正文，不显示旧缓存。
- [ ] 后端/CLI 合约：focus command 带目标 conversation；任一时刻只有一个 focused watch；visible watch 保留；不创建新 Chat、不创建新进程。
- [ ] View 暴露 `focusedConversationId`；conversation frame 带 `conversationId`，切换时替换而不是拼接正文。
- [ ] 只懒读选中 conversation 的正文；打开树或切换前不预取其他分支。
- [ ] released 或非 ready 时 conversation 边不可 focus，并沿用现有不可用提示。
- [ ] focus 到未知或属于其他 run 的 conversation 被拒绝，不能访问其他 run 的正文。
- [ ] 选中子 conversation 后，Chat 级 abort/release 仍按 run 工作。
- [ ] 页面 mock、后端 scripted CLI 协议测试和 nativeScheduler 浏览器测试覆盖边选中、正文切换、根路径保留和 history 按 conversation 读取。
