# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "01-chat-start-boundarymd-09957d65-ac6b-41ed-b665",
  "heads": {
    "bot": "170b800fd65805e31d3c79edd78a1ef30567f41d"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交票据 01：`170b800fd6`。未合入 `dev`，worktree 已交接。

`chats::create_chat` 返回 `AcceptedChatCreation`：`view` 保留原 HTTP 回执，`finish().await` 等待同一次后台发起；丢弃回执不会取消发起。Rust 调用方可区分确定未启动、已启动和 `Unknown`，并取得原始诊断。

受控宿主记录验证了：明确拒绝后保留已建 Tab；没有独立启动证据时，超时或回执丢失仍是 `Unknown`；确认启动后，ready、接入、输入提交、业务失败和重试取消不会抹掉 `Started`。HTTP 响应、Chief／Run 既有策略及初始输入重试次数、时序和取消规则未改动。

- `cargo test --locked --offline --manifest-path backend/Cargo.toml --test chat_creation --test chief_authority`：50 + 2 项通过。
- `cargo check --locked --offline --manifest-path backend/Cargo.toml --bins --test chat_creation --test chief_authority --test chief_delegation --test chat_resume --test workflow_start --test workflow_dispatch`：通过。
- 独立 Bun 探针分别验证了子进程启动成功和启动失败的回执。

未验证真实安装宿主。`AgentStartRejected` 只是降级候选，不是已发布白名单；Trigger 的 S1 验收（P23–P26、P32）仍归票据 06。
