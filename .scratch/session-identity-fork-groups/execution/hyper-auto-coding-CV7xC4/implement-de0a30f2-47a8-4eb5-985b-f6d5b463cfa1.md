# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "11-paired-initializationmd-d0c335c6-9fe7-4482-b4",
  "heads": {
    "bot": "014e0ab4c17edbbb9fe558de7e6142e4561fe0ce",
    "toolkit": "68f951909c32b7f829fa8298693ccea055421cbc",
    "tester": "0c2bce379bf1a3ac46201b9509a21e6e4a5a1936"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

11 号票实现与验收通过，已提交，待独立集成。Tester：`0c2bce379b`；Toolkit：`68f951909c`；Bot 无源码改动。未操作集成分支，未部署。

真实 OMP 19.4.0 和 Pi 1.7.0 各通过 5 格，共 **10/10**：

- **P34 / P36 / P58**：验证 A→B→A、同身份树内导航、退出后由新进程恢复 A，以及实际扩展能力和资源的释放、重建。迁移了旧 dock 的一次初始化断言。
- **P35 / P37**：对真实 HTTP 读请求注入故障；仅失败扩展重试，成功扩展资源持续可用。HTTP 记录、历史和备忘读回及持久文件哈希均证明未重放登记、分组或业务写入。
- **P38**：分别先耗尽次数和总时间；验证等待计入预算、显式重试开启新预算，以及迟到结果不污染新一轮。
- **P47**：10 格均确认所属进程退出；归档证据扫描未发现已知登记凭据。

| 仓库 | 实际验证 |
|---|---|
| Bot | `cargo test --manifest-path backend/Cargo.toml --test session_write_boundary session_identity_fork_groups`：1 通过；同命令的 `connect_history_failures`：6 通过。前端构建、生产后端和两个指定 example 构建均通过。 |
| Toolkit | `bun run typecheck`、`bun run check:integrations` 通过；`bun test tests/framework tests/connect-bot tests/workflow-chat -t session-identity-fork-groups`：41 通过；迁移后的 OMP dock 定向测试：1 通过。 |
| Tester | `self_test.py … accept-session-identity-lifecycle.test.py`：3 通过；`run.py … accept-session-identity-lifecycle --hosts all --cases all …`：10 通过，退出码 0。 |

证据：`C:/Users/hugos/AppData/Local/Temp/h11-J50NQy/`。最终矩阵见 `native-12/summary.json`；同目录保留来源、逐格证据、命令及退出码，早期失败记录也保留。最终无未运行格、清理失败或待人工确认项；未调用真实模型或执行真实关机。
