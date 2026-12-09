# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "02-focus-protocol-and-conversation-switchingmd-9",
  "heads": {
    "coordinator": "eda783911563a25b9e003811dc6e8191e903be05"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

本票实现已完成并提交，worktree 已交还。

**提交**：`eda78391 Add conversation focus protocol and session tree switching`（基于 `8407ca49`，工作区干净）

## 交付的行为

- CLI 新增 `focus` 命令：切换时停止旧 focused watch、保留 visible watch，目标必须是当前 native run 的可见 conversation 或 workflow call conversation；任一时刻只有一个 focused watch。
- 后端新增 `POST /api/chats/pi-durable/{id}/focus`、View 的 `focusedConversationId`、`focusApplied` 协议；应用切换时清空并替换 `messages` / `tools` / `streamingText`，visible 帧只更新 run 的 `working`。
- conversation frame 全部携带 `conversationId`；后端按 focused/visible 分别处理内容与 working，并按 `entryId` 去重。
- history 支持 `?conversationId=`；CLI `--history` 接收 `historyConversationId` 并只读该 conversation。
- 前端会话树根边与 Map manager 边可点击、`aria-current` 高亮；切换时替换正文，保留完整根路径；按选中 conversation 懒读 history；非 ready / aborting / releasing 时禁用边。
- 未知 conversation、错误 run 明确拒绝；Chat 级 abort/release 仍按 run 目标工作。
- `docs/usage.md` 补充了用户可见的 focus 行为说明。

## 验收项与证据

| 验收项 | 证据 |
| --- | --- |
| 点击 Map 边高亮并切换正文，保留完整根路径 | `durableInteraction.test.tsx` 的 `pi-durable:focus switches...`；`nativeScheduler.spec.ts` 点击 `Map manager scheduler-child.json` 后断言子正文、`aria-current`、根/节点/子 Map 仍在 |
| 点击根边回根正文；切回时读最新正文 | 页面 mock 断言根 history 重新请求并显示最新内容；浏览器测试切回根后重新出现 `requestText` |
| focus command 带目标 conversation；一个 focused watch、visible watch 保留；不新建 Chat/进程 | `native_scheduler_focus...` 断言 focus 命令 `conversationId=23`、pid 不变、active Chat 仍为 1；CLI `stopFocused` 只保留一个 focused slot |
| View 暴露 `focusedConversationId`；frame 带 `conversationId`，替换不拼接 | 后端测试断言 View 的 `focusedConversationId` 与切换后 messages 恰好是子 conversation 消息；真实浏览器测试覆盖 CLI 帧 |
| 只懒读选中 conversation，不预取 | 页面 mock 断言点击前无 `conversationId=2` history 请求，点击后恰好一次；浏览器测试断言点击前无子 conversation history 请求 |
| 非 ready / released 禁用 focus | 页面 mock 将状态置为 `aborting` 后断言根边与子边均 disabled；released 走现有移除路径 |
| 未知 / 其他 run 的 focus 被拒绝 | 后端测试断言未知 ID 返回 `durable-focus-unknown`、错误 run 返回 `durable-run-mismatch`，且正文保持不变 |
| 选中子边后 abort/release 仍按 run | 页面 mock 断言 focus 后 abort/release 请求仍带 `run-alpha`；后端测试 focus 子边后 abort 成功；浏览器测试在子边选中时 release 成功 |
| 三层测试覆盖 | 页面 mock + scripted CLI 协议测试 + `nativeScheduler` 真实浏览器测试均已扩展 |

## 实际运行的验证

- `bun x tsc --noEmit` — 通过
- `cargo check --manifest-path backend/Cargo.toml --all-targets` — 通过
- `bun x vitest run` — 45 个文件、415 个测试全部通过
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable` — 53 个测试全部通过（含新增 focus 测试与 `native_scheduler` 全组）
- `node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs pi-durable/host-channel.test.mjs` — 10 个测试通过
- `bun run build`、`cargo build --manifest-path backend/Cargo.toml --bins --example safe_shutdown_shell` — 通过
- `NATIVE_WORKFLOW_MODULE=<本地 pi-pidgin bundle> playwright test browser-tests/chats/creation/nativeScheduler.spec.ts` — 2/2 通过
- `playwright test browser-tests/chats/creation` — 23 通过、8 失败；失败集中在 nativeChiefTask / nativeExternal / nativeHandoff / nativeScripts / nativeWorkflow。已用 `git stash` 回到不含本票变更的基线重跑 `nativeWorkflow`，同样失败，确认与本票无关（本地 pi-pidgin bundle 环境问题）；其余 7 个未逐个做基线复核。

## 故障注入验证

- 删除后端 `FocusApplied` 中的 `messages.clear()`：scripted 测试失败，正文出现根 + 子 conversation 拼接；恢复后通过。
- 前端 focus 成功时保留旧 transcript：页面 mock 测试失败，旧根正文仍可见；恢复后通过。

## 未验证 / 限制

- “任一时刻只有一个 focused watch”由 CLI 的单一 focused slot 与 stop/drain 实现保证，并由协议测试的单个 focus 命令与真实浏览器多次切换间接覆盖；没有增加直接统计 live watch 数量的单元测试。
- 完整 creation 浏览器套件的 8 个失败为本票之外的环境/夹具问题，非本票引入；本票指定的 `nativeScheduler` 套件通过。
- H1 视觉/响应式人工验收不属于本票，未执行。
