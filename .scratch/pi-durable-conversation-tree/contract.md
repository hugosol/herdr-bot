# Contract — pi-durable 会话树

Status: approved

Source: [spec](./spec.md)
Acceptance mode: Rapid iteration

## Promises

| # | Promise (one observable result) | Coverage | Source | Seam |
| --- | --- | --- | --- | --- |
| P1 | 会话树显示当前 Chat 的根 conversation、Map manager 分支和嵌套 Map，并把子 Map 挂在父 dispatch 下。 | auto: browser `nativeScheduler` + page mock | stories 1, 2, 28, 29 | Page interface |
| P2 | 树使用 frozen Map definition。启动后修改 Map 源文件不改变已有运行的树。 | auto: browser `nativeScheduler` | story 49 | Page interface |
| P3 | conversation 边可选中。选中 Map 边会高亮该边，下方显示该 conversation 的正文，同时保留完整根树。 | auto: browser `nativeScheduler` + page mock; human H1 | stories 3, 4, 9 | Page interface |
| P4 | composer 指向选中的 conversation。向子 manager 发送的内容由该 conversation 接收，回复出现在选中正文。 | auto: browser `nativeScheduler` 控制 provider 捕获目标 + page mock | stories 5, 6, 7, 8 | Page interface |
| P5 | 切回之前看过的 conversation 时显示它的最新正文，不显示旧缓存。 | auto: page mock + browser reconnect | story 11 | Page interface |
| P6 | 运行实例存活期间，页面刷新或 SSE 重连恢复当前 focused conversation。后端重启或 Resume 从根 conversation 开始。 | auto: browser `durableInteraction` reconnect + page mock | story 10, boundary Q1 | Page interface |
| P7 | external、script、end 的 node execution 显示为细 virtual 边，边不可选中，末端是 node 端点。 | auto: browser `nativeScheduler` external + page mock script/end; human H1 | stories 12, 13, 46, 47 | Page interface |
| P8 | 点击 node 端点会在端点下方内联展开详情，不覆盖正文。Map edge 没有端点详情。 | auto: page mock + browser `nativeScheduler`; human H1 | stories 14, 23, 39 | Page interface |
| P9 | 端点详情显示 chatId 或 pid、kind、status、approved、collected。没有值的字段不显示。 | auto: page mock + browser `nativeScheduler` external | stories 15, 16, 17, 18, 19 | Page interface |
| P10 | 端点详情随 workflow snapshot 更新。chatId 或 pid 缺失时显示 pending 状态，不显示空字段，也不当作错误。 | auto: page mock | story 19, boundary finding 6 | Page interface |
| P11 | 端点详情不显示 Task 名称、model、thinking、zone。Bot 标题标签为 Bot。打开树或端点不触发子 Chat history 读取。 | auto: page mock, assert no history request | stories 20, 21, 22 | Page interface |
| P12 | 旧 Map 区保留为默认折叠的“运行概要”，继续显示实时 call/node 状态、approvals、reports 和 outputs。未派发 node 只在概要里出现。 | auto: browser `nativeScheduler` + page mock; human H1 | stories 24, 25, 26, 27, 50 | Page interface |
| P13 | generating 或 tools 的 Map conversation 边显示动画。waiting 和 after-run 显示静态。virtual 边不显示动画。 | auto: browser computed style + page mock; human H1 | stories 31, 32 | Page interface |
| P14 | reduced motion 下显示静态状态，不播放边动画。 | auto: browser computed style; human H1 | story 33 | Page interface |
| P15 | failed 或 unknown node 仍显示端点及 status，不从树里消失。 | auto: page mock | story 34 | Page interface |
| P16 | released 或非 ready 的 Chat 禁用 focus 和输入，树不接受新的发送。 | auto: browser `durableInteraction` release + page mock | story 35 | Page interface |
| P17 | 没有 Map 调用的 Chat 仍显示根 conversation 和空树状态。 | auto: page mock | story 36 | Page interface |
| P18 | 390px 宽度下页面没有横向滚动，树仍可导航。 | auto: browser viewport check; human H1 | story 37 | Page interface |
| P19 | conversation 边和 node 端点可用键盘聚焦并操作。 | auto: page mock + browser | story 38 | Page interface |
| P20 | 选中子 conversation 后，Chat 级 abort 和 release 仍按 run 工作。 | auto: page mock + browser `durableInteraction` | story 40 | Page interface |
| P21 | 草稿、pending input 和回执按 conversation 归属。切到另一条边后，发给 A 的请求仍属于 A。 | auto: page mock | stories 41, 42 | Page interface |
| P22 | 树更新保留选中和展开状态。重复 focus 同一 conversation 是幂等的。旧 focused conversation 的迟到帧不会进入新正文。 | auto: page mock | story 43, boundary finding 3 | Page interface |
| P23 | focus 失败时保留上一个 conversation 的正文和选中状态，并显示错误。focus pending 时 composer 禁用，确认后才允许输入。 | auto: page mock + page focus error adapter | boundary Q2, Q3 | Page interface |
| P24 | 切换 focus 不 abort 之前的 conversation。未 focused 的 conversation 继续运行，phase 继续更新。 | auto: page mock + browser | story 44, boundary finding 5 | Page interface |
| P25 | chief 直接委派 Task 显示为 virtual task 边。子 Chat 不进入树，也不能从树里进入。 | auto: page mock + browser `nativeChiefTask` | stories 45, 46 | Page interface |
| P26 | end node 没有特殊视觉，但端点详情的 kind 仍显示 end。 | auto: page mock | stories 47, 48 | Page interface |
| P27 | 树和运行概要对同一 call/node 的 status 显示一致，不互相矛盾。 | auto: browser `nativeScheduler` + page mock | story 50 | Page interface |
| P28 | focus 和输入只作用于当前 Chat 的 run，不能访问其他 run 的 conversation。 | auto: page mock + internal backend check | boundary finding 8 | Page interface |

## Seam decisions

| Seam | Exposes | Hides | Alternatives considered | Reversibility |
| --- | --- | --- | --- | --- |
| Page interface over HTTP/SSE | 会话树、conversation 选择、composer 目标、node 端点详情、运行概要、phase 动画、focus pending/error、响应式布局 | `execution` 和 phase 投影、focus command、CLI watch、按 conversation 读取 history、SQLite、旧概要的数据来源 | 后端 HTTP/SSE seam only；projection-only seam。两者都不能观察树、conversation 切换和旧概要的组合，会让页面回归漏过。 | 页面 interface 是产品面。内部 adapter 可以替换。后续若需要协议级隔离，可以在页面 seam 下加后端 supporting seam，不改变 contract promises。 |

Internal supporting checks stay with the build and `/to-tickets`; they are not contract seams.

## Decision record

- 选择页面 seam，不选择后端 HTTP/SSE seam 或 projection seam。原因是页面 seam 承载用户可见组合，符合最高 seam 原则。后端和 projection 留在内部。
- focus 恢复只覆盖运行实例存活期间。拒绝持久 focus，因为它需要新的持久状态和迁移，超出 spec。后端重启或 Resume 从根开始。
- focus 失败保留旧正文并报错，拒绝乐观切换。乐观切换会让标签、正文和 pending 输入短时间不一致。
- focus pending 时禁用 composer，拒绝立即输入。立即输入在 focus 失败时可能把内容送到无法显示的 conversation。
- 一次只有一个 focused watch。切换 focus 停止旧 watch，但不 abort 旧 conversation。旧 conversation 的 phase 继续由 `pi.live` 投影更新。
- 端点详情保持 live，不是 dispatch 时快照。pending 的 chatId 或 pid 不是错误。
- 不写新的持久 `details`。使用现有 `workflow.calls`、`node.execution` 和 chief `chief_delegate` 工具 target。
- 真实浏览器覆盖 Map 和 external node。script/end 端点详情只由 mock page adapter 覆盖，作为 v1 的 coverage 限制。

## Human-led coverage

**H1 Visual and responsive acceptance.** 保留给用户的视觉判断。自动化先完成所有行为检查，然后准备：

- 1440、768、390 三个宽度的截图，包含 root Map、child Map、external node 和一个运行中的 Map 边。
- node 端点详情展开、旧运行概要展开的截图。
- 运行边和 waiting 边的短录屏或 Playwright trace。若夹具不能录屏，提供 computed animation 状态和截图。
- reduced motion 的截图或 computed style 证据。
- 自动化检查结果：前端交互、后端协议、浏览器验收、projection contract。

H1 只判断已实现的最简嵌套列表版本的视觉和响应式效果。横向 trunk、SVG 几何和完整视觉打磨仍在 spec 的 out of scope；这些不因 H1 变成本次范围。

Complete implementation and all assigned automated checks before the human-led acceptance round. Planned human-led checks do not pause otherwise executable work. At the final handoff, report the remaining checks together with their prepared evidence; they remain unverified until the user confirms them. Report genuine blockers when encountered.

## Not yet specified

- 跨后端重启或 Resume 的 durable focus。需要持久 per-Chat focus，可能还需要 page interface 参数。
- 真实浏览器对 script/end 端点的覆盖。需要给 `nativeScheduler` fixture 增加 script node 和真实脚本运行。
- 通过现有 `pi.agent` 或子 Chat history 显示 Map manager 的 model、thinking、zone。当前 out of scope。
- 子 conversation 的单独 abort。
- 横向 trunk、SVG 几何、间距和动画风格的细化。
- 是否增加一个后端 supporting seam 来单独隔离 focus 协议。当前由内部测试覆盖。

## Out of scope

继承 spec 的 out of scope，不增加新范围：

- 跨 Chat 的 chief topology 森林；把 Task 子 Chat 作为可点击 conversation。
- 从 node 端点打开子 Chat，或向 Task Chat 跨 run 输入。
- Map 边的端点详情。
- 读取子 Chat history 或 `pi.agent` 来显示 Task 名称、model、thinking、zone。
- 新增 `NodeDispatch.details`、新的持久 document 或 workflow schema。
- 新增 ownership 持久投影，或使用 ADR 0023 topology 补树。
- 子 conversation 单独 abort；同时 focus 多条 conversation；per-branch watch。
- SVG 横向 trunk、二维布局、动画风格细调和移动端视觉打磨。
- 改变旧运行概要的内容和交互。
- 改变 Map、Bot、Task 定义、真实模型行为、Chat 分组、业务角色或接入资格。

## Coverage report

- Every promise maps to at least one seam: yes. All promises observe the Page interface. No exception.
- Every seam carries at least one promise: yes. The Page interface carries P1–P28. Internal supporting seams are not contract seams.
- Six surfaces walked: entry, data/state, external dependencies, errors/failure, output/observability, resources/concurrency. All six apply. Entry is the page and existing durable chat controls. Data/state is the existing workflow snapshot plus runtime focus. External dependencies are `pi.live`, `Conversation.watch`, HTTP/SSE. Errors/failure are focus failure, stale frames, released/non-ready, pending launch. Output/observability is the page tree, endpoint details, old summary and user-visible focus errors; no new logs or metrics. Resources/concurrency is one focused watch, loaded-conversation phase reads, no per-branch watch, no abort on focus switch.
- Not yet specified: durable focus across restart, real browser script/end coverage, model/thinking/zone via existing reads, child abort, visual style refinement, optional backend supporting seam. Deferred items are listed above; none blocks approval.
- Acceptance mode: Rapid iteration. Human-led coverage: H1 visual and responsive acceptance. All other coverage is automated.
