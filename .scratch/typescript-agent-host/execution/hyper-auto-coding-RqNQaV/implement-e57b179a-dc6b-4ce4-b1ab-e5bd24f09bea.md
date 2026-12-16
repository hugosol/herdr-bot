# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "35-crash-continuitymd-cc117f55-fb93-4110-8af0-50",
  "heads": {
    "bot": "a0086b8b9836b314bbe2835bae7ac9093892aa39",
    "pidgin": "a03ef4a1909b56b861ae5e9835dd88e2ee74ecf1",
    "tester": "532ba16864779dc3bb9bf51e7f273e8b99c3d2d3"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

AH35 已实现并提交：

- tester：`532ba16864`
- pidgin：`a03ef4a190`
- bot：无需修改。

**验收通过**：已安装 Pi 1.10.0、OMP 19.6.1 各六格全部通过。P30 重建前后无重复输入或终端回退；P56 启动、定位、关闭中断均未重放，三次重建耗尽后已有接入仍各收到一次新消息。所属进程均持句柄确认退出，清理错误为零。

专项结果：Cargo 56+23+62，通过另行执行的 ignored 用例 1；pidgin typecheck、connect-bot 224、AH35 dock 2；tester 自测 3、workflow 自测 6、真实黑盒全部通过。首次 Cargo 9 项失败、connect-bot 162 项失败及 2 个错误均已保留，隔离核验通过。

证据：`C:/Users/hugos/AppData/Local/Temp/ah35-yGuurY/checks.json`，逐格索引 `evidence/summary.json`。

交接：35 集成代理负责 32–35 三仓全量。真实验收使用 `Local\HerdrBotAgentHostAcceptance`，清除父会话继承的三个 `HERDR_BOT_*` 启动关联变量。本次 dock 为筛选专项，不代表全仓认证。
