# Map Run 运行说明

用 **scheduler** 发起 Map，在 **Console** 的管理会话中查看执行。chief 和管理者使用 pi-durable，普通 Task 节点使用 Pi 或 OMP。脚本由 Bun 执行。定义格式和迁移步骤见 [scheduler 参考](scheduler.md)。

## 发起与观察

1. 选中 Map 后点 **检查**，按调用链和形参修正错误。警告不阻止发起。定义检查不读取业务正文，也不保证文件在派发时仍然可读。
2. 点 **发起 Map**，核对管理者 Task、管理者 Dock 和已带入的默认值。按公开输入名提供文本或文件，填齐必需参数。「本次要求」可选。
3. 点 **下一步** 校验并核对预览，确认无误后点 **确认发起**。检查、预检和预览均不创建 Run、Agent 或材料。正式接受前，系统重新检查本次实际采用的定义、参数和环境。若有准备后修改的副本，以该副本为准。
4. 批准后，在 Console 打开管理会话的 **执行详情**。核对派发的实际输入、最新报告、批准、候选成果和最终交付。通过会话树查看子 Map。业务脚本退出、Agent 空闲和管理者收到报告都不代表节点已完成。

通过 [Trigger](usage.md#trigger-发起-map-run) 或 [chief](usage.md#chief-按-bot-委派-map-run) 发起时也使用目标 Map 的公开形参。已有调用恢复时沿用冻结定义和本次尝试，不以最新定义重算历史。尚未开始的子调用在实际调用时再次检查其采用的定义。

### GitHub 仓库探索启动输入

[GitHub 仓库拉取与探索](../workflow-maps/github-repository-exploration.json) 有两个必需的文本输入。把探索方向和限制写在「本次要求」。例如，发送以下内容到 `POST /api/scheduler/maps/github-repository-exploration.json/launch-preview`。请先核对本机的管理者 Task 和 Dock：

```json
{
  "managerTaskId": "task-18ee08eb121a3bd4-0",
  "dock": "default/bot-playground",
  "userInput": "说明仓库的启动入口，不修改源码。",
  "parameters": {
    "github_url": "https://github.com/hugosol/pi-argonauts",
    "parent_directory": "D:/work"
  }
}
```

填写仓库根地址，不附带查询、片段或子路径。父目录须为服务器已有、可写的 Windows 绝对目录。克隆目标不能已存在。脚本仍使用 SSH 做浅克隆，需准备 Git、SSH、认证和主机信任。登记成功后，结束节点从本地输入 `registered_dock` 的 JSON 文件读取 `dock_id`，在该目录打开探索会话。

独立调用 `github-clone.ts` 时，`context.inputs` 必须有且仅有 `github_url`、`parent_directory` 两个文件。每份文件只写对应的 UTF-8 原文，不加引号、JSON 包装或末尾换行。`context.outputRule` 只声明 `cloned_repository`。不得把两个值合成一个参数或请求文件。脚本宿主接口见[动态 TypeScript 脚本](usage.md#动态-typescript-脚本)。

## 公开接口与持久字段参考

| 入口 | 用途 |
| --- | --- |
| `POST /api/scheduler/maps/{name}/check` | 不传启动参数。读取当前定义和子 Map，返回 `{valid,issues}`。见[诊断目录](scheduler.md#保存与校验边界)。 |
| `POST /api/scheduler/maps/{name}/preflight` | 校验 `managerTaskId`、`dock`、`userInput`，以及可选的 `fileInputs:[{id,path}]` 和 `parameters`。后者按公开名提供字符串。见[请求示例](scheduler.md#根-run-输入绑定)。 |
| `POST /api/scheduler/maps/{name}/launch-preview` | 接受同一组参数，取得 `previewId` 和待核对的内容。 |
| `POST /api/workflow/launches/{previewId}/commit` | 用户批准后提交 `{"approved":true}`。不要用静态检查通过代替授权。 |
| `GET /api/workflow/launches/{previewId}` | 查询原请求的结果。结果未知时不要重新提交。 |
| `POST /api/workflow/node/context`、`/approve`、`/report` | 由具备业务接入资格的节点工具提交，归属限当前执行。工具的 `can_complete` 对应 HTTP 的 `canComplete`。 |

Agent 只使用获准的接口。定义检查没有新增 Agent 专用工具。`/api/tools/scheduler/maps` 等定义查询仍限当前 chief。节点角色请求沿用有效 connect-argo 接入提供的 `x-argo-agent-id` 和授权凭据，正文 `agentId` 与身份一致。不从历史记录复制凭据或指定其他执行。管理者使用原生模块，不调用旧 manager HTTP 接口。

## 统一文件交接约定

一张 Map 的一次调用有一套独立的变量绑定。每个变量最多绑定一次。固定的是文件引用，不是内容版本。业务规定的原地修改只消费输入，不重报地址。要保留原稿，另存一份文件并报告新成果。`inputs` 不表示只读，`outputs` 不授予写权限。按实际授权选择无冲突的位置，写入后读回核对。系统不会预分配成果路径、扫描提示词、复制材料或推断读写冲突。

### 管理者输入准备

- 公开输入按名称提供。`file` 引用已有文件。`text` 把原文保存成 UTF-8 文件，同一调用内所有消费者使用同一地址。已提供的值优先于同模式默认值，空字符串生成空文件。未提供才使用默认值。非法值不能触发回退。
- 正式接受调用后才创建文本文件。位置在管理者 Dock 下的 `.manager-dock/.workflow/<Run ID>/`。嵌套调用使用独立位置。系统新建文件不覆盖已有材料，不把正文写进 `.data/workflow-runs/` 账本，不在脚本尝试目录按节点重复生成输入。默认文件按指定 Dock 解析，未指定时按管理者 Dock 解析。
- 必需输入尚缺时，管理者可先澄清需求并在授权范围内准备文件。用 `bind_input` 按公开输入名补交一个可读的本机文件。只允许当前调用的管理者操作，不能给内部变量赋值、清空、改绑或整批替换。已派发的节点不会追加该文件。
- 同次调用在输入、默认文件、补交和正式绑定成果时都要核对实际文件身份，包括本批文件和已有绑定。不同路径或硬链接可能指向同一文件，不可绑定给两个变量。内容相同的独立文件允许。不同调用可以传递同一文件。系统不监控文件后续变动，链接、重解析点和目录边界限制仍有效。

### 派发节点

先满足 `blocked_by`，再按节点的 `inputs` 解析文件。未绑定的可选输入会省略。缺少必需输入只阻止依赖它的节点。已提供但不可读的文件不能视为缺席。拒绝派发不会创建执行尝试。动态 Dock 的 `input_id` 引用[本地输入名](scheduler.md#动态执行-dock)，不是变量名。

派发成功时记录本次形参名和实际地址。节点按名称打开文件，不查运行记录或上游报告找材料。地址固定后，如果前一个节点在业务授权内修改了文件，后续读取看到修改后的内容。文件已删除或内容不符合业务要求时报告具体阻塞，不猜测替代路径。

Task 固定指示、整次调用的要求、节点 `input_message` 和文件地址分别提供。系统按节点的本地成果名和对应变量描述追加交接要求。不暴露变量表、生产者或接收方。没有描述时只列名称，没有输出时不要求提交文件。见[提示词信息归属](prompt-information-ownership.md)。

## 节点报告与独立通知

普通节点用 `report` 说明进展、阻塞或可交接的成果。`body` 写本次事实和限制。`can_complete` 是执行者的判断。可选 `outputs` 只提交约定的本地成果名和可读文件的本机绝对地址。例如要交付 `design` 和 `summary`，第一次报告为：

```json
{
  "body":"方案已写完，摘要尚未附上。",
  "can_complete":true,
  "outputs":[{"id":"design","path":"D:/work/plan.md"}]
}
```

回执中的 `received:["design"]` 表示本次接收项，`missing:["summary"]` 表示累计仍缺项。缺项不拒绝报告，两份文件都未正式绑定。可以只补缺项，也可同时更正方案地址：

```json
{
  "body":"补交摘要，并更正方案地址。",
  "can_complete":true,
  "outputs":[
    {"id":"summary","path":"D:/work/summary.md"},
    {"id":"design","path":"D:/work/plan-final.md"}
  ]
}
```

一次尝试内，只有可完成报告才累积候选。新地址替代同名候选，未提及的保留。`can_complete:false` 保存进展或阻塞，不增删或更换候选，并使最近报告不满足完成条件。未知名、同一报告内重名或非法地址会拒绝整次提交，不改变原候选。重复投递同一报告不重复生效。

`approve` 与报告分开。按节点模式自动批准，或由用户通过节点原生确认明确批准。人工确认没有倒计时。取消、切换原生会话或接入失效会结束本次等待，不会自动批准。更正候选不重置批准，批准不签署特定文件版本，也不等于业务保存授权。`collect` 只收通知，不绑定文件或派发工作。通知失败时先核对已保存报告，不要为重发通知重复业务操作。

## 显式交接完成与结束 Run

管理者必须显式提交完成依据。`complete` 要求当前尝试已批准，最新报告表示可完成，全部候选齐备、仍可读且无重复引用。系统一次性绑定整组文件并完成节点。上例最终绑定 `plan-final.md` 和 `summary.md`。无输出的普通节点不要求附件。失败不会部分绑定、关闭节点或放行依赖者。请原 Agent 补报后再确认。

已完成的尝试不能再改。恢复同一次尝试保留已收报告，新尝试不继承旧批准或候选，旧尝试的迟到报告不能影响新尝试。状态提交失败不撤销已经发生的业务写入。

所有普通节点完成后才能交给结束节点。结束节点如有，须成功发起并交给用户，不提交报告或初始化变量。管理者仍须显式 `finish`。系统按公开输出名取得已绑定文件并复核完整性和可读性，不接受管理者重选地址。缺项不发布部分结果。没有公开输出也要显式结束，交付空集合。

### 子流程交付与父层验收

父节点用输入形参名匹配子 Map 公开输入。子调用收到同一份文件，即使子输入模式是 `text`，也不把地址当原文再写一次。父子调用的变量各自独立。子 Map 在自己的 `finish` 交齐所有公开成果。父节点只选择所需的子集，也可不接收文件。选中项是候选，父管理者 `complete` 后才绑定。

若子 Map 在原文件上修改并原样交回，父级继续使用传入的变量，不把返回的同一文件分给另一变量。静态检查会沿多层公开接口查找可确定的重复引用。运行时才知道的文件身份在实际绑定时检查。

### 随附 Map 的交接

- [创建 Bot](../workflow-maps/create-bot-v2/materials.md) 接收两个必填文本参数 `target_type` 和 `target_ref`，交付 `created_bot` 身份 JSON 文件。
- [创建 Task](../workflow-maps/create-task-v2.json) 和[创建脚本类型 Task](../workflow-maps/create-task-script-type.json) 的内部变量 `target_type` 分别默认为 `task` 和 `script`。前者交付 `created_task`（Task ID），后者交付 `created_script`（脚本相对路径）。各自的身份文件只含 UTF-8 纯文本原值，不带末尾换行。父 Map 将同一变量传给子 Map 的 `target_ref`，并接收 `created_bot`。
- [创建 Map](../workflow-maps/plan_workflow.json) 的 `generate_map` 产生 `map`。`optimize_map` 经前置链取得 `outline`，原地修订 `map`，另交付 `handoff` 和 `created_map`。`finish` 按公开名交付身份文件，不执行生成的业务。见[阶段交接标准](../workflow-maps/plan_workflow/planning-deliverables.md#创建-map-的整图交接)。

## 无 Agent 的执行与报告表示契约

[脚本节点](usage.md#动态-typescript-脚本)通过本地形参取得文件，不创建 Agent。宿主确认 Bun 正常退出、结果成功、所有约定成果名称齐全且文件可读后，代为报告并记录批准。成功结果仍是候选。脚本异常、缺交或地址无效都不能完成节点。宿主不会模拟 Agent 补报或自动重跑。

### 结构化失败与实际效果

通用脚本可返回 `failure` 诊断，不要求采用业务专用结构。发布的创建与保存脚本返回 `{stage,code,message,effects}`，字段和枚举见 [JSON Schema](contracts/script-bots.schema.json)，业务判据见[共同业务材料](business-materials.md)。`effects` 区分写入、完整读回和材料各自的成功、失败、未尝试或未知；已分配材料地址不等于已登记输出。unknown 不能解释成未写入，后续读回或材料失败不会撤销已有写入。旧 baseline 即便正文相同也不能代替当前 revision；不要自动刷新基线、重跑或回滚。

## 故障处理速查：先看现场，再向管理者表达意图

| 反馈 | 处理 |
| --- | --- |
| `input-undeclared`、`input-already-bound` | 核对当前调用的公开名和已有绑定，不要改绑。 |
| `input-not-bound`、`file-unreadable` | 补齐未绑定的必需输入，或核实已提供的原文件和权限。 |
| `file-binding-conflict` | 核对两项来源。原地修改复用一个变量，保留不同版本才另存。 |
| `report-output-unknown`、`report-output-duplicate` | 按提示的本地成果名更正整份报告，避免同报重名。 |
| `node-outputs-incomplete` | 查看 `missing`，请本次执行者补交。已接收的其他候选仍在。 |
| `map-outputs-incomplete` | 核对每个公开输出的来源和节点完成事实，不要手填替代地址。 |
| `missing-output` | 脚本未交齐成果。核实真实文件和已发生的业务效果，再决定处置。 |

## 历史参考：旧版 workflow

以下内容只用于解释退役的三文件账本、旧角色和验收记录。旧 `manager-chat`、`/api/workflow/runs*` 和 `/api/workflow/manager/*` 不是当前操作入口。不得用旧规则修改、重放或启动历史调用。当前协议以上文为准。

<details>
<summary>旧版执行记录与角色操作（已退役）</summary>

## 无 Agent 的执行与报告表示契约

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

本节细化 [ADR 0019](../../docs/adr/0019-rust-script-bots.md)。用户维护的 TypeScript 脚本由已有 Bun 执行；两个发布实现为 `create-blank-bot.ts`、`save-bot-guides.ts`，业务规则不再编入 Rust。manager dispatch 保存独立 execution 后返回，后台执行并自动保存报告、尝试一次通知。V1 创建消费 request／可选 materials；V1 保存仅消费 baseline 与 when_text／description_text／input_rule_text／output_rule_text，不消费各字段 handoff 或人类批准凭据；各自输出 baseline 或 saved 及事实 handoff。完整协议见[共同业务材料](business-materials.md#创建分支-v1可校验表示与空白创建)。通用脚本只需返回状态和可选 outputs。编写与宿主操作见[动态脚本使用说明](usage.md#动态-typescript-脚本)。不创建 Agent、自动 complete 或派发下游；Run 持久化和显式管理流程保持不变。

### execution 与节点交接分别表达

- 脚本 execution 在原 `nodes[nodeId].execution` 位置使用 `kind: "typescript"` 和 `script` 相对路径。`id` 仍是真实独立执行 ID，归属由所在 Run／node 确定；保留冻结的 `dock`（真实本机绝对目录）、`inputRule`、`outputRule`、`inputs: [{id,path}]`、`autoApproved: true`、`approved`、`approvalSource`、`autoClose: false`。**不出现** `taskId`、`harness`、`agent`、`childRunId`，不填空白或假身份。没有 Session、Tab 或 Agent 可供恢复、定位或关闭。
- `lifecycle` 只描述本次脚本工作：开始为 `{status:"running",startedAt:<Unix毫秒>}`；成功结束为 `{status:"succeeded",startedAt,endedAt}`；失败结束为 `{status:"failed",startedAt,endedAt,failure}`。时间为非负整数，结束时间不得早于开始。成功要求脚本明确返回 success、正常退出，且全部声明输出真实可读。宿主在成功校验后记录 `approved=true`、`approvalSource=auto`，并提交 `canComplete=true` 报告；脚本失败不批准且报告 false。脚本无 `approve` 工具，不伪造 Agent。报告保存与通知反馈独立于业务写入，不能把通知失败当作业务未写入。
- 外层 `NodeState.status` 仍只有 pending／running／failed／completed，`failure`、`completion`、`previousExecutions` 保持原语义和归属。`lifecycle.status` 结束不会更改 node 状态。典型可观察组合：`node.status=running + lifecycle=succeeded + 当前canComplete=true` 表示等待 manager complete；`running + failed + 当前canComplete=false` 表示失败已报告、等待 manager 决定 fail；manager fail 后为 `failed`，显式 retry 才创建新 execution。不得把 succeeded 画成节点已交接，或从失败直接自动 retry。
- 脚本结束后 recover 拒绝；没有 Agent 不制造恢复入口。retry 保留旧 execution 和报告，新 execution 不继承旧输出或完成资格。暂停不取消已开始工作，断连不撤销已接受工作；重启旧 Run 保持既有只读语义，不自动修复 `running`、补结束或重跑。

### 脚本日志尾部读取

`POST /api/workflow/manager/script-output` 接受且仅接受 `{"agentId":"共享接入上下文提供的管理者 Agent 身份"}`，复用 manager → 当前 Run 的归属校验，不接受调用者指定 Run／node／execution。返回 `{runId,observedAt,nodes}`；时间为 Unix 毫秒，每项为 `{nodeId,nodeName,executionId,status,lines,lastOutputAt}`，status 为脚本的 running／succeeded／failed，尚无输出时 lastOutputAt 为 null。只列当前 Run 同层的当前 TypeScript execution，不递归子 Map，不包含旧 execution。

后台持续读取普通 stdout 与 stderr，过滤 stdout 中的宿主协议，按接收顺序合并；独立管道不能保证原始跨管道写入顺序。尾部最多五个逻辑行，每行最多 512 字节，未换行片段也可见；处理跨块 UTF-8、CRLF 和终端控制序列。该预览不是完整日志、交付 outputs、报告或交接完成依据。静默不表示脚本停止，持续日志也不保证业务有进展。

读取不消费 collect 通知、不改状态，断开请求不取消脚本。尾部在后端内存中按 execution 隔离，retry 或 Run 结束后不再保留原有尾部，重启不恢复。GitHub 克隆进度可在预览中看到，原有失败诊断不由预览替代。

管理者应直接调用原生 `collect`，不要通过 eval 或 codemode 嵌套调用。接入配套 Toolkit 时，等待中的工具结果区按节点显示状态、最后输出时间和尾部；无输出明确标示。Pi 在 Suite only 下仍可直接调用。结束时，工具保留最后快照和原有业务结果；日志只进入界面 details，不进入模型可见正文。取消等待或读取失败时停止观察，保留并标记最后快照，不自动重连或取消脚本。再次 collect 时读取当前 execution 的尾部。

### 脚本在途工作、断连与暂停

派发被后端接受并保存 execution 后，业务由后端持有，不依赖派发 HTTP 连接继续存活。调用方断连不能撤销它；不要为取得结果再次 dispatch。通过原 Run 详情独立读取原 execution 的 lifecycle、报告与真实材料。脚本的文件读写不长期占用 Run 操作资格：业务仍在途时，同 Run 的合法 status 与 pause 可以完成；这不改变完整派发批次本身的串行规则。

pause 只拒绝新的 dispatch／retry，不取消已开始的脚本工作；原 execution 仍能真实写入、完整读回、登记输出并自动报告。resume 只恢复派发资格，不自动派发 pending node、不重跑已有 execution、不重新通知已报告结果。报告仍须由 manager 显式 complete，不能把暂停或恢复当作交接。

脚本独立进程不提供业务回滚或重启恢复；后端退出后须核实原执行和可能仍在运行的外部效果，不能假定所有派生进程均已结束。重启后旧 Run 为 `managed=false`，保留已保存的 execution／lifecycle、报告与文件；在途时保存的 `running` 不补写成失败或成功。不自动恢复、补报告、重发通知或重跑业务。旧 manager 的运行管理动作仍按既有 `403 manager-unassociated` 拒绝，不能通过 Run resume 或普通 Agent Resume 取得写入资格；历史名称 PATCH 是原有独立例外，不是接管接口。需另起工作时先核实原文件效果，再显式发起独立新 Run。

### 失败、显式重跑与旧执行隔离

脚本失败报告不是 manager 的 fail 动作：先读取 `lifecycle.failure`、报告正文及实际文件，区分已保存的定义、已读回的配置、已生成的部分材料与尚未完成的步骤。业务结束后 node 仍为 running；直接 retry 返回 `node-not-retryable`，false 报告也不能首次 complete。manager 核实效果后以非空 reason 显式 fail，才记录节点执行阶段失败；fail 不更改脚本 lifecycle、不取消业务，也不回滚已发生效果。重复 fail 保留首次原因。

随后须明确 `confirmed=true` 和非空 reason，原 retry 门禁（Run running、输入已准备、非派发失败）继续适用。缺确认／空依据返回 `retry-confirmation-required`；缺必填参数拒绝解析，不新增 execution 或业务效果。合法 retry 使用本 Run 的 Map 副本和本次可用的实际输入，创建独立 execution 和独占材料位置，`previousExecutions` 保留原 execution、manager failure、脚本结构化失败；旧文件与追加报告不删除。已创建的 Bot 不因材料失败变成“未保存”，不能靠重跑撤销它；修改请求须有对应授权，不能为求成功删除旧 Bot 或刷新旧 baseline。

脚本没有原 Agent：recover 返回 `node-not-recoverable`，不会启动新业务或转为待继续会话；Task／Map 有真实原 Agent 时仍按原 recover 规则处理。新执行从无报告、无 outputs 开始；旧 true 迟到仍归原 execution，不能成为当前 pendingReports 或 collect 待办。首次 complete 只看当前执行最后追加的报告，较早 true 后有 false 时仍拒绝；当前输出缺项不会从旧执行、其他 node 或其他 Run 补齐。同名输出 ID 在不同 execution 中可以对应不同真实文件，已派发消费者的地址不会随重跑改绑。

### 脚本报告已保存但通知失败

脚本没有等待通知回执的 Agent。管理者从详情或 status 读取已保存的报告，并按登记地址核对材料，再显式 complete。业务成功和通知失败可以同时成立；不为此重跑脚本、重新保存、重报或回滚。用 `workflow-report-delivery` 服务诊断按 Run、报告和目标 Agent 定位失败，解释见[节点报告与独立通知](../../docs#节点报告与独立通知)。

### 报告来源与兼容读取

脚本报告仍使用 `type:"report"`、`id`、`at`、`runId`、`nodeId`、`executionId`、`body`、`canComplete`、`outputs` 及真实 manager `to`。`from` 为 **null**，同时必需 `source:{kind:"typescript",script:"相对脚本路径.ts"}`；来源由后端凭真实 execution 生成，不能从 Session 查询、伪造或由外部调用者提交。`body` 为人类可读结果／错误／已发生效果说明，结构化失败保留在该 execution 的 `lifecycle.failure`。失败必须报告 false；成功 true 仍不自动 complete。输出只登记实际生成且完整读回成功的文件，ID 属于该 execution 冻结声明且单份唯一。

旧 Rust execution／报告按原 kind 与 rustScript 只读展示，不反写记录或保留执行分派。原 Task／Map execution 的既有无 `kind`、必需 `taskId`／`harness`、可空真实 `agent` 与可选 `childRunId` 继续读取，**不要求补写 `kind` 判别字段**；其报告继续读取既有真实 Agent `from`、没有 `source` 的格式，历史缺 canComplete 不补 true。新增脚本分支不能将所有旧记录误判为脚本，不能通过把身份字段普遍变可选来接受残缺 Task／Map 历史。脚本报告来源与 execution 类型／能力／归属不一致须拒绝，不授予当前执行完成资格。旧 Agent 报告仍按已保存的 `from` 读取，不因历史 execution／Agent 关联缺失或 Tab 字段不完整而使整个 Run 不可读；报告适用性仍严格按 node／execution ID 判断，新提交继续验证真实发送者。不得增加历史清理或第二份运行权威；本阶段不需要改动现有内部身份边界。

### 结构化失败与实际效果

通用脚本可返回 `failure` 诊断，不要求采用业务专用结构。发布的创建与保存脚本返回 `{stage,code,message,effects}`，字段和枚举见 [JSON Schema](contracts/script-bots.schema.json)，业务判据见[共同业务材料](business-materials.md)。`effects` 区分写入、完整读回和材料各自的成功、失败、未尝试或未知；已分配材料地址不等于已登记输出。unknown 不能解释成未写入，后续读回或材料失败不会撤销已有写入。旧 baseline 即便正文相同也不能代替当前 revision；不要自动刷新基线、重跑或回滚。

业务失败在已派发 execution 的 `lifecycle.failure` 和 false 报告中表达，不等于预检或 dispatch 拒绝。报告保存失败和通知失败另按报告协议解释。

## 流程标题

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

新 Run 在发起时冻结当前 Map 名称、从根到直接父级的名称路径和当前 Map 的 node 名称。根 Run 默认名称与管理者 Agent 名为 `[M]A`；嵌套为 `[S]B-A`、`[S]C-A/B`。普通及结束节点 Agent 使用 `节点名称-A/B/C`，脚本节点不创建 Agent。chief 委派的 Map 使用相同规则；委派独立 Agent 时，发起名称为 `[Task 名称] dock ID 末段 · Agent 显示编号`。

每个 Agent 的 Herdr Tab 与历史会话列表保存相同完整名称，不按固定字数裁短；显示空间不足时由各界面处理截断。名称仅供展示，不通过 `-` 或 `/` 解析身份。Map/node 后续改名不追溯改变该 Run 的命名来源；手动 Run 重命名仍可用，但不联动已有或后续 Agent 名称。旧 Run 缺少命名快照时保持原命名行为，不批量改写历史记录。

## 公开接口与持久字段参考

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

所有 agent 角色请求均携带 `x-argo-agent-id` 与 `Authorization: Bearer <token>`，正文中的 `agentId` 必须与头部一致。token 来自当前 connect-argo 登记，不是工具参数，不写入提示词、历史或日志。离线保留期暂停业务权限，仅匹配 token 的心跳可恢复在线。普通页面读取和页面操作不使用 agent token。角色工具使用 `/api/tools` 前缀。例如，当前 chief 通过 `GET /api/tools/scheduler/bots` 查询可委派的 Bot，不能用页面的查询入口代替。

以下是公开 HTTP/文件 interface，不要求用户手填请求；日常操作从 scheduler 发起、workflow 查看，再在已关联管理者 Agent 表达意图。静态 Map/Bot 的 snake_case 格式见 [scheduler](scheduler.md#定义职责与唯一格式)；运行 HTTP 与记录使用 **camelCase**，不要混用。

workflow 区分冻结定义与已保存执行。有执行时读 `autoApproved`、`approved`、`approvalSource`；未派发时只显示冻结的 `auto_approved` 模式，不显示已批准事实。`inputs` 是已解析的实际地址，`dock` 是本次保存的目录，cwd 不另存。旧执行缺字段时不要从当前定义补造历史值。

| 方法及路径 | 请求与结果 |
| --- | --- |
| `POST /api/scheduler/maps/{filename}/preflight` | `managerTaskId`、`dock`、`userInput` 三个字符串及可选 `fileInputs: [{id,path}]`；文件 ID 只属于当前 Map 的 `map_input_rule.files` 接口，必需项可暂缺；未声明／重复 ID 或已提供文件不可读仍拒绝。请求的 `dock` 是稳定 ID，空要求传 `""`。整图检查成功返回 `{"valid":true}`，不创建 Run/Agent。 |
| `POST /api/scheduler/maps/{filename}/prepare` | 保存可不完整的发起参数，分配 ID、创建目录并复制 Map；HTTP 201 返回待启动详情，不启动 Agent 或脚本。 |
| `POST /api/scheduler/maps/{filename}/launch-preview` | 发起参数同预检。返回 `previewId`、`title`、`message` 和 `expiresAt: null`，不启动管理者。等待批准没有时间限制。服务重启或发起参数变化后必须重新预览。调用者填写参数，用户查看完整只读预览后决定是否批准。 |
| `PUT /api/workflow/runs/{id}/launch-options` | 保存待启动 Run 的发起参数，字段同预启动；允许不完整，正式启动接受后拒绝修改。 |
| `POST /api/workflow/runs/{id}/validate` | 无请求体；只读校验当前副本与已保存的发起参数，无执行效果。通过不免除正式启动的再次校验。 |
| `POST /api/workflow/runs/{id}/launch-preview` | 无请求体。读取已保存的预启动副本和发起参数，返回同样的确认预览。 |
| `POST /api/workflow/launches/{previewId}/commit` | `{"approved":true}`。核实批准内容未变化后，自动预启动并执行。返回 `{"kind":"native","runId":"..."}` 或 `{"kind":"console","agent":{...}}`。原生启动部分失败仍通过 Run 详情读取 `startupError`，不能把有回执误认为业务成功。重复提交沿用原发起身份，不新建第二次执行。 |
| `GET /api/workflow/launches/{previewId}` | 只读核实原发起结果。返回实际执行目标，或明确的 pending/unknown 错误。回执未确认时使用此接口，不重新创建预览或重发业务。 |
| `GET /api/workflow/runs` | 返回 `runs` 数组及有效 `pollIntervalSeconds`。`kind: "prepared"` 项含 `preparation` 和 `managed:false`；`kind: "execution"` 项保留可空 `run`、`managed`、`readError`。按创建时间倒序，同时间以 ID 排序；不可读项明确错误，不假造空 Run。 |
| `GET /api/workflow/runs/{id}` | 待启动详情为 `kind:"prepared"`，`preparation` 含 `id,map,createdAt,mapPath,launchOptions`，无节点执行事实；候选 Map 错误不阻止读取准备信息。执行详情为 `kind:"execution"`，保留 `id`、可空 `run`、`managed`、`startupError`、`readError` 及可读时的 `reports`、`pendingReports`。必要记录不可读明确失败。 |
| `GET /api/workflow/runs/{id}/map` | 待启动时读取当前候选 `map.json`；正式启动后读取冻结定义。返回普通 Map 格式；文件缺失、不可解析或执行节点身份不对应时明确报错，原 Map 不作回退。详情与准备信息独立读取。 |
| `PATCH /api/workflow/runs/{id}` | 严格 JSON 正文 `{"name":"显示名称"}`；去除首尾空白后必须非空，允许重名。HTTP 200 返回与 GET 相同的更新后详情包。当前管理与历史未接管的可读 Run 都可重命名；不改变运行状态、执行身份或管理归属。非法正文/空名返回 HTTP 400（空名 `run-name-required`），读取/保存失败返回 HTTP 500、`run-read-failed` / `run-save-failed`。 |
| `POST /api/workflow/runs/{id}/locate` | `{}` 选择 manager；`{"executionId":"..."}` 选择指定执行，包括已保存的旧执行。只聚焦与保存坐标及原生身份同时匹配的目标。目标缺失、身份改变或结果未确认时如实反馈，不启动新 Agent、不切换同名终端，也不保证 Windows 窗口置前。 |
| `POST /api/workflow/manager/{action}` | action 为 status、prepare_inputs、dispatch、complete、fail、reconcile_dispatch、recover、retry、pause、resume、finish、collect；各自的严格业务参数及返回字段见下文，不是任意动作/状态修改入口。 |
| `POST /api/workflow/node/context` | 严格 JSON 对象只含 `agentId`；同机来源及真实执行归属与 report 使用同一解析器，返回 `{runId,nodeId,executionId,autoApproved,approved,approvalSource}`。按匹配 executionId 读取冻结策略，包括 retry 前旧执行及合法子管理者／父节点双角色；不读当前 Map、不保存报告或触发通知。无关联／歧义／非法角色拒绝，不可读返回错误，调用方不得默认 auto。 |
| `POST /api/workflow/node/approve` | 严格 JSON 对象 `{agentId,executionId,source}`；source 为 `auto` 或 `manual`。agentId 来自共享 Agent 接入上下文，executionId 由工具先调用 context 后捕获，source 由冻结 autoApproved 与原生确认结果选择，三者均不是模型可选目标。返回 `{runId,nodeId,executionId,autoApproved,approved:true,approvalSource,changed}`。不需要说明、报告 ID、成果版本、输出或文件；不产生报告、主动通知、complete、dispatch、finish 或重投。人工 HTTP 场景仅证明后端提交，不证明原生 Yes。 |
| `POST /api/workflow/node/report` | `{agentId,body,canComplete,outputs?}`。`canComplete` 必须是布尔值；分开返回保存、通知与诊断结果。报告无需发送确认，不改变批准事实。详见[节点报告与独立通知](../../docs#节点报告与独立通知)。 |

### 公共角色调用约束

approve 与 context 均只接受同机来源及真实执行关联；结束节点无节点权限。无关联、歧义、非法管理者角色沿用 `node-unassociated`／`node-ambiguous`／`node-role-invalid`／`end-node-no-authority`（403）。非法正文、未知字段、数组、重复 key、查询参数为 400。批准 executionId 不匹配为 `approval-execution-mismatch`（400），已被 retry 替代为 `approval-execution-stale`（400）；终态为 `run-terminal`，不可批准阶段为 `node-not-approvable`，来源不符为 `approval-source-mismatch`（均 400）。持久化失败 `approval-save-failed`（500）保留原错误，不发布成功事实；读取失败为 `run-read-failed`（500）。同次重复批准返回 changed=false，不重复业务效果。manager complete 的未批准拒绝为 `node-not-approved`（409），约定交付未登记为 `output-missing`（409）；仍检查当前最新报告，先前 true 不覆盖最新 false。

管理者角色公开 `run`（按 action 选择下文状态动作）与 `collect`，节点角色公开 `approve` 与 `report`；HTTP 将 run 的各 action 分成上表路由，不表示另建一组可绕过角色约束的工具。运行角色传输请求中的 `agentId` 由共享 Agent 接入上下文取得，模型仅给动作矩阵列出的业务参数。后端检查同机来源和已保存真实关联；不接受额外 Run/角色/node/接收者归属；仅 approve 的 executionId 是 context 捕获的执行绑定，不是模型选择。页面创建 Run 的配置请求与角色请求不是同一种身份协议。Map filename 和 Run ID 沿各自路径校验，不接受任意文件路径。

### 三份记录的字段

待启动的 `run.json` 保存带阶段标识的准备记录与 `launchOptions`，不填造执行字段；正式启动用执行记录替换它，并保存冻结的 `launchOptions`。以下 Run 字段表描述执行记录。`run.json` 是一个完整对象；各 JSONL 文件每行一个完整对象，以换行结束。时间字段使用 Unix epoch **毫秒整数**，ID 是不透明字符串，不从名称/cwd/时间推导关联。以下可空项以 null 表示；初始化的节点执行、失败和完成均为空，旧执行数组为空。

| 对象 | 序列化字段及意义 |
| --- | --- |
| Run | `id`；可选 `name`（仅供人辨识的名称，未命名时省略，旧记录缺少此字段仍可读取）；可选 `naming`（新 Run 的展示名称快照：`mapPath` 为根到当前 Map 的名称数组，`nodeTitles` 为 node ID → 发起时名称；旧记录缺席不补造）；`map`（Map 文件引用）；`createdAt`；`managerTaskId`；管理者实际目录 `dock`、`workspaceName`；新 Run 的 `managerDockId` 与 `dockBindings`（ID → 本次本机路径）；`mapInput: {runInput,files}` 保存本次业务原文和调用方或管理者准备的 `[{id,path}]` 文件地址（未提供项不生成条目，无绑定为 `[]`）；`inputsReady` 单独表示管理者是否已确认输入就绪（新 Run 为 false，缺字段也按 false 读取，不视为已验证）；可空 `manager` Agent 引用；`status`；可空 `finished`；`nodes`（node ID → 节点事实）。不是整张 Map 定义快照；旧记录可以没有 managerDockId 和 dockBindings，保留本机历史，不从当前登记补造。 |
| Agent 引用 | `agentId`、`workspaceId`、`tabId`、`paneId`、`agentName`；Agent 业务身份与实际宿主关联，不是新 Tab 即独立身份的证明。 |
| 节点事实 | `status`；可空 `execution`、`failure`、`completion`；`previousExecutions` 各项保留被替代的 `execution` 与 `failure`。可选 `autoCloseFailure: {code,message}` 保存该完成关联的关闭反馈，不是节点 `failure`。 |
| execution 共用字段 | `id`、执行目录 `dock`、可选 `dockId`、`autoApproved`、`approved`、`approvalSource`（null、`auto` 或 `manual`）、`autoClose`、`endNode`（缺省 false）。`inputRule`、`outputRule` 是冻结规则，`inputs` 是解析后的 `{id,path}` 数组；新执行保存数组，未知历史值不从当前定义补造。派发和 retry 分别冻结批准模式、关闭与结束节点设置。 |
| Task 或 Map execution | `taskId`、`harness`（omp 或 pi）、可空 `agent`。Map execution 可含 `childRunId`，子 Run 可含 `parent: {runId,nodeId,executionId}`。无关联不证明没有外部启动效果。 |
| TypeScript execution | `kind: "typescript"`、相对 `script` 路径及 `lifecycle`，没有 `taskId`、`harness` 或 Agent。见[无 Agent 的执行](#无-agent-的执行与报告表示契约)。旧 Rust 分支仅作历史读取。 |
| failure | `stage`、`message`；启动失败可含 `effects`，执行阶段失败不制造启动效果。详细阶段以实际响应为准，不能只看 failed。 |
| effects | `recordsInitialized`、可选 `childRunId`、`childRecordsInitialized`、可空 `workspaceId/tabId/paneId/agentName/sessionId`、接入确认后可得的 `agentId`、`agentStarted`、`associationSaved`、`inputAttempted`、`inputSubmitted`；尝试提交时另有 `inputOutcome`：`submitted` 为收到成功确认，`rejected` 为宿主明确拒绝，`unknown` 为超时、通信或响应不可理解，不能断言未发送。未尝试或旧记录缺此字段，不补造结果。只表示已观察阶段，不证明未确认阶段绝无效果。 |
| completion | `id`、`at`、真实管理者 `actor` Agent 引用、原文 `reason`；保留首次交接事实。 |
| Map 公开成果 | `mapOutput.files: [{id,path}]`，只有首次成功 finish 才登记全部公开必交地址；未登记为 `[]`，不保存文件副本。 |
| finished | `id`、`at`、真实管理者 `actor` Agent 引用；结束节点交接时另有 `reason: "handed-to-user"`，普通完成省略；重复 finish 不覆盖。 |
| report | `id`、`type=report`、`at`、`runId`、`nodeId`、`executionId`、真实 `from`/`to` Agent 引用、`body`、`canComplete` boolean 及可选 `outputs: [{id,path}]` 实际地址数组；历史缺新增字段可读但不补 true。只在 messages.jsonl 追加，不包含已读或投递成功事实。 |

管理者、node 与 retry 的共同启动阶段统一为 `workspace`、`tab`、`start`、`identity`、`association`、`history`、`submit`；管理者在冻结记录后另有环境准备阶段 `environment` 和按需的材料生成阶段 `materials`，node 另有定义解析阶段 `resolve` 与提交运行状态阶段 `state`。其中 `history` 指提交首次指示前写入 **Agent 历史会话列表**，不是追加 Run 的 `history.jsonl`。管理者在此失败也返回 `stage=history`（不再归入 `association`）；已保存的真实关联和 `associationSaved=true` 保留，`inputAttempted/inputSubmitted=false`，不会提交首次指示。node 与 retry 同样保留关联和失败事实；retry 不覆盖旧执行。Run 执行历史追加失败仍使用既有 `historyError`／部分生效反馈，不等同于这个启动阶段。

`history.jsonl` 保存按动作追加的执行/状态事实，不是重放协议：公共说明为操作 `id/at/actor/action`、目标 `nodeId`（节点动作）、`before/after`、说明 `reason` 及相关执行/失败引用。不同动作按需带 `execution`、`failure`、`previousExecution/previousFailure`、核实 `finding` 等；不要求所有事件有全部字段，不用历史字段缺席反推当前状态。具体 complete/fail/recover/retry/reconcile_dispatch/pause/resume/finish 的内容见对应章节。通知代次、collect 检查位置、managed、readError 和 manager startupError 都不是第四份持久业务记录。

当前事实读取以 `run.json` 为准，`reports` 为全部追加报告，`pendingReports` 为 node ID → 当前适用报告 ID。status/动作使用 `snapshot` 而非详情的 `run` 字段；collect 不带报告正文。HTTP 成功码不能掩盖 `historyError` 或逐项失败，错误码、已生效字段和已发生效果必须一起解释，见[部分提交](../../docs#独立读取与部分提交)。

## 动态 node Dock 派发

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

动态 Dock 分为人工选址与输入驱动两种，配置和材料格式由[动态执行 Dock](scheduler.md#动态执行-dock)维护。固定 `dock` 字符串维持 Run 启动时的绑定快照；动态位置不要求在启动 Run 时已存在。

`dispatch` 的 `dockIds` 和 `retry` 的 `dockId` 仅用于人工动态节点，每次执行重新提供。配置 `input_id` 的节点由后端解析其本次输入并读取 `dock_id`；固定、输入驱动或未选节点均拒绝人工覆盖。系统只消费显式绑定文件，不扫描报告正文、不自动创建或登记 Dock，也不自动派发。

公共派发入口校验本次材料、Dock ID 和当前登记目录，将同一组输入绑定及位置冻结到 execution，再进入 Task、脚本或子 Map 分支。失败时不启动对应业务；输入驱动 retry 重新读取材料，人工动态 retry 重新指定位置，原 execution 保持不变。动态选择不写回 Map 或 Run 的固定 `dockBindings`。历史 execution 缺少 `dockId` 时保持未知。

`recover` 仍只恢复原执行跟踪；Run `pause`／`resume` 仍只控制新派发资格，不重选已有执行位置。子 Map 的选址只决定子 manager Dock，内部 node 独立遵循自身定义。`input_rule` 文件来源保持原语义，`type:file` 不引用动态 node Dock，上游输出依然按报告登记的实际绝对文件地址交接。

## Map 型节点与子 Run

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

Map 型 Bot 只保存 `map_file`，不固化管理者。具体 node 的 `manager_task_id` 必须引用 manager Task；派发使用该 node 的 `dock` 创建独立子 Run，本次要求按下述逐层规则组合。内部节点仍使用子 Map 各自的 Dock，不展开或复制进父图。同一 Map 的每次调用、每次明确 retry 都有独立 Run 和 execution，不能按 Map 名或 node 名猜测归属。

父 execution 的可选 `childRunId` 与子 Run 的可选 `parent: {runId,nodeId,executionId}` 保存双向执行关联；普通执行／根 Run 省略它们，旧非嵌套记录仍可读取。两侧真实 Agent 引用相同、来源 Task／harness 一致且关联唯一时，该子 manager 才同时拥有子 Run 的管理者与父 execution 的节点角色。OMP／Pi 启动装配各自的 manager-chat 和 node-agent；没有新增 Task 类型或普遍放宽身份唯一性。`run`／`collect` 只定位子 Run，`context`／`report` 只定位关联的父 execution，包括保留的旧 execution；`approve` 也只批准真实父 execution，但旧子 manager 不能批准 retry 后的新 execution，旧执行的批准请求按陈旧执行拒绝。批准请求的 executionId 只校验已取得上下文，不能选择其他归属。请求不能指定其他 Run／execution／接收者来选择身份；同 Run 混用、缺少／错误／多重关联和复用原生 Session 仍拒绝。

父 Run 的 `mapInput.runInput` 与调用子 Map 的父节点 `node.input` 组合为子 Run 新的 `mapInput.runInput`：两者均非空时按“父 Run 本次要求”和“调用节点委托”分段，只有一项非空时直接保留该项原文。每层重复同一规则，祖先输入继续保留；不拼入子 Map 其他节点的委托，不同步任何 Agent 后续对话。组合不替换用户原文中的配置引用，也不改变文件绑定。后续内部节点按通用机制取得所属 Run 背景与各自委托。

父节点本次已经解析的 `inputs: [{id,path}]` 按**本地 id 同名**作为子 Run 的 `mapInput.files`。例如上游输出 `upstream-result` 被父 node 规则绑定为 `child-material` 时，子接口必须声明 `child-material`，而不是上游输出名。每层只解析所属 Run 的输入；同名跨 Map／Run 不串材料。空接口和可选缺席合法，不生成占位路径；即使子接口必需项暂缺，也可启动子管理者；子 Run 同样从 `inputsReady=false` 开始，须由子管理者澄清、补齐并确认后，才能派发任何内部业务节点。父 execution 已冻结的 inputs 不因子 Run 后续绑定而改变。

### 局部暂停、失败与并发推进

父子 Run 是独立控制边界。父层 `pause` 仅拒绝本层新 dispatch／retry；已启动的子 manager 和子内部工作仍可显式派发、报告、验收及 finish。`resume` 只恢复本层资格，不自动重派失败工作或派发 pending node。子内部派发／执行失败保留在所属 Run，不自动失败、暂停或终止祖先、兄弟分支或独立 Run；现场处理仍须由所属 manager 显式决定。

慢宿主输入与报告通知不应阻止其他 Run 推进，也不应使父子交接互等。报告先保存，再尝试通知；通知尚未返回时，管理者仍可依据已保存的有效报告显式 complete／finish。父 dispatch 尚在启动子 manager 时，子内部工作可推进；向父层的 report 可能等待该父层动作提交，但不能因此堵住子层 finish 或独立 Run。这里不承诺自动恢复、全局吞吐或固定锁结构。

### 子流程交付与父层验收

子 manager 显式 `finish` 一次登记该子 Run 的全部公开文件成果。提交 `canComplete=true` 的父节点报告时，后端从子 Run 已保存的 `mapOutput.files` 按父 execution 冻结的 `outputRule` 取同名子集，作为报告 `outputs` 保存；不从内部 node 或当前 Map 反推实际路径。子 manager 不重复提交 `outputs` 地址；传入非空列表返回 `child-output-override`，缺少应有的已保存公开成果返回 `child-output-missing`，均不保存报告。普通及 Map 型下游都通过父 node 的 `type=node` 输入规则解析这些地址；只用当前 execution，旧尝试即使曾交付也不能补齐新尝试的缺项。上游 completed 只满足依赖，所需输出未登记或文件不可读时派发仍在 `resolve` 阶段失败，不创建下游 Agent 或子 Run。

子 manager 尚未显式 `finish` 时不能外报 `canComplete=true`（HTTP 400，`child-run-not-finished`）；`false` 进展报告仍可无文件保存，不提前登记任何 Map 成果。读取关联子 Run 失败不当作已结束。`finish` 要求内部普通工作节点交接完成、指定结束节点成功派发，以及交齐子 Map 自身的全部公开文件；不能只交父层需要的部分，也不等待结束节点未来生成文件。子 manager 也必须等到子 Run 显式 `finish` 后，才可通过 `node/approve` 独立批准父节点整体成果；提前批准返回 HTTP 400 `child-run-not-finished`。父 execution 的 `autoApproved` 在本次派发时冻结，不随当前 Map 改动：自动模式由子 manager 主动提交 `source=auto`，人工模式须经原生 Yes 后提交 `source=manual`（HTTP 本身不证明原生确认）。内部节点的批准、交接与子 Run 完成都不会批准父 execution。

成果批准、报告、已登记材料及父层业务验收相互独立：子 `finish`、批准和任何报告都不完成父节点，也不自动放行或派发下游；父 manager 须核对当前 execution 已批准、**最新有效报告严格 true** 及全部冻结输出 ID 已登记后显式 `complete`，后来的 false 不能回退较早 true。报告发送不再要求独立发送审批，也不产生批准事实。

报告保存与宿主通知分阶段反馈。即使真实通知失败，`saved=true` 的报告、完成的子 Run 与已有文件仍可由公开详情读回；不要为通知失败重报、重派、回滚或重新 finish。父节点首次合法 complete 后，才按该 execution 冻结的 `autoClose` 尝试一次精确关闭其关联子 manager Tab。子 finish 不关闭父执行的 Tab；重复 complete 不重复关闭，也不扫描或级联关闭内部 Tab。关闭失败不撤销已保存的父交接。

子启动在既有阶段外公开 `child-prepare`、`child-preflight`、`child-register`、`child-initialize`、`child-association`。复制失败属于 `child-prepare`；副本校验失败保留自动准备现场，不允许从页面改成独立根 Run 启动。`effects.childRunId` 表示已经保存的父执行指向，`childRecordsInitialized` 表示三份子记录完成初始化；随后仍逐项报告真实 workspace／Tab／agent／身份／关联／提交效果。已登记的子 Run、已启动的 Agent 和已保存的另一侧关联可能在后续阶段失败后保留；这不是跨文件事务，不会自动回滚、重发或重派。应读取逐项结果、父 execution、子 Run 详情与 `startupError` 核实现场，不能把 failed 解释为未创建。子 Run 的结束、对外报告与父 manager 的交接仍是不同动作。

### 独立 retry 与迟到旧报告

执行阶段 failed 后，管理者必须先核对旧 Agent、子 Run、部分材料与外部副作用，再以 `confirmed=true` 和非空 `reason` 明确授权 retry。未确认／无说明返回 `retry-confirmation-required`，不创建新身份或调用宿主。合法 retry 新建 execution、child Run 和原生 Agent，旧 execution／failure 留在 `previousExecutions`，旧子 Run 的三份记录及外部文件不覆盖、不撤销。`recover` 只恢复原 execution 的跟踪；普通 Agent Resume 只定位／恢复原生对话，两者都不创建替代 child，也不重放初始输入。

派发阶段失败不能套用执行 retry：已有 child 登记即使没有 Agent 也不是未创建；`reconcile_dispatch=not_created` 拒绝清掉已知 child（`dispatch-child-already-known`）。输入实际接受但响应损坏属于 `inputOutcome=unknown`；核实和确认参数均不赋予盲目重试资格，retry 仍返回 `dispatch-reconciliation-required`。先按下一节核实真实部分效果。

旧子 manager 继续管理自己的旧 child，仍可向原父 execution 保存报告并通知原父 manager；这保留通知语义，不使报告适用于新 execution。`pendingReports`、`collect`、首次 complete 的严格 true 门禁以及下游文件解析均按当前 execution 隔离。新 execution 尚无报告或最新为 false 时，晚到的旧 true 不放行；新 execution 缺少输出时，不从旧报告、内部同名 node 或其他 Run 补齐，即使旧文件仍真实存在。

### 子启动失败的核实与验证

先读取 dispatch 的逐项 `failure.stage/effects`，再读取父 `execution.childRunId`、子 Run HTTP 详情／列表与独立磁盘记录，最后核对实际宿主 Tab、agent 和提交效果。`child-initialize` 失败可能只有持久父执行指向，子三份记录尚不可读；当前进程列表仍保留这个 child 的 `id` 和 `readError`，详情保留 `startupError`。没有 Agent 不授权删除该指向、自动重建、重派或回滚；核实只读宿主身份，必要时保存原两侧关联。`inputAttempted=true/inputSubmitted=false` 不等于未发送：按 `inputOutcome` 区分明确拒绝与结果未知，不能凭已有 Agent 抹掉该区别。失败的宿主动作和初始输入不因核实重放。

## 发起与观察

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

根 Run 的 Map 文件输入声明与本次实际文件绑定分开维护，操作见 [Map 公开输入与输出规则](scheduler.md#map-公开输入与输出规则)。本次要求只传递业务文字，不编码 Run／execution 身份或文件发现协议；`mapInput.runInput` 和 `mapInput.files` 在运行背景分段显示，重新进入详情及后端重启后仍读持久事实。未提供即缺席，包括必需文件尚缺时也可启动管理者；不会生成占位地址或默认路径。已保存地址不承诺源文件正文不再变化。

在 scheduler 选中 Map，可以直接发起，也可以先预启动。直接发起先展示完整确认预览，批准后连续完成预启动与正式启动，不再等待二次点击；预启动只分配身份和复制 Map，成功后进入 workflow 详情。待启动详情允许保存管理者 Task、Dock、本次要求及文件输入，展示副本路径和只读图，并提供刷新、校验与正式启动。用户在外部编辑副本并保存后手动刷新；不提供 Map 编辑器。副本损坏时图区域显示错误，准备信息仍可读取。

正式启动要求 manager 类型的 Task 与已登记 Dock。Pi/OMP 使用后端 Run，pi-durable 使用独立的 durable Map 调用，不伪造 chief 委派。Workspace 名称来自管理者 Dock 的目录名，不退回默认或当前 Workspace。独立校验不执行工作；正式启动重新校验当前副本及参数，失败保留同一待启动记录，通过后才生成节点事实、名称和固定位置绑定并冻结配置。三份 Bot 文档允许空文本，不是业务质量门禁。chief、Trigger 与子 Run 自动连续完成相同阶段，不等待人工编辑。

启动前请确认角色 Task 的固定扩展入口与所选宿主匹配，已在部署的 Pi-Babel 中交付并可加载；各宿主不自动续接其他会话，且管理者能按绝对路径读取 Map、本说明及运行记录。原 Map 的编辑只影响之后预启动复制的 Run；正在使用的 Bot、Task 等引用不是运行环境快照。本服务对已提供的实际文件输入在根启动、输入准备与节点派发前检查存在且可打开；管理者另行负责输入语义核实，服务端不自动探测业务内容正确性或持续可用性，也不修改原生会话目录。缺失扩展入口会明确拒绝启动，不用空扩展代替。

在原生 Pi/OMP 路径，auto `connect-argo` 是发起与 Resume 的必需集成，manager 与 node 必须完成有效接入后才能执行业务请求。它不替代 Run 关联与角色授权；共享接入 token 不向模型暴露。关闭接入或进入离线保留期后，角色请求必须拒绝；原生会话切换保持 Agent 接入，但仍取消旧原生请求和审批。固定入口与适用角色统一在 Suite 页面只读查看，未选择 Suite 也加载。

新启动的原生会话身份及其独立性由宿主保证。首次节点派发、合法 retry 和嵌套 Map 节点启动均不扫描历史 Run 排重；保留官方身份来源、类型、路径／文件头及 cwd 校验，保存当前执行关联后才提交 Task.prompt 与 node.input。无关历史 Run 不可解析不阻断该启动路径；不因此迁移旧记录、补批准字段或自动恢复失败执行。已有 Agent 恢复、派发核实及报告／批准等操作的身份归属校验保持不变。

Herdr 确认 `agent start` 不代表已经发布原生身份。对刚启动的管理者或 node，后端在同一次 `identity` 阶段的 **30 秒总期限**内，仅当 `agent_session` 缺失或为 null 时，每隔 100 毫秒只读查询同一个 agent；身份出现后才校验并保存关联、提交初始化输入。命令失败、响应结构错误、身份不匹配或原生文件错误不会被当成“尚未就绪”反复查询。期限耗尽则报告 identity 失败并保留已发生的外部效果，不再次启动、不补发输入，也不自动接管旧失败 Run。

新启动的 omp 可能已分配原生身份、但尚未创建会话文件。Pi-Argonauts 仅在官方 `herdr:omp` 上报绝对原生路径、实际文件打开为 NotFound、文件名符合 omp 的时间戳与 UUID 约定且有实际进程 cwd 时，接受路径中的身份；文件存在时仍读取文件头，权限、损坏及非标准路径错误不降级。管理者、节点和节点 retry 均先保存身份关联与历史，再提交初始指示；不会为取得身份提前发送任务或创建原生文件。身份及历史中的预期文件路径不代表已经落盘或当前可恢复，信任边界见 [ADR 0014](../../docs/adr/0014-unpersisted-omp-startup-identity.md)。没有后台落盘轮询、自动修复或对旧失败 Run 的补关联。

管理者 Task 的固定 prompt 定义职能与限制；初始 Skill、model/thinking 和固定 prompt 按 Task 原配置生效。本次输入提供 Run ID、该 Run 的 Map 副本路径、本说明、三份记录的路径及管理者 Dock 下 `.manager-dock/.workflow/<Run ID>` 的中间资料位置，最后以独立段落附上非空本次要求的原文。空要求不附段落。Bot 文档、完整 Map 正文与 node.input 不隐式注入管理者。

节点详情的交接字段均只读：当前/旧 execution 显示保存的 `autoApproved`、`autoClose`，并分别读取 `approved` 和 `approvalSource`，不取当前 Map 覆盖执行设置。保存的执行 `dock` 单独显示；实际 cwd 未单独持久化，页面仅显示「未单独记录」，不把当前 Map Dock 当成执行事实。新执行保存派发时的 `inputRule`／`outputRule` 和解析后的 `inputs: [{id,path}]`，页面分别展示冻结规则与实际输入，不从当前 Map 或后续报告重建。历史迁移不能恢复的规则或实际输入明确标为未记录；Map 副本的 `input_rule`／`output_rule` 属于冻结定义，不等于某次执行的实际文件。

当前执行累计 `outputs` 仅合并同 node、同当前 execution 的报告，遵循 `messages.jsonl` 追加顺序（不是 `at` 时间排序）：同名后报覆盖，省略名字或整个 outputs 保留已有登记，不继承旧 execution 或其他 node 的地址。最新 `canComplete` 只读最后一条适用报告，区分 `true`、`false`、字段缺失及无报告，不回退到较早的 true。每份当前/旧报告单独显示其 `canComplete` 和本次登记的 outputs，不把累计值冒充该报告的值。普通 Task 报告仍可提交地址，子 Map 正式报告由已完成子 Run 的公开成果供给。Run 详情另外独立显示其已保存的 `mapOutput.files`。这里只展示登记地址，不读取文件正文；可交接声明不等于管理者 complete。

Resume 进入 agent 历史入口，以 agentId 选择 Agent，再明确选择其原生 sessionId 与 harness，不按同名 Task、旧 Tab/pane、当前选中项或 cwd 猜测。登记尚未清除时拒绝 Resume，包括离线保留期；登记清除后加载指定原生对话并读取**来源 Task 最新 env config**，不重放初始 Skill、model/thinking、固定 prompt 或本次 input。恢复不是 recover、retry 或 Run 的 resume 状态动作，不改变节点状态、报告适用性或「历史现场 / 未接管」标记，也不恢复管理者写入资格。Map 副本丢失、损坏或 node 无法可靠对应时不补造历史图，但这些已保存关联与折叠历史仍可使用。

定位／恢复失败与结果未知使用既有错误反馈：已发生 Tab/启动效果不假报回滚，已提交启动不等于已确认加载同一 Agent；未知时先核实 Herdr，不自动重试、再次启动或补发输入。页面成功仅表示响应中确认的 Herdr 内部导航，不保证 Windows 窗口置前或任务已继续。用户需要交接或修复时，在已确认进入的管理者 Agent 表达意图；角色指引不得把普通 Agent Resume 当成自动派发或接管许可。

## 记录及配置

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

预启动在独立 Run 目录保存可编辑的 `map.json` 与待启动记录，不创建节点执行状态。原 Map 文件名只作为来源，来源后续变化不会覆盖本次副本；本次编辑也不写回来源。待启动记录重启后仍可编辑和正式启动。

正式启动把本次校验通过的同一份内容保存为 `map.frozen.json`，并将 `run.json` 从准备记录转换为执行记录，再启动管理者。发起参数随转换冻结，重复启动或修改发起参数均拒绝；外部修改候选 `map.json` 不改变派发、retry、输入准备、finish、管理者读取路径或 workflow 图。已接受启动后的失败不退回待启动。旧执行记录仍沿用原有 `map.json` 读取方式，不补写历史冻结文件。

每个子 Run 在自身正式启动时才冻结自己的 Map；不复制 Bot、Task、Suite、脚本、Skill、文档、材料正文或环境，不支持运行中改图或完整依赖版本管理。

准备信息的 `mode` 区分 scheduler 的 `manual` 与 chief、Trigger、子 Run 的 `automatic`。只有 manual 待启动记录提供页面参数编辑和正式启动。automatic 调用被拒绝后保留可观察现场，但不能从详情绕过原调用授权再次启动，不能把子 Run 当作独立根 Run 发起。

三份运行记录为：

- `run.json`：当前已提交事实，包含 Map 引用、时间、管理者 Task/dock/Workspace、本次要求、管理者真实 Agent 关联及节点状态。
- `history.jsonl`：追加执行/状态历史；新 Run 初始为空。
- `messages.jsonl`：追加报告；新 Run 初始为空。

### 执行宿主字段

当前与旧的 Task、Map execution 都要求 `harness`，不根据管理者宿主或后来的 Task 补造；缺失时报告读取错误。脚本没有 `harness`，不伪造该字段。retry 按该 Run 副本和当前引用解析新执行，保留旧执行原值。

### 独立读取与部分提交

三类记录的读取入口就是初始指示给出的三个绝对路径：`run.json` 直接解析为完整当前事实，`history.jsonl` 和 `messages.jsonl` 逐行读取为追加历史和报告；不要通过重放历史或取最后一份报告来重建当前状态。`GET /api/workflow/runs/<Run ID>` 的 `run`/`reports` 提供当前事实与完整报告，管理者 `status` 另给派生准入及 `pendingReports`。历史从已有 `history.jsonl` 路径读取，不另建日志浏览 API。当前失败原因、首次完成说明与 `previousExecutions` 中的旧执行/失败仍保存在当前事实中；历史保留失败、recover、retry 和完成时的原因与说明。旧执行报告可晚到，但不能替代当前执行的交接依据。通知代次及待办索引是内存/查询派生值，不落成第四份业务记录，也不是已读或完成凭据。

同 Run 状态动作重读当前事实，先提交事实，再追加历史。`reconcile_dispatch=uncertain` 只追加核实历史。启动、派发、retry 的 Agent 关联与初始指示是不同阶段；报告保存与通知也是不同阶段。

当前状态写入失败时，动作报错且不发布候选状态、不追加成功历史；应先查询已提交现场并排除文件问题。dispatch/retry 如果已经创建 Agent，其 `effects` 与 `persistenceError` 仍如实报告外部效果，不表示 Agent 已撤销。

当前状态提交后，仅历史追加失败属于**部分生效**：非批次状态动作的响应、dispatch 的每项 `results[]`、retry 的 `result` 都保留 `historyError` 原因，并明确返回 `code=history-append-failed`、`stateCommitted=true` 和“当前状态已提交，但执行历史追加失败；状态未回滚”的说明。HTTP 200 在这里表示动作结果可解析，不表示所有记录都写入成功；调用者必须同时检查这些字段。批次仍处理其他合法目标。不得因为这一次错误自动封锁 Run、回滚事实或自动重试；当前磁盘状态及后续查询均保持已生效结果，排除文件问题后可显式执行下一次合法动作。重复已生效动作不会补写缺失的首次历史。若历史尾部残缺，仍拒绝向残缺记录追加，不能自动截断“修复”。

用户应从 workflow 进入已关联的管理者 Agent，表达“检查当前事实与历史写入错误，核实后继续”，不要手填身份参数、修改运行文件或盲目重派。manager-chat 的公共 Prompt 必须解释上述已提交/未提交区别、读取三份路径与检查每项结果的责任；node-agent 应继续按真实执行身份报告，不把历史错误当作回滚或重做指令。本文描述的接口位于后端 HTTP 和三份持久记录；外部角色扩展的实际部署/Prompt 注入仍须独立 toolkit/Herdr 证据，不能以 HTTP 验收冒充。

正常顺序为预启动分配身份并复制 Map → 可选外部编辑和只读校验 → 正式启动校验当前副本并冻结配置、初始化运行记录 → Workspace/Tab/agent 启动 → 获取原生 session_id → 持久保存 Run 的真实关联 → 提交初始指示。单文件更新使用同目录临时文件后替换，不先删除正式文件。不承诺跨文件事务、断电恢复、多进程写入协议或外部 Agent 回滚。

### 损坏记录与 Windows 文件协调

三份记录都是必要文件。缺失不会被当作空文件重新创建；当前记录不可解析、报告结构损坏、历史不是 JSON 对象或 JSONL 最后一条没有换行时，相关读取/追加明确报错，错误包含文件路径。详情读取同时检查历史记录是否可读，但不重放历史；管理者 status 的当前事实仍以 `run.json` 为准，不依赖历史推导。运行身份扫描无法读取记录时返回 `run-read-failed`，而不是把文件故障伪装成身份未关联；另一个可正常识别的独立 Run 仍可工作。旧 Run 未接管规则不变。

历史的 dispatch、retry 和状态转换追加，以及报告追加，均在同一次文件集合协调内先检查已有完整记录，再执行追加；不向残尾或损坏 log 继续写，不自动截断、补换行、重建空数据或重试。若损坏是在外部启动等待期间出现，已发生的 Agent/已提交状态不能回滚；历史失败仍按上面的 `stateCommitted`/`historyError` 部分生效反馈处理。文件拒绝访问、只读或 Windows 不允许替换时，正式旧文件保持原字节；排除访问问题后须由调用者显式发起下一次合法操作。

用户遇到损坏提示，应保留原文件及错误路径，从 workflow 进入原管理者 Agent 表达“先核实保存事实、文件故障和已有外部效果，不要重派或修改记录”。不要手填身份、编辑运行 JSON、删除坏行或用空文件覆盖；部署维护者应先备份原字节，再依据可信记录处理存储故障。manager-chat 指引应明确：读取失败不是空 Run，历史追加失败不是状态回滚，先查已提交事实并说明未知项；node-agent 遇到报告保存失败须如实说明未保存，不宣称通知成功，也不因投递失败重复报告。角色 Prompt 的真实注入仍需外部 toolkit/宿主证据，本段不是替代验证。

## 基础管理者状态协议

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

`POST /api/workflow/manager/status` 的传输正文仅为 `{"agentId":"<当前 Agent 身份>"}`，返回 `snapshot`，内容来自当前已提交的 `run.json`，不保存第二套 ready 状态。角色扩展从共享 Agent 接入上下文取得身份及凭据；这不是模型业务参数，模型不提供 Run ID、角色或归属。

后端先校验同机来源和当前在线登记的 token，再通过管理者 agent_id 解析唯一的当前后端 Run 归属；没有关联、重复关联、非管理者均拒绝，不按原生 ID、名称、Task、Tab 或 cwd 猜测。Agent ID 不是凭据，有效接入也不能越过角色授权。重启后旧 Run 只读，普通 Agent Resume 不代表接管 Run。

### 后端重启：历史现场只读

待启动 Run 不属于已开始执行的历史现场。重启后仍保留同一 ID、候选副本和发起参数，可以继续编辑、校验和正式启动；这不会给旧管理者恢复写入资格。以下只读约束针对已接受正式启动的 Run。

嵌套管理者 Agent 的普通恢复依据持久唯一关联：子 Run 的 manager 与父 node 的同一次 execution 必须相互对应；它同时加载 manager-chat 与 node-agent，而非根据 Agent 名称、cwd 或当前选择推测角色。retry 后的旧 Agent 仍对应保留的旧 execution 与旧 child，不改绑到新执行。恢复使用明确来源 Task 的当前会话环境，不重新应用 task launch config，不新建 Run、execution 或提交业务输入；非法／不唯一的关联明确拒绝，不能以普通 manager 角色替代双角色校验。旧非嵌套记录缺少 parent／childRunId 字段仍按非嵌套历史读取，不要求迁移或增加旧业务别名。角色查找扫描 Run 记录，但只反序列化身份与角色关联字段；旧记录缺少成果批准字段不阻断任何 Agent 的恢复。JSON 无法解析或关联本身不可判定时仍拒绝恢复，不跳过记录、不推测角色。此读取方式仅用于 Agent 恢复，不迁移 Run，也不改变 workflow 操作的完整记录校验。

已开始执行的历史 Run 仅允许通过上述 PATCH 修改人用名称；名称写入 `run.json`，重启后保留，不向执行历史或报告追加事件。名称不参与调度、身份解析、Agent 名称、Map 引用或管理权限；同 Run 的名称更新与工作流写入互斥，外部身份等待期间保存的名称也不会被迟到的启动关联覆盖。

管理归属仅存在于创建 Run 的当前后端进程；`managed=false` 是服务上下文事实，不是持久 Run 状态。真正重启服务后，旧 Run 仍可通过详情链接及 `GET /api/workflow/runs/<Run ID>` 读取，原 running/paused/completed 等状态、节点失败、执行与已知管理者/节点 Agent 关联、报告和三份记录保持原样。服务不扫描记录恢复控制权，不把 running 改写为 failed/completed，不发起执行，也不提供自动或手动接管入口。

重启前的管理者身份调用 status、prepare_inputs、dispatch、complete、finish、pause、resume、fail、recover、retry、reconcile_dispatch、collect 均拒绝（HTTP 403、`manager-unassociated`）；旧节点身份 report 同样拒绝（HTTP 403、`node-unassociated`）。已有报告或 pendingReports 不恢复写入资格，collect 不进入等待、不返回正常快照；普通 Agent Resume 也不恢复 Run 管理。用户可继续读取保存事实、核实原 Agent 与产物，但不能通过改文件、重放初始指示或将 Resume 当作接管来继续旧 Run。角色工具应将拒绝反馈给调用者，不自动重试或另起执行。

管理者启动失败的 `startupError` 仅保存在原后端内存，浏览器刷新可以查询；真正重启后为 null，不从业务历史重建到页面。已提交 Agent 关联仍保留，节点的持久 failure 则继续可见。需要跨进程查询启动诊断时，应由部署环境保留服务 stdout/stderr（含 Run ID、stage 和已发生效果）；三份业务记录不是诊断日志，也没有页面日志浏览入口。

status 除 `snapshot`（包含 `inputsReady` 与当前 `mapInput`）外返回派生的 `ready`（可派发 node ID）、`blocked`（每个 node 的当前阻塞原因数组）及 `canFinish`。输入尚未确认（`inputsReady=false`）时所有业务节点均阻塞；依赖只在所有前置 node 为 completed 时满足；running、failed 等非 pending 节点不可首次派发。ready 根据已保存的准备、依赖和执行状态推导，不代替派发时的路径检查。查询不保存第二套 ready 真相，不自动选择路线或创建 Agent。

### 管理者显式批量派发

`POST /api/workflow/manager/dispatch` 的传输正文为：

```json
{"agentId":"<共享接入上下文取得的 Agent 身份>","nodes":["A","B"]}
```

模型业务参数为目标 `nodes` 与可选 `dockIds`，仅人工动态节点须由调用方指定位置；输入驱动节点由后端解析材料。`agentId` 由工具取得，模型不填 Run ID、角色或归属。后端解析当前管理 Run，重查 `inputsReady`、必需文件、状态与依赖，返回 `results` 和 status 查询字段。目标为 Task 时启动独立 Agent，为 Map 时启动[子 Run](../../docs#map-型节点与子-run)，为脚本时交由 Bun [后台执行](#无-agent-的执行与报告表示契约)。每项包含 `nodeId`、`status`（`rejected`、`failed` 或 `running`）。拒绝项有 `reasons`，启动失败项有 `failure.stage/message/effects`；已发生的 Workspace、Tab、pane、agent、原生身份及指示尝试/确认均如实保留。`persistenceError` 表示失败事实未能落盘，`historyError` 表示当前事实已提交但追加历史失败；调用者不能把它们当作全量成功或自动重试理由。

普通 Task 型目标沿 node、Bot、normal Task 解析完整 task launch config 和 env config，在本次解析的 Dock 创建独立原生 Agent。固定 Dock 沿用 Run 快照，动态 Dock 按本次人工选择或输入材料解析；位置必须仍安全、可用。目标 Workspace 只取已保存的管理者实际 Workspace ID；目标不存在或查询失败即报错，不按目录名重选，不退回当前/默认 Workspace。新 Agent 的业务身份必须不同于本 Run 的管理者及已有 node Agent，宿主返回的 cwd 必须与本次保存的 Dock 实际路径一致。真实关联保存前不提交初始指示；运行文件锁不跨宿主调用。

节点初始输入按原有 Skill → Task 固定 prompt → 本次 input 组合规则提交。本次 input 包含自身 node 标识/名称、运行说明及三份记录的绝对路径，并在业务原文外提供独立策略控制段，明确本次 `auto_approved: true|false` 及行为定义，另以独立背景段给出 `mapInput.runInput`，命名文件输入段只给地址，最后提供经已加载配置单次替换的 node.input。节点按其中的条件式指引在适用时读取业务资料，后端不展开正文，也不为管理者注入 Map 专属验收要求。Task 固定 prompt 与 node.input 使用同一启动配置快照，不替换本次业务原文、规则 JSON、文件地址、报告或产物；不附 Bot 文档、完整 Map、上游聊天或文件正文。只有替换前的 Task 固定 prompt 含未转义且闭合的 `${key}` 时，系统才追加字典路径，供 agent 直接读取原始定义时使用。`$${key}`、未闭合写法、用户或其他消息段与替换值均不触发。管理者与节点均获知管理者 Dock 下 `.manager-dock/.workflow/<Run ID>` 的中间资料位置；该位置按 Run 区分、与 node 执行 Dock 解耦，不建立背景副本、每 node 子目录或输出预分配协议，不限制业务产物的地址，也不是输出登记白名单。框架不替节点创建业务文件或读取其正文。node 应主动按需读取说明与记录，在自身 Dock 工作；记录路径可以位于 Dock 外，不按 cwd 推导替代路径，也不增加可读性门禁。node 不得通过自行退出、停轮或报告假定完成交接，流程推进由管理者显式决定。

派发读取 Map 的 `input_rule`／`output_rule` 数组，并固定为本次执行的 `inputRule`／`outputRule`；`type: file` 使用本次 Run 已确定的 Dock 绑定解析相对 `path`，可选 `dock_id` 缺省时使用 manager Dock，并检查文件存在、可读及 Dock 安全边界；`type: run` 只按本 Run 的 `mapInput.files` 解析 `run_file_ref` 引用的本 Map 已声明文件项，用本地 `id` 重命名，未提供可选项明确缺席，不接受其他 Run 选择；`type: node` 按 `source_node_ref` 定位同 Run 的提供方节点，在其当前 execution 的输出中查找 `node_output_ref`。输出 ID 是逻辑交接标识，不是文件名。解析只取 `messages.jsonl` 中适用执行的报告 `outputs: [{id,path}]`，按追加顺序累积覆盖；省略保留，新 execution 不继承，旧执行迟到报告不污染当前执行。不解析报告正文、扫描目录或聊天，也不另存输出 registry。保存报告成功即可解析，不等待通知，通知失败不使地址失效；所有解析出的实际地址在本次派发前仍须存在且可打开，失败不启动对应消费者。

来源节点尚无执行或当前执行未登记所需输出时明确拒绝派发，不创建消费者 Agent、不回退旧执行、不猜路径。规则引用仍不隐式添加 `blocked_by`，也不自动派发。成功解析的实际输入保存为执行的 `inputs: [{id,path}]`，初始化提供这些地址而非正文；后续上游更新登记或 Map 编辑不热更新已派发输入。多个消费者可得到同一地址，业务汇总由明确安排的业务 node 完成，不由框架读取或合并。上游报告产物的地址可以位于所有 Dock 外；直接文件规则必须位于其声明或缺省的 Dock 内。不复制、移动或重定向业务文件。

同批拒绝或启动失败不取消其他合法目标，不关闭或回滚已创建的 Agent。成功派发后 node 为 running；启动失败为 failed，保留执行 ID、来源 Task、Dock、可得 Agent 关联及失败阶段/原因，并追加执行历史。正常已记录的 running/failed 再次 dispatch 均拒绝，不增加外部启动、不覆盖首次事实。崩溃或关联保存失败窗口不承诺完整幂等，先核实已发生效果，勿盲目重发。同 Run 派发批次互斥；不同 Run 的身份与事实独立。

manager-chat 需要在独立 toolkit 中通过公共 `PromptDeclaration` 的 `first-enabled-run` 提供 status/prepare_inputs/dispatch 及下文 complete/finish 指引，并将工具接到对应协议。node-agent 同样通过公共 Prompt 能力给出节点职责与稳定路径读取指引。后端协议和页面不是该外部扩展已交付或真实注入已验证的证据。部署缺少 metadata 指定的任一角色扩展入口时先补齐实际扩展，不能用空函数、手填 agentId 或 Tab 代替真实角色工具验收。

## 角色归属与来源集成检查

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

同机 TCP 来源、当前 Agent 接入 token 与真实业务关联独立校验，不构成本机进程沙箱。`agentId` 不是秘密，缺失或失效 token 不能取得业务资格。双角色的唯一例外是[同一子管理者的持久父子关联](../../docs#map-型节点与子-run)，不能将此例外用于其他 Run 或 execution。核对实际角色、独立节点 cwd、公共能力、配置基准及 connect-argo 关闭时的行为；入口文件存在、手填 HTTP 身份或受控宿主不证明原生注入和工具行为。

## 显式交接完成与结束 Run

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

管理者检查结果确实可交接后才使用 `complete`，不必等执行 Agent 停轮或退出。管理者工具的业务参数只有 `nodeId` 与 `reason`；`reason` 必须为非空说明，应记录接受的结果、地址及限制，原文保留。传输身份仍由公共 Session 能力自动取得，不让模型或用户手填归属：

```http
POST /api/workflow/manager/complete
Content-Type: application/json

{"agentId":"<当前管理者真实身份>","nodeId":"A","reason":"结果已可交接；清理工作仍在原 Agent 继续"}
```

Run running 或 paused 时，running node 可以完成；人工已处理并确认可交接的执行阶段 failed 也可完成，但 pending 或派发阶段 failed 不能借 complete 跳过工作或核实。首次 `complete` 有三项独立门禁：当前 execution 已有 `approved=true`，按 `messages.jsonl` 追加顺序的当前 execution 最新报告严格声明 `canComplete=true`，且本次冻结 `outputRule` 的每个 ID 已在当前 execution 的报告中登记。无报告、缺字段或最新 false 均拒绝，不回退较早或旧 execution 的 true。没有输出约定时无需登记文件；有输出约定时可以跨本次执行的多份报告登记。后端检查登记，不读取文件或判断业务质量。管理者核实实际结果、材料与限制后再交接。完成不产生报告、不补发材料、不自主派发下游；原 Agent 默认继续存在，只有本次执行明确启用下述自动关闭时才尝试关闭其 Tab。所需结果地址与限制仍应通过原 Agent 的 report 补齐，后端不额外判断结果质量。A/B → C 中只完成 A 不够：C 仍由 B 阻塞；两者均 completed 后，管理者须另行显式 dispatch C。

成功后返回 `changed=true`、`snapshot`、`ready`、`blocked`、`canFinish`、`reports` 和 `pendingReports`。说明与操作 ID、时间、真实管理者 `actor` 保存在 `snapshot.nodes.<nodeId>.completion`，状态与说明在同次当前事实写入中提交；对应 history 的 `action=complete` 含前后状态、说明与执行引用。同 Run 动作与整个派发批次串行，动作快照在该边界内生成，后续动作仍检查最新事实。completed node 不再列入可操作报告待办；补充 report 不重新打开节点或 Run。

报告保存与首次完成共用既有同 Run 操作边界：false 先保存则首次 complete 拒绝；完成先生效，后续 false 不追溯撤销。门禁判断在后端操作边界内进行，不由 toolkit 预检替代，也不新增跨文件事务。Run 尚未结束时重复 complete 返回 `changed=false`，不再重审完成声明，不覆盖首次说明、时间、操作 ID、身份或成功历史，不重复自动关闭；完成后补 false 仍保持此幂等结果。拒绝返回 HTTP 409，并附 `code`、原因、`changed=false` 和当前查询字段；例如 `node-not-completable`、`completion-reason-required`、`node-unknown` 或 `run-terminal`。声明门禁拒绝使用 `report-not-completable`，原因明确给出当前适用最新报告 ID 与 false／缺失声明；没有当前报告时明确说明不存在，不伪造引用。拒绝不写当前事实、历史或报告，不发新通知或宿主命令。无关联身份仍按管理者权限拒绝，不接受额外 Run/归属字段。

### 节点完成后自动关闭关联 Tab

Map node 的 `auto_close` 缺省为 `false`；dispatch/retry 读取派发时的当前 Map，并固定为本次 `execution.autoClose`。Run 创建时不冻结此选择，之后修改 Map 不改变已有执行；recover、核实或恢复原 Agent 沿用原执行设置。旧执行缺字段按 `false` 使用，不改写历史或补偿关闭。

只有 manager 合法 complete 使节点首次进入 completed，且当前完成事实保存成功、本次执行启用自动关闭时，才异步尝试关闭一次。TUI 先读取当前执行保存的 Workspace 范围，若已知关闭最后一个 Tab 会连带关闭 worktree group，则不发送关闭命令；其余情形使用保存的 `agent.tabId` 执行 `herdr tab close <tab_id>`。保留 TUI 默认 `ui.confirm_close = true`，让原生拒绝也能保护查询到关闭之间新出现的 worktree group；App 核对该执行保存的 Space／Tab／Pane 与当前 App/core 原生会话关联，再执行带 `confirmed: true` 的 `tab.close`。这只授权目标 Tab 和由此变空的容器；不发单独的容器关闭命令，TUI 要求关闭额外 worktree group 时直接报告失败。没有保存的 Tab 不猜测，App 关联无法核实也不会改用其他目标。当前事实保存失败不关闭；事实已提交但历史追加失败仍可关闭，保留原有部分生效反馈。重复 complete 不产生新资格。

关闭不会等待 agent 停轮、空闲、退出或收尾文字，也不先发送 stop。complete 的响应与同 Run 后续合法操作均不等待关闭命令返回；外部等待不持有 Run 操作锁或文件协调范围。关闭用于终止该 Tab 内终端及相关进程，不删除 Agent 历史；宿主关闭回执不证明布局实际移除或进程实际退出，也不用 park／settle 代替关闭。受控拒绝、命令不可用或不能确认命令结果时，不撤销完成、不重试。Run 的节点明细可独立读回 `autoCloseFailure`，界面在已完成事实旁显示原因；不把关闭反馈写成节点工作失败或新的完成事件。report、停轮、等待输入、退出登记、fail、pause/resume、整体 finish 和读取均不独立触发关闭。

`run.json` 的节点事实可附带 `autoCloseFailure: {code,message}`，对应当时的 completion。跳过关闭不代表失败；失败反馈自身无法保存时查服务诊断。读取、刷新、后端重启和恢复已完成的 Agent 都不重放关闭。若服务在外部关闭期间退出，完成事实仍有效，不承诺补送或跨崩溃恰好执行一次。受控宿主回执不能证明实际布局或进程效果。

### 结束 Run

全部普通工作节点 completed 后，管理者显式结束本次 Run。Map 若标记 `end_node: true`，该唯一无后继的普通 Task 节点只需成功派发，不需 report／complete；它必须在其余节点全部 completed 后才能派发。脚本型或 Map 型节点不能作为结束节点。结束节点执行保存 `endNode: true`，保留真实 Agent 与材料关联，启动和恢复均不加载 node-agent，也不自动关闭。其节点状态保留 running，不伪造业务完成；Run 的 `finished.reason: "handed-to-user"` 表示已交给用户。包含结束节点的 Map 仍可嵌套，显式 finish 后沿用原有向父层报告及验收逻辑。

管理者调用：

```http
POST /api/workflow/manager/finish
Content-Type: application/json

{"agentId":"<当前管理者真实身份>","mapOutput":{"files":[{"id":"release","path":"C:/results/final.txt"}]}}
```

模型的 `run` 使用 `{action:"finish", map_output:{files:[{id,path}]}}`；真实身份由公共 Session 获得，传输为 HTTP `mapOutput`。本 Run 冻结 Map 没有公开文件声明时可省略该参数；有声明时须一次交齐所有 ID。拒绝重复、未声明、缺失、非法地址或不可读普通文件（HTTP 409：`invalid-output-id`、`undeclared-output`、`output-missing`、`invalid-output-path`、`output-unreadable`），不保存候选成果或成功事实。地址登记不复制文件、不验收业务质量，也不保证将来仍能访问。结束节点的未来用户对话不能补交本次公开必交文件。

Running 或 paused 的 Run 还须全部普通工作节点 completed，且指定结束节点（如有）成功派发；条件未满足返回 HTTP 409、`nodes-incomplete`，不自动完成节点。`canFinish` 表示状态与节点条件满足，不预判尚未提交的文件，终态为 false。成功返回 `changed=true`，Run 变为 completed，`snapshot.finished` 与 `snapshot.mapOutput.files` 一同写入 `run.json`；history 追加 `action=finish`。重复 finish 返回首次完成事实与文件地址、`changed=false`，不改写任何记录或追加历史。终态可查询、可接收普通工作节点的补充报告（结束节点 Agent 无节点报告资格），但拒绝 complete 和新 dispatch；dispatch 拒绝项不会调用宿主。活动中的 Agent 不阻止完成或 finish；finish 不关闭 Agent，complete 仅按本次执行的自动关闭选择尝试关闭关联 Tab。

当前事实保存失败返回 HTTP 500、`complete-failed` 或 `finish-failed`，不采用候选状态或追加成功历史。当前事实已保存但历史追加失败时，仍返回已生效快照与非空 `historyError`，不要当作全部未生效或盲目重试。三份记录不承诺跨文件事务；重复调用也不会修复或重复追加首次缺失的历史。

## 故障处理速查：先看现场，再向管理者表达意图

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

本节面向用户与角色指引维护者。下面的自然语言是向**已关联管理者 Agent** 表达意图的例子，不是要求用户填写工具参数；后文 HTTP 示例仅供接入维护者核对协议。用户不需要复制 agentId、Run/执行归属，不直接编辑 `run.json`、`history.jsonl` 或 `messages.jsonl`。

### 所有故障共用的入口

1. 打开 **workflow → 对应 Run → 失败 node**，先读「失败阶段与原因」、已发生效果、已保存执行、当前适用报告和「旧执行历史」。记下节点标识和可得的原 Agent，不能只凭 Agent 在线、停轮或 Tab 是否存在判断执行成败。图来自当前 Map，不是历史定义快照。
2. 先检查是否显示「历史现场 / 未接管」。若后端已重启，旧 Run 只能读取；普通 Resume 可帮助查看原 Agent 与产物，但不能恢复管理者写入资格。不要编辑文件强行接管。需要另起工作时，应先核实旧副作用，再从 scheduler 显式发起独立新 Run；这不是修复或继续原 Run。
3. 在 node 的已保存 Agent 入口点击 **Resume**，核实原生对话、错误、产物地址和限制。也可展开旧执行历史进入指定旧 Agent；旧执行报告不能代替当前执行结果。没有关联时页面不会补建 Agent。Resume 失败或结果未知时先核实 Herdr 实际现场，不连续点击试图重启；已提交启动不等于已确认加载指定 Agent。
4. 完成实际修复或核实后，在 Run 的**管理者 Agent → Resume** 进入管理者，说明节点、观察依据、修复内容、产物位置、限制与想要的处理方式。不要把「继续」这种含糊表达当作另起执行的许可。管理者须先查最新 status，再落实准入允许的明确动作。
5. 阅读管理者工具结果，再回 workflow **刷新 Run**，对照状态、执行/Agent 身份、首次说明、当前适用报告和保留的旧历史。状态动作成功不代表原 Agent 已继续工作、材料已经传给下游或下游已经启动。若结果含已发生效果、保存错误或 `historyError`，先核对已提交事实，不把报错解释成全部回滚，也不盲目重试。

### 四种常见处置

| 现场与向管理者表达的意图 | 管理者应做什么 | 用户回页面核对什么；不能推断什么 |
| --- | --- | --- |
| **原执行可继续**：执行阶段 failed，已在原 node Agent 核实并修复。「A 缺少的源文件已补齐，原 Agent 可以继续；请恢复原执行的跟踪，不要另开执行。」 | 记录人工确认与修复依据，使用 recover。Run paused 也允许；必要的原 Agent 进程恢复另用普通 Resume。 | A 回 running，原执行 ID/Agent 不变，失败历史保留；没有新 Agent、输入重放或自动修复。paused 仍为 paused。需要继续对话时向原 Agent 明确补充指示，recover 不代发。 |
| **确需另起执行**：执行阶段 failed，已检查旧 Agent、部分产物和重复副作用。「A 原执行不能继续，旧结果只作参考；我已核实副作用，同意另起独立执行，保留旧现场。」 | 人工确认后 retry；paused 时先取得恢复派发资格的明确意图并 resume，再 retry。不确定的派发失败必须先核实，不能直接 retry。 | 新执行 ID 与新原生 Agent，旧执行/失败/产物仍保留；新执行可能再次失败，应读其实际效果。旧 Agent 不被终止，副作用不被撤销，旧报告不成为新执行交接依据。 |
| **人工结果已可交接**：执行阶段 failed，人工已实际完成并核对结果。「A 的结果已人工补齐在绝对地址……，限制是……，已确认可交接；请记录人工完成，不再执行。」 | 确认当前 execution 已批准、约定交付已登记且最新报告严格声明 canComplete=true 后，用 complete 的说明记录人工依据；尚无可用声明时由已有关联 node Agent 如实 report，不伪造报告，也不能由管理者单方面或 force 绕过。 | A completed、完成说明可读、依赖满足才出现下游资格；不产生假 report，不自动传材料或派发下游；仅按本次执行的自动关闭选择尝试关闭关联 Tab。pending/派发阶段 failed 不可这样跳过工作。 |
| **仅通知失败**：node report 返回保存成功而通知失败。「报告已保存，报告标识是……；请读取该报告并核对交接，不要因为通知失败重报、重派或回滚。」 | 先 status/collect，再按报告标识读取正文与实际材料；确认后才 complete。node 保留原报告标识与投递错误，不仅因通知/诊断失败重发 report。 | 已保存报告与待办仍在，node 状态不被通知错误改变。collect 只给标识与快照，不含正文；读取/通知/collect 不清除未完成待办。输入已提交也不保证管理者已读或被打断。 |

**派发阶段 failed 先核实，不套用上表的执行恢复。** 有 Tab 不等于已有正确原生 Agent。向管理者分别说明「已确认原 Agent 存在且可跟踪」「已确认没有创建原生 Agent」或「目前无法确认」，并给出证据，由其 reconcile_dispatch：已创建只读核实原目标身份与已有 child；仅 Agent 已知但输入未确认仍保持 failed，不能靠核实放行 retry；未创建且没有已登记 child 才恢复 pending，之后仍需显式 dispatch；不确定保持 failed。不要为取得 pending 而谎报未创建，不把确认参数当成回滚授权。核实不会重发可能遗漏的初始指示或补发材料。

### 角色责任与批准动作矩阵

以下是实际角色 Prompt 应覆盖的内容与工具业务参数审查基准，**不是已注入的声明**。身份与归属必须由共享 Agent 接入上下文和后端真实关联取得；模型不能提供 agentId、Run/角色/执行归属或接收者。工具 description、Task 固定 prompt、本文路径存在或模型碰巧做对，都不能单独证明公共 Prompt 已注入。

| 管理者动作／业务参数 | 准入与状态责任 | 实际执行／交接边界 |
| --- | --- | --- |
| status；无 | 唯一可信管理者；终态仍可查当前快照、ready、blocked、canFinish。 | 读取不是派发授权，后续动作重新检查现场；不修改状态。 |
| prepare_inputs；fileInputs、confirmed、reason | 真实管理者全量替换本 Run 文件绑定；确认时必需项齐全。 | 先读要求与材料、澄清并语义核实；confirmed=true 才表示输入就绪，不自动派发。 |
| dispatch；nodes、可选 dockIds（仅人工动态节点必填） | Run running 且 inputsReady=true，逐项 pending，依赖及结束节点约束均满足。 | 创建独立 execution，按目标启动 Agent、子 Run 或脚本。逐项结果；失败不取消其他项或回滚。 |
| complete；nodeId、reason | Run 未结束，running node 或人工已确认可交接的执行阶段 failed；说明非空，当前 execution 必须 approved=true，最新报告严格 canComplete=true，且约定交付已登记。 | completed 是交接完成并满足依赖，不要求 Agent 退出；不制造报告、传材料或自动派发。 |
| fail；nodeId、reason | Run 未结束、node running；保存执行失败与首次原因。 | 保留原 Agent；不暂停、重试或终止实际执行。 |
| reconcile_dispatch；nodeId、finding、reason | 仅派发阶段 failed；已创建／未创建／不确定按核实事实处理，不接受任意目标状态。 | 原派发目标与身份由系统核实，不由模型自报替换；不创建 Agent 或重放输入。 |
| recover；nodeId、confirmed、reason | 执行阶段 failed、有关联原 Agent、人工确认可继续；paused 也可用。 | 只恢复原执行跟踪，不修复现场、恢复进程、补发指示或撤销失败历史。 |
| retry；nodeId、confirmed、reason、可选 dockId（仅人工动态节点必填） | running Run 且 inputsReady=true 的执行阶段 failed；人工核实同意，派发不确定先核实。 | 独立新执行、新 Agent，完整 task launch config 生效；保留旧事实与副作用，不转用旧报告。 |
| pause；无 | running → paused；等待同 Run 在途完整批次结束后生效。 | 只阻止新执行，已有 node 继续工作/report，管理者仍可核实、recover、complete。 |
| resume；无 | paused → running，只恢复派发资格。 | 不自动 dispatch/retry，也不是普通 Agent Resume。 |
| finish；`map_output`（没有声明文件时可省略） | running/paused 且全部普通工作节点已交接，结束节点（如有）成功派发，按冻结 Map 一次登记全部公开必交文件并显式结束；重复返回首次事实。 | 不等待或终止 Agent，不向父层自动批准、报告、完成或派发。 |
| collect；无 | 当前管理者收取通知，返回 reason、快照与报告标识；不修改 node 状态。 | 按标识读取正文，核实交接后才 complete；不把收取当成已读/完成。 |

管理者须逐项读批次结果、已发生效果及部分生效错误；保留原执行、材料地址与限制，显式选择后续动作。**后端**落实真实角色、当前执行、依赖、状态与持久化约束，不能以模型表现替代这些约束。普通 node Agent 负责实际工作、独立 `approve`（无业务参数）与 `report`（`body`、必填布尔 `can_complete`、可选 `outputs`）：交接可用时写清地址/用法/限制，可以随后继续不影响结果的收尾；report、停轮、退出均不等于 completed。旧执行补充报告必须归原执行，不代表当前新执行完成。pause 不撤回 node 的已有工作。

collect 的正常原因分别是 notification、paused、completed、no-running、timeout；有 running 且无新通知时可等待，不保证有 ready 就即时返回。正常到期不改状态；取消、断线、预算耗尽或读取失败是错误，不是空快照或正常 timeout，不自主重试。管理者若要再检查须明确重新调用；工具中断/Agent 结束须经公共 HTTP 取消等待，整个请求预算大于后端期限（默认后端 90 分钟、调用方建议 91 分钟）。node 对 report 要区分保存失败、保存成功/通知失败和诊断失败，不能仅因通知/诊断失败重报。

## 失败核实、原执行恢复与人工交接

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

失败不等于 Agent 已退出，更不等于运行应暂停。后端不会因派发或执行失败自动 retry、pause、终止 Agent、补发初始指示或传递材料。先读取 status、原 Agent 与三份记录，再请用户核实或修复现场。Run running/paused 均允许以下非启动动作；completed 终态全部拒绝（HTTP 409、`run-terminal`），保留首次 finish 事实。

### 记录执行失败：fail

`POST /api/workflow/manager/fail`：

```json
{"agentId":"<共享接入上下文取得的管理者 Agent 身份>","nodeId":"A","reason":"已核实：缺少上游源文件，原 Agent 暂不能继续"}
```

只有 running node 可首次 fail；`reason` 必须非空。成功保存 `status=failed`、`failure.stage=execution`、`failure.message` 并保留原 execution，不改变 Run 派发资格。Task／Map 保留原 Task、Dock 与真实 Agent；脚本保留固定能力、Dock、lifecycle 及真实输入，不要求或制造 Agent。执行失败不凭空生成启动效果字段；派发失败的 `failure.effects` 仍保留启动时观察到的实际效果。history 的 `action=fail` 包含首次原因、前后状态、执行引用、管理者 actor、操作 ID 与时间。重复 failed 的 fail 返回 `changed=false`，不覆盖首次失败、当前文件或历史，不调用宿主；它也不能把派发失败改成执行失败。pending/completed 首次 fail 返回 `node-not-failable`，空原因返回 `failure-reason-required`。

### 只核实派发失败：reconcile_dispatch

`POST /api/workflow/manager/reconcile_dispatch`：

```json
{"agentId":"<当前管理者身份>","nodeId":"A","finding":"uncertain","reason":"用户尚不能确认原派发是否创建了 Agent"}
```

模型业务参数仅 `nodeId`、`finding`、`reason`；没有任意目标状态或调用者自报 Agent 归属。只有派发阶段 failed 可核实；执行阶段 failed 必须 recover 或确认可交接后 complete，返回 `node-not-dispatch-failed` 防止绕过。非空原因必须说明人工核实依据。

- `finding=uncertain`：当前事实完全保持 failed，保留原失败原因与执行。`changed=false`，history 追加这次不确定核实及依据，但不触发宿主调用或派发。
- `finding=not_created`：人工确认未创建原生 Agent，且没有已登记子 Run，才恢复 pending 并清除当前失败/候选执行；旧执行、原失败与依据仍在 history。已有 `childRunId` 时拒绝 `dispatch-child-already-known`，包括记录初始化失败或 Agent 未启动的子 Run，不能把 Agent 缺席当作 child 不存在。已记录真实 session_id 或 Agent 关联时拒绝 `dispatch-agent-already-known`。pending 只表示再次有资格，不自动 dispatch；已有 Tab 不会被关闭。
- `finding=created`：后端只对**原派发效果中记录的 agent** 调用只读原生身份查询，按原 execution 的宿主类型核实真实会话与原 Dock，不替换已知身份或复用管理者/其他节点身份。嵌套执行核对 child 的父 execution、Task、Dock 与已有关联，冲突返回 `dispatch-child-mismatch`；只在原 child 上补存缺失 manager 关联，再保存原父执行的同一 Agent，不新建 child。跨文件写入不是事务，失败不回滚已保存的另一侧，应重读两侧事实。原执行 ID、Task、Dock、Workspace/Tab/pane/agent 引用不变，不创建 Agent、不提交初始指示、不补发遗漏材料。缺少原派发现实目标或宿主身份不可确认时返回 `dispatch-agent-unverified`，身份/dock 冲突返回 `dispatch-agent-mismatch`。没有尝试提交或已经收到成功提交确认时可恢复 running；**已尝试但没有成功确认时，单独看到 Agent 不证明提交效果，继续保留 failed、原 failure 和 retry 拒绝**，`inputOutcome=rejected/unknown` 也不因核实而改变。无已知原目标不能猜测或编辑记录强行关联。

每次成功核实的 history `action=reconcile_dispatch` 保留 `finding`、依据、原 failure/执行和当前执行引用；仅确实恢复 running 时清空当前 failure，失败历史不删除。created 查询失败不伪造成功，也不自动再查或启动。

### 恢复原执行跟踪：recover

`POST /api/workflow/manager/recover`：

```json
{"agentId":"<当前管理者身份>","nodeId":"A","confirmed":true,"reason":"用户已补齐源文件，确认原 Agent 可继续"}
```

业务参数仅 `nodeId`、`confirmed`、`reason`。只有执行阶段 failed 且有关联原 Agent 才能 recover；派发失败返回 `node-not-recoverable`。人工确认 `confirmed=true` 与非空修复依据缺一不可，否则返回 `recovery-confirmation-required`。成功将原执行跟踪恢复 running、清空当前 failure；原执行 ID/Task/dock/Agent 全部不变，history 保留原 failure、修复说明和 `action=recover`。这不是 Agent Resume，不调用宿主、不重新发起或恢复进程、不补发消息；即使 Run paused 也可执行，不恢复派发资格。已恢复 running 后再次 recover 拒绝，不重复追加成功记录。

### 独立新执行：retry

用户核实原 Agent、失败原因和已发生副作用，明确需要另起工作而非继续原执行时，管理者使用：

```http
POST /api/workflow/manager/retry
Content-Type: application/json

{"agentId":"<共享接入上下文取得的管理者 Agent 身份>","nodeId":"A","confirmed":true,"reason":"用户已检查原 Agent 与部分产物；保留现场，另起独立执行"}
```

模型业务参数为 `nodeId`、`confirmed` 和非空 `reason`；人工动态 Dock 节点须显式提供 `dockId`；输入驱动节点重新读取本次材料，与固定节点一样不得提供覆盖。身份仍由 Session 自动取得。仅 **running Run 中的执行阶段 failed** 可以 retry。`confirmed=true` 是人工核实/同意的记录，不是自动安全判断或回滚授权。缺确认或空依据返回 HTTP 409、`retry-confirmation-required`；pending/running/completed node 返回 `node-not-retryable`。paused 明确返回 `run-paused`，必须先显式 resume；resume 本身不创建 Agent。终态优先返回 `run-terminal`。旧 node Agent、无关联身份和额外 Run/执行/角色字段不能调用管理者动作。

派发阶段 failed 返回 `dispatch-reconciliation-required`，包括未知原生身份的异常窗口：先 reconcile_dispatch，不以 retry 的 confirmed 代替核实。确认未创建且无已登记 child 才恢复 pending，之后另行 dispatch；确认原 Agent 已创建并满足提交效果条件才恢复原执行 running，若核实该执行无法继续，再 fail 记录执行失败后选择 retry。只有 Agent 已知但输入结果未确认时仍保持派发 failed，不获得 blind retry 资格。不确定保持 failed，不盲目启动另一 Agent。若原执行可继续，使用 recover，不是 retry。

retry 复用首次 dispatch 的完整启动路径：当前 node → Bot → 普通 Task 的 task launch config/env config，并按执行上下文选择角色（普通工作节点加载对应宿主的 node-agent，结束节点不加载）、定义 Dock、已保存管理者的实际 Workspace ID，创建独立新原生 Agent。model/thinking、初始 Skill、Task 固定 prompt 与 node.input 按原有组合规则全部生效，不只重放 node.input。实际目标不可用就失败，不回退目录或 Workspace。新身份不得复用管理者、当前执行或任何保留旧执行的身份；真实新关联保存成功前绝不提交初始指示。不会结束旧 Agent、撤销产物、清理现场、转发旧报告或自动派发下游。

当前 `snapshot.nodes.<nodeId>.execution/failure` 只属于新尝试；`previousExecutions` 依次保留每次被替代执行及当时的 failure，当前事实读取不依赖 history 重放。首次节点的该数组为空。解析目标失败的新尝试仍有独立执行 ID，并保留原来源 Task/dock 引用用于解释失败；它不是可用目标或自动回退。`history.jsonl` 追加 `action=retry`、管理者 actor、依据、`previousExecution/previousFailure` 和新 `execution/failure`，不覆盖既有 dispatch/fail/报告历史。

正常返回 HTTP 200，包含 `result` 与 status 相同的 `snapshot/ready/blocked/canFinish/reports/pendingReports`。`result.status` 为 running 或 failed；失败有 `failure.stage/message/effects`，实际新 `execution`、可得新 Agent、`persistenceError`、`historyError`。即使外部新 Agent 已启动而身份查询、关联保存或指示提交失败，也不把错误归到旧执行、不声称外部回滚。关联保存失败且失败事实也未能落盘时，snapshot 保持最后已提交的旧事实，result 与诊断保留新尝试和外部效果；不要因旧快照仍 failed 就盲目 retry。确认新 Agent 与磁盘后，按实际事实处理。普通读取/内部失败返回 `retry-failed` 或 `retry-internal`，不是自动重试许可。状态已提交而 history 追加失败仍是部分生效，不回滚新执行。

旧执行 Agent 可以继续 report；后端按持久保留的原执行身份归属，记录原 executionId/from，不把它伪装成新执行报告。旧/新/旧/新的交错报告全部追加到 messages.jsonl，status 的 reports 保留完整正文历史；pendingReports 只按每个 node 的**当前适用执行**汇总最新报告 ID，不按全局最新时间选择。retry 后旧报告不能成为新执行待办，也不能完成新执行；新执行仍须管理者核实其结果并显式 complete。completed 后旧/新补充报告均不重开待办或 Run。

用户处理路径：进入已关联管理者 Agent → 说明已核实的旧 Agent、产物位置、限制和另起执行意图 → 观察管理者 retry 结果的新执行/新 Agent 与保留的旧事实。不要手填 agentId、编辑运行记录、为了获得 pending 状态而谎报原 Agent 未创建。manager-chat 的公共 `PromptDeclaration` / `first-enabled-run` 必须注入上述 recover/retry 区别、人工确认、暂停/终态拒绝及部分生效语义；node-agent 必须说明旧执行 report 只补历史，不能完成当前新执行。本仓库交付 HTTP 和运行说明；metadata 指定的外部角色入口未部署时，真实角色工具/Prompt/Herdr/omp 验收仍未完成。

### 人工已处理且确实可交接

用户已人工补齐结果且确认可交接、当前 execution 已批准且约定交付已登记，并且最新报告严格声明 `canComplete=true` 时，管理者可对执行阶段 failed 显式调用上文 `complete`，用非空 reason 写清结果地址、限制与人工处理依据。pending/派发 failed 不能这样跳过核实。该动作只完成状态交接、解除依赖，不产生 report、不补发材料、不启动下游；仅按本次执行的自动关闭选择尝试关闭关联 Tab；失败和原执行历史仍可读。缺少当前 true 声明时必须先在**已有关联的 node Agent** 使用现有 report 如实声明完成情况、地址与限制，管理者单方面判断不能绕过门禁；completed 后补充报告不重新打开待办。管理者须在后续显式 dispatch 下游时自行提供所需材料，不依赖新增消息工具或自动传播。

### 错误、调用者与用户处理路径

上述 HTTP 只接受同机、有效接入且唯一关联当前管理者的 agent_id；角色扩展必须从共享 Agent 接入上下文取得身份和凭据，模型和用户不填写身份/Run/角色/归属。未知字段、无效 finding 或缺少必要参数明确拒绝，不存在任意状态后门。成功返回与 complete 相同的查询字段、`changed`、`historyError`。状态写入失败返回 HTTP 500、`fail-failed` / `recover-failed` / `reconcile-dispatch-failed`，不采用候选状态或追加成功历史；状态已提交但历史追加失败时保留生效快照并返回非空 `historyError`，不假称全部未生效或自动重试。

用户从 workflow 查看 Run/node，进入已关联管理者 Agent 表达意图，而不是手填工具参数或编辑运行文件：

1. 派发失败：查看已发生效果与原 Agent → 必要时普通 Resume 进入已存在 Agent → 核实「已创建 / 未创建 / 不确定」→ 将结论和依据告诉管理者，由其 reconcile_dispatch。不确定继续 failed，不盲目重复 dispatch。
2. 执行失败：确认原 Agent 和当前原因 → 人工修复现场 → 告诉管理者「已修复，继续跟踪原执行」，由其 recover；需要恢复原生 Agent 进程时另用普通 Resume，它不代替 recover 或接管 Run。
3. 人工处理后已可交接：告诉管理者结果地址、限制与确认依据，原 Agent 先提交如实的当前 true 报告，再由管理者显式 complete；缺少当前 true 时拒绝，不制造假报告。下游只获得资格，管理者必须再显式决定派发。

## 暂停新执行与恢复派发资格

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

管理者的 `pause` / `resume` 都没有模型业务参数。传输正文仅由公共 Session 能力提供真实身份，后端仍按唯一管理者关联与同机来源检查；node、未关联身份及额外的 Run/node/角色字段不能借此修改状态：

```http
POST /api/workflow/manager/pause
Content-Type: application/json

{"agentId":"<共享接入上下文取得的管理者 Agent 身份>"}
```

`resume` 使用相同正文，路径为 `POST /api/workflow/manager/resume`。不要把普通 Agent 的 **Resume**（定位或恢复原生对话）当作此状态动作；普通 Resume 不接管 Run，也不恢复派发资格。

- `pause` 将 running Run 转为 paused，排在同 Run 已接受的完整派发批次之后生效。它不关闭或终止任何 Agent、不等待它们停轮或退出。生效后 `ready=[]`，新 dispatch 的逐项结果为 `rejected`，原因含 `Run 状态为 paused`，不产生宿主启动调用。
- 已有执行仍可 report，管理者仍可在确认可交接后 complete。报告仍只通知管理者，不自动完成。paused Run 满足完成条件（普通工作节点全部 completed，结束节点如有则已成功派发）后可以直接 finish，无需先 resume，活动 Agent 不阻止成功。
- `resume` 只将 paused Run 转回 running，重新给出由当前事实与依赖派生的 `ready` / `blocked`。它不自动 dispatch、retry、补发输入或终止已有 Agent；管理者必须另外显式选择目标并 dispatch。
- 已在目标状态时重复 pause/resume 返回 `changed=false` 与当前查询字段，不重写当前记录、不覆盖首次操作 ID/时间/actor、不重复追加成功历史，也不产生外部调用。一次真正的反向转换后再次调用是新的显式状态动作，不是重复请求。
- completed 终态的 pause/resume 返回 HTTP 409、`code=run-terminal`、`changed=false` 和当前查询字段，不改变首次 finish 事实。重复 finish 仍返回首次结果。

成功动作返回与 complete/finish 相同的 `snapshot`、`ready`、`blocked`、`canFinish`、`reports`、`pendingReports`、`changed` 与 `historyError`。当前状态在 `run.json`，首次生效转换在 `history.jsonl` 中保留 `id`、`at`、真实管理者 `actor`、`action=pause/resume`、`before`、`after`。所有检查、写入和返回快照沿用同 Run 动作串行边界；文件锁不跨宿主调用。当前事实保存失败返回 HTTP 500、`pause-failed` / `resume-failed`，不采用未提交状态、不追加成功历史；历史追加失败则如实返回已生效状态和非空 `historyError`，不回滚、不自动修复或重试。

### 完整批次与并发调用

同 Run 的业务串行边界覆盖**整个显式派发数组**（包括逐项拒绝、启动失败、其余目标的实际启动及最终结果/快照），不是只覆盖某个 node 或一次文件写入。在途批次 `[A,B]` 尚未返回时提交 pause，pause 不能在 A 与 B 之间生效，也不能撤回 B 或终止 A；它在完整批次之后检查最新事实并保存 paused。批次响应仍描述该批次完成时的 running Run，后续 pause 响应描述 paused Run，两个响应都保留已启动 A/B 的事实，不互相覆盖。等待中的后续 dispatch 同样重新检查最新状态与依赖；先前 status 的 ready 或等待前的 pending 不是启动授权。

文件协调与业务排队不同：宿主启动/输入受阻时，同 Run 的只读 status 仍可读取**已提交**记录（例如初始输入尚未确认，节点仍 pending，但真实 Agent 关联已保存），不保证只读查询会等到整批完成。不要把这个中间快照当作可以绕过排队的理由。独立 Run 的动作不排在本 Run 的批次或 pause 后面；已启动 Agent 的活动上报也不受这条业务队列控制。节点 report/管理者 complete 等需要修改本 Run 业务事实的动作仍在同 Run 边界排队，不能把“Agent 继续工作”理解为业务写入可以穿插进批次。

遇到慢派发时，用户应保留现有 Agent 与现场，等待批次结果和 pause 的明确回执，不关闭 Tab、编辑记录或根据旧 ready 重发。manager-chat 应说明这些顺序及中间查询的含义；node-agent 应继续自己的工作/报告职责，不把管理者提交 pause 当作撤回已有任务。宿主报错、当前事实保存失败与历史部分失败继续按原有明确反馈处理，不通过自动重试或假快照隐藏问题。

### 用户与管理者操作指引

人类需要处理现场时，先从 workflow 查看 Run 与节点事实并进入已关联的管理者 Agent，表达「暂停新派发」；由管理者调用 pause，而不是退出所有节点 Agent、关闭 Tab 或直接编辑运行文件。已有 node 可以继续提交含结果地址与限制的 report，管理者可以确认 complete；暂停不表示工作已经完成。处理后表达「恢复派发资格」，由管理者 resume、重新读取状态并决定下一次显式 dispatch。不要将 resume 工具成功当作下游已启动。若全部工作已交接，直接 finish，不必为结束而恢复派发。

## 节点报告与独立通知

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

Map node 的可选 `auto_approved` 只接受布尔，省略默认 true；派发时冻结为 `execution.autoApproved`，初始 `approved=false`、`approvalSource=null`。自动模式仍须执行者主动 approve，不能派发即批准；人工模式只有官方宿主原生确认中的显式 Yes 才提交 manual 来源。原生确认只询问“当前会话的成果是否已达到预期，可以交接并推进后续流程？”，不要求成果说明、报告或文件；普通聊天同意与报告声称批准均不能替代。人工确认没有倒计时。拒绝、取消、原生会话切换、接入失效或无 UI 时，不提交批准，不把节点标为 failed，也不自动重试。HTTP 的同机调用只能验证后端事实，不证明原生 Yes。

恢复原 Agent、recover 和派发核实沿用已保存执行模式与批准事实，不从当前 Map 改写；retry 是新执行，读取该 Run 的 Map 副本并重新从未批准开始，不继承旧批准或旧报告的完成资格。旧 execution 的模式、批准及报告仍保留；在途旧提交即使 retry 后才结束，也不能批准新 execution。正文与材料不冻结，批准后修改或报告不自动撤销批准；最新报告为 false 时仍拒绝 complete。

批准只在持久写入成功后返回成功。真实存储失败返回 `approval-save-failed` 并保留底层错误，公开读取仍未批准，不能以失败响应、日志或尚未保存的内存对象绕过 complete 门禁。同次重复／并发批准只有一次 `changed:true`，不产生额外报告、通知、完成或派发。确认发生在宿主，不占用后端 Run 操作资格；同 Run 查询、报告及无依赖分支不必等用户确认。

后端进程退出后，公开 Run 详情仍可读取同次 execution 的冻结模式、批准及来源；重启不重放业务输入、不接管旧 Run，也不为旧 Agent 新增批准或管理权限。原 Agent 的合法恢复与后端重启后的只读历史是不同边界。无旧 Run 字段适配、静默补批准或历史改写；不承诺继续或呈现旧版本 Run。

报告发送完全独立：批准前后都可 report，不需要原生发送确认，不改变批准；approve 不制造报告或通知 manager。正常成果交接由 node-agent 先 approve、后 report，后端不强制排序。manager complete 另行要求批准、当前最新 canComplete=true 和全部约定交付登记；批准本身不会 complete、dispatch 或 finish。结束节点不批准、不伪造 approved=true，由管理者显式 finish。`chief_report` 和 `chief_resend_report` 每次发送前都要单独确认，等待用户选择没有时间限制。直接委派 Map 的 chief 报告按本次 `outputRule` 从已结束 Run 的公开成果取得所需文件，不接受路径覆盖，也不会自动 finish，见 [chief 报告保存与通知](usage.md#chief-报告保存与通知)。

已关联的 node Agent 用一次 `report` 提交简短 `body`、必填 boolean `can_complete` 和可选 `outputs` 数组（每项 `id` 与本机绝对文件地址 `path`）；toolkit 应映射为 HTTP 的 camelCase `canComplete`。正文说明完成情况、阻塞、限制、部分效果及需要的干预，不重复完整成果。普通 Task 的业务文件由 node 或外部程序生成，通过 `outputs` 登记；无文件约定的工作也可声明 true。子 manager 不传地址，正式交接时报告从已结束子 Run 取得公开成果；进度报告可无文件。两类角色都不自报 Run、node、执行 ID 或接收者。角色扩展须从 toolkit 公共 Session 能力取得当前原生身份，并调用：

```http
POST /api/workflow/node/report
Content-Type: application/json

{"agentId":"<共享接入上下文取得的 Agent 身份>","body":"结果已生成；限制与干预说明","canComplete":true,"outputs":[{"id":"summary","path":"C:\\results\\summary.md"}]}
```

新请求必须提供字符串 `body` 和严格 boolean `canComplete`；缺字段、null、字符串布尔值等错误类型明确拒绝，不保存报告，不为旧请求默认放行。`outputs` 若提供必须是 `{id,path}` 对象数组；`id` 必须非空、不重复且属于本次执行冻结的 `outputRule`，所有 `path` 必须为本机绝对地址且不含 NUL。旧对象格式、未知字段、未声明／重复 ID、相对地址或错误类型拒绝整次报告，不部分保存。省略或空数组不删除已有 ID，不增加删除协议；可发送无输出的进度或失败报告。普通 Task 报告缺少约定 ID 不阻止 report，但会阻止管理者首次 complete；子 Map 的报告由后端取得完整父层子集，不接受地址覆盖。完整门禁见[显式交接完成](../../docs#显式交接完成与结束-run)。沿用无查询参数、1 MiB 请求上限及同机来源限制。

后端按当前后端已管理 Run 的真实 node 执行关联归属，拒绝无关联、没有合法父 execution 节点角色的管理者身份、重复关联及调用方填写的 `runId`、`nodeId`、`from`、`to`、旧 `source`／`target` 等额外字段。系统生成报告 `id`、`at`、`type=report`，保存 `runId`、`nodeId`、`executionId`、真实发送方 `from` 和同 Run 管理者接收方 `to`。agentId 不是模型参数，也不是秘密凭据；同机信任限制与 manager 工具相同。重启后的旧 Run 不接受 report。

节点交接登记来自 `messages.jsonl` 中报告的 `outputs` 数组。普通 Task 同一 Run/node/execution 按追加顺序按 ID 累积覆盖，例如 A=a1/B=b1 → 仅 A=a2 → 省略 outputs，得到 A=a2/B=b1。子 Map 的正式交接地址只从其已保存的 `mapOutput.files` 取得，进度报告既不登记也不覆盖这些地址。新 execution 不继承旧集合，保留的旧执行报告仍归旧 execution。Run 当前事实、背景、目录或状态索引不另存登记副本；派生查询不成为独立权威存储。普通 Task 报告登记仅校验地址表达，不读取或检查文件存在、可读性或业务质量；同卷、异卷及 Dock 外地址可登记。Map 公开成果的可读性由 finish 检查。节点下游在派发前仍检查所需文件可读；这些动作均不复制、移动或发布业务文件。历史报告缺 `canComplete`／`outputs` 保持可读，不补出 true 或输出集合，也不因此恢复旧 Run 的写入／管理资格。

每次成功提交都在 `messages.jsonl` 追加独立报告，包括同一执行的重复报告；不修改 `run.json` 或执行历史，不自动完成、暂停、重试或派发。暂停或已完成现场的当前关联 node 仍可补充事实，不重新打开已完成工作。报告记录缺失、损坏或尾部没有换行时明确报错，不当空文件重建、不截断后继续写。

pi-durable 确认报告保存后，只通知这次 Map 调用对应的管理会话。通知标出 Run、node、报告 ID 和报告正文。同一报告 ID 至多通知一次；无法确认管理会话时不转给当前可见会话、chief 或终端。通知提交不表示已阅读、已完成交接或必然打断正在进行的工作。

返回结果分阶段解释：

- 保存失败：HTTP 500，`code=report-save-failed`、`saved=false`、`notification.status=not-attempted`；不生成报告待办、不调用 Herdr。
- 保存成功：HTTP 200，`saved=true` 及系统生成的完整 `report`；`notification.status` 为 `submitted`（已提交）、`failed`（明确拒绝）、`uncertain`（结果未知）或 `not-attempted`（未尝试），`reason` 说明原因。投递等待时，已保存报告已可直接读取，不必等待通知完成。
- 诊断单独返回 `diagnostic.status=written|failed`。诊断写入失败也不撤销报告、不重投、不暂停。不因诊断失败把已保存报告假报为保存失败。

**仅通知失败或诊断失败时不要重发 report。** 已保存事实仍在，管理者应直接读报告并显式处理交接；report、停轮和退出 Agent 都不代表 node completed。确有新的结果或需要更正正文时可以再 report，会产生新的独立历史，不覆盖旧记录。

Run 详情返回 `reports` 完整追加历史及 `pendingReports`（node ID → 最新适用报告 ID），manager status/dispatch 的快照同样提供这些字段。待办仅取当前执行、当前仍可交接完成的 node（running，或 execution 阶段 failed）；completed 不列为待办。按追加顺序取同一 node 当前执行的最新报告，不借旧执行完成新执行。连续读取和通知提交都不清除待办。这是保存记录的派生视图，不是第四份业务记录；collect 的等待与检查语义应由 collect 能力单独验收。

投递诊断使用 JSON stderr 记录 `event=workflow-report-delivery`、Run、报告 ID、完整目标 Agent 引用、`result` 及类型化 `reason`，不记录正文或可能回显正文的宿主错误详情。调用者从通知返回值取得本次提交结果。诊断不写入三份业务记录，也不成为重试队列。

## 收取报告、等待与取消

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

管理者角色的 `collect` 没有必填业务参数。角色扩展必须从共享接入上下文取得当前 Agent 身份和 token，而不是让模型填 Run/node/执行 ID。后端入口是 `POST /api/workflow/manager/collect`，传输体仅为 `{"agentId":"当前 Agent 身份"}`；身份必须唯一关联到本后端当前管理的 Run。未知/node 身份拒绝，额外业务字段拒绝；不接受自报归属。后端重启不恢复检查位置或等待者，旧 Run 不因存在已保存报告获得 collect 资格。

成功结果包括 `reason`、`snapshot`、`pendingReports`（node ID → 最新适用报告 ID），以及与 status 相同的 `ready`、`blocked`、`canFinish`。**collect 不返回 `reports`，也不重复报告正文。** 管理者按标识读取已传入的 `messages.jsonl` 或 Run 详情，然后亲自核对交接材料；通知检查不是已读回执，也不是 complete。连续 collect 不会清除尚未完成的待办。

| `reason` | 现场与下一步 |
| --- | --- |
| `paused` | Run 已暂停，立即返回当前快照；已有 Agent 可以继续 report/交接。由管理者决定后续 complete、resume 或满足条件后 finish。 |
| `completed` | Run 已显式结束，立即返回终态快照；不重新打开工作。 |
| `notification` | 至少一份保存成功的报告尚未经过 collect 检查；返回最新现场，通知可以合并，待办按 node 汇总。 |
| `no-running` | 没有未检查通知，也没有 running node，避免无限空等；根据 ready/blocked 显式派发、处理失败或 finish。 |
| `timeout` | 等待正常到期；返回当时快照，不把 Run/node 改成 failed/paused，不自主派发或重试。 |

暂停/结束优先返回自身原因；这些成功快照也检查此前已有通知。通知 generation 与检查位置仅在内存，无人等待时仍保留；报告必须先保存才产生通知，不依赖 Herdr 正文投递完成。一次检查只覆盖同一操作入口内的已保存现场，检查后的新通知留给后续 collect。状态变更可以唤醒等待以重新检查，但不能冒充报告通知。已检查通知后，即使 `pendingReports` 仍保留同一报告，只要仍有 running node 就继续等待新通知；门禁拒绝不增加 generation，不使等待立即返回。管理者遇到 false 或缺失声明时应等待后续真实报告，不反复对同一报告 complete。不额外规定“有 ready node 就必须立即返回”：仍有 running node、无新通知时可以等待。

后端通过既有服务配置 `[scheduler].collect_wait_seconds` 设定等待上限，默认 **5400 秒（90 分钟）**，正整数、最大 4294967295。更改后重启生效。等待不占用文件锁或 Run 状态操作入口；pause、complete 与 report 不需等 collect 到期。不存在 collect 游标文件、持久等待者、后台补投或业务轮询循环。

调用方公共 HTTP 的**整个请求预算必须大于后端期限**，默认建议 `timeoutMs=5460000`（91 分钟）；短配置如后端 1 秒，调用方可用 3 秒。不要复用 connect-argo 的短上报预算。HTTP 200 响应头可能先于等待结果到达，只有完整、合法 JSON 正文才是成功快照。等待阶段发生读取故障时后端终止未完成的响应体，不生成正常 timeout 或空快照；初始检查失败返回明确错误。调用方遇到取消、断线、预算耗尽或读取失败必须反馈错误，**不自主重试、不伪造正常结果、不据此改变运行状态**。需要再检查时由管理者明确发起新的 collect。

### 角色调用方及公共能力的部署边界

后端等待由 HTTP 响应体持有，不派生脱离请求的任务；真实连接断开会释放等待和通知接收者，随后新请求仍能收取新的通知。工具中断与 Agent 结束必须经 toolkit 公共 HTTP 的调用方取消能力断开正在进行的请求；取消不保证取得任何快照。manager-chat 的公共 `PromptDeclaration` / `first-enabled-run` 应注入上述原因、交接核实责任、预算与取消/网络错误处理，不以工具 description 代替实际注入。

## 启动失败

> 历史记录说明。当前操作见[文件交接约定](#统一文件交接约定)。

初始化失败不启动 Agent。原生身份或关联保存失败不提前提交指示。已启动的 Tab/agent 不会被假报回滚；初始指示提交失败也不代表外部端绝无接收效果。详情列出可得的 Workspace、Tab、pane、agent 及原生身份，说明哪些步骤已确认完成。先核实这些引用，再处理现场；不要盲目再次发起，异常窗口不承诺完整幂等。

管理者启动错误只保存在当前后端内存，刷新仍能查询。诊断输出包含 Run、失败阶段及已发生效果，不重复本次要求正文。错误不写入业务历史；后端重启后不重建页面错误，只保留持久事实与既有诊断。没有自动重试、自动关闭 Agent 或自动派发节点。

</details>
