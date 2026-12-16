# 10: 外部普通节点与结束节点通过接入领取工作输入

**What to build:** pi-durable 派发到真实 Pi／OMP 的外部节点使用当前接入，裸连 Chat 自身不改用 connect-bot。

**Delivers:** enabling: unblocks P35, P45

**Blocked by:** 07

**Repositories:** bot

**Status:** ready-for-agent

**Seams:** S2、S3

**Owner:** bot 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 普通与结束节点分别覆盖直接提交和先发起再提交。后续提交仍取固定执行关联、材料、原参数及工作指示，已提交或提交未知不自动重放。
- [ ] 结构化初始 Skill 与普通文本分开处理，角色、命名材料、执行尝试对应正确；结束节点不取得普通节点批准或报告职责。
- [ ] 用受控接收端和真实 durable 调用者记录零次或一次原生提交、阶段结果与业务读回；删除最后依赖 Herdr 的工作输入调用。

## 定向检查与证据

先在各 worktree 安装锁定依赖，bot 使用独占的绝对 CARGO_TARGET_DIR。先完成所需的页面、宿主和安全壳构建再测试；所有 Cargo 检查结束后重新构建本票生产产物供黑盒使用。

使用本票 Node 24.18.0；先在 bot 根执行 `npm --prefix pi-durable ci --engine-strict`、`npm --prefix pi-durable run build`。在 bot worktree 根执行 `cargo test --manifest-path backend/Cargo.toml --test pi_durable --test chief_delegation --test chat_creation`。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
