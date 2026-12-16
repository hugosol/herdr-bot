# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-01-native-textmd-73c9782a-8813-496a-b1",
  "heads": {
    "pidgin": "3c5926fc28d76b81a35bb26d4525de97412fd544"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

**集成验收未通过，按要求中止并交回。** 已释放真实宿主窗口。

- 候选提交：`3c5926fc28d76b81a35bb26d4525de97412fd544`，包含 02、03 已合入的 `dev`，未引入 04。
- 原始 124 个失败均已逐例验证通过。AH01：3/3；AH02/03：8/8；connect-bot：207/207；framework：828/828。类型检查和静态接入检查通过。
- 最后一轮共享全量已知失败：model-cost-headless、AH01 OMP 会话租约超时、connect-bot 挂起登记、pstack setup 超时。其余未完成用例无终态，不宣称通过。
- 已取消本轮测试，未发现本票遗留的测试进程。未回写共享 Bun 缓存。

证据：`.scratch/typescript-agent-host/evidence/integration-01/`，含 `shared-full.log`、`directed-coverage.json` 和 `merge-input.log`。
