# 34: 联调定位、节点自动关闭和重建后目标复核

**What to build:** 在相邻目标并存时，验证控制操作只影响当前核验的目标；定位失败不撤销恢复，关闭失败不撤销节点完成。

**Delivers:** P39, P46, P57

**Blocked by:** 10, 18, 25, 26, 27

**Repositories:** bot, pidgin, tester

**Status:** ready-for-agent

**Seams:** S1、S2、S3、S5、S6

**Owner:** 跨仓联调／验收负责人；负责本票跨仓用例，可修改所列参与仓库。

## 验收条件

- [ ] P39：核对实际前台目标而非命令退出码。替换、关闭、缺 focus、成功回执但焦点未变分别取证；记录前后画面、操作和反馈交给 39。
- [ ] P46：真实目标关闭、被替换、范围扩大、缺 close、返回成功但未退出逐格核对。持原句柄检查目标和邻居，读回完成事实及诊断。
- [ ] P57：两个并发目标在 Worker 重建后分别定位。替换其一不误操作另一目标；进程内换会话须重新确认资格，进程退出后旧目标失效。不得从历史重建 Target。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

配对时 HERDR_BOT_REPO 指向 $BOT，HERDR_BOT_METADATA 指向其交付 Task 选项目录文件，HERDR_BOT_BINARY 只指向本轮 safe_shutdown_shell；$Backend 另指生产后端。

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

三类结果不可互相替代。仅从本票各 worktree 根执行；$BOT、$PIDGIN、$TESTER 均为对应 worktree 绝对路径，$Backend 指向本票构建的生产后端，$Config 为显式自有安装声明，$Evidence 为尚不存在的仓外绝对目录。

**bot**：使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_resume --test chat_resume_pi --test chat_resume_omp --test pi_durable --test chief_delegation`。前端用 `npm --prefix frontend test -- -t AH34` 和 `npm --prefix frontend run test:browser:build -- --grep AH34 --workers=1`。本票给相应用例加 AH34 标识；两层均须实际命中，浏览器核对打包页面与公开 HTTP／SSE。在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。保留产物来源与 Cargo 依赖记录，业务运行期间不复用构建目录。

**pidgin**：在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`；以 `bun test tests/harness-dock -t AH34` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。配对 dock 只接同票安全关机壳；独立集成另按本仓约定执行 `bun run test`，全仓结果不能替代上述专项。在该根执行 `bun run build:native-workflow -- --outfile "$Workflow"`，将输出绝对路径作为本次隔离配置的 native workflow 模块。

**tester**：本票负责实现并登记专项 `accept-agent-host-control` 及对应自测，优先复用现有隔离与取证设施。从 $TESTER 执行 `bun install --frozen-lockfile`、`python self_test.py --herdr-bot-worktree "$BOT" --toolkit-worktree "$PIDGIN" accept-agent-host-control.test.py`，再执行 `python run.py --herdr-bot-worktree "$BOT" accept-agent-host-control --toolkit-worktree "$PIDGIN" --backend "$Backend" --isolated-config "$Config" --cases all --evidence-dir "$Evidence"`。

按仓保留 revision、锁文件、版本、命令、原始脱敏输出、退出码与逐格证据索引。各仓检查分别为零退出且用例非空、无缺格或跳过、每项独立判据满足、所属进程清理已确认才通过。自测、筛选子集、旧实验和受控故障不能证明真实宿主通过。首次失败和清理失败分别保留，不重试业务或模型操作。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
