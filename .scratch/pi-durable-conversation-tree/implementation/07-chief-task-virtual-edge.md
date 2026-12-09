# 07: chief 直接 Task 委派的 virtual 边

**What to build:** chief 直接委派 Task 时，从现有 `chief_delegate` 工具结果中的结构化 target 投影出一条 virtual task 边，挂在根 conversation 下，末端是 node 端点。该边不可选中，不承载正文；被委派的子 Chat 不进入树，也不能从树里进入。Map 委派继续由 `workflow.calls` 提供结构，不重复渲染。不新增持久记录，不读取子 Chat history，不跨 run 输入。

**Delivers:** P25

**Blocked by:** 05

**Repositories:** herdr-bot

**Status:** ready-for-agent

- [ ] chief 直接委派 Task 显示为 virtual task 边，和 Map conversation 边、external/script/end 的 virtual 边使用同一套树的视觉语言。
- [ ] 被委派的子 Chat 不出现在树里，也没有从树进入该 Chat 的入口。
- [ ] 该 virtual 边不可选中，不切换正文，不接收输入。
- [ ] Map 委派仍由 `workflow.calls` 渲染，不因 chief Task 投影重复出现。
- [ ] `chief_delegate` 的 target 只从现有工具结果投影，不新增持久记录，不读取 delegation journal 或 chief topology。
- [ ] 页面 mock 覆盖 task 与 map 两种 target 的区分；nativeChiefTask 浏览器测试覆盖真实 chief 委派，并断言没有读取子 Chat history 或向子 Chat 输入。
