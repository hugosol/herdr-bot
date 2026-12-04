# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-07-input-readinessmd-e2afa4b0-ad5a-4f8",
  "heads": {
    "toolkit": "3081736699fbcc098851be14c84c9192d1a6eb6b"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

**07 的定向验收通过；Toolkit 全局验收仍未通过。** 已确认原开发分支包含同步提交 `7204126407`，无遗留合并冲突。回归修复提交为 `bc4e999846`、`3081736699`，原 worktree 干净，未操作集成工作区。

修复了 OMP 原生拒绝结果、显式重试和关闭后不重放旧输入的验收断言，并迁移了 Pi、workflow 和 model-cost 的直接测试消费者。

| 实际检查 | 结果 |
|---|---|
| `bun run typecheck`、`bun run check:integrations` | 均退出 0 |
| 票据指定的 `session-identity-fork-groups` 定向测试 | 56 通过 |
| model-cost 与静态集成消费者 | 94 通过 |
| OMP 原生就绪、拒绝和恢复回归 | 6 通过 |
| 原生 workflow 工具回归 | 12 通过 |
| Windows statechart | 5 通过 |
| `bun run test` | 两次均退出 1。初次 1823 通过、260 失败、12 errors；隔离继承的 Herdr 环境并配置依赖后，1993 通过、90 失败、7 errors。随后修复的本票用例已定向通过，未取得最终全局绿灯。 |

全局运行的明确阻塞是：本票只分配 Toolkit worktree，而真实后端测试报 `Real backend interop requires …\herdr-bot\backend\target\debug\examples\safe_shutdown_shell.exe; set HERDR_BOT_REPO and build safe_shutdown_shell plus herdr-fixture in that checkout.` 未借用其他票据或共享工作区的构建。全局日志还保留了 Pi 子会话父身份读回为 `null`、旧上下文读取异常，以及 OMP 临时目录清理 `EPERM`。证据位于 `.scratch/session-identity-fork-groups/evidence/integration-07-1796338161/`。

P43 的公开命令入口已验证，但未证明真实 OMP 同一队列中的管理命令能抢先打断正在等待的 `input` hook。双宿主跨仓专项归 13；P32/P33 的真实模型人工试用仍未确认。未运行真实模型、修改真实数据或执行关机。
