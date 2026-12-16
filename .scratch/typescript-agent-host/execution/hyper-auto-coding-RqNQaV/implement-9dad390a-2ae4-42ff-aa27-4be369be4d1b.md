# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "28-durable-isolationmd-4dc8d0b3-483c-4433-bc08-9",
  "heads": {
    "bot": "4a0b56868e6e410155fffd3bfeb9eb836eaf8962",
    "tester": "a9e7631afb74fcea1958bf12c37d990413f0ec66"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

28 / P59 已完成，双仓已提交，交由独立集成代理接管。

- bot：`4a0b56868e`，修复 Windows Job 活跃计数提前归零导致写入占用过早释放的问题。跨超时保留后代进程句柄，直到实际退出。
- tester：`a9e7631afb`，新增并登记 `accept-agent-host-durable`、专项自测及使用说明。

**验收结果：全部通过。**

- 两个真实裸连 Chat 共享 Node 24.18.0，进程、数据库和输入独立；无 connect-bot 登记或 Worker 代发。
- Worker 重建期间两者均能输入；释放 A 后 B 身份不变且继续读写。
- A 主进程退出、后代仍被持有时，另一后端恢复返回 `409 orchestrate-chat-occupied`；后代实际退出后成功恢复原 conversation。正常退出和强制退出均有完整句柄证据。

验证命令均零退出：锁定依赖安装、页面及宿主构建、Cargo `pi_durable` 62 项、`runtime_data` 27 项；默认忽略的 `real_durable_dispatch` 使用获准导出的 pi-pidgin `f364d2da` 独立构建后另跑通过。重新构建生产后端及安全壳后，tester 自测 4 项、真实专项 5/5 格通过，清理确认，无缺格、无凭据泄漏。

证据根：`C:\Users\hugos\AppData\Local\Temp\ah28-P31oJ7`。`native/` 保留首次暴露提前重获写入权的失败；`corrected/summary.json` 为修复后完整证据索引。

真实专项使用互斥 `Local\HerdrBotAgentHostAcceptance`，已释放。共享全量按约定交 31 集成代理统一执行，本票未重复运行全仓。
