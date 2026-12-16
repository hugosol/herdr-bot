# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "24-direct-terminalmd-c585314c-54f2-49e4-8e11-64d",
  "heads": {
    "bot": "27f0260146e4919d26a57bb6dcfcbe23c5680ed2"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 24 已实现并提交 `27f0260146`，worktree 可交接。

- **配置**：仅缺少宿主配置时默认 Direct；已有 Herdr 选择保留，无效配置仍拒绝启动。
- **终端**：Windows 实测 Pi 1.10.0、OMP 19.6.1 均成功发起并恢复原会话。可见独立控制台接受键盘事件，原生界面和历史均记录受控 provider 响应。修复了 OMP supervisor 与实际交互进程 PID 不同导致的接入拒绝。
- **存活**：四次实际关闭 Worker 专用 Job 后，旧进程句柄仍存活，原窗口均完成新一轮交互；清理时确认所属进程退出。

验证全部通过：冻结依赖安装、前端构建、生产二进制与安全壳构建；`herdr_config` 9 项、`chat_creation` 56 项、`chat_resume` 23 项、`runtime_data worker_launch::` 6 项、配置单测及 SDK 测试。Cargo 检查后已重新构建生产产物。

隔离验收使用 Node 24.18.0、Bun 1.4.4、pi-pidgin `f364d2da1b1225cc9df3e7059b99c852fc7d3ffa`，仅访问自有数值回环 provider。脱敏证据位于 `%TEMP%\t24-0fHcnl\final-{pi,omp}.log`。

**集成交接**：保留 `worker/process.rs` 的 supervisor 子进程句柄核验，与 27 的 Worker 接线合并；25、26 共用 `agent-command.mts`。共享全量由 27 集成代理统一执行。本票未代替后续完整场景及人工体验签收。
