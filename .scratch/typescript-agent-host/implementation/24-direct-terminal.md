# 24: 无宿主配置时在独立终端启动 Pi 和 OMP

**What to build:** 默认 Direct 通过公共能力在 Worker 专用 Job 外创建独立的 Windows 交互终端，不需要 Herdr。

**Delivers:** enabling: unblocks P1, P55

**Blocked by:** 23

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 仅缺宿主配置才默认 Direct。已有 Herdr 配置不覆盖；无效实现继续拒绝。两种 agent 分别在无 Herdr 的隔离环境中发起及恢复。
- [ ] 独立可见窗口具有真实 TTY，实际键盘输入得到原生响应；保留本次启动的可信进程证据，不借用裸连 Chat 或后台 PTY。
- [ ] 实际关闭 Worker 专用 Job 后用旧句柄和一次新交互核对原终端仍可用。29、36 负责配套完整场景；不会把 Node detached 标志当作存活证据。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test herdr_config --test chat_creation --test chat_resume`。在 Windows 交互桌面使用自有窗口验证双 agent，不借用现有用户会话。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
