# 08: 恢复消息与终端操作核验具体运行目标

**What to build:** 恢复、复盘、消息投递及终端定位使用明确选中的 session 并核验实际运行身份；不依赖 Chat 显示顺序或同名目录。

**Delivers:** P15, P16, P58

**Test owner for:** P15, P16, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 04：原子授予双重独占资格并隔离旧请求

**Repositories:** bot

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 明确记录归属、agent 类型及原生文件头核验；缺失、损坏、错配目标明确失败，不改选其他记录。
- [ ] Chat 便捷操作只能解析唯一有效登记并再次核验具体目标；身份切换后的陈旧目标不能接收或被定位。
- [ ] 目标 session 或 Chat 在线/离线保留时拒绝第二接入；并发 Resume 不重复发起，未知启动回执不能自动重发。
- [ ] 所有恢复、复盘、消息和终端定位消费者使用新身份；真实安装宿主接收与定位证据归 12/14，本票受控外部错误不冒充原生结果。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P15 | 页面交互：同名同目录干扰下显式选择并提交 Resume/Retro 身份 | 09 | 09 |
| P15 | 后端公开操作：精确原生文件/身份、归属核验与错误拒绝 | 08 | 08 |
| P15 | 真实页面选同名同目录干扰记录，实际恢复/复盘对象配对 | 14 | 14 |
| P16 | 公开操作/受控错误：当前身份核验及陈旧目标明确拒绝 | 08 | 08 |
| P16 | 真实消息接收 session/终端定位，切换与陈旧目标负对照 | 12 | 12 |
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

- `cargo test --manifest-path backend/Cargo.toml --test chat_resume session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume_concurrency session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume_omp session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume_pi session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume_timeout session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_source_boundary session_identity_fork_groups`

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
