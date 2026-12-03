# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-01-windows-owned-runtimemd-03961aa1-46",
  "heads": {
    "bot": "df2714a80944b21df321ab3536998e23148961c5"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 01 集成重试通过。原开发分支 HEAD 为 `df2714a80944b21df321ab3536998e23148961c5`，已包含原实现和上轮两项测试修复。工作区与暂存区干净，无遗留冲突。本轮未新增提交，未操作 `dev` 或共享集成工作区。

| 本轮验收命令 | 结果 |
|---|---|
| `cargo test --manifest-path backend/Cargo.toml --test pi_durable windows_owned_runtime` | 6/6 通过，退出码 0 |
| `node scripts/test-backend.mjs --binary-jobs 1 --test-threads 1` | 79 个测试二进制及 doctest 全部通过，无未调度目标，退出码 0 |
| `npm --prefix frontend test -- --maxWorkers=2` | 391/391 通过，退出码 0 |
| `bun install --frozen-lockfile --offline`（`frontend`）、`npm --prefix frontend run build` | 均通过，退出码 0 |

前几次并发后端全局回归出现断言失败及超时；原始失败日志已保留。最终串行全量回归未跳过目标，也未修改断言。证据位于 `backend/target/pi-durable-evidence/integration-retry-df2714a/`。

Windows 专项使用真实 Node v24.18.0，验证了单 Chat 释放隔离、禁止后代脱离 Job、绑定拒绝时不执行业务，以及父进程正常退出或被强杀后通过预先取得的句柄确认后代退出。本票仅涉及 `bot`，无跨仓联调项；产品级 P38/P39 仍归票据 12。
