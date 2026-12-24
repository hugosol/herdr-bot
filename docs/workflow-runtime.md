# Map Run 开发与验收

## 文件变量交接验收

按[测试指引](agents/testing.md)隔离定义、运行目录和 Dock。使用配套的 Pi-Babel 原生模块、pi-durable 管理者及节点报告扩展。不要在用户目录试跑。对照 [scheduler 示例](../meta-data/docs/scheduler.md#定义职责与唯一格式)和[运行协议](../meta-data/docs/workflow-runtime.md)记录以下事实：

1. 在示例副本中移除复核节点的前置依赖。确认仍能保存、重开并修正。对比 **检查** 和 `POST /api/scheduler/maps/{name}/check` 的错误码、形参和调用链。修正后再次修改待启动定义，正式发起仍须拒绝错误。仅有警告时可继续。
2. 分别从 scheduler、Trigger 和 chief 提供同名文件和文本输入。比较预览前后的目录，预览不得写材料。对比原文、空文本、未提供和默认值的文件字节。一个调用中的两个消费者应读到同一地址，不同调用的文本文件不能相互覆盖。
3. 缺少必需输入时，使用该形参的节点不能产生尝试。不依赖它的节点仍可派发。让管理者用 `bind_input` 补交。先前派发的可选输入清单不应改变。拒绝重绑、不可读文件与同一调用内的重复文件引用。
4. 原地修订时，对照两次派发的实际地址、文件字节和最终公开输出。另存时核对原稿未变。报告两个成果时先交一个，检查 `received`、`missing`、拒绝完成和未建立任何绑定。补报并更正后无需重新审批。最新报告表示阻塞时仍不能完成。检查无效报告、旧尝试和重复投递不会改变结果。
5. 子 Map 要求文本时，确认收到父节点原文件而非写有路径的副本。核对多层透传的重复引用被拒绝，子层交齐后父层只接收选定候选，父层 `complete` 前不能使用。检验脚本缺交不成功、不重跑，动态 Dock 取本地输入，结束节点不报告成果。
6. 在 Console 核对节点报告、批准、候选、最终交付和恢复后的同次尝试。删除一份隔离测试的公开输出后，`finish` 应指出缺项或不可读，不能发布部分成功。无公开输出也须显式结束。历史记录按原义保留，不将旧定义送入新启动接口。

定向后端入口为 `cargo test --manifest-path backend/Cargo.toml --test pi_durable native_scheduler` 和 `cargo test --manifest-path backend/Cargo.toml --test chief_delegation native_durable`。脚本表示见[脚本表示验证](agents/testing.md#脚本表示验证)。这些检查不能替代真实 Agent 读取材料的证据。

## 旧版 Run 取证资料（历史）

> 下文仅解释退役的 pi/omp manager、`manager-chat`、workflow 页面、旧 HTTP 接口和账本。旧命令、输入确认和文件登记规则不适用于当前 pi-durable 调用。

## Map 型节点与子 Run

### 从 workflow 查看子 Run

workflow 的全部 Run 列表将根 Run 与子 Run 并列列出；Run 名称、Map 标题和 node 标题都不是导航身份。打开父 Run 后，当前节点的“当前执行事实”内以该 execution 保存的 `childRunId` 提供“查看子 Run”；展开“旧执行历史”后，每条旧 execution 使用自身保存的 `childRunId`，retry 后不会改指最新 child。目标仍是独立的 `#workflow/{id}` Run 详情，可手动“刷新 Run”并返回全部 Run。整页刷新默认进入 Task，再进入 workflow 并从列表选择相同 ID 即可重读原现场，不创建新 Run；这里不提供嵌套树或额外双向导航。

执行未保存 `childRunId` 时明确显示未保存关联，不从当前 Bot 的 `map_file`、名称或 Agent 猜测子 Run。目标记录缺失或不可读时，详情查询显示公开读取错误，不跳转到同名 Run、不修复记录，也不重新发起 Run／dispatch。查看、刷新和浏览器导航只读取保存事实，不恢复 Run 管理资格。

## 发起与观察

取得 Run ID 后进入 workflow 详情 `#workflow/<Run ID>`。列表跨 Map 列出 Run，按创建时间倒序并以本地日期分组。每行显示时间、名称或 Map 标识、Run ID、状态及交接数 `n/m`。搜索匹配 Run 名称、ID 或 Map 标识，可与 Map、状态和管理归属筛选叠加。尚无 Run、无匹配、记录读取失败与时间未知分别表达。管理归属在详情中与生命周期状态分开。

点 Run 只打开保存的现场，不进入 Map 编辑或触发工作。进入详情时隐藏列表，返回全部 Run 或浏览器后退恢复列表条件和滚动。切换功能页再返回时仍显示选中的 Run。**刷新 Run** 只重读列表和所选现场，不创建 Run 或 Agent，也不重试任何运行操作。

workflow 仅在该入口可见且浏览器文档可见时轮询，默认在上一轮查询结束后等待 **5 秒**；离开 workflow、打开 server 面板或隐藏浏览器文档时暂停，返回可见时立即查询。一次刷新按顺序读取列表、所选 Run、其冻结 Map 和名称目录；慢响应期间不启动下一轮，重复手动刷新合并到在途查询，不取消后重新发起重叠请求。离开前已发出的查询可以结束，但旧入口或旧 Run 的迟到结果不会覆盖新选择。

列表或 Run 查询失败时显示「更新失败」及最后一次完整成功查询时间，保留上次成功的列表、详情和图，不将 Run 改成 failed，也不显示假空列表。没有成功查询时明确显示尚无成功查询。可见时后续轮询或手动刷新成功后更新现场并清除更新错误；这是只读查询，不是重试派发、report、collect 或任何运行操作。Run 副本缺失、非法或无法对应时明确报错并隐藏图，保留可读的运行事实。

用节点列表或只读图查看详情，窄屏用节点选择框。刷新不自动切换仍存在的节点。当前报告、冻结节点定义、已保存执行、完成说明与旧执行分别显示；在「运行背景」查看本次要求、管理者配置与真实 Agent。图只画定义中的真实依赖，不替独立节点造边。

只读图和 scheduler 共用依赖层级排序：前置层在前，同层沿冻结定义顺序稳定排列；图从左到右表示依赖，箭头从前置 node 指向依赖它的 node。此顺序不是执行调度顺序，不改写 Map 文件，manager 不作为 node。图、节点列表和详情展示 Task 名称：有当前执行时以保存的 execution.taskId 为准，否则使用当前 Bot 绑定；名称来自当前 Task 目录，名称不可读时显示标识，不冒充历史名称快照。

图中同时使用状态文字、独立符号与对应文字颜色，不依赖卡片整块填充表示状态；运行节点的独立箭头只在 Run 由当前后端管理且处于 running 时播放纯 CSS 动画，未接管或暂停时静止，减少动态效果设置下停用动画。选中态另用静态外框，不按 Agent 在线或工作状态推断完成。pending 节点按当前 Run 状态与冻结 Map 的依赖显示 ready/blocked；这只是读取时的说明，不自动派发。节点详情区分「冻结节点定义」的 Bot 引用／当前 Task 绑定、dock/input、前置依赖与阻塞原因，以及「已保存执行」的 Task/dock/真实 Agent 标识、失败阶段及效果、交接完成说明/时间和当前执行适用报告正文/时间。没有执行或 Agent 关联时明确提示，不隐式补建。

图来自**本 Run 的冻结 Map**。副本缺失、不可解析或 node 标识集合无法与 Run 一一对应时，不回退到原 Map，也不画图；保存的要求、状态、执行、报告与 Agent 关联仍可独立查看。显示名称不可读时沿用保存标识；Bot 和 Task 的目录名称不属于历史快照。

首次打开 Run 链接、切换入口后返回、手动刷新只读取事实。浏览器整页刷新遵守[页面导航](usage.md#页面导航)规则回到 Task，布局取决于浏览器可用宽度；重新进入 workflow 查看记录不会重新启动 Run。本次要求不可编辑；详情中的 Run/node 状态不是 Agent 在线或轮次状态。没有启动进度页、状态操作按钮或日志浏览器。需要核实、修复、恢复跟踪或交接时，请向已关联管理者 Agent 表达意图；报告本身不完成 node，普通 Agent Resume 不接管旧 Run。管理者、当前执行与默认折叠的「旧执行历史」保留真实 Agent 关联并提供 Resume；旧报告单独显示执行 ID、来源 Agent、正文与时间，不混入当前执行适用报告。旧报告的来源 Agent 也可独立 Resume。无执行或 Agent 关联时只说明缺失，不创建执行。

## 记录及配置

沿用服务 TOML 的 `[scheduler]`：

```toml
[scheduler]
map_directory = '${core.roots.meta_data}/workflow-maps'
bot_directory = '${core.roots.meta_data}/bots'
run_directory = '${core.roots.data}/workflow-runs'
run_instructions = '${core.roots.meta_data}/docs/workflow-runtime.md'
workflow_poll_interval_seconds = 5
```

`workflow_poll_interval_seconds` 是服务启动配置，默认 5 秒，允许 1..=4294967295 的整数秒；零、负数、小数或字符串会让启动失败。修改后重启服务，页面从 `GET /api/workflow/runs` 的 `pollIntervalSeconds` 读取有效值；没有页面设置、推送或独立配置平台。间隔从上一轮完整查询结束起算，慢响应不追赶漏掉的 tick。

普通相对目录在服务启动时按服务配置文件所在目录解析一次；上例的命名根来自顶层 `local_file` 指定的本机配置，详见 [本机根目录](../meta-data/docs/usage.md#本机根目录与解析规则)。向 Agent 提供绝对路径，不按 Agent 的 dock/cwd 重新推导。默认 Run 根为 `.data/workflow-runs`，默认 `run_instructions` 为 `meta-data/docs/workflow-runtime.md`，均相对服务配置目录，不依赖编译机器目录。修改根后须重启。

### 删除原 Map

删除原 Map 不触及 Run 目录、已保存的父子引用或 `map.json`。

### 损坏记录与 Windows 文件协调

协调仅在当前进程内，统一持久化 module 一次取得整组路径的协调资格，目录范围与后代文件范围相交时互斥；读取、初始化、整体替换和追加均通过受限访问对象进行，不向业务暴露文件锁。不相交的 Run 文件集合不会互相排队。文件访问锁不跨外部 Herdr 启动、初始输入、报告投递或 collect 等待；同 Run 的业务串行边界仍覆盖整个派发批次，不能把文件可读误解为状态操作可越过批次。没有新增跨文件原子、断电安全或多进程写入保证。

## 角色归属与来源集成检查

运行工具的归属不能由 Run ID、Task 类型或工具调用者自报决定。后端先校验当前接入 token，再按保存的 agent_id 查找关联：管理者必须在当前后端内有唯一 Run 归属，且不能同时关联任何 Run 的当前或保留节点执行。出现跨 Run 的 manager/node 身份冲突时，所有管理者动作统一返回 `403 manager-ambiguous`，不按先找到的角色授权；应核实实际 Agent 关联，不能用同机来源或重复请求绕过。无关联节点/管理者身份也不能因来源在回环地址而取得权限。旧节点执行仍可提交归属于原执行的历史报告，但不能冒充当前执行或管理者，迟到时间不改变报告适用性。

## 派发验证入口与证据边界

入口与隔离要求见[测试指引](agents/testing.md)。派发验收以独立预期核对实际原生身份、cwd、Workspace 和接收输入：Task 固定配置、本次要求、业务 `input` 与命名地址应按规则传递；上游聊天、Bot 或 Map 正文与输入文件内容不得隐式注入。确认真实 node 能主动读取 Dock 外说明与记录。受控 Herdr 可以证明接线与阶段错误，不能证明原生角色加载、Prompt 注入或模型实际读到材料。

## 显式交接完成与结束 Run

### 结束 Run

manager-chat 的公共 `PromptDeclaration` / `first-enabled-run` 应将 status → 读取输入要求与材料、澄清并 prepare_inputs 确认 → 读取报告/核实交接 → complete → 显式 dispatch 下游 → 全部普通工作节点完成且结束节点（如有）成功派发后 finish 的职责与上述拒绝/部分生效语义注入真实管理者 Agent。node-agent 指引应明确 report、停轮、退出都不替代管理者交接。本仓库没有外部 toolkit 的角色工具实现；HTTP 路由与此说明不是工具已装配或 Prompt 已注入的证明，不通过手填 HTTP 身份冒充真实角色工具验收。

### 公开成果与父子交接的产品验证

`cargo test --manifest-path backend/Cargo.toml --test workflow_dispatch -- nested_completion:: nesting:: nested_retry:: end_node:: frozen_map:: delayed_failed_notification_preserves_saved_report_and_pending_handoff` 从公开 HTTP、持久事实、独立材料字节及受控宿主调用检查 finish 门禁、首次结果、冻结规则、同名交接、显式推进、通知与部分生效。`npm --prefix frontend run test:browser:build -- workflowCurrent.spec.ts --workers=1` 核对冻结图和公开成果的只读显示、刷新不重新执行。这些产品检查不代替配套工具或已安装宿主的原生验收。

## 故障处理速查：先看现场，再向管理者表达意图

### 可重复演练与 H2 证据要求

执行 Agent 先固定四项独立预期：recover 保持原身份；retry 创建新身份并保留旧事实；人工 complete 不造报告或传材料；仅通知失败不丢报告、不改状态或重报。最终 completed 不能排除这些违规。

按[测试指引](agents/testing.md)隔离真实页面、原生 Herdr 和角色工具。每种处置用独立现场，只在本轮拥有的材料或通知条件制造故障，不能修改运行记录或操作用户会话。执行阶段失败由真实 manager 显式 fail 后再按适用处置执行；仅通知失败不得 fail 节点。入口加载或隔离不具备时记录未验证。

保留页面失败及阶段、实际 Resume 结果、核实与修复、人工补充输入、管理者收到的意图、原生工具参数和结果、刷新后的状态与三份原始记录、实际文件及外部调用。通知失败须保存 `saved`、报告 ID、`notification` 和管理者读到的同一报告。负向观察注明起止，不外推为无限期无动作。

记录两种角色实际收到的 `first-enabled-run` 正文及启用时机。分别报告指南内容、后端约束与真实角色实演的证据。P64/P65 的操作和取证归执行 Agent；H2 只由用户最终判断指南是否清楚可行。

## 失败核实、原执行恢复与人工交接

### 错误、调用者与用户处理路径

manager-chat 的公共 `PromptDeclaration` / `first-enabled-run` 必须包含上述动作矩阵、人工确认责任、禁止自动行为与错误/部分生效语义，node-agent 必须明确 report 不改变状态、失败后补充材料仍使用已有 Agent。**本仓库没有外部 toolkit 角色工具源码**，当前 HTTP 接线与说明不代表实际角色工具或 Prompt 已交付。metadata 指向的 `manager-chat.ts` 入口未部署时，真实工具/Herdr/omp 演练仍受阻；不能让用户手填 agentId 或用受控原生身份宣称已验收。

## 暂停新执行与恢复派发资格

### 用户与管理者操作指引

manager-chat 的公共 `PromptDeclaration` / `first-enabled-run` 必须覆盖上述边界及重复/终态/部分生效反馈；node-agent 应明确 pause 不撤回其已有工作或报告职责。这是角色指引的交付要求，不是本仓库已交付外部工具或已验证真实 Prompt 注入的声明。当前 worktree 只交付 HTTP 能力和本文；metadata 指向的外部角色入口未部署时，真实角色工具与 Herdr/omp 链路仍未验证，不能让用户手填 agentId 代替。

## 单节点真实宿主闭环验收

多节点后续入口见 [真实 A／B → C 验收与通知取证](workflow-fan-in-acceptance.md)：固定双材料/第三份产物预期、预先写入 C 的材料地址、三个真实通知现场与报告后收尾的顺序证据。该指南不是已通过声明，单节点或角色部署前置条件缺失时不得用多节点准备结果代替。

本节是进入多节点验收前的独立入口，只验证一个无前置 node 的 manager → dispatch → 实际文件/report → complete → finish。即使本节全部通过，也不代表 P62/P63 的 A/B → C、并行、汇合或多轮推进已经通过。HTTP TestServer、记录型 Herdr 副本和手填身份请求都不能代替本节。

### 独立预期与观察 seam

开始前先保存本轮预期，不能读取实际产物后再改预期。固定 node ID 为 `ONE`，`blocked_by=[]`，输出为 node Dock 根目录的 `single-node-result.txt`。文件必须是无 BOM 的 UTF-8，行尾仅 LF，末尾有一个 LF，完整内容固定为：

```text
workflow-single-node
answer=42
```

启动前保存这个字面预期，不从模型报告或服务返回值生成。将 `$nodeDock` 设为本轮实际节点目录，用下列 PowerShell 独立读取原始字节；缺文件、BOM、CRLF 或正文不同均失败，不生成替代文件。

```powershell
$expected = [Text.Encoding]::UTF8.GetBytes("workflow-single-node`nanswer=42`n")
$artifact = Join-Path $nodeDock 'single-node-result.txt'
$actual = [IO.File]::ReadAllBytes($artifact)
if ([Convert]::ToBase64String($actual) -cne [Convert]::ToBase64String($expected)) {
    throw "实际产物字节与独立预期不符：$artifact"
}
Write-Output "产物字节符合独立预期：$artifact"
```

声明一个输出 ID `result`。`node.input` 要求写入上述文件、完整读回、通过实际 node 工具批准成果，然后在真实 `report` 中以 `result` 登记绝对地址并说明编码与限制。管理者核实输入后只派发 ONE，亲自读取登记文件，与启动前的字面预期逐字节比较。批准事实、最新 true 报告、约定输出和文件核对均满足后才 complete ONE；用非空 reason 记录地址与依据，再显式 finish。

观察 seam 是实际交付页面的发起 Run 入口、真实 manager/node 角色工具及其公共 Session 身份、node 实际文件、三份运行记录与 Herdr 原生 Agent。可区分的具体违规是“node 报告成功但未写文件或内容错误”：仅凭 report 或 completed 快照会漏过；独立读取实际文件并比较完整字节才能拒绝它。此真实场景未可执行时，不制造受控模型的 red/green 来声称覆盖。

### 隔离与执行顺序

1. 按[测试指引](agents/testing.md)建立独占服务、数据、manager Dock、node Dock 和 Herdr 实例。使用数值回环动态端口，禁用 mDNS 和真实关机，三份运行记录放在 node Dock 外。先核实原生角色可加载且 omp 未启用 autoResume；不能隔离或加载时保留错误，不用用户会话、空扩展或手写记录代替。
2. 通过真实页面建立上述 `ONE` Map，保存启动前预期与实际定义。经 scheduler 启动；真实 manager 先 `prepare_inputs` 并查 status，再派发 ONE。记录两个独立原生身份、实际 cwd 和初始输入、Prompt 与工具交互。
3. 按上述字面值实际写入、批准、报告、核对原始字节、显式完成及结束。记录每次人工继续指示及原因，不能由脚本冒充角色，不能从最终 completed 推断字节、批准或通知已通过。
4. 保存产物原字节、实际对话与工具结果、三份记录及人工干预。检查首个完成说明、结束事实和报告历史，分别记录缺失、部分生效及通知失败。只清理本轮拥有的进程与资源，原始失败和清理错误分开。

## 节点报告与独立通知

### 节点公共 Prompt 的部署要求

node-agent 的实际工具与公共 Prompt 属于独立 Pi-Babel 交付。其 `PromptDeclaration` 应使用 `first-enabled-run` 注入本节报告职责：何时交接、简短正文及限制、必填 boolean can_complete 和可选命名 outputs、报告不等于完成、保存与通知分离、仅通知失败不要重复 report；不以工具 description 代替注入。部署仍须将固定 node 角色入口接到公共 Session/HTTP/Prompt 与自动启用策略，配置稳定 endpoint 与预算，不依赖 node cwd；业务请求依赖有效 connect-argo 接入。本仓库的 HTTP 协议、静态入口配置或说明文字都不构成外部扩展已装配、原生工具实际调用或 Prompt 已注入的证据。

## 收取报告、等待与取消

### 角色调用方及公共能力的部署边界

角色入口 `manager-chat.ts` 与 `node-agent.ts` 由 Pi-Babel 提供。按部署的 Task 元数据加载对应宿主的入口，使用公共 Prompt、Session 和 HTTP 能力，并从共享 Agent 接入上下文取得当前凭据；connect-argo 关闭或资格失效时拒绝业务请求。公共 `HttpRequestOptions.signal` 传入工具生命周期的 `AbortSignal`，调用方区分 `cancelled`、后端正常 `timeout` 和请求失败。使用稳定的配置基准、有效 endpoint 与完整请求预算，不从 node cwd 推导。入口能找到或类型支持取消，不证明本次原生工具已接线；真实加载、指引注入、工具中断与 Agent 退出须分别观察。
