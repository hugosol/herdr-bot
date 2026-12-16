# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "04-loopback-receivermd-944c1eec-743a-4c29-b43f-3",
  "heads": {
    "pidgin": "e218d347668561938d72c01c821c34e8ea475b45"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `e218d347668561938d72c01c821c34e8ea475b45`，worktree 可交接。

- **P22、P27**：仅监听 `127.0.0.1` 动态端口，使用 AES-256-GCM 认证加密请求和响应，核对接入、原生身份并拒绝重放。精确协议及互操作向量已写入 `extensions/connect-bot/README.md`。
- **P23、P37**：监听失败仍登记并上报；仅当前会话实际 `round_start` 增加 `roundSequence`。状态与心跳共用该事实。
- **P29、P31**：等待期间撤销接入可取消尚未提交的输入；区分拒绝、已发起和未知，不等待模型完成。隔离接收端测试 7/7 通过。
- **真实宿主**：Pi 1.10.0、OMP 19.6.1 均实际消费普通文本和用户归因 Skill，拒绝缺失 Skill；核实回环监听、两轮状态和撤销。使用隔离配置及受控 provider，两端退出码均为 0，无超时，夹具已清理。

**Bun 1.4.4 验证结果**

| 命令 | 结果 |
|---|---|
| `bun install --frozen-lockfile` | 通过 |
| `bun run typecheck` | 通过 |
| `bun run check:integrations` | 通过 |
| `bun run test:framework` | 830 通过 |
| `bun test tests/harness-dock -t AH04` | 2 通过，非完整 dock 认证 |
| `bun test tests/connect-bot` | 209 通过，7 失败 |

**未完成配套验证**：独占构建的旧版 `4285980` 安全后端拒绝新增 `inputPort`，且不接受 `roundSequence`。受影响的是 `budget-regression` 1 例、`harness-exit-budget` 1 例、`history-interop` 2 例、`panel-registration-lifecycle` 3 例。需 06 新版后端配套后重验，未引入旧协议回退。旧端口泄露及跨接入完整验收仍归 11、12。

证据位于 `.scratch/typescript-agent-host/evidence/ah04/`。
