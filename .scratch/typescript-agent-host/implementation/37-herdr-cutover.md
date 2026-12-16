# 37: 迁移旧 Herdr 部署并退役重复的 Rust 宿主

**What to build:** 已配置部署升级后继续使用原先选择的官方宿主；所有托管方式最终通过 TS 接入。

**Delivers:** P47

**Blocked by:** 29, 30, 32, 33, 34, 35, 36

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S6

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] App、显式 TUI、旧 Herdr 段省略 backend 三类隔离配置一次性迁移，重启后分别仍是 App、TUI、TUI。逐一核对可执行路径、默认位置、实际启动者及再次重启不覆盖用户新选择。
- [ ] 无配置仅走 Direct，显式无效配置仍报错。按 ADR 0016 协调写入，保留可复查的原始样本和失败诊断，不在用户部署上执行迁移。
- [ ] 在官方实现对照通过后移除重复的 Rust App／TUI 具体托管路径、旧调用方、兼容选择及过时断言；保留 Rust 公共核验、进程管理和不属于托管的现有操作。
- [ ] 迁移交付配置、用户说明及示例；用最终产物重跑相关宿主选择、发起、恢复和控制定向检查，不重复认领先前联调用例。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在本票 bot worktree 使用独占绝对 CARGO_TARGET_DIR，先在 frontend 执行 `bun install --frozen-lockfile`，再从 bot 根运行 `npm --prefix frontend run build`、`cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test herdr_config --test path_config --test runtime_data --test chat_creation --test chat_resume --test chat_resume_pi --test chat_resume_omp --test fixed_operations`。用本票构建的后端逐组重启并记录生效配置与真实加载者。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
