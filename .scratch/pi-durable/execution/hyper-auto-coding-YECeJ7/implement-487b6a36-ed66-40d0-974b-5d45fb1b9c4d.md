# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "07-abort-releasemd-7e391920-db57-4e6e-a6ec-afa88",
  "heads": {
    "bot": "da9af57a5c9edf1ebb7f6d3df9e6bf627c361f79"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 07 已提交 `da9af57a5c9edf1ebb7f6d3df9e6bf627c361f79`，未合入集成分支。

- 中止等待原生 `root.abort()` 完成，撤回排队输入；同一 Node 实例随后成功回答新消息。
- 强制释放仅终止目标 Chat 的 Windows Job。预持句柄证实 Node 和实际工具后代均已退出，另一 Chat 仍能交互。真实 Windows 退出事件被暂扣时，后端返回未确认并保留原运行、错误和占用。
- 真实页面验证了移除目标 tab、选中相邻 tab、全部释放后显示空工作区且历史入口可达。SQLite 读回证实已提交记录仍在。

**验证**：后端 `pi_durable abort_release` 3 项通过，CLI 交互 5 项及输入、异常退出各 1 项通过；前端 `pi-durable:abort_release` 1 项、含既有交互共 4 项通过。页面构建与 Chromium 实测均退出 0。使用 Node `24.18.0`、durable `1.7.0`、Chromium `156.0.8078.4`；独占回环 provider、目录、SQLite 和测试凭据均已清理。[原始日志](C:/Users/hugos/AppData/Local/Temp/pi-durable-07-evidence-jy7uPD) · [浏览器证据](C:/Users/hugos/AppData/Local/Temp/pi-durable-07-page-qPItqn)

**交接 08 / 12**：`POST /api/chats/pi-durable/{chatId}/{abort|release}` 以 `{runId}` 绑定原实例，确认完成才返回 200。释放未确认时 SSE 为 `release-unconfirmed`，该实例仍在 `Runtime.chats`。08 需实现跨后端单写者，并把现有「查看历史」入口接到独立的 durable 历史与 Resume；并发 Resume 的高层验收仍归 12。
