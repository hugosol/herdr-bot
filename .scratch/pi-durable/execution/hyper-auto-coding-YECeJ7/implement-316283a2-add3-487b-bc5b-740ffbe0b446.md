# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "12-accept-lifecycle-resumemd-2b766d3c-f01f-491f-",
  "heads": {
    "bot": "19cf60e169e4fc3630252327e44d9250362a6fad",
    "tester": "6f44ccd0aabbfbbebd536e2d8e4f72e7c0cd6d69"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 12 已实现并提交，待独立集成；未合入 `dev`。bot：`19cf60e169`；tester：`6f44ccd0aa`。

- **Bot 检查**：四组后端定向测试分别通过 6、36、3、8 项；两组前端定向测试各通过 1 项。前端构建及 `cargo build --locked --bin herdr-bot` 均成功。
- **Tester 设施自测**：5/5 通过，覆盖缺失证据、错误传播、产物来源不符、清理失败及诊断子集不算整票通过。
- **AUTO 验收**：11/11 通过，全部确认清理，无未验证格。覆盖中止与队列撤回、并行 Chat 与跨后端单写者、真实 Windows 进程正常退出和强杀、SQLite 历史与显式 Resume、原 cwd 和存储故障。
- **H1/H2**：仍待用户确认。已准备 H2 的身份核对、恢复前后记录、初始输入计数步骤和脱敏模板；未访问真实模型或用户凭据。

最终证据：`%TEMP%/pi-life-12-auto-complete/summary.json`。命令、原始 stdout/stderr 和退出码：`%TEMP%/pi-life-12-checks/`。早期失败证据均保留，未计为通过。
