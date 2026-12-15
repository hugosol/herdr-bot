# 13: 联调发起模式、初始 Skill 与失败后继续

**What to build:** 通过打包页面发起真实 Pi、OMP，比较初始输入、模型消息与仍可使用的原生会话。

**Delivers:** P8, P35, P36, P42

**Test owner for:** P35（普通 Task；14 负责外部节点）

**Blocked by:** 03, 07

**Repositories:** bot, pidgin, tester

**Status:** ready-for-agent

**Seams:** S1、S2、S3、S4、S6

**Owner:** 跨仓联调／验收负责人；负责本票跨仓用例，可修改所列参与仓库。

## 验收条件

- [ ] P8：同一带正文与 Skill 的 Task 对照两种发起模式。两者均完成登记、环境装配和历史读回；仅启动记录空输入且原生提交零次，另一模式一次。
- [ ] P35 仅普通 Task：在两端核对实际技能正文、参数和随附指示，模型中归因为用户，尤其 OMP 不是开发者。外部节点由 14 编写。
- [ ] P36：可用技能正对照，隐藏、缺失、不可用及未授权引用分别拒绝。主界面显示原因；没有错误的模型输入、工具效果或文本降级。
- [ ] P42：制造拒绝和实际调用后丢回执。页面与会话提示分别标明未提交或可能已发送、不自动重发；保留原生对话、历史及随后一次新交互证据。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

配对时 HERDR_BOT_REPO 指向 $BOT，HERDR_BOT_METADATA 指向其交付 Task 选项目录文件，HERDR_BOT_BINARY 只指向本轮 safe_shutdown_shell；$Backend 另指生产后端。

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

三类结果不可互相替代。仅从本票各 worktree 根执行；$BOT、$PIDGIN、$TESTER 均为对应 worktree 绝对路径，$Backend 指向本票构建的生产后端，$Config 为显式自有安装声明，$Evidence 为尚不存在的仓外绝对目录。

**bot**：在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test tasks --test session_history`。前端用 `npm --prefix frontend test -- -t AH13` 和 `npm --prefix frontend run test:browser:build -- --grep AH13 --workers=1`。本票给相应用例加 AH13 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。保留产物来源与 Cargo 依赖记录，业务运行期间不复用构建目录。

**pidgin**：在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH13` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。配对 dock 只接同票安全关机壳；独立集成另按本仓约定执行 `bun run test`，全仓结果不能替代上述专项。

**tester**：本票负责实现并登记专项 `accept-agent-host-task` 及对应自测，优先复用现有隔离与取证设施。从 $TESTER 执行 `bun install --frozen-lockfile`、`python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$PIDGIN" accept-agent-host-task.test.py`，再执行 `python run.py --herdr-bot-worktree "$BOT" accept-agent-host-task --toolkit-worktree "$PIDGIN" --backend "$Backend" --isolated-config "$Config" --cases all --evidence-dir "$Evidence"`。

按仓保留 revision、锁文件、版本、命令、原始脱敏输出、退出码与逐格证据索引。各仓检查分别为零退出且用例非空、无缺格或跳过、每项独立判据满足、所属进程清理已确认才通过。自测、筛选子集、旧实验和受控故障不能证明真实宿主通过。首次失败和清理失败分别保留，不重试业务或模型操作。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
