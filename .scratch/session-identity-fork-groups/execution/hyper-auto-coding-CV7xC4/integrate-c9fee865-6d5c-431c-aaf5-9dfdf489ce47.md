# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-08-precise-runtime-targetmd-4748a996-c",
  "heads": {
    "bot": "dabac96335712f3441d88f123547c6cebcd4f4ef"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 08 集成验收通过。原 `bot` 开发分支已包含集成提交 `f8ee189706`，无遗留冲突，工作区干净。未操作集成工作区。

已在原分支提交两处回归修复，HEAD 为 `dabac96335`：

- `47862a796f`：Retro 浏览器用例核对所选原生文件，并验证复盘后两条源记录仍保留各自身份和分组。
- `dabac96335`：Chief 补发用例核对已验证的替任 Chief 运行目标，不再把 Pane ID 当成投递目标。

**实际验收结果**

| 命令 | 结果 |
|---|---|
| `cargo check --manifest-path backend/Cargo.toml --all-targets` | 通过 |
| `cargo test --manifest-path backend/Cargo.toml --test chat_resume --test chat_resume_concurrency --test chat_resume_omp --test chat_resume_pi --test chat_resume_timeout --test chat_source_boundary session_identity_fork_groups` | 17 通过，分目标为 4／2／5／2／3／1 |
| `node scripts/test-backend.mjs --binary-jobs 2 --test-threads 6` | 全量通过：79 个目标，无未调度目标，文档测试通过 |
| `npm --prefix frontend test` | 全量 408 通过 |
| `npm --prefix frontend run build` | 通过 |
| `npm --prefix frontend run test:browser -- chats/history/chatRetro.spec.ts chats/resume/chatResumeContract.spec.ts --workers=2` | 7 通过，覆盖 Pi／OMP 的受控 Resume／Retro 回归 |

前两轮后端全量分别记录了旧 Chief 目标断言、pi-durable 退出码 `null`（预期 `23`），以及 Run 夹具 `history-save-failed` 后 `herdr-timeout`（HTTP 500，预期 201）。Chief 断言已修复；另两项定向及最终全量均通过，未修改 pi-durable 契约。最终后端原始证据：`%TEMP%\herdr-backend-tests-PcoWna\summary.json`。

本票只列 `bot`，未运行其他仓库或全量浏览器套件。真实安装宿主的消息接收、终端定位和实际恢复／复盘仍归票据 12／14，不以受控结果代替。
