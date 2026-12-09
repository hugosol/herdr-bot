# pi-durable 会话树

Status: ready-for-agent

## Problem Statement

pi-durable 页面目前把每个 Chat 的 Map 调用放在一个折叠列表里。用户能看到 call 和 node 的状态，但看不到从根 conversation 到 Map manager conversation 的分支关系，也不能把下方 transcript 和 composer 切换到某个子 manager conversation。运行中的 conversation 只能靠 Chat tab 的状态判断，分支上的活动不可见。

用户需要一张会话树，按 chief 和 manager 的委派与 dispatch 关系展示 conversation。点击 conversation 边可以切换下方正文和输入目标；Task、script、end 的 dispatch 显示为不承载正文的 virtual 边和 node 端点。旧 Map 区保留为运行概要。

## Solution

用会话树替换当前 Chat 的 Map 调用折叠区。树以选中 pi-durable Chat 的可见 conversation 为根。Map manager conversation 是可点击的 conversation 边。Task、script、end 的 node execution 是细的 virtual 边，末端是 node 端点。

点击 conversation 边后，下方 transcript 和 composer 切换到该 conversation。点击 node 端点后，端点下方内联展开详情。运行中的 conversation 边按 `pi.live` 的 phase 显示动画。

树只使用现有 `workflow.calls` 和新增的 `node.execution` 投影。不新增持久字段，不读取子 Chat history，不显示 Task 名称、model、thinking、zone。旧 Map 区保留为树下默认折叠的“运行概要”。

最简实现使用嵌套列表和 CSS 连接线。横向 trunk 的图形样式后续再调。

## User Stories

1. As a pi-durable 用户, I want 看到当前 Chat 的会话树, so that 我能理解根 conversation 如何分支到不同的 Map manager conversation。
2. As a pi-durable 用户, I want 根 conversation 显示在树的顶部, so that 我能随时回到最初的对话。
3. As a pi-durable 用户, I want Map manager conversation 显示为可点击的 conversation 边, so that 我能把下方正文切换到该 manager。
4. As a pi-durable 用户, I want 点击 conversation 边后高亮该边, so that 我知道下方正文属于哪条 conversation。
5. As a pi-durable 用户, I want 点击子 Map conversation 后 composer 指向该 conversation, so that 我的输入不会发给根 conversation。
6. As a pi-durable 用户, I want 向子 Map conversation 发送输入, so that 我能直接给 manager 补充指示。
7. As a pi-durable 用户, I want 子 Map conversation 的回复实时出现, so that 切换后仍能看到正在进行的对话。
8. As a pi-durable 用户, I want 切回根 conversation 时看到根正文, so that 我能继续和 root 对话。
9. As a pi-durable 用户, I want 选中子边时树仍保留完整根, so that 我不会丢失从根到当前节点的路径。
10. As a pi-durable 用户, I want 页面刷新或 SSE 重连后恢复当前选中的 conversation, so that 上下文不会跳回根。
11. As a pi-durable 用户, I want 切回之前看过的 conversation 时显示它的最新正文, so that 我不会看到过期内容。
12. As a pi-durable 用户, I want Task 和 script 的 dispatch 显示为细的 virtual 边, so that 我能把它和承载正文的 Map conversation 区分开。
13. As a pi-durable 用户, I want virtual 边本身不可点击, so that 我不会误以为它承载正文。
14. As a pi-durable 用户, I want 点击 node 端点展开详情, so that 我能查看这次 dispatch 的事实。
15. As a pi-durable 用户, I want node 端点详情显示 chatId 或 pid, so that 我能定位这次执行。
16. As a pi-durable 用户, I want node 端点详情显示 kind 为 task、script 或 end, so that 我能区分执行类型。
17. As a pi-durable 用户, I want node 端点详情显示 status, so that 我能判断派发进展。
18. As a pi-durable 用户, I want node 端点详情显示 approved 和 collected（有值时）, so that 我能看到审批和收集事实。
19. As a pi-durable 用户, I want 启动中的 node 不显示空的 chatId 或 pid, so that 详情不会看起来像缺失数据。
20. As a pi-durable 用户, I want node 端点不显示 Task 名称, so that 页面不会展示 pi-durable 静态信息里不存在的字段。
21. As a pi-durable 用户, I want Bot 标题标成 Bot, so that 我不会把它误认为 Task 名称。
22. As a pi-durable 用户, I want 打开会话树时不触发子 Chat history 查询, so that 页面保持快速且行为可预测。
23. As a pi-durable 用户, I want Map 边不显示 node 端点详情, so that conversation 和 endpoint 的交互保持分离。
24. As a pi-durable 用户, I want 旧 Map 区保留为运行概要, so that 我仍能查看实时 call 和 node 状态、outputs 和 report。
25. As a pi-durable 用户, I want 运行概要默认折叠, so that 树和正文优先显示。
26. As a pi-durable 用户, I want 树只显示已派发的 node, so that 未派发定义不会冒充实际分支。
27. As a pi-durable 用户, I want 未派发 node 留在运行概要里, so that 我仍能检查完整 Map 定义。
28. As a pi-durable 用户, I want 嵌套 Map 按父子 dispatch 关系展开, so that 我能跟随多层委派。
29. As a pi-durable 用户, I want 分支按 dispatch 顺序排列, so that 树读起来像实际执行顺序。
30. As a pi-durable 用户, I want 同一 conversation 的多次 dispatch 依次出现, so that 每次新分支都有清楚的位置。
31. As a pi-durable 用户, I want generating 或 tools 的 conversation 边显示动画, so that 我能快速发现正在工作的分支。
32. As a pi-durable 用户, I want waiting 和 after-run 的边保持静态, so that 动画不会假装模型仍在生成。
33. As a pi-durable 用户, I want 动画遵守 reduced motion, so that 页面仍可访问。
34. As a pi-durable 用户, I want 树在 failed 或 unknown node 下仍能显示, so that 失败分支不会从视图中消失。
35. As a pi-durable 用户, I want 已释放的 Chat 清空或只读显示树, so that 过期运行不会继续接受输入。
36. As a pi-durable 用户, I want 没有 Map 调用的 Chat 仍显示根 conversation 和空状态, so that 页面不会空白。
37. As a pi-durable 用户, I want 窄屏下树不需要横向滚动, so that 手机上也能导航。
38. As a pi-durable 用户, I want 用键盘聚焦 conversation 边和 node 端点, so that 不依赖鼠标也能操作。
39. As a pi-durable 用户, I want 端点详情内联展开而不覆盖正文, so that 我能同时看详情和对话。
40. As a pi-durable 用户, I want Chat 级 abort 仍按 run 工作, so that focus 到子 conversation 不改变中止语义。
41. As a pi-durable 用户, I want 草稿跟着 conversation 保存, so that 切换边时不会把文字发给错误目标。
42. As a pi-durable 用户, I want 输入 pending 和回执跟着 conversation, so that 切换后不会误归属发送结果。
43. As a pi-durable 用户, I want 树更新时保留选中和展开状态, so that 实时分支不会打断我。
44. As a pi-durable 用户, I want 树只 watch 当前 focus 的 conversation, so that 打开树不会为所有分支建立实时连接。
45. As a pi-durable 用户, I want chief 直接委派 Task 显示为 virtual task 边, so that 我能看到不进入本 run 的 Task 委派。
46. As a pi-durable 用户, I want chief Task 的子 Chat 不进入树, so that 树保持在当前 durable run 内。
47. As a pi-durable 用户, I want end node 不加特殊视觉, so that 树的视觉语言保持一致。
48. As a pi-durable 用户, I want 端点详情里的 kind 仍区分 end, so that 我能从字段上识别结束节点。
49. As a pi-durable 用户, I want 树从 frozen Map definition 读取结构, so that 后续 Map 编辑不会改写历史运行。
50. As a pi-durable 用户, I want 树和运行概要对 status 的显示一致, so that 页面不会自相矛盾。

## Implementation Decisions

### 树的模型和范围

- 会话树属于当前选中的 pi-durable Chat，根是该 Chat 的可见 conversation。树只覆盖同一 durable run。chief 直接委派出去的子 Chat 不进入树。
- conversation 边只有根 conversation 和 Map manager conversation。Map manager conversation 的 `conversationId` 来自 `workflow.calls`。
- node execution 为 `native` 时是 Map manager conversation，不是端点。node execution 为 `external`、`script` 或 `end` 时是 virtual 边加 node 端点。
- 嵌套 Map 通过子 call 的 `callId` 等于父 node 的 `attemptId` 挂到正确的分支点。这个关系已经存在，不需要新的 `parent.nodeId` 字段。
- 分支顺序按 `attemptId` 或 `callId` 中的 task id 排序。树不依赖 transcript 窗口，也不为了顺序读取历史。
- 没有 `attemptId` 的未派发 node 不进入树。未派发 node 继续由运行概要显示。
- 树的根判断：manager Chat 的根 call 是 `call.conversationId` 等于 Chat 的 `conversationId`；chief Chat 的根是 chief conversation，顶层 call 作为根的分支。
- 树只渲染 frozen Map definition 中的数据。后续 Map 编辑不改变历史树。

### 投影字段

- `workflow.calls[].nodes[]` 增加现有的 `execution` 字段：`kind`，以及 `conversationId`、`chatId` 或 `pid`。这是投影新增，不是持久字段新增。
- `status`、`approved`、`collected` 继续使用当前 `calls.nodes` 投影。没有新字段。
- chief 直接委派 Task 的 virtual 边需要 `chief_delegate` 工具结果里的结构化 target。该 target 从现有工具结果投影，不新增持久记录。Map 委派继续由 `workflow.calls` 提供结构。
- 不新增 `NodeDispatch.details`，不写新的 workflow 状态，不读取子 Chat history。
- 端点详情只显示 `chatId` 或 `pid`、`kind`、`status`、`approved`、`collected`。`approved` 和 `collected` 没有值时不显示。
- 端点 kind 映射：`external` 显示为 `task`，`script` 显示为 `script`，`end` 显示为 `end`。Map 没有端点。
- 不显示 Task 名称。`target.title` 是 Bot 标题，不是 Task 名称。需要显示时标签使用“Bot”，不使用“Task 名称”。
- 不显示 model、thinking、zone、cwd。这些字段要么不在 pi-durable 静态信息里，要么需要读取子 Chat history 或 `pi.agent`，本次不做。

### 运行状态和动画

- 每个已加载 conversation 的运行状态来自 `pi.live`，投影为 `phase`：`generating`、`tools`、`waiting`、`after-run`、`idle`、`failed`。
- `generating` 和 `tools` 时 conversation 边显示流动动画。`waiting` 和 `after-run` 显示静态状态。`virtual` 边没有 conversation，不参与动画。
- `prefers-reduced-motion` 下使用静态文字或静态标记，不播放动画。
- 只为当前树中已加载的 conversation 读取 `pi.live`。不预取所有 conversation，不扫描历史。
- 旧运行概要继续显示实时 call 和 node 状态。树不重复这些实时状态。

### focus、正文和输入

- 新增 focus 协议。前端点击 conversation 边时把目标 `conversationId` 发给后端和 CLI。CLI 保留 run 的 visible watch，并维护一个独立的 focused watch。任一时刻只有一个 focused watch。
- 选中的就是 run 的可见 conversation 时，停止 focused watch，直接使用现有 visible 流。
- focused conversation 切换时，后端 View 增加 `focusedConversationId`。conversation frame 带 `conversationId`；切换时清空并替换当前 `messages`、`tools`、`streamingText`，避免把两条 conversation 的消息拼在一起。
- `working` 继续表示 run 的可见 conversation 状态，用于 Chat tab 反馈。选中 conversation 的 phase 从左边的树投影读取，用于 header 和边动画。
- 输入接口接受可选 `conversationId`。CLI 已经支持目标 conversation，后端把该值传给 input command。Composer 复用现有逻辑，只改变目标 conversation。
- 草稿、pending input 和回执的 key 包含 conversation id。切换 conversation 后，未完成的发送仍归属原目标。
- 子 conversation 的 transcript 按 conversation id 懒读。选中时读取，重连时读取当前 focused conversation。不预取整棵树。
- Chat 级 abort 和 release 仍按 run 工作。子 conversation 的单独 abort 不在本次范围。
- Chat 状态不是 ready 或已 released 时，禁用 focus 和输入，沿用现有不可用提示。

### 布局和最简实现

- 第一版使用嵌套列表和 CSS 连接线，不做 SVG 横向 trunk 布局。
- conversation 行可点击。virtual 边用细虚线或更浅的线。node 端点是按钮。
- node 端点详情在端点下方内联展开，不做侧栏。
- 树放在 conversation header 和 transcript 之间，默认展开，设置简单的最大高度和内部滚动。具体高度后续调整。
- 旧“运行概要”放在树下，默认折叠。
- 选中边高亮并滚入可见区域。树更新时保留选中和展开状态。
- 窄屏使用同一嵌套列表。第一版不增加横向滚动。
- 样式调整和二维 trunk 图形后续单独做。

### 后端和 CLI 合约

- native projection 增加 `execution` 和 per-conversation `phase`。`execution` 来自现有 workflow snapshot；`phase` 来自 `pi.live`。
- backend View 增加 `focusedConversationId`。focus command 带 `conversationId`。conversation frame 带 `conversationId` 和重置语义。
- input HTTP 接口接受可选 `conversationId`，并继续按 Chat 的 run readiness 校验。
- history 读取支持按 conversation id 读取。只读当前 focused conversation，不改变现有可见 conversation 的历史行为。
- CLI 的 focus 切换不改变当前 run 的 visible conversation，不改变 abort 目标，不创建新 Chat，不创建新进程。
- 旧 Map 概要保持现有数据来源和交互。树的 focus 不影响运行概要。

### 术语和 ADR

- 使用 `conversation` 表示 pi-durable 的持久对话单元，不使用“对话”指代它。使用“会话树”表示本视图。
- `Bot` 标题和 `Task` 名称分开。pi-durable 静态信息没有 Task 名称。
- 不消费 ADR 0023 的 chief topology。树是当前 run 的视图，不是跨 Chat 的 chief 森林。topology 的外部 Business Chat 缺口不影响本树。
- 遵守 ADR 0022 的 Chat、conversation 和接入身份边界。focus 和输入只改变当前 run 的 conversation 目标，不改变 Chat 分组、业务角色或接入资格。

## Testing Decisions

好的测试只断言用户可观察的行为和公开协议事实。不要断言组件内部函数、CSS 类名或投影实现细节。测试数据使用公开的 `workflow.calls` 和 `node.execution` 形状。

测试复用现有三层入口，不新建测试框架：

- 前端交互层：扩展现有 `durableInteraction` App 级测试。用 mock fetch 和 fake SSE 提供 `workflow.calls`、`node.execution`、`phase`，断言树、conversation 切换、composer 的 `conversationId`、端点详情、旧运行概要和空状态。先用现有 `openApp`、`chatSource`、`emitSnapshot` 夹具。
- 后端集成层：扩展 `pi_durable` 的 `native_scheduler` scripted CLI 测试。断言 focus command 带目标 conversation、conversation frame 的 `conversationId` 和重置、input 的可选 `conversationId`、按 conversation 读取 history、View 的 `focusedConversationId`，以及 released 或非 ready 状态拒绝。现有脚本 CLI 驱动是这条 seam 的先例。
- 浏览器验收层：扩展 `durableInteraction` 浏览器测试，使用真实后端、真实 HTTP 和 SSE，加一个 native Map fixture。断言点击 Map 边切换正文、输入进入目标 conversation、node 端点详情、旧运行概要和窄屏无横向滚动。现有浏览器 durable 测试已经覆盖真实 Chat、历史、重连和控制 provider。
- 纯投影层：扩展 `native-projection` 测试，断言 `execution` 和 `phase` 出现在 frame 中；扩展 `tool-transcript` 测试，断言 chief Task 的 target 区分 task 和 map。这是现有纯函数 seam，用于防止 scripted CLI 掩盖投影漂移。

边界用例：

- 根 Chat 没有 Map 调用。
- 只有一个 Map manager，没有子 node。
- 嵌套 Map 通过 child `callId` 等于 parent `attemptId` 挂接。
- 同一 conversation 多次 dispatch 的顺序。
- external Task、script、end 三种端点。
- `execution.chatId` 或 `pid` 尚未出现时的 pending 状态。
- approved 和 collected 为 null 时不显示。
- failed 和 unknown node 仍显示端点。
- focus 到同一 conversation 是幂等的。
- focus 切换后正文重置，不拼接。
- 输入 pending 时切换 conversation，回执仍归属原目标。
- 切换到子 conversation 再切回根，根正文是最新内容。
- released 或非 ready 时禁用 focus 和输入。
- reduced motion 下没有动画。

先例：`durableInteraction` 的 App 级 mock SSE 测试、`native_scheduler` 的 scripted CLI 测试、`durableInteraction` 的真实浏览器测试、`native-projection` 的纯投影测试。没有新的测试夹具类别。

验证命令：

- `npm --prefix frontend test -- tests/chats/durableInteraction.test.tsx`
- `cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler`
- `node --test pi-durable/native-projection.test.mjs pi-durable/tool-transcript.test.mjs`
- `npm --prefix frontend run test:browser:build`

这些 seam 都来自现有测试层级。如果只需要一个最高 seam，可以把前端交互和后端协议断言合并进浏览器验收；但仓库的测试指引保留后端集成、前端交互和真实浏览器三层，所以本 spec 保留三层用于快速反馈和真实页面验收。

## Out of Scope

- 跨 Chat 的 chief topology 森林，以及把 Task 子 Chat 作为可点击 conversation 放进树。
- 从 node 端点打开子 Chat，或向 Task Chat 跨 run 输入。
- Map 边的端点详情。Map 边只负责切换 conversation。
- 点击端点时读取子 Chat history 或 `pi.agent`。
- 显示 Task 名称、model、thinking、zone、cwd。
- 新增 `NodeDispatch.details`、新的持久 document 或 workflow schema 变更。
- 新增 ownership 持久投影或使用 ADR 0023 topology 补树。
- 子 conversation 的单独 abort。
- 同时 focus 多条 conversation，或为每条 conversation 建 SSE。
- SVG 横向 trunk、二维分支布局、动画风格细调、移动端视觉打磨。
- 改变旧运行概要的内容和交互。
- 改变 Map、Bot、Task 定义，或改变真实模型行为。
- 预取整棵树、扫描历史或为未展开分支建立实时 watch。
- 修改 Chat 分组、业务角色、接入资格或 resume 规则。

## Further Notes

- 会话树是 run 的投影。删除或重建树不改变 durable 事实。
- 树使用 frozen Map definition。历史运行不随 Map 源文件更新。
- 旧运行概要是实时 call/node 状态的权威视图。树负责结构和导航。
- node 端点的 `chatId` 或 `pid` 缺失只表示 launch 尚未返回回执，不表示派发失败。
- 树的 branch 顺序来自 task id。它不声称等于 transcript 中每条消息的精确位置。
- 不显示未派发 node 是刻意的。它们没有 conversation 或 endpoint，运行概要已经覆盖。
- 最简实现先跑通结构和交互。树干图形、间距和动画细节后续调整。
- `conversation` 和“会话树”已经写入 `GLOSSARY.md`。
- `target.title` 是 Bot 标题。不要把 Bot 标题显示为 Task 名称。
- focus watch 是本次唯一的运行协议变化。它不创建新 Chat、不创建新进程、不改变 abort 目标。
- 旧 Map 概要继续使用现有数据来源，不因树增加额外轮询。
