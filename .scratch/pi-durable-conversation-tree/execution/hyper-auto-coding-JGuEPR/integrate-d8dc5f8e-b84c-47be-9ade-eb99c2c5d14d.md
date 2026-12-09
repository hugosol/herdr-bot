# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-01-session-tree-and-run-summarymd-0841",
  "heads": {
    "coordinator": "526efc260cf7138377f8a8a6c5cc39bc260945d8"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

当前票据的集成交接已完成，结果如下。

## 结论

- 原开发 worktree `C:/Users/hugos/AppData/Local/Temp/hyper-ticket-gXmk0j`（分支 `hyper/pi-durable-conversation-tree/01-session-tree-and-run-summary-9aceb4-d8a5bef50d35`）已同步到集成提交 `8407ca49`，无遗留合并、工作区干净。
- 本票要求的全部检查通过：后端全量回归、前端全量测试、`pi-durable` 单测、前端/后端产物构建、以及 cross-repo 的 `nativeScheduler` 浏览器验收（Pi + OMP）。
- 集成验收中发现并修复了 3 处既有回归，提交为本票分支上的 `526efc26`。
- 完整浏览器套件（75 文件）仍有 23 个与本票无关的既有失败；本票浏览器验收本身单独运行稳定通过。未修改这些无关文件，逐项证据见下。

## 同步检查

```
git status --porcelain            -> 空
git log --oneline -3              -> 526efc26 / 8407ca49 / c36d9637
MERGE_HEAD                        -> 不存在（无未完成合并）
git diff --stat c36d9637 8407ca49  -> 空（集成未改写票据提交内容）
```
宿主反向同步为 fast-forward，无冲突；`git worktree list` 只有共享 dev 工作树与本票工作树。未操作共享集成目录、未切分支、未新建 worktree、未 reset、未调用 retro、未合入 dev。

## 修复（提交 `526efc26`）

1. `backend/src/herdr/launch.rs`：对已关闭 launch 的 `launch_ended` 退出上报按无操作接受（原返回 409 `launch-mismatch`）。修复 `chat_resume_concurrency::session_identity_fork_groups_pending_resume_cannot_preempt_an_admitted_session`：落败 Resume 被 `session-occupied` 拒绝后 launch 被销毁，原生 agent 正常退出上报被误判为错误。
2. `backend/tests/app/shared_observation.rs`：首帧断言改用服务端契约的注册顺序（`online`→`retained`），移除按随机 `chatId` 排序的错误期望；原断言约 50% 概率失败（单跑通过、全量失败可复现）。
3. `backend/tests/chats/chat_creation_detached.rs`：删除已退役的 pi/omp chief 场景（`taskType: chief` 现按 `task-role-retired` 拒绝，退役覆盖面已由 `tests/chief/chief_entry.rs` 承担）。

## 实测命令与结果

| 命令 | 结果 |
| --- | --- |
| `node scripts/test-backend.mjs`（修复后） | **PASSED**：build 0.2s、binaries 134.8s、doctest 1.4s，0 binaries not dispatched；日志 `%TEMP%\herdr-backend-tests-vXMGgQ` |
| `cargo test --test chat_resume_concurrency --test chat_creation_detached` | 3 passed + 10 passed |
| `cargo test --test shared_observation` | 6 passed（首帧用例重复 8 次均通过） |
| `npm --prefix frontend test`（提交后重跑） | 45 files / **413 tests passed** |
| `npm --prefix frontend run build` | tsc + vite 通过（260 modules） |
| `node --test pi-durable/*.test.mjs` | 13 passed |
| `cargo build --bin herdr-bot --bin herdr-fixture --bin herdr-paths --example safe_shutdown_shell` | 通过 |
| pi-pidgin `bun run build:native-workflow`（候选 bundle 351,819 bytes，仓库 `94ef3a7` 保持干净） | 成功 |
| `NATIVE_WORKFLOW_MODULE=<bundle> npm --prefix frontend run test:browser:build -- chats/creation/nativeScheduler.spec.ts` | **2 passed**（pi 6.6s、omp 4.3s）；单跑复验再次 2 passed（5.5s/4.5s） |
| 同上，不带文件过滤（完整浏览器套件） | 333 passed / 26 failed / 1 skipped（3.2m） |

codebase-memory-mcp：当前目录原本未索引，已创建项目 `C-Users-hugos-AppData-Local-Temp-hyper-ticket-gXmk0j`（fast 模式）。

## 完整浏览器套件的既有失败（未改动，均为本票之外）

- 并行负载下的偶发：完整套件中 `nativeScheduler`(pi)、`durableTools`、`nativeChiefTask`(pi) 失败，单独运行均通过（nativeScheduler 两次全通过）。
- 稳定复现的 native durable 夹具/产品既有问题（单跑仍失败）：`nativeExternal`(2)、`nativeHandoff`(2)、`nativeChiefTask`(omp)、`nativeScripts`、`nativeWorkflow`。观察到的原因分别为嵌套 Map 节点缺 `manager_task_id`、`chief-report-unassociated` 拒绝、拒绝确认后 confirmation 未清空、90s 超时；均为既有后端/native 流程问题，本票前端 diff 不含相关逻辑。
- 与票据无关的确定性失败（`--workers=2` 重跑：93 passed / 16 failed）：`app/navigation`、`scheduler/bots/schedulerBotEditing`、`schedulerBotProblems`、`scheduler/maps/schedulerNodeDeletion`、`schedulerNodeEditing`、`schedulerReload`、`scriptMigrationAcceptance`、`suites/suiteReferences`、`suites`、`tasks/staleSelectionRecovery`(4)、`tasks/taskExtensionLaunch`(2)。例如 `taskExtensionLaunch` 期望 `task-thinking-invalid`，产品返回 `task-thinking-unsupported`；这些属于 dev 基线上其他特性的过期/未同步断言，修复会越过本票范围。
- 判定依据：本票只新增只读会话树/运行概要 UI 与 `nativeScheduler` 夹具；上述失败断言读取的是后端错误码、native 审批/确认生命周期或调度器/套件页面。对本票相关页面回归，`durableTools`、`durableInteraction`、`nativeScheduler` 均通过。

无阻塞项。工作区最终干净（`frontend/test-results`、临时 bundle 已删除；`pi-pidgin` 未改动）。
