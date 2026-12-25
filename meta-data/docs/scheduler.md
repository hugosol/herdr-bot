# scheduler 使用与参考

在 **scheduler** 中编辑 Map 和节点。**检查** 只分析定义。两个视图都可通过 **发起 Map** 核对参数并确认发起。管理者使用 pi-durable，普通 Task 节点使用 Pi 或 OMP。

## 对照节点与文件

选中 Map 后，**节点视图**显示前置依赖。选择节点可阅读节点输入消息和 Task 固定指示，展开 **更多配置** 查看前置和后继。节点图和列表的两个图标分别表示成果批准和完成后的关闭策略。黄色表示自动批准或自动关闭，蓝色表示需要人工批准。点详情中的当前策略可切换，点 **保存** 后生效。

切到**文件流转**，从列表或画布选择变量，在「文件来源」和「使用此文件的节点」核对节点的输出名和输入名。「流程输入」和「流程交付」对应 Map 的公开输入和公开输出。点连线上的工作名称可突出整组输入与输出，不会换掉当前文件详情。连线只表示定义声明的交接，不表示执行顺序、实际读写或文件版本。

文件流转同时展开所有直接子 Map。边界标注公开形参，同一文件只画一次。选择**进入**继续查看下一层；点面包屑返回原来的位置。没有变量的子 Map 不能进入，可从目录把它作为根打开。未引用的变量单独列出；「无下游引用」和「父级未接收」都不是错误。遇到解析错误，可回节点视图使用**检查**。

切换视图会保留两边各自的选择和画布位置。有未保存修改时，确认放弃才会切换。保存成功或主动刷新会让文件流转回到根 Map；从目录选择另一张 Map 会同时更换两边的根。

## TypeScript 脚本目标的表示契约

[ADR 0019](../../docs/adr/0019-rust-script-bots.md) 的脚本目标字段为 `script`，例如 `create-blank-bot.ts`、`save-bot-guides.ts` 或用户自己的 `tools/export.ts`。路径相对配置 Bot 目录旁的 `scripts`（默认 `meta-data/scripts`），使用 `/` 分隔，不允许绝对路径、空段、`.`、`..`、反斜杠或冒号，扩展名为 `.ts`。与 `task_id`、`map_file` 按非 null 值两两互斥；均无值是不可运行草稿。定义保存检查形状，预检／派发检查实际脚本文件。

部署者须先准备 Bun 和脚本依赖。宿主动态加载可信 TypeScript，不自动安装依赖，也不提供沙箱。脚本节点的 `input_message` 传给 `context.input`。命名输入一律通过 `context.inputs` 传文件地址。脚本节点使用 `auto_approved: true` 和 `auto_close: false`，不能指定 `manager_task_id` 或充当结束节点。成功须交齐本地成果，管理者确认完成后才建立绑定。见[脚本编写示例](usage.md#动态-typescript-脚本)、[JSON Schema](contracts/script-bots.schema.json) 和 [JSONL 实例](contracts/script-bots.examples.jsonl)。

## 定义职责与唯一格式

| 对象 | 字段与职责 |
| --- | --- |
| Map | 必填字符串 `title`、`description`，数组 `variables` 和对象 `nodes`。节点 ID 是 `nodes` 的键。可选 `inputs`、`outputs` 定义公开接口。`default_manager_task_id` 和 `default_dock` 提供发起默认选择。 |
| node | 必填字符串 `title`、`bot_id`、`input_message`，执行位置 `dock` 和字符串数组 `blocked_by`。可选 `inputs` 和 `outputs` 使用节点自己的名称。`auto_approved` 默认 true，`auto_close`、`end_node` 默认 false。Map 型节点用 `manager_task_id` 指定 pi-durable 管理者 Task。 |
| Bot | 必需 `id`、`name`、`when`、`description`、`input_rule`、`output_rule` 字符串；可选 `task_id`（Map 节点用普通 Task，[Trigger](usage.md#启动时发起-chief-对话) 也可用 pi-durable chief Task）、`map_file`（目录内确切 Map JSON 文件名）或 `script`（scripts 目录内的相对 .ts 路径），三者互斥，也可都未绑定。跨 Map 共享，只保存目标引用，不复制定义。 |
| Task | 发起 Agent 的可复用预设，持有 `harness`、task launch config 与 env config；不嵌入 Map、node 或 Bot。 |
| Agent | 实际对话与原生会话身份，不写进静态定义。执行身份、报告、状态和历史不属于 Map 或 Bot。 |

Bot 的四个摘要字段不作为执行指令注入目标 Agent。Map 节点按 Bot 绑定解析目标。[Trigger](usage.md#规则保存的内容) 则保存选定的目标和参数，Bot 改绑不更新已有规则。编写或联合调整 Bot、Task、Map/node 与关联文档时，按[提示词信息归属与 DRY](prompt-information-ownership.md)归位信息并核对执行侧实际可达性。

Task、Bot、Map 可用顶层 `group` 分组。Map 中省略该字段表示未分组。名称区分大小写，非空且不能带首尾空白。分组不影响引用与运行。见[定义分组](usage.md#taskbot-与-map-分组)。

下面的 Map 先根据材料写检查记录，再原地修订记录。`prepare` 用本地成果名 `notes` 报告新文件，`review` 按本地输入名 `draft` 读取同一文件。管理者结束时以 `report` 交付它。示例假定对应的 Bot、Task、Dock 和默认文件已就绪。

```json
{
  "title": "核对工作材料",
  "description": "根据审阅规范整理检查记录，保留原始材料。",
  "variables": [
    {"id":"source", "description":"原始材料"},
    {"id":"focus", "description":"检查重点", "default":{"text":"检查数字"}},
    {"id":"guide", "description":"审阅规范", "default":{"path":"docs/review.md"}},
    {"id":"record", "description":"检查记录"}
  ],
  "inputs": {
    "brief":{"variable":"source", "mode":"file", "required":true},
    "priorities":{"variable":"focus", "mode":"text", "required":false}
  },
  "outputs": {"report":"record"},
  "nodes": {
    "prepare": {
      "title":"撰写", "bot_id":"review-work", "dock":"default/review",
      "input_message":"根据检查重点撰写检查记录，另存新文件。",
      "inputs":{"original":"source", "focus":"focus"},
      "outputs":{"notes":"record"}, "blocked_by":[]
    },
    "review": {
      "title":"复核", "bot_id":"review-work", "dock":"default/review",
      "input_message":"依据规范复核记录，直接修订记录文件。",
      "inputs":{"draft":"record", "rules":"guide", "original":"source"},
      "outputs":{}, "blocked_by":["prepare"]
    }
  }
}
```

共享 Bot 是独立文件，节点按 `id` 关联，不按文件名查找：


```json
{
  "id": "review-work",
  "name": "核对工作材料",
  "when": "需要对照要求核对材料时。",
  "description": "## 能力职责\n编写或复核记录，不修改原始材料。",
  "input_rule": "核对范围及可读的原始材料。",
  "output_rule": "差异说明、依据与未确认事项。",
  "task_id": "review-node-task"
}
```

四个字段均必填字符串，可以各自为空。`when` 写适用性，`description` 写能力职责与边界，Bot 的 `input_rule`／`output_rule` 写规划用的输入／成果摘要，与 Map 和节点的文件映射不同。编写格式见[四字段编写与表达优化](business-materials.md#四字段编写与表达优化)，保存不解析标题。目标可以全省略或为 null（可保存但不可运行的草稿）；非 null 目标互斥。旧字段不再接受，备份须在在线定义读取范围外，不出现在在线列表且不会回退。

Bot 的 `visible` 是布尔值，表示是否向 chief 开放。省略时默认为 `true`，新建 Bot 也默认开放。`false` 时，chief 的候选目录不返回该 Bot，chief 即使知道其 ID 也不能直接委派；预览后关闭开放，提交委派仍会被拒绝。已经接受的执行不撤销。此字段不限制规划者查询和选用、Map 内部执行、Trigger 或用户手动调用；chief 可以委派开放的上层 Map，由该 Map 执行未开放的内部 Bot。普通 Bot 管理目录始终保留这些定义。

### 节点输入消息

`input_message` 必填，可以是空字符串。写本次业务要求、材料用途和验收条件。明确要原地修改还是另存。Task 固定指示、整次调用的「本次要求」与节点输入消息分别保留。系统按 `outputs` 的本地成果名和对应变量的描述生成交接要求，不修改定义。不要求节点查找生产者、读取整个变量表或指定接收方。普通 Task 节点可用 `skill_args` 给已选择的初始 Skill 传参。详见[提示词信息归属](prompt-information-ownership.md)。

### Map 公开输入与输出规则

- `variables` 必填，允许 `[]`。每项有唯一 `id`，可带纯文本 `description` 和 `default`。变量始终引用文件，没有类型字段。
- `inputs` 以公开输入名为键。每项必须指定 `variable`、`mode` 和布尔 `required`。`file` 让调用者提供已有文件，`text` 让调用者提供一段原文。输入说明取自变量。多个字段分别声明，不使用 JSON 组合参数。文件内容可以是 JSON。
- `outputs` 以公开成果名为键，值为变量 ID。声明即必交。公开输入和输出可以指向同一变量。没有公开文件时省略或写 `{}`。
- 每个变量只有一种初始化来源：一个公开输入、一个独立默认值或一个节点的一项输出。公开输入可带同模式默认值，只在调用者未提供时使用。传入空文本是明确赋值，传入非法值会报错。
- 默认文件写成 `{"path":"docs/review.md","dock_id":"team/docs"}`。路径使用 `/` 分隔，必须位于该 Dock 内，不能是绝对路径或包含越界、链接或重解析点。省略 `dock_id` 时用本次调用的管理者 Dock，不随节点变化。默认文本写成 `{"text":"检查数字"}`。两种形式互斥。

### 文件输入与输出规则

节点 `inputs`、`outputs` 的键是本地形参名，值是本 Map 的变量 ID。即使同名也要写明映射。Map 和节点共四个接口对象，省略都表示 `{}`。名称区分大小写、非空、无首尾空白，同一侧不得重复。不要填路径、来源节点或整个变量表。

多个节点可用同一个变量。节点只要修改已有文件，就在 `inputs` 引用它，不再报告同一文件。若上例改为在原稿上写意见，可移除 `record`，让两个节点都只接收 `source`，将公开输出改为 `{"report":"source"}`。两个节点均不声明输出。若要保留原稿，必须另存文件并绑定不同变量。

`blocked_by` 只表达先后顺序。消费节点的前置链须包含生产节点，间接前置也可以。共享输入不自动建立依赖。Map 不判定谁会修改文件，不分配成果路径，也不授予读写权限。

调用子 Map 时，节点的输入键要匹配子 Map 的公开输入名。接通所有无默认值的必需输入。节点输出键可以选择子 Map 全部、部分或零个公开输出。父子调用传递同一文件，不会将子 Map 的 `text` 输入再写一遍。若子 Map 直接交回原输入，父级继续使用已有变量，不给同一文件再分配变量。

### 动态执行 Dock

| `dock` | 派发位置 |
| --- | --- |
| `"default/review"` | 固定 Dock ID 对应的已登记目录。 |
| `{"type":"dynamic"}` | 本次执行由管理者明确指定。 |
| `{"type":"dynamic","input_id":"location"}` | 从节点本地输入 `location` 所指文件的顶层字符串 `dock_id` 取得。 |

`input_id` 引用本地形参，不是变量 ID。该形参必须保证有值。文件是 JSON 对象，可带其他业务字段，不支持字段选择器或 JSONPath。未登记、不可读或目录无效时拒绝派发，不回退到管理者 Dock。子 Map 的位置只决定子管理者的 Dock。

### 成果批准设置

`auto_approved` 是严格布尔值，不接受字符串或 `null`。`true` 选择自动批准模式，`false` 要求节点 Agent 在原生确认中获得明确 Yes。模式不等于已批准。报告发送不需要确认，批准不代替业务保存授权或管理者交接。正式启动时冻结本次 Map 的模式，派发时保存到 execution；修改来源定义只影响之后准备的 Run。详见[节点报告与独立通知](workflow-runtime.md#节点报告与独立通知)。

### 结束节点

Map 可为一个 node 设置 `end_node: true`（省略为 `false`）。该节点不能声明输出或初始化变量，必须引用普通 Task 型 Bot，不能引用脚本或 Map，也不能有后继节点；其他节点全部 completed 后才可派发，不能只满足部分 `blocked_by` 就提前交给用户。

结束节点成功发起后，manager 可显式 `finish`；不会自动结束 Run。发起失败或其他节点未完成时不能结束。它的 Agent 保留业务输入与已解析材料，但启动与恢复均不加载 node-agent，不要求 report／complete，不自动关闭。Run 的完成表示“已交给用户”，并非 Agent 已完成业务。包含结束节点的 Map 仍可嵌套使用，子 Run 结束后的上报与父层验收沿用原流程。

## 删除 Map 与历史 Run

在节点视图打开标题栏的 **更多 Map 操作**，点 **删除 Map**，核对文件名后确认；取消不发送请求。`POST /api/scheduler/maps/{filename}/delete` 只接受空 JSON 对象 `{}`，只删除这张静态 Map。关联 Run 的副本、事实、报告和父子引用不变，列表和详情仍可查看。此操作也不会停止 Agent 或删除原生对话、共享 Bot、Task 和工作文件。

删除前检查整个 Bot 定义目录。任一 Bot 的 `map_file` 引用本 Map 时，拒绝并显示 Bot ID 与文件位置；不自动解绑。损坏、不可读或链接／重解析点的 JSON 定义以及目录读取失败都不能按无引用处理。

成功后刷新 Map 列表并清空该 Map 的详情和节点选择。格式损坏但能安全识别的 Map 文件也可删除。文件已删除而剩余列表读取失败时分别报告实际效果；响应丢失时刷新核实，不盲目再提交。

## 保存与校验边界

打开、编辑和保存只要求定义结构正确。Map 的 JSON 不接受重复键、未知字段、错误类型或用 `null` 代替合法值。语法或结构错误会标出位置，文件仍留在目录中。保存还会检查路径、文件修订和安全写入。修订冲突时重新加载，不自动合并。

依赖环、悬空引用和不完整的变量映射可以分步修正。即使图无法正常布局，仍可访问能解析的定义。保存成功不代表可以启动。点击 **检查** 或发送只读 `POST /api/scheduler/maps/{name}/check`。`{name}` 是 URL 编码的 Map 文件名，包含 `.json`，无需启动参数。此请求不创建 Run、Agent 或材料，也不改写定义。获准访问该 HTTP 接口的 Agent 使用同一入口。`/api/tools/scheduler/maps` 等 chief 专属定义查询没有向普通节点开放。

例如删除上例的前置依赖后，检查结果包含：

```json
{
  "valid": false,
  "issues": [{
    "code": "variable-producer-not-ancestor", "severity": "error", "target": "node",
    "callChain": ["review.json"], "nodeId": "review", "inputId": "draft", "variableId": "record",
    "message": "节点 review 的输入 draft 引用 record，但生产节点 prepare 不在其前置依赖链中。",
    "suggestion": "补充前置依赖，或改用已有来源的变量。"
  }]
}
```

`issues` 始终是数组。`valid` 表示没有错误。按 `code` 和定位字段处理，不解析中文提示。`callChain` 指出从根 Map 到问题所在子 Map 的调用点。检查会汇总可独立确定的问题。只有当前调用链上重复调用才成环，兄弟节点可以复用子 Map。

| 诊断 | 修正方法 |
| --- | --- |
| `map-read-failed`、`map-structure-invalid` | 核对文件位置、访问权限和字段格式。 |
| `variable-id-duplicate`、`variable-undeclared` | 每份文件只声明一次，逐项校对形参引用。 |
| `variable-source-missing`、`variable-source-conflict`、`variable-default-invalid` | 只保留一个来源，核对默认值模式与相对路径。 |
| `dependency-invalid`、`dependency-cycle`、`variable-producer-not-ancestor` | 修正前置节点、解除环，确保每种合法派发顺序都先生产再消费。 |
| `variable-required-not-guaranteed` | 可选输入若用于必交输出、必需的子输入或动态选址，请增加默认值、改为必填或更换来源。 |
| `variable-file-alias` | 不同变量不能指向同一文件。检查默认路径和跨层原样返回的子 Map 输出。 |
| `node-target-invalid`、`node-dock-input-invalid` | 核对 Bot、Task、节点职责和选址形参。 |
| `child-map-cycle`、`child-input-mismatch`、`child-output-unknown` | 解除递归调用，核对子 Map 公开形参。 |
| `variable-unused`、`optional-input-unused` | 警告，不阻止启动。核对无人使用的内部变量或可选输入。 |

## 从选中 Map 校验启动配置

要为当前 Map 创建 Bot，在 Map 预览中点 **无关联 Bot**。这会打开 `create-bot-v2.json` 的 **发起 Map**，`target_type` 预填 `map`，`target_ref` 预填当前 Map 文件名。两项都可修改。点击入口时若无法读取创建流程，页面会显示错误。

要运行当前 Map，在 **scheduler** 中点击 **发起 Map**。可在弹窗顶部填写单行 **快捷标题**，实时预览管理者的发起名称。留空则自动分配编号。标题只用于命名，不会发给管理者，也不修改 Map。刷新选项、切换管理者 Task 或 Dock、修正发起错误时保留标题，取消后重新发起则清空。

核对管理者 Task、Dock、本次要求和各项公开输入。可修改带入的参数并恢复原值。未提供时才使用默认值，空文本是明确赋值。「本次要求」可留空，不能代替流程参数。必需输入可在发起后由管理者[补交文件](workflow-runtime.md#管理者输入准备)，在此之前不能派发依赖它的节点。

在已登记的 Dock 中浏览文件，或手动填写服务端的绝对路径。用户可指定 Dock 外的文件。Map 定义中的默认文件仍用相对路径；发起时解析为绝对路径，已带入的文件不会随管理者 Dock 切换。已提供但不可读的文件不能当作未提供。

点击 **确认发起** 时检查定义、输入和运行环境。如果定义发生变化，先核对变化，再确认发起。直接发起成功后在 Console 打开管理者会话，不占用 chief 身份。启动结果不明时只核实原请求，不重复发起。子 Map 在实际调用时重新检查，启动检查不保证文件届时可读或内容正确。

### 根 Run 输入绑定

`POST /api/scheduler/maps/review.json/preflight` 和 `POST /api/scheduler/maps/review.json/launch-preview` 共用以下输入。直接发起时，`launch-preview` 还可在请求顶层指定 `quickTitle`，例如 `"quickTitle": "第二章复核"`。返回的 `title` 是完整的发起名称。

```json
{
  "managerTaskId": "review-manager",
  "dock": "default/review",
  "userInput": "只检查第二章。",
  "fileInputs": [{"id":"brief", "path":"D:/work/source.md"}],
  "parameters": {"priorities":"核对表格中的金额"}
}
```

`fileInputs` 的 `path` 是服务器本地绝对文件地址。`parameters` 的值必须是字符串。两者都可省略。输入名必须已声明且模式匹配，同次不能重复。预检通过返回 `{"valid":true}`。拒绝时按 `run-preflight-rejected` 的 `issues` 定位问题。预览返回 `previewId`、`title`、`message` 和 `expiresAt: null`。等待批准没有时间限制。服务重启或发起参数变化后，请重新预览。取得用户批准后，向 `POST /api/workflow/launches/{previewId}/commit` 提交 `{"approved":true}`。若结果未知，使用 `GET /api/workflow/launches/{previewId}` 查询原请求，不要重复发起。

## 目录与定义管理

进入 scheduler 读取服务所在电脑的目录，与当前 Dock 无关。Map 与共享 Bot 属于定义数据，允许纳入 Git，UI 编辑会修改对应文件；node 内保存稳定 Dock ID，由运行所在 server 解析成本机目录。配置可独立省略：

```toml
[scheduler]
map_directory = 'meta-data/workflow-maps'
bot_directory = 'meta-data/bots'
```

默认值如上；普通相对路径按**服务配置文件所在目录**解析，绝对路径也可用；支持 `${core.roots.name}/relative` 前缀引用本机根，详见 [本机根目录](usage.md#本机根目录与解析规则)。首次读取创建缺失目录及父目录，保留已有文件，不安装示例。只扫描直接包含的 JSON 文件（后缀不分大小写），不递归。配置改变需重启，文件内容改变可“刷新全部”。目录创建／读取失败与正常空态分开报告。

Map 以文件名标识，列表优先显示定义中的 `title`；空白或不可读时显示文件名，同名标题不合并。列表按文件修改时间倒序，同时间按文件名升序，刷新重新读取标题与顺序。

选中 Map 后，常驻图显示真实的 `blocked_by` 依赖，包括无连线的节点。B 依赖 A 就画 A → B；边不代表材料流、运行状态、Agent 在线状态或实际调度顺序。静态图可平移并用键盘选择节点，不可拖动改定义或连线。node 明细分开显示本次 `input_message`、关联目标与固定 Task.prompt、成果批准模式、Dock 和命名交接规则。脚本型目标显示脚本路径，Task.prompt 不适用。缺失或不可读的引用给出原因，不沿用旧提示词或捏造配置。空 Map 可查看但不能启动。

Bot 列表（含空态）可新增，预览可修改；当前 Map 可新增 node，选中 node 可修改。ID 独立输入，新增初始为空，修改时只读，JSON 不含顶层 `id`。node 编辑器的 `node_id` 表示 `nodes` 的 key，不在 node 内容中新增字段；Bot ID 由服务端补回。ID 不是文件路径。新草稿使用打包的 [天气 Bot](../../docs/example/bots/weather-capability.json)／[上海 A](../../docs/example/maps/trip-readiness.json)，部署不依赖开发仓库；打开、修改草稿或放弃不写定义，也不自动安装依赖。

Bot 的 `new`／`edit` 页面使用 `save`／`cancel`，node 编辑页按钮不变。Task／Map 选择与 JSON 中的 `task_id`／`map_file` 同步；脚本通过 JSON 的 `script` 字段手工绑定，页面只显示当前路径，不提供固定能力下拉框或脚本管理器。保存前均是草稿，取消沿用未保存确认；非法路径、错类型或冲突不覆盖原定义。Task 列表仍只提供普通 Task，失效引用保留并提示。

显式保存 Bot 使用服务端安全文件名，修改保留原文件名与全局唯一身份；保存 node 只改目标 node，保留 Map 标题、说明、其他 node 和其他文件（当前 Map 排版可变化）。确认保存成功后结束草稿；node 直接使用保存响应中的 Map 更新内容与依赖图，不再额外读取确认同一次保存。Bot 保存不改 Map，所有引用者仍读取同一共享能力。Bot 已保存但后续目录刷新失败时，保留已确认保存的 Bot 内容，明确提示“已保存，但刷新失败”，由用户显式刷新，不重新提交保存。未收到有效保存响应时不能确定是否已写入：保留原始草稿并提示先核实，不宣称未保存，也不自动重试；显式刷新仍须确认放弃未保存改动。

node 冲突版本以整个 Map 为单位，即使另一页面只改 B，旧 A 草稿也拒绝覆盖；Bot 按原文件与原始全文检查。冲突提示重新加载时，先复制要保留的草稿，再放弃并重开；不自动合并或重试。切换对象、tab／server、刷新、返回或浏览器重载前，有未保存改动须确认放弃；取消保留草稿。筛选只改变可见列表，不重新请求或丢弃草稿。没有 Map JSON 编辑、ID 重命名、node 跨 Map 搬移或独立 node 库。

## 安全删除与并发

删除 node 先完整检查所属 Map；有其他 node 依赖它时列出标题与 ID，不能强制、级联或清除依赖。删除 Bot 前检查全部 Map 和 Trigger。仍有 node 或规则引用该 Bot 时不能删除。停用规则或改绑 Bot 都不解除引用；请先修改或删除相关规则。损坏／不可读 Map 或目录错误也是阻塞，不能当成零引用。只有完整检查且无引用才最终确认；取消不提交删除。确认后再次检查身份、原始版本、结构和引用，外部变化则拒绝。成功只删除目标，清除其详情并更新当前列表／图；最后一项删除后显示空态。

同一应用实例协调 Bot 和 node 写入、删除，持锁到最终检查与提交。Bot 删除先提交后，仍可保存引用该缺失 Bot 的 node；这不是允许删除已被引用的 Bot。外部编辑器不参与协调，**避免在页面提交期间编辑相关定义**；不承诺与任意外部写入跨文件原子提交。文件写到一半可报错，写完后显式刷新。不提供撤销、引用迁移或快照。

## 共享 Bot 问题排查

合法 Map 的 node、输入和依赖边不因 Bot 问题而消失；Map 页和 Bot 管理页汇总“Bot 问题”，关联问题显示在 node。单个 Bot 出错不隐藏其他健康定义，也不捏造说明或默认实现。

- **缺失 ID**：检查配置目录、JSON 扩展名以及 `id` 与 `bot_id` 是否一致，文件名不决定身份。
- **读取失败**：错误列出文件名；检查服务进程账户的文件读取权限。不能解析时可能无法推断 ID，node 同时显示缺失 ID。
- **结构无效**：按文件名、字段路径核对 JSON、必需字段、类型、未知旧字段；尤其区分 `when` 与旧 `use_when`，空字符串与漏填／null。
- **重复身份**：多个文件声明同一 ID 时列出全部文件，不任选赢家；即使一个文件无效也保留冲突。修正重复声明。

Map 文件读取或结构解析失败时清除当前图和详情，不把上次成功内容冒充本次；目录仍可选择其他有效 Map。修复后“刷新全部”同时重读列表、当前 Map 和 Bot，保留仍存在的 node 选择并更新其详情；确认 node 已移除时才清除选择并说明原因。切换另一张 Map 不沿用原 node 选择。普通加载、从 Bot 返回和显式刷新统一校验请求归属；较早请求的迟到结果不能覆盖当前 Map、选择或错误。没有自动监听、修复、运行时迁移或跨文件快照。

## HTTP interface 与路径边界

| 方法及路径 | 输入／结果 |
| --- | --- |
| `GET /api/scheduler/maps` | 顶层 Map 文件列表 `files`，按文件名索引的可用标题 `titles` 和分组名 `groups`；未分组文件不进入 `groups`；单个 Map 读取／校验失败不阻断目录 |
| `PATCH /api/scheduler/maps/{filename}/group` | `{group: 字符串或null}` → 更新后的 Map 字段与 `revision` |
| `PATCH /api/scheduler/bots/{id}/group` | `{group: 字符串或null}` → 更新后的 Bot 字段与 `revision` |
| `GET /api/scheduler/maps/{filename}` | 结构解析后的 Map，不表示已通过一致性检查 |
| `GET /api/scheduler/maps/{filename}/inputs` | `variables`、`inputs`、`outputs`、已设的默认管理者和 Dock，以及 revision |
| `POST /api/scheduler/maps/{filename}/inputs` | `{variables,inputs?,outputs?,default_manager_task_id?,default_dock?,revision}` → 更新后 Map |
| `POST /api/scheduler/maps/{filename}/check` | 当前定义的一致性检查，返回 `{valid,issues}` |
| `GET /api/scheduler/bots` | Bot 目录和局部问题 |
| `GET /api/scheduler/bots/new` | 打包草稿，不含 id |
| `POST /api/scheduler/bots/edit` | `{id}` → content、revision |
| `POST /api/scheduler/bots/save` | `{id, content, revision}`；content 是 JSON 字符串；新增 revision 为 null |
| `POST /api/scheduler/bots/check-delete`、`.../delete` | 检查 `{id}`，最终提交 `{id, revision}` |
| `GET /api/scheduler/maps/{filename}/nodes/new` | 打包 A 草稿、所属 Map revision |
| `POST .../nodes/edit` | `{id}` → 真实 node、Map revision |
| `POST .../nodes/save` | `{id, content, revision, create}`；create 是布尔值 |
| `POST .../nodes/check-delete`、`.../nodes/delete` | 检查 `{id}`，最终提交 `{id, revision}` |

revision 为 `{file, original}`，绑定服务端目录内文件名与原始全文，不接受客户端任选路径。失败包含具体 message；不自动覆盖较新定义。读取不接受 Dock、查询参数或请求体。Map filename 只能是顶层 JSON 文件名，拒绝绝对路径、`../`、分隔符和 Windows 文件流名。

目录及各级父路径不跟随符号链接、目录联接或重解析点，目录项也不能越界读取。全部标题、文档、节点输入消息和 Dock 仅作文本显示，不按 HTML、CSS、脚本或 Agent 指令执行；文中路径不触发文件读取或 Agent。浏览、筛选、预览、恢复、刷新不改写现存定义；只有显式保存／确认删除才修改目标。
