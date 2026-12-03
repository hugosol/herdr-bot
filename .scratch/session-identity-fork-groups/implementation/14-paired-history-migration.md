# 14: 配对验收页面目标迁移与 durable 隔离

**What to build:** 真实历史页面选择、实际原生恢复/复盘和 HTTP 读回互相印证；迁移后的普通历史可消费，Windows 失败保护及 pi-durable 隔离成立。

**Delivers:** P12, P13, P14, P15, P31, P45, P48, P49, P50, P51, P52, P53, P54, P55, P56, P47, P58

**Test owner for:** P12, P13, P14, P15, P31, P45, P48, P49, P50, P51, P52, P53, P54, P55, P56, P47, P58（只负责下方覆盖分区中本票条目的测试/人工确认；不认领其他票场景，承诺整体须全部分区完成。）

**Blocked by:** 06：切换重连与关闭使用新的接入生命周期, 08：恢复消息与终端操作核验具体运行目标, 09：历史页面按组展示并明确选择 session, 10：维护窗口内安全迁移普通历史

**Repositories:** bot, toolkit, tester

**Status:** ready-for-agent

来源：[approved contract](../contract.md)、[spec](../spec.md)。采用 ADR 0022；不执行 ADR 0021 的旧重连/身份切换或账本重置规则。

## Acceptance criteria

- [ ] 多个组和多个未分组记录，分支事实不同及缺失项分别展示/读回；页面修改共享备忘后重新加载正确，身份不变。
- [ ] 同名同目录干扰记录下，页面明确选择各 session 的 Resume/Retro，实际加载或复盘所选原生文件和身份；请求体、标签或 argv 不单独证明实际目标。
- [ ] Rerun 分支配置各异，表单、发起结果和授权三者一致；缺可靠事实不借其他分支，新的发起无旧 workflow execution。
- [ ] 启动未就绪及输入拒绝的页面状态、HTTP 结果、保留终端与历史分别观察，不将已启动计为已提交，不扩大为额外人工页面验收。
- [ ] 真实 Windows 临时文件执行迁移，独立字节样本证明备份、较晚整条胜出、时间相同首条胜出、跨 agent 对照、保留非重复与业务引用、不伪造分支配置、二次及加新记录重跑。
- [ ] 备份/写入/替换失败、混合/未知/损坏输入及缺维护确认逐项验证；不实际停生产写入方，不把用户确认称为自动探测；原始字节、备份和隔离文件完整。
- [ ] 迁移前后 durable 目录及原生文件隔离证据；公开 durable 历史、运行占用与恢复的必要定向回归保持原契约，不用 connect-bot 资格解释 durable 占用。
- [ ] 页面、HTTP、截图及原生目标/迁移证据不含 token；页面、运行目标和新历史格式消费者均为单一新契约。

- [ ] 本票覆盖的产品、直接调用方与现有断言同步迁移；完成实现及本票全部自动检查后再交付，不以人工待验收暂停其他可执行工作。
- [ ] 不修改 pi-durable 产品契约、不部署不兼容中间版本；不得操作用户真实数据、现有进程/会话或真实模型，也不执行真实关机。

## Coverage partition

每行是一个独立覆盖分区，Ticket 与 Test owner 相同且唯一。列出本票所涉及承诺的全部分区；其他票分区不是本票新增依赖。开发票交付本地公开行为，配对票验证相应 seam 的跨仓实际效果，不能互相替代。人工例外仅 P32/P33，未获用户确认仍未验证。

| Promise | Coverage item | Ticket | Test owner |
|---|---|---|---|
| P12 | HTTP/文件读回：同组不同标题、目录、原生文件及发起事实，缺可靠事实项 | 01 | 01 |
| P12 | 页面交互：同组分支独立元数据与缺可靠事实项，展示及选择不借其他分支配置 | 09 | 09 |
| P12 | 真实页面选分支、HTTP 及实际原生目标，元数据不同与缺失对照 | 14 | 14 |
| P13 | 页面交互：备忘修改后 HTTP 读回、再加载和身份不变 | 09 | 09 |
| P13 | 真实浏览器修改备忘、HTTP 读回、重载及身份不变 | 14 | 14 |
| P14 | 页面交互：多组、多缺省归属逐条展示，空值不成组 | 09 | 09 |
| P14 | 真实浏览器多组/多未分组逐条展示与截图 | 14 | 14 |
| P15 | 页面交互：同名同目录干扰下显式选择并提交 Resume/Retro 身份 | 09 | 09 |
| P15 | 后端公开操作：精确原生文件/身份、归属核验与错误拒绝 | 08 | 08 |
| P15 | 真实页面选同名同目录干扰记录，实际恢复/复盘对象配对 | 14 | 14 |
| P31 | 页面/HTTP：分支独立发起事实、缺失项、Rerun 新授权对照 | 09 | 09 |
| P31 | 真实页面 Rerun 预填、实际发起及无原 workflow execution | 14 | 14 |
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
| P48 | 迁移命令样本：原始备份字节一致，备份失败原文件不变 | 10 | 10 |
| P48 | 真实 Windows 备份与独立原字节、备份失败保护 | 14 | 14 |
| P49 | 迁移命令样本：跨 agent、冲突整条、较晚胜出和同时间首条胜出 | 10 | 10 |
| P49 | 真实 Windows 迁移跨 agent/较晚整条/同时间首条与 HTTP 消费 | 14 | 14 |
| P50 | 迁移命令样本：非重复/Chat 元数据/业务文件引用独立前后对照 | 10 | 10 |
| P50 | 真实 Windows 迁移后逐项业务文件/引用保留及公开读回 | 14 | 14 |
| P51 | 迁移命令样本：旧组配置为空或明确来源，非分支独立确认 | 10 | 10 |
| P51 | 迁移结果公开消费无分支伪确认，来源可追溯或为空 | 14 | 14 |
| P52 | 迁移命令样本：新格式二次运行与加合法新记录后再运行归属稳定 | 10 | 10 |
| P52 | 真实 Windows 迁移重复及加新记录后重跑，公开归属稳定 | 14 | 14 |
| P53 | 迁移命令样本：写入/替换阶段失败，原历史与备份完整 | 10 | 10 |
| P53 | 真实 Windows 写入/替换失败后原历史可读和备份完好 | 14 | 14 |
| P54 | 迁移命令样本：混合/未知/损坏逐类拒绝且字节不变，合法重复不误拒 | 10 | 10 |
| P54 | 真实 Windows 混合/未知/损坏拒绝及字节不变，重复项合法 | 14 | 14 |
| P55 | 迁移入口：维护确认缺失拒绝、显式确认仅表明声明，不扫描进程 | 10 | 10 |
| P55 | 真实迁移 CLI 缺确认拒绝/维护声明反馈，不生产停机、不宣称在线迁移 | 14 | 14 |
| P56 | 迁移前后独立 durable 目录与原生文件隔离，不读取改写 | 10 | 10 |
| P56 | durable 公开历史/独占运行/恢复定向回归及迁移隔离文件证据 | 14 | 14 |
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

- `cargo test --manifest-path backend/Cargo.toml --test session_history session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test history_memo session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_resume session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test chat_source_boundary session_identity_fork_groups`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable session_identity_fork_groups`
- `node --test scripts/migrate-chat-identity.test.mjs`
- `npm --prefix frontend test -- tests/chats/historyRecords.test.tsx tests/chats/chatCreation.test.tsx`
- `npm --prefix frontend run test:browser -- --grep session-identity-fork-groups --workers=1`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable reads_committed_sqlite_without_a_writer_after_release_and_restart`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable resumes_same_conversation_with_the_actual_options_and_never_replays_initial_input`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable refuses_concurrent_writers_while_starting_and_across_backends`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable refuses_resume_during_release_and_keeps_the_writer_until_exit_is_confirmed`

### toolkit worktree

从 `$TOOLKIT` 运行：

- `bun run typecheck`
- `bun run check:integrations`
- `bun test tests/connect-bot tests/workflow-chat -t session-identity-fork-groups`

### tester worktree

从 `$TESTER` 运行（本票交付以下入口）：

- `python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$TOOLKIT" accept-session-identity-history-migration.test.py`
- `python run.py --herdr-bot-worktree "$BOT" accept-session-identity-history-migration --toolkit-worktree "$TOOLKIT" --backend "$BACKEND" --isolated-config "$INSTALLATIONS" --hosts all --cases all --evidence-dir "$EVIDENCE"`

退出码均为零、所要求测试非零执行、逐场景覆盖完整且清理无误才通过。设施自测不替代业务场景；三个仓库检查记录分别保留。

完成报告逐项列出本票实际命令、结果、覆盖和证据定位；未运行、失败、清理失败及人工未确认分别报告，不把计划或其他版本日志当成通过。

调度按阻塞票完成后的 frontier 进行；票据合入与后台集成结果分别遵循调度器现有规则，不增加全局最终门禁。所有协议参与方必须匹配后才可另行申请部署授权。
