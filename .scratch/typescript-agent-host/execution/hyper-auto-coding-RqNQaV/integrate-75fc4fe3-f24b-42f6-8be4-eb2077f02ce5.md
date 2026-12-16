# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-19-zone-only-launchmd-9360c56f-5621-4a",
  "heads": {
    "bot": "b9f455f5f88e764d57e5901fabdd923ea097a6e0"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 19 已完成集成验收，17、19、22 共享全量通过。

- 同步候选：`fb18b3c3c96182166cf2a1a9330400ff03af7a73`
- 覆盖提交：17 `0821156f`、19 `b29dfcfd`、22 `e8eea229`
- 修复提交：`b9f455f5f88e764d57e5901fabdd923ea097a6e0`
- 原开发分支工作树干净，无遗留冲突。

| 验收命令 | 结果 |
|---|---:|
| `cargo test` 指定五个目标 | 126 通过 |
| `npm --prefix frontend test -- -t AH19` | 7 通过 |
| `npm --prefix frontend run test:browser:build -- --grep AH19 --workers=1` | 6 通过 |
| `node --test scripts/migrate-chat-identity.test.mjs` | 34 通过 |
| `node scripts/test-backend.mjs --binary-jobs 2 --test-threads 4` | 76 个二进制全部通过，756 用例通过，7 默认忽略；doctest 通过 |
| `npm --prefix frontend test -- --maxWorkers=4` | 456 通过 |
| `npm --prefix frontend run test:browser:build -- --workers=4` | 383 通过，1 手动符号链接用例跳过 |
| 独立 native-workflow dispatch | 1 通过 |
| Durable、代理及网络护栏 Node 回归 | 29 通过 |

**原始失败与修复：**首次浏览器全量 382 通过、1 失败、1 跳过。`chatResumePi.spec.ts` 仍从降级说明查找 `w-target`，已改为从结构化 `result.target.workspaceId` 核对实际目标，并保留默认 Workspace 策略和页面提示断言。失败用例单独复验通过，随后完整浏览器回归通过。

**隔离与清理：**使用 Node 24.18.0、Bun 1.4.4、本票独占 Cargo 目录；从 pi-pidgin `501544f1` 只读导出并独立构建 native-workflow。所有验收命令结束，未观察到清理失败。未运行真实 LAN、mDNS、手动符号链接或真实外部 agent 验收。

证据保留于本票 `target/`，包括 `shared-backend/summary.json`、`shared-browser.log`、`shared-browser-original-failure/`、`shared-pi-resume.log` 和 `shared-browser-final.log`。无阻塞，等待宿主排队合并。
