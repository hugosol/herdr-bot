# 12: 配对验收原生分组接入竞争与关闭

**What to build:** 真实 OMP/Pi 原生身份、来源与 herdr-bot 持久读回配对；证明重连稳定、分组可信、竞争明确、旧凭据隔离以及关闭反馈真实。

**Delivers:** P01, P02, P04, P05, P07, P08, P09, P10, P11, P16, P17, P18, P19, P21, P22, P23, P24, P25, P26, P27, P47, P58

**Test owner for:** P01, P02, P04, P05, P07, P08, P10, P11, P16, P17, P18, P21, P22, P23, P24, P25, P26, P27, P47, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 06：切换重连与关闭使用新的接入生命周期, 08：恢复消息与终端操作核验具体运行目标

**Repositories:** bot, toolkit, tester

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 首次登记、重连、换进程恢复和冲突来源分别验证；多级 fork 经过未接入祖先、明确根和来源未知对照，不产生虚假祖先记录或临时组。
- [ ] 原生 fork、/new、切换无关历史及非当前来源查询，分别比对真实来源与后端归属；Pi 真实未落盘会话与无可信事实对照；subagent 不进入主 Chat。
- [ ] 来源未知/不可读/失败/循环有界结束；来源恢复后同身份补全正确且不重复。P06 的根并发纯后端用例归 01，不在本票重复认领。
- [ ] 同 session 并发、重复 connect、恢复竞争、同组不同 session 及占用期间 Resume 分别取证；释放后让另一合法申请先成功，新分支拒绝且旧 token 失效。
- [ ] 身份切换后的消息投递及终端定位核对真实接收 session/原生目标；陈旧目标明确失败，受控 CLI 回执不能冒充真实定位。
- [ ] 旧 token、心跳、注销、审批和报告逐种投递，公开读回新接入及业务事实不变；离线保留恢复、超时清除和实际后端重启分别验证。
- [ ] 主动关闭后无后续心跳或业务发送，普通新输入实际到达 provider 而无资格业务拒绝；历史角色备忘保留，重连复用记录。丢注销回执时核对本地未确认与远端实际占用，不靠同组新资格推断释放。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P01 | HTTP/重启样本：复合身份去重、重连、另一 agent 与同名同目录对照 | 01 | 01 |
| P01 | 真实双宿主首次接入、重连及换进程恢复与持久读回 | 12 | 12 |
| P02 | 持久样本：原归属与冲突来源、切回及重连读回 | 01 | 01 |
| P02 | 真实双宿主切回/重连冲突来源不改已知组 | 12 | 12 |
| P04 | 来源样本：多级链经过未接入祖先、祖先无虚假记录 | 01 | 01 |
| P04 | 真实 fork 来源链经过未接入祖先并读回当前归属 | 12 | 12 |
| P05 | 来源样本：自身根、来源根及 unknown 对照 | 01 | 01 |
| P05 | 原生明确根/来源根/unknown 对照与后端关联 | 12 | 12 |
| P07 | 独立 unknown/不可读/查询失败/循环样本，有界结束无临时组 | 01 | 01 |
| P07 | 配对来源未知、不可读、失败、循环时有界无临时 Chat | 12 | 12 |
| P08 | 同身份先未知后可查：有限/明确重试后补归属且不重复 | 01 | 01 |
| P08 | 原生来源恢复后有限/明确重试正确归组、身份不重复 | 12 | 12 |
| P09 | 真实 fork、/new、无关历史切换各自来源事实与归组，不推断刚离开的身份 | 12 | 12 |
| P10 | adapter 公开取证：可信内存 header 与无可信事实，fork/root/unknown | 03 | 03 |
| P10 | 真实 Pi 未落盘与无可信事实对照，经 adapter 到后端语义 | 12 | 12 |
| P11 | adapter 公开取证：subagent 生成关系与真实 fork 对照 | 03 | 03 |
| P11 | 真实 subagent 与 fork 对照，主 Chat 无生成伪记录 | 12 | 12 |
| P16 | 公开操作/受控错误：当前身份核验及陈旧目标明确拒绝 | 08 | 08 |
| P16 | 真实消息接收 session/终端定位，切换与陈旧目标负对照 | 12 | 12 |
| P17 | HTTP 并发：同 session 登记、重复 connect、恢复竞争，成功资格与失败结果 | 04 | 04 |
| P17 | 双宿主实际 connect/恢复竞争及重复 connect，最多一有效 session 接入 | 12 | 12 |
| P18 | HTTP 并发：同 Chat 不同 session、占用时 Resume，无队列抢占或绕组 | 04 | 04 |
| P18 | 同组不同原生 session 并发及占用期间 Resume，不抢占排队绕组 | 12 | 12 |
| P19 | 真实切换释放后另一合法申请先成功，新 fork 拒绝且旧凭据失效 | 12 | 12 |
| P21 | HTTP 旧请求矩阵：token、心跳、注销、审批、报告与新业务事实读回 | 04 | 04 |
| P21 | 原生换接入后旧 token/心跳/注销/审批/报告逐项配对独立读回 | 12 | 12 |
| P22 | 可控时间：在线期限后继续双占用/业务拒绝，有效心跳恢复 | 04 | 04 |
| P22 | 真实接入跨在线期限继续占用，业务拒绝/心跳恢复 | 12 | 12 |
| P23 | 可控时间：保留期限清除后他者重申请，旧 token 不复活 | 04 | 04 |
| P23 | 真实接入跨保留期限清除后他者申请，旧 token 不能恢复 | 12 | 12 |
| P24 | 公开扩展行为：主动关闭停止本地心跳与业务，不删除历史角色 | 06 | 06 |
| P24 | 原生关闭后无心跳/业务、角色备忘历史保留、重新接入原记录 | 12 | 12 |
| P25 | 公开扩展行为：主动关闭仅解除普通对话限制，不绕后端业务授权 | 06 | 06 |
| P25 | 原生关闭后普通输入实际到 provider，同时无资格业务后端拒绝 | 12 | 12 |
| P26 | 公开扩展行为：注销回执丢失时反馈未确认，无假释放宣称 | 06 | 06 |
| P26 | 真实注销回执丢失：本地未确认与远端实际占用配对 | 12 | 12 |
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

本票是普通跨仓集成/验收票，所有者可修改所列三个仓库以修复本票覆盖的产品与测试问题；不是只收集报告，也不是额外最终门禁。阻塞票首次合入即可调度，不等待其后台集成结束。每票使用自己的三个 worktree、产物和独占证据目录，不借其他票已构建二进制或集成仓运行状态。

实施并注册下列具名 tester 场景及同名设施自测；这些是本票要求交付的新入口，不声称当前已经存在。复用现有隔离/provider/原生观察设施，不新增测试专用生产 interface。每个场景独立声明所有 coverage case；过滤运行仅用于诊断，不得返回整票通过。对相应旧验收断言和消费者做干净切换，不保留旧兼容模式。

在 PowerShell 中把 `$BOT`、`$TOOLKIT`、`$TESTER` 设为本票对应仓库 worktree 的绝对路径，`$INSTALLATIONS` 为显式自有安装声明，`$EVIDENCE` 为源码/构建目录外尚不存在的短路径。记录各仓 revision、源码/锁文件哈希、安装版本、实际命令、非零用例数、stdout/stderr 和各自退出码。设置 `$env:HERDR_BOT_WORKTREE=$BOT`、`$env:HERDR_BOT_REPO=$BOT`、`$env:CARGO_TARGET_DIR=(Join-Path $BOT 'backend/target-session-identity')`，后者必须为本票独占绝对路径。

先完成对应仓库定向检查，再从 `$BOT` 执行 `npm --prefix frontend run build` 和 `cargo build --manifest-path backend/Cargo.toml --locked --bin herdr-bot --example safe_shutdown_shell --example recovery_herdr_proxy`，保留 Cargo depfile 和产物哈希；业务期间不并发运行会改写此 target 的构建/测试。`$BACKEND` 指向该目录的生产 herdr-bot.exe；需要 toolkit 后端 docks 时 `$env:HERDR_BOT_BINARY` 只指向同一 worktree 的 safe_shutdown_shell.exe，不能触发真实关机。依赖按各仓锁文件和 Bun 1.4.4 安装。

业务仅使用本轮独占真实 OMP/Pi、Herdr 及本地数值回环受控 provider，声明安装路径且不读取用户配置或模型凭据。原生身份由真实操作产生，不手发事件、写原生历史或改页面状态伪造成功。页面证据使用真实控件操作；文件语义用真实 Windows 文件；时间预算用可控时间及受限观察，不长睡眠。所有预期来自独立样本/手工例子，不调用被测实现生成预期。

每格独立记录公开结果、原生事实、provider 实际请求（适用时）、持久文件及来源，脱敏归档。本票负责扫描本票全部证据，已知 token 仅留在私有内存/必要授权传输，不进入证据正文、命令、日志、截图、SSE、历史或模型请求。失败、未运行和清理错误分开保留；缺双宿主格、缺实际效果或所属进程未确认退出均非通过。不用目录可删除或根进程退出冒充整个所属进程退出。受控 provider 只证明机制，不证明真实模型试用。

各仓检查必须分别通过；全局套件不能替代以下具名检查。

### bot worktree

从 `$BOT` 运行：

- `cargo test --manifest-path backend/Cargo.toml --test chat_identity session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test session_expiry session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test session_write_boundary session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume_concurrency session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test runtime_data session_identity_fork_groups`

### toolkit worktree

从 `$TOOLKIT` 运行：

- `bun run typecheck`
- `bun run check:integrations`
- `bun test tests/framework tests/connect-bot tests/workflow-chat -t session-identity-fork-groups`

### tester worktree

从 `$TESTER` 运行（本票交付以下入口）：

- `python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$TOOLKIT" accept-session-identity-admission.test.py`
- `python run.py --herdr-bot-worktree "$BOT" accept-session-identity-admission --toolkit-worktree "$TOOLKIT" --backend "$BACKEND" --isolated-config "$INSTALLATIONS" --hosts all --cases all --evidence-dir "$EVIDENCE"`

退出码均为零、所要求测试非零执行、逐场景覆盖完整且清理无误才通过。设施自测不替代业务场景；三个仓库检查记录分别保留。

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
