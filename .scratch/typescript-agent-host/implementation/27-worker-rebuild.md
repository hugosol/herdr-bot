# 27: 有限重建 Worker 并复核本次运行目标

**What to build:** 异常退出后既有接入继续工作，恢复后的 Worker 只能控制原实现拥有且仍核验通过的目标。

**Delivers:** enabling: unblocks P56, P57, P58

**Blocked by:** 23

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3、S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 给出有界重建预算、耗尽诊断和可重复的故障条件。启动、定位或关闭途中中断，已经发生或无法确认的操作都不能自动重放。
- [ ] 两个并发目标以可序列化私有数据保留在本次服务内，重建后交还原实现；替换、结束、范围扩大必须拒绝，切换原生身份后另行核准接入。
- [ ] 后端重启不恢复旧目标、端口、登记、凭据或业务授权；保留历史和单独 Resume 路径。既有接入的 HTTP 投递不依赖 Worker。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test chat_identity --test session_events --test runtime_data`。用自有 Worker、两个可区分目标及可独立计数的控制效果验证。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
