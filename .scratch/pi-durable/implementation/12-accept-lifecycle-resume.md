# 12: 生命周期、恢复与单写者跨仓验收

**What to build:** 通过真实 Windows 进程、持久状态和公开操作证明中止、释放、恢复及单写者保证，并准备 H2 的真实对话恢复验收材料。

**Delivers:** P16, P17, P18, P19, P20, P21, P22, P23, P24, P25, P26, P27, P38, P39, P46, P47, P48, P50（AUTO）

**Test owner for:** H2 的恢复证据准备（P23, P24）；人工执行及确认归 15，本票不代签。

**Blocked by:** 08: 持久历史、显式 Resume 与单写者

**Repositories:** bot, tester

**Status:** ready-for-agent

**Owner type:** 跨仓联调／验收

## Acceptance criteria

- [ ] 逐项覆盖本票 Coverage partition；实际产品后端退出及强杀必须预先持有 Node 和工具后代句柄，并等待其真实退出，不使用原型或模拟 OS adapter 替代。
- [ ] 中止包含正在执行与排队输入、aborting 等待、完成后原实例新输入、中止失败仍可强制释放；释放目标时另一 Chat 保持可交互。
- [ ] 释放未确认时保留可见错误和占用；独立 HTTP 调用者和第二后端竞争同一存储，覆盖启动未确认、启动/释放交错和 Resume，观察实际写入 Harness。
- [ ] 以真实 SQLite 已提交记录验证释放和强杀后历史；修改来源 Task、移除原 cwd、缺失/损坏/不完整存储分别独立取证。
- [ ] 后端启动/只读历史无工具或模型执行；显式 Resume 可继续未完成工作但不重跑已 abort 工作、不重发初始输入；旧实例迟到事件无污染。
- [ ] 准备 H2 原 Chat 身份、实际选项、恢复前后记录、初始输入计数核对步骤和脱敏证据模板；实际 H1 Chat 由用户完成 14 后提供，本票不以缺少它暂停自动工作。
- [ ] 注册独立场景 accept-pi-durable-lifecycle-resume 及同名设施自测。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## Coverage partition

下表每项由本票唯一拥有；AUTO 与 H1/H2 为不同分区。多个实现贡献票不产生多个高层测试 owner。

| Promise | Coverage item | 实现贡献票 | 测试／验收 owner |
| --- | --- | --- | --- |
| P16 | 确定等待点 abort、排队撤回、完成前 aborting | 07 | 12 |
| P17 | 中止完成原实例接收新输入 | 07 | 12 |
| P18 | 并行 Chat 操作归属 | 05, 07, 08 | 12 |
| P18 | 操作后切 tab 不改目标 | 05, 07, 08 | 12 |
| P18 | 旧运行实例迟到事件 | 05, 07, 08 | 12 |
| P19 | 目标 Node/工具后代句柄退出、另一 Chat 继续 | 07 | 12 |
| P20 | 真实退出后移除 tab、相邻选择、空工作区仍有历史 | 07 | 12 |
| P21 | 释放未确认保留错误/tab/占用、并发 Resume 拒绝 | 07, 08 | 12 |
| P22 | SQLite 已提交记录经释放、强杀、后端重启可读 | 08 | 12 |
| P23 | 修改来源 Task 后保持身份/状态/实际选项，显式继续未完成工作 | 08 | 12 |
| P24 | 独立请求捕获和持久初始输入计数 | 08 | 12 |
| P25 | 已打开 Resume 聚焦，不新增实例 | 08 | 12 |
| P26 | 独立调用者竞争、启动释放交错、第二后端同存储，实际单写者 | 08 | 12 |
| P27 | 后端启动与只读历史不执行待恢复工作 | 08 | 12 |
| P38 | 实际产品后端正常退出及强杀，预持句柄确认全部所属后代退出 | 02 | 12 |
| P39 | 产品绑定失败，未执行业务且实际进程退出 | 02 | 12 |
| P46 | abort 确认后释放/重启/Resume 无旧工作重跑 | 08 | 12 |
| P47 | 原 cwd 缺失，拒绝且无替代目录执行、历史保留 | 08 | 12 |
| P48 | 存储缺失/损坏/不完整初始化，无替换或静默新建 | 08 | 12 |
| P50 | abort 失败或未完成仍能真实强制释放 | 07 | 12 |

## 跨仓执行与分别通过标准

本票 owner 可修改 bot 和 tester 两个参与 worktree，修复本票暴露的对应产品问题并保留原失败。只使用本票 worktree 的源码和产物，不使用集成仓或别票产物；本票是普通 implementation 票，阻塞票首次合入后即可调度，不等待其后台 integration。不得另加一轮统一最终门禁。

将 `$BOT`、`$TESTER` 设为本票两个 worktree 的绝对路径，`$env:HERDR_BOT_WORKTREE = $BOT`，`$env:CARGO_TARGET_DIR` 为 bot 独占绝对构建目录；`$BACKEND` 指向该目录构建的 herdr-bot.exe，`$NODE`、`$CHROME` 为显式选择的本机安装，`$EVIDENCE` 为源码与构建目录之外尚不存在的独占目录。记录两仓 revision、锁文件和安装版本；禁止自动发现用户凭据。

### bot 检查

从 `$BOT` 根分别运行以下受影响测试分组（每个组独立记录执行数和退出码）：

- `cargo test --manifest-path backend/Cargo.toml --test pi_durable windows_owned_runtime`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable runtime`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable abort_release`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable history_resume`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:abort_release"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:history_resume"`

测试完成后，从同一 bot 根执行 `npm --prefix frontend run build`，再执行 `cargo build --manifest-path backend/Cargo.toml --locked --bin herdr-bot`，保留 Cargo 来源文件及产物版本。业务验收期间不得同时复用该 Cargo target 构建或运行 Cargo 测试。

### tester 检查

本票交付并注册下列新场景及设施自测，名称是本票的交付约定，不是现有通过结果。场景参数必须绑定以上 worktree/安装/产物，所有业务操作仍跨 S1–S3：

- 从 `$TESTER` 根：`python self_test.py --herdr-bot-worktree "$BOT" accept-pi-durable-lifecycle-resume.test.py`。
- 从 `$TESTER` 根：`python run.py --herdr-bot-worktree "$BOT" accept-pi-durable-lifecycle-resume --backend "$BACKEND" --node "$NODE" --chrome "$CHROME" --cases all --evidence-dir "$EVIDENCE"`。
- 实现场景的 `--help`、命名 case 选择与 `all` 完整覆盖判定；过滤子集仅用于诊断，不返回整票通过。设施自测验证证据缺格、错误传播、worktree/产物绑定和清理失败，而不冒充业务通过。

### 完成判据

bot 定向检查与构建、tester 设施自测、tester 全部本组业务 case 三类结果必须**分别通过**，逐项记录命令、原始 stdout/stderr、退出码、非零执行数、失败与清理结果。任一缺依赖、缺格、跳过、零用例或清理未确认均不能闭票；全仓 suite 不能替代本组检查。

证据包含两仓来源、实际页面/HTTP/事件观察、受控 provider 请求、适用的 SQLite/文件独立事实及进程退出观察；每项 Coverage partition 关联 case 和证据位置。保留失败，不用重试覆盖原失败。summary 必须将 AUTO、H1/H2、设施自测和未验证项分开，人工确认初始始终为 pending。
