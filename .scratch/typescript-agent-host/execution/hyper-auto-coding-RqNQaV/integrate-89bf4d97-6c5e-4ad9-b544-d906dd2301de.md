# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-23-launch-only-sdkmd-2aec2db9-5044-4c1",
  "heads": {
    "bot": "b0bab1419f0795137ca9d9471cb8fd97e5c408da"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

23 号票集成验收通过。原开发分支已同步 `003493670a`，无冲突。修复 JS 示例严格类型检查错误 `TS18046`，提交 `b0bab1419f`，工作区干净。

| 检查 | 结果 |
|---|---|
| 锁定依赖、前端、pi-durable、生产后端及安全壳构建 | 通过 |
| 指定五个 Cargo 测试目标 | 109/109 |
| `node scripts/test-backend.mjs` | 762 通过，7 忽略，doctest 通过 |
| `npm --prefix frontend test` | 458/458 |
| `npm --prefix frontend run test:browser:build -- --workers=6` | 385 通过，1 个符号链接用例按默认策略跳过 |
| Node 回归、SDK 严格类型检查、脚本及文档检查 | 通过 |

P50、P51：同一生产后端加载 `.mts`、ESM `.ts`、JS，真实 Pi 启动及恢复共 6 次成功。原生身份、登记、历史、工作目录一致，恢复未重发输入，24 个所属进程句柄均确认退出。

首次验收因归档扩展仍指向默认端口而登记超时；已将隔离副本绑定到本轮独占回环端口，重新执行完整矩阵通过。

证据：`C:/Users/hugos/AppData/Local/Temp/sdk23-X8JPSv/integration/`，原生记录位于 `bound/`。

无阻塞，未直接合入 `dev`。
