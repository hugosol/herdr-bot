# 05: 保留原生 fork 分组、接入独占与离线占用

**What to build:** 迁移前先通过既有登记、历史和 Resume 操作锁定会话身份及准入规则，修正与 ADR 0022 不一致的行为，不增加第二份登记表。

**Delivers:** P18, P19

**Blocked by:** None (can start immediately)

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 已有分组优先；并发同根 fork 收敛，未知来源保持未分组。同目录、不同进程、不同宿主或无关会话切换不创造来源关系。
- [ ] 并发登记及 Resume 的获准、拒绝均可读回：每个原生身份最多一份登记、每个 Chat 最多一个业务接入；不同普通会话可并存，不抢占、不排队。
- [ ] 离线保留期间占用不释放且不能执行业务；合法心跳恢复，主动注销或超时清除释放；迟到事件不影响新登记。
- [ ] 用安全关机壳核对监听集合与等待用户输入条件，离线不能算完成。真实配套版本由 11、12 在原生切换及并发场景复用本票判据。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_identity --test session_history --test chat_resume_concurrency --test session_events --test session_expiry --test monitoring --test monitoring_recovery`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
