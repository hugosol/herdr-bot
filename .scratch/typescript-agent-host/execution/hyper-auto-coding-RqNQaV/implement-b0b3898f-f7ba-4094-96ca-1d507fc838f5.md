# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "15-host-target-pairmd-47922ffe-3b71-4fad-b935-96",
  "heads": {
    "bot": "feb07ec9f424878f8502878f6b7a4a7738ef74da"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 15 已实现并提交：`feb07ec9f424878f8502878f6b7a4a7738ef74da`。

- App/TUI 发起与恢复共享启动语义，独立保存启动事实、归属证明及可选控制目标。
- 覆盖 TUI 先建目标后拒绝、App 合并启动回执丢失、无可控目标以及矛盾回执不触发备用启动。
- 初始输入仅通过已认证的 connect-bot 接入投递，移除旧终端提交模拟，保留违规调用检测。

**验证通过**：票据指定六个 Cargo 测试目标共 194 项通过；另以 pi-pidgin `dev` 固定快照 `48d1bed4` 构建 native-workflow，单独运行被忽略的 `real_durable_dispatch`，通过。定向 Resume 超时检查通过，生产后端、夹具及安全壳已重新构建。

使用 Node 24.18.0、Bun 1.4.4 和独占 Cargo 目录。宿主行为由受控 CLI 验证，未运行已安装 App/TUI 的真实桌面矩阵或第三方 SDK。

工作树已交付，未操作集成分支及其他票据。
