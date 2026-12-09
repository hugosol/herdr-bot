# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-05-node-execution-virtual-edgesmd-8154",
  "heads": {
    "coordinator": "3a72f292fbbfa5c62274a364fd9474c73f2fab0d"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

## 集成验收结果（05 node execution virtual edges）

### 1. worktree / branch 接管与同步结果

- worktree：`C:/Users/hugos/AppData/Local/Temp/hyper-ticket-zeF7O3`
- branch：`hyper/pi-durable-conversation-tree/05-node-execution-virtual-edges-ce2b2f-d8a5bef50d35`
- HEAD：`209774b7`（宿主反向同步的集成提交）→ 新增 `3a72f292`
- 无遗留合并：`MERGE_HEAD` / `CHERRY_PICK_HEAD` 均不存在；`git status --porcelain` 为空。
- 提交树核对：`git diff --stat 297cadcc HEAD` 仅显示修复提交的 3 个文件，无冲突残留。
- 与当前 `dev`（`7b3fa968`）做只读 `git merge-tree --write-tree dev HEAD` 模拟：退出码 0，无冲突。

### 2. 提交的修复

`3a72f292 Repair backend regressions exposed by integration`（+8/-78，3 文件）
- `backend/tests/chats/chat_creation_detached.rs`：删除已退役的 pi/omp chief 关联场景（该场景在保存 chief Task 时必然返回 `task-role-retired`，与本票无关的基线红）。
- `backend/src/herdr/launch.rs`：接受 launch 已关闭后到达的 exited 报告。
- `backend/tests/app/shared_observation.rs`：按登记顺序断言，不再按随机 chat id 排序。

该提交与 01 分支的 `526efc26` 内容相同；Main 已通知基线修复在其他分支完成，避免重复实现，故保留已有 `3a72f292`，未再展开新修复。

### 3. 项目全局测试（herdr-bot，仅本票 worktree）

| 检查 | 命令 | 结果 |
|---|---|---|
| pi-durable 纯投影/转写 | `node --test pi-durable/*.test.mjs` | 14/14 pass |
| 前端全局 | `npm --prefix frontend test` | 45 files / 414 tests pass |
| 票据前端定向 | `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx` | 28/28 pass |
| 后端全局 | `node scripts/test-backend.mjs --binary-jobs 1 --test-threads 2`（`CARGO_TARGET_DIR=<本 worktree>/backend/target`、`CARGO_BUILD_JOBS=2`、`CARGO_INCREMENTAL=0`） | **PASSED**：81 个二进制 + doctest 全过，0 failed，588s |
| 票据 native_scheduler | `cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler` | 10/10 pass |
| 浏览器构建+全局验收 | `npm --prefix frontend run test:browser:build -- --workers=4`（`NATIVE_WORKFLOW_MODULE=C:/Users/hugos/AppData/Local/Temp/hyper-ticket-native/durable-workflow.mjs`，pi-pidgin 94ef3a7 构建） | 构建成功；337 passed / **22 failed** / 1 skipped |

后端首次并行运行时 rustc 因 Windows 分页文件不足（`os error 1455`，mmap 大 rlib）触发 ICE；降低为串行 `--binary-jobs 1 --test-threads 2` 后全量通过，覆盖未变。

### 4. 浏览器失败判定

- **本票浏览器覆盖通过**：`nativeScheduler.spec.ts` 的 pi/omp 两个真实 external 端点用例均 `ok`（2/2），`durableInteraction` 浏览器用例通过。
- 22 个失败均不经过本票新增的 node execution/virtual edge 路径：集中在 app 导航（pi-durable 对话 tab 导致 selected-tab 定位歧义）、native 批准确认协议（bundle/pi-pidgin 与旧断言漂移）、Task/Suite/Scheduler 管理、stale selection 等既有用例。
- `nativeExternal`、`nativeWorkflow` 单独串行复跑仍确定性失败（失败发生在批准/启动步骤，早于会话树渲染），说明不是并行负载或本票 diff 引起。
- 这些用例所依赖的代码不在 `297cadcc`/`3a72f292` 改动范围内；未修改或弱化它们，以免越界并与其他票的基线修复重复。此为跨票基线红，建议由相应票或宿主的后续合并处理。

### 5. 约束遵守

未操作集成工作区、未切换分支、未新建 worktree、未 reset/丢工作、未调用 retro、未直接合入 `dev`；全部修复已提交到本票原开发分支，工作区干净。
