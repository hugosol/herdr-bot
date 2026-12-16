# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "26-app-hostmd-6797136b-77a8-45bc-9902-c2670440ca",
  "heads": {
    "bot": "03ee1dd865fd4d40f3fe0c0b32e105ac8b6c327b"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `03ee1dd865fd4d40f3fe0c0b32e105ac8b6c327b`，交出 worktree。

- **P4/P5**：App 发起与恢复按 cwd 选择唯一可用本机 Space；歧义、远程、归属不明及查询失败拒绝启动。
- **P53**：分离 Tab 回执、实际启动与进程归属，失联或畸形回执不重发。定位、关闭前重核 core、进程、cwd 和操作范围。
- 保留 Rust App 实现，不依赖 TUI 扩展或终端输入。

**验证通过：**冻结安装、前端构建、Cargo 生产及安全壳构建和最终重建；指定五个 Cargo 测试目标共 110 项；`node --test agent-host/app.test.mjs agent-host/sdk.test.mjs` 共 10 项；严格 TypeScript 检查。

**真实验收：**Windows 隔离 App 0.1.21、双 core 0.1.23、Pi 1.10.0、OMP 19.6.1，使用独占目录与回环受控 provider。确认 Pi Resume 身份、OMP 默认放置、同地址异 core 拒控、实际聚焦及关闭范围。生产 HTTP 发起 Pi 到达 `initializing/started`，原生启动与 cwd 已观察。最终两轮分别持句柄确认 48、26 个进程退出；早期探索有一个延迟退出进程，未取得其句柄退出证明。证据位于 `%TEMP%\a26s7y341ce`。

**集成交接：**与 24 收敛 `agent-command.mts`，与 25 收敛 SDK 声明。27 合入后复验 Worker 控制、OMP supervisor 后代归属及完整受管接入；本票未独立认证这些跨票路径。共享全量回归按约定交由 27 集成代理执行。
