# 16: 按一次启动限定原生上报生命周期

**What to build:** 在现行配套协议不变的前提下，先让接入端只按本次真实主会话启动管理身份、就绪、登记和结束的生命周期。

**Delivers:** enabling: unblocks P20, P60

**Blocked by:** 04

**Repositories:** pidgin

**Status:** ready-for-agent

**Seams:** S3、S4

**Owner:** pidgin 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 分别观察首次主会话、子会话、进程内换会话与迟到结束；只有本次所有者能够推进本轮，后续切换不继承待提交输入。
- [ ] 用两次独立启动、相同原生身份和乱序事件验证本地生命周期相互独立。保留当前线上通信格式直到 18，不提前发送新旧两套请求。
- [ ] 把旧公共关联字段限制在即将移除的通信边界；18 一次性删除，不引入协商或兼容回退。

## 定向检查与证据

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH16` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
