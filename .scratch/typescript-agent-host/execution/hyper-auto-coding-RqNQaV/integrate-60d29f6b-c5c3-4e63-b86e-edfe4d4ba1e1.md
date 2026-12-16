# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-26-app-hostmd-d0fdef9c-58bd-4dee-b279-",
  "heads": {
    "bot": "784915d6397c7f1786a28a5f383727ea5493f01a"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

26-app-host.md 集成专项验收通过。原开发分支已同步至 `784915d`，包含实现提交 `03ee1dd`，无冲突，工作区干净，无需新增提交。

- `bun install --frozen-lockfile`、前端构建、Cargo 生产及安全壳构建、测试后重建均通过。
- 指定五个 Cargo 测试目标共 **110 项通过**。
- App/SDK Node 测试 **10 项通过**，严格 TypeScript 检查通过。
- 真实 Windows App 0.1.21、双 core 0.1.23、Pi 1.10.0、OMP 19.6.1：验证 Pi Resume 身份、OMP 默认放置、同地址异 core 拒控、聚焦与关闭范围、重名及缺省位置不可用时拒绝启动。103 个持有进程句柄均确认退出，Job 活跃进程为零。

证据及截图：`C:\Users\hugos\AppData\Local\Temp\i26mw_xbcvu`

按最新分工，共享全量回归由 27 集成代理执行，本票不宣称全量通过。无阻塞。
