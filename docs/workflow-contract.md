# Map Run：长期需求与契约

当前 Map 用[文件变量](../GLOSSARY.md#map-变量模型)交接上下文，设计取舍见 [ADR 0038](adr/0038-map-file-variable-bindings.md)。定义格式和启动 API 见 [scheduler](../meta-data/docs/scheduler.md)，处理报告和补交材料见[运行说明](../meta-data/docs/workflow-runtime.md)，验证见[文件变量交接验收](workflow-runtime.md#文件变量交接验收)。

- 结构正确的定义可以保存。依赖环、变量来源冲突和子调用接口错误由显式检查及正式启动前的检查报告。启动检查以实际采用的定义为准。
- 同一次调用内，一个变量只绑定一次。文本输入各自生成文件，已有文件不复制。scheduler 手动发起时须填齐必需输入。对已发起的调用，管理者只补交未绑定的公开输入，缺少必需输入只阻止使用它的节点派发。
- 依赖决定先后，文件映射决定材料。原地修改不重报。一次尝试的可完成报告按本地成果名累计候选文件。管理者 `complete` 时一次性绑定，`finish` 时按公开输出交付。

## 委派交付目标契约

设计取舍见 [ADR 0039](adr/0039-shared-delegation-primitives.md)，操作见 [Console 委派](usage.md#console-中的-chief-与-map-编排)和 [chief 报告保存与通知](../meta-data/docs/usage.md#chief-报告保存与通知)。

### 共用原语

同一套规则处理所有入口。执行关系确定谁有权操作哪一次工作、向谁交付以及需要哪些成果。工具可见性不授予权限。报告、批准、完成和关闭分别记录结果，不能从一个动作的成功推断另一个动作已经发生。

| 原语 | 业务规则 |
| --- | --- |
| 成果批准 | 以本次执行为单位。人工模式要求执行 Agent 的原生确认，自动模式在请求批准时取得批准，不在发起时预先批准。已有批准不重复询问，新执行不继承。批准不是对某个文件版本的签署。 |
| 报告提交 | 校验本次报告及约定文件，先保存，再按实际委派关系通知。保存、通知、可靠接收和验收分别判断。重复提交同一报告不得重复生效。 |
| 执行完成 | 成果已获批准、符合本次交付要求且所需验收已通过，才能确认完成。进度、失败、阻塞、会话空闲和进程退出都不表示完成。 |
| 实例关闭 | 仅在完成后按 `auto_close` 执行。按执行 Agent 的身份核验全部在线受管实例，包括同一 Agent 下的其他受管 Tab。不猜测替代目标。关闭失败保留诊断，不撤销完成或删除历史。 |

### 两种固定组合

**分步交接。** 普通工作节点分别使用 `approve` 和 `report`。批准不制造报告；批准前后都能报告，报告本身不批准成果。可完成报告可以补交和更正候选文件，不覆盖报告历史。只有管理者显式 `complete`，且最新报告允许完成、所需成果齐备并通过校验，才能绑定文件并放行下游。详见[节点交接](../meta-data/docs/workflow-runtime.md#显式交接完成与结束-run)。

**单次交付。** 每次 chief 委派至多成功交付一次。交付失败可以修正并重试，不等于只能调用一次工具。成功后继续或恢复会话不重新获得交付资格。

- **Task 型委派**只注册 `approve_and_report` 作为交付工具。执行者完成工作后主动调用。先请求成果批准，获批后交齐并保存成果报告，不再单独确认发送。拒绝或取消不提交报告。工作失败或受阻时，执行者留在原会话等待用户介入，不向 chief 报告。缺交不能完成。
- **Map 型委派**沿用管理者显式 `finish`。必须先满足 Map 结束条件并交齐公开输出。此时对 chief 的交付按自动批准处理，原生运行只返回一次结果，无须再次调用 `approve_and_report`。子 Map 的 `finish` 仍不代替父节点交接；脚本节点和结束节点保留各自规则。

单次交付不要求 chief 验收。成果已获批准且成功报告已保存即可完成，不等待 chief 在线、收到通知或呈现结果。批准已保存但报告保存失败时，重试沿用原批准。提交结果不明时先核实已有交付；并发或重复请求不得新增交付、重复通知或重新关闭恢复后的实例。通知失败不自动重投。

### 本次派发的选择

只有 chief 委派 Task 型 Bot 时提供两种发起动作。用户仍须核对并授权本次委派。两种动作使用相同的角色说明、工具和交付条件，不修改 Task、Bot 或以后派发的默认值。

| 用户操作 | `auto_approved` | `auto_close` |
| --- | --- | --- |
| 确认发起 | `false`，交付时人工批准成果 | `false`，保留执行 Agent |
| 派发并自动完成 | `true`，交付时自动批准成果 | `true`，完成后关闭受管实例 |

Map 不显示新按钮。顶层 Map 的自动批准只针对它向 chief 的最终交付，不覆盖任何内部节点或嵌套 Map 的批准、关闭设置。管理者的 Console 对话不是待关闭的执行 Tab。

## 旧版 Run 需求索引（历史）

> 以下 P1 至 P70、操作步骤、接口和验收方法保留原版语境。旧 manager 工具、工作流页面、输入就绪确认、可替换的文件登记及三文件账本不适用于 pi-durable。旧记录不能作为当前定义或发起参数。

本页承接 Map Run 的需求、职责、可观察承诺与重要取舍；它与下列长期参考共同构成维护入口，不需要设计草稿、实施票据或历史会话才能解释规则。编号 P1–P70 是稳定的需求追溯标识，**不是完成状态**。契约内容已批准不表示产品、真实 Agent 或人工验收已通过。

- 用户：从[日常使用](../meta-data/docs/usage.md)进入 [scheduler 定义与发起](../meta-data/docs/scheduler.md)，在 [workflow 观察与故障速查](../meta-data/docs/workflow-runtime.md#故障处理速查先看现场再向管理者表达意图)处理现场。
- 接入维护者：[运行接口、记录与配置](../meta-data/docs/workflow-runtime.md#公开接口与持久字段参考)，以及同页各动作、report、collect 协议。
- 角色扩展维护者：[角色动作矩阵](../meta-data/docs/workflow-runtime.md#角色责任与批准动作矩阵)、[公共调用方与取消边界](../meta-data/docs/workflow-runtime.md#角色调用方及公共能力的部署边界)。实际源码在独立 Pi-Babel，不能用本文或入口文件存在代替部署与注入证据。
- 验证者：[测试安全与入口](agents/testing.md)、[单节点真实闭环](workflow-runtime.md#单节点真实宿主闭环验收)、[真实双材料汇合与通知取证](workflow-fan-in-acceptance.md)、[故障指南实演与 H2](workflow-runtime.md#可重复演练与-h2-证据要求)。

## 需求与责任

静态依赖图只说明工作之间的前置关系，不能表达某次运行的执行、交接、失败或恢复。用户或有权限的 chief 可从已有 Map 发起独立 Run；管理者 Agent 决定运行操作，后端校验并保存事实，Task Agent、子 Run 或 TypeScript 脚本承担实际工作。workflow 帮用户观察现场，不是执行器。

| 参与者／对象 | 责任与边界 |
| --- | --- |
| 规划者、Map、node | Map 是服务级静态定义；node 给出 Bot 引用、input 原文、Dock ID 与同图依赖。边不传材料、不自动启动。运行期间保持定义与 Task 不变。 |
| Bot | 跨 Map 共享的业务能力索引；when、description、input_rule、output_rule 分别说明适用性、能力、输入及成果，允许空字符串；不作为执行指令、运行规则或执行实例。 |
| Task、Agent | Task 是可复用发起预设，Agent 是具有稳定身份的对话归组，可包含多个原生会话记录。Run 的管理者用 `manager` Task，Task 型节点用 `normal` Task，两者都支持 omp 和 pi。`normal` Task 也可独立发起。平台另有 `chief` Task，可委派工作，但不是 Run 管理者或普通节点执行目标。 |
| 人类 | 在待启动阶段编辑本次 Map 副本与发起参数，经校验后正式启动；开始执行后核实、修复实际环境和产物，通过管理者 Agent 表达明确意图，不编辑运行事实。 |
| 管理者 Agent | 独占状态操作，先按 Map 输入要求读取与语义核实材料，在对话中澄清并确认 Run 输入就绪，再读取记录与材料判断交接，显式派发、完成、恢复或结束；不把报告、停轮、退出当完成，不强制持续续轮。不是业务 node。 |
| 节点 Agent | 在定义 Dock 做工作，以 report 随时保存并通知进展、问题、失败或成果，必填 body 与 boolean canComplete，可选 outputs（id 与本机绝对地址 path）。成果交接时先主动 approve，再 report；批准与报告正交，报告不需要发送确认。自动模式主动批准，人工模式仅原生确认中的显式 Yes 批准。批准不制造报告、不通知 manager、不推进流程，也不冻结正文；管理者仍须显式 complete。 |
| 后端 | 检查同机来源、有效 Agent 接入资格与 Run/执行归属、依赖和状态；串行同 Run 业务动作，保存当前事实与历史，提供报告和 collect。模型判断不能替代这些约束。 |
| Herdr／Harness／toolkit | Herdr 托管原生 Agent 与输入提交，各 Task 选择的 omp 或 pi 执行；toolkit 保留原生 Session 与请求取消边界，经共享 Agent 接入上下文取得业务身份及凭据；调用依赖有效 connect-argo 接入，不向模型暴露凭据。 |
| Run、workflow | 同一 Map 可有多个独立 Run。workflow 在待启动阶段展示可编辑副本的只读预览，保存发起参数，并提供校验和正式启动；开始执行后观察冻结定义与运行事实、定位或恢复已关联 Agent，并允许人类重命名 Run。不自动派发或接管历史执行。 |

新启动 omp / pi 的文件可能尚未落盘（pi 在首次用户或助手消息出现后创建文件）；仅对官方引用、绝对标准原生路径、实际 NotFound 与已报告 cwd 的组合接受路径内身份，文件存在时仍以文件头为准。这是显式命名约定信任而非文件头验证；照常先关联再提交指示。仅凭可信历史保存的同一路径与 ID 可以定位未落盘当前 Agent，新进程恢复仍须确认原身份；身份冲突拒绝，不自动改绑、轮询或补关联旧 Run。见 [ADR 0014](adr/0014-unpersisted-omp-startup-identity.md)。

术语以[领域词汇](../GLOSSARY.md)为准；尊重 [Task 命名](adr/0012-rename-bot-preset-to-task.md)、[Bot 命名](adr/0013-rename-node-template-to-bot.md)、[Dock 与 Workspace 区分](adr/0009-rename-workspace-to-zone-for-herdr.md)和[同机写入边界](adr/0004-session-write-boundary-same-host.md)。历史 ADR 中旧词由其现行术语注记解释，不恢复旧别名。

## 状态与关键取舍

Run 预启动后处于待启动阶段，不生成节点执行事实；已开始执行的 Run 保持 running、paused、completed，node 保持 pending、running、failed、completed。ready、blocked 和 canFinish 从当前事实与本 Run 的冻结 Map 派生，不保存第二套生命周期。completed 表示结果可交接并满足依赖，不表示 Agent 退出。详细准入见[批准动作矩阵](../meta-data/docs/workflow-runtime.md#角色责任与批准动作矩阵)。

- 预启动分配身份并复制 Map，不要求发起配置完整，也不创建 Agent 或执行脚本。scheduler 的待启动记录在重启后仍可编辑和正式启动；chief、Trigger、子 Run 的自动准备不提供绕过原调用授权的页面启动入口。正式启动必须校验当前副本与发起参数；校验失败保留同一 ID、目录与编辑内容，不发生执行效果。
- 正式启动整图预检必须通过；必需文件暂缺不阻止启动管理者，已提供的无效文件仍拒绝。新 Run 从 inputsReady=false 开始，管理者须先按 map_input_rule.description 的非文件总体要求与各项 map_input_rule.files[].description 核实全部输入、对话澄清并通过 prepare_inputs 确认，之后才允许 dispatch/retry；嵌套子 Run 同样适用。Run 文件绑定可经管理者整批替换，已派发的 execution 输入仍冻结；保存定义则允许外部绑定未完善。空图可保存但不能启动。Dock 与文件引用只支持当前格式，不做运行时旧格式兼容或角色猜测。
- 正式启动冻结本次校验通过的同一份 Map 内容和发起配置，由此生成节点事实、名称与位置绑定；之后修改候选副本不改变执行规则。冻结定义与三份运行记录都落盘后才启动管理者；有 Agent 的执行先保存原生身份关联，再提交初始指示。每次 dispatch/retry 创建独立执行，不以新 Tab 证明原生身份隔离。部署应确认 omp 未启用 autoResume，不改原生存储目录。
- Task 固定职能、公共 Prompt 角色指引和本次工作输入分开。管理者和节点收到本次要求原文及适用的命名文件地址，不自动获得 Bot 指南、整图、上游聊天或材料正文。字段和词典替换规则见[派发](../meta-data/docs/workflow-runtime.md#管理者显式批量派发)。
- 依赖边不传文件。按命名接口交接，dispatch/retry 冻结规则与实际地址，不冻结正文。生产者仍负责授权、安全写入、防覆盖和完整读回；消费者按本次地址读取并核实业务内容，不追踪旧或新执行替换地址。[统一文件交接约定](../meta-data/docs/workflow-runtime.md#统一文件交接约定)定义具体规则。
- 同 Run 动作串行到完整派发批次结束，单项失败不取消其他合法项；另一 Run 和已有 Agent 工作不被该业务队列阻止。文件协调只覆盖实际访问，不跨启动、投递或 collect 等待。直接读三文件不承诺跨文件一致快照。
- 按实际成果职责选择批准模式。需要人亲眼核对的产物用原生人工确认，不把业务保存授权或旧报告发送设置机械映射成成果批准。模式、已批准事实及报告分别保存；旧确认不能批准替换执行。人工 Yes 由原生工具保证，HTTP 提交本身不是确认凭证。见[批准与报告](../meta-data/docs/workflow-runtime.md#节点报告与独立通知)。
- 若本次执行启用自动关闭，首次合法交接保存后异步尝试一次，只关闭关联 Tab。不会等待 Agent 停轮、扩大关闭目标、绕过宿主确认或重试。关闭会终止 Tab 内终端及相关进程，不删除 Agent 历史。workflow 显示持久化的 `autoCloseFailure`，独立于节点业务失败；它不撤销完成，也不妨碍下游推进。成功回执不等于进程已退出。见[完成后自动关闭](../meta-data/docs/workflow-runtime.md#节点完成后自动关闭关联-tab)。
- [报告](../meta-data/docs/workflow-runtime.md#节点报告与独立通知)先保存，再独立通知。提交成功不保证已读、顺序或打断。通知失败不撤销报告，不触发重投；collect 不清除待交接事项。
- [首次 complete](../meta-data/docs/workflow-runtime.md#显式交接完成与结束-run)要求当前执行已批准、按追加顺序的最新报告严格为 true，且全部冻结输出 ID 已登记。人工处理同样受限，后端不把登记当业务质量证明。报告保存与交接在同 Run 内串行，完成后的报告不撤销首次事实。
- 状态保存失败不发布候选事实；当前状态提交后历史追加失败明确部分生效，不回滚、不持续封锁 Run。已启动 Agent 不假报回滚；崩溃/关联失败窗口不承诺完整幂等，先核实副作用再行动。
- 每个新 Run 保存自身完整 Map 副本，另有当前事实、追加历史、追加报告三份运行记录；便于直接读取但不提供数据库事务、跨文件原子、断电安全或多进程协议。Windows 替换不先删正式文件，残缺记录拒绝追加，不自动修复。
- 后端重启后旧 Run 的执行事实只读，保留原状态、报告和 Agent 关联，拒绝动作/report/collect；人类仍可修改名称。普通 Agent Resume 不接管。未接管是服务上下文事实，不是持久 Run 状态。
- Run 可选 `name` 仅供人类识别，不参与 Map、身份、依赖或执行逻辑；旧记录缺字段无需迁移。详情标题优先名称，否则沿用冻结 Map 标题 / 保存 Map 标识；列表优先名称，否则沿用保存 Map 标识，名称、ID 与 Map 均可搜索。标题旁「重命名」展开以当前显示标题为初值的输入；保存去除首尾空白、拒绝空名称、允许重名，取消不写入，失败保留草稿。`PATCH /api/workflow/runs/{id}` 接收 `{ name: string }`，成功返回与 GET 相同的详情；保存后同步列表/详情并刷新，切换 Run 不应用迟到结果。历史/未接管 Run 同样可重命名，不恢复管理或修改执行事实。
- 同机来源、Agent 接入资格和业务归属分别校验。agent_id 不是秘密；每次登记的 token 证明当前接入，不构成本机进程沙箱。离线保留期暂停业务权限，登记清除后旧 token 失效。
- 待启动图读取当前副本，用户在外部保存后手动刷新；缺失或损坏时明确显示 Map 错误，准备信息仍可读取。正式启动后图与运行操作使用冻结定义，不随候选副本修改。旧 Run 无独立冻结定义时沿用其副本读取规则，缺失、损坏或节点身份不对应时不回退原 Map。轮询默认 5 秒、collect 默认 90 分钟；有效配置、稳定路径和较长 HTTP 预算见[记录及配置](../meta-data/docs/workflow-runtime.md#记录及配置)。

## 可观察承诺与长期规则索引

以下逐项说明独立应满足的结果及其规则位置；不是关键词检查或测试通过清单。关联章节保留输入、错误、时序与负向边界。P66 的审查不能替其他编号宣布通过。

### 定义、启动与输入

| 编号 | 应满足的结果／不可弱化的边界 | 长期参考 |
| --- | --- | --- |
| P1 | Map/node/Bot/Task/Agent 职责及唯一新格式不混淆，静态定义不存运行事实。 | [定义格式](../meta-data/docs/scheduler.md#定义职责与唯一格式) |
| P2 | 三份 Bot 文档独立读取、独立可空，不成为业务门禁。 | [定义格式](../meta-data/docs/scheduler.md#定义职责与唯一格式) |
| P3 | 内部合法、外部 Bot/Task/dock 未完善仍能保存，不补绑定。 | [保存边界](../meta-data/docs/scheduler.md#保存与校验边界) |
| P4 | 未知字段、错类型、漏字段、非法依赖或环拒绝且保留原定义。 | [保存边界](../meta-data/docs/scheduler.md#保存与校验边界) |
| P5 | Run 使用 manager Task 与 normal Task；chief 不是这两类执行目标。普通 Task 可独立发起及派发，固定扩展按执行角色选择，支持 omp/pi，不能取消或任意混装。 | [Task 类型](../meta-data/docs/usage.md#task-类型与固定角色扩展) |
| P6（已退役） | 旧 Task 手动迁移工具及其升级承诺已移除；使用当前 Task 格式，不做运行时兼容或角色猜测。保留编号，不重新分配。 | [Task 类型](../meta-data/docs/usage.md#task-类型与固定角色扩展) |
| P7 | 预启动可保留空图或待修正副本；空图或无效整图正式启动时拒绝，不创建 Agent，保留待启动 Run。 | [预检](../meta-data/docs/scheduler.md#从选中-map-校验启动配置) |
| P8 | Dock 按 ID 解析本机绑定；启动时冻结本次路径，改绑只影响新 Run，不自动跟随搬迁。 | [预检](../meta-data/docs/scheduler.md#从选中-map-校验启动配置) |
| P9 | 选定 Map 后查看共同输入要求，选择 manager 配置、本次要求与可暂缺的独立文件绑定；管理者在对话中核实、补齐并确认后才派发；用户可在正式启动前修改本次 Map，运行中不改图；Run 名称可在详情中独立修改。 | [发起入口](../meta-data/docs/scheduler.md#从选中-map-校验启动配置) |
| P10 | user_input 原文持久保留，manager 与 node 初始输入均获得本次背景，启动后只读。 | [发起与观察](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P11 | 同 Map 多 Run 身份和事实独立。 | [记录契约](../meta-data/docs/workflow-runtime.md#公开接口与持久字段参考) |
| P12 | 预启动取得 ID 后进入 workflow 详情，刷新或重进不执行工作；正式启动校验失败保留同一待启动记录。 | [发起与观察](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P13 | 三文件初始化与真实身份关联保存均成功后才提交初始指示；外部 Agent 不假报回滚。 | [记录与提交](../meta-data/docs/workflow-runtime.md#独立读取与部分提交) |
| P14 | dispatch/retry 创建独立 execution。Task 型使用本次解析的 Dock 和管理者实际 Workspace 启动独立 Agent；Map 型创建独立子 Run；脚本无 Agent。 | [派发](../meta-data/docs/workflow-runtime.md#管理者显式批量派发)、[retry](../meta-data/docs/workflow-runtime.md#独立新执行retry) |
| P15 | 首发/retry 完整保留 task launch config，普通 Resume 不重放。 | [派发](../meta-data/docs/workflow-runtime.md#管理者显式批量派发)、[Resume](../meta-data/docs/usage.md#历史-agent-resume) |
| P16 | Task 职能、工作信息、工具指引分工；不注入 Bot/整图，提供可读绝对路径。 | [派发输入](../meta-data/docs/workflow-runtime.md#管理者显式批量派发) |

### 状态、报告与等待

| 编号 | 应满足的结果／不可弱化的边界 | 长期参考 |
| --- | --- | --- |
| P17 | status 和动作快照反映已提交现场、准入和结束条件；后续动作重新检查。 | [状态查询](../meta-data/docs/workflow-runtime.md#基础管理者状态协议) |
| P18 | 输入未就绪或依赖/状态不准入 dispatch 不创建 Agent；retry 同样要求输入就绪。 | [派发](../meta-data/docs/workflow-runtime.md#管理者显式批量派发) |
| P19 | 批量逐项拒绝/失败/成功，失败不取消其他项或回滚成功项。 | [派发](../meta-data/docs/workflow-runtime.md#管理者显式批量派发) |
| P20 | 已记录派发与重复状态动作不重复效果、不覆盖首次事实；异常窗口不承诺完整幂等。 | [派发](../meta-data/docs/workflow-runtime.md#管理者显式批量派发)、[暂停/恢复](../meta-data/docs/workflow-runtime.md#暂停新执行与恢复派发资格) |
| P21 | 同 Run 完整批次串行，其他 Run 和已启动 Agent 工作可继续。 | [并发边界](../meta-data/docs/workflow-runtime.md#完整批次与并发调用) |
| P22 | 工具归属来自真实会话与当前/保留执行，不接受模型自报或跨 Run 越权。 | [归属检查](../meta-data/docs/workflow-runtime.md#角色归属与来源集成检查) |
| P23 | 同机来源、当前 Agent 接入 token 与业务关联分别检查；agent_id 不充当秘密凭据。 | [归属检查](../meta-data/docs/workflow-runtime.md#角色归属与来源集成检查) |
| P24 | report 提交 body、严格 boolean canComplete 及可选命名 outputs，系统确定报告 ID/时间/来源/执行/接收者，不改状态。 | [报告](../meta-data/docs/workflow-runtime.md#节点报告与独立通知) |
| P25 | 报告保存失败不产生待办/通知。 | [报告阶段结果](../meta-data/docs/workflow-runtime.md#节点报告与独立通知) |
| P26 | 保存成功、投递失败仍可 collect，明确分阶段结果，不回滚/暂停/补投/仅为此重报。 | [报告](../meta-data/docs/workflow-runtime.md#节点报告与独立通知) |
| P27 | 重复报告独立追加；待办按 node 当前适用执行汇总最新报告，旧报告只作历史。 | [retry 报告归属](../meta-data/docs/workflow-runtime.md#独立新执行retry) |
| P28 | 读取、通知、collect 不消除未完成待办；completed 后不重开；重启后执行事实只读，名称可改。 | [报告](../meta-data/docs/workflow-runtime.md#节点报告与独立通知)、[重启](../meta-data/docs/workflow-runtime.md#后端重启历史现场只读) |
| P29 | 当前 execution 已批准、最新报告严格 true、约定输出均已登记，管理者才可显式 complete。报告、停轮或退出不能替代；拒绝不改变事实。 | [交接](../meta-data/docs/workflow-runtime.md#显式交接完成与结束-run) |
| P30 | collect 返回原因、快照、报告标识而非正文；无 running/通知不无限等，不承诺 ready 即返回。 | [collect](../meta-data/docs/workflow-runtime.md#收取报告等待与取消) |
| P31 | 通知在无人等待时保留、可合并，检查后新通知留到下次，不当已读。 | [collect](../meta-data/docs/workflow-runtime.md#收取报告等待与取消) |
| P32 | 配置期限正常到期不改状态；默认 90 分钟，整个请求预算更长。 | [collect 配置](../meta-data/docs/workflow-runtime.md#收取报告等待与取消) |
| P33 | 工具中断/Agent 结束取消请求并清等待；网络失败报错，不假快照、不自动重试。 | [公共取消](../meta-data/docs/workflow-runtime.md#角色调用方及公共能力的部署边界) |
| P34 | 工作中/空闲/collect 的 Herdr 通知仅承诺实际输入提交阶段，不承诺阅读/顺序/打断。 | [三类现场](workflow-fan-in-acceptance.md#三个真实通知现场p3401) |

### 结束、恢复与持久化

| 编号 | 应满足的结果／不可弱化的边界 | 长期参考 |
| --- | --- | --- |
| P35 | 全部普通工作节点 completed、结束节点如有已成功派发，才可显式 finish；running/paused 均可。活动 Agent 不阻止，终态拒绝变更。 | [结束](../meta-data/docs/workflow-runtime.md#显式交接完成与结束-run) |
| P36 | pause 在完整批次之后生效，禁新 dispatch/retry，已有工作/report/交接保留。 | [暂停](../meta-data/docs/workflow-runtime.md#暂停新执行与恢复派发资格) |
| P37 | resume 只恢复派发资格，须另行显式 dispatch。 | [恢复资格](../meta-data/docs/workflow-runtime.md#暂停新执行与恢复派发资格) |
| P38 | failed 保留派发/执行阶段与原因，不自动暂停/重试/终止 Agent。 | [失败](../meta-data/docs/workflow-runtime.md#失败核实原执行恢复与人工交接) |
| P39 | 派发失败核实：确认创建→原执行 running，未创建→pending，不确定→failed；不新建 Agent。 | [核实](../meta-data/docs/workflow-runtime.md#只核实派发失败reconcile_dispatch) |
| P40 | 人工确认后 recover 只恢复原执行跟踪、身份不变/失败历史保留，paused 允许。 | [recover](../meta-data/docs/workflow-runtime.md#恢复原执行跟踪recover) |
| P41 | retry 是独立新执行，保留旧 Agent/事实/副作用；paused 拒绝，不确定派发先核实。 | [retry](../meta-data/docs/workflow-runtime.md#独立新执行retry) |
| P42 | 人工 complete 执行失败仍受全部交接门禁约束。已有 Agent 如实批准并报告地址与限制，不伪造报告或绕过。 | [人工交接](../meta-data/docs/workflow-runtime.md#人工已处理且确实可交接) |
| P43 | 当前状态写失败不发布内存候选或成功历史。 | [部分提交](../meta-data/docs/workflow-runtime.md#独立读取与部分提交) |
| P44 | 状态已提交、历史失败明确部分生效，不回滚、不因该次错误持续封锁。 | [部分提交](../meta-data/docs/workflow-runtime.md#独立读取与部分提交) |
| P45 | Agent 已启动后的身份/关联/输入失败暴露真实效果，不假称回滚或完整幂等。 | [启动失败](../meta-data/docs/workflow-runtime.md#启动失败) |
| P46 | 当前事实、追加历史、报告独立可读；不靠历史重放、不增加通知业务文件。 | [三份记录](../meta-data/docs/workflow-runtime.md#独立读取与部分提交) |
| P47 | 必要文件缺失/损坏/JSONL 残尾明确报错，保留字节、不重建/截断/继续追加。 | [损坏记录](../meta-data/docs/workflow-runtime.md#损坏记录与-windows-文件协调) |
| P48 | Windows 单文件更新不先删正式文件；文件锁不跨外部启动/投递/等待，不承诺跨文件事务。 | [文件协调](../meta-data/docs/workflow-runtime.md#损坏记录与-windows-文件协调) |
| P49 | 真实后端重启保留旧 Run 原执行事实，执行只读并拒绝动作/report/collect，名称仍可修改，Resume 不接管。 | [重启](../meta-data/docs/workflow-runtime.md#后端重启历史现场只读) |

### 观察、部署与交付

| 编号 | 应满足的结果／不可弱化的边界 | 长期参考 |
| --- | --- | --- |
| P50 | workflow 默认跨 Map 倒序、按日期列全部 Run；时间在前，无表头/归属列，完成数仅 n/m；提供显式组合筛选，进详情隐藏列表，切换其他 Tab 再返回保持已选 Run 与详情 hash 一致；「返回全部 Run」清空选择、使用 `#workflow` 并恢复列表筛选/滚动。详情区分待启动与历史未接管；待启动允许保存发起参数、校验和正式启动，已开始执行的 Run 只允许重命名元数据，不增加运行控制。 | [观察](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P51 | 只读图用文字与视觉标记，不以颜色/Agent 状态独自替代 node 状态；manager 不是 node。 | [观察](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P52 | 详情区分冻结定义/执行/适用报告/旧历史及各 Agent，无关联不补建。 | [观察](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P53 | Resume 指定 Agent，如实成功/失败/未知，不改节点、不接管旧 Run。 | [观察](../meta-data/docs/workflow-runtime.md#发起与观察)、[普通恢复](../meta-data/docs/usage.md#历史-agent-resume) |
| P54 | manager 启动错误仅当前后端内存，刷新保留、重启后只查诊断；node 失败持久化。 | [重启与错误](../meta-data/docs/workflow-runtime.md#后端重启历史现场只读) |
| P55 | 可见 workflow 才按有效配置轮询，默认 5 秒、同页不重叠，返回立即读取。 | [轮询](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P56 | 查询失败保留上次成功内容，显示更新失败/最后成功时间，恢复后更新，不改状态。 | [查询反馈](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P57 | 图区分待启动副本与冻结 Map；待启动副本损坏不隐藏准备信息，已开始执行后不消费候选修改；旧 Run 副本丢失或损坏不伪造历史图。 | [历史降级](../meta-data/docs/workflow-runtime.md#发起与观察) |
| P58 | manager 角色随 manager Task 启用，node 角色随节点派发及关联 Resume 启用，不同 node cwd 下读取稳定配置。 | [部署检查](../meta-data/docs/workflow-runtime.md#角色归属与来源集成检查) |
| P59 | 实际 Agent 通过公共 Prompt 获得角色指引，工具参数不暴露自报身份/归属。 | [角色矩阵](../meta-data/docs/workflow-runtime.md#角色责任与批准动作矩阵) |
| P60 | 扩展经公共能力工作、支持取消；业务调用依赖有效 connect-argo 接入及后端角色授权，不依赖私有原生实现。 | [公共能力](../meta-data/docs/workflow-runtime.md#角色调用方及公共能力的部署边界) |
| P61 | 报告投递诊断含 Run/报告/目标/结果/原因，不重复正文；诊断失败不撤销/重投。 | [诊断](../meta-data/docs/workflow-runtime.md#节点报告与独立通知) |
| P62 | 真实 A/B→C 中 C 确实读取两份指定材料，三产物符合启动前独立预期，不能用手改事实替代。 | [真实汇合](workflow-fan-in-acceptance.md) |
| P63 | 前置交接后可继续收尾，manager 显式推进 complete/dispatch/finish；干预如实记录。 | [活动顺序](workflow-fan-in-acceptance.md#显式交接产物与活动顺序p6201p6301) |
| P64 | Agent 沿真实页面/工具演练故障查看→Resume→核实修复→表达意图→结果，不让用户填参数/文件。 | [故障演练](workflow-runtime.md#可重复演练与-h2-证据要求) |
| P65 | 角色实际注入与指南明确状态/实际执行/交接之别，覆盖 recover/retry/人工完成/仅通知失败。 | [角色矩阵与演练](../meta-data/docs/workflow-runtime.md#角色责任与批准动作矩阵) |
| P66 | 长期需求、契约和指南在移除临时材料后独立可用，逐项审查规则、链接与必要依赖。 | [本页审查方法](#文档审查方法) |
| P67 | 有效配置约束记录路径、轮询、collect 和预算，不依赖 node cwd/偶然默认。 | [配置](../meta-data/docs/workflow-runtime.md#记录及配置)、[公共能力](../meta-data/docs/workflow-runtime.md#角色调用方及公共能力的部署边界) |
| P68 | 正常/错误/重启均不隐式加入已排除自动动作；证据写明有界窗口，不冒称无限期证明。 | [边界](#明确排除的能力)、[验证边界](#验证边界与验收责任) |
| P69 / H1 | 用户最终判断真实汇合推进、三类通知与全部干预是否符合预期；不是替 Agent 补执行。 | [H1 证据要求](workflow-fan-in-acceptance.md#h1-交接与证据完整性) |
| P70 / H2 | 用户最终判断故障指南和实际工具指引是否清楚可行；实现/真实演练须先完成。 | [H2 演练要求](workflow-runtime.md#可重复演练与-h2-证据要求) |

## 明确排除的能力

以下不是尚待补齐的隐含产品承诺，也不能由正常操作、失败或重启偷偷引入：

- 自动生成 Map/LLM Plan、规划编排、运行中改图、专门循环系统、定时调度、声明式自动重试、后台选路。合法既有动作组合不被额外禁止，但不据此新增返工机制。
- omp/pi 之外的 Agent 宿主、通用宿主或策略插件平台、内置 Git 或自动集成业务阶段。TypeScript 脚本由 Bun 执行，不使用 Agent，也不是任意执行器插件接口。
- Bot 文档自动注入、通用表达式或递归插值、动态传参、Delivery/产物复制/校验/快照或额外质量门禁；命名文件输入接口只绑定地址，框架不解释或发布业务文件；管理者按共同输入要求读取材料、澄清与语义核实属于输入准备职责，不是框架业务校验器。
- 独立放行、stop/graceful shutdown、pausing/stopping/stopped 生命周期、除本次执行明确选择自动关闭外的强制结束或等待所有 Agent 退出；pause 只阻止新执行。
- manager→node/同伴消息、广播、普通双向协作、extension 接收长连接、原生 IRC、强制续轮、联系人/归属查询工具。
- 通用人工审批/通知/接管产品、恢复按钮、任意 setStatus/JSON patch、完整运维平台、checkpoint、已完成节点返工/下游失效传播。
- 强认证/独立凭据、会话切换自动重绑定、原生 session-dir 迁移、完整崩溃窗口幂等。
- 共享 Bot、Task、Suite、子 Map 及环境的完整快照、版本锁、编辑锁、多格式运行时兼容、目录搬迁自动跟随、历史定义还原。本次 Map 在正式启动时冻结，Dock 绑定也在该阶段确定；共享引用与每次提示词组装读取最新词典不因此冻结。
- 跨文件事务、自动回滚/修复/补投/接管、断电恢复、多进程平台、数据库引擎、全仓库文件层迁移或 transcript 汇总。
- 重启后自动或手动接管旧 Run，或用普通 Resume 隐式恢复管理权。
- 启动进度页、manager 启动错误业务持久化和完整日志浏览或归档。管理者 collect 的脚本日志尾部仅用于在途观察。运行名称、列表搜索、组合筛选和日期分组是浏览能力，不触发执行。

## 验证边界与验收责任

四个观察 seam 是证据位置，不要求四套新抽象层：

| Seam | 可以证明什么 | 不能单独证明什么 |
| --- | --- | --- |
| S1 交付用户界面 | Task/发起/workflow/实际 Resume 的可达性、图和详情、轮询与错误反馈。 | 单独页面成功不证明落盘、真实工具/原生身份或模型读取材料。 |
| S2 对外 HTTP | 请求/响应、准入、身份、状态与部分效果、串行/等待/取消的对外行为。 | 不证明真实角色装配、Prompt 注入或使用效果；不新增私有 helper seam。 |
| S3 omp 工具与宿主 | 实际 Prompt/Session/HTTP、Herdr 启动/输入/Resume、原生身份、工具参数和实际产物。 | 受控 adapter 只能证明如何处理其响应，不能替代真实宿主/模型质量。 |
| S4 持久记录与迁移 | 三记录、迁移输入/输出、重启保存事实、真实 Windows 替换/损坏效果。 | 不证明 UI/Prompt 可用；不把内部锁/临时命名固定成公共契约。 |

六类表面（入口、数据/状态、外部依赖、错误/故障、输出/可观察性、资源/并发）都需要相关证据，无新增人工例外。仅 P66 是已批准的**非运行 seam 文档审查**，不是第五运行 seam。P1–P65、P67–P68 的指定 Agent 检查不得转交用户；只有 P69/H1、P70/H2 保留最终使用判断。

确定性检查复用隔离 HTTP、文件、进程与浏览器入口；预期来自批准规则和独立字面样例，不由被测实现重算。真实检查使用独占数据/cwd/dock、数值回环动态端口和隔离 Herdr，保存原生身份、完整工具结果、实际注入、产物、三文件、页面及全部干预。LAN/mDNS、符号链接、关机仍遵循测试指引的显式门，不因本功能默认授权。有限窗口没有调用不等于无限期不存在自动动作。

部署入口存在、确定性 HTTP 成功或文档可用，不证明真实角色已加载、Prompt 已注入、已消费材料或已通过通知与恢复演练。记录未验证项；只有真实演练完成后，才把 H1/H2 的最终使用判断交给用户。

## 文档审查方法

P66.01 的观察对象是以上长期文档，不运行无关产品测试。独立审查基准为已批准的 P1–P70、继承的状态/输入/持久化规则和排除项；对照每行的**条件、结果、失败/副作用与限制**阅读对应段落，而不是搜到名称就判定完整。

可重复入口（仓库根目录）：

```text
node scripts/check-workflow-docs.mjs
```

机械检查从 README、本页、运行/故障/汇合/scheduler/使用/样例/词汇八个入口追踪 Markdown 本地链接，核对文件与标题锚点，拒绝仓库外以及临时目录链接；代码块不作导航链接。它不访问外部网站，不证明外仓部署路径存在、不理解散文语义，不把关键词出现或链接通过冒充内容通过。可传隔离副本根目录检查移除临时目录后的材料；不要删除真实设计或用户数据。

内容复审步骤：

1. 沿上述读者入口阅读职责、定义格式、启动输入和所有动作，按 P1–P23 核对保存/启动区别、完整 trigger、身份、批次与重复/异常窗口。
2. 按 P24–P42 分别核对报告保存/通知/待办/交接、collect 原因与取消、paused/终态和各恢复路径，尤其检查原执行与新执行、Agent Resume 与状态动作是否混淆。
3. 按 P43–P61、P67–P68 核对提交阶段、三文件、损坏/Windows/重启、图降级/刷新、配置和外部角色依赖，不能由最终状态推断不存在副作用。
4. 按 P62–P65、P69–P70 阅读真实汇合/故障演练的固定预期、真实观察、干预、失败及证据要求；明确 Agent 检查缺失与用户最终判断两层，不能新增人工豁免。
5. 按本页排除项与关键取舍核对边界，再运行链接检查；逻辑移除临时材料后重新沿入口解释规则。历史 ADR 的可选历史出处不承载现行规则，外仓部署绝对路径是环境依赖而非临时设计依赖。

Markdown 链接通过不证明产品行为或真实宿主验收。另查配置与提示词的裸路径、标题和命名文件绑定；机器不解析这些消费者的语义。
