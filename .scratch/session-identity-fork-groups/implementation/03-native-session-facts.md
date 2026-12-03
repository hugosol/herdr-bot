# 03: 补全真实原生身份与 fork 来源取证

**What to build:** OMP 与 Pi adapter 从可信宿主事实报告原生身份和来源，当前 Pi 会话未落盘也不靠猜测分组；主从生成关系与 fork 分开。

**Delivers:** P10, P11, P58

**Test owner for:** P10, P11, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** None (can start immediately)

**Repositories:** toolkit

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 保留 fork、root、unknown 三种来源结果；非当前 session 查询与当前会话查询都使用可信原生事实。
- [ ] Pi 当前未落盘时使用可信内存 header；缺文件、只有 lineage 链接或没有可信事实不能推导 root 或复制历史。
- [ ] 生成 subagent 与真实 fork 对照，不向主 session 发送虚假的身份切换；来源解析不把刚离开的 session 当证据。
- [ ] 框架不解释 Pi 文件格式；适配层调用方同步迁移，不增加测试专用生产查询入口。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P10 | adapter 公开取证：可信内存 header 与无可信事实，fork/root/unknown | 03 | 03 |
| P10 | 真实 Pi 未落盘与无可信事实对照，经 adapter 到后端语义 | 12 | 12 |
| P11 | adapter 公开取证：subagent 生成关系与真实 fork 对照 | 03 | 03 |
| P11 | 真实 subagent 与 fork 对照，主 Chat 无生成伪记录 | 12 | 12 |
| P58 | 历史模型、存取及公开 DTO 直接调用方干净切换 | 01 | 01 |
| P58 | framework 与所有受影响扩展统一初始化契约迁移 | 02 | 02 |
| P58 | OMP/Pi adapter 原生事实调用方迁移 | 03 | 03 |
| P58 | 登记、资格、授权、SSE 和状态消费者迁移 | 04 | 04 |
| P58 | 可信启动、角色、关联消费者迁移 | 05 | 05 |
| P58 | connect-bot/workflow/chief/manager/node/报告请求消费者迁移 | 06 | 06 |
| P58 | input、拒绝、重试与完整就绪消费者迁移 | 07 | 07 |
| P58 | 历史页面/controllers/运行状态呈现消费者迁移 | 09 | 09 |
| P58 | 恢复、复盘、消息、终端目标消费者迁移 | 08 | 08 |
| P58 | 迁移命令与新持久格式消费者切换，删除旧重置路径 | 10 | 10 |
| P58 | 统一初始化消费者双宿主配对定向回归 | 11 | 11 |
| P58 | 身份/来源/接入及运行投递消费者配对回归 | 12 | 12 |
| P58 | input/拒绝/管理命令/压缩消费者配对回归 | 13 | 13 |
| P58 | 页面/恢复/复盘/Rerun/迁移消费者配对回归 | 14 | 14 |
| P58 | 受管发起/角色/审批报告消费者配对回归 | 15 | 15 |

## Verification and evidence

从本票 toolkit worktree 根运行 `bun run typecheck`、`bun run check:integrations`；对本票覆盖的公开消费者运行下列定向测试，测试名使用 `session-identity-fork-groups` 前缀，实际执行数必须大于零。

- `bun test tests/framework/pi-fork-source.test.ts tests/framework/omp-fork-source.test.ts tests/framework/pi-session-facts.test.ts tests/framework/session-fork-source.test.ts tests/framework/pi-subagent-integration.test.ts -t session-identity-fork-groups`

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
