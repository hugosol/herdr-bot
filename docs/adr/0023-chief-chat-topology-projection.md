# Chief 发起的 Chat 拓扑是可重建投影

- 状态：accepted；实现已提交（`7cd77680`）；topology 单测通过，真实 delegation/Role::Node 场景待验
- 日期：2026-12-08

herdr-bot 需要知道一个 chief 发起了哪些 Chat、这些 Chat 挂在哪个 Map/Run 节点下，用于报告范围和界面树。过去只能临时遍历 delegation journal 与 Run 记录；journal 不可读时，整个 Resume 会被拖垮，而 Map 产生的执行 Chat 也不在树里。本决策把“chief 发起的 Chat 拓扑”做成可删除、可重建的投影，而不是新的恢复前提。

## 持久来源与投影

| 数据 | 角色 | 位置 |
| --- | --- | --- |
| delegation journal | 持久来源：chief 委派记录 | `session-history.delegations.json` |
| delegation previews | 持久草稿：preview → commit | `session-history.delegations.previews.json` |
| Run 文件 | 持久来源：Run 节点与执行 Chat 关联 | 现有 Run 存储 |
| launch `origin` | 持久来源：区分委派发起与 Task 发起 | Chat launch options |
| chat topology | 可重建投影，不是来源 | `chat-topology.json`，在 pi-durable 数据目录；未配置时 `session-history.topology.json` |

`chat-topology.json` 只保存 `version`、`backfilled` 和 `chats`。每个节点是：

- `chatId`
- `root`：chief Chat ID
- `parent`：`chief { chatId }` 或 `task { runId, nodeId, executionId }`
- `delegationId`
- `sourceTaskId`
- `runId`（可缺省）
- `claimId`
- `createdAt`

根和父节点直接物化，读取树不需要再遍历 journal 或 Run。`ChatNode` 是投影类型，不是 Resume 的输入。

## 写入与重建

- delegation bind 时写入被委派的 Chat。
- 原生 Run 的 `Role::Node` 执行绑定时写入 task 子 Chat。
- 写入幂等：已有节点保留原边和原时间，不用后来的扫描覆盖。
- 缺失或旧版本投影从 delegation journal 和 Run 文件回填；`backfilled` 表示一次性全量回填已完成，后续只合并新记录。
- `GET /api/chief/topology?root=<chiefChatId>` 返回树；投影缺失时可以触发 backfill。
- 投影可以删除后重建；删除不会改变 delegation、Run、launch 或 Resume 的结果。

## Resume 与 journal

- launch options 的 `origin` 记录 `delegation` 或 `task`；Resume 用它决定报告范围，不再通过“猜”delegation ledger 来获得来源。
- journal 不可读时，Resume 只丢失它无法路由的报告范围，不把整个会话恢复判为失败；旧记录没有 `origin` 时才回退查 journal。
- delegation journal 写入 `{ version, records }`；读取仍接受旧的无版本数组，避免迁移阻塞。
- previews 持久化到独立文件，提交时重新解析并比较 digest；不再依赖进程内 HashMap。进程重启后，preview 要么仍有效，要么明确过期。

## 不覆盖与已知边界

- 目前不把 `external_task` 的外部 Business Chat（例如 Map 的 W3 OMP 执行 Chat）作为 topology 的一等节点。`runs/startup.rs` 只在 delegation bind 或 `Role::Node` 时 upsert；外部 Business 路径没有等价写入。
- topology 的 Run backfill 只覆盖现有 Run 列表中的 task-spawned chat；Map 的外部执行 Chat 若不在 Run 列表中，就不会出现在树里。
- 决定（2026-12-08）：外部 Business Chat 保持不纳入。若未来要纳入，必须先为它建立可回填的 durable 来源，再写 topology；只在 `external_task` 启动时 upsert 会让投影丢失后无法重建。
- 因此 topology 不能声称“完整包含一次 Map 的所有执行 Chat”。在补上外部 Business 写入前，界面/报告必须把缺失视为投影范围限制，而不是“没有子 Chat”。
- topology 是投影，允许滞后、丢失和重建；任何恢复、审批、执行决策都不得以它为前提。

## 取舍

- 选择物化 `root`/`parent`：树查询简单，代价是重复保存边；重复是可重建的，来源仍是 journal/Run。
- 选择持久 previews：多一个文件，但重启不再丢审批草稿；previews 仍不是审批结果，commit 时重新解析。
- 选择兼容旧 journal 读取：旧数据不迁移也能启动；写入统一切到版本化形状。
- 不把 topology 当唯一来源：避免第二份事实来源与恢复循环依赖。

## 后果

- 新增 `chat-topology.json` 与 topology 测试；删除它不影响 Resume。
- 旧 journal 继续可读；新写入带版本。
- 外部 Business Chat 是当前缺口；在补写入前，chief 树与 Map 实际执行树可能不一致。
- 提交时间晚于进程启动不证明运行旧代码；工作树未改时，验证版本就是提交版本。投影是否生成取决于是否走到写入路径，不能用提交时间判断。
