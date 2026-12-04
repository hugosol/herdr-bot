# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-10-offline-history-migrationmd-9ef40b6",
  "heads": {
    "bot": "2b30639ec0b2c5bd2c2ce4595f9978e42cbc8d09"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 10 的迁移专项全部通过；`bot` 全局验收受接入、发起和恢复回归阻塞。原开发分支已同步至 `2b30639ec0b2c5bd2c2ce4595f9978e42cbc8d09`，包含实现提交 `7c930bb3ef`。无冲突，工作区干净，无新增提交。本票仅涉及 `bot`，不要求跨仓联调。

| 实际命令 | 结果 |
|---|---|
| `node --test scripts/migrate-chat-identity.test.mjs` | 22 项通过，包含原字节备份、去重、维护确认、重跑及真实 Windows 替换失败保护 |
| `cargo test --manifest-path backend/Cargo.toml --test session_history session_identity_fork_groups` | 8 项通过，包含执行实际迁移命令后通过公开 HTTP 读回 |
| `cargo test --manifest-path backend/Cargo.toml --test pi_durable runtime::history_resume` | 8 项通过，覆盖独立历史、写入独占和恢复 |
| 前端 `bun install --frozen-lockfile && npm test && npm run build` | 408 项通过，构建成功 |
| `npm --prefix pi-durable ci` 后运行网络护栏及 durable 代理脚本测试 | 9 项通过；安装前的首次运行因缺少 `openai-codex.js` 失败 |

`node scripts/test-backend.mjs` 构建成功，但以下 5 项失败，导致 64 个测试二进制和 doctest 未运行：

- `chief_authority`：仍断言同一原生身份应获得不同的 Chat ID。
- `chat_creation`：分别收到 `409 chat-occupied` 和 `400 invalid-native-session`。
- `chat_resume`：App 空间缺失（`None`，预期 `Some("native-app-space")`），另一用例收到 `502 restore-unconfirmed`。

这些失败不在本票迁移改动范围内，已报告给主代理，未修改其他票据的代码。原始日志：`%TEMP%/herdr-backend-tests-CSvbmZ/summary.json`；迁移 HTTP 与 durable 定向证据分别为 `local://71.log:raw`、`local://79.log:raw`。未操作真实数据、现有会话或集成工作区。
