# 01: 保留 Chat 发起的确定失败与真实启动边界

**What to build:** 先将现有 Chat 发起链路的确定未启动、已经启动和结果不确定事实传递给调用方，使后续 Trigger 能安全决定是否继续执行；既有入口的外部行为及输入重试策略保持不变。

**Delivers:** enabling: unblocks P23, P24, P25, P26, P32

**Blocked by:** None (can start immediately).

**Repositories:** bot

**Status:** ready-for-agent

## Acceptance criteria

- [ ] 围绕实际 Chat 发起接口提供可复用 Rust 领域错误及效果事实，保留原始诊断；不改写无关内部错误，不建立压平 Chat／Map／Script 的共享错误分类。
- [ ] 已创建 Tab 但外部明确拒绝 agent 启动，与无法确定 agent 是否启动分开；前者可以保留确定发起失败，后者对降级表示 Unknown。已有 Tab 不回滚。
- [ ] agent 成功启动后，ready、接入确认、初始输入提交和后续业务失败都保留“已启动”事实，不把顶层 Result 失败解释为未执行。
- [ ] 既有底层输入重试次数、时序与取消策略不变，重试不能清除已经越过的启动边界。
- [ ] 经现有公开 Chat 发起入口及受控宿主记录验证上述事实，运行受影响 chat_creation 与 chief_authority 调用方用例；类型检查覆盖错误契约消费者。
- [ ] 本票不单独认领 Trigger 的 S1 承诺验收；06 拥有 P23–P26、P32 的 Trigger／Chat 主验收测试。不得以内部错误转换单测替代这些测试。

