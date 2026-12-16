# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "16-launch-report-scopemd-8d05c329-ea90-4cd5-a258",
  "heads": {
    "pidgin": "0cd77fedc70cf3201337a31e3f198c8ce504a025"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 16 已实现并提交：`0cd77fedc70cf3201337a31e3f198c8ce504a025`，可交接集成。

- **生命周期隔离**：首次主会话独占启动关联；子会话、迟到结束不影响当前所有者，切换取消待提交输入。
- **独立启动**：AH16 覆盖相同原生身份、乱序登记回执和 Pi 跨启动切换；真实 Pi 首启及 Resume 分别验证独立上报。
- **协议保持**：旧关联字段限于启动通信边界，未引入双发、协商或回退。

Bun 1.4.4 验证结果：

| 检查 | 结果 |
|---|---|
| `bun install --frozen-lockfile` | 成功 |
| `bun run typecheck` | 通过 |
| `bun test tests/connect-bot` | 219 通过 |
| `bun run test:framework` | 830 通过 |
| `bun run check:integrations` | 通过 |
| `bun test tests/harness-dock -t AH16` | 3 通过，165 筛除 |

真实检查使用已安装的 Pi 1.10.0（Node 24.18.0）和 OMP 19.6.1，隔离配置及数值回环受控 provider。实际观察到原生输入消费、切换注销及重新登记。前期 OMP 清理锁、原生 PID 差异和退出 143 已分别处理；最终所有自有进程退出码为 0，子进程句柄及目录清理完成。

配套安全壳由 `b22f6fc3` 快照独立构建，检查后已移除。本次仅为 AH16 定向验证，不代表完整 dock 认证；未合入集成分支。
