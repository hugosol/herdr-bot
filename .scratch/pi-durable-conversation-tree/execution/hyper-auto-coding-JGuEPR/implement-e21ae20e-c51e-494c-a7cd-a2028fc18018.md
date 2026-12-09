# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "08-phase-animation-and-reduced-motionmd-a054bb53",
  "heads": {
    "coordinator": "5abefdde9f7d7aa9e534921dffb57f1e32cd3b6c"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

## 完成报告

**票据**：`08-phase-animation-and-reduced-motion.md`  
**提交**：`5abefdde Project conversation phases and animate the session tree`  
**worktree**：干净（`git status` 无输出），未操作集成分支或其他票据/报告。

### 交付行为

- `pi.live` → 每个已加载 conversation 的 `phase`：`generating`、`tools`、`waiting`、`after-run`、`idle`、`failed`。
- native projection 仅读取根 conversation 与 `workflow.calls` 中出现的 conversation；使用 `harness.snapshot(LiveDoc, id, context)` 单次读取，不建立 watch、不扫描历史、不预取其他 conversation；`pi.live` 提交只触发对应 conversation 的相位重读。
- 后端 `View` 转发 `phases`，无新增持久字段。
- 会话树：`generating`/`tools` 边有流动动画；`waiting`/`after-run`/`idle`/`failed` 静态文字；virtual 边永不参与相位动画；`prefers-reduced-motion` 下仅显示静态文字。
- focus 切换只改 focused watch：未 focused 的 conversation 继续运行并更新相位，不发送 abort。

### 验收证据

| 验收项 | 证据 |
|---|---|
| 投影 phase 出现在 frame，不新增持久字段 | `pi-durable/native-projection.test.mjs`（phase 分类 + 仅读已加载 id + `watch` 调用即失败）；另用真实 SDK Harness 临时探针验证非 focused 子 conversation 的 `snapshot` 与 live 提交后帧更新为 `tools`，探针已删除 |
| generating/tools 动画，其余静态 | `frontend/tests/chats/durableInteraction.test.tsx` phase 渲染测试；CSS 仅对 `generating`/`tools` 挂动画 |
| virtual 边无动画 | 同一测试断言 virtual 节点内无 `.durable-tree-flow`/`.durable-tree-phase`；浏览器测试同断言 |
| reduced motion 静态 | `durablePhaseAnimation.spec.ts`：`emulateMedia({reducedMotion:'reduce'})` 后 computed `animationName === 'none'`，静态文字仍可见 |
| focus 不 abort、未 focused 相位持续更新 | 后端 focus 驱动测试断言无 abort 命令且 conversation 17 在 focus 到 23 后仍更新为 `waiting`；页面 mock 测试与浏览器测试均验证 phase 更新且无 abort 请求 |
| 只读已加载树内 conversation | 投影测试断言读取 id 精确为 `[1..6]`，未加载的 99 不读、不重绘 |
| 页面 mock + computed animation | 单元页面 mock 覆盖六种 phase；浏览器 route-mock 页面覆盖 reduced motion，运行边 `durable-tree-flow`、waiting 边 `none` |

### 实际运行的验证

- `node --test`（`pi-durable`）：17 passed。
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable`：53 passed。
- `cargo check --manifest-path backend/Cargo.toml --all-targets`：通过。
- `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx`：37 passed。
- `npm --prefix frontend run build`：通过（tsc + vite）。
- `npm --prefix frontend run test:browser -- chats/creation/durablePhaseAnimation.spec.ts`：1 passed。
- `npm --prefix frontend run test:browser -- chats/creation/durableInteraction.spec.ts`：3 passed（真实后端/SSE 回归）。
- `npm --prefix frontend run test:browser:partition`：通过。

TDD 红证据：投影测试在实现前因 `phases` undefined 失败；reduced-motion 浏览器测试在 CSS 特异性修复前失败（预期 `none`、实际 `durable-tree-flow`）。

### 未完成/未验证

- 未运行完整 `test:browser:build`（包含依赖外部 native fixture/环境的全部浏览器专项），仅运行本票专项与既有 durable 交互专项。
- 未启动真实 native Map 的完整端到端运行（真实模型/provider + backend + 页面）；真实 SDK 投影探针只验证 projection 读取与提交观察，不替代原生工作流验收。
- H1 人工视觉验收（运行边/waiting 边录屏或截图）仍需人工完成；自动化侧已提供 computed style 证据。
