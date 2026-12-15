# 26: App 按 cwd 放置并核实合并启动结果

**What to build:** 官方 App 使用同一 SDK 将工作目录放入唯一可用本机 Space，区分创建并启动的回执和实际进程归属。

**Delivers:** enabling: unblocks P4, P5, P53

**Blocked by:** 23

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 发起与恢复均按 cwd 末级名优先，确认不存在或无末级名才改用默认 Space。重名、查询失败、远程或归属不明、默认不可用均不能任选一个。
- [ ] 用本轮 App 布局和选中 core 核对实际终端、进程与工作目录；另一个 core 使用相同局部地址也不能取得控制权。
- [ ] 合并启动后失联或回执畸形时不重发、不猜未启动，保留已知目标和独立证明；定位和关闭前重核归属与范围。
- [ ] 不依赖 TUI 扩展或终端输入。与现有 App 行为对照，具体 Rust 实现保留至 37。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test herdr_config --test chat_creation --test chat_resume --test chat_resume_pi --test chat_resume_omp`。用自有安装 App 和不同 core 观察实际布局、进程、焦点与关闭范围。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
