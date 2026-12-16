# 02: 显式 steer 干预工作中的会话

**What to build:** 让明确要求干预的调用方获得原生 steer 语义，而不是被静默改成普通排队。

**Delivers:** P34

**Blocked by:** 01

**Repositories:** pidgin

**Status:** ready-for-agent

**Seams:** S3、S4

**Owner:** pidgin 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 在 Pi、OMP 正在执行同一类受控工作时分别提交默认输入与显式 steer；从实际原生事件和后续 provider 请求比较消费顺序，而非比较同名参数。
- [ ] 不能安全支持时在原生调用前明确拒绝，调用方看得到原因；不转为 followUp、键盘输入或其他身份的消息。
- [ ] 保留就绪、权限和当前会话限制；显式模式经接收协议原样传入的真实配对对照由 12 运行。

## 定向检查与证据

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH02` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
