# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "30-placementmd-146cca12-81e2-4a1e-80c4-00eda12ad",
  "heads": {
    "bot": "e924999a151d67fda5d27c4d986677ca29229f81",
    "pidgin": "1983b3eb8dfc0ed6105731a00d8d8810098dbcbd",
    "tester": "db1de2caabce559a329c055b4f1ce1469fd85042"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

30 已完成并提交，三个 worktree 可交付集成。

- **bot `e924999a15`**：修复固定 Map 节点派发时重新读取 zone 绑定、导致实际 cwd 错误的问题。
- **pidgin `1983b3eb8d`**：标记 AH30 安装端真实 dock。
- **tester `db1de2caab`**：登记专项和自测，保留 24 格证据及独立进程退出确认。

**验收结果：24/24 通过，零缺格，全部清理确认。** P3 覆盖手动及固定派发后重绑；P4 覆盖双宿主同名、默认、无末级名及 Resume；P5 覆盖双宿主五类拒绝及零错误启动；P53 覆盖真实 TUI 拒绝、App 回执丢失、无 Target 及无效回执。

定向检查均为零退出：Cargo `chat_creation` 56、`chat_resume` 23、`trigger` 41、`pi_durable --include-ignored` 62、`chief_delegation native_durable` 11；pidgin typecheck、connect-bot 223、AH30 dock 2；tester 自测 4、共享 workflow 自测 6。真实版本：TUI 0.9.5、App 0.1.21、core 0.1.23、Pi 1.10.0、OMP 19.6.1。筛选 dock 不代表全仓认证。

证据根：`C:\Users\hugos\AppData\Local\Temp\ah30-x_m66kw_`。最终索引 `complete\summary.json`，截图位于各 P4 格目录；首次失败与清理竞态记录分别保留。体验评价交 39，聚焦操作记录交 34。

共享全量交 31 集成代理；沿用互斥 `Local\HerdrBotAgentHostAcceptance`。注意配置 `HERDR_TEST_NATIVE_WORKFLOW` 并包含 opt-in 的 `real_durable_dispatch`。专项还需同轮构建 `recovery_herdr_proxy`。未自行合并、未执行全仓检查。
