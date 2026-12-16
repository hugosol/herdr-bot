# 25: TUI 按 cwd 放置并保留分步启动目标

**What to build:** 官方 TUI 使用同一 SDK 启动 Pi 和 OMP；先获得的本机目标不因后续启动拒绝而丢失。

**Delivers:** enabling: unblocks P4, P5, P53

**Blocked by:** 23

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 发起与恢复均优先选 cwd 末级目录同名的唯一可用本机 Workspace；确认无匹配或无末级名称才使用配置默认值。不以 zone ID 代替目录名。
- [ ] 重名、查询失败、归属不明、远程或默认不可用均安全拒绝，不在错误位置启动。保留 cwd、参数、环境和实际 Pane／进程证据。
- [ ] 先绑定再启动。明确拒绝或回执未知仍保留已知目标和可核验的控制能力；控制前检查归属、存活和作用范围，命令成功不能代替焦点或退出证据。
- [ ] 对照现有 TUI 行为，不复用其终端输入；具体 Rust 实现保留至 37。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test herdr_config --test chat_creation --test chat_resume --test chat_resume_pi --test chat_resume_omp`。用自有安装 TUI 观察实际布局、前台进程、焦点和关闭范围。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
