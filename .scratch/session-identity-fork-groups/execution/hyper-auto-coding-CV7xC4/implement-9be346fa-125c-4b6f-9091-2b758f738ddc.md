# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "04-exclusive-admissionmd-54435761-e95c-419d-a05b",
  "heads": {
    "bot": "e31b7ace5a16c1742b759f99ee3673da792d6ff8"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `e31b7ace5a`，交由独立集成代理接管。未部署，未操作用户数据、会话或真实模型。

- **P17 / P18**：同一原生 session 和同一 Chat 各最多一条有效接入。并发登记、重复 connect 和 Resume 竞争不会抢占、排队或绕过分组。
- **P21 / P22 / P23**：旧 token 不能续期、注销新登记或写入审批和报告；已经通过 HTTP 认证但在换接入后才到达的请求也被拒绝。离线保留期间仍占用，有效心跳可恢复，超期清除后可重新申请。
- **P27 / P47 / P58**：实际重启验证了旧凭据失效、历史及 chief／Run 业务引用保留。HTTP、SSE、错误和实际后端日志未泄露测试凭据。受管业务关联改为核对本次接入，仍独立校验 claim 和 execution。

`cargo check --manifest-path backend/Cargo.toml --all-targets` 通过。五个指定的 `cargo test --manifest-path backend/Cargo.toml --test <目标> session_identity_fork_groups` 均通过：`chat_identity` 4、`session_expiry` 1、`session_write_boundary` 1、`chat_resume_concurrency` 2、`runtime_data` 1。定向审批、报告、Run 重启和直接调用方回归也通过。证据：[主验证日志](local://80.log)、[最终回归](proc://bg_152)。

未运行浏览器回归或双宿主原生配对验收；未观察到清理失败。
