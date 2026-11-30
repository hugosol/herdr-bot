# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "02-startup-task-botmd-20b1edf7-e2bd-44b7-8630-15",
  "heads": {
    "bot": "fe5191da62951e9bd63aebedfb066f87e3a09917"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

已提交 `fe5191da62`，未合入集成分支。后端初始化成功后，从服务 TOML 同目录的 `meta-data/triggers.json` 读取一次规则快照；启用的启动规则通过 `bot_id` 发起独立 Chat，无需浏览器。非空 `fallbacks`、直接指定 Task／Map／脚本以及缺少显式 zone 的动作均被拒绝，不会部分执行。

定向验证共 **13 项通过**：`trigger` 4 项、`runtime_data` 3 项、`chat_creation` 5 项、`chief_delegation` 1 项。Trigger 场景覆盖初始化失败零调用、禁用对照、刷新不重跑、重启采用新配置、实际输入字节与 cwd，以及区分启动被拒绝和启动后输入失败。新增检查入口：

```sh
cargo test --manifest-path backend/Cargo.toml --test trigger startup::
```

[配置示例](meta-data/docs/usage.md#后端启动-trigger)和 [H1 四组合的隔离配置与取证步骤](docs/agents/testing.md#启动-trigger-发起独立-task-chath1)已交付。H1 的实际 Herdr／agent 组合尚未执行，不计为原生通过。
