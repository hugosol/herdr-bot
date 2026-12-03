# 11: 双宿主初始化生命周期与资源配对验收

**What to build:** 在真实双宿主中观察每次进入、失败重试和退出后的能力，证明统一初始化契约在实际消费者中成立，且重试不重放业务写入。

**Delivers:** P34, P35, P36, P37, P38, P47, P58

**Test owner for:** P34, P35, P36, P37, P38, P47, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 02：统一每次进入的初始化与资源清理, 03：补全真实原生身份与 fork 来源取证, 06：切换重连与关闭使用新的接入生命周期

**Repositories:** bot, toolkit, tester

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] OMP/Pi 分别执行 A → B → A、同身份树内导航、失败后重试、关闭后再进入；每次观察公开能力和自有资源可用性及释放，不仅计数。
- [ ] 一扩展成功另一失败时，仅失败者重试，成功扩展资源持续可用；失败尝试先清理，无并行初始化或已销毁资源复用。
- [ ] 分别先耗尽重试次数和总时间，预算包含等待且不重置；明确重试可开新预算，迟到结果不能更改新生命周期。
- [ ] 只读初始化注入失败，公开 HTTP/持久读回证明登记、分组及其他业务写入未重放；登记回执不明确分区由 15 测试。
- [ ] 覆盖 framework 与所有受影响扩展的实际公开消费者；迁移旧一次初始化断言，不把独立 dock 旧结果当新契约证明。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P34 | 公开扩展：A→B→A 三次进入与树内导航，公开功能/资源证明 | 02 | 02 |
| P34 | 原生 A→B→A/树内导航，以功能和资源可用性证明 | 11 | 11 |
| P35 | 公开扩展：只读初始化失败重试与业务写入分离 | 02 | 02 |
| P35 | 原生只读初始化故障重试，真实 HTTP 与持久数据证明无写入重放 | 11 | 11 |
| P35 | 真实登记回执丢失后只读重试不重复登记或业务写入 | 15 | 15 |
| P36 | 公开扩展：切换/失败/关闭清理后重入、资源再建且不并行 | 02 | 02 |
| P36 | 原生切换、失败及关闭后重入，公开能力与资源释放/重建 | 11 | 11 |
| P37 | 公开扩展：局部失败重试不重跑成功者，资源连续可用 | 02 | 02 |
| P37 | 原生多扩展局部失败，仅失败者重试、成功者资源连续 | 11 | 11 |
| P38 | 可控时间：次数先耗尽/时间先耗尽，总预算含等待且不重置 | 02 | 02 |
| P38 | 双宿主次数与总时间分别耗尽，实际期限/配置及反馈 | 11 | 11 |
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

- `cargo test --manifest-path backend/Cargo.toml --test session_write_boundary session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test connect_history_failures session_identity_fork_groups`

### toolkit worktree

从 `$TOOLKIT` 运行：

- `bun run typecheck`
- `bun run check:integrations`
- `bun test tests/framework tests/connect-bot tests/workflow-chat -t session-identity-fork-groups`

### tester worktree

从 `$TESTER` 运行（本票交付以下入口）：

- `python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$TOOLKIT" accept-session-identity-lifecycle.test.py`
- `python run.py --herdr-bot-worktree "$BOT" accept-session-identity-lifecycle --toolkit-worktree "$TOOLKIT" --backend "$BACKEND" --isolated-config "$INSTALLATIONS" --hosts all --cases all --evidence-dir "$EVIDENCE"`

退出码均为零、所要求测试非零执行、逐场景覆盖完整且清理无误才通过。设施自测不替代业务场景；三个仓库检查记录分别保留。

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
