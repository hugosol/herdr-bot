# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "09-authorized-notificationmd-b786f533-4c74-45e0-",
  "heads": {
    "bot": "8987558a6e8907949d3e0c444b9aca3d54281839"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `8987558a6e`，worktree 可交接集成。

- **P26**：验证业务身份、委派角色、同组普通登记、旧凭据、离线及 chief 撤权；不恢复退役角色。
- **P44**：验证保存失败零通知、管理会话精确路由、同一报告不重复通知、拒绝与未知结果独立读回，以及诊断脱敏。报告通知不再使用终端提交。

Node 24.18.0、Bun 1.4.4，依赖安装及构建成功。指定 Cargo 测试 **69 项通过**，补充 `session_expiry` 定向测试 **5 项通过**。已重新构建生产二进制及安全壳。

**验证边界**：通过真实后端与受控 durable 协议对端核对报告及接收标记；未验证实际模型上下文。现有公开入口无法建立合法 Pi/OMP chief，未伪造业务资格。未操作集成分支或其他票据。
