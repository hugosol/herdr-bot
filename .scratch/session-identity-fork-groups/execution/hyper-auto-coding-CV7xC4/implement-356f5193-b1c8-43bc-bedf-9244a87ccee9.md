# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "05-managed-launch-rolemd-aa0fc276-203f-46df-9d08",
  "heads": {
    "bot": "8efd8a3cd553ddc6f73d904a73cf42e8bd9d3506"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 05 已实现并提交 `8efd8a3cd5`，未合入 `dev`。

- **P20／P29**：HTTP 验证了同组新接入可使用 Chat 的当前 chief、manager、node 角色，但仍须通过 claim 和 execution 校验。分组、Task 名称、模型自报不能赋权；受管角色冲突返回 `chat-role-conflict`，原角色不变。
- **P28／P58**：启动记录可独立读回；真实身份、分组和接入确认后才建立业务关联，初始输入继续等待完整就绪。Chat、委派和 Run 的启动读回及既有断言已同步迁移。
- **P46**：真实分组写入失败不授予资格；登记已提交但回执丢失时保留实际登记与历史，不宣称就绪、不绑定业务、不发送初始输入，也不自动重试登记。

`cargo check --manifest-path backend/Cargo.toml --all-targets` 通过。用 `session_identity_fork_groups` 过滤的五项必跑测试全部通过：`chat_creation` 2、`chat_creation_detached` 1、`chief_authority` 2、`chief_delegation` 3、`connect_history_failures` 6。另有 `workflow_start` 和 `workflow_dispatch` 各 1 项定向回归通过。证据：`proc://bg_219`、`proc://bg_218`。开发阶段的红测及夹具失败已定位并复验通过，未观察到清理失败。

未运行票据 15 的原生配对验收；未部署、未改动 pi-durable，未操作用户数据、现有会话或真实模型，也未关机。
