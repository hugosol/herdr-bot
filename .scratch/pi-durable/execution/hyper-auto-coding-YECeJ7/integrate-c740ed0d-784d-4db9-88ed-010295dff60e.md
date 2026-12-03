# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-01-windows-owned-runtimemd-79aff24f-17",
  "heads": {
    "bot": "820b49d3de75a71ecbe2c6100cfcc0c1fb296b2f"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 01 集成验收通过。原开发分支已包含集成提交 `86c3ea6a`，无遗留冲突，工作区干净。未操作 `dev` 或共享集成工作区。

全局后端回归发现两处过期测试断言，已在原分支修复并提交：`b1ba051747` 校验历史 API 返回 Rerun 发起选项；`820b49d3de` 校验 Chief Bot 保存的字段，不再限定响应中不能有服务端默认字段。未修改产品行为。

| 验收命令 | 结果 |
|---|---|
| `cargo test --manifest-path backend/Cargo.toml --test pi_durable windows_owned_runtime` | 6/6 通过，退出码 0 |
| `node scripts/test-backend.mjs --output-dir backend/target/pi-durable-evidence/integration-global-backend-final` | 79 个测试二进制与 doctest 全部通过，退出码 0 |
| `npm --prefix frontend test -- --maxWorkers=2` | 391/391 通过，退出码 0；首次默认并发运行有一例超时 |
| `bun install --frozen-lockfile --offline`、`npm run build`（`frontend`） | 均通过 |

Windows 专项使用真实 Node v24.18.0 和工具后代，验证了单 Chat 释放隔离、禁止脱离 Job、绑定拒绝不执行业务，以及父进程正常退出或强杀后凭预先取得的进程句柄确认退出。本票仅涉及 `bot`，没有跨仓联调项；产品级 P38/P39 仍归票据 12。原始日志保存在 `backend/target/pi-durable-evidence/`。
