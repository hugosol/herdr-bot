# 10: 发起、认证与失败矩阵跨仓验收

**What to build:** 从真实交付页面和公开请求验证 Task 发起、实际选项、认证与失败反馈，并准备 H1 所需的认证兼容验收材料。

**Delivers:** P1, P2, P3, P4, P5, P6, P7, P8, P9, P10, P33, P34, P35, P36, P37, P43, P45, P49（AUTO）

**Test owner for:** H1 的认证/发起证据准备（P3, P7, P9, P33, P34）；人工执行及确认归 14，本票不代签。

**Blocked by:** 04: Pi 认证与失败可见性, 06: 四工具执行与单行调用摘要

**Repositories:** bot, tester

**Status:** ready-for-agent

**Owner type:** 跨仓联调／验收

## Acceptance criteria

- [ ] 逐项覆盖本票 Coverage partition；用真实 Node/Harness、SQLite、四工具和受控 provider，不能用启动参数、配置回显或伪造产品状态代替实际效果。
- [ ] P4 以独占 zone 内实际工具观察和预先指定的文件效果验证 cwd；P6/P7 以独立请求捕获核对输入、模型及思考级别。
- [ ] 认证并发和失败只用独占测试凭据；成功/失败哨兵扫描页面、事件、日志、元数据，并保留受控出站请求证明未回退。
- [ ] 准备 H1 的指定 auth 路径选择步骤、Node/durable/provider 版本、非敏感模型配置摘要、独立预期、脱敏记录位置及所需授权；不读取或刷新用户常用认证，不执行真实模型请求。
- [ ] 注册独立场景 accept-pi-durable-launch-auth 及同名设施自测，不依赖其他验收票新建的共享 runner；复用 tester 已有隔离和观察设施。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## Coverage partition

下表每项由本票唯一拥有；AUTO 与 H1/H2 为不同分区。多个实现贡献票不产生多个高层测试 owner。

| Promise | Coverage item | 实现贡献票 | 测试／验收 owner |
| --- | --- | --- | --- |
| P1 | 实际页面导航顺序 | 03 | 10 |
| P2 | 页面保存 agent 与公开读回 | 03 | 10 |
| P3 | 预设发现、真实宿主启动、受控对话 | 03 | 10 |
| P4 | 独占 zone 中实际工具 cwd 与独立文件效果 | 03, 06 | 10 |
| P5 | 固定命名例子与页面比较 | 03 | 10 |
| P6 | 独立初始指示文本与 provider 输入比较 | 03 | 10 |
| P7 | 模型与思考级别的执行请求捕获 | 03 | 10 |
| P8 | Suite/扩展/Skill 页面禁用及直接请求拒绝 | 03 | 10 |
| P9 | herdr-app/connect-bot 缺席的真实 Node/durable 交互 | 02 | 10 |
| P10 | 多个独立发起新增并选中对应 tab | 03 | 10 |
| P33 | 实际 Node 可执行程序 | 02, 04 | 10 |
| P33 | 真实数据根及 SQLite 位置 | 02, 04 | 10 |
| P33 | 独占认证来源的实际适配 | 02, 04 | 10 |
| P34 | 认证适配与受控 provider | 04 | 10 |
| P35 | 独占凭据并发刷新、token 轮换、最终凭据 | 04 | 10 |
| P36 | 成功及失败凭据哨兵：页面/事件/日志/元数据 | 04 | 10 |
| P37 | 缺失、无效、过期刷新失败及无回退出站记录 | 04 | 10 |
| P43 | 缺可执行程序 | 02, 04 | 10 |
| P43 | 不可写存储 | 02, 04 | 10 |
| P43 | 无效模型 | 02, 04 | 10 |
| P43 | 异常退出 | 02, 04 | 10 |
| P43 | 畸形回执 | 02, 04 | 10 |
| P45 | 普通打开/刷新默认入口、旧 chat 不重复列 durable | 03 | 10 |
| P49 | chief/workflow/scheduler/Trigger 等公开入口拒绝且无越权启动 | 03 | 10 |

## 跨仓执行与分别通过标准

本票 owner 可修改 bot 和 tester 两个参与 worktree，修复本票暴露的对应产品问题并保留原失败。只使用本票 worktree 的源码和产物，不使用集成仓或别票产物；本票是普通 implementation 票，阻塞票首次合入后即可调度，不等待其后台 integration。不得另加一轮统一最终门禁。

将 `$BOT`、`$TESTER` 设为本票两个 worktree 的绝对路径，`$env:HERDR_BOT_WORKTREE = $BOT`，`$env:CARGO_TARGET_DIR` 为 bot 独占绝对构建目录；`$BACKEND` 指向该目录构建的 herdr-bot.exe，`$NODE`、`$CHROME` 为显式选择的本机安装，`$EVIDENCE` 为源码与构建目录之外尚不存在的独占目录。记录两仓 revision、锁文件和安装版本；禁止自动发现用户凭据。

### bot 检查

从 `$BOT` 根分别运行以下受影响测试分组（每个组独立记录执行数和退出码）：

- `cargo test --manifest-path backend/Cargo.toml --test pi_durable runtime`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable launch`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable auth_errors`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable tools`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:launch"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:auth_errors"`

测试完成后，从同一 bot 根执行 `npm --prefix frontend run build`，再执行 `cargo build --manifest-path backend/Cargo.toml --locked --bin herdr-bot`，保留 Cargo 来源文件及产物版本。业务验收期间不得同时复用该 Cargo target 构建或运行 Cargo 测试。

### tester 检查

本票交付并注册下列新场景及设施自测，名称是本票的交付约定，不是现有通过结果。场景参数必须绑定以上 worktree/安装/产物，所有业务操作仍跨 S1–S3：

- 从 `$TESTER` 根：`python self_test.py --herdr-bot-worktree "$BOT" accept-pi-durable-launch-auth.test.py`。
- 从 `$TESTER` 根：`python run.py --herdr-bot-worktree "$BOT" accept-pi-durable-launch-auth --backend "$BACKEND" --node "$NODE" --chrome "$CHROME" --cases all --evidence-dir "$EVIDENCE"`。
- 实现场景的 `--help`、命名 case 选择与 `all` 完整覆盖判定；过滤子集仅用于诊断，不返回整票通过。设施自测验证证据缺格、错误传播、worktree/产物绑定和清理失败，而不冒充业务通过。

### 完成判据

bot 定向检查与构建、tester 设施自测、tester 全部本组业务 case 三类结果必须**分别通过**，逐项记录命令、原始 stdout/stderr、退出码、非零执行数、失败与清理结果。任一缺依赖、缺格、跳过、零用例或清理未确认均不能闭票；全仓 suite 不能替代本组检查。

证据包含两仓来源、实际页面/HTTP/事件观察、受控 provider 请求、适用的 SQLite/文件独立事实及进程退出观察；每项 Coverage partition 关联 case 和证据位置。保留失败，不用重试覆盖原失败。summary 必须将 AUTO、H1/H2、设施自测和未验证项分开，人工确认初始始终为 pending。
