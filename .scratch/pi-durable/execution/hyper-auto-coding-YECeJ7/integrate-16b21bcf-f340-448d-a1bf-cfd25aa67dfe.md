# integrate

```json
{
  "role": "integrate",
  "agent": "hyper-integrate",
  "agent_id": "integrate-10-accept-launch-authmd-7f5e1499-6869-",
  "heads": {
    "bot": "ca762dcc9cf70c52e53f52d7e0475e172758a053",
    "tester": "a4480c4e73eb4db24c67fb4a4d0569e3149981ca"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 10 的定向回归、构建、设施自测和跨仓自动验收均通过。bot 与 tester 分别同步到 `ca762dcc9c` 和 `a4480c4e73`，原开发分支未切换，两个 worktree 均干净。无合并冲突或需提交的修复，未操作集成工作区。

| 实际命令 | 结果 | 退出码 |
|---|---:|---:|
| `cargo test --manifest-path backend/Cargo.toml --test pi_durable runtime` | 28 通过 | 0 |
| 同上，过滤 `launch` | 5 通过 | 0 |
| 同上，过滤 `auth_errors` | 10 通过 | 0 |
| 同上，过滤 `tools` | 1 通过 | 0 |
| `npm --prefix frontend test -- --testNamePattern pi-durable:launch` | 3 通过 | 0 |
| `npm --prefix frontend test -- --testNamePattern pi-durable:auth_errors` | 1 通过 | 0 |
| `npm --prefix frontend run build` | 打包成功 | 0 |
| `cargo build --manifest-path backend/Cargo.toml --locked --bin herdr-bot` | 生产后端构建成功 | 0 |
| `python self_test.py --herdr-bot-worktree "$BOT" accept-pi-durable-launch-auth.test.py` | 4 通过 | 0 |
| `python run.py --herdr-bot-worktree "$BOT" accept-pi-durable-launch-auth --help` | 列出 11 个具名场景 | 0 |
| `python run.py --herdr-bot-worktree "$BOT" accept-pi-durable-launch-auth --backend "$BACKEND" --node "$NODE" --chrome "$CHROME" --cases all --evidence-dir "$EVIDENCE"` | 11/11 场景、30 个证据格通过 | 0 |

本轮无实际失败；设施自测中的 `launch receipt missing` 和缺失 `P1` 证据是预期负例，原文已保留。11 格均确认清理，未发现凭据哨兵泄露。[原始命令、输出、退出码与来源记录](C:/Users/hugos/AppData/Local/Temp/pi10-055f19-integration-checks/) · [逐格证据](C:/Users/hugos/AppData/Local/Temp/pi10-055f19-int-a/summary.json)

两个仓库的全量套件均**未运行**，因上层执行约束禁止运行整套测试；上述结果不代表全仓通过。[H1 操作及脱敏取证材料](C:/Users/hugos/AppData/Local/Temp/pi10-055f19-int-a/h1.md)已生成。H1、H2 仍待用户确认；未读取或刷新用户常用认证，未发出真实模型请求。
