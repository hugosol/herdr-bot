# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "09-chief-bot-fallbackmd-88cfeec5-793e-4541-8d39-",
  "heads": {
    "bot": "148bfe5feb3c759cfd682c7ff1f2d9ae34fcad72"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已在票据 09 的 worktree 实现并提交 `148bfe5feb`，未合入 `dev`。

- **P23／P28**：只有确定 `ChiefAbsent` 才调用绑定 chief Task 的 Bot。四个描述字段可以为空，但不能缺失；身份、名称和目标互斥校验保持不变。独立终端记录证实新 chief 收到 B，A 未投递、未重放。
- **P30／P31**：并发 Trigger 仅获准启动一次，已存在的认领未被替换。重启后旧进程仍存活，但旧凭据不能恢复 chief 授权。普通 Map node 与 chief 委派仍拒绝用 chief Task 执行普通工作。

定向验证共 **20 项通过**：新增 S1 用例、`chief_authority`、`chief_delegation`、`workflow_dispatch` 的 Bot／角色用例，以及提示词和既有 Trigger 回归。`ChiefAbsent` 与 `AgentStartRejected` 各有独立行为证据。

H7 的隔离配置、原生创建与角色读回步骤、B 接收及 A 不重放的取证要求已写入 `docs/agents/testing.md`，配置示例已通过语法与引用检查。四种真实宿主／agent 组合尚待人工验收。
