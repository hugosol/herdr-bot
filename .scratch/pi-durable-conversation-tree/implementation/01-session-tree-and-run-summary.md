# 01: 会话树结构与运行概要

**What to build:** 选中 pi-durable Chat 时，在 conversation header 与正文之间显示会话树。根 conversation 在顶部；现有 `workflow.calls` 中每个 Map 调用显示为一条 Map manager conversation 边，子调用的 `callId` 等于父节点 `attemptId` 时挂在父 dispatch 下，按 task id 排序；没有 `attemptId` 的未派发 node 不进入树。原有的 Map 调用折叠区改为树下默认折叠的“运行概要”，继续显示全部 call/node、审批、报告、输出和未派发定义。没有 Map 调用的 Chat 仍显示根 conversation 和空树状态。树只读 frozen workflow snapshot，不读 Map 源文件，不读子 Chat history，不新增持久字段。

**Delivers:** P1, P2, P12, P17, P27

**Blocked by:** None (can start immediately)

**Repositories:** herdr-bot

**Status:** ready-for-agent

- [ ] 树显示根 conversation、Map manager conversation 边和嵌套 Map；子 Map 挂在父 dispatch 下，分支按 task id 排序。
- [ ] 没有 `attemptId` 的未派发 node 不出现在树里，只保留在运行概要中。
- [ ] 原 Map 区改名为“运行概要”，默认折叠，仍显示实时 call/node 状态、审批、报告、输出和未派发定义。
- [ ] 树与运行概要中对同一 call/node 的 status 显示一致，不出现互相矛盾的状态。
- [ ] 没有 Map 调用的 Chat 显示根 conversation 和空树状态，页面不空白。
- [ ] 启动后修改或删除 Map 源文件不改变已有运行的树；浏览器 nativeScheduler 夹具覆盖这一点。
- [ ] 页面 mock 覆盖结构、嵌套顺序、空状态、概要折叠与未派发 node；nativeScheduler 浏览器覆盖结构、frozen Map、概要状态一致。
- [ ] 不新增持久字段、不读取 chief topology/delegation journal、不读取子 Chat history；本票不实现边选中和正文切换，交互由 02 完成。
