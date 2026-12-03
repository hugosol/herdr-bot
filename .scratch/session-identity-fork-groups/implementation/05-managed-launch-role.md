# 05: 真实接入后确认受管发起与角色

**What to build:** 可信受管发起先保存本次预期事实，真实身份、分组和独占资格确认后才建立 Chat 业务关联；冲突或不确定结果明确反馈。

**Delivers:** P20, P28, P29, P46, P58

**Test owner for:** P20, P28, P29, P46, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 04：原子授予双重独占资格并隔离旧请求

**Repositories:** bot

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 延迟身份、分组及接入时不能提前生成必然有效的 Chat 或正式关联；已有启动记录可独立读回。
- [ ] 取得资格可使用 Chat 当前 chief、manager、node 角色，仍校验 claim 与 execution；分组、Task 名称及模型自报不能赋权。
- [ ] 预期角色与既有角色冲突明确拒绝且原角色不变；普通手动接入只可使用既有角色。
- [ ] 分组持久化失败或登记响应丢失不能宣称完整就绪，不自动重复不明确写入；业务消费者及启动阶段输出同步切换。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P20 | HTTP 授权：chief/manager/node 合法与越权，claim/execution 和分组非授权对照 | 05 | 05 |
| P20 | 原生 chief/manager/node 真工具合法与越权对照、独立业务读回 | 15 | 15 |
| P28 | 公开启动阶段：延迟真实身份/接入，可信启动记录与正式关联分开 | 05 | 05 |
| P28 | 真实受管发起延迟身份/资格，启动记录与正式关联时间线 | 15 | 15 |
| P29 | HTTP 角色冲突与手动接入对照：不覆盖角色，Task/模型自报不赋权 | 05 | 05 |
| P29 | 真实受管冲突与手动接入对照、既有角色不覆盖，Task/模型不能赋权 | 15 | 15 |
| P46 | HTTP 故障：分组持久化失败、登记回执丢失的真实结果与非就绪 | 05 | 05 |
| P46 | 真实分组持久写入失败/登记回执丢失，非就绪反馈与 provider 未放行 | 15 | 15 |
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

从本票 bot worktree 根运行 `cargo check --manifest-path backend/Cargo.toml --all-targets`；下列定向测试必须实际执行非零用例并全部通过。新增或迁移的本轮用例使用 `session_identity_fork_groups` 名称前缀，保留其他既有用例。

- `cargo test --manifest-path backend/Cargo.toml --test chat_creation session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_creation_detached session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chief_authority session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chief_delegation session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test connect_history_failures session_identity_fork_groups`

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
