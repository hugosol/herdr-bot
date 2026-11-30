# Contract — Trigger

Source: [Trigger spec](spec.md)
Acceptance mode: Rapid iteration
Approval: approved

本次批准指承诺、seam 与验收分工已确认，不表示实现或验收已完成。S1／S2 选择、修订后的规则解释与发起失败语义、Rapid iteration 三个决策门均已得到用户明确确认。

承诺完成状态由交付票据、自动检查及所需人工确认共同推导，不维护状态列。交付归属由后续票据引用 P 编号建立，本 contract 不预先切分工作。

### to-tickets 拆分要求

- 在后续 to-tickets 阶段，为自动化票据不能覆盖、已在 Coverage 中明确保留的人工验收生成独立 manual ticket；本阶段不创建票据。
- manual ticket 必须列出测试项、对应 P 编号与 H 编号、适用宿主／agent 组合、执行前提、操作步骤、预期结果、所需证据及人工确认条件。覆盖 H1–H7，并包含随这些检查验收的 P18、P19，不遗漏附带承诺。
- 自动化票据保留全部实现、可自动运行的检查和证据准备责任；manual ticket 只承接约定的人工验收，不把自动化缺陷或缺失实现转交用户。
- manual ticket 的执行前提是相关实现、全部约定自动检查和证据准备完成。拆分时建立对应依赖，不能反向阻塞仍可执行的自动化工作。
- 自动化票据完成不代表人工覆盖通过。manual ticket 未获用户确认时，相应承诺的人工覆盖保持未验证。若拆分发现 Coverage 之外的新缺口，先修订 contract 并确认验收分工，不擅自扩大人工例外。

## Promises

Coverage 中“自动”均由 agent 负责实现、TDD、运行检查与证据准备。“人工”只保留实际 Herdr／agent 原生链路确认，不免除同一承诺的自动化覆盖。实际原生验收沿用产品支持的宿主与 agent 组合，不把受控 adapter 通过当作安装宿主通过。

|#|Promise (one observable result)|Coverage|Source|Seam|
|---|---|---|---|---|
|P1|合法 Trigger 定义在后端启动时加载并生效。|自动：真实配置启动后观察对应调用；修改文件但不重启时不采用修改，重启后采用。|[stories 8, 10](spec.md#user-stories)|S1|
|P2|禁用的 Trigger 不产生动作。|自动：禁用与启用对照，独立外部调用记录。|[story 9](spec.md#user-stories)|S1|
|P3|初始化失败使整条 Trigger 不注册，不影响其他合法规则或后端运行。|自动：启动型与 cron 型各放置非法错误名、禁止匹配项或无效时间规则；观察带规则身份的日志、坏规则零调用及好规则正常调用。不做拼写纠正。|[story 33；规则初始化决定](spec.md#implementation-decisions)|S1|
|P4|每次后端初始化完成后，启动型 Trigger 触发一次。|自动：同一后端多次页面访问不增调用；再次启动后端增加一次；初始化完成前零调用。|[stories 1, 2](spec.md#user-stories)|S1|
|P5|没有浏览器连接时仍能触发。|自动：无页面客户端的真实后端运行与外部效果。|[story 3](spec.md#user-stories)|S1|
|P6|一次性规则在指定的未来时间点产生对应信号。|自动：S2 的独立字面时间用例，S1 至少一格真实后台调度，不以手工注入替代。|[story 4](spec.md#user-stories)|S1, S2|
|P7|cron 使用五字段、分钟精度和显式 IANA 时区。|自动：固定预期值，例如 Asia/Shanghai 的每日 09:00 对应该日 01:00 UTC；验证非法表达式与时区不注册。期望不调用被测 cron 库计算。|[stories 5, 6；定时决定](spec.md#implementation-decisions)|S1, S2|
|P8|同一规则的同一绝对时间点不重复触发。|自动：重复观察与时间回拨对照；外部调用次数对应不同到期时间，而非扫描次数。|[定时决定](spec.md#implementation-decisions)|S1, S2|
|P9|错过的计划时间不补跑，已过期的一次性规则不因重启重新执行。|自动：可控时间跨越错过时刻及以过期配置启动；正常唤醒不按零延迟条件判失败，不增加自定义宽限窗口。|[stories 7, 35](spec.md#user-stories)|S1, S2|
|P10|定时规则的结果不依赖 Bot、Chat、Run 或动作执行结果。|自动：相同时间规则与时间输入得到相同信号，消费方成功、失败或未消费不改变规则计算；不暴露内部计时循环。|[定时模块职责](spec.md#implementation-decisions)|S2|
|P11|调用动作通过指定 Bot 的绑定发起能力，不要求重复定义其实现。|自动：对不同 Bot 绑定观察实际执行目标；配置不能用直接 Task、Map 或脚本路径替代 bot_id。|[story 11](spec.md#user-stories)|S1|
|P12|Task 型 Bot 发起独立 Chat，并沿用所选 Task 的 agent 与环境。|自动：受控宿主记录与公开 Chat 读回；人工 H1：实际安装宿主上的 Chat、进程、接入与初始输入，agent 准备隔离配置、组合清单、步骤、自动记录及原生证据采集方式。|[story 12](spec.md#user-stories)|S1|
|P13|Map 型 Bot 发起相应 Run 和管理者 Chat。|自动：Run 与 Chat 公开关联、实际启动目标；人工 H2：实际管理者启动与 Run 关联，agent 准备隔离 Map／Bot 定义、步骤、预期关联和证据采集方式。|[story 13](spec.md#user-stories)|S1|
|P14|脚本型 Bot 执行真实脚本，不创建伪造 Chat。|自动：真实 Bun、预先指定的输入与独立文件字节、无额外 Chat 启动记录；不交给人工。|[story 14](spec.md#user-stories)|S1|
|P15|固定 Chat 消息发往配置的 chat_id。|自动：两个候选 Chat 的独立投递记录；人工 H3：实际原生接收目标与正文，agent 准备两个隔离 Chat、唯一消息标记、预期零接收对照和取证步骤。|[story 15](spec.md#user-stories)|S1|
|P16|current_chief 在执行时依据当前授权定位，不沿用配置加载时的旧 Chat。|自动：更换 chief 后保留同名旧 Chat，比较投递目标；人工 H4：真实 chief 更换后的接收对照，agent 准备隔离场景、角色读回与原生消息证据。|[stories 16, 17](spec.md#user-stories)|S1|
|P17|发送不凭过期查询绕过 chief 资格检查。|自动：查询后角色变化的受控竞态；检查新发送的授权与目标。已经获准并提交的消息不承诺撤回或收件时角色不变。|[资格检查决定](spec.md#implementation-decisions)|S1|
|P18|目标解析不会额外切换宿主焦点。|自动：受控宿主无聚焦命令；人工随 P15／P16 的原生接收格观察焦点，agent 准备发送前后焦点证据，不扩大到操作系统置前保证。|[动作定位决定](spec.md#implementation-decisions)|S1|
|P19|每个动作使用自己配置的完整输入和适用执行位置。|自动：初始动作与各降级项采用不同字面消息、文件和 zone；比较实际接收内容与 cwd，不隐式继承。人工随 P12／P13／P15 的原生格确认对应输入，证据归入这些格。|[stories 18, 19](spec.md#user-stories)|S1|
|P20|下一降级项只在匹配紧邻前一步的确定错误时执行。|自动：预先指定错误序列与不同动作标记，验证最近错误决定下一项，且每项至多调用一次。|[stories 21, 22](spec.md#user-stories)|S1|
|P21|下一项不匹配或列表耗尽时立即结束调用链。|自动：后置匹配项作为反例，证明不跳项、不回绕。|[story 23；有序降级决定](spec.md#implementation-decisions)|S1|
|P22|任一动作成功后不执行剩余降级项。|自动：成功动作之后放置可观察的备用动作，其效果必须不存在。|[story 24](spec.md#user-stories)|S1|
|P23|只有经过测试且由所属领域识别的确定错误能用于降级。|自动：配置领域错误名解析及真实失败匹配；每个发布的白名单变体都必须有独立失败语义和效果证据。类型检查确认领域调用错误契约，不以源码文本或错误文案断言替代行为。|[stories 25, 32, 33](spec.md#user-stories)|S1|
|P24|Unknown、超时及无法确定启动或投递结果的失败不触发降级。|自动：外部已执行但回执丢失或延迟的反例，检查外部记录没有额外动作；Unknown 与通配匹配在初始化时拒绝注册。|[story 26；错误白名单决定](spec.md#implementation-decisions)|S1|
|P25|已创建 Tab 但确定 agent 未启动时，白名单发起错误可以按配置进入降级。|自动：先创建 Tab，再明确拒绝启动，核对失败上传、下一项与原 Tab 保留；人工 H5：实际宿主确定未启动的场景，agent 准备受控拒绝位置、原生 Tab／进程观察、预期调用次数与对照证据。无法证明未启动不能算通过。|[发起失败修订](spec.md#implementation-decisions)|S1|
|P26|Chat 或 Map 的 agent 成功启动后不再进入 Trigger 降级。|自动：启动成功后分别制造 ready、接入、输入提交和后续失败，确认没有备用启动；人工 H6：实际 agent 启动后失败格，agent 准备原生启动证据、故障步骤和独立调用次数。Map 以管理者启动为准。|[story 27；启动边界决定](spec.md#implementation-decisions)|S1|
|P27|脚本开始运行后不再进入 Trigger 降级。|自动：真实 Bun 写入标记后异常退出或返回失败，保留部分效果且备用动作零调用；不等待脚本业务结果决定降级资格。|[story 28](spec.md#user-stories)|S1|
|P28|当前 chief 确定不存在时，可降级调用 chief Bot，并使用独立的创建输入。|自动：消息 A 未投递，创建使用消息 B，四描述字段为空仍可运行；人工 H7：真实 chief 创建与 B 的原生接收，agent 准备完整配置、步骤、角色读回及 A 不重放的证据。|[stories 20, 30](spec.md#user-stories)|S1|
|P29|chief 离线、正在创建、身份占用或查询失败不被当作 chief 不存在。|自动：逐一构造上述状态，不执行只匹配 ChiefAbsent 的降级项。|[story 29；定位决定](spec.md#implementation-decisions)|S1|
|P30|chief 创建保留既有唯一授权，不因并发 Trigger 抢占或替换已有身份。|自动：并发调用、已有身份与旧进程对照；独立核对授权结果和启动数量，不将进程唯一性当作身份唯一性。|[chief 角色约束](spec.md#implementation-decisions)|S1|
|P31|普通 node 与 chief 委派仍不能把 chief Task 当普通执行者。|自动：既有公开调用的负向回归，不仅验证 Trigger 的正向创建。|[chief 角色约束](spec.md#implementation-decisions)|S1|
|P32|Trigger 不重复调用同一列表位置，底层已有重试策略保持不变。|自动：区分 Trigger 调用次数和底层输入提交次数；底层重试不重新获得 Trigger 降级资格。|[story 35；重试修订](spec.md#implementation-decisions)|S1|
|P33|Trigger 不因上一轮业务未结束而阻止下一到期信号调用实现。|自动：前一次业务仍运行时到达下一独立时间点；实现侧的允许或拒绝保留，不增加通用重叠门禁。|[story 31](spec.md#user-stories)|S1|
|P34|运行诊断区分未启动、已启动后失败、发送结果与 Unknown，而非宣称业务完成。|自动：按 Trigger 身份、条件／计划时间、动作序号与目标对照日志和独立事实；不固定显示文案。|[story 34；诊断决定](spec.md#implementation-decisions)|S1|
|P35|运行诊断不泄露接入 token 或其他凭据。|自动：隔离凭据标记与日志检查，且诊断仍足以归因失败。|[诊断决定；ADR 0021](spec.md#further-notes)|S1|
|P36|Trigger 结束降级判断不替代脚本执行的进程与资源管理。|自动：开始执行后成功、失败与后端退出场景，检查本轮所属进程及资源归属，保留未知退出事实，不以目录可删除代替退出证据。|[资源管理决定](spec.md#implementation-decisions)|S1|
|P37|后端重启不把历史 Chat、旧 token 或旧进程自动恢复为当前 chief 授权。|自动：隔离重启与旧凭据负向回归，核对公开资格和是否错误投递。|[chief 角色约束；ADR 0021](spec.md#implementation-decisions)|S1|

Complete implementation and all assigned automated checks before the human-led acceptance round. Planned human-led checks do not pause otherwise executable work. At the final handoff, report the remaining checks together with their prepared evidence; they remain unverified until the user confirms them. Report genuine blockers when encountered.

## Seam decisions

|Seam|Exposes|Hides|Alternatives considered|Reversibility|
|---|---|---|---|---|
|S1 配置文件与后端运行 interface|真实定义加载、初始化诊断、条件触发后的外部发送与启动、Chat／Run 公开读回、脚本文件效果。不同证据共同观察同一调用，不把日志独立当作效果证明。|内部降级循环、任务组织、错误转换细节、定时唤醒实现与存储布局。|拒绝测试专用触发入口或只调用内部循环，因为它们绕过配置、生命周期和真实效果。拒绝仅断言日志，因为无法证明没有重复执行。复用现有运行与观察 interface。|内部实现可替换；发布的配置和诊断含义属于调用契约。将来若需要热加载或远程管理，必须补充加载与失败语义，而不是暗改本契约。|
|S2 定时模块的时间规则 interface|时间规则、时间依据与到期信号；独立字面预期值可观察时区和去重语义。|具体 Rust cron 库、数据结构、计时器和轮询方式；不暴露 Bot、Chat、Run 或降级状态。|拒绝只等待真实时间，因为难以可靠覆盖跳时与重复观察。拒绝只有手工信号，因为无法证明真实后台调度；P6 保留 S1 集成覆盖。|可以更换库但须维持已发布的五字段语法、时区与信号契约。增加共享规则或夏令时保证时重审，不预先建立相关 interface。|

### 依赖与证据

- 时间规则计算属于 **In-process**。时钟可控是内部测试能力，不新增远程控制 interface。
- 隔离文件与受控 Herdr 属于 **Local-substitutable**。受控 adapter 用于制造确定拒绝、丢失回执及竞态，不证明实际安装宿主已经执行。
- 实际 Herdr／agent 原生行为与 Bun 进程跨越本产品控制范围。Bun 使用本机真实进程自动验证；Herdr／agent 原生确认按 Coverage 中 H1–H7 分工，不能由受控 adapter 替代。
- 本功能不引入新的 **Remote but owned** 远程调度 interface，也不增加真实模型行为质量或外网调用承诺。
- 所有预期来自承诺、独立字面输入和工作示例，不使用被测实现重新计算期望。受控故障结果和实际原生证据分别报告。

### 已批准的取舍

- 选择简单 Rust cron 调度，不增加自定义迟到窗口或夏令时保证。拒绝 60 秒宽限规则及首版夏令时专项，因为用户明确选择较小范围；不是遗漏测试。
- 错误名称在规则初始化时交给所属领域解析。拒绝 Trigger 自己维护另一份枚举或拼写纠正，避免重复契约。解析失败整条规则不注册，而不是运行到该分支才发现错误；其他规则不受影响。
- 不将已有 Tab 一律视为禁止降级的部分效果。确定 agent 未启动仍可降级；代价是可能保留空 Tab。若以后要求自动清理，需另定所有权与清理失败语义，不能默认回滚用户现场。
- 禁止重试只约束 Trigger，不改变现有 Chat／Map 发起行为。否则会扩大为既有调用方的行为修改。
- 选择 Rapid iteration 而非 Full automation。安装宿主与交互桌面的原生确认成本留给人工验收，agent 仍完成全部实现、确定性检查、真实 Bun 与证据准备。此选择不缩减承诺或支持组合。
- 已获准并提交的 chief 消息不承诺撤回；禁止的是仅凭过期查询发起新发送，不是要求跨外部投递建立不可实现的原子收件事务。

### 六面审查记录

|审查面|覆盖与处置|
|---|---|
|Entry|S1 文件与真实后端运行、S2 时间规则 interface。复用公开观察，无新增编辑 UI、管理入口或测试专用触发入口。|
|Data and state|P1–P3 配置生命周期与初始化隔离；P11、P19 能力引用与输入；P30、P31、P37 身份和角色。继承统一文件持久化与 Chat 接入约束。|
|External dependencies|P6–P10 时间；P12–P18、P25–P28 宿主、agent 与脚本；原生和受控证据分开。无需真实模型质量或真实网络验收。|
|Errors and failure|P3、P20–P27、P29、P32 覆盖类型解析、确定错误、启动事实、Unknown、逐项降级和重试范围。|
|Output and observability|S1 独立外部效果与公开读回；P34、P35 日志归因和凭据保护。零额外动作须有实际记录，不由日志状态推导。|
|Resources and concurrency|P8、P17、P30、P33、P36 覆盖重复信号、授权竞态、并发创建、业务重叠和所属资源。无新增吞吐、并发上限或成本数值承诺。|

六个审查面均适用。UI 编辑、远程管理、真实模型判断、分布式调度及其吞吐保证不在本次范围；不能把这些排除项解释为跳过已承诺的原生启动与消息验证。

## Not yet specified

- **阻止批准的决定：无。** 三个决策门已完成。
- **后续设计：** 若未来需要共享定时规则、热加载、远程管理或夏令时特殊保证，需先修订 spec 与 contract。本轮不预切票据。
- **保留自由：** 具体 Rust cron 库、配置字段的序列化拼写、日志排版和内部计时方式由实现选择并文档化，不改变本 contract 的行为。新增可配置错误必须满足 P23，不因可扩展而默认放行所有内部错误。
- **不作数值承诺：** 不规定自定义迟到窗口、零延迟或性能目标。沿用简单库调度，不把这一自由扩大成补跑或重复派发。

## Out of scope

继承 [spec 的 Out of Scope](spec.md#out-of-scope)，本 contract 不新增排除项。原生人工验收属于范围内尚待验证的覆盖，不是 Out of scope。
