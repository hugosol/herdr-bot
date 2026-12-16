# 17: 将启动关联与受管进程证明分开

**What to build:** 让每个新进程具有独立的启动生命周期；上报值只定位本轮，不单独授予业务资格。

**Delivers:** enabling: unblocks P20, P21, P60

**Blocked by:** 15

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3、S5

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 用同一身份连续两次发起或 Resume。乱序、超时和已结束上报不得授权、完成或取消后一次启动。
- [ ] 独立核对本次进程、agent 类型、实际 cwd 和原生身份。缺证据不得取得受管资格或初始输入，也不得由此推断未启动。
- [ ] 保留当前通信格式至 18，内部不再用公共 targetId 区分启动轮次；宿主回执证明独立保留，不持久化运行目标。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test chat_identity --test chat_resume_concurrency --test session_events`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
