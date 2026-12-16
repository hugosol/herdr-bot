# 09: 报告先保存，再按授权通知接收者

**What to build:** 将可用原生接收者的通知从终端提交迁出，保留当前 durable chief 和管理会话的专用接收规则。

**Delivers:** enabling: unblocks P26, P44

**Blocked by:** 06

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 发送者与接收者都核对本次有效业务资格和相应角色；同组普通登记、工具已注册但未授权、旧凭据、离线、已改变的当前 chief 不能借权。
- [ ] 保存失败零通知；成功后至多通知一次，拒绝和未知时仍能读回同一份报告及单独的通知结果。通知不替代持久接收确认。
- [ ] 观察接收方真实上下文所需的可区分标记，不在诊断里写正文或凭据；不增加退役的业务角色或终端回退。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test chief_delegation --test chief_entry --test pi_durable`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
