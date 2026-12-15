# 03: 按本次可用技能提交有用户归因的初始 Skill

**What to build:** 为普通 Task 和外部节点提供独立于普通文本的结构化 Skill 调用，使用本次会话可发现并获准调用的定义。

**Delivers:** enabling: unblocks P35, P36

**Blocked by:** 01

**Repositories:** pidgin

**Status:** ready-for-agent

**Seams:** S4

**Owner:** pidgin 开发负责人；负责本票所属仓的行为检查。

## 验收条件

- [ ] 两端分别使用独有技能正文、参数、附加指示和同名未选资源。核对实际模型角色为用户，OMP 不得变成开发者消息。
- [ ] 未发现、隐藏、不可用或授权不足时分别给出可传回调用者的原因，不把指示改投为文本，不增加模型权限，无错误工具效果。
- [ ] 公开 API 无法保证必要授权时拒绝，不修改上游。保留普通文本与 Skill 两种独立输入类型。

## 定向检查与证据

本票在 pidgin 的受影响真实 dock 用例标题中标记相应 AH 编号；沿用已安装的 PI_CLI、OMP_CLI，不以筛选结果宣称完整 dock 认证。

在 pidgin worktree 根用 Bun 1.4.4 执行 `bun install --frozen-lockfile`、`bun run typecheck`、`bun test tests/connect-bot`、`bun run test:framework`、`bun run check:integrations`；以 `bun test tests/harness-dock -t AH03` 跑本票标记的已安装 Pi、OMP 用例。不得只跑替身或修改上游，记录两端版本、实际消费或拒绝以及清理结果。

仅操作本轮自有会话、目录、端口、窗口和进程。真实 agent 用隔离配置与数值回环受控 provider，不读取用户认证、不改上游；关机只用安全壳。真实运行记录版本和隔离条件，持句柄确认所属进程退出；证据脱敏。
