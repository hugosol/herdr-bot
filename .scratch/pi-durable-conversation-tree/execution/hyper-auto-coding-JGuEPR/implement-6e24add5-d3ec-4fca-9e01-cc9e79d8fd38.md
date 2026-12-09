# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "03-composer-target-and-input-ownershipmd-7794385",
  "heads": {
    "coordinator": "c8dbbcfba767254ced8b148c90abe2cd081e0d0b"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

## 票据 03 完成报告

### 实现内容

**后端协议（`backend/src/pi_durable.rs`）**
- 输入 HTTP 接口新增可选 `conversationId`，经 `dispatch_input` 原样转发给 CLI `input` command。
- 目标必须是当前 Chat run 的可见/Map manager conversation，否则返回 `400 durable-input-unknown`；`0` 返回 `invalid-durable-input`；run 不匹配仍返回 `409 durable-run-not-ready`。
- 非 ready 契约不变。

**前端（`DurableChatWorkspace.tsx` / `chatController.ts`）**
- Composer 指向当前 focused conversation，请求体携带 `conversationId`（可选参数，不影响审批反馈等既有 `visible` 输入）。
- 草稿、pending 发送、回执/错误按 conversation id 分桶；localStorage pending key 变为 `pi-durable:pending:<chatId>:<runId>:<conversationId>`。
- 发送时捕获目标 conversation，切换边后未完成请求的响应仍写回原 conversation；切换回来后原草稿/回执/重传按钮仍在。
- 释放 Chat 时清理该 run 下全部 conversation 的 pending key。
- `durable-input-unknown` 归入可展示的后端拒绝，不再误报“未确认提交”。

文档：`docs/usage.md` 增加输入区按 conversation 归属的说明。

### 验收项证据

| 票据项 | 证据 |
|---|---|
| 子 Map manager 输入带目标 id、回复进入选中正文 | `native_scheduler_input_forwards...`；浏览器 `nativeScheduler` 两个 agent 用例（provider 捕获 `"role":"manager and node"` / childMap，选中正文出现输入与唯一回复） |
| 根正文与输入目标不受影响 | 页面测试断言根发送 `conversationId: 1`；后端断言视口正文不变；浏览器切回根后无追随标记且保留根请求 |
| 草稿按 conversation 保存 | `pi-durable:composer keeps drafts...`（根草稿在子边操作期间及切回后保留） |
| pending/回执归属原目标 | 同上：延迟响应在切回根后结算，根无回执/错误；返回子边看到回执与重传 |
| 非 ready / released 禁用 | 页面测试断言 `aborting`/`releasing` 时 textarea 与发送按钮禁用并显示既有提示；既有 release 用例证明确认释放后会话与输入区移除 |
| 未知或其他 run 的 conversation 被拒绝 | 后端脚本 CLI 测试断言未知 400 且不产生 CLI 帧、错误 run 409；页面测试展示 `durable-input-unknown` |
| 三层测试覆盖 | 页面 mock（`durableInteraction.test.tsx`）、后端 scripted CLI（`native_scheduler.rs`）、nativeScheduler 浏览器（受控 provider） |
| 不建新 Chat/进程、abort/release 语义不变 | 后端断言 pid 不变、active chats 唯一；浏览器断言 `agent_start` 与活动 Chat 数不变；既有 focus abort/release 断言仍通过 |

### 实际运行的验证

- `cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler` → **12 passed, 0 failed**
- 定向输入协议测试 `native_scheduler_input_forwards...` → **1 passed**
- `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx` → **38 passed**
- `npm --prefix frontend run build` → **tsc + vite build 成功**
- 浏览器：用 `bun run build:native-workflow` 构建候选模块后，`npx playwright test chats/creation/nativeScheduler.spec.ts` → **2 passed（pi、omp）**，包含新输入目标断言
- 浏览器依赖：为运行安装了 `pi-durable` 的 frozen npm 依赖并构建本轮候选 workflow bundle（临时产物已删除）

### 未验证 / 限制

- 未运行完整前后端/浏览器全量套件，仅按票据范围运行定向层。
- 浏览器用例使用受控 provider 与候选 native workflow bundle，证明机制而非真实模型或安装宿主。
- 草稿仍为页面会话内保存（切换 conversation 保留），未新增跨刷新草稿持久化；契约未要求。
- 人工视觉验收（H1）不在本票范围。

### 提交与交接

分支 `hyper/pi-durable-conversation-tree/03-composer-target-and-input-own-fe3cec-d8a5bef50d35`，工作区干净：
- `e6ee3e09` Target pi-durable input at the selected conversation
- `c8dbbcfb` Assert the composer sends to the selected Map conversation
