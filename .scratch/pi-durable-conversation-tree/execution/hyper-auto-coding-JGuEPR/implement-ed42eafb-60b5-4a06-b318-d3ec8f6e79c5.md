# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "01-session-tree-and-run-summarymd-1edf2f73-bef3-",
  "heads": {
    "coordinator": "c36d963710c461c1cb570c8c24ab85ec2ceb826b"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据实现已完成并提交（`c36d9637`），worktree 已清理干净。

## 交付内容

- 新增 `frontend/src/chats/SessionTree.tsx`：从 `workflow.calls` 快照构建会话树。
  - 根 conversation 置顶；Map manager conversation 作为分支。
  - 子 Map 通过「子 call id = 父 node `attemptId`」挂到父 dispatch 下。
  - 已派发 node 按 `attemptId` 的自然数字顺序排列；无 `attemptId` 的未派发 node 不进入树。
  - 无 Map 调用时显示根 conversation 与「尚无 Map 分支。」空状态。
- 原 Map 区改名为「运行概要 · N」，保持在树下、默认折叠，原有 call/node 状态、审批、报告、输出和未派发定义全部保留；call 状态文案由树和概要共用，避免不一致。
- 未新增持久字段、未读取 chief topology/子 Chat history；无后端改动。
- `nativeScheduler` 浏览器夹具补上了嵌套 Map 节点缺失的 `manager_task_id`（否则后端在 resolve 阶段直接拒绝嵌套 Map，树无法获得真实嵌套数据）。

## 验收对应

| 验收点 | 证据 |
| --- | --- |
| 结构、嵌套、task id 顺序 | 页面 mock：`shows the root conversation, Map manager branches and nested Maps in dispatch order`；`nativeScheduler` 浏览器断言树中 root → nested node → child Map → worker |
| 未派发 node 不入树、只留概要 | 页面 mock：`keeps the run summary collapsed ...` 断言未派发 node 不在树内、展开概要后可见 |
| 概要默认折叠、改名、内容保留 | 页面 mock 同上；`nativeScheduler` 展开「运行概要 · 2」验证报告与输出 |
| 树/概要 status 一致 | 共用 `callStatusLabel`；页面 mock 断言 active/launched 一致；浏览器断言 finished/completed 一致 |
| 无 Map 的空树状态 | 页面 mock：`shows the root conversation and an empty session tree ...` |
| frozen Map | `nativeScheduler`：删除 `scheduler-root.json` 后 Resume，树仍显示 root 与 child Map、状态一致 |
| 无新持久字段/不读子 history/不做交互 | 实现仅读 `snapshot.workflow.calls`；本票未实现选中/切换 |

## 实际验证

- `npm --prefix frontend test -- tests/chats` → 3 文件、69 tests 通过。
- `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx` → 27 tests 通过。
- `node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs` → 5 tests 通过。
- `npm --prefix frontend run build` → `tsc --noEmit` 与 Vite 构建通过。
- `NATIVE_WORKFLOW_MODULE=... npm --prefix frontend run test:browser -- chats/creation/nativeScheduler.spec.ts` → pi/omp 两个用例均通过（真实后端、真实 HTTP/SSE、真实浏览器；本机 Chrome）。
- 已建立 codebase-memory 索引；浏览器验证前执行了 `npm --prefix pi-durable ci --engine-strict` 并从 pi-pidgin 构建了候选 workflow bundle。

## 未验证 / 已知失败

- `nativeHandoff.spec.ts` 与 `nativeExternal.spec.ts` 在本次环境仍失败，且失败点早于树/概要交互：其嵌套 Map 节点同样未配置 `manager_task_id`，后端返回「Map 型 Bot 节点缺少 manager_task_id」。这是既有夹具问题，与本票前端改动无关；本票只修正了验收指定的 `nativeScheduler` 夹具。
- 未运行完整浏览器套件（按定向验证策略）；`nativeHandoff` 中仅更新了「运行概要 · 2」标签，无法在该夹具下获得端到端通过证据。
- H1 视觉/响应式人工验收属于后续 manual 票，未在本票执行。
