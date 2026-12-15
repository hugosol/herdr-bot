# 28: 联调公共 Node 下裸连 Chat 的独立运行与释放

**What to build:** 让两个真实 pi-durable 裸连 Chat 与常驻 Worker 并行，证明只共享 Node 安装，不共享进程、接入或写入占用。

**Delivers:** P59

**Blocked by:** 22, 27

**Repositories:** bot, tester

**Status:** ready-for-agent

**Seams:** S2、S6

**Owner:** 跨仓联调／验收负责人；负责本票跨仓用例，可修改所列参与仓库。

## 验收条件

- [ ] 分别记录两个 Chat 的原生 conversation、存储目录、实际进程树与独立输入效果，确认未改走 connect-bot 或 AgentHost Worker。
- [ ] 重建 Worker 时两会话均可继续输入；释放其中一个，另一个可继续读写且身份不变。
- [ ] 在持有进程句柄的情况下延迟一个后代退出，验证实际退出前不可重新取得存储写入占用；确认退出后可重新取得。后端退出仍按原规则清理裸连进程。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

三类结果不可互相替代。仅从本票各 worktree 根执行；$BOT、$TESTER 均为对应 worktree 绝对路径，$Backend 指向本票构建的生产后端，$Config 为显式自有安装声明，$Evidence 为尚不存在的仓外绝对目录。

**bot**：使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable --test runtime_data`。在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。保留产物来源与 Cargo 依赖记录，业务运行期间不复用构建目录。

**tester**：本票负责实现并登记专项 `accept-agent-host-durable` 及对应自测，优先复用现有隔离与取证设施。从 $TESTER 执行 `bun install --frozen-lockfile`、`python self_test.py --herdr-bot-worktree "$BOT" accept-agent-host-durable.test.py`，再执行 `python run.py --herdr-bot-worktree "$BOT" accept-agent-host-durable --backend "$Backend" --isolated-config "$Config" --cases all --evidence-dir "$Evidence"`。

按仓保留 revision、锁文件、版本、命令、原始脱敏输出、退出码与逐格证据索引。各仓检查分别为零退出且用例非空、无缺格或跳过、每项独立判据满足、所属进程清理已确认才通过。自测、筛选子集、旧实验和受控故障不能证明真实宿主通过。首次失败和清理失败分别保留，不重试业务或模型操作。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
