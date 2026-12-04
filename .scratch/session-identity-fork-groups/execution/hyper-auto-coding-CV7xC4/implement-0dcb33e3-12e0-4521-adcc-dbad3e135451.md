# implement

```json
{
  "role": "implement",
  "agent": "tdd",
  "agent_id": "12-paired-identity-admissionmd-72a82249-149b-488",
  "heads": {
    "bot": "014e0ab4c17edbbb9fe558de7e6142e4561fe0ce",
    "toolkit": "fc35619e1f53dce6e3b0993618ec0a27f09b688b",
    "tester": "d8c32bc0ad40d19e93d842cbc389c89a973948d2"
  },
  "exitCode": 0,
  "aborted": false,
  "truncated": false
}
```

票据 12 已实现并提交，未操作集成分支。修复了 Pi 切回已有 fork 时，异步核验来源后丢失原生会话上下文、导致旧接入已注销但新接入未发出的缺陷。

- **Bot**：`chat_identity`、`session_expiry`、`session_write_boundary`、`chat_resume_concurrency`、`runtime_data` 的定向测试共 **9 项通过**；前端构建及生产后端和两个安全验收产物构建均退出 0。日志：`%TEMP%\i12-bot-oppQdU`。
- **Toolkit**：`bun run typecheck`、`bun run check:integrations`、指定 Bun 回归均退出 0，**42 项通过**。提交 `fc35619e1f`；日志：`%TEMP%\i12-toolkit-85Jpn9`。
- **Tester**：指定设施自测 **4 项通过**，共享传输自测 **2 项通过**。`accept-session-identity-admission --hosts all --cases all` 退出 **0**，OMP **19/19**、Pi **20/20**。覆盖原生身份与来源、接入竞争、陈旧凭据、真实消息与终端目标、离线保留与到期、关闭回执及后端重启。提交 `cb5a09b1ed`、`d8c32bc0ad`。

最终证据：`%TEMP%\i12-a7\summary.json`、`tester-run.json` 及逐格 `case.json`。**119 个 Windows Job 均确认无活跃进程，零清理失败；扫描 1,433 份证据文件，未发现已知 token。** 原始失败保留在 `i12-a1` 至 `i12-a6`，未用于认证整票。最终无未运行格或待人工确认项；查询失败和循环是传输边界故障对照，受控 provider 不证明真实模型表现。
