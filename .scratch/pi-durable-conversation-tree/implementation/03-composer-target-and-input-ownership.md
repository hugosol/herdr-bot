# 03: composer 目标与输入归属

**What to build:** composer 指向当前选中的 conversation。输入 HTTP 接口接受可选 `conversationId`，后端把目标传给输入 command；向子 Map manager 发送的内容由该 conversation 接收，回复出现在选中正文，根 conversation 不受影响。草稿、pending input 和回执的 key 都包含 conversation id；切换边后，未完成的发送仍归属原目标，不把结果误归属到新选中的 conversation。Chat 不是 ready 或已 released 时禁用输入；输入只能作用于当前 Chat 的 run。

**Delivers:** P4, P21

**Test owner for:** P16 的输入覆盖项；P28 的输入覆盖项

**Blocked by:** 02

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

- [ ] 向子 Map manager 发送输入时，请求带该 conversation 的 id；受控 provider/夹具能观察到目标 conversation，回复出现在选中正文。
- [ ] 根 conversation 的正文和输入目标不因向子 conversation 发送而改变。
- [ ] 草稿按 conversation 保存；切换边后回到原 conversation 能看到原草稿，不会把文字发给错误目标。
- [ ] pending input 和回执按 conversation 归属；发送未完成时切换 conversation，回执仍归属原目标。
- [ ] released 或非 ready 时 composer 禁用，沿用现有不可用提示。
- [ ] 输入到未知或属于其他 run 的 conversation 被拒绝。
- [ ] 页面 mock 断言请求体中的 `conversationId` 和按 conversation 的本地 key；后端 scripted CLI 测试断言可选 `conversationId` 被转发；nativeScheduler 浏览器测试用受控 provider 捕获目标。
- [ ] 不创建新 Chat、不创建新进程，不改变 Chat 级 abort/release 语义。
