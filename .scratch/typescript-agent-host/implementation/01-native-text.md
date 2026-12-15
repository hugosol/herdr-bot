# 01: 主动文本按本次会话就绪状态进入原生轮次

**What to build:** 让扩展能主动向当前 Pi 或 OMP 会话提交普通文本。空闲立即开始，工作中默认 followUp，不要求用户再输入一次。

**Delivers:** P28, P32, P33

**Blocked by:** None (can start immediately)

**Repositories:** pidgin

**Status:** ready-for-agent

**Seams:** S3、S4

**Owner:** pidgin 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 初始化未完成、缺业务接入或角色上下文分别阻止原生调用。一次有界等待覆盖全部阶段；记录选定预算、耗尽结果及恢复后零补发。普通会话在面板停服时仍能本地对话。
- [ ] 用两端公开扩展能力实际提交包含 /skill: 前缀、其他命令、引号、换行、首尾空白和 Unicode 的样例；原生 user 记录和受控 provider 的正文与预期一致，无命令或技能效果。
- [ ] 控制首轮的结束时刻；空闲提交独立开轮，忙碌时当前工作不被打断、下一条在首轮结束后消费。观察事件不当作发送接口。

## 定向检查与证据

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH01` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
