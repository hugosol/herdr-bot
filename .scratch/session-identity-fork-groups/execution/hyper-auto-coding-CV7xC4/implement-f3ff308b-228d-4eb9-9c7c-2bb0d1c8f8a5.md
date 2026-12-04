# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "15-paired-launch-rolesmd-b941628c-6c7f-4ae0-a84d",
  "heads": {
    "bot": "51fe82cd032f57b9b80c7969c2cac427eedd8712",
    "toolkit": "4a7bd50807df63ffd05f9eef2456ad2ae49b0846",
    "tester": "b9d522457ce5902a826b4ebe8e90626639f77750"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 15 已实现并提交，未合入集成分支。Bot 提交 `51fe82cd03`；Tester 提交 `b9d522457c`；Toolkit 无需修改。

**双宿主验收：16/16 通过。** OMP 和 Pi 均使用独占 Herdr 与本地受控 provider。全部所属进程的退出已确认；使用本轮 36 个已知登记凭据扫描归档，未发现泄露。

| 覆盖 | 实际验证 |
|---|---|
| P20、P29 | chief、manager、node 原生工具及越权对照；冲突不覆盖原角色；Task 名称、模型自报和分组不授予权限；手动接入对照成立。 |
| P28 | 分别延迟原生身份和接入资格；启动可见，正式关联未提前确认；首个 provider 请求具备角色上下文。 |
| P30、P58 | fork、Resume、重连后使用当前资格；独立的初始任务与 Skill 标记，以及审批、报告和委派均未重放。 |
| P35、P45、P46 | Windows 持久写入失败、登记回执丢失、初始输入回执丢失分别验证。只读重试未重复登记；HTTP 区分已启动、已接入、未提交和提交结果未知。 |
| P47 | 扫描本票归档的 HTTP/SSE、终端、日志、历史与 provider 请求。 |

**实际检查：**
- Bot：`cargo test --manifest-path backend/Cargo.toml --test <target> session_identity_fork_groups` 五个目标全通过：`chat_creation` 2、`chat_creation_detached` 1、`chief_authority` 2、`chief_delegation` 4、`connect_history_failures` 6。前端构建及 `cargo build --locked` 指定的生产二进制和两个示例均成功。
- Toolkit：`bun run typecheck`、`bun run check:integrations` 通过；指定 Bun 定向测试 20/20 通过。首次测试受继承的启动环境变量影响，原失败日志已保留。
- Tester：指定 `self_test.py` 入口 3/3 通过；`run.py ... --hosts all --cases all` 退出码 0。此前诊断失败和最终运行的一条回环连接重置日志均保留；无格子或进程清理失败。

证据：`%TEMP%/h15-40h13otc/matrix7/`（`summary.json`、`provenance.json`、逐格证据）；Bot 原始检查日志在 `%TEMP%/h15checks.jpmJul/`；Toolkit 原始日志在 `%TEMP%/h15tk.jodSz7/`，干净环境重跑日志在 `%TEMP%/h15-40h13otc/`。

本票自动验收无未完成项。不声称验证真实模型；未操作用户会话、真实数据或真实关机。
