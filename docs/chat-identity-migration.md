# Session 身份、fork 分组与接入资格改造清单

> 本页的 JSON 转换仅用于旧版身份格式。当前运行时只使用 SQLite；保留旧历史时，请按[普通 Chat 历史迁入 SQLite](usage.md#普通-chat-历史迁入-sqlite)单独导入。

## 当前目标与状态

当前目标采用 [ADR 0022](adr/0022-session-identity-and-fork-groups.md)，已接受但尚未实现。session 承担原生身份和运行目标，Chat 承担持久分组及业务角色归属，本次接入凭据控制执行资格。重连复用记录，fork 按真实来源归组；统一在 `input` 入口等待初始化、接入和角色上下文就绪。

当前状态仅为设计接受，功能实施、真实迁移和部署尚未完成。pi-durable 的代码、历史格式、独立数据目录和占用规则不变。下方 ADR 0021 的原实施记录仅供追溯，旧运行账本重置流程不能用于本次升级。

## 本次实施范围

按下列依赖顺序完成跨仓切换，不部署不兼容的中间版本。

1. **数据与接口契约。** 定义独立 session 记录、可缺省的分组归属和 Chat 元数据；原生身份使用 agent 类型与 session ID，角色账本继续引用 Chat。运行操作和迟到请求校验同时覆盖具体 session 与本次资格，不机械替换所有 `chatId`。
2. **框架与原生适配。** pi-pidgin 统一每次进入 session 的只读初始化、退出清理、有限重试和总超时规则。同步迁移所有受影响扩展，不保留 connect-bot 专用的另一套初始化。Pi 当前未落盘会话补充可信内存身份取证，不改 `forkSource` 的三种结果语义。
3. **接入与角色就绪。** connect-bot 保留业务写入职责，身份切换先释放再申请；herdr-bot 原子检查所有接入的 session 独占，且只对注册业务工具的会话检查 Chat 业务独占。普通登记不授予 Chat 角色。发起选项和预期角色先由可信启动关联保存，分组及资格确认后建立业务关联，不在只读初始化重试中重复登记。
4. **输入与调用方。** 框架在 `input` 入口按已注册工具确定要求；业务会话等待完整资格和角色就绪，普通会话不因停服或登记传输失败阻断对话。业务就绪失败、超时和身份切换明确拒绝旧输入。同步 chief、manager、node、报告、发起与恢复消费者。重连和 fork 不重放初始任务或 Skill，管理命令不被就绪等待阻塞。
5. **历史与页面。** 普通历史文件分别保存 Chat 自身的标题、agent、工作目录和发起配置，以及 session 各自的原生事实。分组列表直接读取 Chat 信息，不从根或其他成员临时拼接；逐条操作仍明确选择 session，不把组级配置当成每个分支的发起事实。未分组记录单独展示，新分支不覆盖已有分组信息。
6. **迁移与发布。** 先备份普通历史，按新规则转换并验证重复执行、写入失败和引用保留，再安排匹配版本切换。正式数据操作与部署需要另行授权。

主要涉及 herdr-bot 的 `backend/src/chats/`、`backend/src/sessions/`、发起关联、角色授权及 `frontend/src/chats/`、相关 controllers；pi-pidgin 的 framework 生命周期、OMP/Pi adapter、connect-bot、workflow-chat 及其他受初始化契约影响的扩展。路径和调用方以实施时的引用追踪为准。

## 本次验收要求

以下均为目标验收项，不代表现有探针或旧测试已经证明新产品行为。

- [ ] 同一 session 首次登记、断开重连、换进程恢复均只有一条历史记录；已知归属优先于冲突来源。
- [ ] 根会话自身建组；多级 fork 的中间会话未接入时仍可追溯已知组；同根并发建组得到相同分组。
- [ ] `unknown`、不可读来源及循环不伪造根、不建临时组；以后可在有界初始化和明确重试中补全。已有归属不自动合并。
- [ ] fork、`/new`、切换无关历史分别依据来源解析归属，不能把刚离开的 session 当成来源。
- [ ] 同原生 session 的并发登记最多一个成功；不同普通 session 可同 Chat 并存，只有业务接入彼此受 Chat 独占约束。fork 不抢占已有业务资格。
- [ ] 离线保留禁止业务且保留占用；有效心跳恢复、超时清除、主动关闭、注销回执丢失和后端重启遵守凭据失效边界。
- [ ] 只有业务接入可取得同组现有角色；普通凭据、分组归属和模型自报不能取得 chief/Run 权限。旧 token、迟到审批、报告和注销不能污染其他登记。
- [ ] 每次进入按统一规则初始化，A → B → A、同身份树内跳转、初始化失败、次数耗尽、总超时和迟到结果分别验证；资源清理后再进入仍可工作。
- [ ] `initialize` 重试不重放登记写入，失败扩展的重试不重复已成功扩展；跨扩展等待不丢失初始角色上下文。
- [ ] 业务会话的 `input` 在就绪前不触发模型请求或该输入引发的自动压缩；普通会话在 server 不可用时仍可对话。业务就绪超时使用原生拒绝结果，不能仅抛异常。明确重试后可正常执行，关闭命令始终可用。
- [ ] 首次发起未就绪不提交业务输入；fork、恢复和重连不重放初始提示词、Skill 或已执行动作。
- [ ] 历史页面按组展示、操作明确选择 session、缺省分组独立显示；Chat 与 session 元数据互不覆盖。
- [ ] 迁移保留非重复记录和 Chat 业务引用；较新重复项胜出、同时间确定性选择、重复执行与写入失败分别验证。pi-durable 数据不在迁移输入范围。

原生验证继续使用独占进程、目录和数值回环受控 provider，遵循[测试指引](agents/testing.md)。测试应观察实际请求、原生身份、持久记录和进程退出，不把事件计数或接口形状当成端到端通过。各修改单元选择自身及直接调用方的定向测试，不以整个测试套件替代具体边界验证。

`input` 是本次选定的统一等待边界。不继续探索或承诺覆盖所有未经该入口的内部请求；验收报告必须保留这个限制。

## 本次历史迁移规则

- 迁移只处理普通历史文件，保留原始备份，不操作 pi-durable 目录和原生对话文件。
- 以 `(agent 类型, sessionId)` 去重，保留 `first_recorded_at` 较晚的整条记录及所属 Chat；相同时保留文件中先出现者。
- 保留不重复的 session、原有 Chat ID、备忘及业务引用。允许舍弃落选重复项中的冲突数据，不做字段级拼接或整个 Chat 的权限合并。
- 旧分组不重新按 fork 关系整理，旧 Run、chief 和报告账本不按 ADR 0021 的旧流程重置。
- 旧 Chat 配置不作为每个分支独立确认的发起事实；保留可追溯来源，无可靠事实可留空。
- 迁移应能重复执行，失败不能部分替换历史。操作入口见下节。

## 离线迁移命令

从部署配置确认 `sessions.history_file` 解析后的普通历史绝对路径，使用符合 `herdr-bot.toml` 基准的 Node.js 在仓库根执行。不要将裸连 Chat 的目录、原生会话文件或业务账本作为输入，也不要把备份放入这些数据目录。命令不猜测部署路径。

可先打印计划，确认是否需要转换及转换后的 Chat、session 数量。不创建备份或改写文件：

```powershell
node scripts/migrate-chat-identity.mjs --history 'C:/deployment/data/history.json'
```

**实际转换仅限维护窗口。** 停止后端及其他所有普通历史写入方，并保持停止直到迁移、校验和版本切换完成。`--confirm-stopped` 只是操作者声明，不扫描或停止进程；原子替换不是在线迁移。备份目录的父目录须存在，目录本身在首次转换时须不存在：

```powershell
node scripts/migrate-chat-identity.mjs --history 'C:/deployment/data/history.json' --apply --confirm-stopped --backup-directory 'C:/backups/ordinary-history-v1'
```

成功后输出 `migrated`。备份目录的 `history.json` 保留输入的原始字节；普通历史改为独立保存 session 和 Chat 分组的版本化目录。按 agent 类型和 session ID 去重，以首次收录时间较晚的整条记录和归属为准，同时间取文件中首条。Chat ID、备忘、非重复记录及现有业务引用保留；即使某个 Chat 的记录全部因去重落选，也保留该 Chat。旧组级标题及其他信息按原 Chat ID 一次性写入 Chat 的正式字段；不保留旧数据专用字段或运行时适配分支，也不改变 session 的原生事实和实际操作目标。Run、chief、委派、报告、裸连 Chat 数据及原生文件均不读取或改写。

已完成的新格式再次执行为 `unchanged`，不会创建或覆盖备份；新增合法记录后也无需再迁移。混合格式、未知版本和损坏文件会明确拒绝，不尝试修复。写入或替换失败时，保持写入方停止，保留当前历史和已完成的备份，根据错误核对文件，不删除现有备份。若需回退版本，在确认没有后续写入并留存当前文件后，使用备份的 `history.json` 恢复普通历史；不恢复或重置业务账本。

### 统一 Chat 信息

同一迁移命令也整理已迁移的版本化历史，无需单独的元数据恢复命令。Chat 单独保存首次发起时确认的标题。已有分组标题保持不变；缺少标题时，历史列表优先采用最早收录的有效发起名称，不把原生会话的自动标题保存为 Chat 名称。已有版本化目录无需为名称显示重新迁移。

离线整理将先前保存的 `legacyMetadata` 展开到正式字段并删除该字段；旧 `sessionName` 转为 Chat 的 `title`。离线整理不从成员补写分组标题。缺少的 agent 类型和工作目录从同一条代表记录取得：优先选已有根对应的 session，否则选首次收录时间最早的成员，同时间按文件顺序选取。没有可信值就留空；不拼接不同分支，不补造根，不把 Chat 的名称或发起配置写入 session。

先用上面的预览命令检查计划，再在停服维护窗口使用 `--apply --confirm-stopped` 和一个新的备份目录执行。当前历史的原始字节会先备份；整理完成后重新运行返回 `unchanged`，文件字节不变。旧元数据与已存在的正式字段冲突时拒绝迁移，不静默覆盖。仍使用旧身份结构的历史必须先离线迁移。已使用统一结构的历史无需为展示位置单独运行命令：服务启动时会移除历史中的 Workspace 选择及旧展示位置，保留其他信息。

仅在所有协议参与方有匹配版本时切换。以上命令和定向测试不授权实际迁移或部署。

## 历史方案说明

以下全部内容保留 ADR 0021 的原计划和旧实现记录，不是本次待实施契约或执行授权。


目标是让 OMP 回退编辑后的原生会话仍归入同一个 Chat，并允许用户明确选择会话记录进行 Resume 或 Retro。Chat 业务身份采用 `chat_id`，接入资格采用现有登记表中的不可变 token；不增加进程管理系统。

P1 与 P2 的功能代码已实现。下方保留原始实施、验收与发布清单，不用源码完成替代未运行的验收；本轮检查结果见末尾。正式部署和真实数据重置未执行。产品决策见 [ADR 0021](adr/0021-chat-identity-and-connection-authority.md)，术语见 [GLOSSARY.md](../GLOSSARY.md)。原始清单与本轮实际证据分开记录，未执行项不冒报完成。

## 交付顺序与依赖

下列 P1–P3 是工作包编号，不是已创建的 PR。

| 工作包 | 依赖 | 范围 | 可检查结果 |
| --- | --- | --- | --- |
| P1 协议与迁移设计 | 已接受 ADR | herdr-bot、toolkit 的数据和接口契约，迁移与重置清单 | 每项身份用途及接入状态均有唯一含义 |
| P2 跨仓完整切换 | P1 | 后端、页面、toolkit 调用方及定向测试 | 回退、恢复、权限撤销端到端工作 |
| P3 原生验收与升级切换 | P2 | tester 场景、使用文档、受控迁移及部署步骤 | 真实 OMP/Pi 与宿主路径通过，旧数据按计划处理 |

依赖顺序为 P1 → P2 → P3。P2 的后端、页面和 toolkit 可在契约确定后并行开发，但必须作为匹配版本整体验证与交付，不部署接口不兼容的中间状态，不保留旧身份协议兼容层。P2 和 P3 涉及交互行为，合并或发布前需要用户审阅实际演示；本清单不是合并或部署授权。

## P1 协议与迁移设计

- [ ] 以现有源码核对以下定位路径；重构后的路径以现场为准，不按文档中的旧行号修改。
- [ ] 定义 Chat、原生会话记录、当前登记三种数据形状。`chat_id` 是业务键；原生 ID 和文件路径是恢复证据；token 只在本次接入有效。
- [ ] 明确现有字段中哪些迁移、哪些保留，禁止全局将 `session_id` 文本替换为 `chat_id`。
- [ ] 定义首次外部接入、可信发起、历史 Resume 三条接入引导路径。普通接入创建新 Chat；发起和 Resume 只接受本次可信启动关联，不能仅凭任意历史 `chat_id` 领取 token。
- [ ] 定义 token 的传输位置、随机生成、隐去日志、在线验证和原子登记规则；token 不进入模型工具参数、提示词、历史文件、页面和 SSE。
- [ ] 规定重复请求及响应丢失的处理。不能因未收到成功响应就覆盖已登记 token、泄露已有 token 或自动重复启动。优先报告未确认结果，不增加无边界自动重试。
- [ ] 将历史 Resume 请求拆为 Chat 归属与具体原生记录选择，后端验证记录确属该 Chat。Retro 使用同样的显式记录选择，但另行发起 Chat。
- [ ] 列明旧 chat-history 的迁移格式、重复执行保护、失败行为及备份恢复路径。重复运行不得重新生成已经分配的 Chat ID。
- [ ] 找出旧 Run、chief 身份、委派、报告、接收确认的实际持久化文件，列出精确重置范围。不得以清空整个数据目录替代。
- [ ] 核对持久化业务引用是否还有上述范围之外的消费者；保留数据须同步改引用，重置数据须明确列入清单。

### P1 验证

- [ ] 静态契约走查覆盖全部入口、状态、错误与字段，不把声明存在视为行为已经实现。
- [ ] 迁移设计用独占小样本验证旧条目保留、重复执行及写入失败不损坏原记录；实施时再编写工具并运行，不在本轮操作真实数据。
- [ ] 本阶段无新运行交互，不要求伪造 live 或性能结果；其运行证据依赖 P2、P3。

## P2 后端与调用方完整切换

### A. Chat 历史和业务关联

主要范围为 `backend/src/chats/`、`backend/src/chief.rs`、`backend/src/chief_reports.rs`、`backend/src/runs/`、`backend/src/runs.rs` 及由引用追踪找到的委派、报告存储和 DTO。

- [ ] 发起分配 Chat ID，Resume 沿用原 ID，外部新接入创建独立 Chat。
- [ ] Chat 下保存主会话的多条原生记录，去重，不根据父子关系或标题自动合并；同一原生会话可属于不同 Chat。
- [ ] 备忘、来源 Task、chief 权威、委派、Run 管理者和节点执行归属改用 Chat ID。
- [ ] 保留 claim、execution、report 等独立业务身份，不能因 Chat 身份统一而删除撤销或执行隔离检查。
- [ ] 原生 ID、文件头核验、文件路径和 agent 类型继续服务精确恢复；历史文件不因迁移被改写。
- [ ] 实现 P1 定义的 chat-history 迁移和旧运行数据重置入口，未执行升级操作前不得修改用户数据。

### B. 登记、接入资格和状态

主要范围为 `backend/src/sessions/`、agent 请求入口及其授权公共边界、`backend/src/shutdown/`、相关 controllers。

- [ ] 复用现有登记 map，以 Chat 身份归组，保存当前原生身份及本次 token；不新增持久化进程账本。
- [ ] 原子登记；已有登记不能被缺失或错误 token 覆盖，拒绝请求不刷新存活时间。
- [ ] 心跳、状态、原生身份切换、注销与全部 agent 业务请求核对当前 token；首次可信接入有独立引导边界。
- [ ] 在线时先校验接入，再校验业务权限。离线保留期拒绝业务操作，仅匹配 token 的心跳可以恢复在线。
- [ ] 有效注销、过期清除和后端重启撤销资格。旧请求不得移除、刷新或接管后来登记的同一 Chat。
- [ ] 原生切换保留当前登记和接入资格，追加历史；只用 agent 上报的新事实，不能以展示脚本伪造成功。
- [ ] 明确业务请求在实际提交点的授权检查。被撤销前已提交的副作用不承诺回滚；旧会话尚未提交的审批、请求不能因 Chat ID 相同被重放。
- [ ] SSE、列表选择和关机监听改用 Chat 归属，沿用既有在线、离线保留和删除语义；token 永不公开。

### C. 发起与 Resume

主要范围为 `backend/src/chats/startup.rs`、`backend/src/chats/resume.rs`、`backend/src/herdr/launch.rs`、`backend/src/herdr/identity.rs` 和启动环境装配。

- [ ] connect-bot 成为 herdr-bot 发起、Resume 的固定必需集成，覆盖 OMP/Pi 和 TUI/App；来源 Task 缺失或 Suite 降级也不能漏载或重复加载。
- [ ] 启动时安全传递 Chat 归属和本次启动关联，不将接入 token 写入原生提示词或持久会话。
- [ ] 目标 Chat 在线或仍在离线保留期时拒绝 Resume，不自动杀进程、不自动替换目标、不再定位已有终端并冒充恢复成功。
- [ ] 沿用并校准 Resume 并发保护，覆盖检查登记到接入确认的空窗；失败或未确认结果不得自动再次启动。
- [ ] 选定原生记录、实际加载身份、受管登记分别确认。启动成功但接入未确认时明确显示部分结果。
- [ ] 登记已清除后不核实旧进程是否仍存活；旧进程无法凭旧 token 继续操作。

### D. Toolkit 集成

主要范围位于 `my-agent-toolkit`：

- `extensions/connect-bot/harnesses/omp-assembly.ts` 及对应 Pi 装配。
- `extensions/connect-bot/shared-logic/panel/registration.ts` 及接入、状态、HTTP 调用路径。
- `adapters/omp/native/extensibility/extensions/lifecycle.ts`、`session-facts.ts` 及对应 Pi 事件桥接。
- `extensions/workflow-chat/common/requests.ts`、chief、manager、node 和报告调用方。

- [ ] 建立扩展内部共享的 Chat 接入上下文，供 connect-bot 与业务扩展读取；不能各自生成 Chat ID 或互相复制 token 状态。
- [ ] 接入结束后清除凭据；普通手动重连新建 Chat。明确的历史 Resume 接入沿用传入的 Chat ID。
- [ ] OMP 原生 `session_branch`、`session_switch` 不再直接终止 Chat 接入；上报新的主会话身份，不收录 subagent。
- [ ] 保留框架原生 Session 的语义和旧请求取消机制，不能把通用 owner/session 生命周期全局替换成 Chat 生命周期。
- [ ] workflow、chief 和报告请求在传输层携带接入凭据，未接入或离线时明确拒绝，不退回原生 ID 授权、不自动重新注册。
- [ ] 已接入时重复 connect 保持原登记。无效旧 token 不因后台轮询获得新资格。
- [ ] 主动 off 撤销接入并停用业务请求；手动重新接入的新 Chat 不继承旧 chief 或 Run 角色关联。

### E. 页面

主要范围为 `frontend/src/chats/`、`frontend/src/controllers/chatController.ts`、`frontend/src/sessions/`、workflow 和关机展示消费者。

- [ ] Chat 列表、备忘、chief 展示、Run 链接与 SSE 使用 Chat ID。
- [ ] 展示每个 Chat 的原生会话记录，以时间、标题和短 ID 帮助选择，不宣称顺序表示“正确的最新分支”。
- [ ] Resume、Retro 从具体记录发起；当前登记占用时解释阻止原因，包括离线保留期。
- [ ] 呈现接入未确认、失效资格等结果，不将终端出现或 HTTP 启动回执等同于完整成功。
- [ ] 原生记录缺失、损坏或身份不符时保留明确失败，不改选另一记录。

### P2 验证

- [ ] 按 [测试指引](agents/testing.md) 选择改动代码及调用方的定向后端目标、前端文件、toolkit 生命周期和 workflow 测试；一次修改结束后运行，不预设已迁移测试文件仍在原仓。
- [ ] 核对正常登记、重复 connect、原生切换、off/on、离线恢复、过期清除、后端重启及迟到旧请求的完整状态转换。
- [ ] 并发 Resume 和并发登记只产生一个成功接入；错误 token 不能读出当前 token、刷新状态或注销新登记。
- [ ] 正常接入的 chief、manager、node 请求通过其原有业务授权；相同 Chat ID 配旧 token 被拒绝；有效 token 不越过角色和 execution 隔离。
- [ ] 用独占后端和真实页面演示回退后单个 Chat 多条记录、明确选择 Resume/Retro、离线保留阻止恢复。
- [ ] 性能探针仅用小规模本地输入：比较修改前基线与修改后相同登记规模下的心跳和状态处理。新增资格校验不触发磁盘访问、不扫描全部历史；这些额外操作出现即不通过。记录耗时但不编造未测基线或任意延迟承诺。
- [ ] 用户审阅实际交互后再进入发布阶段。

## P3 原生验收与升级切换

验收工具归属 `herdr-bot-tester`；toolkit 的原生 dock 按其实际测试入口运行。先阅读对应测试规则，使用本轮独占进程、端口、配置和数据，不连接或关闭用户现有会话。

### 必须观察到的场景

- [ ] OMP 输出中断 → 回退编辑自己的消息 → 重新发送：原生 ID 改变、Chat ID 不变、接入不被注销、新记录持久化。
- [ ] 重复回退、Undo、`/new`、切换无关历史会话：接入内均归原 Chat，记录去重，不收录 subagent。
- [ ] 登记占用期间不能 Resume；主动 off 或登记清除后可选任一记录恢复，沿用 Chat ID、使用新 token。
- [ ] 离线保留期业务请求拒绝且 Resume 被阻止，有效心跳恢复在线；清除后旧 token 永不恢复资格。
- [ ] 同一进程 off 后手动 on 建立新 Chat；新 Chat 不获得旧 chief 或 Run 权限。
- [ ] 新旧实例携带同一 Chat ID 时，旧 token 的心跳、报告和注销都不能影响新实例。
- [ ] 后端重启丢弃旧登记和 token，不自动恢复旧运行资格；原生聊天文件和 Chat 历史不丢失。
- [ ] OMP/Pi、Herdr TUI/App 的发起和 Resume 都加载一次必需集成，环境降级不绕过接入要求。
- [ ] Resume/Retro 选中不同原生记录时，实际加载或分析的是选中记录，不能只验证页面标签。
- [ ] 关机监听使用安全关机壳验证，未授权实际关机。离线登记和仍在工作的 Chat 不能被错误视为完成。

### 升级步骤

- [ ] 更新 usage、workflow contract/runtime、相关测试指引；为 ADR 0004、0006、0014 添加新决策链接，保留历史语境。更新 toolkit 对应文档和契约。
- [ ] 枚举并备份本次迁移输入、引用与精确重置文件；生成迁移前后条目对应清单，不输出 token。
- [ ] 停止本次升级涉及的旧后端和旧受管实例，避免旧协议继续写入。未经额外授权不终止其他进程。
- [ ] 迁移 chat-history，每条一次性分配 Chat ID，原生记录、备忘和来源 Task 保留；不按名称、目录或 parentSession 合并。
- [ ] 按已核对清单重置旧 Run、chief、委派和报告运行历史。保留 Task、Map、Bot 定义、Chat 历史及原生文件。
- [ ] 同步切换后端、页面与 toolkit 匹配版本；旧协议明确拒绝，不留授权后门。
- [ ] 创建新 chief，验证角色调用、报告和接收确认；恢复一条迁移后的普通 Chat，观察新 token 和所选原生身份。
- [ ] 保留真实验收日志与迁移结果。失败时停止切换并使用明确备份恢复方案，不自动再次启动或修复原生文件。

### P3 证据与性能边界

- [ ] 单元和定向集成结果、真实页面/原生进程证据分别记录；受控 provider 仅证明机制，不声称模型自主完成业务。
- [ ] 以秒级小样本迁移探针核对重复执行、失败恢复和条目保留；每个输入只获得一个稳定 Chat ID。记录前后耗时，不在真实数据上反复试跑。
- [ ] 不新增周期性全历史扫描或进程扫描；心跳仍走现有登记路径。验收不得用全量慢基准替代定向探针。
- [ ] 发布演示和数据重置清单经用户审阅后执行正式切换。

## 实现与验证记录

2026-11-28 已完成 herdr-bot 后端、页面、toolkit 接入与角色调用方的源码切换，并更新验证项目的配对发起、历史恢复和接收证据处理。没有提交、部署、修改用户原生历史或执行真实数据重置。

实现采用三个独立概念：持久 Chat、原生会话记录、当前接入资格。运行占用复用现有登记表，没有新增进程扫描或持久化运行账本。托管发起通过既有启动关联核验目标；接入端首次认证心跳或状态上报证明已收到 token，后端才确认托管接入。默认发现与必需 connect-bot 并存，由 `HERDR_BOT_CONNECT_BOT_ENTRYPOINT` 选择唯一托管入口，避免 ambient manual 与显式 auto 重复装配。

### 已运行的检查

| 范围 | 命令或入口 | 本轮结果 |
| --- | --- | --- |
| 后端构建 | `cargo build --manifest-path backend/Cargo.toml --bins --example safe_shutdown_shell --example recovery_herdr_proxy` | 通过；后续诊断修正由 Resume 目标重编译并验证 |
| 登记、历史与状态 | 定向 `cargo test` 的 session、history、monitoring、shutdown、recovery、runtime_data 和 zone_integration 目标 | 身份相关失败修正后定向复验通过；配置窗口恢复使用认证心跳，不放宽 state 权限 |
| 创建与 Resume | chat_creation、chat_creation_detached，以及 chat_resume 系列与 history_workspace | 创建失败项复验通过；最终七个恢复目标共 55 项通过 |
| chief 与 Run | chief_authority、chief_entry、chief_delegation、workflow_start、workflow_dispatch，以及库内报告隔离测试 | 身份、授权、恢复、目标验证和报告相关失败项已修复并复验；广泛 workflow 目标仍有下述既有数据失败 |
| 前端 | `npm --prefix frontend run build`；定向 chats、sessions、shutdown、workflow 单测 | 构建通过，首轮 75 项通过；响应式布局修改后 historyRecords 单测再次通过 |
| 浏览器 | `npm --prefix frontend run test:browser -- chatRetro.spec.ts --grep 390px --workers=1` | 通过；真实页面选择两个原生记录，分别校验 Retro 和 Resume 请求，保留截图 |
| Toolkit 静态检查 | `bun run typecheck` | 最终通过，authoring 检查无诊断 |
| Toolkit 调用方 | connect-bot 与 workflow-chat 定向 Bun 测试，失败项按文件复验 | 接入、状态、角色、审批和请求身份相关失败均已修复；既有 Bot 格式失败见下文 |
| 真实后端互操作 | budget-regression、history-interop，以及 harness-exit-budget、panel-registration-lifecycle | 分别通过 8、2、1、3 项；使用当前构建安全壳的独占副本，避免 Windows 可执行文件锁冲突 |
| 原生 OMP/Pi | connect-bot-lifecycle 两项、session-ready 的 Pi 替换运行时一项、consumer-regression 两项、pi-native 取消一项 | 共六个选中场景通过；使用已安装宿主和受控本地 provider，不代表真实模型业务判断 |
| 离线迁移 | `node --test scripts/migrate-chat-identity.test.mjs` | 7 项通过，未对真实数据执行 apply |
| 验收器自身 | wire、paired-history、paired-task-launch、node-approval-report 的 Python 定向测试 | 通过；验证凭据转发不被改变、证据不保存 token、错误证据不能冒报成功 |

首轮真实后端互操作暴露了旧 `state.data.reason` 字段，发送端已移除，后端继续严格接受 `{value}`。测试清理改为每个文件显式注册，避免 Bun 缓存共享模块后遗漏后续文件的清理。没有增加重试或放宽凭据校验来让测试通过。

### 未通过或未执行的范围

- 广泛 `workflow_dispatch` 检查中的九个既有用例受缺失发布 Map、旧 `input_id` 格式或旧 group 预期影响。身份迁移相关的三个失败另行修复并定向通过，没有修改这些无关定义数据。
- Toolkit 的 `role-input-boundaries` 用例被旧 Bot 夹具的 `plan_guide` 字段阻断，尚未进入角色输入断言；未向产品增加旧格式兼容。
- 真实 Herdr TUI/App 配对发起和历史恢复入口尝试后，生成的旧配置含已退役 `suites.mcp_file`，后端在启动阶段拒绝。选中格失败，不能把原生独立 dock 或受控宿主测试算成这份配对矩阵通过。失败运行记录的 `cleanupErrors` 为空。
- `node scripts/check-workflow-docs.mjs` 仍报告已有缺失 Map 链接、历史 `.scratch` 依赖等问题；未修改无关历史文档来掩盖结果。
- 未测量完整性能基线、运行完整真实模型矩阵或实施发布。正式切换仍需用户审阅原生交互与精确数据重置清单。
- 后端授权边界做过独立上下文的静态审查，未发现具体问题；没有取得跨供应商独立审阅证据，也不将静态审查当成运行证明。

本机配对验收证据保留于 `C:/Users/hugos/AppData/Local/Temp/chat-identity-native.4wvMcS/`。页面截图位于 `frontend/test-results/chats-history-chatRetro-Re-ad00e-creates-a-new-Chat-at-390px/`。这些是本轮临时证据路径，不是跨机器的长期依赖。
