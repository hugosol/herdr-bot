# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "06-connection-lifecyclemd-b71d3b7a-fb16-42a9-a33",
  "heads": {
    "toolkit": "807cc9b368d406e8e0e80a7cb88ede8ad95c45d7"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `807cc9b368`，交由独立集成代理接管；未自行合入或部署。

- **P24／P25**：`off` 立即停止心跳和业务发送、清除本地凭据，不删除 Chat 历史或角色。受控 OMP 验证关闭后普通输入仍到达 provider；重新接入后业务操作仍由后端授权。
- **P26**：只有收到有效注销回执才报告远端已释放。回执丢失、无效响应以及 Pi 延迟进入下一会话均验证为「远端注销未确认」。
- **P30／P58**：切换先结束旧接入，再根据当前原生身份及 fork 证据申请新资格，不沿用 token、不抢占。来源未知可显式重试；fork、Resume 和重连不重放启动关联或已取消的审批。
- **P47**：workflow、chief、manager、node 和报告共用当前接入；受控响应回显凭据时，工具反馈会脱敏。

**实际验证**：`bun run typecheck`、`bun run check:integrations` 均通过。指定的 `bun test tests/connect-bot tests/workflow-chat -t session-identity-fork-groups` **17 项通过**；另有 40 项工作流回归、3 项 HTTP 超时回归和 3 项已安装 OMP／Pi 受控宿主检查通过。证据：[静态检查](proc://bg_350)、[票据与 HTTP 测试](proc://bg_349)、[工作流](proc://bg_345)、[OMP 关闭后输入](proc://bg_344)、[双宿主切换](proc://bg_347)。

迭代中曾出现缺依赖、继承受管环境变量和测试夹具时序失败，修正后复验通过。未观察到清理失败；未运行真实后端配对或人工验收，未操作用户数据、既有会话、真实模型或真实关机。
