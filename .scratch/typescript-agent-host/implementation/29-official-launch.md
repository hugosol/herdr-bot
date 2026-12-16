# 29: 联调三种官方宿主的启动、参数和实际资源消费

**What to build:** 从本次后端加载官方 TS 实现并运行三宿主 × Pi／OMP，在真实终端和本机 provider 观察实际效果。

**Delivers:** P1, P6, P7, P52

**Test owner for:** P1（客观启动与交互；38 只评体验）

**Blocked by:** 18, 24, 25, 26

**Repositories:** bot, pidgin, tester

**Status:** ready-for-agent

**Seams:** S2、S4、S5、S6

**Owner:** 跨仓联调／验收负责人；负责本票跨仓用例，可修改所列参与仓库。

## 验收条件

- [ ] P1：无 Herdr、无宿主配置下两端各自有可见独立窗口、TTY、键盘输入和新原生响应。为 38 准备启动与交互记录；存活证据由 36 提供。
- [ ] P6：六格均用独立预期比对实际收到的参数、顺序、分界、路径和必要环境，包含空格、引号、非 ASCII 和重复选项。
- [ ] P7：真实请求区分模型与思考级别，观察适用固定扩展、可调用技能、MCP 工具及各自适用的其他 Suite 资源。未选资源为反例，不以 argv 替代。
- [ ] P52：核对三种官方实现均经同一 SDK 加载；独立第三方分别走公共命令、JSON、终端工具和自有客户端及私有配置，正例与失败传播均有实际效果，不强制 Herdr CLI。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

配对时 HERDR_BOT_REPO 指向 $BOT，HERDR_BOT_METADATA 指向其交付 Task 选项目录文件，HERDR_BOT_BINARY 只指向本轮 safe_shutdown_shell；$Backend 另指生产后端。

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

三类结果不可互相替代。仅从本票各 worktree 根执行；$BOT、$PIDGIN、$TESTER 均为对应 worktree 绝对路径，$Backend 指向本票构建的生产后端，$Config 为显式自有安装声明，$Evidence 为尚不存在的仓外绝对目录。

**bot**：在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test suite_assembly --test tasks`。在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。保留产物来源与 Cargo 依赖记录，业务运行期间不复用构建目录。

**pidgin**：在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH29` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。配对 dock 只接同票安全关机壳；独立集成另按本仓约定执行 `bun run test`，全仓结果不能替代上述专项。

**tester**：本票负责实现并登记专项 `accept-agent-host-launch` 及对应自测，优先复用现有隔离与取证设施。从 $TESTER 执行 `bun install --frozen-lockfile`、`python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$PIDGIN" accept-agent-host-launch.test.py`，再执行 `python run.py --herdr-bot-worktree "$BOT" accept-agent-host-launch --toolkit-worktree "$PIDGIN" --backend "$Backend" --isolated-config "$Config" --cases all --evidence-dir "$Evidence"`。

按仓保留 revision、锁文件、版本、命令、原始脱敏输出、退出码与逐格证据索引。各仓检查分别为零退出且用例非空、无缺格或跳过、每项独立判据满足、所属进程清理已确认才通过。自测、筛选子集、旧实验和受控故障不能证明真实宿主通过。首次失败和清理失败分别保留，不重试业务或模型操作。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
