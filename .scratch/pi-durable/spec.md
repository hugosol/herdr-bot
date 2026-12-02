# pi-durable 裸连对话曳光弹

Status: ready-for-agent

Contract: [approved contract](contract.md) · Acceptance mode: Rapid iteration。承诺、seam 与验收分工以 contract 为准。

本文是实施规格，不表示功能已实现。标签按本次 to-spec 请求设置；不代表已获真实凭据使用、部署或合并授权。

## Problem Statement

用户希望把 herdr-bot 作为 pi-durable 的对话前端，从已有 Task 发起对话，在浏览器中输入、查看回答、切换多个对话、中止工作并恢复历史。

现有 Chat 发起与恢复依赖 herdr 托管以及 connect-bot 接入。仅新增一个 agent 选项不能满足直接命令行运行 pi-durable 的要求。pi-durable 是运行库，不是可直接替换现有 agent 命令的完整交互 CLI。

用户还需要统一配置本机认证和持久数据位置，并确保 herdr-bot 被强杀时不遗留 Node 或工具进程。首版需要证明完整的发起、交互、留存和恢复链路，不需要完整复刻 Pi 的终端功能。

## Solution

在 chat 之前增加 pi-durable 顶层入口，内部使用多个 Chat tabs 承载独立对话。Task 增加 pi-durable agent 选项，并提供 pi-durable-test 预设。发起时复用 zone、命名、初始指示、模型和思考级别。

herdr-bot 通过薄 CLI 宿主直接运行 pi-durable，不经过 herdr-app，不依赖 connect-bot。每个活动 Chat 对应一个按需启动的 Node 子进程和独立的持久存储。中止取消工作但保留进程；释放结束进程树但保留 Chat；Resume 使用新进程打开原对话。

首版只验收 Windows。使用 Job Object 将 Node 及其工具后代绑定到 herdr-bot 生命周期。认证复用指定的本机 Pi auth 文件，不增加网页登录。工具固定为 read、write、edit、bash，只显示单行参数摘要和原生英文状态。

## User Stories

1. As an herdr-bot 用户, I want a 位于 chat 前面的 pi-durable 入口, so that 我可以直接进入 durable 对话页面。
2. As an Task 配置者, I want a pi-durable agent 选项, so that 我可以沿用 Task 预设来发起裸连 Chat。
3. As an herdr-bot 用户, I want a pi-durable-test 预设, so that 我可以直接验证最小对话链路。
4. As an herdr-bot 用户, I want a 可选择 zone 的发起入口, so that agent 在本次指定的工作目录运行。
5. As an Task 配置者, I want a 可复用的命名与初始指示配置, so that durable Chat 不需要另一套预设管理。
6. As an herdr-bot 用户, I want a 可选择模型和思考级别的发起配置, so that 本次运行符合我的模型选择。
7. As an Task 配置者, I want a 明确禁用不支持的 Suite、扩展选择和 Skill 的表单, so that 保存的配置不会被静默忽略。
8. As an herdr-bot 用户, I want a 不依赖 herdr-app 的启动路径, so that 不启动外部终端宿主也能对话。
9. As an herdr-bot 用户, I want a 不依赖 connect-bot 登记的裸连 Chat 身份, so that 身份和记录不受在线登记影响。
10. As an herdr-bot 用户, I want a 发起后自动选中的新 Chat tab, so that 我可以立即查看并继续该对话。
11. As an herdr-bot 用户, I want a 同时容纳多个 Chat tabs 的页面, so that 多个对话可以并行进行。
12. As an herdr-bot 用户, I want a 不影响后台执行的 tab 切换操作, so that 查看另一个 Chat 不会中断当前工作。
13. As an herdr-bot 用户, I want a 按 Chat 隔离的输入草稿, so that 切换后不会把消息误发给其他对话。
14. As an herdr-bot 用户, I want a 后台 tab 的运行状态与完成或失败提示, so that 不必反复切换检查。
15. As an herdr-bot 用户, I want a 展示用户消息和助手流式回答的正文区域, so that 我能观察对话进度并进行多轮交互。
16. As an herdr-bot 用户, I want a 刷新后重新关联活动 Chat 的页面, so that 浏览器生命周期不会创建重复进程或丢失已保存的正文。
17. As an herdr-bot 用户, I want a 中止按钮, so that 我可以按 pi-durable 原生 abort 语义取消当前工作及排队输入。
18. As an herdr-bot 用户, I want a 中止完成后仍可发送消息的 Chat, so that 我无需重新启动进程就能改变指示。
19. As an herdr-bot 用户, I want a 仅作用于目标 Chat 的中止和释放操作, so that 并行对话不受影响。
20. As an herdr-bot 用户, I want a 释放会话按钮, so that 我可以结束该 Chat 的进程树而保留记录。
21. As an herdr-bot 用户, I want a 释放成功后移除 tab 并切换到相邻 Chat 的行为, so that 页面只保留当前打开的对话。
22. As an herdr-bot 用户, I want a 全部释放后仍可访问历史的空页面, so that 清空工作区不等于删除对话。
23. As an herdr-bot 用户, I want a 释放失败时保留 tab 和错误反馈的行为, so that 页面不会假装资源已经回收。
24. As an herdr-bot 用户, I want a 持久历史列表, so that 进程退出或后端重启后仍能找到原 Chat。
25. As an herdr-bot 用户, I want a 显式 Resume 操作, so that 我能用新进程继续同一对话和未完成的 durable 工作。
26. As an herdr-bot 用户, I want a 不重发初始指示的 Resume, so that 恢复不会重复提交最初的任务。
27. As an herdr-bot 用户, I want a 对已打开 Chat 只切换 tab 的 Resume 行为, so that 同一数据库不会被两个运行实例同时驱动。
28. As an herdr-bot 用户, I want a 不因查看历史而自动执行工作的行为, so that 恢复工具执行由我明确触发。
29. As an herdr-bot 用户, I want a 工具调用的单行记录, so that 不打开详情也能知道 agent 正在操作什么。
30. As an herdr-bot 用户, I want a read、write、edit 的目标路径摘要, so that 我可以区分不同目录中的同名文件。
31. As an herdr-bot 用户, I want a bash 的命令文本与可选超时摘要, so that 我可以看到具体执行指令。
32. As an herdr-bot 用户, I want a read 的可选 offset 和 limit 摘要, so that 我能知道读取范围。
33. As an herdr-bot 用户, I want a 保留英文原生状态的工具记录, so that 状态含义与 pi-durable 一致。
34. As an herdr-bot 用户, I want a 独立于 done 状态的错误标记, so that 工具结束不会被误认为执行成功。
35. As an herdr-bot 用户, I want a 不显示写入正文、编辑差异或工具返回内容的简洁页面, so that 首版对话不会被大段工具明细淹没。
36. As an 本机部署者, I want a 集中管理 Node、Pi auth 文件和数据目录的 TOML 配置, so that 运行依赖与持久化位置可明确控制。
37. As an 本机部署者, I want a 复用 Pi 认证及 OAuth 刷新机制的宿主, so that 不必增加网页登录或手工复制 token。
38. As an 本机部署者, I want a 不向页面或日志泄露凭据的认证边界, so that 对话调试不会暴露密钥。
39. As an herdr-bot 用户, I want a 认证缺失或失败时的明确错误, so that 我不会把模拟回答当作真实模型结果。
40. As an Windows 部署者, I want a 后端被强杀后自动结束 Node 和工具后代的机制, so that 不会遗留继续执行的进程。
41. As an herdr-bot 用户, I want a 不删除已持久化数据的强制释放操作, so that 后续仍可恢复。
42. As an Linux 部署者, I want a 明确标注未适配及建议方案的文档, so that 我不会误以为已有跨平台进程树清理保证。
43. As an 现有 herdr Chat 用户, I want a 保持原有托管发起和接入契约的旧路径, so that 裸连能力不会破坏现有对话。

## Implementation Decisions

### 领域边界与兼容性

- 沿用 Task、Chat、来源 Task、Chat 发起选项、Chat 运行实例和 zone 的既有含义。Task 是可复用预设，不是 durable 内部的 Task 状态机。
- 裸连与 herdr 托管是并行的运行机制。Chat 身份不依赖原生会话身份、PID、页面连接或 connect-bot 登记。每次启动有独立运行实例身份，Resume 延续原 Chat。
- 裸连 Chat 元数据与 durable 原生对话状态分别由 herdr-bot 和 pi-durable 管理。不得使用工具调用 ID、显示名称或进程号代替 Chat 持久身份。
- 调整现有导航、Task 选项目录、Task 编辑与发起表单、配置读取、Chat 历史与恢复入口；增加裸连运行管理、薄 CLI 宿主及 durable 对话展示。复用既有公共配置和发起语义，不将 herdr 专属放置参数强加给裸连。
- ADR 0021 当前要求发起和恢复必须接入 connect-bot。实施时明确限定该要求的适用路径，补充裸连运行资格与占用规则；不能让裸连假装已接入，也不能放宽旧 herdr 路径。
- ADR 0020 的宿主兼容性继续有效。Pi Suite 和 Pi 扩展不自动兼容 pi-durable；首版没有 Suite 和可选扩展接入。需在相关领域文档中同步描述新的裸连语义。

### 发起与配置

- agent 标识为 pi-durable，预设名称为 pi-durable-test。支持 Task 默认值及本次发起覆盖的 zone、名称规则、初始指示、模型和思考级别。
- pi-durable 不支持的 Suite、扩展选择和 Skill 在页面中明确禁用。后端也必须拒绝不兼容配置，不能仅隐藏 UI 后静默丢弃输入。
- 所有专属配置集中在本机 TOML 的 core.chat.pi-durable 下。使用 node、auth_file、data_directory 三个配置键，分别指定 Node 可执行程序、Pi 认证文件和 durable 数据根目录。沿用项目已有的配置覆盖与引用解析规则，不增加另一套环境变量配置约定。
- 每个 Chat 独占一个目录，包含 herdr-bot 的 Chat 元数据和 durable 的 SQLite 数据库。元数据记录身份、名称、来源 Task、zone 和实际发起选项。首版固定 SQLite，不增加后端存储格式选择。
- 存储位置由宿主显式传给 pi-durable。Resume 使用已有记录和实际发起选项，不因来源 Task 后续修改而重新应用初始动作。
- 薄 CLI 是本功能交付物，使用确定的 pi-durable 依赖版本。不得把案例脚本的临时存储或缺凭据时的模拟模型回退作为产品行为。

### 运行协议与进程生命周期

- 每个活动 Chat 按需启动一个 Node 子进程，进程内直接创建 Harness，不再增加 worker thread、第二层 worker 进程或常驻 Node 服务。
- Rust 后端与 CLI 通过结构化命令和事件交互，不解析终端文本。协议覆盖初始化、发送输入、状态与正文观察、中止、历史读取和恢复；释放由后端结束所属进程树完成。
- 公共操作以 Chat 身份确定目标，运行回执还须关联本次运行实例。命令回执和异步事件不得因用户切换 tab 而改变归属；旧进程的迟到事件不能覆盖新实例。
- 复用现有 HTTP 与事件流交互方式。后端报告真实操作结果，不以按钮禁用、创建进程成功或收到第一段 stdout 代替完整启动确认。
- 提交需要稳定请求身份，结合 durable 的 requestId 防止同次请求重传造成重复输入。提交结果未知时显示未知，不自动换身份重发。
- 同一 Chat 同时至多一个写入 Harness。发起、Resume 与释放之间的并发占用在后端执行；已打开的 Chat 返回现有实例并在页面聚焦，不再创建第二个进程。启动尚未确认时，重复请求不得产生第二个写入者。
- 页面刷新、切 tab、关闭浏览器不释放进程。刷新后重新取得活动 Chat 和持久正文，不重发初始输入。输入草稿在同一页面的 tabs 之间隔离，不要求跨刷新保存未发送草稿。
- 中止调用 root.abort()，取消当前工作并撤回排队输入，等待原生完成后反馈成功。过程中显示 aborting，Node 保留；已中止工作不因 Resume 自动重新执行。
- 释放不要求优雅停止，直接结束该 Chat 的进程树；确认退出后才解除占用并移除 tab。若释放未确认，保留可见错误和占用，不假报成功或允许并发写入。
- Resume 用新进程打开原 SQLite 和 conversation，建立观察并启动 durable 恢复，不创建新 Chat，也不重发最初指示。

### Windows 进程树约束

- 每个 Chat 一个 Windows Job Object，启用 JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE。只有 herdr-bot 持有对应 Job 句柄，Node 不继承该句柄，后代不得脱离 Job。
- 子进程开始执行前必须完成 Job 绑定。绑定失败则终止本次进程并拒绝启动；不能留下未受约束的可运行窗口。
- herdr-bot 正常退出或被强杀时，Job 句柄关闭使所属 Node 及工具后代终止，不依赖 Rust 析构、Node 事件循环或模型请求结束。
- 强杀清理保证不等于外部副作用回滚，也不承诺内核故障下的零延迟。

### 页面和多 Chat tabs

- pi-durable 顶层入口位于 chat 前面。每次新发起新增内部 Chat tab 并自动选中；切换只改变展示，不取消后台工作。
- 每个 tab 维护独立草稿，展示运行状态，并提示后台完成或失败。中止与释放按钮明确作用于目标 Chat。
- 释放成功移除对应 tab，切到相邻 tab；全部释放后显示空工作区，历史入口仍可访问。Resume 重新打开 tab；已打开的 Chat 只切换过去。
- 展示用户消息、助手流式文本、运行错误和工具摘要。初次加载与断线重连使用 durable 当前视图和历史记录补齐，不将实时事件流误当作完整历史。
- 不新增单独的关闭 tab 生命周期操作，不做分屏或拖拽排序。

### 工具摘要

- 固定注册 read、write、edit、bash。禁用可选扩展不意味着没有内置工具。工具以服务用户权限执行，zone 仅是工作目录，不是文件访问沙箱。
- 每次调用一行，按 conversation、调用所属记录和 callId 关联，后续状态更新原行，不重复追加开始与完成记录。
- read 显示 path 及存在时的 offset、limit；write 和 edit 显示 path；bash 显示 command 及存在时的 timeout。
- 路径保留目录信息。命令展示原始 command 文本，多行压为单行，过长省略；不尝试把管道解析成一个程序名。
- 不展示 write 的 content、edit 的替换文本或差异、工具返回内容、stdout 和 stderr，不增加详情面板。
- 状态直接沿用 pending、running、sleeping、waiting、done。done 只表示结束；根据结果 isError 单独标记错误，缺少结果时不得推断成功。
- 原生工具参数来自 assistant tool call，实时状态来自 durable 的 live view，历史终态关联工具结果。释放后可保留最后原生状态，但 Chat 必须显示已释放，不能宣称历史 running 仍在执行。

### 认证与失败

- 使用指定的本机 Pi auth 文件，通过支持文件锁和 OAuth 刷新的 CredentialStore 接入模型认证，不复制 token 快照或手写独立刷新逻辑。
- Node 版本、durable 版本、认证文件格式和所选 provider 的实际兼容性必须验证。身份信息、模型配置和认证凭据是不同层，读取到 auth 文件不能证明模型可用。
- 认证处理及其错误不向页面响应、事件流、聊天元数据或日志泄露凭据。此约束不保证阻止任意工具读取凭据后经模型内容披露；首版没有权限沙箱。页面仅反馈必要的认证状态和错误。
- 缺凭据、认证失败、无效模型、无法打开存储、协议异常或进程退出均明确报告，不使用模拟模型或替代 provider 兜底，不自动重放初始请求。

## Testing Decisions

### 主要验收边界

- 优先使用现有浏览器验收设施驱动真实交付页面，经公开 HTTP 与事件流访问真实后端，再连接实际 CLI 和 durable 存储。尽量在这一个高层边界覆盖用户行为，不为每个内部模块各建一套模拟协议。
- Windows 进程树退出需要独立操作系统观察，作为上述验收的补充，而不是另一个业务入口。强杀后端前取得本轮进程句柄，以句柄退出事实验证 Node 和工具后代均结束；不得只检查 PID 查询、按钮文字或目录可删除。
- 现有 Chat Resume 并发验收采用独立 HTTP 调用占用启动、浏览器观察权威拒绝并核对外部启动记录的方式，可复用此模式验证单写者。现有 Resume 超时验收保留部分启动事实并拒绝显示成功，可复用其错误反馈原则，但不复用 connect-bot 成功条件。
- 使用现有 Task 发起、历史记录和 SSE 测试设施作为先例。需要故障注入时优先放在子进程协议或模型传输边界，不增加产品测试专用 API。

### 行为覆盖

1. Task 中选择 pi-durable 并保存预设，从页面发起后进入新 tab；真实 CLI 接收正确 zone、模型、思考级别和初始指示。证明未调用 herdr-app，也未依赖 connect-bot。
2. 不兼容的 Suite、扩展选择和 Skill 既不能通过页面启用，也不能绕过页面通过公开接口生效。原有 agent 的对应能力保持原行为。
3. 两个 Chat 并行执行、切换 tabs、分别编辑草稿并发送，消息、事件、中止和释放均不串 Chat。后台完成和失败提示对应正确 tab。
4. 刷新、断开事件流后重连、关闭页面再打开，不新建活动进程、不重发输入；已保存的消息及工具终态可以恢复展示。
5. 对正在执行的工作调用中止，观察原生 abort 完成、排队输入撤回和进程保留；随后发送新消息可成功。不把取消外部副作用列为预期。
6. 释放目标 Chat 时，Node 和实际工具后代全部退出，其他 Chat 继续运行，数据目录仍保留。退出未确认或失败时保留 tab、错误与占用。
7. 全部释放后为空工作区；从历史 Resume 后保持原 Chat 身份、正文和实际发起选项，不重复初始指示。已打开 Chat 的重复 Resume 只聚焦；并发 Resume 不产生两个写入者。
8. 保存一段真实 durable 对话后强杀后端，确认 Node 与工具后代退出。重新启动后端并显式 Resume，从持久状态继续对话；区分已完成输入、未完成工作及已 abort 的工作。
9. 对启动前绑定失败进行受控故障验证，确认不留下可运行的孤儿 Node。运行期间后端被强杀的行为使用真实 Windows Job，不用替身清理器代替。
10. read、write、edit、bash 分别显示所需摘要；相同 basename 的不同路径可区分；多行和长命令不会撑坏页面；写入正文、替换明细和返回内容不出现。
11. 验证 pending、running、done 以及可构造的 waiting、sleeping 状态原样展示。错误结果不因 done 显示成功；重新加载历史不重复工具行。受控视图夹具只能证明渲染，不能冒充真实工具执行。
12. 配置的 Node、auth 文件和数据根确实被使用。缺文件、不可写目录、缺凭据、认证刷新失败、无效模型和协议故障均可见，且不会退回模拟模型。
13. 同一提交请求重传与回执丢失不会追加重复用户输入；未确认状态不触发自动新身份重发。旧实例迟到事件不能污染恢复后的实例。
14. 回归现有 herdr Chat 的发起、历史和 Resume，不放宽其 connect-bot 资格要求，也不向旧入口重复列出 durable Chat。

### 证据与授权

- 测试只断言用户可见结果、持久事实和实际运行边界，不断言内部函数调用次数、源代码文本或偶然 DOM 结构。
- 控制 provider 可用于快速、确定的工具状态、重连和故障验证；必须标明它不能证明真实模型行为或本机认证成功。
- 真实模型与用户 auth 文件的读取、刷新和外网请求需在实施验收时获得相应授权。认证并发与失败测试使用独占测试凭据，不修改用户常用 auth。
- 仅操作本轮所属进程、数据库和工作目录。先确认所有所属进程退出，再清理夹具。
- 本规格只记录测试决策，不声明这些产品验收已经运行。Windows 生命周期原型的结论见 Further Notes。

## Out of Scope

- Linux 和其他非 Windows 平台的实现与验收。
- connect-bot 在线管理、chief、workflow、scheduler 或 Trigger 对裸连 Chat 的集成。
- Pi Suite、可选扩展、Skill、MCP、LSP、DAP 适配，以及完整 Pi 配置兼容。
- 工具返回内容、文件 diff、工具详情卡片、人工审批、权限沙箱或外部副作用回滚。
- fork、子代理树、任务图、分屏、拖拽排序、独立窗口、单独关闭 tab 操作。
- 常驻 Node 服务、worker 池、自动重启、后端启动时自动恢复运行、自动重发初始消息。
- 网页登录、凭据管理界面、认证文件复制或多租户认证隔离。
- 多种存储格式选择、存储根目录自动迁移、旧 Pi 会话导入、历史删除功能。
- 任意外部工具恰好执行一次保证，以及强杀后流式内容零丢失保证。

## Further Notes

### Contract 审批

用户已在 to-contract 中依次确认 seam、约束方向和 Rapid iteration 验收模式。原先暂定的导航与显式 Resume 行为已确认；完整承诺与真实模型人工验收分工见 [approved contract](contract.md)。

本次确认还明确了认证保密承诺只约束集成处理，不提供任意工具内容的安全隔离；原工作目录不可用时拒绝 Resume，不静默选取替代目录。

### 已有调查与原型证据

- 本地 pi-durable 提供 Harness、显式存储路径、watch、abort 和恢复 API，但未提供本规格所需的完整交互 CLI。JSON 输出案例可作为协议参考，不能原样交付。
- 独立 Rust 原型启动 Node 及 Node 后代后强杀 Rust。普通 spawn 下两者存活；将父进程加入启用 KILL_ON_JOB_CLOSE 的 Job 后，两者均退出。观察使用预先取得的 Windows 进程句柄；实验进程和临时产物已清理。
- 该原型证明机制可行，不替代每 Chat 一个 Job、挂起后绑定、单 Chat 释放和实际产品强杀路径的验收。
- durable 流式进度存在延迟持久化窗口，文档默认约一秒。直接强杀可能丢失该窗口内的片段，已落盘状态才是恢复依据。外部工具执行与结果落盘之间也可能存在恢复风险。
- 采用 Laziness Protocol 的具体取舍是复用 Task 与 Chat 概念、每 Chat 一个按需进程、固定 SQLite 和四个工具，并将展示限制为单行摘要。

### Linux 未适配与建议

Windows Job Object 不是跨平台 API。后续 Linux 可评估 systemd service 与 cgroup，使用 KillMode=control-group 和 KillSignal=SIGKILL 管理服务终止，不等待优雅停止。需实测主进程被强杀后的清理，以及单 Chat 的隔离释放；整个服务的 cgroup 不能单独满足后者。

PR_SET_PDEATHSIG(SIGKILL) 可约束配置过的直接子进程，但 fork 后代不继承该设置，不能覆盖所有工具后代。还需处理父进程先死亡的竞态、创建线程退出和凭据变化导致设置清除的语义。首版不得以此宣称 Linux 完整兼容。

参考：

- [Linux PR_SET_PDEATHSIG](https://man7.org/linux/man-pages/man2/PR_SET_PDEATHSIG.2const.html)
- [systemd.kill](https://www.freedesktop.org/software/systemd/man/latest/systemd.kill.html)
- [Chat 身份与接入资格 ADR](../../docs/adr/0021-chat-identity-and-connection-authority.md)
- [Suite 单一宿主 ADR](../../docs/adr/0020-single-harness-suite-types.md)
- [本项目测试规则](../../docs/agents/testing.md)
