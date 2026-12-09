# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "04-focus-persistence-and-failure-handlingmd-c073",
  "heads": {
    "coordinator": "f63f4411f21f4c879deca104cc29045ceacadb98"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已完成票据 04 并提交：`f63f4411f2`（branch `hyper/pi-durable-conversation-tree/04-focus-persistence-and-failure-fb94af-d8a5bef50d35`），worktree 干净。

## 交付行为

- **P6**：运行实例存活时，页面刷新/SSE 重连会从后端运行时快照恢复 focused conversation 的选中边和正文；焦点只存在于运行时 View，不写 localStorage/数据库。后端重启后 Resume 从 Chat 自身 conversation 开始。
- **P22 归属项**：树/workflow 快照更新不再因缺失或迟到的 `focusedConversationId` 跳回根；同一 conversation 的重复 focus 在前端早退、后端直接返回已应用回执，不再次下发 CLI focus command、不重建 watch、不清空正文。
- **P23**：focus pending 时 composer 和发送按钮禁用并显示切换提示；focus 失败保留原正文、选中边和草稿，并显示用户可见错误；旧 focus 的迟到快照不会进入新正文。
- 文档补充了刷新恢复、无持久 focus、幂等、失败保留和迟到帧的行为说明。

## 验收证据

| 验收项 | 证据 |
|---|---|
| 页面刷新/SSE 重连恢复 focus | Page mock：`pi-durable:page refresh and SSE reconnect restore the focused conversation of a live run`；真实浏览器：`nativeScheduler.spec.ts` 中新增 reload 断言，pi/omp 两条均通过 |
| 后端重启/Resume 从根开始 | `native_scheduler_restart_and_resume_start_from_the_root_conversation`：释放、重启后端、Resume 后 `focusedConversationId === conversationId` |
| 树更新保留选中边 | Page mock：`pi-durable:tree updates keep the selected edge and late frames from the old focus stay out of the body` |
| 重复 focus 幂等 | Page mock：`pi-durable:focus pending disables the composer and repeated focus stays idempotent`；后端同一测试断点：重复 POST 后 focus command 仍为 1 条、正文不变、进程/Chat 不增加 |
| 旧 focus 迟到 frame | Page mock 同上；后端 `FOCUS_DRIVER` 在切到 child 后发送旧根 conversation 的迟到 frame，断言未进入新正文 |
| focus 失败保留正文/选中 + 错误 | Page mock：`pi-durable:failed focus keeps the previous conversation body and selection and shows the error` |
| focus pending 禁用 composer | Page mock 同上（pending 断言禁用、成功后才启用并保留各 conversation 草稿） |
| 不新增持久 focus | 代码审查：仅 `ViewState`/后端运行时 `View` 使用内存状态；无 localStorage、workflow 或元数据字段新增 |

## 实际运行

- `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx` → **44 passed**
- `npm --prefix frontend run build` → **通过**（tsc + vite）
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler` → **13 passed**
- `node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs` → **9 passed**
- `cargo build --manifest-path backend/Cargo.toml --bins --example safe_shutdown_shell` → **通过**
- `playwright test browser-tests/chats/creation/nativeScheduler.spec.ts --grep "scheduler starts"` → **2 passed**（pi/omp，含刷新恢复断言）
- `playwright test browser-tests/chats/creation/durableInteraction.spec.ts` → **3 passed**

## 未完成/限制

- 未运行完整 `npm --prefix frontend run test:browser:build` 全量浏览器套件；只运行了与本票相关的两个 spec。
- `nativeScheduler` 浏览器测试需要外部 `NATIVE_WORKFLOW_MODULE`。本次使用临时从 `E:/Developer/myhub/pi-pidgin` 构建的 bundle 完成验证，运行后已删除临时文件；集成验收应使用其自身的候选 bundle。
- 人工视觉验收（H1）不在本票自动验收范围。
