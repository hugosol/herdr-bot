# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "07-map-botmd-d1939916-35cb-45ae-aac0-d3309dd3e9c",
  "heads": {
    "bot": "6c25e5b7e0ccde4b19e227d1fb1d70f648936994"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 07 已实现并提交：`6c25e5b7e0`。未合入 `dev`，worktree 可交接。

- Trigger 只能通过 `bot_id` 调用 Map 型 Bot。发起复用 Run 预检和管理者 Task 配置，保留业务原文、命名文件与显式 zone；Run 与管理者 Chat 可独立读回。发起成功不代表业务完成。
- 仅 `map/AgentStartRejected` 可触发降级，且必须有宿主明确拒绝启动的证据。启动超时、回执丢失，以及管理者启动后的 ready、接入、投递或节点失败均不调用备用动作。

实际验证通过：`trigger map_bot::` 8 项、`workflow_start` 24 项、`workflow_dispatch partial_startup::` 5 项、`chief_delegation map::` 6 项，另有 Chat 投递回执丢失回归 1 项。`workflow_start` 的 30 秒真实等待用例未运行。

H2／H6 的四种原生组合及取证步骤已写入 `docs/agents/testing.md`。实际安装宿主的原生格尚未执行，受控宿主结果不替代原生验收。
