# Contract — pi-durable 裸连对话曳光弹

Source: [spec](spec.md)
Acceptance mode: Rapid iteration
Approval: approved

用户已依次批准 S1–S3 seam、B1–B3 约束方向及必要推论、Rapid iteration 和下述两项人工验收。批准表示设计决定成立，不表示实现或验收已完成。

## Promises

来源缩写：US 为 [User Stories](spec.md#user-stories) 的编号；ID 为 [Implementation Decisions](spec.md#implementation-decisions)；FN 为 [Further Notes](spec.md#further-notes)。B1–B3 指下文已批准的约束选择。`inferred-required` 表示兑现既有承诺必需的推论；`inferred-approved` 表示本轮明确批准的行为选择。

Coverage 中的 AUTO 由 agent 完成实现、TDD 和自动检查。H1、H2 是仅有的人工验收场景；同一场景可为多条承诺提供证据，不要求重复请求真实模型。

- H1：用户使用指定本机 Pi auth 和所选真实模型完成多轮对话。agent 准备操作步骤、非敏感配置摘要、独立预期结果和脱敏记录位置；覆盖实际认证及模型兼容性，不把配置回显当作 provider 实际接受的证明。
- H2：用户释放 H1 的 Chat 后 Resume，并继续同一真实对话。agent 准备原 Chat 身份、恢复前后记录以及初始输入未重复提交的核对步骤。

涉及真实模型请求的部分只归 H1/H2；相同机制的受控 provider 检查仍由 AUTO 完成。认证刷新并发和失败使用独占测试凭据自动验证，不以用户常用凭据制造故障。人工证据未获用户确认前保持未验证。

**Complete implementation and all assigned automated checks before the human-led acceptance round. Planned human-led checks do not pause otherwise executable work. At the final handoff, report the remaining checks together with their prepared evidence; they remain unverified until the user confirms them. Report genuine blockers when encountered.**

| # | Promise (one observable result) | Coverage | Source | Seam |
| --- | --- | --- | --- | --- |
| P1 | pi-durable 顶层入口位于 chat 前面。 | AUTO：实际页面导航顺序。 | US1 | S1 |
| P2 | Task 可以保存并重新读取 pi-durable agent 选择。 | AUTO：页面保存和公开读回。 | US2 | S1 |
| P3 | pi-durable-test 预设可用于发起 Chat。 | AUTO：预设发现、真实宿主启动及受控对话；H1：实际模型发起。 | US3 | S1, S3 |
| P4 | 发起的 Chat 在用户选定 zone 的实际目录执行工具。 | AUTO：独占目录中的工具观察与独立文件证据，不只检查启动参数。 | US4 | S1, S2 |
| P5 | Chat 显示名称符合选定的命名规则。 | AUTO：预先写定的命名例子与页面结果比较。 | US5 | S1 |
| P6 | 初始输入包含本次选定的初始指示。 | AUTO：独立预期文本与 provider 收到的输入比较。 | US5, ID | S1, S3 |
| P7 | 本次选择的模型与思考级别到达模型执行 interface。 | AUTO：受控请求捕获；H1：准备所选模型及非敏感配置证据，用户验证真实 provider 接受并完成对话。 | US6 | S1, S3 |
| P8 | 不支持的 Suite、扩展选择和 Skill 配置不会被接受后静默忽略。 | AUTO：页面禁用与绕过页面的直接请求拒绝。 | US7, ID | S1 |
| P9 | durable Chat 无需 herdr-app 或 connect-bot 即可发起并交互。 | AUTO：依赖缺席时运行实际 Node 与 durable；H1：真实模型交互。 | US8–9 | S1, S2, S3 |
| P10 | 每次独立发起新增并选中对应 Chat tab。 | AUTO：多个独立发起及身份观察。 | US10–11 | S1 |
| P11 | 切换 tab 不停止后台 Chat 工作。 | AUTO：选中另一 tab 后原 Chat 仍持续产生进度。 | US12 | S1, S3 |
| P12 | 未发送草稿在不同 Chat tabs 之间隔离。 | AUTO：使用不同的固定文本，切换后分别发送并核对接收方。 | US13 | S1 |
| P13 | 后台 Chat 的完成或失败提示显示在对应 tab。 | AUTO：并行 Chat 的受控成功、失败结果。 | US14 | S1, S3 |
| P14 | 页面呈现用户消息和助手流式文本并支持多轮交互。 | AUTO：受控分段响应与后续输入；H1：用户完成真实多轮对话并保留脱敏记录。 | US15 | S1, S3 |
| P15 | 刷新或重连后恢复已保存的对话，不重复创建进程或提交输入。 | AUTO：页面刷新、事件流断开和重连，结合进程身份、持久记录与请求捕获。 | US16, ID | S1, S2, S3 |
| P16 | 中止采用原生 abort 语义，取消当前工作并撤回排队输入。 | AUTO：有确定等待点的受控工作、排队输入及取消结果；完成前保持 aborting。 | US17 | S1, S3 |
| P17 | 中止完成后的原运行实例可以接受新的输入。 | AUTO：进程保持、发送新输入并取得回答。 | US18 | S1, S2, S3 |
| P18 | 操作与事件不会影响错误的 Chat 或运行实例。 | AUTO：并行 Chat、操作后切 tab、旧实例迟到事件。 | US19, ID | S1, S2 |
| P19 | 释放会话结束目标 Chat 的进程树，其他 Chat 继续运行。 | AUTO：预先取得真实 Node 与工具后代句柄，确认目标退出及其他 Chat 可继续交互。 | US20, ID | S1, S2 |
| P20 | 释放成功后移除对应 tab，并选中相邻 tab 或显示空工作区。 | AUTO：真实退出后检查页面；全部释放后仍可进入历史。 | US21–22 | S1, S2 |
| P21 | 释放未确认时保留错误反馈和占用，不允许第二个写入者。 | AUTO：未确认的释放结果、可见 tab 和并发 Resume 拒绝。 | US23, ID | S1, S2 |
| P22 | 已持久化的 Chat 历史在释放或后端重启后仍可读取。 | AUTO：实际 SQLite、释放、强杀及重新启动，按预先保存的已提交记录核对。 | US24, US41 | S1, S2 |
| P23 | Resume 延续原 Chat、持久对话状态和实际发起选项。 | AUTO：改变来源 Task 后恢复，核对身份、历史及有效配置；H2：准备恢复前后证据，由用户验证真实对话续接。 | US25, ID | S1, S2, S3 |
| P24 | Resume 不重发初始指示。 | AUTO：独立请求捕获与持久输入计数；H2：准备初始输入未重复的核对记录。 | US26 | S1, S3 |
| P25 | 已打开 Chat 的 Resume 只聚焦对应 tab，不新增运行实例。 | AUTO：重复请求前后公开身份、实际进程和页面选中项。 | US27 | S1, S2 |
| P26 | 同一 Chat 存储同时至多有一个写入 Harness。 | AUTO：并发独立调用者、启动与释放交错、第二后端指向同一存储；观察竞争拒绝及实际写入者。 | US27, ID; inferred-required：跨进程竞争不能绕过单写者 | S1, S2 |
| P27 | 后端启动和只读历史访问不继续未完成工作。 | AUTO：存在待恢复工作的真实存储，确认显式 Resume 前没有工具或 provider 执行。 | US28, FN; B3 | S1, S2, S3 |
| P28 | 同一次工具调用只有一行，状态变化更新该行。 | AUTO：多次进度、历史重载及重连不增加重复调用行。 | US29, ID | S1 |
| P29 | 工具摘要显示规格约定的路径、命令及可选单行参数。 | AUTO：不同目录的同名文件、read offset/limit、bash command/timeout、多行和长命令的固定例子。 | US30–32 | S1 |
| P30 | 工具状态原样显示 pending、running、sleeping、waiting、done。 | AUTO：真实工具执行覆盖可达状态；确定视图夹具补充渲染状态，标明其不证明执行。 | US33 | S1 |
| P31 | done 不被当作工具成功的充分依据。 | AUTO：错误结果和缺结果场景，核对独立错误或未确认反馈。 | US34 | S1 |
| P32 | 工具摘要不展示写入正文、编辑明细或工具返回内容。 | AUTO：固定哨兵文本在对应工具摘要中不存在；不扩大为任意助手回答的内容过滤。 | US35 | S1 |
| P33 | 专属配置决定实际使用的 Node、auth 来源和数据根。 | AUTO：隔离配置、真实执行与存储位置、独占认证适配；H1：用户核对指定本机 auth 与模型实际可用。 | US36 | S1, S2, S3 |
| P34 | 指定的 Pi 认证可用于实际 pi-durable 模型访问。 | AUTO：认证适配与受控 provider；H1：用户执行真实认证兼容检查，agent 准备步骤、配置摘要和脱敏记录位置。 | US37 | S2, S3 |
| P35 | 共享认证的刷新操作串行读改写，不以独立 token 快照竞争刷新。 | AUTO：独占测试凭据、并发请求和受控 token 轮换，核对调用及最终凭据。 | US37, ID | S2, S3 |
| P36 | 认证处理及其错误不会向页面、事件、日志或聊天元数据泄露凭据。 | AUTO：独占凭据哨兵覆盖成功及失败输出；不承诺阻止任意工具读取后经模型内容披露。 | US38; B1 inferred-approved | S1, S2, S3 |
| P37 | 认证失败不回退到模拟模型或其他 provider。 | AUTO：缺失、过期刷新失败和无效认证，观察明确错误及出站请求。 | US39, ID | S1, S3 |
| P38 | herdr-bot 退出或被强杀后，所属 Node 与工具后代均终止。 | AUTO：真实 Windows Job 和实际后端退出，预先取得进程句柄确认；不以 UI 或模拟清理器替代。 | US40 | S2 |
| P39 | Job 绑定失败不会留下可执行的孤儿进程。 | AUTO：受控绑定失败与实际进程观察，确认子进程未开始业务执行并已退出。 | ID | S2 |
| P40 | 用户文档明确说明 Linux 未适配，并记录建议方案及限制。 | AUTO：文档检查，包含 systemd/cgroup 与直接子进程死亡信号的差异；不宣称 Linux 已通过。 | US42 | S1 |
| P41 | 既有 herdr 发起与恢复仍遵守原接入契约。 | AUTO：已有公开验收的定向回归，保留接入未确认不得显示成功的语义。 | US43, ID, ADR 0021 | S1, S2 |
| P42 | 同次提交重传不追加重复用户输入。 | AUTO：固定 requestId、丢失回执、重新查询或重传；独立核对 durable 输入和模型请求，不自动换身份重发。 | ID | S1, S3 |
| P43 | 启动、存储、模型配置和协议失败可见，且不伪称成功。 | AUTO：缺可执行程序、不可写存储、无效模型、异常退出及畸形回执的受控失败。 | ID | S1, S2, S3 |
| P44 | read、write、edit、bash 实际完成对应工具操作。 | AUTO：实际 durable 与四个工具，以预先指定的独占文件字节和命令效果验证；不访问真实模型。 | Solution, ID | S1, S2, S3 |
| P45 | 普通打开或刷新保留原默认入口，旧 chat 不重复列出 durable Chat。 | AUTO：导航及两个入口的列表核对。 | FN; B3 | S1 |
| P46 | 已 abort 的工作不会因 Resume 自动重新执行。 | AUTO：取消确认后释放、重启、Resume，核对无旧请求或旧工具重跑。 | ID | S1, S2, S3 |
| P47 | 原工作目录不可用时拒绝 Resume，并保留历史。 | AUTO：移除独占原目录后恢复，核对明确错误、无替代目录执行和历史保留。 | B2 inferred-approved | S1, S2 |
| P48 | 恢复遇到缺失、损坏或不完整存储时不以新对话冒充原 Chat。 | AUTO：独占损坏及不完整初始化夹具，核对错误、无替换记录和无静默新发起。 | US24–26; inferred-required | S1, S2 |
| P49 | 不支持的 chief、workflow 等入口明确拒绝 durable 执行。 | AUTO：从现有相关公开入口调用，核对拒绝且未调用 herdr、未启动越权工作。 | Out of Scope, ID; inferred-required | S1, S2 |
| P50 | 中止失败后仍可对目标 Chat 发起强制释放。 | AUTO：中止失败或未完成的受控情况，观察错误并通过真实进程树退出确认释放。 | US17, US20, ID; inferred-required | S1, S2 |

承诺没有人工维护的完成状态。完成由交付工作、全部所需检查及 H1/H2 的用户确认共同推导。交付工作映射由 `/to-tickets` 填写，不在本 contract 中预先切片。

预期结果来自上述承诺、固定输入和独立观察，不从被测实现重新计算。不将受控 provider 成功当作真实模型兼容通过，不将 Windows 原型当作产品验收通过。

## Seam decisions

| Seam | Exposes | Hides | Alternatives considered | Reversibility |
| --- | --- | --- | --- | --- |
| S1 用户交互 interface，复用页面及公开 HTTP/事件流，扩展 durable 操作 | 发起配置、Chat 身份、正文、tabs、工具摘要、操作结果、历史、错误和面向用户的支持说明 | 页面内部状态组织、CLI 构造、持久布局、私有函数和调用顺序 | 只截页面被拒绝，不能证明执行结果；新增测试专用入口被拒绝，调用者与测试应跨同一 seam | 内部实现可自由调整；公开操作语义或事件含义变化需先修订 contract |
| S2 本机执行环境 interface，复用可配置运行资源并观察真实进程与持久效果 | 实际 cwd、文件效果、持久恢复、单写者、Node 与工具后代生命周期 | Job 句柄组织、内部同步策略和存储访问辅助逻辑 | 仅据 PID 查询、目录可删除或页面反馈判断退出被拒绝；用模拟 OS adapter 证明强杀保证被拒绝 | 本机运行机制可变，但必须重新证明承诺；新增平台需另行确定平台级保证 |
| S3 模型与认证 interface，复用 pi-ai 的 provider/credential 接入 | 模型与思考配置、输入、流式响应、认证成功及失败、刷新并发和请求去重证据 | provider 内部实现、模型推理过程、认证适配内部结构 | 全部真实请求被拒绝，费用和非确定性不适合故障矩阵；全部模拟被拒绝，无法证明真实兼容 | 可替换 provider adapter，但不能静默改变模型选择、凭据来源或失败语义 |

S1 驱动主要业务流程，S2/S3 补充页面不能独立证明的事实，不要求三套独立业务入口。新增 durable 能力是现有 interface 的扩展，不要求为每个私有模块增加 seam。遵循 **The interface is the test surface**；新增 adapter 只有在真实变化点存在时才成立。

### Dependency categories

- **In-process**：展示投影和状态计算，通过 S1 观察，不提升为独立 contract seam。
- **Local-substitutable**：隔离文件系统、SQLite 和测试凭据可用于确定性检查；持久恢复承诺使用真实 SQLite，而非仅内存 adapter。
- **Remote but owned**：浏览器与后端之间的既有 HTTP/事件 interface，经 S1 访问实际后端；不为本功能另建测试专用公开 port。
- **True external**：模型与 OAuth 使用真实及受控 adapter。受控检查归 AUTO，真实请求兼容验证归 H1/H2。Windows 内核同样不能由受控 adapter 替代来证明实际强杀语义，S2 使用真实系统。

### 已批准的约束选择

- **B1**：P36 限定认证集成泄漏，不承诺任意工具或模型内容绝对保密。拒绝将“无沙箱”表述为安全隔离。未来若要求强隔离，会影响工具权限、认证隔离及部署；建议届时另行设计，不在首版暗加沙箱。
- **B2**：P47 规定原工作目录不可用时失败。拒绝静默切换 cwd，避免恢复工具作用于错误目录；本轮不新增重新选址 interface。
- **B3**：P27/P45 确定显式 Resume 和原默认导航。拒绝因后端启动或查看历史而隐式执行，避免查看行为触发模型费用或工具副作用。
- **Necessary implications**：P26、P48–P50 的 inferred-required 项已随约束方向确认，不作为额外可选功能。
- **Acceptance**：选择 Rapid iteration，仅 H1/H2 为人工验收。保留所有自动可达工作，拒绝因真实凭据验收留给人工而提前暂停实现。

### 六面审查覆盖

| Surface | 适用事实与观察 | 承诺 |
| --- | --- | --- |
| Entry | Task、页面、公开请求、历史与恢复入口；既有调用者拒绝不支持的 durable 用途 | P1–P10, P25, P27, P41, P45, P49 |
| Data and state | Chat 与运行身份、实际发起选项、SQLite、元数据、配置、草稿与历史重建 | P4–P7, P12, P15, P22–P29, P33, P42, P46–P48 |
| External dependencies | 真实 Windows、Node、文件系统、durable、模型、OAuth 与原有 herdr 路径 | P9, P19, P22–P24, P33–P44 |
| Errors and failure | 启动部分结果、认证与存储失败、中止、未知释放、重传及过期实例事件 | P16–P18, P21, P31, P35–P39, P42–P43, P47–P50 |
| Output and observability | 页面、事件、正文、工具行、错误、日志与支持说明；不从渲染值推断实际执行 | P5–P7, P10–P15, P20–P21, P28–P32, P36–P37, P40, P45 |
| Resources and concurrency | 每 Chat 进程树、跨后端单写者、认证刷新、迟到事件、强杀和恢复；不新增资源上限 | P11, P15–P19, P21, P25–P26, P35, P38–P39, P42, P46, P50 |

六个面均适用，无跳过项。完整进程树退出、持久事实和真实模型兼容采用独立观察，不以单一页面状态代替。

## Not yet specified

以下均为延后事项，不阻塞本 contract 的批准，也不能被实现者自行写成额外保证：

- 最大并行 Chat 数、吞吐、内存和费用上限，以及统一操作时限。首版不引入自动驱逐、全局成本承诺或零延迟强杀承诺。
- Linux 的 per-Chat 生命周期 interface 与验收方式。文档建议必须交付，但平台实现保持在 spec 范围之外。
- 将来如需恢复目录重新选址、权限沙箱或更强凭据隔离，需重新批准对应行为与 seam。

审批阻塞项：无。内部协议编码、私有类型和同步实现由交付工作决定，不属于尚缺的用户决定。

## Out of scope

完整继承 [spec 的 Out of Scope](spec.md#out-of-scope)，本 contract 不增加排除项。尤其不以人工验收为由删减真实模型兼容性，也不将已持久化恢复扩大为任意外部副作用恰好一次或强杀零数据丢失保证。

## Coverage report

- 每条 P1–P50 均映射到至少一个 seam，无例外。
- S1、S2、S3 均承载承诺，无空 seam。
- 六个面均已审查，无不适用项。
- Not yet specified 仅含延后事项，无阻塞批准的决定。
- 验收模式为 Rapid iteration。人工覆盖仅 H1、H2，逐项分配保存在 Promises 的 Coverage 中；其他覆盖均为 AUTO。
- 交付或验收若推翻 seam 或承诺，先修订 contract 并取得必要批准，再重新打开受影响的 tickets；不得反向以实现现状改写预期。
