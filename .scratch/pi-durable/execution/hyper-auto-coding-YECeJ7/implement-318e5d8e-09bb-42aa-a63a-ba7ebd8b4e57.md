# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "02-durable-chat-runtimemd-9b8d291c-0c0d-47a0-90e",
  "heads": {
    "bot": "402a1503979876bf7cf7c57304c94eaf100c2f21"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 02 已完成并提交：`402a150397`。未合入 `dev`，worktree 可交接。

- **P9／P33**：每个活动 Chat 按需启动一个 Node，直接运行 pi-durable Harness，无需 herdr-app 或 connect-bot。通过公开 HTTP/SSE 提交输入并观察答复，以受控 provider 和真实 SQLite 核对结果。通过 Windows 进程句柄及磁盘文件独立确认 TOML 覆盖指定的 Node 和数据根确实被使用。
- **身份与就绪**：持久 Chat、运行实例和原生 conversation 身份分离。bot 保存元数据，durable 保存正文；两者均初始化成功后才返回 `201`。
- **P43**：缺少指定 Node、数据根不可用、Node 异常退出均保留可查询的失败事实。裸连资格与占用规则已写入 ADR 和词汇表，旧 Herdr 接入要求不变。

验证使用 Node `24.18.0`、pi-durable `1.7.0`、herdr-bot `0.1.0`、Rust `1.98.1`。冻结安装和网络护栏通过；`cargo test --manifest-path backend/Cargo.toml --test pi_durable runtime` **11 通过**（本票 5、01 基础 6）；`path_config`、`chat_creation initial_input_retry`、`chat_resume_pi` 分别 **8、5、8 通过**。全部退出码为 0，原始输出在 `%TEMP%/pi-durable-02-*.log`。定向场景只使用独占目录、回环端口和测试凭据；持句柄确认 Node 退出后清理夹具。

真实生产后端退出／强杀及绑定失败的高层验收仍归 12。未访问真实模型或用户认证，未交付完整 tabs 或 Resume。
