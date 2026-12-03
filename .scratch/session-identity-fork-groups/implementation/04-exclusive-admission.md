# 04: 原子授予双重独占资格并隔离旧请求

**What to build:** 后端原子授予具体 session 的 Chat 接入资格，session 和 Chat 各最多一个有效接入；旧凭据不能改变新资格或业务事实。

**Delivers:** P17, P18, P21, P22, P23, P27, P47, P58

**Test owner for:** P17, P18, P21, P22, P23, P27, P47, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 01：独立保存 session 身份与稳定分组

**Repositories:** bot

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 同 session 并发登记、重复 connect、恢复竞争及同组不同 session 竞争分别验证；不排队、不抢占、不新建组绕过占用，Resume 占用时拒绝。
- [ ] 新接入使用新 token；旧 token、心跳、迟到注销、审批和报告均不能刷新、删除或授权新接入，保留 claim/execution 独立校验。
- [ ] 离线保留继续占用但拒绝业务，有效心跳恢复在线；保留期限后清除并允许其他合法 session 申请，旧 token 不能复活。
- [ ] 后端重启使内存资格失效，持久历史、角色和业务引用保留；不新增持久占用账本或进程扫描。
- [ ] 公开 HTTP、SSE、错误及后端日志不泄露 token；迁移所有业务授权、登记和观察调用方，不留仅凭 ID 授权入口。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P17 | HTTP 并发：同 session 登记、重复 connect、恢复竞争，成功资格与失败结果 | 04 | 04 |
| P17 | 双宿主实际 connect/恢复竞争及重复 connect，最多一有效 session 接入 | 12 | 12 |
| P18 | HTTP 并发：同 Chat 不同 session、占用时 Resume，无队列抢占或绕组 | 04 | 04 |
| P18 | 同组不同原生 session 并发及占用期间 Resume，不抢占排队绕组 | 12 | 12 |
| P21 | HTTP 旧请求矩阵：token、心跳、注销、审批、报告与新业务事实读回 | 04 | 04 |
| P21 | 原生换接入后旧 token/心跳/注销/审批/报告逐项配对独立读回 | 12 | 12 |
| P22 | 可控时间：在线期限后继续双占用/业务拒绝，有效心跳恢复 | 04 | 04 |
| P22 | 真实接入跨在线期限继续占用，业务拒绝/心跳恢复 | 12 | 12 |
| P23 | 可控时间：保留期限清除后他者重申请，旧 token 不复活 | 04 | 04 |
| P23 | 真实接入跨保留期限清除后他者申请，旧 token 不能恢复 | 12 | 12 |
| P27 | 独占后端实际重启：旧资格拒绝、持久历史角色及业务引用保留 | 04 | 04 |
| P27 | 独占后端停止/重启后的原生旧 token 拒绝与持久角色历史 | 12 | 12 |
| P47 | 普通历史及根归属持久结果不保存 token | 01 | 01 |
| P47 | 后端 HTTP/SSE/错误/日志凭据不泄露 | 04 | 04 |
| P47 | connect-bot 与业务扩展日志/反馈不泄露 token | 06 | 06 |
| P47 | 角色上下文、input 反馈与模型请求不含 token | 07 | 07 |
| P47 | 页面及其截图/错误/调试输出不含 token | 09 | 09 |
| P47 | 生命周期专项全部脱敏证据 | 11 | 11 |
| P47 | 身份接入专项全部脱敏证据 | 12 | 12 |
| P47 | input/provider/压缩专项全部脱敏证据 | 13 | 13 |
| P47 | 页面迁移/durable 专项全部脱敏证据 | 14 | 14 |
| P47 | 受管发起及角色专项全部脱敏证据 | 15 | 15 |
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

- `cargo test --manifest-path backend/Cargo.toml --test chat_identity session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test session_expiry session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test session_write_boundary session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume_concurrency session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test runtime_data session_identity_fork_groups`

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
