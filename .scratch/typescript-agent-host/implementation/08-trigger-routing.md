# 08: Trigger 沿用原有错误类别和有序降级

**What to build:** 固定 Chat 使用当前接入发送；当前 chief 与 durable 专用路径仍遵守原有业务语义。

**Delivers:** P43

**Blocked by:** 06, 07

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 用明确 AgentStartRejected、确认 ChiefAbsent 分别证明能按定义顺序降级。核对主动作与各备用动作的次数、输入、绑定和停止位置。
- [ ] 离线、占用、超时、启动或提交未知、启动后接入或输入失败都不得冒充上述明确错误。既有其他错误只按原规则处理，不按文案或退出码推断。
- [ ] 固定 Chat 和当前 chief 变更分别验证实际接收者，无旧消息重放；不增加错误类别，不复活已退役的原生 chief 或 manager 入口。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test trigger --test pi_durable --test chief_entry`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
