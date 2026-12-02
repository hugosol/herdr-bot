# 09: chief 确定不存在时用独立输入创建 chief

**What to build:** 用户先向当前 chief 发送 A，只有确定 ChiefAbsent 才调用绑定 chief Task 的 Bot，以该降级项自己的 B 创建 chief；保留现有唯一授权和角色边界。

**Delivers:** P23 (ChiefAbsent 真实创建匹配), P28 (自动), P30, P31

**Blocked by:** 06: 按最近确定错误执行有限有序降级

**Repositories:** bot

**Status:** ready-for-agent

## Acceptance criteria

- [ ] 允许 when、description、input_rule、output_rule 四字段均为空且存在的 Bot 绑定 chief Task；身份、名称、执行目标互斥与其余定义要求不放宽，不把空字段当缺字段。
- [ ] 扩展 Task 型 Bot 的适用发起入口，使 Trigger 可以运行 chief Bot；不新增绕过 Bot 的 chief 专用动作。同步调整 Bot 词汇说明，不混淆 Task 的 trigger config。
- [ ] 真实 ChiefAbsent 匹配后，A 没有投递，B 经正常初始输入链路提交；不在创建后重放 A，实际独立输入记录证明无继承。
- [ ] 并发 Trigger 创建、已有 chief 身份、旧进程仍存活等对照均保留唯一授权和占用保护；不接管、撤销或替换现存身份。身份唯一与进程唯一分开取证。
- [ ] 普通 Map node 和 chief 委派继续拒绝将 chief Task 作为普通工作执行者，正向 Trigger 创建不能放宽这些公开入口。
- [ ] 运行新增 S1 chief Trigger 测试及受影响 chief_authority、chief_delegation、workflow_dispatch Bot 定义／角色用例；每个新增白名单成员仍须独立行为证据。
- [ ] 准备 H7 的完整隔离配置、四空字段 Bot、当前角色读回、真实创建与 B 接收步骤，以及 A 不重放的独立证据。

