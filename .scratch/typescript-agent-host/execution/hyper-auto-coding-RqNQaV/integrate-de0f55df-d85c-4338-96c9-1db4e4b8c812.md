# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-29-official-launchmd-e22b060b-872b-49f",
  "heads": {
    "bot": "4afd25f59287e9410ed66857bb522ceeaf3ccf6d",
    "pidgin": "72646584a043b08cbd2f275ad7c670edbe34ab06",
    "tester": "4d38915c7ca5c7deb9ca0d0d5f564bf337f9abe7"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

29 专项集成完成，三个原开发 worktree 均干净，可交回宿主合入。

- **bot** `4afd25f5`：构建成功；Cargo 三个目标 75 通过，TUI SDK 27 通过。未授权的跨卷符号链接手动项未计通过。
- **pidgin** `72646584`：typecheck、check:integrations 通过；connect-bot 223、framework 831、真实 AH29 dock 2 通过。
- **tester** `4d38915c`：解决 `run.py` 冲突，保留 durable 和 launch 两个入口并提交合并。专项及相关自测 12 通过。

`accept-agent-host-launch --cases all` 退出码 0，**12/12 通过**，全部所属进程退出已确认，无清理错误。TUI Pi 实际使用 Node 24.18.0，Direct、App 和 dock Pi 使用 22.19.0。

证据：`C:\Users\hugos\AppData\Local\Temp\hyper-ticket-1jaFZx-evidence\integration\matrix\summary.json`。同级保留命令、构建来源及回归日志。

按最新安排，28–31 共享全量由 31 集成代理执行，本票不提前宣称全量通过。
