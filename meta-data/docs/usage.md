# 使用说明

> **角色入口现状**：pi/omp 的 chief 与 manager Task 及其启动入口已退役；chief 与 Map 管理者只由 pi-durable 提供，节点仍由 pi/omp 执行。本页涉及旧 pi/omp chief/manager、`manager-chat`、`/api/workflow/manager/*` 或 `/api/workflow/runs*` 的段落属于历史参考，不再作为当前执行入口。

本文描述当前实现。connect-bot 的 session 身份、fork 分组和输入就绪新契约见 [ADR 0022](../../docs/adr/0022-session-identity-and-fork-groups.md)，已接受但尚未实现；不能将下文的旧重连、切换规则当作新方案。pi-durable 行为不变。

## 本机根目录与解析规则

- 各根可指向不同磁盘上的绝对目录，也可引用其他根，例如 `data = '${core.roots.project}/.data'`。`${core.roots.name}` 只允许作为路径开头，后接可选的 `/相对位置`；不展开环境变量或提示词。根未定义、循环引用、空路径、非法表达式或指定根文件缺失，都会明确失败。
- 普通相对路径以声明它的配置文件目录为基准。根相对根文件，服务配置路径相对服务 TOML，Task 扩展 `entrypoint` 相对选项目录 TOML。扩展路径交给 agent 前转为绝对路径，不受启动 cwd 或 Chat zone 影响。
- 服务启动时解析根快照。改根或服务路径后重启。Task 选项目录按使用时重新读取，但仍使用本次启动的根快照。
- 裸程序名（如 `herdr`）从 `PATH` 查找；显式程序路径按声明文件解析。Git、Windows 工具和语言服务由本机环境提供。交付的集中 `codebase-memory-mcp` 定义用 `${features.suite.mcp.codebase_memory_mcp}/codebase-memory-mcp.exe` 定位程序，不依赖 PATH。若项目另有原生 `.omp/mcp.json`，它可按 OMP 原生优先级覆盖同名定义，不经过 herdr-bot 的根解析。

## 提示词配置引用

提示词词典已合并为提示词配置引用，不再使用独立文件。服务启动时合并 `herdr-bot.toml` 与 `local_file` 指定的本机 TOML，程序和提示词共用这份已加载配置。项目路径直接引用 `${core.roots.project}`，仅供提示词使用的参考文字可写在本机文件的 `[core.values]`，例如 `${core.values.api_url}`。提示词引用不设置 zone 执行目录，也不修改 Toolkit 扩展的连接配置。不要写入不应暴露给 agent 的密钥。

- Task 固定 prompt、Bot 的 `when`、`description`、`input_rule`、`output_rule`、Map 的 `description` 和 node 的 `input` 保存 `${key}` 原文。引用已加载配置中的标量键，仅替换一次，不递归解释替换值。`$${key}` 输出字面量 `${key}`；临时输入、Run 本次要求、报告和 agent 产物不替换。修改配置后须重启。
- agent 直接读定义仍会看到标签。只有替换前的 Task 固定 prompt 含未转义、完整闭合的 `${key}` 时，系统发起的 Chat（含流程派发）才收到配置读取说明，通过 `GET /api/config` 查询已加载值，不重新读取磁盘文件来猜测生效值。其他消息段、替换值、转义或未闭合标签不触发说明。系统不会改写原定义或自动注入 Bot 能力摘要。
- 引用暂缺键时允许保存定义。发送时遇到未知标签、不可引用的表或数组会报告字段和标签并停止发送，不猜值。非法服务配置或显式指定的本机文件缺失会阻止启动。

## 定义数据与运行数据

Task、Bot、Map 是可复用的定义。页面与手工编辑都写入这些定义，可按需纳入 Git；系统不自动提交。本机路径、固定指令和业务内容未必适合公开。以下为默认值，路径以服务配置文件目录为基准；交付配置用命名根表达同一布局，修改配置后重启。

```toml
[tasks]
storage_file = 'meta-data/tasks.json'
metadata_file = 'meta-data/task-options.toml'

[scheduler]
map_directory = 'meta-data/workflow-maps'
bot_directory = 'meta-data/bots'
run_directory = '.data/workflow-runs'
```

Run、Chat 历史和 zone 登记是本机运行数据，默认在 `.data`。Map 保存[稳定 zone ID 与直接文件引用](../../docs#跨-server-使用-zone-与定义)，由执行 server 的本机登记解析。程序路径与提示词引用共用配置，zone 绑定独立保存；共享定义不意味着同步文件或迁移历史。

## Chat 显示编号与身份

Chat 命名规则支持 `{zone.name}`、`{task.name}`、`{agent}`、`{chat.no}`。`{chat.no}` 是本次发起的六位小写十六进制显示编号，不保证递增或全局唯一；它只参与名称展示，不用于查询、关联或消息投递。

发起预览返回 `chatNo`，手动创建请求原样提交该 `chatNo`，保持预览名称与实际名称一致。创建结果、历史、chief 和 Run 关联中的 `chatId` 仍是持久 Chat 身份，与显示编号无关。

升级时同步更新页面、调用方及现有 Task／Trigger 发起配置中的名称模板，将旧占位符 `{chat.id}` 改为 `{chat.no}`；旧占位符不再展开，旧的预览／创建请求字段不提供别名。已经创建的 Chat 名称、历史身份和原生会话记录不重写。

## pi-durable 的本机认证

裸连 Chat 使用服务配置的 `core.chat.pi-durable.node`、`auth_file` 和 `data_directory`。路径遵循上文的本机 TOML 覆盖、相对路径和 `${core.roots.*}` 引用规则。按[构建与运行](../../README.md#构建与运行)生成 `pi-durable/dist/cli.mjs`，部署到 `${core.roots.project}` 下的同一相对路径。运行时无需 `node_modules`。当前宿主要求 Node `24.18.0`，锁定 `@earendil-works/pi-durable`、`@earendil-works/pi-coding-agent` 和 `@earendil-works/pi-ai` `1.10.0`。

`auth_file` 指向现有 Pi `auth.json`，按 provider 保存带 `key` 的 `api_key` 或 OAuth (`access`、`refresh`、`expires`，毫秒时间戳) 记录；不要把密钥粘贴进服务 TOML。OAuth 刷新由 Pi 锁定并写回同一文件，因此配置 OAuth 时服务需能更新该文件，并在同一目录取得锁。各 Chat 共享这份凭据，不复制 token。若所选模型使用自定义 Pi `models.json`，从认证文件所在目录读取。

缺少所选 provider 的凭据时不会启动 Chat；已初始化的 Chat 也可能在某次请求中遇到 provider 拒绝凭据或 OAuth 刷新失败。已接收用户输入不表示模型已回答。失败不会切换到其他 provider、用模拟回答替代，或把凭据写进页面错误。受控检查验证了 OpenAI-compatible Completions、Radius OAuth 刷新及实际 token 轮换；这不确认真实账号或其模型可用。

## Trigger 页面

在主界面工作组打开 Trigger，与 orchestrate、chat、zone 并列，查看当前配置文件中的触发配置，包括禁用项。列表显示配置 ID、启用状态、Bot 名称、目标类型与名称及触发条件摘要；消息动作显示接收目标。点击一项查看完整触发条件、初始发送信息、zone 及按顺序排列的降级配置。文件输入在编辑发起配置时查看。无法解析的配置或目标引用会显示错误，不代表已生效或执行成功。

点击“新增 Trigger”进入与编辑规则相同的表单。ID 自动生成且不可修改，新规则默认停用，触发条件为“启动时”，主动作为“调用 Bot”，不会自动选择 Bot。保存成功后留在详情；取消或返回列表丢弃新增草稿，不写入配置。新规则的有序降级为空。

在“编辑规则”中可以修改启用状态、触发条件，并将主动作切换为“调用 Bot”或“发送消息”。“编辑发起配置”窗口按 Task、Map、脚本筛选 Bot，并显示对应发起参数。发送消息可以选择当前 chief 或填写精确 Chat ID，并编辑消息正文。chief 的发起与消息投递使用 pi-durable。保存后生效；取消编辑不改变原配置，保存失败保留草稿。有序降级仍只读，编辑主动作不改写已有降级配置。保存规则不会立即执行动作。

新表单用目标默认值预填，用户可以修改；编辑已有配置时回填保存值。窗口确认只更新草稿，最终“保存规则”才校验、写入并更新运行中的规则。校验失败不写文件；配置被其他页面或外部修改时拒绝覆盖，需刷新后重新编辑。取消不保存，也不发起 Bot。

保存的发起配置快照与手动发起、Rerun 使用相同的参数含义，不另设一份 Trigger 专属提示词。pi-durable chief 的快照保存 agent、模型、思考级别、固定指示与命名规则，不包含 Suite、初始 Skill 或 Herdr Workspace；zone、本次输入与文件材料保存在动作中。chief 的固定指示、本次输入与材料地址按既有提示词规则合并为一次初始提交；恢复不重放。快照中已保存的参数不随目标默认值改变；Task、Map、Suite、脚本及文件内容仍通过引用使用当前资源。每次触发发起新的执行，不恢复历史 Chat。

已有手工维护的 Task 调用若未记录发起配置快照，仍按原方式使用 Task 设置。仅修改启停或条件不会替它补写快照；通过“编辑发起配置”确认并最终保存后，才保存本次选定的 Task 发起设置。

直接修改配置文件后，点击“重新加载规则”使后端读取文件并热加载，成功后刷新页面内容。文件不会自动监听。任一规则校验失败时，热加载失败，继续运行原有内存规则。打开、刷新或查看明细本身不会执行或重新加载 Trigger。保存与重载都不重放启动动作、不补跑错过的时刻，也不终止已发起的执行。

## 后端启动 Trigger

在服务 TOML 同目录的 `meta-data/triggers.json` 手工维护 JSON 数组。缺少文件等同于没有规则；手工修改后点击“重新加载规则”，也可以重启服务使配置生效。规则可自动调用既有 Bot 或向 Chat 发送消息，不改变 Task 的发起配置。调用 Bot 的示例：

```json
[
  {
    "id": "startup-review",
    "enabled": true,
    "condition": { "type": "startup" },
    "action": {
      "type": "call_bot",
      "bot_id": "review-worker",
      "zone_id": "review-worktree",
      "input": "根据 brief 完成启动检查。",
      "file_inputs": [{ "id": "brief", "zone_id": "review-worktree", "path": "docs/brief.md" }]
    },
    "fallbacks": []
  }
]
```

- `id` 必须唯一，只用 ASCII 字母、数字、`.`、`_` 或 `-`。`enabled: false` 不执行。非法规则不执行；查看后端标准错误中的对应规则诊断。不使用降级时填写 `"fallbacks": []`。
- 每次成功初始化后，已启用的启动规则调用一次；不需要连接浏览器，打开／刷新页面不调用，也不因执行失败而重新触发。`bot_id` 是既有 Bot 的 ID，不是 Task ID、Map 名称或脚本路径。Task 型 Bot 可以发起普通 Chat，或通过绑定 pi-durable chief Task 发起 chief。manager 必须通过 Map 型 Bot 发起，且只支持 pi-durable；pi/omp 的 chief 与 manager 入口已退役。
- 明确填写 `zone_id`、`input` 和 `file_inputs`（无文件时填 `[]`）。`zone_id` 必须已在当前服务登记，不使用 Task 默认 zone。每项文件输入使用动作内唯一的 ID（字符规则同规则 ID），按其已登记的 zone 和相对路径检验后，将文件地址附在初始指示中；不会读取文件内容拼入正文。普通 Chat 将 `input` 原文与 Task 的固定指示和初始 Skill 一并按既有方式提交；pi-durable chief 合并固定指示、本次输入与材料地址提交，不支持初始 Skill。
- Task 型 Bot 的发起配置默认勾选「发送初始指示」。取消勾选后，Trigger 保存该选择（`task_launch.sendInitialMessage: false`），每次触发只启动会话，不读取消息材料或发送指示。原有规则未指定时仍按原方式发送。
- 规则文件只保存定义，执行诊断另记在后端日志。诊断中的 `creation` 可通过既有 `/api/chats/{id}` 查看发起事实；`Started` 表示 agent 已启动，不代表输入已送达或业务完成。`Unknown` 不能当作未启动。

### 启动时发起 chief 对话

使用绑定 pi-durable chief Task 的 Bot，按上述 `call_bot` 格式填写 Bot ID、已登记的 zone 与本次输入。服务须配置 pi-durable 运行环境及可加载的原生 workflow 模块，不依赖 Herdr 终端。已有当前 chief，或 chief 正在发起／恢复时，返回可供降级匹配的 `chat/ChiefAlreadyExists`，不替换现有 chief。

下次启动 herdr-bot 时生效；这是发起新对话，不是恢复旧 Chat。不需要自动发起时，在详情页停用并保存；也可以手工将 `enabled` 改为 `false` 后点击“重新加载规则”。启停或保存启动型规则不会立即发起，启动动作只在下次服务启动时执行。

## Trigger 发起 Map Run

Map 型 Bot 使用其定义中的 `map_file` 绑定。`call_bot` 动作须另填本次使用的 manager 类型 Task 的 `manager_task_id`，例如：

```json
{
  "type": "call_bot",
  "bot_id": "review-flow",
  "manager_task_id": "review-manager",
  "zone_id": "review-worktree",
  "input": "根据 brief 执行本次流程。",
  "file_inputs": [{ "id": "brief", "zone_id": "review-materials", "path": "brief.md" }]
}
```

`zone_id` 是管理者实际执行位置，不使用 Task 默认 zone。材料 ID 必须由目标 Map 的 `map_input_rule.files` 声明，地址按各自的 zone 解析；管理者检查和确认输入后才能派发。`manager_task_id` 只适用于 Map 型 Bot，必须引用 pi-durable manager Task。发起使用所选 Task 的模型、思考级别与固定指示，不改变 Map 或 Task 定义；不支持 Suite 或初始 Skill。服务须配置可加载的 pi-durable 原生 workflow 模块，缺少配置时拒绝发起，不回退到 pi/omp。

旧 `/api/workflow/runs*` 管理者详情已退役；当前 Map 由 pi-durable 原生流程执行，发起结果从 `/api/chats/orchestrate/{id}` 读取。日志中的发起成功不代表业务已经完成；启动或投递结果未知时不能当作未发生。

## Trigger 定时规则

在上述规则的 `condition` 中填写以下任一形式；`action`、`enabled` 等字段与启动型相同：

```json
{ "type": "once", "at": "2030-06-03T09:30:00+08:00" }
```

```json
{ "type": "cron", "expression": "0 9 * * *", "time_zone": "Asia/Shanghai" }
```

一次性规则的 `at` 使用带 UTC `Z` 或数字偏移的 RFC 3339 时间，只安排未来的绝对时刻；启动时已经过期的规则不会执行。定时规则由后端运行，不需要连接浏览器。cron 使用 [Croner](https://github.com/Hexagon/croner-rust) 的五字段语法，字段按「分钟 小时 日 月 星期」排列，分钟精度，不接受秒字段、年字段或 `@daily` 等简写。可使用 `*`、逗号列表、连字符范围和 `/` 步长；月份与星期接受英文三字母缩写。星期日可写成 `0` 或 `7`；同时限制日期与星期时，默认任一匹配即可（Croner 的其他五字段扩展见其文档）。

时区必须显式填写 IANA 名称，例如 `Asia/Shanghai` 或 `UTC`；不使用系统默认时区，也不接受 `+08:00` 这类固定偏移代替时区名。例如 `0 9 * * *` 配合 `Asia/Shanghai` 表示当地每天 09:00，即当天 01:00 UTC。错过的时刻不补跑，同一规则不会因重复观察或时钟回拨再次发出同一绝对时刻的信号。前一轮 Bot 尚未结束时，下一个独立到期点仍会调用 Bot；Bot 自身仍可拒绝重叠，Trigger 不自动重试。定时动作诊断的 `scheduled_for` 是计划的 UTC 时刻。普通定时器唤醒可能有延迟；不保证零延迟，也不提供自定义迟到窗口或夏令时专项保证。

## Trigger 消息动作

要发送消息，把规则的 `action` 写成 `{"type":"send_message","target":{"type":"chat","chat_id":"<完整 Chat ID>"},"input":"原文"}`。固定目标使用精确 Chat ID，不按名称或最近会话选择。也可以写 `"target":{"type":"current_chief"}`，在本次动作执行时使用后端认可的当前 chief。

当前 chief 的消息提交到 pi-durable 输入接口，不查找 Herdr 终端。固定 Chat ID 指向活动 pi-durable chief 时也使用该输入接口；普通 Herdr Chat 仍要求有当前有效且可核验的在线目标。不 Resume、不切换宿主焦点，不自动重发。`input` 是完整消息，保留首尾空白与换行，不拼接 Task 指示。确认接纳不代表对方已读或业务完成，发送结果不确定不表示未投递。

只有确定没有当前 chief 才是 `ChiefAbsent`；离线、发起／恢复中、占位或查询失败都不是不存在。后端重启清空当前 chief；新建或明确 Resume chief 前，投递结果为 `ChiefAbsent`，已有降级规则可据此发起新的 chief。降级动作使用自己的输入，不重放未送达的主动作消息。

## Trigger 有序降级

`fallbacks` 是按顺序检查的列表。每一项都需要自己的完整 `action`，例如在调用一个 Bot 的规则中配置：

```json
"fallbacks": [
  {
    "on": { "domain": "chat", "error": "AgentStartRejected" },
    "action": {
      "type": "call_bot",
      "bot_id": "backup-reviewer",
      "zone_id": "backup-worktree",
      "input": "请按备用方案检查。",
      "file_inputs": []
    }
  }
]
```

`chat` 领域可匹配以下错误名称，区分大小写：

- `AgentStartRejected`：Herdr 明确拒绝启动，能确定尚未启动 agent；例如 TUI 在写入启动命令前拒绝仍被占用的 Pane。已创建的 Tab 会保留。丢失启动回执或只知道 Tab 存在都不足以判定未启动。
- `ChiefAlreadyExists`：`call_bot` 发起 chief 时，已有当前 chief 或 chief 发起／恢复占用。拒绝本次发起，不替换当前 chief，也不改成发送消息；配置 `{"domain":"chat","error":"ChiefAlreadyExists"}` 可匹配此错误。它不表示启动失败或消息投递失败。
- `ChiefAbsent`：`send_message` 以 `current_chief` 为目标且后端确定没有当前 chief 认领。已认领但离线、正在创建或恢复、资格发生变化或无法查询，不匹配这个错误。可在对应降级项中用 `call_bot` 调用绑定 chief Task 的 Bot；Bot 的 `when`、`description`、`input_rule`、`output_rule` 四个字段必须存在，但都可以是空字符串。新 chief 只接收该 `call_bot` 的初始输入，不重放原 `send_message`。

`map` 领域目前只允许 `AgentStartRejected`：TUI 向管理者 Pane 写入启动命令前明确拒绝（`agent_pane_busy`）。Run 和已建 Tab 均保留；此错误与同名的 `chat` 领域错误不互相匹配。App/core 合并建立 Tab 与启动：未获确切启动回执不能证明尚未启动。管理者 agent 已启动后，即便 ready、接入、初始输入、某个 node 或 Run 后续失败，也不调用备用动作。

`script` 领域可匹配 `BindingRejected`：既有脚本型 Bot 的入口不能在 `scripts` 目录中通过读取与校验，Bun 尚未运行。Bun 退出码不用于判定脚本从未执行；没有启动回执时报告 `Unknown`。

只用**紧邻前一步**返回的确定错误匹配**下一项**。成功、不匹配、耗尽、未知结果或 agent／脚本已启动时立即结束；不跳项、不重新执行列表位置，也不重放未知结果。已启动后的 ready、接入、提交和业务失败不会调用备用动作；既有初始输入重试仍由 Chat 自身处理。不允许 `Unknown`、通配符、超时、内部异常、显示文案、HTTP 状态或 CLI 退出码作为匹配项。任一项的配置无效会拒绝整条规则。各动作的输入、文件和 zone 独立，不继承或插值前一步的内容。

## 动态 TypeScript 脚本

脚本功能要求后端进程的 PATH 中已有 Bun（开发验证版本 1.4.4）；不下载、不安装、不捆绑运行时。脚本放在配置 Bot 目录的同级 scripts 目录，默认是 meta-data/scripts。用户手工编辑文件和 Bot 的 script 字段，不新增脚本管理 UI。

例如在 meta-data/scripts/export-result.ts 中写入：

```ts
import { join } from "node:path";

export default async function (context) {
  const path = join(context.zone, `result-${context.executionId}.txt`);
  await Bun.write(path, context.input);
  return { status: "success", outputs: [{ id: "result", path }] };
}
```

Bot 绑定 `"script": "export-result.ts"`，node 声明 `"output_rule": [{"id":"result"}]`。脚本默认导出函数，可同步或异步返回；最小结果是 `{status:"success"}` 或 `{status:"failure"}`。有文件交付时返回 `outputs:[{id,path}]`；path 为本机绝对路径。后端校验状态、ID 唯一且已声明、文件实际可读；成功必须交齐 output_rule，失败可以登记有效的部分输出。非零退出、异常或结果格式错误均不能报告成功。handoff、说明正文和 canComplete 不是通用脚本必填字段。

context 提供 runId、executionId、zone（节点工作目录）、input（node.input 原文）、inputs（已解析命名地址）、outputRule、outputDirectory（本次 Run/execution 的材料目录）和 serviceUrl（当前 herdr-bot 的 HTTP origin，无末尾斜杠）。serviceUrl 来自已绑定 listener 的实际地址和端口；IPv4／IPv6 通配监听分别使用 127.0.0.1／[::1]，具体绑定地址保持不变。它不是新增配置项，不读取提示词词典或请求 Host，也不从执行 zone 寻找配置。`register-zone.ts` 使用此地址登记和读回 zone，并在结果材料中记录同一 service_url。输入绑定冻结不等于文件内容冻结。每次派发新建 Bun 进程，入口源码按接受时读取的内容执行；相对 import 仍从脚本原目录解析，依赖文件不作历史快照。修改用于之后的派发，不提供恢复旧脚本进程。

Trigger 的 `call_bot` 也可以通过 `bot_id` 引用脚本型 Bot，不能在动作内填写脚本路径。动作的 `zone_id` 决定 Bun 的工作目录和 `context.zone`；`context.input` 保留动作原文，`context.inputs` 是本动作命名文件的绝对地址。没有 Chat、Run 或 node：`runId` 为 `null`，`executionId` 标识本次脚本调用，`outputRule` 为空，`outputDirectory` 为工作目录下的 `.trigger/<executionId>`（使用 `host('material', ...)` 时才创建）。脚本可以直接写入实际成果，但无需返回 node 的 `outputs`。后端单独记录启动和后续结果；开始执行就停止降级判断，失败不回滚部分效果。Windows 后端退出时，本次脚本及其所属进程不会继续运行；没有终态记录表示结果未知，不表示未执行。

`context.proxy` 是服务配置顶层 `proxy` 的 URL 字符串，未配置时为 `null`。例如在 TOML 的任何表段之前设置 `proxy = "http://127.0.0.1:10808"`，重启后生效。支持 HTTP CONNECT（`http://`）和 SOCKS5（`socks5://`、`socks5h://`），地址须带 DNS 主机名或 IPv4 地址及端口，不接受 IPv6、认证信息、查询、片段或非根路径。克隆脚本对两种 SOCKS5 URL 都使用代理端 DNS 解析，不采用本地解析。该配置供后端和脚本显式使用，不设置全局代理环境变量，也不自动代理 `serviceUrl` 请求。

当前仅 `github-clone.ts` 将 `context.proxy` 用于 `git clone` 的 SSH 连接。它使用 PATH 或 Git for Windows 安装目录中的 `connect.exe` 建立代理隧道，先读取 SSH 的有效 HostName，保留 `github.com` 或 `ssh.github.com` 及 SSH 配置的端口，兼容 `ssh.github.com:443`。为避免连接工具的本地子网直连规则，其他 HostName（包括数值 IP）在创建目标目录前拒绝。保留现有 SSH 认证和主机信任检查，不修改用户 Git 或 SSH 配置。配置代理后，工具缺失、地址不受支持或连接失败均报告失败，不回退直连；省略配置则保留原有 SSH 行为。克隆后的本地 Git 核验不使用这个代理。

脚本是可信代码，不是沙箱：可以使用 Bun 的文件、网络和进程能力，拥有后端账户权限；外部程序和 npm 依赖需预先准备，执行时禁止 Bun 自动安装包。console 日志与结果协议分离。修改 herdr-bot 系统定义应通过 context.host，而不是直接覆盖内部 JSON。

两个发布业务脚本通过 host(operation,args) 复用宿主持久化：read_json({path})／parse_json({text}) 严格拒绝重复 JSON key，read_text({path}) 严格读取 UTF-8，target(唯一 Task／Map 定位) 读取完整目标，bot_read({id}) 返回 bot 与 revision，bot_save({id,content,revision}) 执行唯一绑定、活动定义保护和 revision 检查，material({id,document}) 安全新建并完整读回 JSON 材料。此处 content 不含顶层 id，revision 创建时为 null、修改时使用真实读回值。宿主操作失败会抛出带 code/message 的错误；它不是权限限制，也不是通用脚本的必经步骤。

脚本 node 仅允许 `auto_approved:true`（省略时默认 true），不能配置人工批准；`auto_close` 只能 false，不能指定 manager Task。派发时本次 execution 的 `approved:false`、`approvalSource:null`；只有 Bun 正常退出、结果为合法 success 且全部输出校验通过后，才保存 `approved:true`、`approvalSource:"auto"` 并自动报告，不创建 Task／Chat／Session 或人工确认。失败保留真实部分效果和有效部分输出，不批准、不回滚、不自动重试。合法 fail／retry 保留旧执行，但新执行不继承旧批准或报告，须等待本次成功。

批准与报告不自动完成节点、派发下游或结束 Run，仍需 manager 显式 complete。报告保存或通知失败不撤销真实业务效果及已保存的执行事实，也不自动重投。不要在脚本返回后继续后台写入，返回值应代表本次业务已结束。

## 脚本空白 Bot 创建

发布的 `create-blank-bot` 保留 Bot ID 与 Map 引用，绑定 `meta-data/scripts/create-blank-bot.ts`。旧空白创建来源 Task 已移除，历史 Chat 不改写，不承诺按已移除 Task 恢复环境。包装图的 `save_bot` 使用 `save-created-bot-guides`，绑定 `save-bot-guides.ts`；通用 `replace-text` 保留给修订和独立调用。保存只接收[创建 V1 的五项命名输入](business-materials.md#四字段正文可选业务说明与-saved)，不消费字段 handoff 或批准凭据。

自定义旧部署须手工将 `rust_script: "create_blank_bot"` 改为 `script: "create-blank-bot.ts"`、`rust_script: "save_bot_guides"` 改为 `script: "save-bot-guides.ts"`，并部署 `scripts` 目录与当前 Map 材料绑定。没有旧能力回退，历史 Run 不自动改写或重跑。

在真实 Map 的 node 中引用它，声明命名 `request` 输入及 `baseline`、`handoff` 输出；`node.input` 可为空，不是业务参数，成果批准模式 `auto_approved` 只能 true，自动关闭只能 false。request 的严格 JSON、普通 Task／Map 目标范围和执行数据约束见[业务材料](business-materials.md#request-与共同-baseline)。从现有 manager 发起 Run、准备输入并 dispatch 后，后台真实创建唯一绑定的四字段均为空字符串的 Bot，保存真实 revision 与完整配置材料，再按原报告／collect 流程交接。manager 显式 complete 前下游仍不准入，报告或执行结束都不自动派发。

## Chief 报告保存与通知

agent 请求必须携带当前接入的 `x-herdr-chat-id` 与 `Authorization: Bearer <token>`，正文的 `chatId` 与头部一致。后端先验证在线接入，再验证 chief、委派或 Run 归属；token 不替代角色权限。关闭 connect-bot、离线保留或接入失效时拒绝业务请求，页面查看历史不需要 agent token。

`omp-chief-report` 和 `pi-chief-report` 是独立固定扩展。后端只为 chief 直接委派的 Task Chat 装配对应入口；pi-durable Map 管理者使用原生模块接收报告，不再加载 `manager-chat`。普通独立 Chat 和内部节点不加载 chief-report。内部节点用 `report` 向本 Run 的 pi-durable manager 交接。

新进程 Resume 按同一 Chat 的已保存委派和执行关联装配 chief-report，不根据当前 Task 或 Suite 选择推断。Suite 固定扩展区显示“chief 直接委派的 Chat”，这不是 Task 类型，也不是可选项。原生工具每次展示完整报告并单独确认。固定入口存在不等于后端授权。

`POST /api/chief/reports` 是同机工具的报告提交入口。请求只接受 `chatId` 和 `body`；后端按真实委派记录授权独立 Chat 或直接 Map manager，不按 Task 名称、扩展是否加载或调用者提供的 Bot／Run／收件人参数授权。Map 内部节点仍用 `/api/workflow/node/report` 向自己的 manager 报告。

`body` 必须包含 `background`（需求背景）、`execution`（执行对象）、`result`（`success`／`failure`／`blocked`）、`summary`（结果说明）、`deliverables`（交付物字符串数组）和 `pendingDecisions`（待用户判断事项字符串数组）。三个文字说明字段（background／execution／summary）不得为空；无交付物或待判断项时明确传空数组。后端逐字保存这些说明，自动生成不可变的 `id`、时间 `at`、真实 `delegationId` 和发送方 `from`，不接受指定报告 ID 或覆盖原报告。

`body.outputs` 是独立的文件成果数组 `[{id, path}]`，省略提交字段等同于空数组；保存和读回始终包含数组。ID 是本次委派的逻辑标识，路径是实际可读文件的本机绝对地址。文字 `deliverables` 不会被解析为文件或补齐约定。

- **Task 委派**：用 `outputs` 提交文件绑定。每个 ID 必须属于委派时确认的 `outputRule`，且不可重复；地址必须是合法、可读的文件。`success` 必须交齐，`failure`／`blocked` 可省略文件或仅登记有效的部分成果。
- **Map 委派**：不在报告中填写文件地址。成功报告需要交付本次约定的文件时，后端从已显式结束的关联 Run 的 `mapOutput.files` 读取所需同名子集，拒绝报告覆盖地址。Map 自己仍须交齐全部公开文件才能 finish。未结束时可无文件报告失败／受阻；无文件要求的成功报告也不以 finish 为前提。报告不结束 Run、不自动推进，也不增加 `canComplete` 或进度分类。

后端先将报告保存至历史目录旁的 `*.chief-reports.jsonl`，释放文件协调后才按当前有效 chief 的原生会话身份定位，并只在 `[core.herdr].backend` 选定的宿主尝试一次通知。TUI 使用匹配的 Pane，App 使用已核对归属的 App Pane 与 core 终端；不会按标题、原分派者或另一个宿主补选目标。没有 chief、定位失败或通知失败都不撤销报告。响应分别包含 `saved`、`report`、`notification.status`／`reason` 和诊断写入状态；通知状态为 `submitted`（Herdr 确认输入提交）、`failed`（明确未提交）、`uncertain`（外部效果不可确认）或 `not-attempted`（未发起通知）。`submitted` 不等于可靠接收、已呈现、用户已读或业务验收。真实保存失败返回非成功状态、`saved:false` 和 `not-attempted`，不发送通知；HTTP 回执丢失时先查询持久事实，不应再次提交而制造另一份报告。

`GET /api/chief/reports` 返回全部已存报告；`?chatId=<发送方 Chat 身份>` 过滤发送方。`GET /api/chief/reports/{id}` 读取同一稳定报告，包括新 chief 没有原始委派上下文时。原报告只读；没有更新／删除入口。初始化、后端重启、会话恢复和时间流逝均不扫描或补投；本入口没有后台重试。接收确认与用户明确批准的人工重发使用原报告 ID／内容，不应重新提交业务报告。

### 持久接收、人工重发与查看

以下 POST 只接受同机工具来源，JSON **仅**为 `{ "chatId": "当前调用者的 Chat 身份" }`；未知字段（包括 `body`、`from`、指定收件人）拒绝。原生扩展仍负责绑定真实 Session、向用户取得明确的本次请求／重发内容批准，不能把这些接口当作自然语言同意的替代。

| 操作 | 资格与公开结果 |
| --- | --- |
| `GET /api/chief/reports/{id}/receipt` | 读取 `{received: boolean, receipt: null或记录}`。不存在的报告返回 404；通知 `submitted` 本身不会创建接收记录。 |
| `POST /api/chief/reports/{id}/receive` | 仅当前 `registered` chief 可可靠接收；返回 `{received:true, process:boolean, receipt, report, guidance}`。只有首次持久提交返回 `process:true`；重复／并发调用、更换 chief、回执丢失或后端重启后均返回 `process:false`，不得据此再次触发模型处理／呈现。 |
| `POST /api/chief/reports/{id}/resend` | 仅原被委派 Chat 可在用户明确要求并再次确认后发送。返回 `{saved:true, report, received, receipt, notification, diagnostic, guidance}`；不新建报告或接受替换内容。已经可靠接收则 `received:true`、`notification.status:"not-attempted"`，不再次通知。否则只尝试通知当前 chief；无 chief／失败／不确定仍保留原报告，不补投。 |
| `POST /api/chief/reports/{id}/view` | 当前 chief 在用户明确要求查看时读取原报告；返回 `{report, received, receipt, process:false, guidance}`，不会创建／修改接收记录、自动通知或重新派发业务。未接收的报告也可明确查看，但查看本身不是接收授权。 |

接收记录为 `{reportId, chatId, claimId, at}`，其中 `at` 为 Unix 毫秒；保存在原报告 journal 旁的 `*.chief-reports.receipts.jsonl`，原报告内容不变。认领及去重持久提交与 chief 授权／撤销串行化；旧 chief 失权后不能取得新接收授权。外部定位等待后再次核实当前 claim 与接收事实；已经授权并进入外部提交的输入不会被 chief 更换物理撤回，返回值保留真实 `submitted`／`failed`／`uncertain`。

接替者无需记得原委派或等待原 chief 在线。需要理解文件成果时，按报告的 `body.outputs` 中的实际地址读取文件；ID 不一定包含业务含义。报告保存路径而非文件副本，不保证文件之后仍可读。

可靠接收不是模型已呈现、用户已读或业务验收。接收后、呈现前崩溃仍保留接收事实，不自动重播；重复 `receive` 的 `process:false` 不是新呈现授权，人工恢复须由用户在当前 chief 明确要求 `view`。存储不可确认返回非成功状态，不能把失败解释为已获处理授权或安全地重新提交业务报告。

实际恢复独立执行者或直接 Map manager 沿用原生 Chat 和持久委派／原报告关联；恢复不新增委派、Run 或重放初始输入，同 Task 的其他 Chat 不获得重发资格。只有修订内容经新的明确批准后，才可通过原提交入口建立新报告 ID。以上 HTTP 行为不代替 OMP／Pi 原生确认与真实模型呈现验收。

## 页面导航

### 跨 server 使用 zone 与定义

在每台 server 准备本地目录，再登记相同的稳定 ID。推荐使用 `namespace/name`，无仓库来源时可用 `default/bot-playground`。登记使用 `{ "id": "team/repository", "path": "D:/work/repository" }`。系统不按 Git remote 猜名称或克隆目录。每个 ID 在同一 server 只绑定一个目录，多个 ID 可共用目录。改绑时按 ID 取消登记再重新登记；不删除目录，只影响新 Run。Map 可在绑定未齐时保存，启动前要补齐，Run 历史不保证可跨 server 恢复。

直接文件输入使用 zone 内相对路径。省略 `zone_id` 时使用本次 Run 的 manager zone，不是 node zone；文件不自动同步。使用 [scheduler 文件规则](scheduler.md#文件输入与输出规则)声明直接文件、Run 输入或上游输出，按[统一文件交接约定](workflow-runtime.md#统一文件交接约定)核实实际可读性。另按服务器配置[本机提示词词典](../../docs#提示词配置引用)，不要用词典代替 zone 登记。

### chief 委派独立 Task Chat

Task 型 Bot 委派使用公开 HTTP：

1. 当前有效 chief 调用 `POST /api/chief/delegations/preview`，明确提供 `chatId`、`botId`、`zoneId`、本次业务 `input`，以及 `materials: [{id, zoneId, path}]`；可提供本次文件要求 `outputRule: [{id}]`（工具参数为 `output_rule`）。输出 ID 必须非空且唯一，空规则省略，不是 Bot 的文字 `output_rule` 或 Task 的静态接口。材料的 `path` 为对应已登记 zone 内的相对文件路径；即使与执行 zone 相同，也要显式指定。空业务输入、重复材料 ID、不可读／越界材料、冲突 Bot、没有 Task 目标或目标非普通 Task 均拒绝。
2. 返回 `previewId` 与完整 `facts`，另以 `facts.businessInputs` 提供本次业务输入。原生确认框显示 Bot 名称、Task 型、zone 与实际目录，以及 `businessInputs` 中的 `userInput` 原文、普通材料的原始位置和本次输出要求。业务字段使用英文字段名，嵌套对象缩进、数组逐项、多行文本保留原文。不展示完整定义、固定指示、拼装后的 prompt、内部身份或 HTTP JSON。HTTP 预览不是批准，也不会创建 Herdr Tab。取消或拒绝时不提交启动。
3. 只在批准后调用 `POST /api/chief/delegations`，请求仅含 `{chatId, previewId}`。预览单次消费，不能附带替换业务输入或 `outputRule`。批准的 `outputRule` 随原请求持久保存在委派的 `facts.request`，并给到实际执行 Chat。提交时重新核对 chief 权威及 Bot／Task、zone／材料绑定、提示词词典产生的完整文本和模型／扩展选择；批准期间含义发生变化则拒绝并要求重新预览确认，不会执行旧目标或替代工作。预览仅在本次后端进程内有效，重启后须重新确认。
4. `202` 回执沿用普通 Chat 创建的形状与 `id`，通过 `GET /api/chats/{id}` 观察启动。只有 Herdr 就绪、真实原生身份及来源历史／委派关联保存、批准文本投递已确认后才是 `succeeded`；它只表示发起成功，**不表示业务完成**，不等待模型完成业务。失败保留现有阶段、类别、Tab／Pane／agent 与投递结果不确定说明，不自动清理或重试。

`GET /api/chief/delegations/{id}` 读取独立于 chief 上下文保存的委派事实、实际 `chatId` 和最后观察到的创建状态；`GET /api/chief/delegations?chatId=<Chat 身份>` 精确查询发送方关联。委派记录保存在历史文件旁的 `.delegations.json` 文件，经过统一文件持久化边界。业务完成情况不由启动回执判断；后端意外中断时最后记录的 `starting` 也不是确定未启动，须核查外部现场，不要重新派发冒充恢复。来源 chief、Bot、Task、cwd、业务输入、材料及执行 Chat 不依靠 Task 名称推断，不产生父 Run／node／execution。材料只绑定地址，不复制或冻结文件内容；之后更改内容由实际执行者观察。

委派按所选宿主装配 Task 环境；App 不要求 TUI 专用状态扩展。业务输入不预填到启动参数，须等所选终端就绪、实际原生身份与批准目录核对、历史与委派关联保存后才提交。`Resume` 原 Chat 继续使用原关联与既有来源 Task 环境恢复规则，不重放初始业务输入。其他使用相同 Task 发起的 Chat 不获得该关联。当前 chief 已更替时，旧进程即使还在线或握有旧预览，也不能再委派；已经提交外部的输入则不能声称被物理撤回。

### chief 按 Bot 委派 Map Run

本节旧 HTTP Map 委派协议已由 pi-durable 原生 chief 操作取代；以下内容仅保留作历史参考，当前入口见 `docs/usage.md` 的 orchestrate 中的 chief 与 Map 编排。

- 预览请求明确提供 `chatId`、Map 型 `botId`、本次业务 `input`、manager 的 `zoneId`、`managerTaskId` 和 `materials: [{id, zoneId, path}]`。manager 必须是 manager 类型 Task，不能省略或从名称猜测；Task 型 Bot 则不接受 `managerTaskId`。材料 ID 对应目标 Map 的 `map_input_rule.files`。普通必需材料可以在启动管理者后准备；声明 `parameters: "json"` 或 `parameters: "text"` 的必需参数文件必须在预览前提供，以便用户核对实际参数。不接受未声明的材料 ID、非法／不可读的文件或格式无效的参数内容。文件解析及预检复用既有 zone／Run 输入规则。`outputRule` 只接受 `map_output_rule.files` 的同名子集；没有请求的 Map 公开成果仍是该 Map 自己的必交项。
- 确认框显示 Bot 名称、Map 型、manager zone 与实际目录，以及 `facts.businessInputs`。其中 `userInput` 是本次要求，`parameters` 按参数文件 ID 包含真实 JSON 值或 UTF-8 原文，普通 `materials` 仅保留调用方提供的位置，`outputRule` 是本次输出要求；没有内容的可选区块省略。参数内容完整展示，不以参数文件路径、description 或模型摘要替代。例如 GitHub 仓库探索展示 `clone_request` 内的 `github_url`、`parent_directory` 和本次探索要求。
- 后端仍保留完整 `facts.task`、`facts.map` 与 `facts.prompt` 用于核验，不将其全部放进确认框。参数文件类型由 Map 的输入声明确定，不按 Map 名称或文件扩展名推断。预览不创建 Run 或 Chat，必须取得本次原生批准。
- 批准后提交仍只含 `{chatId, previewId}`。重新检查所选定义闭包及提示词词典解析后的业务含义、manager、内部 Task／zone、材料绑定及材料当前字节；变化或失效返回 `409 delegation-preview-stale`，保留原因并要求重新预览确认，既不悄悄执行更新后的工作，也不重试启动。未关联的定义改动不要求重新确认。这个检查不冻结执行后的文件，之后的改动仍由实际执行者观察。
- Map 提交复用既有 Run 发起协议，完成启动返回 `201` 的 Run detail（`id`、`run` 等），不是 Task 的 `202` Chat 轮询回执。通过 `GET /api/workflow/runs/{id}` 读取运行事实；启动失败保持既有 `500`、`startupError`／`readError` 和真实外部效果，不声称回滚。Run 记录初始化失败时不启动 manager。
- 委派记录增加 `runId`，实际 manager 的 Chat 身份在业务输入投递前保存为 `chatId`；`creation` 是最后可靠保存的启动结果，Run detail 保留具体阶段与投递结果。记录、Run manager 和原生 Chat 可互相核对，报告／恢复消费者使用真实 `chatId` 查询关联。内部 node 不因此获得 chief 委派关联。

该 Run 是根 Run，没有虚构的父 Run／node／execution；manager zone 不覆盖内部 node 各自的 zone。业务原文保存在 `mapInput.runInput`，实际材料地址保存在 `mapInput.files`。发起成功不代表业务完成，不会替 manager 确认 `inputsReady`、派发内部节点、通过节点完成门禁或代替既有创建流程的阶段审批。恢复与后续报告仍使用原本的管理链；独立原生宿主／模型效果由对应跨仓验收证明。

### Task、Bot 与 Map 分组

三类定义各自使用可选 `group` 字符串归类，没有独立 Group 文件或 ID。同类型对象的分组名称相同即属于同组；名称区分大小写，不允许空字符串或首尾空白。省略 `group` 或使用 `null` 表示未分组。新建对象默认未分组；分组不改变用途、引用、执行或权限，也不会随 Map 引用自动更新。

管理列表按组名排列为可折叠区块，“未分组”最后，组内保留原有顺序。Task、Bot、Map 选择控件对符合原有筛选条件的候选项按组排列。要修改 Bot 或 Map 的归组，先打开对象明细，再点 **group**；列表中的分组控件只筛选。Task 可用自身的 **group** 操作。选择同类型已有组、输入新组名或移回“未分组”，保存后更新展示；选择对象的控件不编辑归属。没有成员的组自然消失，不提供独立分组管理界面。归属专用接口为 `PATCH /api/tasks/{id}/group`、`PATCH /api/scheduler/bots/{id}/group`、`PATCH /api/scheduler/maps/{filename}/group`，请求必须包含 `{ "group": "组名" }` 或 `{ "group": null }`，只修改最新定义的归属。Task 接口返回最新 Task 列表，Bot／Map 接口返回定义字段及最新 revision。普通 Task 更新和 Bot 保存省略 `group` 时保留原归属，显式 `null` 才清除；node／Map 文件输入编辑保留 Map 归属。直接编辑定义文件或让 Agent 修改 `group` 也可归类；改名须同步修改相关成员，拼写不同会形成不同组。

自举组 `meta-map`、`meta-bot`、`meta-task` 从创建 Task、Bot 和 Map 的图出发，递归纳入节点使用的 Bot、这些 Bot 的 Map 或 Task 目标，以及节点显式引用的 manager Task。共享定义只归类一次，不纳入反向调用者。这些标签不表示初始化包，不包含 Suite、技能、zone 或本机依赖。

Bot 详情页的 **visible** 方块显示当前开放状态，蓝色为 `true`，灰色为 `false`；点击即保存切换，不必进入 edit。它控制 chief 是否能发现并直接委派该 Bot，默认开启。保存失败时保留原显示并提示错误。编辑页也使用 **visible** 标签。关闭后，Bot 仍留在管理列表中，可继续编辑或重新开放。发起 Chat 的 Task 下拉列表只显示没有关联 Bot、或至少一个关联 Bot 的 `visible` 为 `true` 的 Task；关联按 Bot 的 `task_id` 判断，省略 `visible` 默认开启。关联 Bot 全部关闭时，该 Task 不出现在候选列表中。Task 页使用相同可见性规则：每次进入时默认按下 **visible**，只显示可见 Task；取消按下则显示全部，仍叠加搜索和 Agent 筛选。不可见 Task 不显示“发起 Chat”按钮，但仍可编辑、分组和删除。“清除筛选”清空搜索并取消所有筛选；从 Bot 跳转到 Task 时也取消筛选并展开目标详情。这不限制规划者选用、Map 内部执行、Trigger 或历史 Chat 恢复，也不增加后端调用权限限制。可以只开放上层 Map 的 Bot，关闭内部步骤 Bot。chief 在预览后、提交前遇到开放状态关闭时拒绝本次委派，不撤销已经接受的执行。字段规则见[Bot 定义](scheduler.md#定义职责与唯一格式)。

Bot 列表支持同时按分组和名称、ID 或组名搜索。组没有成员时仍保留筛选条件和空结果提示。窄屏使用“返回 Bot 列表”回到原浏览位置，筛选保持不变。

在 scheduler 切换 Map 时仅加载所选 Map，保留目录、筛选与已读取的共享 Bot 目录；加载提示只出现在 Map 内容区。外部修改共享定义后，点击“刷新全部”重新读取 Map 与 Bot 目录。

### 删除 Map

在 scheduler 打开 Map，点击“删除 Map”并核对文件名后确认。只删除静态定义；关联 Run 及其冻结图仍可在 workflow 查看。不停止 Chat、不删除对话或工作文件。Bot 仍引用该 Map 或无法可靠核实引用时拒绝，不自动解绑。详见[删除 Map 与历史 Run](scheduler.md#删除-map-与历史-run)。

### 预启动后修改本次 Map

1. 在 scheduler 选中 Map，选择预启动。系统创建 Run ID 与本次 Map 副本后，跳转 workflow 详情，不启动管理者或节点。
2. 根据详情中的副本路径，在外部编辑器修改并保存 Map。可以增删节点、修改依赖及其他 Map 字段；不要修改共享 Bot、Task、Suite 或子 Map 来表达本次临时变化。
3. 返回详情并刷新，查看当前副本。文件损坏时先修正文件；页面不提供 Map 编辑器。
4. 填写并保存管理者 Task、管理者 zone、本次要求和文件输入。待启动期间可不完整，退出或重启服务后仍保留。
5. 点击校验，处理格式、引用和发起参数错误。校验不会执行工作。
6. 点击正式启动。系统重新校验当前副本与参数，通过后冻结并开始启动管理者。校验失败保留本次 Run，修改后可以再次提交。

直接发起自动连续执行预启动与正式启动，不停留等待编辑。chief、Trigger 与子 Run 同样经过最终副本校验；其自动准备若失败，详情只读展示，不能绕过原调用授权手动再启动。开始执行后不能再编辑发起参数；修改候选副本不会影响运行规则。启动已被接受后的失败可能已有外部效果，不退回待启动，不盲目重复启动。

### 成果批准配置与运行事实

在 scheduler 选中 Map 的普通 node，修改“成果批准 · auto_approved”：省略时默认自动，显式自动为 `true`，人工为 `false`。保存后可重开核对；设置与内容 JSON 分开，保存冲突或无效 JSON 保留草稿，不静默覆盖。图中自动模式为圆角矩形、人工为切角矩形；形状表达模式，不表示已经批准。脚本只能自动批准，冲突草稿须显式修正；结束节点显示批准不适用，保留原配置以便取消结束节点后恢复。

在 workflow 中区分“冻结节点定义”和“当前执行事实”。修改原 Map 不会改动现有 Run 的定义或执行；retry 使用该 Run 副本中的批准模式，但不继承旧批准或报告。人工批准在节点 Chat 的原生确认中完成，不在浏览器审批。报告可随时发，与批准、交付和管理者显式完成独立。通知没到时先读 Run 中已保存的报告，不要盲目补发。完整门禁与通知协议见[运行说明](workflow-runtime.md)。

### 结束节点：交给用户继续

在 scheduler 的 node 设置中标记 `end_node`，可将一个普通 Task 型末端节点设为结束节点。每张 Map 至多一个，不能是脚本型或 Map 型节点，也不能有后继。其余节点全部完成后才可发起；发起成功后，由 manager 显式结束 Run，不等待该 Chat 工作结束。

workflow 显示“已交给用户”，而非把结束节点伪标为 completed。用户可打开或恢复该 Chat 继续任务；启动与恢复均不加载 node-chat，无需向 manager 报告，也不会因 Run 完成而自动关闭。节点业务输入和实际文件材料仍会传入。Run 的完成不是最终业务交付完成的证明。

该 Map 作为子 Run 时仍遵守原有嵌套上报和父节点验收规则，不自动完成父节点。未标记结束节点的 Map 保持全部节点交接完成后才能 finish 的原规则。

### workflow 中的脚本执行

workflow 分别显示脚本的业务结果、报告和节点状态。脚本报告成功仍需 manager 显式完成节点；失败可能已有部分效果，先核实再处理。历史根据保存的 execution 显示，不以当前 Bot 重建；旧 `rust_script` 只能读取。脚本执行没有 Chat 可恢复或关闭，真实 Task／Map Chat 仍可 Resume。查看和刷新不执行脚本。派发、失败和重跑规则见[运行说明](workflow-runtime.md)。

### 完成后的 Tab 清理与诊断

“完成后自动关闭”在派发时冻结，只有管理者合法完成节点后才尝试关闭关联的 Herdr Tab。关闭会终止 Tab 内的终端及相关进程，不删除 Chat 历史。

workflow 在当前执行事实中显示已保存的自动关闭失败；节点仍为 `completed`，后续合法工作可继续。没有可靠 Tab 关联时跳过，不选择替代目标。Tab 仍存在不代表业务未完成，关闭回执也不证明相关进程都已退出。遇到失败或额外确认时，在 Herdr 中检查准确的 Tab，必要时人工处理。不要重复 complete；系统不自动重试或强制确认。

### 暂停或恢复 Map Run

已经开始执行的 Run 在 workflow 中只读观察，没有暂停或恢复运行的按钮。要暂停新派发，请进入当前 Run 已关联的管理者 Chat 表达意图，由管理者的 pause 工具落实；暂停不退出已有节点 Chat，它们仍可报告及完成交接。处理后由管理者显式 resume 恢复派发资格，再单独选择 dispatch；resume 本身不启动工作。满足完成条件（普通工作节点全部 completed，结束节点如有则已成功发起）时，paused Run 也可直接 finish。普通 Chat 的 **Resume** 仅定位/恢复原生对话，不等于恢复 Run 派发或接管重启前的 Run。

pi-durable manager 使用原生模块；pi/omp 只保留 node-chat。没有实际角色入口时不要手填身份或编辑运行记录冒充执行。拒绝、重复调用与部分生效的解释见[暂停新执行与恢复派发资格](workflow-runtime.md#暂停新执行与恢复派发资格)。

## Suite 管理与权威定义

Suite 页面统一展示全局只读的 **Task 固定扩展**，各 Suite 的扩展则按宿主逐行配置入口路径，不提供可选扩展勾选目录。固定区按 OMP／Pi 分组，展示名称、当前解析后的入口路径和适用执行角色；无需先选择某个 Suite 即可查看。Task 编辑页不再重复展示固定列表，仍保留 Suite 选择器。这只是展示位置迁移：未选择 Suite 的 Task 仍按既有宿主／角色规则加载固定扩展，固定区不是某个 Suite 的专属配置，也不表示扩展已运行或连接成功。

`connect-bot` 已加入两宿主的固定扩展，分别使用 `${core.chat.toolkit}/entrypoints/omp-auto/connect-bot.ts` 和 `${core.chat.toolkit}/entrypoints/pi-auto/connect-bot.ts`；不再是 Suite 可选项。它与其他无角色限定的固定扩展一样适用于普通独立 Chat、manager 与 workflow node，不新增角色例外。herdr-bot 发起和 Resume 必须加载并启用此集成，收到有效登记回执才是已接入；来源 Task 或 Suite 降级也不能省略。原生回退、fork、`/new` 或切换历史会话保持 Chat 身份和本次接入，追加主会话记录，不收录 subagent。可用 `/connect-bot off` 退出管理；随后手动接入新建 Chat，不继承旧 chief 或 Run 权限。历史 Resume 沿用选中 Chat，获取新接入凭据。失败不会自动重试，不要同时加载 manual 和 auto 两个入口。

在 `suite` 按 OMP 或 Pi 筛选。打开 Suite 可读资源概览；选择“编辑 Suite”修改并保存。OMP 区分“目录合集”和“单 skill”，Pi 只选单技能目录。在资源项打开“详细”不会改变选择。删除需确认，读取失败可重新读取。

在 `suite` 入口创建、列表查看、编辑或删除场景工具集。Suite ID 由作者指定，使用英文字母、数字、`-`、`_`；保存后不能改 ID。harness 只能选择 Pi 或 OMP，保存后不可切换；需要另一宿主时新建 Suite。ID 非空且全局唯一，不要求 `-pi`／`-omp` 后缀；宿主匹配依据 `harness`。读取权威文件与创建、编辑时均执行通用校验。显示名称仍以 `· Pi`／`· OMP` 结尾。Task 只能选择匹配其 agent 的 Suite；更换 agent 后原选择不兼容时，必须显式重选或取消后才能保存，不自动配对或清空。Skills 和 Prompt templates 按行声明具体资源位置；Extensions 按 OMP／Pi 在文本框逐行填写入口路径，不扫描整个来源目录或导入默认集合；MCP／LSP／DAP 通过勾选资源选项保存稳定 ID，不提供 Suite 整体 JSON 编辑。页面显示声明不表示语言服务或 MCP 已经运行，资源装配与原生消费是另外的启动步骤。

OMP 发起或以新进程恢复有 Suite 的 Chat 时，会按 `lsp` ID 读取集中配置，将非空选择写入本次私有生成目录的原生 `lsp.json`，通过 `--plugin-dir` 增量发现，不覆盖项目或用户的 LSP 文件。保留 OMP bundled defaults、HOME 根配置、插件、用户及项目的原生合并规则；用户／项目配置可覆盖 Suite，Suite 不是排除其他服务的白名单。Pi Suite 不接受 LSP 字段，不使用 Pi 结果证明 OMP 已通过。

具体命令、文件类型及项目标记以 [`meta-data/lsp/`](../lsp) 为准。

声明本身不是已启用或运行的状态。OMP 根据项目标记、本地／PATH 可执行程序和原生优先级决定可用集合；程序缺失时不会启动。TypeScript 服务还需要兼容的 TypeScript 运行环境，Java 需要兼容 JDK 和完整 JDT LS 安装，Rustup 代理需要既有工具链组件，Python 服务需要相应 Node/Python 环境。Herdr-bot 不安装这些依赖、不修改系统 PATH、不把缺失或初始化失败显示为运行成功。在 Chat 中调用原生 `xd://lsp` 的 `capabilities` 和 `status` 观察初始化及 `ready`；`configured, not started` 仅表示可发现，不能当作运行证据。缺依赖时保留阻塞和未验证结论，专项入口见[测试指引](../../docs/agents/testing.md#omp-suite-四语言-lsp-真实验收)。

部署可在 `herdr-bot.toml` 指定以下位置；普通相对路径相对该配置文件，支持既有 `${core.roots.name}` 路径根，改路径后重启后端：

```toml
[suites]
definition_file = 'meta-data/suites.json'
mcp_directory = 'meta-data/mcp'
lsp_directory = 'meta-data/lsp'
dap_directory = 'meta-data/dap'
generated_directory = '.data/suites'
```

`definition_file` 是唯一权威文件，界面直接读写它，不读取生成目录中的同名文件，不建立数据库副本。缺少文件表示没有 Suite，首次保存会创建父目录；文件损坏或不可读明确报错，不覆盖成空清单。外部编辑后点击“重新读取 Suite”（有未保存编辑时先确认丢弃），或重启程序；两种方式都从该文件取得定义。保存不会主动重配已有 Chat。

两种类型共用一份清单，各自声明资源，例如：

```json
{
  "suites": [
    {
      "id": "review-tools-omp",
      "name": "评审工具 · OMP",
      "harness": "omp",
      "skills": [
        { "kind": "collection", "path": "${core.roots.skills}" },
        { "kind": "skill", "path": "${core.chat.toolkit}/pstack-suite/generated/skills/deslop" }
      ],
      "extensions": ["${core.chat.toolkit}/entrypoints/omp-auto/codebase-tools.ts"],
      "mcp": ["catalog-search"],
      "lsp": ["rust-analyzer"],
      "dap": []
    },
    {
      "id": "review-tools-pi",
      "name": "评审工具 · Pi",
      "harness": "pi",
      "skills": ["${core.roots.skills}/code-review"],
      "extensions": ["${core.chat.toolkit}/entrypoints/pi-auto/codebase-tools.ts"],
      "mcp": ["catalog-search"],
      "prompts": ["../prompts/review.md"],
      "codemode": "on"
    }
  ]
}
```

资源字符串保留根引用与声明相对路径，其基准是 **Suite 声明文件** 所在目录，不是 Chat 或后端的 cwd。资源实体继续在原位置维护，本编辑器不复制源码、认证、模型或历史配置。

Suite 扩展不维护可选目录，也不提供勾选项。OMP Extensions／PI Extensions 每行填写一个入口，保存到该 Suite 的 `extensions` 数组。`tasks.metadata_file` 中的扩展声明只用于固定环境；固定项仍在 Suite 页只读展示，不写入 Suite。

新增扩展时，将源码放在稳定目录，按该项目要求安装依赖（例如在包根运行 `npm install`），必要时先构建，再把兼容宿主的入口加入 Suite 并保存。不需要修改 herdr-bot 代码或新增可选 TOML 条目；启动不自动安装或更新依赖。独立 Skills、Prompt templates 仍需分别声明，扩展自身注入的提示随扩展运行。

每次发起或需要新进程的来源 Task 会话恢复，重新读取 Suite 中当前宿主的入口路径。`${roots.*}` 使用根配置；普通相对入口以 **Suite 声明文件** 所在目录为基准，不随 Chat cwd 改变。路径修改只影响后续新进程；已有进程不热切换。不同 Suite 的路径列表独立保存；保存时去重字面路径，启动时对同一实际目标再去重。

Suite 的 `extensions` 是单一 harness 的入口路径数组（例如 `["entry.ts"]`），不接受旧宿主键对象或 `extensionOptions` ID 字段，也不把字符串猜作目录项 ID。启动只加载当前宿主声明的入口，直接把原始绝对路径传给宿主 `--extension`，与 Task 固定扩展方式一致。Pi 必须声明具体文件；OMP 仍可使用原生支持的文件或目录。herdr-bot 不展开扩展的 `package.json`，不生成扩展链接、包副本或扩展清单，也不递归预检 `node_modules`。模块导入与资产读取由原生宿主在源目录完成，固定扩展仍按既有执行角色规则单独加载。

发起 Chat 或需要新进程的 Resume 都检查已解析 Suite 的声明资源。资源缺失或不可读时在启动前明确失败，不改选或回退原生默认发现；有发起选项记录的 Chat 不依赖来源 Task，所选 Suite 权威配置不可用时明确失败；无记录的旧 Chat 保留原有配置降级规则。单个 Task 固定扩展不可用仍按既有规则报告。包内依赖与资产不在启动前递归预检，缺失模块或运行期资产错误由原生宿主报告。扩展与技能均从原路径加载，不需要创建目录符号链接；程序不会提权、修改开发者模式或以 junction／复制替代资源。生成目录只保存仍需要生成的宿主配置，不保存资源源码副本。

### 按宿主选择技能源路径

OMP Suite 的 `skills` 是 `{ "kind": "collection" | "skill", "path": "…" }` 来源对象数组，不接受旧的字符串数组。`collection` 选择集合目录，只发现其直接子目录中的 `SKILL.md`，不递归，也不加载集合目录自身的 `SKILL.md`；新增有效成员会进入后续启动的选择范围。`skill` 选择一个包含 `SKILL.md` 的技能目录，不自动选择同级技能。两种来源可以混选。编辑器分别逐行填写集合目录和单技能目录。Pi Suite 的 `skills` 仍为单技能目录字符串数组。路径均相对 Suite 声明文件解析，并支持根引用。已有 OMP 声明须将每个字符串改为 `kind: "collection"` 对象，Pi 声明不变。

`SKILL.md` 使用原生 YAML frontmatter；`description` 必须非空，省略 `name` 时使用来源目录名。同一真实资源重复引用去重；不同实体声明同名时明确报错并指出来源，不按目录顺序覆盖或自动改名。指定目录缺失或不可读时失败，不回退到其他来源。

发起前检查所选技能及配套资源可读，不生成技能链接目录。每次启动或需要新进程的来源 Task 会话恢复，重新读取当前来源，按 canonical 技能文件路径去重，并由本次选中有效技能的最终名称生成 `includeSkills` 白名单；不同实体同名时拒绝启动，不能因其中一个未启用而绕过冲突检查。集合新增或移除有效技能会改变下一次启动的白名单。

OMP 通过原生 `--config` 应用 `omp-skills.json` 的局部覆盖，不改全局或项目配置。OMP 可扫描集合目录与单技能的父目录，但最终可用技能受 `includeSkills` 名称白名单约束，不是禁止目录扫描或按文件路径过滤。同级技能被扫描不表示可用；默认来源中显式选择的技能仍可加载。同名来源依原生规则处理，实际名称和来源须在宿主内核实。

技能列表隔离不改变原生扩展、agent、MCP、LSP 或项目指令，不是文件访问沙箱，也不复制认证或改变模型／会话位置。明确选择空集合或没有有效技能的 Suite 使用空白名单与 `enabled: false`，不回退；**不选 Suite** 则不传技能覆盖，保留原生技能行为。正文及资源按原路径读取；已有会话中的历史正文不会被追溯替换，运行中的进程不保证自动重发现元数据。

生成位置默认 `.data/suites`，相对服务 TOML，可使用 `${core.roots.name}`；交付配置使用 `${core.roots.suite_resources}`。每次入口只有在资源检查和配置生成完整后才交给 Herdr，不原地改写已经交出的清单，不持有文件协调锁执行 Herdr。生成目录不是 Suite 权威副本、资源源码或认证目录，不要把它作为手工维护入口。源技能、资源或生成位置不可读／不可写时，公开启动返回 `400 task-suite-invalid` 及具体 Suite／路径原因；不创建 Tab，不以空环境启动，不自动提权、启用开发者模式或复制／junction 替代。清理失败另行保留在错误说明中。

同一次启动的技能及适用宿主的 LSP／MCP／Pi 配置共用独占新建的 `<suite-id>/<本次装配>` 目录，全部写好才发布启动参数。同 Suite 或不同 Suite 的并发启动各用自己的完整目录，不会改写或清理已经交付给另一启动的产物；协调范围在进入 Herdr 前结束。资源检查失败不创建半套输出；创建后失败仅删除本次确实新建的配置目录，不删除技能源路径，也不扫描删除生成根中的未拥有文件。清理失败会与原始失败一起反馈，不新增跨文件事务或跨进程写入协议。

成功交付的装配目录可能仍被已有进程消费，因此不会在下次装配时自动回收。需要手工重建生成目录时，先停止所有使用它的 Chat 进程，且只移除确认属于程序的装配子目录，不删除 Suite 权威定义或资源源目录。受控装配不会放宽 zone 浏览与普通持久化对任意重解析点的拒绝。普通权限下的原路径资源加载和失败清理入口见[装配安全验收](../../docs/agents/testing.md#suite-装配发布与链接安全验收)。

真实消费专项入口见[测试指引](../../docs/agents/testing.md#omp-suite-技能真实消费验收)。它使用真实 Herdr 与已安装 OMP 的交付启动入口；常规后端替身检查不能代替真实技能消费证据。

### Pi 原生启动资源

Pi Suite 使用原生 `--no-skills` 和逐项 `--skill`，不关闭 builtin MCP。技能参数直接使用 `skills` 中的原目录，不创建链接；明确空 Suite 与不选 Suite 不同，后者不添加技能／模板覆盖。Pi Suite 的 `extensions` 必须填写具体入口文件；后端逐个传原始源码绝对路径 `--extension`，不解析包的 `pi.extensions`，也不创建包链接。依赖和资产留在原目录，由 Pi 原生加载。Pi 本地模板通过原生 `--prompt-template` 逐项选择，初始化不展开；LSP 不传给 Pi。

交付目录的 `pi-suite` 是固定扩展，无须 Suite 重复声明。`--no-extensions` 同时关闭 builtin 自动发现，因此发起／恢复路径显式保留 `builtin:mcp` 与 `builtin:tool-search`；无 Suite 时还保留 `builtin:codemode`，有 Suite 时由 pi-suite 使用本次明确模式，避免两个 codemode 实例。配置产物为 `generated_directory/<suite-id>/<本次装配>/pi-suite.json`，通过 toolkit **公开工厂期 `--pi-suite-config <绝对路径>`** 通道交付；部署必须包含支持该 flag 的 toolkit，旧的仅环境变量通道不能由 Herdr 的 `agent start` 参数自动替代。配置只含版本、模式和本次引用解析出的 `mcpServers`，不会写全局模式、项目 `mcp.json` 或移动认证、模型、会话存储。MCP 的 `cwd`、带根引用或 `./`／`../` 的 command 以对应 MCP 选项文件所在目录解析，裸 command 保持 PATH 查找，args/env/url 保持原生字面语义。

开发真实烟测见[测试指引](../../docs/agents/testing.md#pi-suite-启动开发烟测)。它不替代 Pi 完整资源／MCP／模式／模板契约矩阵；缺宿主能力或尚未交付的 toolkit flag 时应明确记为未验证，不能以参数或产物存在宣称原生消费通过。

### 宿主适用配置与集中资源选项

Pi Suite 必须明确保存顶层 `codemode: "on"` 或 `"only"`。勾选 **Codemode only** 保存 `only`，取消保存明确的 `on`，不表示关闭 codemode 或继承全局 only。Pi 独有 `prompts` 与 `codemode`，OMP 独有 `lsp` 与 `dap`；另一宿主的字段即使为空也拒绝，不静默跳过。编辑器只显示当前 harness 的配置；不再接受旧 `agents`、宿主键资源对象或嵌套 `pi` 字段。

MCP、LSP、DAP 分别使用 `mcp_directory`、`lsp_directory`、`dap_directory`。每个资源选项是一份 `<id>.json`，文件名（不含 `.json`）是稳定 ID，文件正文为 `{name, description, config}`，其中 `config` 是原生配置对象。例如 `meta-data/mcp/catalog-search.json`：

```json
{"name":"目录搜索","description":"通过标准输入输出连接搜索服务。","config":{"command":"search-server","args":["--stdio"]}}
```

在 Suite 页面打开“配置”，每张卡片默认展示用途说明；选择类别后点击资源旁的 Edit（无障碍名称为“编辑 <名称> 配置”）可编辑已有选项的完整 JSON，“保存配置”只写回该选项的文件；“取消编辑”放弃改动。修改是共享的，引用该 ID 的其他 Suite 也会在后续装配时使用新定义，不会重配已有进程。页面和 HTTP API 不创建或删除资源选项；维护者按需在对应目录手工添加或移除文件。资源编辑不执行配置中的命令。

Suite 的 `mcp`、`lsp`、`dap` 只保存引用，不保存配置副本；空数组表示不追加，不禁用宿主原生资源。保存 Suite 时重新检查资源引用。外部删除某个选项后，重新读取的 Suite 表单仍保留已选 ID 并标出“失效”；须显式取消或恢复定义才能保存。

### OMP 原生增量 MCP

选择 Suite 发起或新进程恢复 Chat 时，后端把引用的集中定义发布为只含 `.mcp.json` 的独占资源包，通过原生 `--extension` 追加给 OMP。不向项目写入配置，不替换整个 agent 配置目录，也不建立另一套 MCP manager；连接、工具、资源列举／读取、服务器 prompts、通知刷新、instructions 与 `/mcp` 管理交互均由原生 OMP 提供。Suite 本地 prompt templates 的省略不影响 MCP 服务器 prompts。

MCP 的 `command` 支持 `${core.roots.name}`；`./`、`../` 等路径式命令及 `cwd` 相对 **MCP 选项文件** 所在目录解析，不随 Chat cwd 或生成位置改变。裸命令仍由 PATH 查找，其余原生连接字段原样交给 OMP；命令参数仍遵循服务器／宿主语义，不逐个猜测为文件路径。

不读取或合并用户／项目 MCP 配置；同名胜者、异名等价连接去重、不同参数的独立连接、项目 `enabled: false` 及用户 `disabledServers` 都遵循 OMP 原生规则。合法的覆盖或禁用不是失效引用，不强制 Suite 胜出或重启服务器。空 MCP 清单不生成额外包，用户与项目原生服务器照常可用。

配置引用或资源发布失败拒绝本次启动；有效但不可达的服务器由 OMP 显示连接中／未连接等原生状态。Herdr 接受 Chat 不表示 MCP 已可用，不增加“所有服务器就绪”门禁。实际交付入口的专项自动验收见[原生 MCP 测试指引](../../docs/agents/testing.md#omp-suite-原生-mcp-真实消费验收)。

### OMP Suite 调试器（DAP）

例如 `meta-data/dap/codelldb.json` 定义 CodeLLDB；OMP Suite 用 `dap: ["codelldb"]` 引用，Pi 不接受 `dap`。`config.languages` 是适配器声明，不是逐语言实测保证。OMP Suite 省略 `dap` 等同空数组；交付的「代码实现 · OMP」（`code-implementation-omp`）选择 CodeLLDB，使用前需配置本机 `features.suite.dap.codelldb`。

使用交付的 [CodeLLDB 配置](../dap/codelldb.json)，其中包括 stdio 连接与 `launchDefaults.terminal: "console"`。

`name`、`description` 是目录展示信息，只有 `config` 进入 OMP 原生 `dap.json`。适配器 `command` 支持 `${roots.*}`，带 `./`、`../`、`.\\`、`..\\` 的路径以**DAP 选项文件所在目录**解析；绝对路径保持原意，裸命令由 PATH 查找。参数及 launch/attach defaults 保持原生语义，不猜测哪些字符串是路径，也不展开原生 `${port}`。使用绝对路径或明确根引用可避免 Chat cwd 改变带来的歧义。

每次发起或需要新进程的来源 Task 恢复重新装配所选定义，在本次独占目录生成 `dap.json`，通过 `--plugin-dir` 注入；没有 LSP 声明时也生效。有 LSP 时共用同一插件目录。不会写入项目或用户配置，不修改原生覆盖优先级，也不是调试器白名单。集中定义删除后保留失效引用供显式修正；保存、选用与装配重新校验，不静默丢弃。

**已配置不等于调试可用。** OMP 默认开放 `debug`（`debug.enabled: true`），Suite 不负责开启或关闭该工具。文件存在不能证明运行库完整、协议兼容或目标含调试符号；运行期失败由 OMP 报告，不自动下载安装或修改 PATH。不选调试器只是不追加配置，原生调试能力仍保留。

### Task 默认 zone

Task 编辑第一步的 **默认 zone** 可选择当前已登记的 zone，也可清空为“未配置”。配置保存为可选的 `defaultZone`，值是 `hugosol/herdr-bot` 这样的 zone ID，不是目录路径；省略或 `null` 表示未配置。

仅从 task 列表选择 Task 发起 Chat 时，弹窗初始化会预选已登记的默认 zone。未配置或 ID 不在当前登记列表中时，静默保持未选择，不清除 Task 中的配置。编辑 Task 的其他字段也会保留失效 ID，只有用户显式更换或清空才修改它。

默认值只应用一次。弹窗打开后可更换或清空 zone，切换 Task 不再次覆盖选择。zone 入口、chief、Retro、会话恢复与 workflow 不使用该默认值，后端不会据此补全发起请求的 zone。

### Task 单 Suite 选择与引用保护

Task 编辑第二步提供 **Suite（至多一个）** 单选，只提供当前 agent 兼容的 Suite 和“不选 Suite”。多个 Task 可以引用同一个 Suite；引用保存为 Task 的可选 `suite` 字符串（稳定 Suite ID），不复制 Suite 内容。`null` 或省略表示明确不选，数组、多选、不存在的 ID、空字符串或不兼容的选择会被直接 HTTP 拒绝。

- Task 列表与编辑器重新读取当前 Suite 权威定义；失效引用仍显示原 ID 及原因。切换 agent 不会偷偷清空或改选 Suite，不兼容的原选择保留为不可用项，必须显式修正。
- Task 保存及发起 Chat 前均重新验证 Suite 存在、宿主兼容和集中资源引用。新进程恢复验证已记录的 Suite 引用；无发起选项记录的旧 Chat 与 workflow manager/node 新启动使用来源 Task 的 Suite 引用。验证失败会明确拒绝，不以空环境继续，不删除引用；原生 MCP 的运行期连接状态仍由宿主处理，不新增“所有 MCP 已就绪”门禁。
- Suite 不替换 Task 的初始 Skill、固定 prompt、模型、思考级别或命名规则。修改定义不会主动重配已运行的 Chat。
- 删除仍被引用的 Suite 返回 `409 suite-in-use`，界面列出引用它的 Task 名称与稳定 ID。先显式编辑或删除这些 Task，再删除 Suite；拒绝后 Suite 和所有 Task 引用保持不变。读取 Task 失败时也不会冒险删除 Suite。
- 同一进程内新增／修改 Task 引用与删除 Suite 共用既有文件协调范围，不能同时成功留下悬空引用。手工编辑在下一次读取／保存／启动时重新检查；不承诺跨文件事务或多进程写入协议。

`GET /api/tasks` 的 `options.suites` 提供当前 Suite 定义，`options.mcp` 提供集中 ID 清单；Task POST/PUT 的 `suite` 字段与读取字段一致。引用校验失败返回 `400 task-suite-invalid` 和具体原因。读取失效 Task 本身仍成功，以便保留并显式修正引用。

公开 HTTP 入口：`GET /api/suites` 返回 `{suites, mcp, lsp, dap, fixedExtensions}`。`mcp`、`lsp`、`dap` 均为资源选项数组，每项含 `id`、`name`、`description`、原生 `config`；`fixedExtensions` 仍为全局只读目录，条目含 `id`、`label`、`agent`、`kind: "fixed"`、解析后的 `entrypoint` 和 `roles`。`POST /api/suites` 创建 Suite，`GET /api/suites/{id}` 返回 `{suite}`，`PUT /api/suites/{id}` 修改同一 Suite，`DELETE /api/suites/{id}` 删除 Suite。创建、更新、删除 Suite 成功均返回与列表相同的结构。Suite 保存请求体使用上例的单个 Suite 对象，不接受查询参数或未知字段；删除不接受请求体。`PUT /api/suites/resources/{kind}/{id}` 仅编辑对应类别（`mcp`、`lsp`、`dap`）中已有的资源文件，请求体与文件正文相同（`{name, description, config}`，不含 `id`），成功返回更新后的列表。错误以 JSON `code` / `message` 返回；只有成功写入权威文件才显示已保存。

### 当前交付定义与旧格式更新

交付的 `meta-data/suites.json` 与 `meta-data/mcp/`、`meta-data/lsp/`、`meta-data/dap/` 是默认权威定义。Task 通过稳定 ID 引用 Suite。升级自聚合文件的自定义部署应先备份并停止服务写入：将旧 MCP 和 DAP 聚合定义拆为每项一个文件，将 OMP Suite 的内嵌 LSP 配置移入 LSP 目录并改为 ID 数组，再切换到三个目录配置键；旧 `mcp_file`／`dap_file` 不再受理。含相对路径命令或 `cwd` 的既有 MCP／DAP 配置，移动文件后须确保仍解析到原目标。Pi Suite 本身无须改写。当前常用 Suite 包括：

| Suite ID | harness | 资源职责 |
| --- | --- | --- |
| `codebase-exploration-omp` | OMP | 探索技能集合、扩展、四语言 LSP 与集中 MCP |
| `codebase-exploration-pi` | Pi | 逐技能探索、扩展、集中 MCP，codemode 为 on |
| `code-implementation-omp` | OMP | 实现技能集合、扩展、四语言 LSP 与集中 MCP |
| `web-access-pi` | Pi | 独立网页访问扩展，codemode 为 on |
| `scrapling-pi` | Pi | 官方 Scrapling MCP，codemode 为 on |
| `pstack-omp` | OMP | pstack 生成技能集合、持续模式入口及 persona 生成目录 |
| `pi-codemode-pi` | Pi | codemode only |

OMP 集合新增有效直接子技能会参与后续发现，不承诺固定技能数量。探索的两种 Suite 独立选择同一集中 `codebase-memory-mcp` 定义；Pi 不含 LSP。实际资源发现与命令消费仍须对应宿主验收，不能从声明或迁移成功推断。

`pstack-omp` 是 OMP 专用 Suite，不叠加探索／实现 Suite 或其他场景技能集合，也不替代 Task 固定扩展、模型、初始指示或项目指令。将 `[core.roots].toolkit` 指向包含 `pstack-suite` 交付资源的 Toolkit，再用选中此 Suite 的 Task 发起 Chat。herdr-bot 加载已生成的技能、持续模式入口和 OMP persona 目录，不生成资源，不写全局角色模型，不热更新已有进程。维护、角色绑定和待迁移专题见 Toolkit 的 `pstack-suite/README.md`。

新 pstack 会话默认启用持续模式，`/poteto-mode` 切换并保存会话状态；`/skill:poteto-mode` 只调用一次技能。并行委派使用 OMP 原生子代理，不创建 herdr Map。Suite 和模式开关不授予宿主、外部工具、合并或部署权限。工作树隔离不是权限沙箱，也不代表有云执行、外部事件唤醒或会话退出后的持久调度。

`web-access-pi` 与 `codebase-exploration-pi` 的 `extensions` 均直接声明 `${features.suite.extensions.pi_extensions}/pi-web-access/index.ts`，能力不是某个 Suite 专属的开关，不从包 manifest 推导入口。依赖须事先准备，启动不执行 npm 安装或更新。网页访问 Suite 的技能、模板、集中 MCP 选择为空，仍保留 Task 固定扩展与原生 MCP 合并行为，不改变 Task 模型、思考级别或初始提示词。工具指引和模型提示由 `pi-web-access` 扩展提供；注册不证明工具、搜索服务或凭据可用。源码入口与发布包 `./dist` 不可直接互换。

## Task 模型与删除

Task 页以紧凑清单展示名称、用途、Agent、模型／思考级别与 Suite。搜索支持名称、Agent、类型、模型、Skill 和 Suite 名称／ID，可与 Agent 筛选组合；计数显示当前匹配数与总数，清除筛选不会修改任何 Task。展开“查看配置与提示词”可读取命名示例、Task 设置与完整 prompt；固定扩展统一在 Suite 页面查看，失效 Suite 的错误不必展开即可看到。

新增与编辑仍经过“Task 预设 → 扩展配置 → 确认保存”三步，只有明确保存并收到后端成功响应才更新共享定义。编辑器自动聚焦显示名、限制键盘焦点在弹窗内，未保存时按 Escape 等同取消，关闭后焦点回到原入口；保存期间不能取消。底部操作保持可达。Task、Suite 与其他入口共用统一导航：`layout=expanded` 保持侧栏，切换页面不改变其他 Tab 的字号、图标边框或导航布局；手机上也可使用全局布局按钮切换至紧凑导航。

模型和可用思考级别以当前 [Task 选项目录](../task-options.toml)为准。`default` 沿用 agent 默认值，不显式指定思考级别。修改选项目录后，下次打开编辑、保存或发起 Chat 时重新读取，无需重启。
删除 Task 时先询问是否删除，取消不发出删除请求；删除不影响已经发起的 Chat。

## 从 Task 发起 orchestrate Chat

将普通 Task 的 agent 设为 `pi-durable`，或使用交付的 `pi-durable-test`。从 Task、zone 或顶层 `orchestrate` 入口点击「发起 Chat」，选择已登记的 zone 和明确的模型；可覆盖本次的命名规则、初始指示、模型和思考级别，不改写 Task。确认初始化后才新增并自动选中该 Chat 的 tab；初始输入投递未确认时会提示，不会自动重发。

orchestrate 中的普通裸连 Chat 当前使用 pi-durable，不使用 Herdr，不兼容 Pi Suite、可选扩展或初始 Skill；普通裸连 Chat 不承担 chief 或 Map 管理职责，也不通过 Trigger 发起。已有的不兼容选择需显式移除。orchestrate 入口位于 chat 前；普通打开或刷新仍默认进入 chat，已有 HTML 阅读链接继续恢复到原位置。chat 列表不展示 orchestrate Chat。chief 与 Map 的发起方式见[chief bot 入口](#chief-bot-入口)及 [scheduler 使用与参考](scheduler.md#从选中-map-校验启动配置)。

对话标题下显示该 Chat 的模型（provider/model）和思考强度；切换、刷新或 Resume 后仍对应所选 Chat，不跟随 Task 后续修改。

刷新或重新打开浏览器后，进入 `orchestrate` 即可重新看到活动 Chat；不用点 Resume 或重新发起。页面读取持久正文来补齐观察中断期间的消息和工具结果。若输入回执未确认，页面显示「未确认输入是否提交」，不会自动补发；可点击「按同一请求重传」，不会重复追加已经接纳的输入。待确认的原文和请求标识暂存在当前浏览器，以便关页再打开后仍能重传；未提交的草稿不跨刷新保存。

Chat 中每次 `read`、`write`、`edit` 或 `bash` 调用只显示一行，保留路径或单行命令及适用的范围／超时；长命令会省略，工具正文和输出不会显示。状态使用原生值，`done` 仅表示结束，错误和未确认的结果会单独标记。工具以服务用户权限执行；zone 只决定工作目录，不是沙箱。

## HTML 阅读位置恢复

在 zone 中选择 HTML 文件并点击“阅读 HTML”，链接会记录 zone、当前文件及滚动位置。刷新、手机浏览器恢复页面或直接打开同一链接时，会自动进入该文件的阅读模式并恢复滚动位置。阅读中打开 zone 内其他 HTML 文件时，链接随之更新；滚动停止后更新位置，不新增浏览器历史记录。

退出阅读模式会清除阅读信息，保留 `layout` 等其他链接参数。折叠内容按文件默认状态展示，不恢复之前的展开状态；文件内容或折叠布局变化后，滚动位置不保证对应原来的文字。

文件读取失败、zone 已取消登记或服务暂时不可用时，页面保留恢复目标并显示错误。可点击“重试”，或“返回 zone”放弃恢复；zone 已不存在时返回 zone 列表。阅读模式仍只展示静态 HTML，不开放脚本权限。

## 从 zone 或 Task 发起 Chat

Zone 行与 Task 行的“发起 Chat”打开同一个弹窗，zone 与 Task 均可重新选择。从 zone 打开时预选该 zone；从 Task 打开时预选该 Task，zone 显示“请选择已登记zone”，必须手动选择，即使只有一个已登记 zone。

默认勾选 **发送初始指示**。取消勾选后点击 **仅启动**，会话照常加载所选环境并登记历史，不发送固定指示、初始 Skill 或本次输入，Retro 也不生成复盘上下文。在同一窗口重新勾选可继续编辑原来的输入。Pi 和 OMP 在 Herdr 中等待输入，pi-durable（包括 chief）在 orchestrate 中等待输入。此选择不修改 Task。

历史 Chat 的 **Rerun** 打开同一个发起弹窗，沿用上次是否发送初始指示的选择，按已记录的来源 Task、agent、Suite、model、thinking、初始 Skill、固定 prompt、zone、初始 input、Workspace 选择和命名规则预填。缺失信息沿用发起弹窗默认值，可手动补充；不读取当前 node.input 补造历史输入。历史选择不可用时仍打开窗口并提示，修正后才能创建。确认后发起独立 Chat，不加载历史聊天正文，也不继承旧 workflow 执行身份；Suite 资源内容仍使用当前定义。

发起弹窗的 zone 选项只显示稳定 ID，不显示本机绝对路径。选择 Task 后可展开默认收起的 **Task prompt** 区域，只读查看本次固定指示；Rerun 有历史 prompt 时显示该历史值，修改初始 input 不修改固定指示或 Task。

首次选择和每次切换 Task 都将 agent、Suite、model、thinking 和初始 Skill 刷新为该 Task 的设置，之后仍可手动修改。发起弹窗与 Task 编辑器共用选项联动和兼容性校验：切换 agent 将 model、thinking 重置为“沿用 Agent 默认值”，保留 Suite 和 Skill；不兼容的选择须显式修正。切换模型保留兼容的思考级别，不兼容则重置并提示。

只切换 zone 不重置 agent、Suite、model、thinking、Skill 或初始 input。重复选择当前 Task 或 zone 不会清除已有名称预览。后端先合并 Task 默认值与本次覆盖值，再校验实际选项；覆盖后有效的选择无需先修改 Task。所有修改仅用于本次 Chat，不回写 Task；关闭后重新打开不保留临时修改。名称预览使用本次所选 agent。初始 input、名称预览、Herdr Workspace 选择及创建进度仍在同一弹窗中完成。

名称预览与创建请求均接受可选 `agent` 和 `suite`。省略时沿用 Task，`suite: null` 表示本次不选 Suite。创建请求还接受本次固定指示 `prompt`，省略时沿用 Task，空字符串表示本次不提交固定指示；不修改保存的 Task。自动发起的 node、manager 和 chief 委派仍使用其 Task 配置，不继承其他手动 Chat 的覆盖值。

Task 发起时，当前容器按 zone 根目录名匹配，默认容器按 `[core.herdr].workspace_name` 匹配；App 使用 Space，TUI 使用 Workspace。普通独立 Chat 在 App 的有效清单中确认当前目标不存在时，可回退到配置的唯一默认 Space；目标歧义、畸形清单或查询失败不会触发兜底。TUI、chief、Run 节点和嵌套 Map 保持各自原有位置规则。创建状态的 `workspace` 在位置选定后提供实际容器及可选降级原因，页面独立展示该位置，不表示 Tab 已创建或输入已提交。所选宿主启动目标后，页面会显示“正在初始化输入”，直到后端确认本次原生会话的输入管线已就绪。初始指示只经该目标终端提交，沿用命令、Skill 和模板的原生交互语义。`inputSubmitted: true` 只表示后端已确认终端提交，不表示模型已读或完成；初始化也不改变会话的在线状态或关机监听。

只有宿主明确证明在写入前因 blocked 拒绝初始指示时，后端才会重试。每次从收到该拒绝起等待至少 1 秒，并在重试前核对原 Tab、进程和原生会话仍匹配；最多重试 5 次（含首次提交共 6 次尝试）。页面在等待时显示本次拒绝的原因，刷新不会重新发起 Chat；目标退出或更换会话／进程时取消，不创建替代 Tab。若第 6 次仍明确被拒绝，则保留现场与最后一次拒绝的原因，不再发送。超时、断线、部分输入、响应不明确或 `started:false` 都可能已经产生输入效果，只显示投递结果未确认，不自动重发。恢复与报告通知不使用此重试规则。

App 的已保留启动归属用于核实当前定位目标；它不再作为 Resume 的进程存活门禁。Chat 的 connect-bot 登记尚未清除时拒绝 Resume，清除后允许恢复，不推断旧进程一定退出。原目标核验失败仍不能伪称定位成功，不删除 Chat 历史。

## chief bot 入口

页头 `server` 左侧的 `chief bot` 按钮每次点击都读取后端当前 chief，不使用浏览器本地选择。有当前 chief 时，通过 `POST /api/chief/locate` 只定位当前登记的原生目标，不自动恢复；需要恢复时进入该 Chat 历史并选择具体记录。仍在启动、结果不确定或查询失败时显示反馈，不另建 Chat。

后端没有当前 chief 时，打开既有 Chat 发起窗口，只列出 `agent=pi-durable` 的 chief Task。初始选择为 `durable-chief-bot`、`default/bot-playground`，本次名称由该 Task 的 chat-name 规则生成。可以改选其他 pi-durable chief Task、已登记 zone、模型、思考级别及本次名称，修改仅用于本次启动，不保存 Task。pi/omp chief Task 不再可选。

默认 zone 未登记时，显示“请选择已登记 zone”，创建按钮保持禁用；必须手动选择有效登记，不自动选用唯一项，也不创建目录或绑定。Herdr Workspace、初始 input 与成功／失败反馈继续使用同一窗口。启动与其他浏览器竞争时以服务端接受／拒绝为准，不自动重试。

`omp-chief-chat`／`pi-chief-chat` 固定入口已退役；pi-durable chief 由原生模块装配，不经过 Task 固定扩展目录。原生只读 `chief_definitions` 查询及角色指引是否实际消费，由跨仓入口专项分别验证，不由扩展清单或启动成功推断。

chief 先呈现已核实的复用方案。用户拒绝复用时，由用户决定是否另行创建能力或停止；同意创建不等于授权执行原业务。启动委派后，chief 不阻塞等待业务完成，也不把启动回执当作交付；收到报告后呈现结果，不自动发起下一项工作。

仅启动 chief 时仍取得当前 chief 身份，不自动发起首轮对话。勾选「发送初始指示」但合成内容为空时，同样等待用户输入。

## 当前 chief 的后端权威

pi-durable chief Task 经 `POST /api/chats/orchestrate`（`purpose=chief`）发起，通过 `POST /api/chief/locate` 定位，并经 orchestrate 历史显式选择记录恢复；所有入口共享同一占位，不按浏览器、zone 或 Task 分区。pi/omp 的 generic `/api/chats` chief 入口已退役。占位先在本次服务运行中取得再调用 Herdr；chief 启动须在提交初始输入前确认真实原生身份并保存来源。普通会话的名称、客户端声明角色或同名 Task 不授予 chief 资格。

- `GET /api/chief` 返回 `{current: null}` 或 `{current: {claimId, creationId?, chatId?, phase}}`。`claimId` 是本次授权身份，不是密码；`creationId` 对应既有创建进度，`chatId` 仅在原生身份已确认或用户明确恢复该历史 Chat 时出现。
- `phase` 为 `starting`（新发起）、`resuming`（恢复占位）、`awaiting-registration`（身份已确认，等待登记）、`registered`（Chat 的角色已确认，不代表在线）或 `uncertain`（已尝试的外部效果未确认）。不能把无 `chatId` 的占位或 `uncertain` 当作“没有 chief”再次发起。
- `POST /api/chief/qualify` 接受 `{chatId}`，要求本次有效的在线接入凭据，且该 Chat 持有已确认的当前 chief 角色，才返回 `{current: {...}}`。委派与报告接收在实际授权点重新判断，不缓存先前的成功回执，不以工具存在或 Task 类型代替当前资格。
- 同一原生 session 最多有一条有效登记，同一 Chat 最多有一条业务登记。离线保留期间仍占用，但不能执行业务；有效心跳可恢复在线。同一次服务运行中，注销或保留期结束只解除接入占用，不释放当前 chief 身份。服务重启后，即使原进程仍存活或重新接入，也不能自动恢复该身份；必须新建 chief 或从历史明确 Resume。旧凭据不能复活。
- `POST /api/chief/release` 接受当前 `{claimId}`，明确注销该授权，返回 `{current:null, released:{...}}`；陈旧 claim 返回 `409 chief-not-current`。这也用于用户检查不确定的外部现场后明确解除尚未绑定的占位。不会终止进程、删除原生 Chat 或把不确定效果改称未发生；已解除的事实仍保存在权威记录中。

冲突的发起／恢复／登记返回 `409 chief-occupied`，不排队或自动重试。明确的外部启动拒绝释放未绑定占位；超时、不可理解响应或无法观察外部命令结束保留占位与不确定事实。权威存储失败返回 `chief-storage-failed`，不当作空状态继续启动。

当前 chief 身份及发起／恢复占位只在本次服务运行中有效，后端重启后 `GET /api/chief` 返回 `{current:null}`。旧 chief 的进程存活、自动重连或心跳都不能重新取得身份；用户可以新建 chief，或从历史明确 Resume，成功后取得新的授权身份。不确定占位也随重启清空，但这不证明先前外部启动未发生，不会自动重试旧请求或终止旧进程。

历史 chief 归属与已释放记录仍位于 `sessions.history_file` 同目录、以 `chief.json` 替换其扩展名的独立文件（如 `history.json` → `history.chief.json`），使用既有原子持久化。旧文件中的当前身份不再恢复。重启不清除 Chat 历史、委派、执行关联、报告或接收确认；没有当前 chief 时，合法报告仍保存，但不通知或自动补投。这些规则同时适用于原生 chief 和 pi-durable chief，不承诺唯一存活进程，也不迁移对话上下文。

## Task 类型与固定角色扩展

在 task 入口新增或编辑 Task 时，pi/omp 只允许普通（`normal`）Task；流程管理者（`manager`）和需求分流者（`chief`）只允许 `pi-durable`。普通 Task 可从 zone 或 Task 列表独立发起 Chat，也可经 node → Bot → Task 用于节点执行。pi-durable manager 只通过 Map 发起；pi-durable chief 只通过 `chief bot` 入口发起。

随仓 `meta-data/tasks.json` 提供默认预设：稳定 ID 与初始名称均为 `durable-chief-bot`，`taskType: "chief"`、`agent: "pi-durable"`，Chat 名称规则为 `chat with durable chief bot`，默认 GPT-6.1-Sol / medium，不选择 Suite 或初始 Skill，固定 prompt 为空。通过既有 `GET /api/tasks`、`GET /api/tasks/{id}`、`POST /api/tasks` 和 `PUT /api/tasks/{id}` 管理，沿用当前模型、思考级别、Suite 与持久化校验。编辑名称不改变其 ID 或用途。该预设是可编辑的定义数据，不是在发起 Chat 时生成的新 Task；自定义或空的存储文件也不会被运行时隐式补入默认预设。定义保存成功不表示 chief 原生扩展、唯一会话权威或模型职责已验收。

角色扩展的适用规则由代码固定：pi/omp 只保留 node-chat 与 chief-report；pi-durable chief/manager 由原生模块装配。workflow 派发普通工作节点时强制加载对应宿主的 node-chat；显式结束节点例外，启动和恢复均使用普通 Chat 环境，不加载 node-chat。角色扩展不能勾选、取消或混装；Task 编辑器不展示节点角色固定项。其他固定项仍沿用 Task 选项目录；场景资源只由 `suite` 引用提供。Task 不再接受、保存或运行旧 `extensions` 选择，空数组同样被拒绝。

扩展入口位置仍位于 `meta-data/task-options.toml`；代码按稳定 ID `omp-node-chat`、`pi-node-chat`、`omp-chief-report`、`pi-chief-report` 识别固定角色；`manager-chat`、`chief-chat` 已退役。实际工具、Prompt 和原生扩展运行能力须由 pi-pidgin 及宿主环境提供；配置保存或页面展示成功不代表原生加载已验证。缺失或不可用入口在发起时明确报错；Resume 沿既有规则报告扩展降级，不伪称已加载。

需要新进程的 Resume 使用 Chat 已记录的发起选项；缺少记录的旧 Chat 才读取来源 Task 的最新环境。执行归属沿用原 Chat 的持久 Run 和节点关联，包括 retry 前保留的旧执行。报告能力单独按保存的 chief 委派关联装配。子 Run 管理者保留管理者与父节点双角色；结束节点保留执行关联，但与独立普通 Chat 一样不加载节点角色。不能装配会话环境而改用原生默认发现时，反馈会列出未显式装配的原角色扩展；默认发现不代表这些扩展已加载，也不改变原执行归属。Resume 不新建 Run、执行或委派，不重放初始消息、Skill 或 input，也不接管或跨宿主迁移 Run。有发起选项记录时重新应用已保存的 model、thinking；不冻结 Suite 资源内容，也不热更新现有进程。

### 数据格式要求

Suite 专项离线迁移不会补齐更早的数据类型升级；请先使用当前 Task 类型格式。Task 必须显式包含 `taskType: "normal"`、`"manager"` 或 `"chief"`；不接受旧 `node` 类型，也不在运行时自动转换或补类型，缺少类型的 Task 文件会报 `tasks-corrupt`。

使用自定义 `tasks.metadata_file` 时，扩展条目不应包含 `taskType` 适用配置；固定角色保留上述稳定角色 ID、对应 agent、`kind = 'fixed'` 及真实入口路径。节点执行身份与既有 Chat 的恢复语义不因 Task 分类而改变。

## Task 配置与原生存储

Task 预设和选项目录的位置见[定义数据与运行数据](../../docs#定义数据与运行数据)。旧部署按[定义布局升级](../../docs#从旧定义布局升级)切换。

Task 配置分为两组：

- **task launch config（发起配置）**：初始消息、初始 Skill 调用、model 与 thinking。初始动作仅在发起时执行；有发起选项记录的 Chat 恢复时重新应用 model 与 thinking。
- **env config（会话环境配置）**：Suite 引用及固定扩展；发起 Chat 时加载，Resume 需要新进程时也加载。

手动发起 Chat 时，初始 Skill 默认使用所选 Task 的配置，可替换为另一个 Skill 或选择“无”；选项范围与 Task 编辑器相同。每次打开弹窗重新读取 Task 和选项，切换 Task 时重置为新 Task 的默认 Skill，不保留上次覆盖。本次选择不回写 Task，不改变固定 prompt 或本次 input；Retro 使用相同规则。Map 与 pi-durable chief 自动调用仍使用 Task 配置，Resume 不重放初始 Skill。创建 Chat 请求中的 `skill` 字段省略时沿用 Task，字符串表示本次选择，`null` 表示取消。

初始 Skill 调用是随初始消息提交的动作，不是加载型 Skill；Task 固定 prompt 与本次 input 都属于用户输入，不是系统提示词注入。Task 自身不单独选择加载型 Skill 或系统提示词；加载型资源由所选 Suite 声明提供。

原生会话文件和附属记录由 agent 管理，herdr-bot 不搬动文件或修改 agent 原生配置。发起 Chat 不保证新建原生对话；agent 自身的自动续接设置不属于 herdr-bot 的功能。

### Task 公开创建接口

创建 normal Task 前，用 `GET /api/tasks` 读取已有 `tasks` 与当前 `options`，按本次需求选择合法执行配置。

`POST /api/tasks` 接收 `name`、`chatName`、`agent`、`taskType`、`model`、`thinking`、`skill`、`prompt`、`suite`，可选 `group`；创建普通 Task 时 `taskType` 为 `normal`，无初始 Skill 或 Suite 时对应值为 null。ID 由服务分配，不提交 `id` 或已退役的 `extensions`。字段校验以当前 `backend/src/tasks/mod.rs` 的 `TaskInput` 为准。

创建成功返回保存后的 `tasks/options`，不是单个 Task。核实新增对象的真实 ID，再以 `GET /api/tasks/{URL编码ID}` 从响应 `task` 完整读回；配置由服务持久化，不绕过接口写底层配置文件。此接口只创建定义，不启动 Chat 或执行目标业务。

### 仅修改 Task.prompt

仅修改既有 Task.prompt 时，使用调用方明确提供的配置服务，结合本文“Task 类型与固定角色扩展”“Task 单 Suite 选择与引用保护”核实：

1. `GET /api/tasks/{URL编码ID}` 取得完整 `task`，与本次修改前的完整配置比较。查询 Bot 目录核实全部绑定及共享影响；目录问题妨碍判断则阻塞，新增共享影响须确认。目标身份不得从名称或 cwd 推断。
2. 按 `meta-data/docs/workflow-runtime.md` 的“公开接口与持久字段参考”检查真实执行关联及运行使用：目标不是执行者或本流程执行者的 Task，不受 running/paused Run 的配置不变约束。覆盖管理者 Task、保存的执行 taskId 和关联 Map/Bot 的 Task 引用；记录或定义不可读则阻塞。暂停、未接管、节点完成或 Chat 空闲不解除禁写，不操作运行状态绕过。
3. 核实本次仅改 prompt 的保存授权，保存前重读完整配置、绑定与运行使用，变化则停止。Task 接口不提供 Bot 式 revision；使用原配置比较，不自造版本号或宣称跨进程锁。
4. `PUT /api/tasks/{URL编码ID}` 完整提交 name、chatName、agent、taskType、model、thinking、skill、prompt、suite，仅替换 prompt。ID 只用于 URL，suite 原样保留稳定 ID 或 null；不发送已退役 extensions。请求／响应以当前契约为准，不明时核实 `backend/src/tasks/mod.rs` 的 TaskInput 和 `backend/src/lib.rs` 路由；字段不能无损保留则停止。PUT 返回 tasks/options 列表。
5. 再次 GET，核对 prompt 与已确认的目标文本逐字一致、全部非目标字段及绑定不变。失败或效果不明时先查询实际效果，保留错误和部分生效事实，不盲重试或回滚。按本次交付要求提供完整读回配置与核对结论。

适用于独立 Chat 与 workflow 中获准的 Task.prompt 修改；只读核实与保存读回不能证明实际模型或业务效果。

## Chat 身份与接入生命周期

`chatId` 是持久分组身份。原生会话以 agent 类型和原生 session ID 区分，最多归属一个 Chat；没有可靠分组证据时保留为未分组。来源 Task 和实际发起选项属于具体记录，备忘、Run 和 chief 角色属于 Chat。切换原生会话不能沿用旧接入，也不能仅凭曾在同一个终端运行就继承分组。

原生会话与 Chat 都只允许一个有效登记。本次接入使用独立 token；离线保留期暂停业务操作并阻止 Resume，匹配 token 的心跳可以恢复在线。注销成功、超期清除和后端重启撤销旧资格。已知原生会话重新接入或恢复时仍沿用原分组。消息投递和定位只核验唯一的当前在线登记和对应宿主目标；原登记失效、会话已切换或目标无法核实，都不会按名称、目录或历史顺序改选。

不增加存活进程账本，不保证后端重启后恢复旧运行状态。登记清除后旧进程可能仍存活，但旧 token 不能刷新、注销或操作新的登记。升级到 ADR 0022 的普通会话历史格式时，先在维护窗口停止所有普通历史写入方，再按[离线迁移命令](../../docs/chat-identity-migration.md#离线迁移命令)备份并转换历史；保留原 Chat ID、备忘及 Run、chief、委派与报告等业务数据，不操作裸连 Chat 或原生会话文件。

## 历史 Chat Retro

历史 Chat 下每条原生会话记录的 `Retro` 打开既有发起 Chat 弹窗，明确选择该记录，不恢复原会话，也不自动提交。Task 默认选择 ID 为 `task-retro` 的预设；缺失时留空提示，允许改选，不自动创建。zone 仅在历史 cwd 与当前登记目录唯一匹配时默认选择；缺失或多个 zone 共用该目录时由用户选择。

请求携带 `retro: {chatId, sessionId, agentType}`。后端核对 Chat 归属、agent 类型和所选文件的原生会话头，复盘输入只引用核验通过的这一份文件；编辑复盘方向不改变目标。文件未记录、缺失、损坏或与身份不符时不发起复盘，不按名称、目录或记录顺序查找替代会话。本次选择和输入都不修改 Task 预设或历史。

## 历史 Chat Resume

在 `chat` 历史中展开具体 Chat，从其原生会话记录选择 `Resume`。会话标题、agent 类型、工作目录和收录时间直接显示；来源 Task、Suite、模型、思考级别、初始 Skill、原生会话 ID、文件路径及 Workspace 名称放在默认折叠的“会话详情”中。页面不显示 Workspace ID。请求为 `{chatId, sessionId, agentType}`，后端校验记录归属及原生身份，不自动选择“最新分支”。所选 session 或其所属 Chat 仍有登记时，在线和离线保留期都阻止恢复；登记清除后允许新进程恢复，不核实旧进程是否已经退出。恢复沿用 Chat 身份、获得新 token，不自动继续中断任务，也不重放初始消息、Skill 调用或 input。

新启动的 omp / pi 会话可能尚未写入原生文件；pi 在首次用户或助手消息出现后才创建文件。herdr-bot 可按[受限原生路径规则](../../docs/adr/0014-unpersisted-omp-startup-identity.md)保存身份及预期路径，但这不代表文件已落盘或当前可从磁盘恢复。历史文件中的内部 `startupIdentityPath` 仅由可信发起流程写入，普通 register 上报不能设置或覆盖；历史列表不公开该字段。所选记录已保存文件地址时，缺失、损坏或文件头身份不符都拒绝恢复，不改用其他文件或退回到按 ID 启动。只有未保存文件地址的记录可按精确原生 ID 加载。未核实实际原生会话和有效接入不报告完整成功；不新增后台落盘检查。

新进程优先使用有效的历史绝对工作目录。目录不可用时，只有 TUI 的 worktree 元数据能把历史 checkout 精确关联到 Git 元数据目录，并核实唯一、有效的主工作树，才回退到该目录；App 不提供这项归属证据，也不会按 Space 或目录名称猜测 Git 归属。无法可靠找回目录时，在配置的默认容器（TUI Workspace／App Space）中新建 Tab，不指定工作目录，由当前宿主选择并显示实际目录，两端的结果可能不同。

使用明确的工作目录时，原容器 ID 只在当前宿主中原样查找；另一端恰好有同值 ID 时也会使用这个匹配。只有 ID 缺失或成功查询确认无匹配时才回退，命令失败或畸形响应不会触发兜底。默认容器必须唯一、精确匹配 `[core.herdr].workspace_name`，不会使用当前焦点、任取第一项或自动创建容器。选择容器不改变 zone 绑定或历史原位置。

恢复成功前必须核实同一原生会话身份。显式指定目录时，还必须确认实际目录与指定目录相同；交给 Herdr 选目录时，必须观察到有效的实际目录。位置回退与实际工作目录会在页面显示，身份或目录核实失败不会报告成功。Resume 不执行代码 checkout，不弹出目录回退确认，也不改写 herdr-bot 历史记录（包括旧 cwd、Workspace、备忘与来源信息）；回退只影响本次恢复。herdr-bot 不直接改写原生聊天文件，agent 自身恢复时的原生存储行为仍由 agent 管理。

所有新发起的 Task Chat 均保存本次实际发起选项，包括手动发起、chief 委派和 Map 的 manager／node。记录保存选项值，不保存 Suite 资源内容。手动发起另保存输入框原文，保留空字符串与旧数据缺失的区别，不保存拼接后的最终提示词。

有发起选项记录时，新进程使用记录中的 agent、Suite、model、thinking 及适用角色配置，不因来源 Task 修改或删除而改选。Suite 按已记录的 ID 加载当前定义；选项记录不冻结扩展、技能或工具文件。即使原生对话中切换过模型，恢复仍重新应用发起时的 model、thinking；`default` 不生成显式覆盖参数。记录中的初始消息、Skill 和输入框原文不会重放。所选 Suite 不可用时明确失败，不改用 Task 的 Suite 或静默回退。

没有发起选项记录的旧 Chat 沿用原恢复逻辑，读取来源 Task 的最新环境；来源缺失或环境降级时仍必须加载 connect-bot，其余资源可使用 agent 原生默认发现。不会用当前 Task 补造历史发起选项。无法加载必需集成时启动前报错；已启动但接入未确认则显示部分结果，不自动再次启动。修改 Task 不会重新配置已经运行的 Chat。

历史记录支持多行纯文本备忘，电脑与手机共享；备忘不会发送给 agent 或修改原生聊天记录。

App 的运行目标关联仅保存在本次 herdr-bot 服务器内存中。发起 Chat（包括 Run／chief 发起）与 Resume 共用启动及身份核验流程；取得可靠原生身份后保留目标关联，不以初始输入提交成功为前提。这些关联用于当前目标定位，不替代 connect-bot 登记占用。Resume 由登记是否清除决定能否启动，不保证唯一存活进程；登记清除或后端重启后旧进程可能仍存在，但旧接入凭据已失效。

Resume 提示只显示恢复结果、降级影响及必要操作，不显示终端内部 ID 或启动名称。若页面显示“恢复结果未确认”，先在 Herdr 中检查会话，避免重复启动；服务不会自动清理或重试。未取得原生身份的启动不保留待确认记录；来源 Task 缺失不能绕过必需接入要求。这些情况下再次手动 Resume 可能另建 Tab／进程加载同一 Chat，并不意味着创建了不同的原生 Chat。此机制不保证发现服务器运行前或外部启动的所有 Chat，也不能仅凭终端存活证明同进程切换原生会话后的当前身份。
