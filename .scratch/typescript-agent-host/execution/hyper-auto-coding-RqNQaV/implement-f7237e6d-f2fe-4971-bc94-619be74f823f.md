# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "06-current-recipientmd-ae2db09c-a8aa-4cbd-b27f-e",
  "heads": {
    "bot": "d870b95bc7004480e7d55d042f12afaba9442dbc"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已完成票据 06（P25），提交 `d870b95bc7`，worktree 可交接。

- **收件者选择**：精确匹配 agent 类型与原生身份；Chat 优先业务接入，否则仅允许唯一普通接入。离线、无端口及回执丢失均不改送。
- **安全投递**：仅接受同机合法端口，发送前复核登记。每次一次加密回环 HTTP，限制请求与响应大小，不探测、不重试、不回退终端。旧端口复用测试确认正文及凭据未泄露。
- **主界面**：分别展示可投递性、在线状态、轮次及 agent 状态，未新增发送入口。

验证结果：

| 检查 | 结果 |
|---|---|
| 指定 Cargo 五个测试目标 | 76 通过，1 个真实网卡手动用例按原配置忽略 |
| `cargo test --manifest-path backend/Cargo.toml --test pi_durable durable_trigger_launches_and_messages_one_native_chief` | 1 通过 |
| `npm --prefix frontend test -- -t AH06` | 1 通过 |
| `npm --prefix frontend run test:browser:build -- --grep AH06 --workers=1` | 1 通过，实际打包页面及 HTTP/SSE |
| `cargo build --manifest-path backend/Cargo.toml --locked --bins --example safe_shutdown_shell` | 通过，已在 Cargo 测试结束后重建 |

本票使用受控接收方验证，未运行真实 Pi／OMP 配套验收；该项由 04 集成阶段验证。未操作集成分支或其他票据。
