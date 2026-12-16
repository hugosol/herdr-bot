# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "01-native-textmd-b3ff07ff-222b-4b70-85fb-28ef642",
  "heads": {
    "pidgin": "c76a319cbeb91875da9d2852be0af97f528ba446"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `c76a319cbeb91875da9d2852be0af97f528ba446`，worktree 可交接。未操作集成分支。

| 验收项 | 实际证据 |
|---|---|
| P28 | 初始化、业务接入、角色上下文共享 15 秒预算；超时拒绝，恢复后零补发。真实 OMP 面板停服后仍可本地对话。 |
| P32 | Pi 1.10.0、OMP 19.6.1 的原生 user 记录与受控 provider 正文一致，未执行命令或展开 Skill。 |
| P33 | 两端均验证空闲独立开轮、忙碌默认 followUp；原有工具工作完成后才消费下一条。 |

Bun 1.4.4 验证结果：

- `bun install --frozen-lockfile`、`bun run typecheck`：通过。
- `bun test tests/harness-dock -t AH01`：3 通过，157 未选中；不代表完整 dock 认证。
- `bun test tests/connect-bot`：199 通过，8 失败，均涉及启动时额外的空 marker 写入。
- `bun run test:framework`：826 通过，1 失败，涉及既有 connect-bot 入口不符合纯重导出规则。
- `bun run check:integrations`：退出 1；connect-bot 的 Pi、OMP 均 COMPLETE，失败项为 pi-durable 供给和 durable-workflow 实现归属。

真实运行使用隔离目录、数值回环 provider 和安全关机壳。Pi 在 Node 24.18.0 首次出现 `UV_HANDLE_CLOSING`，改用已安装的 Node 22.19.0 后通过。最终两端各消费 5 次受控请求，进程均退出 0、无强杀，目录已清理。

上述非本票行为的回归失败仍未解决，未降低断言或扩展修改范围。
