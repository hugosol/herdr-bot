# 11: 并行对话与工具展示跨仓验收

**What to build:** 在真实浏览器中验证并行对话、重连、输入去重和实际工具调用摘要，准备 H1 的真实多轮对话操作与证据记录。

**Delivers:** P11, P12, P13, P14, P15, P28, P29, P30, P31, P32, P42, P44（AUTO）

**Test owner for:** H1 的真实多轮证据准备（P14）；人工执行及确认归 14，本票不代签。

**Blocked by:** 06: 四工具执行与单行调用摘要, 09: 刷新重连与同次提交去重

**Repositories:** bot, tester

**Status:** ready-for-agent

**Owner type:** 跨仓联调／验收

## Acceptance criteria

- [ ] 逐项覆盖本票 Coverage partition；驱动实际交付页面，不用注入状态、替换处理器或模拟 UI 代替用户操作。
- [ ] 每个 Chat 使用不同固定文本及受控分段响应，独立捕获接收方、后台成功/失败和持续进度；真实工具效果与页面摘要分别取证。
- [ ] 刷新、关闭再开、断流重连及回执丢失分别记录进程身份、持久输入和请求；历史工具行重载不重复。
- [ ] 工具五种状态区分真实执行可达项和只验证渲染的视图夹具；done 错误、缺结果、同名不同目录、可选参数、多行/长命令及摘要哨兵均有独立用例。
- [ ] 准备 H1 多轮步骤、固定初始指示和后续输入、独立预期、公开身份和脱敏记录模板；不发出真实模型请求。
- [ ] 注册独立场景 accept-pi-durable-interaction-tools 及同名设施自测；本票拥有上述高层用例，不把缺格转移给人工验收。

## Contract 与执行边界

依据协调仓的 [approved contract](../contract.md) 和 [spec](../spec.md)，保留 S1（实际页面及公开 HTTP/事件流）、S2（真实本机执行与持久效果）、S3（模型/认证 interface）；不得另建测试专用产品 API、改变已批准 seam 或由实现反算预期。

只操作本轮独占进程、目录、SQLite、端口和测试凭据；自动场景使用受控 provider，不读取用户常用 auth、不请求真实模型。Windows 退出证明使用事先取得的进程句柄；清理未确认不能算通过。无外部副作用恰好一次、强杀零数据丢失、权限沙箱或 Linux 已适配保证。

产品定向测试与高层契约测试是不同观察边界。下列 Coverage partition 的 owner 对对应高层用例负责；产品票仍须对自己的行为写定向测试并通过，不能等联调票替自己补测试。H1/H2 以外的自动可达工作不得交给人工或因人工验收未开始而暂停。

## Coverage partition

下表每项由本票唯一拥有；AUTO 与 H1/H2 为不同分区。多个实现贡献票不产生多个高层测试 owner。

| Promise | Coverage item | 实现贡献票 | 测试／验收 owner |
| --- | --- | --- | --- |
| P11 | 切 tab 后后台持续进度 | 05 | 11 |
| P12 | 固定草稿隔离、分别发送和接收方 | 05 | 11 |
| P13 | 并行成功/失败提示归属 | 05 | 11 |
| P14 | 受控分段响应及多轮输入 | 05 | 11 |
| P15 | 刷新、断流重连、关闭重开：进程/持久正文/输入计数 | 09 | 11 |
| P28 | 实时多次进度更新同一行 | 06, 08, 09 | 11 |
| P28 | 历史重载不重复行 | 06, 08, 09 | 11 |
| P28 | 重连不重复行 | 06, 08, 09 | 11 |
| P29 | 不同目录同名文件、read 可选范围、bash 超时和多行/长命令 | 06 | 11 |
| P30 | 实际工具可达状态；其余状态夹具只证明渲染 | 06 | 11 |
| P31 | done 错误结果及缺结果 | 06 | 11 |
| P32 | 摘要排除写入/编辑/返回内容哨兵 | 06 | 11 |
| P42 | 固定 requestId、丢失回执、查询和重传，独立输入/请求计数 | 09 | 11 |
| P44 | 四个真实工具的独占文件字节和命令效果 | 06 | 11 |

## 跨仓执行与分别通过标准

本票 owner 可修改 bot 和 tester 两个参与 worktree，修复本票暴露的对应产品问题并保留原失败。只使用本票 worktree 的源码和产物，不使用集成仓或别票产物；本票是普通 implementation 票，阻塞票首次合入后即可调度，不等待其后台 integration。不得另加一轮统一最终门禁。

将 `$BOT`、`$TESTER` 设为本票两个 worktree 的绝对路径，`$env:HERDR_BOT_WORKTREE = $BOT`，`$env:CARGO_TARGET_DIR` 为 bot 独占绝对构建目录；`$BACKEND` 指向该目录构建的 herdr-bot.exe，`$NODE`、`$CHROME` 为显式选择的本机安装，`$EVIDENCE` 为源码与构建目录之外尚不存在的独占目录。记录两仓 revision、锁文件和安装版本；禁止自动发现用户凭据。

### bot 检查

从 `$BOT` 根分别运行以下受影响测试分组（每个组独立记录执行数和退出码）：

- `cargo test --manifest-path backend/Cargo.toml --test pi_durable interaction`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable tools`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable reconnect`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:interaction"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:tools"`
- `npm --prefix frontend test -- --testNamePattern "pi-durable:reconnect"`

测试完成后，从同一 bot 根执行 `npm --prefix frontend run build`，再执行 `cargo build --manifest-path backend/Cargo.toml --locked --bin herdr-bot`，保留 Cargo 来源文件及产物版本。业务验收期间不得同时复用该 Cargo target 构建或运行 Cargo 测试。

### tester 检查

本票交付并注册下列新场景及设施自测，名称是本票的交付约定，不是现有通过结果。场景参数必须绑定以上 worktree/安装/产物，所有业务操作仍跨 S1–S3：

- 从 `$TESTER` 根：`python self_test.py --herdr-bot-worktree "$BOT" accept-pi-durable-interaction-tools.test.py`。
- 从 `$TESTER` 根：`python run.py --herdr-bot-worktree "$BOT" accept-pi-durable-interaction-tools --backend "$BACKEND" --node "$NODE" --chrome "$CHROME" --cases all --evidence-dir "$EVIDENCE"`。
- 实现场景的 `--help`、命名 case 选择与 `all` 完整覆盖判定；过滤子集仅用于诊断，不返回整票通过。设施自测验证证据缺格、错误传播、worktree/产物绑定和清理失败，而不冒充业务通过。

### 完成判据

bot 定向检查与构建、tester 设施自测、tester 全部本组业务 case 三类结果必须**分别通过**，逐项记录命令、原始 stdout/stderr、退出码、非零执行数、失败与清理结果。任一缺依赖、缺格、跳过、零用例或清理未确认均不能闭票；全仓 suite 不能替代本组检查。

证据包含两仓来源、实际页面/HTTP/事件观察、受控 provider 请求、适用的 SQLite/文件独立事实及进程退出观察；每项 Coverage partition 关联 case 和证据位置。保留失败，不用重试覆盖原失败。summary 必须将 AUTO、H1/H2、设施自测和未验证项分开，人工确认初始始终为 pending。
