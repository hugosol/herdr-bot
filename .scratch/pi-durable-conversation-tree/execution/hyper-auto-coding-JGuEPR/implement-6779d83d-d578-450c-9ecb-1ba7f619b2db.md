# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "07-chief-task-virtual-edgemd-ccfa5de6-9059-46a0-",
  "heads": {
    "coordinator": "fb7d13e1d0fa20e60c1bcd4fe887ea063bd8e2d5"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已完成本票并提交：`fb7d13e1 Project chief Task delegations as virtual task edges`（worktree 干净，未合入 `dev`）。

## 交付行为

- `chief_delegate` 工具结果现在投影出结构化 `target`：Map receipt 为 `{kind:'map', callId}`，Task receipt（creation view）为 `{kind:'task', botId?, taskId?, chatId?}`；错误/拒绝结果不产生 target。仅读取现有工具结果与调用参数，未新增持久记录，未读取 delegation journal 或 chief topology。
- 后端 `ToolSummary` 仅透传该投影字段（内存/SSE/历史读回），无持久格式变更。
- 会话树把 root conversation 下的 chief Task 委派渲染为与 external/script/end 相同的 virtual 边 + node 端点（`durable-tree-virtual` / `durable-tree-virtual-edge` / `durable-tree-endpoint`）；Map target 不由树渲染，继续只由 `workflow.calls` 提供。
- Task 端点无导航/切换/输入处理，不读取子 Chat，不以子 Chat 为目标发送输入。

## 验收对照（P25）

| 准则 | 证据 |
| --- | --- |
| Task 委派显示为 virtual task 边 | `durableInteraction.test.tsx` 新增用例断言边、端点、`Task`/bot 标签；`nativeChiefTask` omp 浏览器用例找到 `Task 委派 chief-task` 并通过 |
| 子 Chat 不进入树、无入口 | 页面用例断言子 Chat 名称/ID 不出现；浏览器用例断言树中无子 Chat 名称、仅 1 个 pi-durable tab、含 `workerId` 的页面请求为 0 |
| 不可选中/不切正文/不收输入 | 页面用例点击边与端点后根正文不变、仍只有一个 Chat、composer 请求发往 root `/input`；浏览器用例点击后正文数量不变，所有 `POST …/input` 只指向 chief Chat |
| Map 委派不重复 | 页面用例同时提供 map target 与 `workflow.calls`，断言 `Map manager 委派流程` 仅 1 项；树代码只渲染 `kind === 'task'` |
| 只从现有工具结果投影 | `tool-transcript.test.mjs` 断言 map/task target 区分、错误结果无 target；无 journal/topology 访问 |
| mock 覆盖 task/map、nativeChiefTask 覆盖真实委派 | 上述两个新增 page mock 用例 + 扩展的 `nativeChiefTask.spec.ts` |

## 实际验证

```text
node --test pi-durable/tool-transcript.test.mjs pi-durable/native-projection.test.mjs pi-durable/host-channel.test.mjs pi-durable/native-scheduler-reader.test.mjs
→ 14 passed, 0 failed

npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx
→ 30 passed

npm --prefix frontend run build
→ tsc --noEmit + vite build 通过

cargo check --manifest-path backend/Cargo.toml --lib
→ Finished

cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell
→ Finished

NATIVE_WORKFLOW_MODULE=<pi-pidgin bundle> npm run test:browser -- chats/creation/nativeChiefTask.spec.ts
→ omp 变体通过（含全部新增断言）
→ pi 变体在后续既有报告提交处失败：chief-report-unassociated
```

## 未完成/限制

- `nativeChiefTask` 的 **pi** 变体仍未整体通过：新增的树、无子 Chat 请求断言均已通过，但随后 `POST /api/chief/reports` 返回 `chief-report-unassociated`。我用 `209774b7` 的改动前测试文件对当前构建复跑，得到同一失败，证明不是本票改动引入；该路径属于 chief 报告关联/pi 夹具问题，超出本票范围，未修复。
- 视觉/响应式 H1 人类验收未执行（本票自动范围外）。
- 未新增后端集成测试；`target` 的后端透传由 omp 浏览器用例端到端覆盖。
