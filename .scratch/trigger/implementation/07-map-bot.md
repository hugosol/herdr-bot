# 07: 调用 Map 型 Bot 并按管理者启动划界

**What to build:** 用户通过 Trigger 的 bot_id 发起 Run 和管理者 Chat，完整提供业务要求、文件、执行位置及管理者选项；仅在管理者 agent 尚未启动的已验证确定失败时允许降级。

**Delivers:** P11 (Map), P13 (自动), P19 (Map 输入), P23 (Map), P24 (Map), P26 (Map 自动)

**Blocked by:** 06: 按最近确定错误执行有限有序降级

**Repositories:** bot

**Status:** ready-for-agent

## Acceptance criteria

- [ ] 通过 Bot 的 Map 绑定复用现有 Run 发起与管理者配置、安全和输入检查，不支持在 Trigger 直接指定 Map 绕过 Bot。
- [ ] 独立公开读回 Run 与管理者 Chat 关联，受控宿主核对实际管理者启动、配置输入、文件和 cwd；不把 Run 发起当作业务完成。
- [ ] Map 拥有可复用 Rust 领域错误；外层只包装来源和领域错误，不压平为第二套共享分类。发布匹配项必须逐项证明确定失败发生在管理者启动之前。
- [ ] 启动超时或回执丢失不能证明未启动时，保留 Unknown 和独立外部执行记录，备用动作零调用。
- [ ] 管理者 agent 一旦成功启动，之后 ready、接入、初始输入、节点或 Run 后续业务失败都不进入降级；以管理者启动而非 Run 完成为边界。
- [ ] 运行 S1 新增 Map Trigger 测试和受影响 workflow_start、workflow_dispatch、chief_delegation 调用方回归。
- [ ] 准备 H2、H6 的 Map 原生格：隔离 Map／Bot、实际管理者进程、Run／Chat 关联、输入证据、启动后失败操作和备用调用零次数证据。

