# 15: 用既有双宿主统一发起和恢复的运行目标

**What to build:** 先在 Rust 的 App 与 TUI 上让发起和恢复共享同一启动语义，宿主只处理启动和可选控制，业务接入不再依赖终端提交。

**Delivers:** enabling: unblocks P20, P53

**Blocked by:** 08, 09, 10

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S5

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 以同一组选定参数发起和恢复，保留原生身份、配置、启动事实和原有真实效果。目标始终与创建它的宿主配对，不能交叉操作。
- [ ] 验证先取得目标再拒绝、合并启动回执失联、无目标调用方三种情况。已知目标与未启动／已启动／未知分开；不因回执错误重复发起。
- [ ] 删除公共托管层及旧具体实现中不再有调用方的输入和重试职责，迁移直接受影响的测试与夹具；保持本阶段配套上报仍可用。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chat_creation --test chat_resume --test chat_resume_pi --test chat_resume_omp --test trigger --test pi_durable`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
