# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "05-node-execution-virtual-edgesmd-27f0236a-e250-",
  "heads": {
    "coordinator": "297cadcce1f3867a1ce094c5a53923cd22abd004"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

## 交付结果

**Commit:** `297cadcce1` — Project node execution and render virtual node edges in the session tree  
**Worktree:** clean，已交还。

### 实现行为

- `pi-durable/native-projection.mjs`：为每个已派发 node 投影 `execution`（`kind` + 已有 `conversationId`/`chatId`/`pid`）；launch 回执未返回时保持 `{kind}`（script/external/end）或 `{kind:'native', conversationId}`，剥离内部 `childCallId`，未派发 node 不产生 `execution`。未新增任何持久字段。
- `SessionTree.tsx`：`native` execution 渲染为 Map manager conversation 边（子 call 行）；`external`/`script`/`end` 渲染为细虚线 virtual 边 + 末端 node 端点（button）。virtual 边本身无交互/不可聚焦；failed、unknown 端点保留 status；end 与其他 node 共用同一端点结构与样式，无特殊样式。
- `chatController.ts`：新增 `DurableNodeExecution` 类型与快照校验。
- `durable-chat.css`：virtual 边与端点样式（无按 kind 的样式分支）。

### 验收项与证据

| 验收项 | 证据 |
|---|---|
| execution 出现在 frame，含 pending 形状，无新持久字段 | `native-projection.test.mjs` 新测试：pending `{kind:'external'}`/`{kind:'script'}`/`{kind:'end'}`，回执后带 `chatId`/`pid`，native 带 `conversationId`，剥离 `childCallId`，未派发 node 精确等于 `{nodeId,status}` |
| external/script/end → virtual 边 + 端点；native → conversation 边 | `durableInteraction.test.tsx` 两个树测试；浏览器 `nativeScheduler.spec.ts` |
| virtual 边不可选中，点击/键盘只作用于端点，不切换正文 | 页面测试：每个节点仅一个 button，点击边与端点后正文不变，Tab 离开该分支 |
| Map 边无 node 端点、无端点详情 | 页面测试断言 `节点 first` 按钮与“详情”均不存在；浏览器断言 native `nested` 无端点 |
| failed/unknown 端点保留 status | 页面测试 `failed`、`unknown` 端点及文本 |
| end 无特殊边视觉 | 页面测试：end 端点与 script/external 同构、无 kind 标记；CSS 无 kind 分支 |
| 未派发 node 只在运行概要 | 页面测试断言树中不存在、展开概要后可见 |
| 页面 mock 覆盖 script/end、failed/unknown、未派发 | 上述页面测试 |
| nativeScheduler 浏览器覆盖真实 external 端点 | 浏览器测试断言 `节点 worker completed` 端点可见可聚焦；REST workflow 断言 native/external `execution` 实际投影 |

### 实际运行验证

- `node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs` → 6 pass；`node --test pi-durable/*.test.mjs` → 14 pass。
- `npm --prefix frontend test` → 45 files / 414 tests pass。
- `node frontend/node_modules/typescript/bin/tsc --noEmit -p frontend` → clean。
- `npm --prefix frontend run build` → 成功。
- `npx playwright test browser-tests/chats/creation/nativeScheduler.spec.ts`（`NATIVE_WORKFLOW_MODULE` 指向本地构建的 pi-pidgin bundle；`CARGO_TARGET_DIR` 复用主仓已构建后端二进制，本票未改后端源码）→ pi/omp 2 tests pass。
- 红灯记录：投影测试先因 `execution: undefined` 失败；virtual-edge 测试先因节点无端点按钮失败。

### 未验证/限制

- 未运行完整 `npm --prefix frontend run test:browser:build`（全浏览器套件）；仅运行本票相关 `nativeScheduler` spec。
- H1 人工视觉/响应式检查（1440/768/390 截图、动画 trace）未执行；end 边视觉仅有结构等价自动覆盖。
- 端点详情展开属于 06 票，本票端点按钮刻意暂无详情行为。
- 未运行后端测试（本票无后端改动）。
