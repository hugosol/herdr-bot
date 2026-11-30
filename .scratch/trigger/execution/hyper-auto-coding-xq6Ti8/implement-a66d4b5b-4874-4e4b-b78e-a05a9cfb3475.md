# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "06-ordered-fallbackmd-6a04d6f1-5832-4aad-a130-cb",
  "heads": {
    "bot": "3392ada24a49cf9d8b2134775e4a1159b3f77f2e"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 06 已实现并提交：`3392ada24a`。未合入 `dev`，worktree 交由独立集成。

Trigger 在注册前校验整条规则，只接受 Chat 领域的 `ChiefAbsent` 和 `AgentStartRejected`。执行时只匹配紧邻前一步的确定错误；成功、不匹配、耗尽、结果未知或 agent 已启动都会停止。各动作使用独立输入、文件和 zone；原 Tab 与部分效果保留，底层输入重试不变。

**实际验证：** `trigger` 31 项（含消息调用方）、`chief_authority` 2 项、`chat_creation` 启动边界 7 项和初始输入重试 5 项全部通过；`cargo check --lib` 通过。S1 覆盖坏规则零效果、两项白名单的失败语义、逐项匹配、独立输入、回执丢失及重启不重放。

**未验证：** H5／H6 原生步骤和判据已写入 `docs/agents/testing.md`，未运行实际安装宿主。受控验收不计为原生通过。
