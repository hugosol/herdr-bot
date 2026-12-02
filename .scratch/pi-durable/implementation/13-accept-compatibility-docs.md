# 13: 旧 herdr 路径兼容与支持说明

**What to build:** 保证新增裸连能力不放宽既有 herdr 发起与恢复的接入契约，并向用户准确说明 Windows 支持范围和 Linux 限制。

**Delivers:** P40, P41

**Blocked by:** 04: Pi 认证与失败可见性, 06: 四工具执行与单行调用摘要, 09: 刷新重连与同次提交去重

**Repositories:** bot, tester

**Status:** ready-for-agent

**Owner type:** 跨仓联调／验收

## Acceptance criteria

- [ ] 对受影响的既有公开发起与历史 Resume 验收执行定向回归；必须继续区分原生恢复事实、启动事实和 connect-bot 接入资格，接入未确认不能显示成功或自动重复启动。
- [ ] 复用已有公开验收用例及独立预期；不得通过改写旧契约、删掉失败断言或把 durable 假装登记为 connect-bot 来变绿。
- [ ] 用户文档说明 Linux 未适配；建议 systemd/cgroup，解释整个服务 cgroup 不等于 per-Chat 隔离释放，PR_SET_PDEATHSIG 只约束配置过的直接子进程且不能覆盖全部后代。
- [ ] 文档明确工具无权限沙箱、强杀不是副作用回滚且未持久化片段可能丢失；不宣称 Linux 验收已通过。
- [ ] 核对词汇表和 ADR 0021 对裸连/托管路径的范围说明一致，ADR 0020 的 Suite 宿主隔离不放宽。
- [ ] 注册独立场景 accept-pi-durable-compatibility 及同名设施自测，以现有受影响用例组成定向清单；不得以全仓 suite 绿灯代替原发起/恢复的独立证据。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## Coverage partition

下表每项由本票唯一拥有；AUTO 与 H1/H2 为不同分区。多个实现贡献票不产生多个高层测试 owner。

| Promise | Coverage item | 实现贡献票 | 测试／验收 owner |
| --- | --- | --- | --- |
| P40 | Linux 未适配与 systemd/cgroup/PDEATHSIG 限制的用户说明 | 13 | 13 |
| P41 | 旧公开发起/恢复定向回归，接入未确认不得成功 | 13 | 13 |

## 跨仓执行与分别通过标准

本票 owner 可修改 bot 和 tester 两个参与 worktree，修复本票暴露的对应产品问题并保留原失败。只使用本票 worktree 的源码和产物，不使用集成仓或别票产物；本票是普通 implementation 票，阻塞票首次合入后即可调度，不等待其后台 integration。不得另加一轮统一最终门禁。

将 `$BOT`、`$TESTER` 设为本票两个 worktree 的绝对路径，`$env:HERDR_BOT_WORKTREE = $BOT`，`$env:CARGO_TARGET_DIR` 为 bot 独占绝对构建目录；`$BACKEND` 指向该目录构建的 herdr-bot.exe，`$NODE`、`$CHROME` 为显式选择的本机安装，`$EVIDENCE` 为源码与构建目录之外尚不存在的独占目录。记录两仓 revision、锁文件和安装版本；禁止自动发现用户凭据。

### bot 检查

从 `$BOT` 根分别运行以下受影响测试分组（每个组独立记录执行数和退出码）：

- `cargo test --manifest-path backend/Cargo.toml --test pi_durable launch`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable auth_errors`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable tools`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable history_resume`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable reconnect`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:launch"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:auth_errors"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:tools"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:history_resume"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:reconnect"`
- 既有回归：`cargo test --manifest-path backend/Cargo.toml --test chat_creation a_timed_out_submission`、同 target 的 `launch_boundary_keeps_started`；以及 `cargo test --manifest-path backend/Cargo.toml --test chat_resume`、`--test chat_resume_environment`、`--test chat_resume_timeout`。保留既有公开用例判据，本票新增的定向选择清单还须覆盖实际受影响的旧页面发起/恢复行为。

测试完成后，从同一 bot 根执行 `npm --prefix frontend run build`，再执行 `cargo build --manifest-path backend/Cargo.toml --locked --bin herdr-bot`，保留 Cargo 来源文件及产物版本。业务验收期间不得同时复用该 Cargo target 构建或运行 Cargo 测试。

### tester 检查

本票交付并注册下列新场景及设施自测，名称是本票的交付约定，不是现有通过结果。场景参数必须绑定以上 worktree/安装/产物，所有业务操作仍跨 S1–S3：

- 从 `$TESTER` 根：`python self_test.py --herdr-bot-worktree "$BOT" accept-pi-durable-compatibility.test.py`。
- 从 `$TESTER` 根：`python run.py --herdr-bot-worktree "$BOT" accept-pi-durable-compatibility --backend "$BACKEND" --node "$NODE" --chrome "$CHROME" --cases all --evidence-dir "$EVIDENCE"`。
- 实现场景的 `--help`、命名 case 选择与 `all` 完整覆盖判定；过滤子集仅用于诊断，不返回整票通过。设施自测验证证据缺格、错误传播、worktree/产物绑定和清理失败，而不冒充业务通过。

### 完成判据

bot 定向检查与构建、tester 设施自测、tester 全部本组业务 case 三类结果必须**分别通过**，逐项记录命令、原始 stdout/stderr、退出码、非零执行数、失败与清理结果。任一缺依赖、缺格、跳过、零用例或清理未确认均不能闭票；全仓 suite 不能替代本组检查。

证据包含两仓来源、实际页面/HTTP/事件观察、受控 provider 请求、适用的 SQLite/文件独立事实及进程退出观察；每项 Coverage partition 关联 case 和证据位置。保留失败，不用重试覆盖原失败。summary 必须将 AUTO、H1/H2、设施自测和未验证项分开，人工确认初始始终为 pending。
