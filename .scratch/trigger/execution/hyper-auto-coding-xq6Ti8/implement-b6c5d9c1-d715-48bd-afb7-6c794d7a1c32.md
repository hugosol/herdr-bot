# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "08-script-botmd-adbe59ff-2b64-4ae5-aaa4-676021d1",
  "heads": {
    "bot": "ade7693591aec0ad1da5daaca4c60ba472ae4123"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 08 已实现并提交 `ade7693591`，未合入 `dev`。

- **P11／P14／P19**：Trigger 通过既有 `bot_id` 调用真实 Bun。测试核对主动作与备用动作各自的输入原文、命名文件、工作目录和实际写入字节，确认没有创建 Chat、agent session、Run 或 node。
- **P23／P24／P27**：脚本领域仅开放启动前的 `BindingRejected`。真实脚本已写入但启动回执丢失时，即使观察到非零退出也只记为 `Unknown`。脚本开始后立即停止考虑降级；抛异常或返回失败均保留部分效果，备用动作零调用。
- **P36**：Windows 测试持有 Bun 和子进程的原生句柄，确认正常结束、业务失败及后端退出时的实际进程退出。后端中途退出不伪造业务终态。

**验证**：6 项新增 S1 测试全部通过，使用 Bun 1.4.4。`workflow_dispatch` 的脚本、生命周期、创建／保存、迁移和绑定定向用例均通过；两项生命周期用例首次因缺少打包页面返回 404，离线构建真实页面后通过。没有待人工验收项。
