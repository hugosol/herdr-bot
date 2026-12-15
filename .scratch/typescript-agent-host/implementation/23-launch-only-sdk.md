# 23: 第三方仅实现 launch 即可发起与恢复

**What to build:** 同一后端可加载第三方默认导出的 defineAgentHost 对象。接入者只关心启动差异，不要求理解业务或实现通信协议。

**Delivers:** P50, P51

**Blocked by:** 18, 20, 22

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S5、S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] P50：独立编写可由 Node 原生擦除类型的 .mts、明确 ESM 的 .ts 和已构建 JS；同一后端不重新构建，逐项完成真实发起和恢复。无 Target、focus、close 也可成功。
- [ ] P51：发起与恢复均只要求 agent、args、env、cwd、title，使用公共启动与证明能力。不要求第三方解析 Chat、角色、Suite、Workspace、关联值或实现 verify、submit、terminal、IPC。
- [ ] 交付可实际使用的 SDK 和示例，涵盖可选命令、JSON、独立交互终端及自有客户端；运行时校验真实导出，不把类型擦除当作校验。保留接入与进程的独立证据。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test herdr_config --test chat_creation --test chat_resume --test chat_resume_pi --test chat_resume_omp`。从同一生产后端进程版本逐项加载三种独立入口，保留每次真实启动和恢复读回。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
