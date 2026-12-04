# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "01-session-history-groupsmd-bfa91877-a481-4dd7-8",
  "heads": {
    "bot": "7178f45b8013926fe86357abf7960b3a07e90b20"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票 01 已提交：`7178f45b80`。当前 worktree 已交接，未合入 `dev`、未部署。

历史以 `(agentType, sessionId)` 独立保存。已有归属优先；只有确认的原生根才能建组，并发申请收敛到同一 Chat。未分组会话仍可读回，但不发放 token；历史写入失败不返回接入成功。原生标题与发起标题分别保存，同组分支不继承彼此的发起事实。

**实际验证**（最终运行均通过）：

| 命令 | 结果与覆盖 |
|---|---|
| `cargo check --manifest-path backend/Cargo.toml --all-targets` | 通过 |
| `cargo test --manifest-path backend/Cargo.toml --test session_history session_identity_fork_groups` | 7 通过：P01–P08、P47 持久脱敏 |
| `cargo test --manifest-path backend/Cargo.toml --test chat_identity session_identity_fork_groups` | 2 通过：P12 分支元数据、P58 显式选中记录 |
| `cargo test --manifest-path backend/Cargo.toml --test connect_history_failures session_identity_fork_groups` | 4 通过：写入失败不签发凭据、保留旧记录、显式重试及 P47 |
| 前端 TypeScript 检查；`historyRecords` 与 `chatCreation` 定向测试 | 类型检查通过，38 个用例通过 |

补充的备忘、分页、跨来源写入、工作区与恢复定向回归均通过。未运行浏览器端到端、双宿主配对或迁移验收，不将本票结果计作这些分区通过。本票无人工确认项，未观察到清理失败；未操作真实用户数据、会话或模型，未执行真实关机。
