# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "02-session-initializationmd-943098cc-4d13-4c18-8",
  "heads": {
    "toolkit": "4207e6cce77f35b0f15b821c57e7c908521836fd"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 02 已完成并提交：`4207e6cce77f35b0f15b821c57e7c908521836fd`。未合入集成分支。

- **P34、P36**：A→B→A 分别初始化并重建资源；同一身份的树内导航不重启。失败、切换或关闭后清理旧资源，旧结果不能使新生命周期就绪。
- **P35、P37**：只读初始化与业务写入分离。重试不重放写入、不并行，也不重跑已成功的扩展。
- **P38**：默认首次尝试之外最多重试 2 次，间隔 250 ms，共享 15 秒总预算。可控时钟分别验证了次数先耗尽、时间在等待或执行中先耗尽，以及显式重试开启新预算。
- **P58**：model-cost 与 workflow-chat 的受影响调用方已迁移。成功绑定公开 `initialization.wait(ownerKey)` 和 `retry(ownerKey)`；它们只报告只读准备结果，不代表登记成功或允许输入。

`bun run typecheck`、`bun run check:integrations` 均通过；`bun test tests/framework -t session-identity-fork-groups` **8 通过**；13 个受影响测试文件共 **230 通过**。证据位于 `.scratch/session-identity-fork-groups/evidence/02-session-initialization/` 的 `*-verified.log`。

早期额外回归中的 P27 因默认后端夹具路径缺失未完成；该轮遗留的测试目录和生成的验收记录已清理。双宿主配对验收未运行，原生输入就绪组合与管理命令未纳入本票。
