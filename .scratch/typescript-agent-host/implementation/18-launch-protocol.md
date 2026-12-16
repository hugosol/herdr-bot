# 18: 联调并一次性切换配套启动协议

**What to build:** 在同一张联调票中切换两端通信和配套夹具。所有新进程只使用本次 launchId，旧进程仍可在原生界面工作。

**Delivers:** P20, P60

**Blocked by:** 11, 12, 13, 14, 16, 17

**Repositories:** bot, pidgin, tester

**Status:** ready-for-agent

**Seams:** S2、S3、S5、S6

**Owner:** 跨仓联调／验收负责人；负责本票跨仓用例，可修改所列参与仓库。

## 验收条件

- [ ] P20：取消公共 targetId 的环境传递、通信和必填校验。真实新发起及新进程 Resume 的 launchId 均独立；同一身份连续两轮交错上报身份、ready、登记和结束，首轮迟到事件不能推进、授权或撤销第二轮。
- [ ] P60：旧双关联、只有旧目标、不完整上报分别拒绝受管资格；普通合法登记仅缺端口按 P23 处理。无旧终端输入、无双协议回退、不杀存活旧进程。
- [ ] 同步迁移受影响的两仓调用方、原生 dock 和 tester 驱动。复跑 11–14 的业务专项，用本票配套版本和独立证据目录，仍由原票持有各用例，不复制断言。
- [ ] 单票负责配套变更与三仓检查；依赖按首次合入调度，不等待背景集成或人为签收。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

配对时 HERDR_BOT_REPO 指向 $BOT，HERDR_BOT_METADATA 指向其交付 Task 选项目录文件，HERDR_BOT_BINARY 只指向本轮 safe_shutdown_shell；$Backend 另指生产后端。

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

三类结果不可互相替代。仅从本票各 worktree 根执行；$BOT、$PIDGIN、$TESTER 均为对应 worktree 绝对路径，$Backend 指向本票构建的生产后端，$Config 为显式自有安装声明，$Evidence 为尚不存在的仓外绝对目录。

**bot**：使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test chat_identity --test session_events --test chat_resume_timeout`。在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。保留产物来源与 Cargo 依赖记录，业务运行期间不复用构建目录。

**pidgin**：在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH18` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。配对 dock 只接同票安全关机壳；独立集成另按本仓约定执行 `bun run test`，全仓结果不能替代上述专项。在该根执行 `bun run build:native-workflow -- --outfile "$Workflow"`，将输出绝对路径作为本次隔离配置的 native workflow 模块。

**tester**：本票负责实现并登记专项 `accept-agent-host-protocol` 及对应自测，优先复用现有隔离与取证设施。从 $TESTER 执行 `bun install --frozen-lockfile`、`python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$PIDGIN" accept-agent-host-protocol.test.py`，再执行 `python run.py --herdr-bot-worktree "$BOT" accept-agent-host-protocol --toolkit-worktree "$PIDGIN" --backend "$Backend" --isolated-config "$Config" --cases all --evidence-dir "$Evidence"`。

按仓保留 revision、锁文件、版本、命令、原始脱敏输出、退出码与逐格证据索引。各仓检查分别为零退出且用例非空、无缺格或跳过、每项独立判据满足、所属进程清理已确认才通过。自测、筛选子集、旧实验和受控故障不能证明真实宿主通过。首次失败和清理失败分别保留，不重试业务或模型操作。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
