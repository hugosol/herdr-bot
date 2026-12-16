# 04: 接入存续期间接收本机请求并上报实际轮次

**What to build:** connect-bot 随当前接入启停回环接收端；可接收时转交主动输入，不可接收时仍能上报普通会话。

**Delivers:** enabling: unblocks P22, P23, P27, P29, P37

**Blocked by:** 02, 03

**Repositories:** pidgin

**Status:** ready-for-agent

**Seams:** S3、S4、S6

**Owner:** pidgin 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 只监听数值回环动态端口；登记给出可选端口而非 URL。与 06 约定一次直接请求的目标绑定、保密与认证，不能把明文消息或有效凭据先交给未经确认的端口持有者。
- [ ] 接收普通文本、显式模式和结构化 Skill；区分调用前拒绝、已发起调用和结果未知；不等待模型完成。等待后重核会话与接入，撤销、关闭、切换时取消尚未提交的输入。
- [ ] 监听失败仍登记、心跳、更新状态；重登不沿用旧资格。只根据当前会话 round_start 递增 roundSequence，状态与心跳携带同一事实，不推断逐条回执。
- [ ] 本仓用隔离请求方验证实际监听和撤销，记录两端原生效果；配套接收者与旧端口泄露判据归 11，跨接入取消归 12。

## 定向检查与证据

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH04` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
