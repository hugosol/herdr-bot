# 13: 双宿主完整就绪输入拒绝与自动压缩验收

**What to build:** 以真实 input 进入路径和独立 provider 传输证明未就绪输入不会执行，失败可恢复而不重放；为真实模型人工试用准备完整材料。

**Delivers:** P32, P33, P39, P40, P41, P42, P43, P44, P45, P47, P57, P58

**Test owner for:** P32, P33, P39, P40, P41, P42, P43, P44, P45, P47, P57, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 07：在原生 input 边界等待完整就绪

**Repositories:** bot, toolkit, tester

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 首次受管输入分别延迟身份初始化、接入资格、必要角色上下文；未就绪期间 provider 无请求，放行首请求含独立预期上下文。
- [ ] fork/Resume 后旧就绪状态不放行，新资格及角色上下文实际进入请求，初始任务及 Skill 不重放；P30 全部重连路径归 15。
- [ ] 分别卡住初始化、接入、角色并验证宿主认可的失败/超时拒绝及原因；接入和角色不能在初始化后无限等待。
- [ ] 不 Resume 直接明确重试，旧输入不自动执行，随后只新输入执行。旧尝试成功/失败分别迟到并切换，原输入取消且不会由新 session 结果放行。
- [ ] 在初始化、接入、角色等待时分别执行重试和关闭，确认实际作用和后续普通输入行为；故障不自动关闭降级。
- [ ] 普通请求与实际达到压缩条件的输入各自取证，独立 provider 确认未放行输入不触发对应压缩；报告明确列未经 input 的内部触发未覆盖，不扩大流量阻断承诺。
- [ ] 输入拒绝仍保留原生终端和历史可操作、没有对应提交；页面保留证据归 14。准备 P32/P33 的 OMP/Pi 身份资格预期、上下文、无重放步骤、脱敏自动证据及结果模板，材料留在实施产物，人工由 16/17 签收。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P32 | 公开 input：分别延迟身份初始化、接入、角色后才放行首输入 | 07 | 07 |
| P32 | OMP/Pi 首轮分别延迟三个就绪条件，provider 无请求及放行后预期上下文 | 13 | 13 |
| P32 | 人工真实模型：OMP 首次受管输入、Pi 首次受管输入，两格用户确认 | 16 | 16 |
| P33 | 公开 input：fork/Resume 重新确认当前资格/上下文，不沿旧就绪 | 07 | 07 |
| P33 | OMP/Pi fork/Resume 当前上下文与新资格请求、无初始任务重放 | 13 | 13 |
| P33 | 人工真实模型：OMP/Pi × fork/Resume 四格用户确认 | 17 | 17 |
| P39 | 公开 input：分别卡住接入和角色，在完整就绪期限内拒绝 | 07 | 07 |
| P39 | 真实双宿主卡接入/角色分别在期限内拒绝 | 13 | 13 |
| P40 | adapter input：失败/超时返回原生拒绝结果，不抛异常放行 | 07 | 07 |
| P40 | 真实双宿主失败/超时均原生拒绝，provider 无该输入请求且原因明确 | 13 | 13 |
| P41 | 公开 input：不 Resume 明确重试开启新预算，只执行新输入 | 07 | 07 |
| P41 | 真实双宿主明确重试且不 Resume，旧输入无重放、只新提交执行 | 13 | 13 |
| P42 | 公开 input：旧成功和旧失败分别迟到，切换取消旧输入 | 07 | 07 |
| P42 | 真实双宿主等待中切换，旧成功/失败迟到分别不能放行 | 13 | 13 |
| P43 | 公开 input：初始化/接入/角色三个等待阶段的重试与关闭命令 | 07 | 07 |
| P43 | 真实双宿主三个等待阶段重试/关闭实际生效及后续输入 | 13 | 13 |
| P44 | adapter input：普通与实际输入触发压缩均不得早于就绪 | 07 | 07 |
| P44 | 真实双宿主普通请求与达到压缩阈值的输入独立传输归因 | 13 | 13 |
| P45 | 页面交互：已启动/已接入/已提交及失败/未确认反馈区别 | 09 | 09 |
| P45 | 原生输入拒绝后终端历史可操作、无对应提交 | 13 | 13 |
| P45 | 真实页面对启动未就绪/输入拒绝反馈，HTTP/终端/持久历史保留 | 14 | 14 |
| P45 | 真实启动未就绪时保留已启动与历史、不虚报输入提交 | 15 | 15 |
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
| P57 | 公开 input/adapter 契约范围：不声称全内部流量阻断 | 07 | 07 |
| P57 | 普通/该输入触发压缩分开归因，报告明确未经 input 内部路径未覆盖 | 13 | 13 |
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

- `cargo test --manifest-path backend/Cargo.toml --test chat_creation session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test connect_history_failures session_identity_fork_groups`

### toolkit worktree

从 `$TOOLKIT` 运行：

- `bun run typecheck`
- `bun run check:integrations`
- `bun test tests/framework tests/connect-bot tests/workflow-chat -t session-identity-fork-groups`

### tester worktree

从 `$TESTER` 运行（本票交付以下入口）：

- `python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$TOOLKIT" accept-session-identity-input.test.py`
- `python run.py --herdr-bot-worktree "$BOT" accept-session-identity-input --toolkit-worktree "$TOOLKIT" --backend "$BACKEND" --isolated-config "$INSTALLATIONS" --hosts all --cases all --evidence-dir "$EVIDENCE"`

退出码均为零、所要求测试非零执行、逐场景覆盖完整且清理无误才通过。设施自测不替代业务场景；三个仓库检查记录分别保留。

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
